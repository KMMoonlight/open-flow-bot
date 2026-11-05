//! 持久化层的状态枚举。
//!
//! 库里仍然是 `TEXT` 列（不改 schema），但 Rust 侧只认枚举：拼错状态名会在
//! 编译期失败，而不是在某个 `WHERE status = ...` 上静默不命中。
//!
//! 两个数据库层面的耦合必须保持同步，改名字一并改迁移：
//!
//! * `idx_turns_one_active`（`0002_single_active_turn.sql`）是按
//!   `'queued' / 'running' / 'waiting_approval'` 三个字面量建的**部分唯一索引**；
//! * `0045_normalize_status.sql` 会把历史遗留的未知值归一到合法状态，因为
//!   `sqlx::Type` 解码遇到未知字符串会让整行读取失败。

use serde::{Deserialize, Serialize};

/// 一次 turn 的生命周期状态。
///
/// `queued → running → (waiting_approval → running)* → completed | failed |
/// cancelled | interrupted`。活跃状态是 `queued` / `running` / `waiting_approval`，
/// 其余为终态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Queued,
    Running,
    WaitingApproval,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl TurnStatus {
    /// 所有变体。新增状态时会顺手看到这里，提醒同步 SQL 谓词、迁移与测试。
    pub const ALL: [Self; 7] = [
        Self::Queued,
        Self::Running,
        Self::WaitingApproval,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
        Self::Interrupted,
    ];

    /// 数据库里的字面量。SQL 里要用状态时用这个，不要在别处手打字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    /// 终态：不会再自动流转，也不该被调度器重新拉起来。
    ///
    /// 用穷尽 `match` 而不是 `matches!`：新增变体时编译器会强制你给它分类，
    /// 不会静默落进"非终态"。
    pub fn is_terminal(self) -> bool {
        match self {
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted => true,
            Self::Queued | Self::Running | Self::WaitingApproval => false,
        }
    }

    /// 活跃状态：占着会话的"单活跃 turn"唯一索引。
    pub fn is_active(self) -> bool {
        match self {
            Self::Queued | Self::Running | Self::WaitingApproval => true,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted => false,
        }
    }
}

impl std::fmt::Display for TurnStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 审批请求的状态。`decision` 另存用户选择（allow / deny / skip），与这里的
/// 生命周期状态是两回事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Allowed,
    Denied,
    /// `ask_user` 澄清被用户跳过（只对追问类审批有意义）。
    Skipped,
    Cancelled,
    Expired,
}

impl ApprovalStatus {
    pub const ALL: [Self; 6] = [
        Self::Pending,
        Self::Allowed,
        Self::Denied,
        Self::Skipped,
        Self::Cancelled,
        Self::Expired,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Skipped => "skipped",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }

    /// 已经有人（或超时）做过决定。
    pub fn is_settled(self) -> bool {
        match self {
            Self::Pending => false,
            Self::Allowed | Self::Denied | Self::Skipped | Self::Cancelled | Self::Expired => true,
        }
    }
}

impl std::fmt::Display for ApprovalStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn memory_pool() -> sqlx::SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    /// 写路径（`as_str`）与读路径（`#[sqlx(Type)]` 生成的 `rename_all`）必须是
    /// 同一份事实。改变体名或改 `rename_all` 会让"写进去正常、读出来失败"，这条
    /// 测试两个方向都过一遍 sqlite。
    #[tokio::test]
    async fn enum_round_trips_through_sqlite_text() {
        let pool = memory_pool().await;
        sqlx::query("CREATE TABLE round_trip(k TEXT PRIMARY KEY, status TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();

        for (index, status) in TurnStatus::ALL.iter().enumerate() {
            let key = format!("t{index}");
            sqlx::query("INSERT INTO round_trip(k, status) VALUES(?, ?)")
                .bind(&key)
                .bind(*status)
                .execute(&pool)
                .await
                .unwrap();
            let raw: String = sqlx::query_scalar("SELECT status FROM round_trip WHERE k = ?")
                .bind(&key)
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(&raw, status.as_str(), "编码出来的字面量与 as_str 不一致");
            let decoded: TurnStatus =
                sqlx::query_scalar("SELECT status FROM round_trip WHERE k = ?")
                    .bind(&key)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(decoded, *status, "解码回来的变体与原值不一致");
        }

        for (index, status) in ApprovalStatus::ALL.iter().enumerate() {
            let key = format!("a{index}");
            sqlx::query("INSERT INTO round_trip(k, status) VALUES(?, ?)")
                .bind(&key)
                .bind(*status)
                .execute(&pool)
                .await
                .unwrap();
            let raw: String = sqlx::query_scalar("SELECT status FROM round_trip WHERE k = ?")
                .bind(&key)
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(&raw, status.as_str());
            let decoded: ApprovalStatus =
                sqlx::query_scalar("SELECT status FROM round_trip WHERE k = ?")
                    .bind(&key)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(decoded, *status);
        }
    }

    /// 枚举名必须与部分唯一索引谓词逐字一致：改名字会让"一个会话一个活跃 turn"
    /// 失效。
    ///
    /// 只在 `CREATE UNIQUE INDEX` 之后切片：文件前半段的 `UPDATE` 语句里也有同样
    /// 三个字面量，整文件 `contains` 会让这条断言形同虚设。
    #[test]
    fn active_statuses_match_the_partial_unique_index() {
        let migration = include_str!("../../migrations/0002_single_active_turn.sql");
        let index_at = migration
            .find("CREATE UNIQUE INDEX")
            .expect("0002 应当创建 idx_turns_one_active");
        let index_definition = &migration[index_at..];
        for status in TurnStatus::ALL {
            if status.is_active() {
                assert!(
                    index_definition.contains(&format!("'{}'", status.as_str())),
                    "{} 没有出现在 idx_turns_one_active 的定义里",
                    status.as_str()
                );
            } else {
                assert!(
                    !index_definition.contains(&format!("'{}'", status.as_str())),
                    "{} 不应该出现在 idx_turns_one_active 的定义里",
                    status.as_str()
                );
            }
        }
        assert!(index_definition.contains("idx_turns_one_active"));
    }

    /// 终态与活跃状态必须互斥且覆盖全部变体。
    #[test]
    fn every_status_is_either_active_or_terminal() {
        for status in TurnStatus::ALL {
            assert_ne!(
                status.is_active(),
                status.is_terminal(),
                "{} 的分类自相矛盾",
                status.as_str()
            );
        }
    }

    /// `0045_normalize_status.sql` 是"枚举外的脏值"的唯一兜底：把未知状态归一
    /// 成合法值，同时不能碰任何合法状态，否则升级会静默改写数据。
    #[tokio::test]
    async fn normalization_migration_only_rewrites_unknown_values() {
        let pool = memory_pool().await;
        // sqlx 默认打开外键（turns → conversations），且 `idx_turns_one_active`
        // 让同一会话只能有一个活跃 turn：每个状态各配一个会话。
        let conversation = "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, 'user', 'bot', 'title', 'now', 'now')";
        let turn = "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, origin, created_at) VALUES(?, ?, 'user', 'bot', ?, 'interactive', 'now')";
        for status in TurnStatus::ALL {
            let key = status.as_str();
            sqlx::query(conversation)
                .bind(format!("c-{key}"))
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query(turn)
                .bind(format!("t-{key}"))
                .bind(format!("c-{key}"))
                .bind(key)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query(conversation)
            .bind("c-weird")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(turn)
            .bind("t-weird")
            .bind("c-weird")
            .bind("weird")
            .execute(&pool)
            .await
            .unwrap();

        let approval = "INSERT INTO approvals(id, turn_id, tool_call_id, tool_name, action_json, status, expires_at, created_at) VALUES(?, 't-queued', 'call', 'shell', '{}', ?, 'later', 'now')";
        for status in ApprovalStatus::ALL {
            sqlx::query(approval)
                .bind(format!("a-{}", status.as_str()))
                .bind(status.as_str())
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query(approval)
            .bind("a-weird")
            .bind("weird")
            .execute(&pool)
            .await
            .unwrap();

        let migration = include_str!("../../migrations/0045_normalize_status.sql");
        for statement in migration.split(";\n") {
            let statement = statement
                .lines()
                .filter(|line| !line.trim_start().starts_with("--"))
                .collect::<Vec<_>>()
                .join("\n");
            if statement.trim().is_empty() {
                continue;
            }
            sqlx::query(&statement).execute(&pool).await.unwrap();
        }

        // 脏值被归一。
        let unknown_turn: String =
            sqlx::query_scalar("SELECT status FROM turns WHERE id = 't-weird'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(unknown_turn, TurnStatus::Interrupted.as_str());
        let unknown_approval: String =
            sqlx::query_scalar("SELECT status FROM approvals WHERE id = 'a-weird'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(unknown_approval, ApprovalStatus::Cancelled.as_str());

        // 合法值一个都不动。
        for status in TurnStatus::ALL {
            let stored: String = sqlx::query_scalar("SELECT status FROM turns WHERE id = ?")
                .bind(format!("t-{}", status.as_str()))
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(stored, status.as_str());
        }
        for status in ApprovalStatus::ALL {
            let stored: String = sqlx::query_scalar("SELECT status FROM approvals WHERE id = ?")
                .bind(format!("a-{}", status.as_str()))
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(stored, status.as_str());
        }
    }
}
