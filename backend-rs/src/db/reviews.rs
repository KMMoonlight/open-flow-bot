use super::models::{FILE_COLUMNS, FileRow, ReviewCheck, ReviewRow};
use sqlx::{SqliteConnection, SqlitePool};

#[derive(sqlx::FromRow)]
pub(crate) struct Delivery {
    pub root_seq: i64,
    pub depth: i64,
    pub turn_id: String,
    pub conversation_id: String,
    pub status: String,
    pub kind: Option<String>,
    pub outputs: Option<String>,
    pub body: Option<String>,
    pub feedback: Option<String>,
    pub attachments: Option<String>,
    pub more: bool,
}

pub(crate) async fn deliveries(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
    seqs: &[i64],
) -> Result<std::collections::HashMap<i64, Vec<Delivery>>, sqlx::Error> {
    if seqs.is_empty() {
        return Ok(Default::default());
    }
    let metadata: Vec<Delivery> = sqlx::query_as(
        "WITH RECURSIVE chain(root_seq,turn_id,depth) AS (
           SELECT m.seq,t.id,0 FROM messages m
           JOIN turns t ON t.id=m.turn_id AND t.conversation_id=m.conversation_id
           JOIN turn_reviews r ON r.turn_id=t.id
           LEFT JOIN signoff_requests s ON s.turn_id=t.id AND s.reviewer_id=t.user_id
           WHERE t.user_id=?1 AND m.conversation_id=?2 AND m.seq IN (SELECT value FROM json_each(?3))
             AND m.role='assistant' AND m.draft_content IS NULL AND t.status IN ('completed','cancelled','failed')
             AND m.seq=coalesce(s.message_seq,(SELECT max(seq) FROM messages
               WHERE turn_id=t.id AND conversation_id=t.conversation_id AND role='assistant' AND draft_content IS NULL))
           UNION ALL
           SELECT p.root_seq,n.id,p.depth+1 FROM chain p
           JOIN turn_reviews r ON r.turn_id=p.turn_id AND r.decision='changes_requested'
           JOIN turns n ON n.id=r.revision_id AND n.user_id=?1
           JOIN conversations c ON c.id=n.conversation_id AND c.user_id=n.user_id AND c.bot_id=n.bot_id
           WHERE p.depth < 32
         )
         SELECT x.root_seq,x.depth,t.id AS turn_id,t.conversation_id,t.status,
         CASE
            WHEN t.status IN ('cancelled','failed') THEN CASE WHEN json_valid(r.finish_json)
               AND EXISTS(SELECT 1 FROM review_paths rp WHERE rp.turn_id=t.id AND rp.chat_output=1)
               THEN 'partial' END
            WHEN r.decision IS NOT NULL THEN r.decision
            WHEN s.withdrawn_at IS NOT NULL THEN 'withdrawn'
            WHEN p.turn_id IS NOT NULL THEN 'pending'
            WHEN EXISTS(SELECT 1 FROM turn_reviews old WHERE old.revision_id=t.id) THEN 'revision'
            WHEN json_valid(r.finish_json) THEN
                CASE WHEN EXISTS(SELECT 1 FROM json_each(r.finish_json,'$.changes') ch
                       WHERE json_extract(ch.value,'$.kind') IN ('added','modified','deleted')) THEN 'files' END
         END AS kind,
         CASE WHEN json_valid(r.finish_json) AND
              EXISTS(SELECT 1 FROM review_paths rp WHERE rp.turn_id=t.id AND rp.chat_output=1)
            THEN (SELECT json_group_array(json_array(ch.key,json(ch.value)))
                FROM json_each(r.finish_json,'$.changes') ch
                JOIN review_paths rp ON rp.turn_id=t.id AND rp.chat_output=1
                    AND rp.path=json_extract(ch.value,'$.path')
                WHERE ch.type='object' AND json_extract(ch.value,'$.kind') IN ('added','modified'))
         END AS outputs,
         CASE WHEN x.depth>0 AND t.status='completed' THEN
            (SELECT substr(m.content,1,32001) FROM messages m
             WHERE m.turn_id=t.id AND m.conversation_id=t.conversation_id AND m.role='assistant'
               AND m.draft_content IS NULL AND coalesce(m.tool_calls_json,'[]') IN ('[]','null','')
               AND (s.message_seq IS NULL OR s.message_seq=m.seq)
             ORDER BY m.seq DESC LIMIT 1)
         END AS body,
         CASE WHEN x.depth>0 THEN
            (SELECT substr(m.content,1,4000) FROM messages m
             WHERE m.turn_id=t.id AND m.conversation_id=t.conversation_id AND m.role='user'
              AND m.id NOT LIKE 'instruction-%' ORDER BY m.seq LIMIT 1)
         END AS feedback,
         CASE WHEN x.depth>0 THEN
            (SELECT json_group_array(json_object('id',f.id,'name',f.name,'size',f.size,'mime',f.mime,'sha256',f.sha256))
             FROM files f WHERE f.user_id=?1 AND f.id IN (
               SELECT a.file_id FROM message_attachments a JOIN messages m ON m.seq=a.message_seq
               WHERE m.turn_id=t.id AND m.conversation_id=t.conversation_id AND m.role='assistant'
                 AND m.draft_content IS NULL ORDER BY m.seq LIMIT 16))
         END AS attachments,
         (x.depth=32 AND r.revision_id IS NOT NULL) AS more
         FROM chain x JOIN turns t ON t.id=x.turn_id
         LEFT JOIN turn_reviews r ON r.turn_id=t.id
         LEFT JOIN signoff_requests s ON s.turn_id=t.id AND s.reviewer_id=t.user_id
         LEFT JOIN pending_signoffs p ON p.turn_id=t.id AND p.reviewer_id=t.user_id
         ORDER BY x.root_seq,x.depth")
        .bind(user).bind(conversation).bind(sqlx::types::Json(seqs)).fetch_all(db).await?;
    let mut result = std::collections::HashMap::new();
    for row in metadata {
        result
            .entry(row.root_seq)
            .or_insert_with(Vec::new)
            .push(row);
    }
    Ok(result)
}

pub(crate) async fn request(
    db: &mut SqliteConnection,
    turn: &str,
    user: &str,
    now: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO signoff_requests(turn_id,reviewer_id,requested_at) VALUES(?,?,?)")
        .bind(turn)
        .bind(user)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) async fn withdraw(
    db: &mut SqliteConnection,
    turn: &str,
    user: &str,
    version: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE signoff_requests SET withdrawn_at=?
        WHERE turn_id=? AND reviewer_id=? AND version=?
        AND turn_id IN (SELECT turn_id FROM pending_signoffs WHERE reviewer_id=?)",
    )
    .bind(super::now_iso())
    .bind(turn)
    .bind(user)
    .bind(version)
    .bind(user)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub(crate) async fn finish_existing_request(
    db: &SqlitePool,
    turn: &str,
    user: &str,
    scope: &str,
) -> Result<(), sqlx::Error> {
    let requested: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM signoff_requests WHERE turn_id=? AND reviewer_id=?
            AND version IS NULL AND invalidated_at IS NULL AND withdrawn_at IS NULL)",
    )
    .bind(turn)
    .bind(user)
    .fetch_one(db)
    .await?;
    if requested {
        open(db, turn, scope).await?;
        end(db, turn, None, "missing").await?;
    }
    Ok(())
}

pub(crate) async fn open(db: &SqlitePool, turn: &str, scope: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO turn_reviews(turn_id,scope,started_at)
        SELECT id,?,? FROM turns WHERE id=? AND status='running' AND cancel_requested=0
        ON CONFLICT(turn_id) DO NOTHING",
    )
    .bind(scope)
    .bind(super::now_iso())
    .bind(turn)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
pub(crate) async fn start(db: &SqlitePool, turn: &str, version: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE turn_reviews SET start_json=? WHERE turn_id=? AND start_json IS NULL AND finished_at IS NULL")
        .bind(version).bind(turn).execute(db).await?;
    Ok(())
}
pub(crate) async fn end(
    db: &SqlitePool,
    turn: &str,
    finish: Option<&str>,
    verification: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE turn_reviews SET finish_json=?,verification=?,finished_at=? WHERE turn_id=?
        AND decision IS NULL AND EXISTS(SELECT 1 FROM turns WHERE id=? AND status='running' AND cancel_requested=0)")
        .bind(finish).bind(verification).bind(super::now_iso()).bind(turn).bind(turn).execute(db).await?;
    Ok(())
}

pub(crate) async fn stopped_outputs(
    db: &SqlitePool,
    turn: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT path FROM review_paths WHERE turn_id=? AND chat_output=1 ORDER BY path LIMIT 201",
    )
    .bind(turn)
    .fetch_all(db)
    .await
}

pub(crate) async fn save_stopped(
    db: &SqlitePool,
    turn: &str,
    finish: &str,
    verification: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE turn_reviews SET finish_json=?, verification=?, finished_at=?
        WHERE turn_id=? AND finished_at IS NULL AND decision IS NULL AND EXISTS(
            SELECT 1 FROM turns t WHERE t.id=turn_reviews.turn_id AND t.status='cancelled'
            AND NOT EXISTS (SELECT 1 FROM turns n WHERE n.conversation_id=t.conversation_id AND n.rowid>t.rowid))")
        .bind(finish).bind(verification).bind(super::now_iso()).bind(turn).execute(db).await?;
    Ok(())
}

pub(crate) async fn remember(
    db: &SqlitePool,
    turn: &str,
    path: &str,
    output: Option<bool>,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO review_paths(turn_id,path,chat_output) SELECT turn_id,?1,coalesce(?2,0) FROM turn_reviews
        WHERE turn_id=?3 AND finished_at IS NULL AND
          (EXISTS(SELECT 1 FROM review_paths WHERE turn_id=?3 AND path=?1) OR
           (SELECT COUNT(*) FROM review_paths WHERE turn_id=?3)<201)
        ON CONFLICT(turn_id,path) DO UPDATE SET chat_output=coalesce(?2,review_paths.chat_output)")
        .bind(path).bind(output).bind(turn).execute(db).await?;
    Ok(())
}
pub(crate) async fn paths(db: &SqlitePool, turn: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT path FROM review_paths WHERE turn_id=? ORDER BY path LIMIT 201")
        .bind(turn)
        .fetch_all(db)
        .await
}

pub(crate) async fn begin_check(
    db: &SqlitePool,
    turn: &str,
    id: &str,
    command: &str,
    key: &str,
    version: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result=sqlx::query("INSERT INTO review_checks(id,turn_id,command,command_key,started_at,version,summary,status)
        SELECT ?,turn_id,?,?,?,?, '等待命令回执','missing' FROM turn_reviews
        WHERE turn_id=? AND finished_at IS NULL")
        .bind(id).bind(command).bind(key).bind(super::now_iso()).bind(version).bind(turn).execute(db).await?;
    Ok(result.rows_affected() == 1)
}
pub(crate) async fn finish_check(
    db: &SqlitePool,
    id: &str,
    code: Option<i64>,
    status: &str,
    summary: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE review_checks SET ended_at=?,exit_code=?,status=?,summary=? WHERE id=? AND ended_at IS NULL")
        .bind(super::now_iso()).bind(code).bind(status).bind(summary).bind(id).execute(db).await?;
    Ok(())
}
pub(crate) async fn checks(db: &SqlitePool, turn: &str) -> Result<Vec<ReviewCheck>, sqlx::Error> {
    sqlx::query_as(
        "SELECT command,command_key,started_at,ended_at,version,exit_code,summary,status
        FROM review_checks WHERE turn_id=? ORDER BY rowid DESC LIMIT 101",
    )
    .bind(turn)
    .fetch_all(db)
    .await
}

pub(crate) async fn get<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user: &str,
    turn: &str,
) -> Result<Option<ReviewRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.scope,r.start_json,r.finish_json,r.started_at,r.finished_at,
            r.decision,r.decided_at,r.revision_id,r.request_id,r.request_hash,
            s.requested_at,s.version AS signoff_version,s.withdrawn_at,s.invalidated_at,
            EXISTS(SELECT 1 FROM pending_signoffs p WHERE p.turn_id=r.turn_id AND p.reviewer_id=t.user_id) AS pending,
            m.content AS delivery_text
        FROM turn_reviews r JOIN turns t ON t.id=r.turn_id JOIN conversations c
        ON c.id=t.conversation_id AND c.user_id=t.user_id
        LEFT JOIN signoff_requests s ON s.turn_id=t.id
        LEFT JOIN messages m ON m.seq=s.message_seq AND m.turn_id=t.id AND m.conversation_id=c.id
          AND m.role='assistant' AND m.draft_content IS NULL AND s.invalidated_at IS NULL AND s.reviewer_id=t.user_id
        WHERE t.user_id=? AND t.id=?",
    )
    .bind(user)
    .bind(turn)
    .fetch_optional(db)
    .await
}
pub(crate) async fn outputs(
    db: &SqlitePool,
    user: &str,
    turn: &str,
) -> Result<Vec<FileRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {FILE_COLUMNS} FROM files WHERE user_id=? AND id IN
        (SELECT a.file_id FROM message_attachments a JOIN messages m ON m.seq=a.message_seq
         JOIN turns t ON m.turn_id=t.id AND m.conversation_id=t.conversation_id
         WHERE t.id=? AND t.user_id=? AND m.role='assistant' AND m.draft_content IS NULL)
         ORDER BY created_at,id LIMIT 101"
    ))
    .bind(user)
    .bind(turn)
    .bind(user)
    .fetch_all(db)
    .await
}
pub(crate) async fn parent(
    db: &SqlitePool,
    user: &str,
    id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT r.turn_id FROM turn_reviews r JOIN turns t ON t.id=r.turn_id
        JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id WHERE t.user_id=? AND r.revision_id=?")
        .bind(user).bind(id).fetch_optional(db).await
}

pub(crate) async fn accept(db: &mut SqliteConnection, turn: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turn_reviews SET decision='accepted',decided_at=?
        WHERE turn_id=? AND decision IS NULL AND finished_at IS NOT NULL
        AND EXISTS(SELECT 1 FROM turns WHERE id=? AND status='completed')",
    )
    .bind(super::now_iso())
    .bind(turn)
    .bind(turn)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
pub(crate) async fn revise(
    db: &mut SqliteConnection,
    turn: &str,
    revision: &str,
    client: &str,
    hash: &str,
    selection: &[String],
) -> Result<bool, sqlx::Error> {
    let result=sqlx::query("UPDATE turn_reviews SET decision='changes_requested', decided_at=?,
        revision_id=?,request_id=?,request_hash=?,selected_json=? WHERE turn_id=? AND decision IS NULL
        AND finished_at IS NOT NULL AND EXISTS(SELECT 1 FROM turns WHERE id=? AND status='completed')")
        .bind(super::now_iso()).bind(revision).bind(client).bind(hash).bind(sqlx::types::Json(selection)).bind(turn).bind(turn)
        .execute(db).await?;
    Ok(result.rows_affected() == 1)
}

pub async fn for_export(
    db: &SqlitePool,
    user: &str,
) -> Result<Vec<serde_json::Value>, sqlx::Error> {
    let rows:Vec<String>=sqlx::query_scalar("SELECT json_object(
        'turn_id',t.id,'workspace_subdir',t.workspace_subdir,'base',json(r.start_json),'end',json(r.finish_json),
        'started_at',r.started_at,'finished_at',r.finished_at,'decision',r.decision,'decided_at',r.decided_at,
        'revision_id',r.revision_id,'selected',json(r.selected_json),'verification',r.verification,
        'requested_at',s.requested_at,'signoff_version',s.version,'withdrawn_at',s.withdrawn_at,'invalidated_at',s.invalidated_at,
        'checks',(SELECT json_group_array(json_object('command',command,'started_at',started_at,'ended_at',ended_at,
            'exit_code',exit_code,'version',version,'summary',summary,'status',status)) FROM review_checks WHERE turn_id=t.id))
        FROM turn_reviews r JOIN turns t ON t.id=r.turn_id JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id
        LEFT JOIN signoff_requests s ON s.turn_id=t.id AND s.reviewer_id=t.user_id
        WHERE t.user_id=? ORDER BY r.rowid").bind(user).fetch_all(db).await?;
    rows.into_iter()
        .map(|s| serde_json::from_str(&s).map_err(|e| sqlx::Error::Decode(Box::new(e))))
        .collect()
}

#[cfg(test)]
mod chat_output_tests {
    use crate::db::{self, reviews as store};
    use serde_json::json;

    #[tokio::test]
    async fn only_writes_from_this_turn_are_linked_and_reading_preserves_them() -> anyhow::Result<()>
    {
        let dir = tempfile::TempDir::new()?;
        let config = crate::config::Config::build(dir.path().to_path_buf())?;
        let db = db::connect(&config).await?;
        sqlx::query(
            "INSERT INTO conversations(id,user_id,bot_id,title,created_at,updated_at)
            VALUES('c','default','default','项目','now','now')",
        )
        .execute(&db)
        .await?;
        sqlx::query(
            "INSERT INTO turns(id,conversation_id,user_id,bot_id,status,created_at)
            VALUES('t','c','default','default','running','now')",
        )
        .execute(&db)
        .await?;
        let seq = sqlx::query(
            "INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at)
            VALUES('m','c','t','assistant','已保存','now')",
        )
        .execute(&db)
        .await?
        .last_insert_rowid();
        assert!(store::open(&db, "t", "default").await?);
        for (path, output) in [
            ("read.md", None),
            ("output.md", None),
            ("output.md", Some(true)),
            ("output.md", None),
            ("attached.md", Some(true)),
            ("attached.md", Some(false)),
        ] {
            store::remember(&db, "t", path, output).await?;
        }
        let changes: Vec<_> = ["other.md", "read.md", "output.md", "attached.md"]
            .map(|name| json!({"kind":"modified","path":name,"size":42}))
            .into();
        let finish = json!({"changes":changes}).to_string();
        store::end(&db, "t", Some(&finish), "not_run").await?;
        sqlx::query("UPDATE turns SET status='completed' WHERE id='t'")
            .execute(&db)
            .await?;
        store::remember(&db, "t", "other.md", Some(true)).await?;
        let rows = store::deliveries(&db, "default", "c", &[seq]).await?;
        let files: Vec<(usize, serde_json::Value)> =
            serde_json::from_str(rows[&seq][0].outputs.as_deref().unwrap())?;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, 2);
        assert_eq!(files[0].1["path"], "output.md");
        assert!(
            store::deliveries(&db, "other", "c", &[seq])
                .await?
                .is_empty()
        );
        assert!(
            store::deliveries(&db, "default", "other", &[seq])
                .await?
                .is_empty()
        );
        Ok(())
    }
}
