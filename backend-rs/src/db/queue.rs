use sqlx::{SqliteConnection, SqlitePool};

use super::models::{InputReceipt, PendingInput, QueueContext, QueuedExport};

pub async fn context(
    db: &mut SqliteConnection,
    user: &str,
    conversation: &str,
) -> Result<Option<QueueContext>, sqlx::Error> {
    let sql = format!(
        "SELECT c.id AS conversation_id, c.user_id, c.bot_id,
                (c.archived_at IS NULL AND u.disabled_at IS NULL AND b.id IS NOT NULL
                 AND b.archived_at IS NULL) AS available,
                COALESCE(q.revision, 0) AS revision, q.predecessor_id, p.status AS predecessor_status,
                q.reviewed_status, q.pause_reason, q.blocked_item_id, a.id AS active_id
         FROM conversations c
         JOIN users u ON u.id = c.user_id
         LEFT JOIN bots b ON b.id = c.bot_id AND b.user_id = c.user_id
         LEFT JOIN conversation_queues q ON q.conversation_id = c.id
         LEFT JOIN turns p ON p.id = q.predecessor_id AND p.conversation_id = c.id
         LEFT JOIN turns a ON a.conversation_id = c.id AND a.status IN {}
         WHERE c.id = ? AND c.user_id = ?", super::turns::ACTIVE
    );
    sqlx::query_as(&sql)
        .bind(conversation)
        .bind(user)
        .fetch_optional(db)
        .await
}

pub async fn latest_turn(
    db: &mut SqliteConnection,
    conversation: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM turns WHERE conversation_id = ? ORDER BY rowid DESC LIMIT 1")
        .bind(conversation)
        .fetch_optional(db)
        .await
}

pub async fn pending(
    db: &mut SqliteConnection,
    conversation: &str,
) -> Result<Vec<PendingInput>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, client_msg_id, text, attachments, created_at, require_review, model_choice, timezone FROM queue_items
         WHERE conversation_id = ? AND position IS NOT NULL ORDER BY position",
    )
    .bind(conversation)
    .fetch_all(db)
    .await
}

pub async fn first(
    db: &mut SqliteConnection,
    conversation: &str,
) -> Result<Option<PendingInput>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, client_msg_id, text, attachments, created_at, require_review, model_choice, timezone FROM queue_items
         WHERE conversation_id = ? AND position IS NOT NULL ORDER BY position LIMIT 1",
    )
    .bind(conversation)
    .fetch_optional(db)
    .await
}

pub async fn for_export(db: &SqlitePool, user: &str) -> Result<Vec<QueuedExport>, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.conversation_id, i.id, q.pause_reason, i.text, i.attachments, i.created_at, i.require_review
         FROM conversations c
         JOIN conversation_queues q ON q.conversation_id = c.id
         JOIN queue_items i ON i.conversation_id = q.conversation_id
         WHERE c.user_id = ? AND i.position IS NOT NULL ORDER BY i.conversation_id, i.position",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

pub async fn has_pending(
    db: &mut SqliteConnection,
    conversation: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM queue_items WHERE conversation_id = ? AND position IS NOT NULL)")
        .bind(conversation).fetch_one(db).await
}

pub async fn file_names(
    db: &mut SqliteConnection,
    user: &str,
    ids: &[String],
) -> Result<Vec<(String, String)>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    sqlx::query_as(
        "SELECT id, name FROM files WHERE user_id = ? AND id IN (SELECT value FROM json_each(?))",
    )
    .bind(user)
    .bind(sqlx::types::Json(ids))
    .fetch_all(db)
    .await
}

pub async fn receipt(
    db: &mut SqliteConnection,
    conversation: &str,
    request: &str,
) -> Result<Option<InputReceipt>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, request_hash, position IS NOT NULL AS pending, turn_id
         FROM queue_items WHERE conversation_id = ? AND client_msg_id = ?
         AND (position IS NOT NULL OR turn_id IS NOT NULL
              OR finished_at >= strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 day'))",
    )
    .bind(conversation)
    .bind(request)
    .fetch_optional(db)
    .await
}

pub async fn by_id(
    db: &mut SqliteConnection,
    conversation: &str,
    id: &str,
) -> Result<Option<InputReceipt>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, request_hash, position IS NOT NULL AS pending, turn_id
         FROM queue_items WHERE conversation_id = ? AND id = ?",
    )
    .bind(conversation)
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn save(db: &mut SqliteConnection, ctx: &mut QueueContext) -> Result<(), sqlx::Error> {
    ctx.revision += 1;
    sqlx::query(
        "INSERT INTO conversation_queues(conversation_id, revision, predecessor_id, reviewed_status, pause_reason, blocked_item_id, updated_at)
         VALUES(?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision,
             predecessor_id=excluded.predecessor_id, reviewed_status=excluded.reviewed_status, pause_reason=excluded.pause_reason,
             blocked_item_id=excluded.blocked_item_id, updated_at=excluded.updated_at"
    ).bind(&ctx.conversation_id).bind(ctx.revision).bind(&ctx.predecessor_id).bind(ctx.reviewed_status)
        .bind(&ctx.pause_reason).bind(&ctx.blocked_item_id).bind(super::now_iso()).execute(db).await?;
    Ok(())
}

pub async fn enqueue(
    db: &mut SqliteConnection,
    conversation: &str,
    row: &PendingInput,
    hash: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO queue_items(id, conversation_id, client_msg_id, request_hash, text, attachments, created_at, require_review, model_choice, timezone, position)
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, (SELECT COALESCE(MAX(position), -1) + 1 FROM queue_items WHERE conversation_id = ? AND position IS NOT NULL))"
    ).bind(&row.id).bind(conversation).bind(&row.client_msg_id).bind(hash).bind(&row.text)
        .bind(&row.attachments).bind(&row.created_at).bind(row.require_review).bind(&row.model_choice).bind(&row.timezone).bind(conversation).execute(db).await?;
    Ok(())
}

pub async fn edit(
    db: &mut SqliteConnection,
    conversation: &str,
    id: &str,
    text: &str,
    files: &[String],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE queue_items SET text = ?, attachments = ?
         WHERE conversation_id = ? AND id = ? AND position IS NOT NULL",
    )
    .bind(text)
    .bind(sqlx::types::Json(files))
    .bind(conversation)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn reorder(
    db: &mut SqliteConnection,
    conversation: &str,
    ids: &[String],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE queue_items SET position = (SELECT key FROM json_each(?) WHERE value = queue_items.id)
         WHERE conversation_id = ? AND position IS NOT NULL"
    ).bind(sqlx::types::Json(ids)).bind(conversation).execute(db).await?;
    Ok(())
}

pub async fn finish(
    db: &mut SqliteConnection,
    conversation: &str,
    id: &str,
    turn: Option<&str>,
) -> Result<(), sqlx::Error> {
    let result = sqlx::query(
        "UPDATE queue_items SET text = NULL, attachments = NULL, model_choice = NULL, timezone = NULL, position = NULL,
             finished_at = ?, turn_id = ? WHERE conversation_id = ? AND id = ? AND position IS NOT NULL"
    ).bind(super::now_iso()).bind(turn).bind(conversation).bind(id).execute(db).await?;
    if result.rows_affected() != 1 {
        return Err(sqlx::Error::RowNotFound);
    }
    Ok(())
}

pub async fn prune_withdrawn(db: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM queue_items WHERE turn_id IS NULL AND finished_at IS NOT NULL
         AND finished_at < strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 day')",
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn candidates(db: &SqlitePool) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT c.user_id, q.conversation_id
         FROM (SELECT DISTINCT conversation_id FROM queue_items WHERE position IS NOT NULL) i
         JOIN conversation_queues q ON q.conversation_id = i.conversation_id
         JOIN conversations c ON c.id = q.conversation_id
         WHERE q.pause_reason IS NULL OR q.pause_reason = 'manual'
         ORDER BY q.updated_at, q.conversation_id",
    )
    .fetch_all(db)
    .await
}

pub async fn pause_interrupted(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE conversation_queues AS q
         SET pause_reason = 'interrupted', reviewed_status = NULL, revision = revision + 1, updated_at = ?
         WHERE (q.pause_reason IS NULL OR q.pause_reason = 'manual') AND EXISTS
           (SELECT 1 FROM turns t WHERE t.id = q.predecessor_id
            AND t.conversation_id = q.conversation_id AND t.status = 'interrupted')
         AND EXISTS
           (SELECT 1 FROM queue_items i WHERE i.conversation_id = q.conversation_id AND i.position IS NOT NULL)"
    ).bind(super::now_iso()).execute(db).await?;
    Ok(())
}

pub async fn select_model(
    db: &mut SqliteConnection,
    conversation: &str,
    id: &str,
    choice: Option<&crate::services::model_choices::ModelChoice>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE queue_items SET model_choice=? WHERE conversation_id=? AND id=? AND position IS NOT NULL")
        .bind(choice.map(sqlx::types::Json)).bind(conversation).bind(id).execute(db).await?;
    Ok(())
}
