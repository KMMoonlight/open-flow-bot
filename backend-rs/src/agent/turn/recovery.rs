use super::stream::ProviderCall;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashMap;

pub(super) struct Decision {
    pub call: ProviderCall,
    pub blocked: HashMap<String, String>,
    pub approved: HashMap<String, String>,
    pub requested: Option<Value>,
}

pub(super) async fn answered(db: &SqlitePool, turn: &str, call: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM messages WHERE turn_id=? AND role='tool' AND tool_call_id=? AND seq>(SELECT MAX(seq) FROM messages WHERE turn_id=? AND role='assistant' AND draft_content IS NULL))")
        .bind(turn).bind(call).bind(turn).fetch_one(db).await
}

pub(super) async fn decision(
    db: &SqlitePool,
    turn: &str,
    step: usize,
) -> anyhow::Result<Option<Decision>> {
    let row:Option<(String,String,i64,String,Option<String>)>=sqlx::query_as(
        "SELECT s.data,m.id,m.seq,m.content,m.tool_calls_json FROM task_state s JOIN messages m ON m.turn_id=s.turn_id AND m.seq=json_extract(s.data,'$.seq')
         WHERE s.turn_id=? AND s.phase='decision' AND m.draft_content IS NULL AND json_extract(s.data,'$.step')=?")
        .bind(turn).bind(step as i64).fetch_optional(db).await?;
    let Some((data, message_id, message_seq, text, calls)) = row else {
        return Ok(None);
    };
    let d: Value = serde_json::from_str(&data)?;
    Ok(Some(Decision {
        call: ProviderCall {
            route: serde_json::from_value(d["route"].clone()).unwrap_or_default(),
            masked_arguments: true,
            message_id,
            message_seq,
            text,
            calls: serde_json::from_str(calls.as_deref().unwrap_or("[]"))?,
            reasoning: vec![],
        },
        blocked: serde_json::from_value(d["blocked"].clone())?,
        approved: serde_json::from_value(d["approved"].clone())?,
        requested: serde_json::from_value(d["requested"].clone())?,
    }))
}

pub(super) async fn isolated_read(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM task_state WHERE turn_id=? AND readonly=1)")
        .bind(id)
        .fetch_one(db)
        .await
}

pub(crate) async fn recover(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("UPDATE turns SET status='waiting_approval' WHERE status IN ('running','interrupted')
        AND json_type(pending_calls_json,'$.calls')='array' AND cancel_requested=0 AND EXISTS(SELECT 1 FROM approvals WHERE turn_id=turns.id)")
        .execute(&mut *tx).await?;
    sqlx::query("UPDATE turns SET pending_calls_json=json_set(pending_calls_json,'$.after_seq',(SELECT MAX(seq) FROM messages WHERE turn_id=turns.id AND draft_content IS NULL))
        WHERE status IN ('running','queued') AND json_extract(pending_calls_json,'$.next_step_v1.in_batch')=0
        AND EXISTS(SELECT 1 FROM task_state s JOIN messages m ON m.turn_id=s.turn_id AND m.seq=json_extract(s.data,'$.seq')
        WHERE s.turn_id=turns.id AND s.phase='decision' AND m.draft_content IS NULL AND json_extract(s.data,'$.step')=json_extract(turns.pending_calls_json,'$.next_step_v1.steps_used')+1)")
        .execute(&mut *tx).await?;
    sqlx::query("UPDATE tool_runs SET status='pending',result=NULL WHERE status IN ('started','unknown') AND (remote_job IS NOT NULL OR (json_extract(call_json,'$.name')='subagent' AND EXISTS(SELECT 1 FROM subagent_runs WHERE parent_turn_id=tool_runs.turn_id AND request_key LIKE tool_runs.request_id || ':%')))").execute(&mut *tx).await?;
    sqlx::query("UPDATE tool_runs SET status='skipped',result='{\"error\":\"interrupted read\"}' WHERE parent_request IS NOT NULL AND status='started' AND read_only=1").execute(&mut *tx).await?;
    tx.commit().await
}

pub(crate) async fn restore_approvals(
    runtime: &std::sync::Arc<crate::agent::runtime::AgentRuntime>,
) -> Result<(), sqlx::Error> {
    let ready:Vec<String>=sqlx::query_scalar("SELECT id FROM turns WHERE status='waiting_approval' AND cancel_requested=0 AND json_type(pending_calls_json,'$.calls')='array' AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.turn_id=turns.id AND status='pending')").fetch_all(&runtime.db).await?;
    for turn in ready {
        let runtime = runtime.clone();
        tokio::spawn(async move {
            if let Err(error) = runtime.resume_turn(&turn).await {
                tracing::error!(%error,"approval recovery failed")
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{runtime::recover_turns, turn::Checkpoint};
    use crate::db::turns;
    use serde_json::json;

    async fn setup() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::raw_sql("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c','test','now','now');
            INSERT INTO turns(id,conversation_id,status,created_at,origin) VALUES('t','c','running','now','interactive');
            INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES('u','c','t','user','test','now');").execute(&db).await.unwrap();
        super::super::ready_to_start(&db, "t", None).await.unwrap();
        db
    }

    #[tokio::test]
    async fn restart_after_model_before_dispatch_resumes_saved_call_once() {
        let db = setup().await;
        let calls = json!([{"name":"read_file","id":"c1","arguments":{"path":"a.txt"}}]);
        let seq=sqlx::query_scalar::<_,i64>("INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at,tool_calls_json) VALUES('a','c','t','assistant','','now',?) RETURNING seq").bind(calls.to_string()).fetch_one(&db).await.unwrap();
        sqlx::query("INSERT INTO task_state(turn_id,phase,data) VALUES('t','decision',?)")
            .bind(
                json!({"seq":seq,"step":1,"blocked":{},"approved":{},"requested":null}).to_string(),
            )
            .execute(&db)
            .await
            .unwrap();
        recover_turns(&db).await.unwrap();
        let turn = turns::get(&db, "t").await.unwrap().unwrap();
        let cp = Checkpoint::resumable(&turn).unwrap();
        assert_eq!(cp.after_seq, seq);
        assert!(
            turns::requeue_checkpoint(&db, &turn, seq, None)
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            turns::requeue_checkpoint(&db, &turn, seq, None)
                .await
                .unwrap()
                .is_none()
        );
        let saved = decision(&db, "t", 1).await.unwrap().unwrap();
        assert_eq!(saved.call.calls[0].arguments["path"], "a.txt");
        assert!(decision(&db, "t", 2).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn decided_approval_and_external_poll_survive_restart() {
        let db = setup().await;
        sqlx::raw_sql(r#"UPDATE turns SET pending_calls_json='{"calls":[{"id":"c1","name":"shell","arguments":{}}]}' WHERE id='t';
        INSERT INTO approvals(id,turn_id,tool_call_id,tool_name,action_json,status,expires_at,created_at) VALUES('a','t','c1','shell','{}','allowed','later','now');
        INSERT INTO tool_runs(request_id,turn_id,step,ordinal,call_json,target,read_only,status,remote_job) VALUES('v','t',1,0,'{"name":"video_generate"}','video',0,'started','job-123'),('w','t',1,1,'{"name":"write_file"}','write',0,'started',NULL);"#).execute(&db).await.unwrap();
        recover_turns(&db).await.unwrap();
        let turn = turns::get(&db, "t").await.unwrap().unwrap();
        assert_eq!(turn.status.as_str(), "waiting_approval");
        assert!(turn.pending_calls_json.unwrap().contains("c1"));
        let states: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT status,remote_job FROM tool_runs ORDER BY ordinal")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(
            states,
            vec![
                ("pending".into(), Some("job-123".into())),
                ("started".into(), None)
            ]
        );
    }

    #[tokio::test]
    async fn cancellation_reaches_child_and_grandchild() {
        let db = setup().await;
        sqlx::raw_sql("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c2','child','now','now'),('c3','grandchild','now','now');
        INSERT INTO turns(id,conversation_id,status,created_at,origin) VALUES('child','c2','running','now','interactive'),('grand','c3','waiting_approval','now','interactive');
        INSERT INTO subagent_runs(id,parent_conversation_id,child_conversation_id,parent_turn_id,child_turn_id,goal,status,created_at) VALUES('s1','c','c2','t','child','a','running','now'),('s2','c2','c3','child','grand','b','running','now');").execute(&db).await.unwrap();
        turns::cancel(&db, "t", "now", true).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM turns WHERE cancel_requested=1 AND status='cancelled'"
            )
            .fetch_one(&db)
            .await
            .unwrap(),
            3
        );
    }
}
