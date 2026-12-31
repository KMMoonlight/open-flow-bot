use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Queued,
    Running,
    WaitingApproval,
    Paused,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl TurnStatus {
    pub const ALL: [Self; 8] = [
        Self::Queued,
        Self::Running,
        Self::WaitingApproval,
        Self::Paused,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
        Self::Interrupted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn is_terminal(self) -> bool {
        match self {
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted => true,
            Self::Queued | Self::Running | Self::WaitingApproval | Self::Paused => false,
        }
    }

    pub fn is_active(self) -> bool {
        match self {
            Self::Queued | Self::Running | Self::WaitingApproval | Self::Paused => true,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted => false,
        }
    }
}

impl std::fmt::Display for TurnStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Allowed,
    Denied,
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

    #[test]
    fn active_statuses_match_the_partial_unique_index() {
        let migration = include_str!("../../migrations/0049_turn_pause.sql");
        let index_at = migration
            .find("CREATE UNIQUE INDEX")
            .expect("0049 应当创建 idx_turns_one_active");
        let index_definition = migration[index_at..].split(';').next().unwrap();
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

    #[tokio::test]
    async fn normalization_migration_only_rewrites_unknown_values() {
        let pool = memory_pool().await;
        let conversation = "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, 'user', 'bot', 'title', 'now', 'now')";
        let turn = "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, origin, created_at) VALUES(?, ?, 'user', 'bot', ?, 'interactive', 'now')";
        let historical = TurnStatus::ALL
            .into_iter()
            .filter(|s| *s != TurnStatus::Paused);
        for status in historical.clone() {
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

        for status in historical {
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
