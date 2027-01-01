use super::model_budget::Policy;
use anyhow::{Result, ensure};
use sqlx::SqlitePool;
use std::{collections::HashMap, time::Duration};

#[derive(Clone)]
pub(crate) struct Limits {
    money: i64,
    seconds: i64,
    tools: HashMap<String, i64>,
    repeat: usize,
}

impl Limits {
    pub fn read() -> Result<Self> {
        let number = |key: &str, default: i64| -> Result<i64> {
            let raw = std::env::var(key).unwrap_or_default();
            let n = if raw.trim().is_empty() {
                default
            } else {
                raw.trim().parse()?
            };
            ensure!((0..=1_000_000_000_000).contains(&n), "{key} out of range");
            Ok(n)
        };
        let money = number("TASK_MAX_MICRO_USD", 0)?;
        let seconds = number("TASK_MAX_SECONDS", 0)?;
        let repeat = number("TASK_REPEAT_LIMIT", 3)? as usize;
        let raw = std::env::var("TASK_TOOL_LIMITS").unwrap_or_default();
        let tools: HashMap<String, i64> = if raw.trim().is_empty() {
            HashMap::new()
        } else {
            serde_json::from_str(&raw)?
        };
        ensure!(
            tools.values().all(|v| *v >= 0) && (repeat == 0 || (2..=100).contains(&repeat)),
            "invalid TASK_TOOL_LIMITS or TASK_REPEAT_LIMIT"
        );
        let policy = Policy::read()?;
        ensure!(
            money == 0
                || (policy.input > 0
                    && policy.output > 0
                    && (1..=1_000_000).contains(&policy.max_output)),
            "configure model input and output rates and an output cap for TASK_MAX_MICRO_USD"
        );
        Ok(Self {
            money,
            seconds,
            tools,
            repeat,
        })
    }
}

#[derive(Clone)]
pub(crate) struct Task {
    db: SqlitePool,
    root: String,
    started: i64,
    limits: Limits,
}

tokio::task_local! {
    pub(crate) static CURRENT:Task;
}

pub(crate) fn current() -> Option<Task> {
    CURRENT.try_with(Clone::clone).ok()
}

impl Task {
    pub async fn open(db: &SqlitePool, turn: &str) -> Result<Self> {
        let root:String=sqlx::query_scalar("WITH RECURSIVE family(id,depth) AS (
            SELECT ?,0 UNION ALL SELECT p.id,f.depth+1 FROM family f JOIN subagent_runs s ON s.child_turn_id=f.id
            JOIN turns p ON p.id=s.parent_turn_id AND p.user_id=s.user_id WHERE f.depth<32)
            SELECT id FROM family ORDER BY depth DESC LIMIT 1")
            .bind(turn).fetch_one(db).await?;
        let started=sqlx::query_scalar("INSERT INTO task_budgets(root,started_ms) VALUES(?,?) ON CONFLICT(root) DO UPDATE SET root=excluded.root RETURNING started_ms")
            .bind(&root).bind(chrono::Utc::now().timestamp_millis()).fetch_one(db).await?;
        Ok(Self {
            db: db.clone(),
            root,
            started,
            limits: Limits::read()?,
        })
    }

    pub fn remaining(&self) -> Result<Duration> {
        if self.limits.seconds == 0 {
            return Ok(Duration::from_secs(315360000));
        }
        let left =
            self.started + self.limits.seconds * 1000 - chrono::Utc::now().timestamp_millis();
        ensure!(
            left > 0,
            "任务已达到 {} 秒时限，主任务和子任务共用该时限。",
            self.limits.seconds
        );
        Ok(Duration::from_millis(left as u64))
    }

    pub fn priced(&self) -> bool {
        self.limits.money > 0
    }

    pub async fn reserve(&self, amount: i64) -> Result<()> {
        self.remaining()?;
        let changed =
            sqlx::query("UPDATE task_budgets SET amount=amount+? WHERE root=? AND amount<=?")
                .bind(amount)
                .bind(&self.root)
                .bind(self.limits.money - amount)
                .execute(&self.db)
                .await?
                .rows_affected();
        ensure!(
            changed == 1,
            "任务模型费用余额不足，主任务和子任务共用 {:.6} 美元上限。",
            self.limits.money as f64 / 1e6
        );
        Ok(())
    }

    pub async fn settle(&self, hold: i64, actual: i64) -> Result<()> {
        sqlx::query("UPDATE task_budgets SET amount=amount-?+? WHERE root=?")
            .bind(hold)
            .bind(actual)
            .bind(&self.root)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn tool(&self, name: &str) -> Result<()> {
        self.remaining()?;
        if self.limits.tools.is_empty() {
            return Ok(());
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let calls: i64 = sqlx::query_scalar(
            "UPDATE task_budgets SET calls=calls+1 WHERE root=? RETURNING calls",
        )
        .bind(&self.root)
        .fetch_one(&mut *tx)
        .await?;
        let count:i64=sqlx::query_scalar("INSERT INTO task_tool_counts VALUES(?,?,1) ON CONFLICT(root,name) DO UPDATE SET used=used+1 RETURNING used")
            .bind(&self.root).bind(name).fetch_one(&mut *tx).await?;
        if let Some(cap) = self.limits.tools.get("*") {
            ensure!(calls <= *cap, "任务已达到工具调用总上限 {cap} 次。")
        }
        if let Some(cap) = self.limits.tools.get(name) {
            ensure!(count <= *cap, "任务已达到 {name} 调用上限 {cap} 次。")
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn check(&self, turn: &str) -> Result<()> {
        self.remaining()?;
        let n = self.limits.repeat;
        if n == 0 {
            return Ok(());
        }
        let recent:Vec<(Option<String>,String)>=sqlx::query_as("SELECT fingerprint,target FROM tool_runs WHERE turn_id=? AND status NOT IN ('pending','started') ORDER BY step DESC,ordinal DESC LIMIT ?")
            .bind(turn).bind((n*4) as i64).fetch_all(&self.db).await?;
        for size in 1..=4 {
            if recent.len() >= size * n
                && recent[..size].iter().all(|(f, _)| f.is_some())
                && recent[..size * n]
                    .chunks_exact(size)
                    .all(|chunk| chunk == &recent[..size])
            {
                let targets = recent[..size]
                    .iter()
                    .rev()
                    .map(|(_, t)| t.as_str())
                    .collect::<Vec<_>>()
                    .join("、");
                anyhow::bail!(
                    "已连续 {n} 次得到相同结果，已停止重复调用。已查过 {targets}。请补充新的条件后继续。"
                )
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn siblings_and_retries_compete_for_one_reservation() {
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(dir.path().join("limits.db"))
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO conversations(id,user_id,bot_id,title,created_at,updated_at) VALUES('c','u','b','','','')").execute(&db).await.unwrap();
        for id in ["main", "child"] {
            sqlx::query("INSERT INTO turns(id,conversation_id,user_id,bot_id,origin,status,created_at) VALUES(?,'c','u','b','interactive','completed','')").bind(id).execute(&db).await.unwrap();
        }
        let mut first = Task::open(&db, "main").await.unwrap();
        first.limits.money = 100;
        first.limits.tools.insert("shell".into(), 1);
        sqlx::query("INSERT INTO subagent_runs(id,user_id,bot_id,parent_conversation_id,child_conversation_id,child_turn_id,parent_turn_id,depth,goal,status,created_at) VALUES('r','u','b','c','c','child','main',1,'test','running','')").execute(&db).await.unwrap();
        let mut second = Task::open(&db, "child").await.unwrap();
        assert_eq!(second.root, first.root);
        second.limits = first.limits.clone();
        let (a, b) = tokio::join!(first.reserve(70), second.reserve(70));
        assert_ne!(a.is_ok(), b.is_ok());
        first.settle(70, 30).await.unwrap();
        second.reserve(70).await.unwrap();
        assert!(first.reserve(1).await.is_err());
        let (a, b) = tokio::join!(first.tool("shell"), second.tool("shell"));
        assert_ne!(a.is_ok(), b.is_ok());
        first.limits.seconds = 1;
        first.started -= 2000;
        assert!(first.tool("glob").await.is_err());
    }
}
