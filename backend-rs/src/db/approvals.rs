use sqlx::SqlitePool;

use super::models::{APPROVAL_COLUMNS, ApprovalRow};

#[derive(Clone, Debug, serde::Serialize, ts_rs::TS)]
pub struct ApprovalReceipt {
    pub id: String,
    pub status: String,
}

pub(crate) async fn receipts(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
    seqs: &[i64],
) -> Result<std::collections::HashMap<i64, ApprovalReceipt>, sqlx::Error> {
    if seqs.is_empty() {
        return Ok(Default::default());
    }
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT m.seq,a.id,a.status FROM messages m JOIN approval_history a
           ON a.turn_id=m.turn_id AND a.tool_call_id=m.tool_call_id
         JOIN turns t ON t.id=a.turn_id AND t.conversation_id=m.conversation_id
         WHERE a.user_id=? AND m.conversation_id=? AND m.seq IN (SELECT value FROM json_each(?))
           AND m.role='tool' AND a.status<>'pending' ORDER BY a.created_at,a.id",
    )
    .bind(user)
    .bind(conversation)
    .bind(sqlx::types::Json(seqs))
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(seq, id, status)| (seq, ApprovalReceipt { id, status }))
        .collect())
}

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
    status: Option<&str>,
    turn_id: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<ApprovalRow>, sqlx::Error> {
    let source = if status == Some("pending") {
        "actionable_approvals"
    } else {
        "approval_history"
    };
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
        "SELECT {APPROVAL_COLUMNS} FROM {source} WHERE user_id="
    ));
    query.push_bind(user_id);
    if let Some(status) = status {
        query.push(" AND status=").push_bind(status);
    }
    if let Some(id) = turn_id {
        query.push(" AND turn_id=").push_bind(id);
    }
    query
        .push(" ORDER BY created_at DESC,id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    query.build_query_as().fetch_all(pool).await
}

pub async fn find_for_user(
    pool: &SqlitePool,
    approval_id: &str,
    user_id: &str,
) -> Result<Option<ApprovalRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM approval_history WHERE id = ? AND user_id = ?"
    ))
    .bind(approval_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn decide(
    pool: &SqlitePool,
    approval_id: &str,
    user_id: &str,
    status: &str,
    decision: &str,
    answer: Option<&str>,
    decided_at: &str,
    guard: Option<(&crate::auth::Device, &ApprovalRow)>,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let result = sqlx::query(
        "UPDATE approvals SET status = ?, decision = ?, answer = ?, decided_at = ? \
         WHERE id = ? AND status = 'pending' \
           AND turn_id IN (SELECT t.id FROM turns t JOIN users u ON u.id=t.user_id WHERE t.user_id=?6 AND u.disabled_at IS NULL AND t.cancel_requested=0 AND t.status='waiting_approval')
           AND julianday(expires_at)>julianday('now') AND (?7 IS NULL OR
            (EXISTS (SELECT 1 FROM devices WHERE id=?7 AND user_id=?6 AND token_hash=?13 AND revoked_at IS NULL)
            AND action_json=?8 AND tool_call_id=?9 AND expires_at=?10 AND turn_id=?11 AND tool_name=?12))",
    )
    .bind(status)
    .bind(decision)
    .bind(answer)
    .bind(decided_at)
    .bind(approval_id)
    .bind(user_id)
    .bind(guard.map(|(d,_)|&d.id)).bind(guard.map(|(_,r)|&r.action_json)).bind(guard.map(|(_,r)|&r.tool_call_id))
    .bind(guard.map(|(_,r)|&r.expires_at)).bind(guard.map(|(_,r)|&r.turn_id)).bind(guard.map(|(_,r)|&r.tool_name))
    .bind(guard.map(|(d,_)|&d.token_hash))
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        return Ok(false);
    }
    if decision == "allow_always" {
        let row = guard.ok_or(sqlx::Error::RowNotFound)?.1;
        let action =
            serde_json::from_str(&row.action_json).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
        let key = crate::agent::policy::approval_allow_key(&row.tool_name, &action)
            .ok_or(sqlx::Error::RowNotFound)?;
        let existing: Option<sqlx::types::Json<Vec<String>>> = sqlx::query_scalar(
            "SELECT value FROM user_settings WHERE user_id=? AND key='always_allow_commands'",
        )
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?;
        let mut rules = existing.map(|j| j.0).unwrap_or_default();
        if !rules.contains(&key) {
            rules.push(key);
            super::settings::set(
                &mut *tx,
                user_id,
                "always_allow_commands",
                &serde_json::json!(rules).to_string(),
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn reload(pool: &SqlitePool, approval_id: &str) -> Result<ApprovalRow, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE id = ?"
    ))
    .bind(approval_id)
    .fetch_one(pool)
    .await
}

pub async fn cancel_pending_for_turn(pool: &SqlitePool, turn_id: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
    )
    .bind(turn_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

pub async fn pending_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<ApprovalRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM actionable_approvals WHERE user_id=? ORDER BY created_at DESC,id DESC"
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn for_turn(pool: &SqlitePool, turn_id: &str) -> Result<Vec<ApprovalRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM approvals WHERE turn_id = ?",
        crate::db::models::APPROVAL_COLUMNS
    ))
    .bind(turn_id)
    .fetch_all(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        (dir, pool)
    }

    async fn seed_turn(pool: &SqlitePool, turn_id: &str, user_id: &str) {
        sqlx::query(
            "INSERT INTO users(id, name, role, created_at) VALUES(?, ?, 'user', '2024-01-01T00:00:00Z')",
        )
        .bind(user_id)
        .bind(user_id)
        .execute(pool)
        .await
        .ok();
        sqlx::query(
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) \
             VALUES('c-1', ?, 'bot-default', 't', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z')",
        )
        .bind(user_id)
        .execute(pool)
        .await
        .ok();
        sqlx::query(
            "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, created_at) \
             VALUES(?, 'c-1', ?, 'bot-default', 'waiting_approval', '2024-01-01T00:00:00Z')",
        )
        .bind(turn_id)
        .bind(user_id)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO approvals(id, turn_id, tool_call_id, tool_name, action_json, status, expires_at, created_at) \
             VALUES(?, ?, 'call-1', 'shell', '{}', 'pending', '2099-01-01T00:00:00Z', '2024-01-01T00:00:00Z')",
        )
        .bind(format!("a-{turn_id}"))
        .bind(turn_id)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn rotating_the_same_device_invalidates_a_previously_authenticated_reply() {
        let (_dir, pool) = pool().await;
        seed_turn(&pool, "t-1", "u-1").await;
        db::devices::create(&pool, "phone", "u-1", "Phone", "web", "old", "t")
            .await
            .unwrap();
        let old = db::devices::find(&pool, "phone").await.unwrap();
        let row = reload(&pool, "a-t-1").await.unwrap();
        assert!(
            db::devices::rotate_token(&pool, "phone", "u-1", "fresh", "t")
                .await
                .unwrap()
        );
        let fresh = db::devices::find(&pool, "phone").await.unwrap();
        for (device, expected) in [(&old, false), (&fresh, true)] {
            assert_eq!(
                db::devices::current_in(&mut pool.acquire().await.unwrap(), device)
                    .await
                    .unwrap(),
                expected
            );
            let won = decide(
                &pool,
                &row.id,
                "u-1",
                "allowed",
                "allow_once",
                None,
                "now",
                Some((device, &row)),
            )
            .await
            .unwrap();
            assert_eq!(won, expected);
        }
    }

    #[tokio::test]
    async fn ownership_follows_the_turn_and_guards_the_update() {
        let (_dir, pool) = pool().await;
        seed_turn(&pool, "t-1", "u-1").await;

        assert!(
            find_for_user(&pool, "a-t-1", "u-1")
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            find_for_user(&pool, "a-t-1", "u-2")
                .await
                .unwrap()
                .is_none()
        );

        assert!(
            !decide(
                &pool,
                "a-t-1",
                "u-2",
                "allowed",
                "allow_once",
                None,
                "2024-01-02T00:00:00Z",
                None
            )
            .await
            .unwrap()
        );
        assert!(
            decide(
                &pool,
                "a-t-1",
                "u-1",
                "allowed",
                "allow_once",
                None,
                "2024-01-02T00:00:00Z",
                None
            )
            .await
            .unwrap()
        );
        assert!(
            !decide(
                &pool,
                "a-t-1",
                "u-1",
                "denied",
                "deny",
                None,
                "2024-01-03T00:00:00Z",
                None
            )
            .await
            .unwrap()
        );
        assert_eq!(
            reload(&pool, "a-t-1").await.unwrap().status.as_str(),
            "allowed"
        );
    }
}
