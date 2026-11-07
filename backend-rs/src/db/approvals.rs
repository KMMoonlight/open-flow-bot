//! `approvals` 表的读写。
//!
//! 审批表**没有 `user_id` 列**——归属跟着它所属的 turn 走。所以每条查询都带
//! `turn_id IN (SELECT id FROM turns WHERE user_id = ?)`，包括那条 `UPDATE`：
//! 只在前面 fetch 过一次就更新是不够的，中间那一层归属必须在写语句里再确认一次。
//!
//! `decide` 的 `WHERE status = 'pending'` 是并发保护：两个客户端同时点同意，
//! 只有一个能改到，另一个 `rows_affected == 0`。

use sqlx::SqlitePool;

use super::models::{APPROVAL_COLUMNS, ApprovalRow};

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
    status: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<ApprovalRow>, sqlx::Error> {
    match status {
        Some(status) => {
            sqlx::query_as(&format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE status = ? \
                   AND turn_id IN (SELECT id FROM turns WHERE user_id = ?) \
                 ORDER BY created_at DESC LIMIT ? OFFSET ?"
            ))
            .bind(status)
            .bind(user_id)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await
        }
        None => {
            sqlx::query_as(&format!(
                "SELECT {APPROVAL_COLUMNS} FROM approvals \
                 WHERE turn_id IN (SELECT id FROM turns WHERE user_id = ?) \
                 ORDER BY created_at DESC LIMIT ? OFFSET ?"
            ))
            .bind(user_id)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await
        }
    }
}

pub async fn find_for_user(
    pool: &SqlitePool,
    approval_id: &str,
    user_id: &str,
) -> Result<Option<ApprovalRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE id = ? \
           AND turn_id IN (SELECT id FROM turns WHERE user_id = ?)"
    ))
    .bind(approval_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// 落定一个审批。返回 `false` 表示它不存在、不属于该用户，或已经不是 pending。
#[allow(clippy::too_many_arguments)]
pub async fn decide(
    pool: &SqlitePool,
    approval_id: &str,
    user_id: &str,
    status: &str,
    decision: &str,
    answer: Option<&str>,
    decided_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE approvals SET status = ?, decision = ?, answer = ?, decided_at = ? \
         WHERE id = ? AND status = 'pending' \
           AND turn_id IN (SELECT id FROM turns WHERE user_id = ?)",
    )
    .bind(status)
    .bind(decision)
    .bind(answer)
    .bind(decided_at)
    .bind(approval_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// 重新读一行（决策之后回传给客户端用）。
pub async fn reload(pool: &SqlitePool, approval_id: &str) -> Result<ApprovalRow, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE id = ?"
    ))
    .bind(approval_id)
    .fetch_one(pool)
    .await
}

/// 取消某个 turn 下所有待审批（turn 被取消时用）。
pub async fn cancel_pending_for_turn(pool: &SqlitePool, turn_id: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
    )
    .bind(turn_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// 该用户所有待审批（同步端点用）。
pub async fn pending_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<ApprovalRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE status = 'pending' \
           AND turn_id IN (SELECT id FROM turns WHERE user_id = ?) ORDER BY created_at DESC"
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// 某个 turn 的全部审批记录（不筛状态）。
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
             VALUES(?, 'c-1', ?, 'bot-default', 'running', '2024-01-01T00:00:00Z')",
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
    async fn ownership_follows_the_turn_and_guards_the_update() {
        let (_dir, pool) = pool().await;
        seed_turn(&pool, "t-1", "u-1").await;

        assert!(
            find_for_user(&pool, "a-t-1", "u-1")
                .await
                .unwrap()
                .is_some()
        );
        // 别人的审批读不到
        assert!(
            find_for_user(&pool, "a-t-1", "u-2")
                .await
                .unwrap()
                .is_none()
        );

        // 写语句本身也带归属：仅靠前面那次 fetch 兜底是不够的。
        assert!(
            !decide(
                &pool,
                "a-t-1",
                "u-2",
                "allowed",
                "allow_once",
                None,
                "2024-01-02T00:00:00Z"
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
                "2024-01-02T00:00:00Z"
            )
            .await
            .unwrap()
        );
        // 已落定的审批不能再改（并发点同意时只有一个成功）。
        assert!(
            !decide(
                &pool,
                "a-t-1",
                "u-1",
                "denied",
                "deny",
                None,
                "2024-01-03T00:00:00Z"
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
