use sqlx::SqlitePool;

use super::models::TurnRow;
use super::status::TurnStatus;

pub const COLUMNS: &str = "id, conversation_id, user_id, bot_id, status, client_msg_id, origin, \
    pending_calls_json, cancel_requested, error, workspace_subdir, system_prompt, \
    model_override, provider_override, created_at, started_at, finished_at, \
    input_tokens, output_tokens, total_tokens, cost_usd, request_hash, pause_requested";

pub(super) const ACTIVE: &str = "('queued', 'running', 'waiting_approval', 'paused')";

pub struct NewTurn<'a> {
    pub id: &'a str,
    pub conversation_id: &'a str,
    pub user_id: &'a str,
    pub bot_id: &'a str,
    pub client_msg_id: Option<&'a str>,
    pub origin: &'a str,
    pub system_prompt: Option<&'a str>,
    pub provider_override: Option<&'a str>,
    pub model_override: Option<&'a str>,
    pub created_at: &'a str,
}

pub async fn get<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    id: &str,
) -> Result<Option<TurnRow>, sqlx::Error> {
    let sql = format!("SELECT {COLUMNS} FROM turns WHERE id = ?");
    sqlx::query_as(&sql).bind(id).fetch_optional(db).await
}

pub async fn get_for_user(
    db: &SqlitePool,
    id: &str,
    user_id: &str,
) -> Result<Option<TurnRow>, sqlx::Error> {
    let sql = format!("SELECT {COLUMNS} FROM turns WHERE id = ? AND user_id = ?");
    sqlx::query_as(&sql)
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await
}

pub async fn get_many(db: &SqlitePool, ids: &[String]) -> Result<Vec<TurnRow>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let placeholders = vec!["?"; ids.len()].join(",");
    let sql = format!("SELECT {COLUMNS} FROM turns WHERE id IN ({placeholders})");
    let mut request = sqlx::query_as::<_, TurnRow>(&sql);
    for id in ids {
        request = request.bind(id);
    }
    request.fetch_all(db).await
}

pub async fn find_by_client_msg_id<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    conversation_id: &str,
    client_msg_id: &str,
) -> Result<Option<TurnRow>, sqlx::Error> {
    let sql =
        format!("SELECT {COLUMNS} FROM turns WHERE conversation_id = ? AND client_msg_id = ?");
    sqlx::query_as(&sql)
        .bind(conversation_id)
        .bind(client_msg_id)
        .fetch_optional(db)
        .await
}

pub async fn active_id(
    db: &SqlitePool,
    conversation_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let sql = format!(
        "SELECT id FROM turns WHERE conversation_id = ? AND status IN {ACTIVE} ORDER BY created_at DESC LIMIT 1"
    );
    sqlx::query_scalar(&sql)
        .bind(conversation_id)
        .fetch_optional(db)
        .await
}

pub async fn count_active_for_user<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
) -> Result<i64, sqlx::Error> {
    let sql = format!("SELECT COUNT(*) FROM turns WHERE user_id = ? AND status IN {ACTIVE}");
    sqlx::query_scalar(&sql).bind(user_id).fetch_one(db).await
}

pub async fn count_for_user(db: &SqlitePool, user_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}

pub async fn count_all(db: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns")
        .fetch_one(db)
        .await
}

pub async fn count_running(db: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turns WHERE status = 'running'")
        .fetch_one(db)
        .await
}

pub async fn tokens_since<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    user_id: &str,
    since: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(total_tokens), 0) + (SELECT COALESCE(SUM(input_tokens+output_tokens),0)
            FROM side_questions WHERE user_id=?1 AND created_at>=?2)
          + (SELECT COALESCE(SUM(input_tokens+output_tokens+
              CASE WHEN julianday(created_at)>julianday('now','-2 minutes') THEN token_hold ELSE 0 END),0)
             FROM comparison_usage WHERE user_id=?1 AND created_at>=?2)
          + (SELECT COALESCE(SUM(input_tokens+output_tokens),0) FROM team_assignments WHERE user_id=?1 AND created_at>=?2)
          + (SELECT COALESCE(SUM(i.tokens),0) FROM project_items i JOIN projects p ON i.project=p.id WHERE p.owner=?1 AND i.updated_at>=?2)
          + (SELECT COALESCE(SUM(tokens),0) FROM project_session_log WHERE actor=?1 AND created_at>=?2)
          + (SELECT COALESCE(SUM(tokens),0) FROM board_runs WHERE user_id=?1 AND created_at>=?2)
          + (SELECT COALESCE(SUM(input_tokens+output_tokens+token_hold),0) FROM inference_requests WHERE user_id=?1 AND created_at>=?2)
         FROM turns WHERE user_id = ?1 AND created_at >= ?2",
    )
    .bind(user_id)
    .bind(since)
    .fetch_one(db)
    .await
}

pub async fn totals_for_user(db: &SqlitePool, user_id: &str) -> Result<(i64, f64), sqlx::Error> {
    sqlx::query_as(
        "SELECT COALESCE(SUM(total_tokens), 0), CAST(COALESCE(SUM(cost_usd), 0) AS REAL)
         FROM (SELECT total_tokens,cost_usd FROM turns WHERE user_id=?1 UNION ALL
          SELECT input_tokens+output_tokens,cost_usd FROM side_questions WHERE user_id=?1 UNION ALL
          SELECT input_tokens+output_tokens,cost_usd FROM comparison_usage WHERE user_id=?1 UNION ALL
          SELECT input_tokens+output_tokens,cost_usd FROM team_assignments WHERE user_id=?1 UNION ALL
          SELECT i.tokens,i.cost_usd FROM project_items i JOIN projects p ON i.project=p.id WHERE p.owner=?1 UNION ALL
          SELECT tokens,cost_usd FROM project_session_log WHERE actor=?1 UNION ALL
          SELECT tokens,cost_usd FROM board_runs WHERE user_id=?1 UNION ALL
          SELECT input_tokens+output_tokens,amount_micros/1000000.0 FROM inference_requests WHERE user_id=?1 AND status != 'running')",
    )
    .bind(user_id)
    .fetch_one(db)
    .await
}

pub async fn totals_all(db: &SqlitePool) -> Result<(i64, f64), sqlx::Error> {
    sqlx::query_as(
        "SELECT COALESCE(SUM(total_tokens), 0), CAST(COALESCE(SUM(cost_usd), 0) AS REAL)
         FROM (SELECT total_tokens,cost_usd FROM turns UNION ALL
          SELECT input_tokens+output_tokens,cost_usd FROM side_questions UNION ALL
          SELECT input_tokens+output_tokens,cost_usd FROM comparison_usage UNION ALL
          SELECT input_tokens+output_tokens,cost_usd FROM team_assignments UNION ALL
          SELECT tokens,cost_usd FROM project_items UNION ALL
          SELECT tokens,cost_usd FROM board_runs UNION ALL
          SELECT input_tokens+output_tokens,amount_micros/1000000.0 FROM inference_requests WHERE status != 'running')",
    )
    .fetch_one(db)
    .await
}

pub async fn status_of(db: &SqlitePool, id: &str) -> Result<Option<TurnStatus>, sqlx::Error> {
    sqlx::query_scalar("SELECT status FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn status_and_error_of(
    db: &SqlitePool,
    id: &str,
) -> Result<Option<(TurnStatus, Option<String>)>, sqlx::Error> {
    sqlx::query_as("SELECT status, error FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn origin_of(db: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT origin FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn cancel_requested(db: &SqlitePool, id: &str) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT cancel_requested FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn conversation_id_of(db: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT conversation_id FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn execution_scope_of(
    db: &SqlitePool,
    id: &str,
) -> Result<Option<(String, String, Option<String>)>, sqlx::Error> {
    sqlx::query_as("SELECT bot_id, conversation_id, workspace_subdir FROM turns WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn insert_queued<'e, E>(executor: E, turn: NewTurn<'_>) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, system_prompt, provider_override, model_override, created_at) VALUES(?, ?, ?, ?, 'queued', ?, ?, ?, ?, ?, ?)",
    )
    .bind(turn.id)
    .bind(turn.conversation_id)
    .bind(turn.user_id)
    .bind(turn.bot_id)
    .bind(turn.client_msg_id)
    .bind(turn.origin)
    .bind(turn.system_prompt)
    .bind(turn.provider_override)
    .bind(turn.model_override)
    .bind(turn.created_at)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn store_request_hash(
    db: &mut sqlx::SqliteConnection,
    id: &str,
    hash: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE turns SET request_hash = ? WHERE id = ?")
        .bind(hash)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn insert_queued_from_conversation<'e, E>(
    executor: E,
    turn_id: &str,
    conversation_id: &str,
    user_id: &str,
    client_msg_id: &str,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let created = crate::db::now_iso();
    let result = sqlx::query(
        "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) SELECT ?, id, user_id, bot_id, 'queued', ?, 'interactive', ? FROM conversations WHERE id = ? AND user_id = ?",
    )
    .bind(turn_id)
    .bind(client_msg_id)
    .bind(&created)
    .bind(conversation_id)
    .bind(user_id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn mark_running<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'running', started_at = COALESCE(started_at, ?) WHERE id = ? AND status = 'queued' AND cancel_requested = 0",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn save_checkpoint<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    id: &str,
    progress: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turns SET pending_calls_json = json_object('next_step_v1', json(?), 'after_seq',
            (SELECT MAX(seq) FROM messages WHERE conversation_id = turns.conversation_id AND draft_content IS NULL))
         WHERE id = ? AND origin = 'interactive' AND status IN ('queued','running') AND cancel_requested = 0",
    ).bind(progress).bind(id).execute(db).await?;
    Ok(result.rows_affected() == 1)
}

pub(crate) async fn request_pause(
    db: &mut sqlx::SqliteConnection,
    id: &str,
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turns SET pause_requested=1 WHERE id=? AND user_id=? AND origin='interactive'
         AND status IN ('queued','running') AND cancel_requested=0 AND pause_requested=0",
    )
    .bind(id)
    .bind(user)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub(crate) async fn pause_pending(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query_scalar("SELECT pause_requested FROM turns WHERE id=?")
            .bind(id)
            .fetch_optional(db)
            .await?
            .unwrap_or(false),
    )
}

pub(crate) async fn pause_here(
    db: &mut sqlx::SqliteConnection,
    id: &str,
    progress: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turns SET status='paused', pending_calls_json=json_object(
           'next_step_v1',json(?),'after_seq',(SELECT MAX(seq) FROM messages
             WHERE conversation_id=turns.conversation_id AND draft_content IS NULL))
         WHERE id=? AND origin='interactive' AND status='running' AND cancel_requested=0
           AND pause_requested=1
           AND NOT EXISTS (SELECT 1 FROM approvals WHERE turn_id=turns.id AND status='pending')",
    )
    .bind(progress)
    .bind(id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn consume_checkpoint(db: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    claim_step(db, id, true).await
}

pub(crate) async fn claim_step(
    db: &SqlitePool,
    id: &str,
    has_calls: bool,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turns SET pending_calls_json = NULL WHERE id = ? AND status = 'running'
         AND cancel_requested = 0 AND pending_calls_json IS NOT NULL AND (?=0 OR pause_requested=0)",
    )
    .bind(id)
    .bind(has_calls)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

const RESUMABLE: &str = "id = ? AND user_id = ? AND origin = 'interactive' AND status IN ('paused','interrupted') AND status=?
         AND cancel_requested = 0 AND pending_calls_json = ?
         AND NOT EXISTS (SELECT 1 FROM browser_holds WHERE turn_id=turns.id AND phase='held')
         AND NOT EXISTS (SELECT 1 FROM turns newer WHERE newer.conversation_id = turns.conversation_id AND newer.rowid > turns.rowid)
         AND NOT EXISTS (SELECT 1 FROM approvals WHERE turn_id = turns.id AND status = 'pending')
         AND ? = (SELECT MAX(seq) FROM messages WHERE conversation_id = turns.conversation_id AND draft_content IS NULL
          AND NOT (coalesce(json_extract(turns.pending_calls_json,'$.next_step_v1.in_batch'),0)=1 AND seq>json_extract(turns.pending_calls_json,'$.after_seq') AND role='tool'
           AND id IN (SELECT request_id FROM tool_runs r WHERE r.turn_id=turns.id AND r.step=json_extract(turns.pending_calls_json,'$.next_step_v1.steps_used'))))";

pub async fn checkpoint_current(
    db: &SqlitePool,
    turn: &TurnRow,
    after_seq: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT 1 FROM turns WHERE {RESUMABLE})"
    ))
    .bind(&turn.id)
    .bind(&turn.user_id)
    .bind(turn.status)
    .bind(&turn.pending_calls_json)
    .bind(after_seq)
    .fetch_one(db)
    .await
}

pub struct Reconciliation<'a> {
    pub id: &'a str,
    pub status: &'static str,
    pub result: String,
    pub evidence: Option<String>,
    pub verified: Option<(crate::agent::types::ToolCall, String)>,
}

pub async fn requeue_checkpoint(
    db: &SqlitePool,
    turn: &TurnRow,
    after_seq: i64,
    reconcile: Option<Reconciliation<'_>>,
) -> Result<Option<Vec<i64>>, sqlx::Error> {
    let mut tx = db.begin().await?;
    let claimed = sqlx::query(&format!(
        "UPDATE turns SET status = 'queued', finished_at = NULL, error = NULL WHERE {RESUMABLE}
          AND (status != 'paused' OR EXISTS (
            SELECT 1 FROM conversations c JOIN users u ON u.id=c.user_id
            JOIN bots b ON b.id=c.bot_id AND b.user_id=c.user_id
            WHERE c.id=turns.conversation_id AND c.user_id=turns.user_id AND b.id=turns.bot_id
            AND c.archived_at IS NULL AND b.archived_at IS NULL AND u.disabled_at IS NULL))"
    ))
    .bind(&turn.id)
    .bind(&turn.user_id)
    .bind(turn.status)
    .bind(&turn.pending_calls_json)
    .bind(after_seq)
    .execute(&mut *tx)
    .await?;
    if claimed.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(None);
    }
    let reconciling = reconcile.is_some();
    if let Some(Reconciliation {
        id,
        status,
        result,
        evidence,
        verified,
    }) = reconcile
    {
        if sqlx::query("UPDATE tool_runs SET status=?,result=?,evidence=?,file_version=? WHERE request_id=? AND turn_id=? AND status IN ('started','unknown') AND read_only=0")
            .bind(status).bind(result).bind(evidence).bind(verified.as_ref().map(|(_,v)|v)).bind(id).bind(&turn.id).execute(&mut *tx).await?.rows_affected()!=1 {
            return Ok(None);
        }
        if let Some((call, version)) = verified {
            crate::agent::turn::changes::record(&mut tx, &turn.id, &call, &version).await?;
        }
    }
    if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM tool_runs WHERE turn_id=? AND status IN ('started','unknown') AND read_only=0)").bind(&turn.id).fetch_one(&mut *tx).await? {
        if reconciling{
            sqlx::query("UPDATE turns SET status='interrupted',finished_at=?,error='仍有操作结果待核对' WHERE id=?").bind(crate::db::now_iso()).bind(&turn.id).execute(&mut *tx).await?;
            tx.commit().await?;
            return Ok(Some(vec![]));
        }
        return Ok(None);
    }
    let deleted = sqlx::query_scalar(
        "DELETE FROM messages WHERE turn_id = ? AND conversation_id = ? AND role = 'assistant' AND draft_content IS NOT NULL RETURNING seq",
    ).bind(&turn.id).bind(&turn.conversation_id).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(deleted))
}

pub async fn suspend<'e, E>(executor: E, id: &str, pending_json: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'waiting_approval', pending_calls_json = ? WHERE id = ?
         AND status = 'running' AND cancel_requested = 0",
    )
    .bind(pending_json)
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn resume<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'running', pending_calls_json = NULL, started_at = COALESCE(started_at, ?) WHERE id = ? AND status = 'waiting_approval'",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn mark_completed<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'completed', pending_calls_json=NULL, finished_at = ? WHERE id = ?
         AND status = 'running' AND cancel_requested = 0",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn mark_cancelled<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'cancelled', finished_at = ? WHERE id = ?
         AND status IN ('queued','running','waiting_approval')",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn mark_failed<'e, E>(executor: E, id: &str, error: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'failed', error = ?, finished_at = ? WHERE id = ?
         AND status IN ('queued','running','waiting_approval') AND cancel_requested = 0",
    )
    .bind(error)
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn cancel<'e, E>(
    executor: E,
    id: &str,
    at: &str,
    only_if_active: bool,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let sql = if only_if_active {
        format!(
            "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ? AND status IN {ACTIVE}"
        )
    } else {
        "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ?"
            .to_string()
    };
    let result = sqlx::query(&sql)
        .bind(at)
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

pub async fn fail_if_active<'e, E>(executor: E, id: &str, error: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET status = 'failed', error = COALESCE(error, ?), finished_at = ? WHERE id = ? AND status IN ('queued','running')",
    )
    .bind(error)
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn add_usage<'e, E>(
    executor: E,
    id: &str,
    input: i64,
    output: i64,
    total: i64,
    cost_usd: f64,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query(
        "UPDATE turns SET input_tokens = ?, output_tokens = ?, total_tokens = ?, cost_usd = ? WHERE id = ?",
    )
    .bind(input)
    .bind(output)
    .bind(total)
    .bind(cost_usd)
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub async fn set_workspace_subdir<'e, E>(
    executor: E,
    id: &str,
    subdir: &str,
) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("UPDATE turns SET workspace_subdir = ? WHERE id = ?")
        .bind(subdir)
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

pub async fn delete_queued<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM turns WHERE id = ? AND status = 'queued'")
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

pub async fn cancel_pending_approvals_for_live_turns(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE status = 'pending' AND turn_id IN (SELECT id FROM turns WHERE status IN ('queued', 'running'))",
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn recover_interrupted(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE turns SET status = 'interrupted', error = COALESCE(error, 'server restarted'), finished_at = ? WHERE status IN ('queued', 'running') OR (status = 'waiting_approval' AND coalesce(json_type(pending_calls_json,'$.calls'),'')!='array' AND NOT EXISTS (SELECT 1 FROM approvals WHERE approvals.turn_id = turns.id AND approvals.status = 'pending'))",
    )
    .bind(crate::db::now_iso())
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::status::TurnStatus;

    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES('conv-1', 'user-1', 'bot-1', 'title', 'now', 'now')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    fn new_turn(id: &str) -> NewTurn<'_> {
        NewTurn {
            id,
            conversation_id: "conv-1",
            user_id: "user-1",
            bot_id: "bot-1",
            client_msg_id: Some(id),
            origin: "interactive",
            system_prompt: None,
            provider_override: None,
            model_override: None,
            created_at: "2026-01-01T00:00:00.000Z",
        }
    }

    #[tokio::test]
    async fn replay_invalidation_also_rejects_late_captures() {
        use crate::services::{redact::Redactor, replay};
        let db = pool().await;
        let guard = Redactor::new(vec![]);
        for id in ["early", "deleted", "later"] {
            insert_queued(&db, new_turn(id)).await.unwrap();
            sqlx::query("UPDATE turns SET status='completed' WHERE id=?")
                .bind(id)
                .execute(&db)
                .await
                .unwrap();
            let attempt = sqlx::query("INSERT INTO provider_attempts(turn_id,provider,model,retry) VALUES(?,'mock','mock',0)")
                .bind(id).execute(&db).await.unwrap().last_insert_rowid();
            replay::capture(&db, attempt, 1, &[], &[], &guard)
                .await
                .unwrap();
        }
        replay::invalidate(&mut *db.acquire().await.unwrap(), "conv-1", Some("deleted"))
            .await
            .unwrap();
        replay::capture(&db, 3, 2, &[], &[], &guard).await.unwrap();
        let remaining: Vec<i64> = sqlx::query_scalar("SELECT attempt FROM decision_frames")
            .fetch_all(&db)
            .await
            .unwrap();
        assert_eq!(remaining, [1]);
    }

    #[tokio::test]
    async fn columns_match_schema() {
        let db = pool().await;
        let schema: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('turns')")
            .fetch_all(&db)
            .await
            .unwrap();
        let mut expected: Vec<String> = schema.into_iter().map(|(name,)| name).collect();
        let mut listed: Vec<String> = COLUMNS
            .split(',')
            .map(|column| column.trim().to_string())
            .collect();
        expected.sort();
        listed.sort();
        assert_eq!(listed, expected);
    }

    #[tokio::test]
    async fn lifecycle_moves_through_every_state() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();

        let queued = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(queued.status, TurnStatus::Queued);
        assert_eq!(queued.started_at, None);
        assert_eq!(queued.origin, "interactive");
        assert_eq!(
            active_id(&db, "conv-1").await.unwrap().as_deref(),
            Some("turn-1")
        );
        assert_eq!(count_active_for_user(&db, "user-1").await.unwrap(), 1);
        assert_eq!(
            find_by_client_msg_id(&db, "conv-1", "turn-1")
                .await
                .unwrap()
                .unwrap()
                .id,
            "turn-1"
        );

        mark_running(&db, "turn-1").await.unwrap();
        assert_eq!(
            status_of(&db, "turn-1").await.unwrap(),
            Some(TurnStatus::Running)
        );
        assert!(
            get(&db, "turn-1")
                .await
                .unwrap()
                .unwrap()
                .started_at
                .is_some()
        );

        suspend(&db, "turn-1", r#"{"calls":[]}"#).await.unwrap();
        let waiting = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(waiting.status, TurnStatus::WaitingApproval);
        assert_eq!(
            waiting.pending_calls_json.as_deref(),
            Some(r#"{"calls":[]}"#)
        );

        assert_eq!(resume(&db, "turn-1").await.unwrap(), 1);
        assert_eq!(resume(&db, "turn-1").await.unwrap(), 0);
        assert_eq!(
            get(&db, "turn-1")
                .await
                .unwrap()
                .unwrap()
                .pending_calls_json,
            None
        );

        add_usage(&db, "turn-1", 10, 20, 30, 0.5).await.unwrap();
        let used = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(
            (used.input_tokens, used.output_tokens, used.total_tokens),
            (10, 20, 30)
        );
        assert_eq!(used.cost_usd, 0.5);
        assert_eq!(totals_for_user(&db, "user-1").await.unwrap(), (30, 0.5));
        assert_eq!(totals_all(&db).await.unwrap(), (30, 0.5));

        mark_completed(&db, "turn-1").await.unwrap();
        let done = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(done.status, TurnStatus::Completed);
        assert_eq!(done.error, None);
        assert!(done.finished_at.is_some());
        assert_eq!(active_id(&db, "conv-1").await.unwrap(), None);
        assert_eq!(count_active_for_user(&db, "user-1").await.unwrap(), 0);
        assert_eq!(count_for_user(&db, "user-1").await.unwrap(), 1);
    }

    #[tokio::test]
    async fn cancel_and_fail_keep_terminal_states() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        mark_running(&db, "turn-1").await.unwrap();

        let at = crate::db::now_iso();
        assert_eq!(cancel(&db, "turn-1", &at, true).await.unwrap(), 1);
        assert_eq!(cancel(&db, "turn-1", &at, true).await.unwrap(), 0);
        assert_eq!(mark_completed(&db, "turn-1").await.unwrap(), 0);
        assert_eq!(mark_failed(&db, "turn-1", "late").await.unwrap(), 0);
        assert_eq!(suspend(&db, "turn-1", "{}").await.unwrap(), 0);
        let cancelled = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(cancelled.status, TurnStatus::Cancelled);
        assert_eq!(cancelled.cancel_requested, 1);
        assert_eq!(cancel_requested(&db, "turn-1").await.unwrap(), Some(1));

        assert_eq!(fail_if_active(&db, "turn-1", "boom").await.unwrap(), 0);
        assert_eq!(
            status_of(&db, "turn-1").await.unwrap(),
            Some(TurnStatus::Cancelled)
        );

        insert_queued(&db, new_turn("turn-2")).await.unwrap();
        mark_running(&db, "turn-2").await.unwrap();
        assert_eq!(fail_if_active(&db, "turn-2", "boom").await.unwrap(), 1);
        let failed = get(&db, "turn-2").await.unwrap().unwrap();
        assert_eq!(failed.status, TurnStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("boom"));
    }

    #[tokio::test]
    async fn recover_marks_unrecoverable_turns() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        assert_eq!(recover_interrupted(&db).await.unwrap(), 1);
        let recovered = get(&db, "turn-1").await.unwrap().unwrap();
        assert_eq!(recovered.status, TurnStatus::Interrupted);
        assert_eq!(recovered.error.as_deref(), Some("server restarted"));
        assert_eq!(recover_interrupted(&db).await.unwrap(), 0);
    }

    #[test]
    fn active_sql_matches_the_enum() {
        let expected = TurnStatus::ALL
            .iter()
            .filter(|status| status.is_active())
            .map(|status| format!("'{}'", status.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(ACTIVE, format!("({expected})"));
    }

    #[tokio::test]
    async fn narrow_queries_decode_against_a_real_row() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        add_usage(&db, "turn-1", 3, 4, 7, 0.25).await.unwrap();

        assert_eq!(
            get_for_user(&db, "turn-1", "user-1")
                .await
                .unwrap()
                .unwrap()
                .id,
            "turn-1"
        );
        assert!(
            get_for_user(&db, "turn-1", "user-2")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            get_many(&db, &["turn-1".to_string()]).await.unwrap().len(),
            1
        );
        assert_eq!(
            origin_of(&db, "turn-1").await.unwrap().as_deref(),
            Some("interactive")
        );
        assert_eq!(
            conversation_id_of(&db, "turn-1").await.unwrap().as_deref(),
            Some("conv-1")
        );
        assert_eq!(cancel_requested(&db, "turn-1").await.unwrap(), Some(0));
        assert_eq!(
            status_and_error_of(&db, "turn-1").await.unwrap(),
            Some((TurnStatus::Queued, None))
        );
        assert_eq!(
            execution_scope_of(&db, "turn-1").await.unwrap(),
            Some(("bot-1".to_string(), "conv-1".to_string(), None))
        );
        assert_eq!(tokens_since(&db, "user-1", "1970-01-01").await.unwrap(), 7);
        assert_eq!(tokens_since(&db, "user-1", "2999-01-01").await.unwrap(), 0);
    }

    #[tokio::test]
    async fn delete_queued_refuses_started_turns() {
        let db = pool().await;
        insert_queued(&db, new_turn("turn-1")).await.unwrap();
        mark_running(&db, "turn-1").await.unwrap();
        assert_eq!(delete_queued(&db, "turn-1").await.unwrap(), 0);
        assert_eq!(count_all(&db).await.unwrap(), 1);
        assert_eq!(count_running(&db).await.unwrap(), 1);
    }
}
