use std::sync::Arc;

use chrono::Utc;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::agent::runtime::{AgentRuntime, TurnRow};
use crate::config::Config;
use crate::db::now_iso;
use crate::services::skills::SkillStore;

use super::jobs::{self, JobRow};

pub struct Scheduler {
    db: SqlitePool,
    runtime: Arc<AgentRuntime>,
    config: Arc<Config>,
    lock: Mutex<()>,
}

impl Scheduler {
    pub fn new(db: SqlitePool, runtime: Arc<AgentRuntime>, config: Arc<Config>) -> Arc<Self> {
        Arc::new(Self {
            db,
            runtime,
            config,
            lock: Mutex::new(()),
        })
    }

    pub async fn start(self: &Arc<Self>) {
        let scheduler = self.clone();
        tokio::spawn(async move {
            let interval = scheduler.config.scheduler_interval_seconds.max(5);
            loop {
                if let Err(error) = scheduler.tick().await {
                    tracing::error!(%error, "scheduler tick failed");
                }
                tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
            }
        });
    }

    pub async fn tick(&self) -> anyhow::Result<Vec<serde_json::Value>> {
        let due: Vec<JobRow> = sqlx::query_as(
            "SELECT * FROM jobs WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ? ORDER BY next_run_at ASC",
        )
        .bind(now_iso())
        .fetch_all(&self.db)
        .await?;
        let mut runs = vec![];
        for job in due {
            if let Some(run) = self.run_job(&job.id, "schedule").await? {
                runs.push(run);
            }
        }
        Ok(runs)
    }

    pub async fn run_job(
        &self,
        job_id: &str,
        trigger: &str,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        let _guard = self.lock.lock().await;
        let job: Option<JobRow> = sqlx::query_as("SELECT * FROM jobs WHERE id = ?")
            .bind(job_id)
            .fetch_optional(&self.db)
            .await?;
        let Some(job) = job else { return Ok(None) };
        if trigger == "schedule" && job.enabled == 0 {
            return Ok(None);
        }

        let run_id = uuid::Uuid::new_v4().simple().to_string();
        let started = now_iso();
        sqlx::query(
            "INSERT INTO job_runs(id, job_id, status, trigger, started_at) VALUES(?, ?, 'running', ?, ?)",
        )
        .bind(&run_id)
        .bind(&job.id)
        .bind(trigger)
        .bind(&started)
        .execute(&self.db)
        .await?;
        sqlx::query(
            "UPDATE jobs SET last_status = 'running', last_run_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&started)
        .bind(&started)
        .bind(&job.id)
        .execute(&self.db)
        .await?;

        let result = self.execute_job(&job, &run_id, &started).await;
        match result {
            Ok((status, output, turn_id)) => {
                sqlx::query(
                    "UPDATE job_runs SET status = ?, turn_id = ?, finished_at = ?, output = ? WHERE id = ?",
                )
                .bind(&status)
                .bind(&turn_id)
                .bind(now_iso())
                .bind(output.chars().take(20_000).collect::<String>())
                .bind(&run_id)
                .execute(&self.db)
                .await?;
                self.advance(&job, &status).await?;
            }
            Err(error) => {
                sqlx::query(
                    "UPDATE job_runs SET status = 'failed', finished_at = ?, error = ? WHERE id = ?",
                )
                .bind(now_iso())
                .bind(format!("{error}").chars().take(2000).collect::<String>())
                .bind(&run_id)
                .execute(&self.db)
                .await?;
                self.advance(&job, "failed").await?;
            }
        }

        #[derive(sqlx::FromRow)]
        struct RunRow {
            id: String,
            job_id: String,
            status: String,
            turn_id: Option<String>,
            trigger: String,
            started_at: String,
            finished_at: Option<String>,
            output: Option<String>,
            error: Option<String>,
        }
        let run: Option<RunRow> = sqlx::query_as(
            "SELECT id, job_id, status, turn_id, trigger, started_at, finished_at, output, error FROM job_runs WHERE id = ?",
        )
        .bind(&run_id)
        .fetch_optional(&self.db)
        .await?;
        Ok(run.map(|row| {
            serde_json::json!({
                "id": row.id,
                "job_id": row.job_id,
                "status": row.status,
                "turn_id": row.turn_id,
                "trigger": row.trigger,
                "started_at": row.started_at,
                "finished_at": row.finished_at,
                "output": row.output,
                "error": row.error,
            })
        }))
    }

    async fn execute_job(
        &self,
        job: &JobRow,
        run_id: &str,
        started: &str,
    ) -> anyhow::Result<(String, String, String)> {
        let conversation_id = self.conversation_for(job).await?;
        let skills: Vec<String> = serde_json::from_str(&job.skills_json).unwrap_or_default();
        let skill_context = SkillStore::new(self.config.skills_dir()).context_for(&skills);
        let prompt = if skill_context.trim().is_empty() {
            job.prompt.clone()
        } else {
            format!("{}\n\n## Attached skills\n{skill_context}", job.prompt)
        };
        let turn_id = uuid::Uuid::new_v4().simple().to_string();
        sqlx::query(
            "INSERT INTO turns(id, conversation_id, status, client_msg_id, created_at) VALUES(?, ?, 'queued', ?, ?)",
        )
        .bind(&turn_id)
        .bind(&conversation_id)
        .bind(format!("job:{}:{run_id}", job.id))
        .bind(started)
        .execute(&self.db)
        .await?;
        let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(&turn_id)
            .fetch_one(&self.db)
            .await?;
        self.runtime.append_user_message(&turn, &prompt).await?;
        if let Err(error) = self.runtime.run_turn(&turn_id).await {
            return Err(error);
        }
        let final_turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(&turn_id)
            .fetch_one(&self.db)
            .await?;
        let output: Option<String> = sqlx::query_scalar(
            "SELECT content FROM messages WHERE conversation_id = ? AND role = 'assistant' ORDER BY seq DESC LIMIT 1",
        )
        .bind(&conversation_id)
        .fetch_optional(&self.db)
        .await?;
        Ok((final_turn.status, output.unwrap_or_default(), turn_id))
    }

    async fn conversation_for(&self, job: &JobRow) -> anyhow::Result<String> {
        if let Some(conversation_id) = &job.conversation_id {
            let exists: Option<(String,)> =
                sqlx::query_as("SELECT id FROM conversations WHERE id = ?")
                    .bind(conversation_id)
                    .fetch_optional(&self.db)
                    .await?;
            if exists.is_some() {
                return Ok(conversation_id.clone());
            }
        }
        let conversation_id = uuid::Uuid::new_v4().simple().to_string();
        let created = now_iso();
        let title = format!("{} · {}", job.name, Utc::now().format("%Y-%m-%d %H:%M"));
        sqlx::query(
            "INSERT INTO conversations(id, title, created_at, updated_at) VALUES(?, ?, ?, ?)",
        )
        .bind(&conversation_id)
        .bind(title.chars().take(200).collect::<String>())
        .bind(&created)
        .bind(&created)
        .execute(&self.db)
        .await?;
        Ok(conversation_id)
    }

    async fn advance(&self, job: &JobRow, status: &str) -> anyhow::Result<()> {
        let next = if job.kind == "once" {
            None
        } else {
            jobs::next_for_job(job, Utc::now()).ok().flatten()
        };
        let enabled = job.enabled != 0 && next.is_some();
        sqlx::query(
            "UPDATE jobs SET last_status = ?, next_run_at = ?, enabled = ?, updated_at = ? WHERE id = ?",
        )
        .bind(status)
        .bind(next.map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)))
        .bind(if enabled { 1 } else { 0 })
        .bind(now_iso())
        .bind(&job.id)
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
