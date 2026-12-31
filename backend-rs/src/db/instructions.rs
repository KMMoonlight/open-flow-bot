use super::models::TurnInstruction;
use crate::config::Config;
use sqlx::{SqliteConnection, SqlitePool};

const RECEIPTS: &str =
    "SELECT i.seq, i.id, i.turn_id, t.status AS turn_status, COALESCE(i.text,m.content,'') AS text,
            i.status, i.reason, i.target_step, i.message_seq, i.created_at, i.applied_at,
            CASE WHEN q.turn_id IS NOT NULL OR sent.id IS NOT NULL THEN 'dispatched'
                 WHEN q.position IS NOT NULL THEN 'queued'
                 WHEN q.id IS NOT NULL THEN 'withdrawn' END AS forward_status
       FROM turn_instructions i
       JOIN turns t ON t.id = i.turn_id
       JOIN conversations c ON c.id = t.conversation_id AND c.user_id=t.user_id
       LEFT JOIN queue_items q ON q.conversation_id=c.id AND q.client_msg_id='instruction-'||i.id
       LEFT JOIN turns sent ON sent.conversation_id=c.id AND sent.user_id=t.user_id
            AND sent.client_msg_id='instruction-'||i.id
       LEFT JOIN messages m ON m.seq=i.message_seq AND m.turn_id=t.id
            AND m.conversation_id=c.id AND m.role='user'
       WHERE t.user_id=?";

pub async fn has_any(pool: &SqlitePool, user: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM turns t JOIN turn_instructions i ON i.turn_id=t.id WHERE t.user_id=?)")
        .bind(user).fetch_one(pool).await
}

pub async fn has_older_issues(
    pool: &SqlitePool,
    user: &str,
    conversation: &str,
    before: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM turns t JOIN turn_instructions i ON i.turn_id=t.id
         WHERE t.user_id=? AND t.conversation_id=? AND i.seq < ?
           AND i.status IN ('not_applied','unconfirmed'))",
    )
    .bind(user)
    .bind(conversation)
    .bind(before)
    .fetch_one(pool)
    .await
}

pub async fn for_export(
    pool: &SqlitePool,
    user: &str,
) -> Result<Vec<TurnInstruction>, sqlx::Error> {
    sqlx::query_as(&format!("{RECEIPTS} ORDER BY i.seq"))
        .bind(user)
        .fetch_all(pool)
        .await
}

pub async fn for_turn(
    pool: &SqlitePool,
    user: &str,
    turn: &str,
) -> Result<Vec<TurnInstruction>, sqlx::Error> {
    sqlx::query_as(&format!("{RECEIPTS} AND t.id=? ORDER BY i.seq"))
        .bind(user)
        .bind(turn)
        .fetch_all(pool)
        .await
}

pub async fn for_conversation(
    pool: &SqlitePool,
    user: &str,
    conversation: &str,
    before: i64,
    limit: i64,
) -> Result<Vec<TurnInstruction>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{RECEIPTS} AND c.id=? AND i.seq < ? ORDER BY i.seq DESC LIMIT ?"
    ))
    .bind(user)
    .bind(conversation)
    .bind(before)
    .bind(limit)
    .fetch_all(pool)
    .await
}

pub async fn pending(
    pool: &SqlitePool,
    user: &str,
    turn: &str,
) -> Result<Vec<TurnInstruction>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{RECEIPTS} AND t.id=? AND i.status='pending' ORDER BY i.seq"
    ))
    .bind(user)
    .bind(turn)
    .fetch_all(pool)
    .await
}

pub async fn hash(
    db: &mut SqliteConnection,
    turn: &str,
    client: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT request_hash FROM turn_instructions WHERE turn_id=? AND client_msg_id=?",
    )
    .bind(turn)
    .bind(client)
    .fetch_optional(db)
    .await
}

pub async fn receipt(
    db: &mut SqliteConnection,
    user: &str,
    turn: &str,
    client: &str,
) -> Result<TurnInstruction, sqlx::Error> {
    sqlx::query_as(&format!("{RECEIPTS} AND t.id=? AND i.client_msg_id=?"))
        .bind(user)
        .bind(turn)
        .bind(client)
        .fetch_one(db)
        .await
}

pub async fn count(db: &mut SqliteConnection, turn: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM turn_instructions WHERE turn_id=?")
        .bind(turn)
        .fetch_one(db)
        .await
}

pub async fn insert(
    db: &mut SqliteConnection,
    turn: &str,
    client: &str,
    hash: &str,
    text: &str,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO turn_instructions(id,turn_id,client_msg_id,request_hash,text,status,reason,created_at)
                VALUES(?,?,?,?,?,?,?,?)")
        .bind(uuid::Uuid::new_v4().simple().to_string()).bind(turn).bind(client).bind(hash).bind(text)
        .bind(if reason.is_some() {"not_applied"} else {"pending"}).bind(reason).bind(super::now_iso())
        .execute(db).await?;
    Ok(())
}

pub async fn stage(
    db: &mut SqliteConnection,
    item: &TurnInstruction,
    step: i64,
    reason: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let changed = sqlx::query(
        "UPDATE turn_instructions SET status=?,reason=?,target_step=?
         WHERE seq=? AND turn_id=? AND status='pending'
           AND EXISTS (SELECT 1 FROM turns WHERE id=? AND status='running' AND cancel_requested=0)",
    )
    .bind(if reason.is_some() {
        "not_applied"
    } else {
        "sending"
    })
    .bind(reason)
    .bind(step)
    .bind(item.seq)
    .bind(&item.turn_id)
    .bind(&item.turn_id)
    .execute(db)
    .await?;
    Ok(changed.rows_affected() == 1)
}

pub async fn reject_context(pool: &SqlitePool, turn: &str, step: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE turn_instructions SET status='not_applied',reason='context_limit'
         WHERE turn_id=? AND target_step=? AND status='sending'",
    )
    .bind(turn)
    .bind(step)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn acknowledge(
    db: &mut SqliteConnection,
    item: &TurnInstruction,
    step: i64,
    seq: i64,
    now: &str,
) -> Result<(), sqlx::Error> {
    let changed = sqlx::query(
        "UPDATE turn_instructions SET status='applied',text=NULL,message_seq=?,applied_at=?
         WHERE seq=? AND turn_id=? AND target_step=? AND status='sending'",
    )
    .bind(seq)
    .bind(now)
    .bind(item.seq)
    .bind(&item.turn_id)
    .bind(step)
    .execute(db)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(sqlx::Error::RowNotFound);
    }
    Ok(())
}

pub async fn expire_disabled(pool: &SqlitePool, config: &Config) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE turn_instructions SET status='not_applied',reason='disabled'
         WHERE status='pending' AND (?=0 OR (?=0 AND EXISTS(
           SELECT 1 FROM turns t WHERE t.id=turn_instructions.turn_id
           AND t.user_id NOT IN (SELECT value FROM json_each(?)))))",
    )
    .bind(config.turn_instructions_enabled)
    .bind(config.turn_instructions_user_ids.is_empty())
    .bind(sqlx::types::Json(&config.turn_instructions_user_ids))
    .execute(pool)
    .await?;
    Ok(())
}
