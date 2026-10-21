use std::sync::Arc;

use chrono::{Duration, Utc};
use futures_util::StreamExt;
use sqlx::SqlitePool;

use crate::agent::executor_client::ExecutorClient;
use crate::agent::runtime::{AgentRuntime, TurnRow};
use crate::config::Config;
use crate::db::now_iso;
use crate::events::record_event;
use crate::services::audit;
use crate::services::skills::SkillStore;

use super::jobs::{self, JobRow};

pub struct Scheduler {
    db: SqlitePool,
    runtime: Arc<AgentRuntime>,
    config: Arc<Config>,
}

impl Scheduler {
    pub fn new(db: SqlitePool, runtime: Arc<AgentRuntime>, config: Arc<Config>) -> Arc<Self> {
        Arc::new(Self {
            db,
            runtime,
            config,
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
        let maintenance = self.clone();
        tokio::spawn(async move {
            loop {
                if let Err(error) = maintenance.retention().await {
                    tracing::error!(%error, "retention sweep failed");
                }
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        });
    }

    /// Delete data older than the configured retention windows. Runs in the
    /// background so long-lived deployments do not accumulate events, job
    /// ledgers and notifications forever.
    pub async fn retention(&self) -> anyhow::Result<()> {
        let now = Utc::now();
        let mut total = 0u64;
        let rules = [
            (
                "events",
                self.config.event_retention_days,
                "DELETE FROM events WHERE created_at < ?",
            ),
            (
                "job_runs",
                self.config.job_run_retention_days,
                "DELETE FROM job_runs WHERE finished_at IS NOT NULL AND finished_at < ?",
            ),
            (
                "subagent_runs",
                self.config.subagent_run_retention_days,
                "DELETE FROM subagent_runs WHERE status IN ('completed','failed','cancelled','interrupted') AND finished_at IS NOT NULL AND finished_at < ?",
            ),
            (
                "notifications",
                self.config.notification_retention_days,
                "DELETE FROM notifications WHERE created_at < ?",
            ),
            (
                "webhook_deliveries",
                self.config.webhook_delivery_retention_days,
                "DELETE FROM webhook_deliveries WHERE created_at < ?",
            ),
        ];
        for (name, days, statement) in rules {
            if days <= 0 {
                continue;
            }
            let cutoff =
                (now - Duration::days(days)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let result = sqlx::query(statement)
                .bind(&cutoff)
                .execute(&self.db)
                .await?;
            if result.rows_affected() > 0 {
                tracing::info!(
                    table = name,
                    rows = result.rows_affected(),
                    "retention sweep removed old rows"
                );
                total += result.rows_affected();
            }
        }
        if self.config.snapshot_retention_days > 0 {
            let cutoff = (now - Duration::days(self.config.snapshot_retention_days))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let users: Vec<(String,)> = sqlx::query_as("SELECT id FROM users")
                .fetch_all(&self.db)
                .await?;
            let executor = ExecutorClient::new(&self.config);
            for (user_id,) in users {
                match executor.snapshot_prune(&user_id, &cutoff).await {
                    Ok(value) => {
                        if value
                            .get("pruned")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0)
                            > 0
                        {
                            tracing::info!(user_id = %user_id, %value, "pruned workspace snapshots");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(user_id = %user_id, %error, "snapshot pruning failed");
                    }
                }
            }
        }
        if total > 0 {
            tracing::debug!(total, "retention sweep complete");
        }
        Ok(())
    }

    pub async fn tick(&self) -> anyhow::Result<Vec<serde_json::Value>> {
        self.runtime.expire_approvals().await?;
        let due: Vec<JobRow> = sqlx::query_as(
            "SELECT * FROM jobs WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ? ORDER BY next_run_at ASC",
        )
        .bind(now_iso())
        .fetch_all(&self.db)
        .await?;
        // Jobs are independent. Run a bounded number in parallel instead of
        // letting one long job block every other due job behind a global lock.
        let results: Vec<anyhow::Result<Option<serde_json::Value>>> = futures_util::stream::iter(
            due.into_iter()
                .map(|job| async move { self.run_job(&job.id, "schedule").await }),
        )
        .buffer_unordered(self.config.max_concurrent_jobs.max(1))
        .collect()
        .await;
        let mut runs = vec![];
        for result in results {
            if let Some(run) = result? {
                runs.push(run);
            }
        }
        Ok(runs)
    }

    pub async fn cancel_job(&self, job_id: &str) -> anyhow::Result<Option<serde_json::Value>> {
        let Some(_job) = jobs::get_job(&self.db, job_id).await? else {
            return Ok(None);
        };
        let running: Option<(String, String, String)> = sqlx::query_as(
            "SELECT jr.id, jr.turn_id, t.conversation_id FROM job_runs jr JOIN turns t ON t.id = jr.turn_id WHERE jr.job_id = ? AND jr.status = 'running' AND jr.turn_id IS NOT NULL ORDER BY jr.started_at DESC LIMIT 1",
        )
        .bind(job_id)
        .fetch_optional(&self.db)
        .await?;
        if let Some((run_id, turn_id, conversation_id)) = running {
            sqlx::query(
                "UPDATE turns SET cancel_requested = 1, status = 'cancelled', finished_at = ? WHERE id = ? AND status IN ('queued','running','waiting_approval')",
            )
            .bind(now_iso())
            .bind(&turn_id)
            .execute(&self.db)
            .await?;
            sqlx::query(
                "UPDATE approvals SET status = 'cancelled' WHERE turn_id = ? AND status = 'pending'",
            )
            .bind(&turn_id)
            .execute(&self.db)
            .await?;
            sqlx::query("UPDATE job_runs SET status = 'cancelled', finished_at = ? WHERE id = ?")
                .bind(now_iso())
                .bind(&run_id)
                .execute(&self.db)
                .await?;
            let event = record_event(
                &self.db,
                "job.cancelled",
                Some(&conversation_id),
                Some(&turn_id),
                None,
                serde_json::json!({"job_id": job_id}),
            )
            .await?;
            self.runtime.bus.publish_event(event);
        }
        sqlx::query(
            "UPDATE jobs SET enabled = 0, retry_count = 0, last_status = 'cancelled', next_run_at = NULL, updated_at = ? WHERE id = ?",
        )
        .bind(now_iso())
        .bind(job_id)
        .execute(&self.db)
        .await?;
        let fresh = jobs::get_job(&self.db, job_id).await?;
        Ok(fresh.as_ref().map(jobs::serialize_job))
    }

    pub async fn run_job(
        &self,
        job_id: &str,
        trigger: &str,
    ) -> anyhow::Result<Option<serde_json::Value>> {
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
        let inserted = sqlx::query(
            "INSERT INTO job_runs(id, job_id, status, trigger, attempt, started_at) VALUES(?, ?, 'running', ?, ?, ?)",
        )
        .bind(&run_id)
        .bind(&job.id)
        .bind(trigger)
        .bind(job.retry_count + 1)
        .bind(&started)
        .execute(&self.db)
        .await;
        if let Err(error) = inserted {
            if error.to_string().contains("UNIQUE constraint failed") {
                // Another scheduler/API call is already running this job.
                return Ok(None);
            }
            return Err(error.into());
        }
        sqlx::query(
            "UPDATE jobs SET last_status = 'running', last_run_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&started)
        .bind(&started)
        .bind(&job.id)
        .execute(&self.db)
        .await?;

        let result = self.execute_job(&job, &run_id, &started).await;
        let final_status = match result {
            Ok((status, output, turn_id)) => {
                sqlx::query(
                    "UPDATE job_runs SET status = ?, turn_id = ?, finished_at = ?, output = ? WHERE id = ?",
                )
                .bind(&status)
                .bind(turn_id.as_deref())
                .bind(now_iso())
                .bind(output.chars().take(20_000).collect::<String>())
                .bind(&run_id)
                .execute(&self.db)
                .await?;
                status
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
                "failed".to_string()
            }
        };

        if final_status == "failed" && job.retry_count < job.max_retries {
            let delay = job
                .retry_backoff_seconds
                .max(1)
                .saturating_mul(1i64 << job.retry_count.min(6))
                .min(86_400);
            let next = (Utc::now() + chrono::Duration::seconds(delay))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            sqlx::query(
                "UPDATE jobs SET retry_count = retry_count + 1, last_status = 'retrying', next_run_at = ?, updated_at = ? WHERE id = ?",
            )
            .bind(&next)
            .bind(now_iso())
            .bind(&job.id)
            .execute(&self.db)
            .await?;
        } else {
            sqlx::query("UPDATE jobs SET retry_count = 0 WHERE id = ?")
                .bind(&job.id)
                .execute(&self.db)
                .await?;
            self.advance(&job, &final_status).await?;
        }

        #[derive(sqlx::FromRow)]
        struct RunRow {
            id: String,
            job_id: String,
            status: String,
            attempt: i64,
            turn_id: Option<String>,
            trigger: String,
            started_at: String,
            finished_at: Option<String>,
            output: Option<String>,
            error: Option<String>,
        }
        let run: Option<RunRow> = sqlx::query_as(
            "SELECT id, job_id, status, attempt, turn_id, trigger, started_at, finished_at, output, error FROM job_runs WHERE id = ?",
        )
        .bind(&run_id)
        .fetch_optional(&self.db)
        .await?;
        let run = run.map(|row| {
            serde_json::json!({
                "id": row.id,
                "job_id": row.job_id,
                "status": row.status,
                "attempt": row.attempt,
                "turn_id": row.turn_id,
                "trigger": row.trigger,
                "started_at": row.started_at,
                "finished_at": row.finished_at,
                "output": row.output,
                "error": row.error,
            })
        });
        if let Some(value) = &run {
            let _ = audit::record(
                &self.db,
                None,
                "job.run",
                value.get("id").and_then(serde_json::Value::as_str),
                value.clone(),
            )
            .await;
        }
        Ok(run)
    }

    async fn execute_job(
        &self,
        job: &JobRow,
        run_id: &str,
        started: &str,
    ) -> anyhow::Result<(String, String, Option<String>)> {
        if let Some(command) = job
            .command
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            // no_agent mode: the command runs directly, so there is no turn
            // to approve. Still enforce the non-bypassable hardline policy.
            if let Some(reason) = crate::agent::policy::hardline_violation(
                "shell",
                &serde_json::json!({"command": command}),
            ) {
                anyhow::bail!("blocked by hardline policy: {reason}");
            }
            let value = ExecutorClient::new(&self.config)
                .exec(&job.user_id, command, None, 300)
                .await
                .map_err(|error| anyhow::anyhow!(error))?;
            let stdout = value
                .get("stdout")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let stderr = value
                .get("stderr")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let exit_code = value
                .get("exit_code")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            let timed_out = value
                .get("timed_out")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let output = if stderr.trim().is_empty() {
                stdout.to_string()
            } else {
                format!("{stdout}\n{stderr}")
            };
            let status = if exit_code == 0 && !timed_out {
                "completed"
            } else {
                "failed"
            };
            return Ok((status.to_string(), output, None));
        }
        let conversation_id = self.conversation_for(job).await?;
        let skills: Vec<String> = serde_json::from_str(&job.skills_json).unwrap_or_default();
        let store = SkillStore::new(self.config.skills_dir_for_user(&job.user_id));
        let skill_context = store.context_for(&skills);
        for name in &skills {
            if store.get(name).is_some() {
                if let Err(error) =
                    crate::services::skills::record_usage(&self.db, &job.user_id, name).await
                {
                    tracing::warn!(%error, "failed to record skill usage");
                }
            }
        }
        let prompt = if skill_context.trim().is_empty() {
            job.prompt.clone()
        } else {
            format!("{}\n\n## Attached skills\n{skill_context}", job.prompt)
        };
        let turn_id = uuid::Uuid::new_v4().simple().to_string();
        let create_guard = crate::agent::runtime::TURN_CREATE_LOCK.lock().await;
        if let Some(active) =
            crate::agent::runtime::active_turn_id(&self.db, &conversation_id).await?
        {
            anyhow::bail!("conversation already has an active turn: {active}");
        }
        let limit = self.config.max_concurrent_turns_per_user;
        if limit > 0
            && crate::agent::runtime::active_user_turn_count(&self.db, &job.user_id).await?
                >= limit as i64
        {
            anyhow::bail!("user already has {limit} active turns");
        }
        sqlx::query(
            "INSERT INTO turns(id, conversation_id, user_id, bot_id, status, client_msg_id, origin, created_at) VALUES(?, ?, ?, ?, 'queued', ?, 'job', ?)",
        )
        .bind(&turn_id)
        .bind(&conversation_id)
        .bind(&job.user_id)
        .bind(&job.bot_id)
        .bind(format!("job:{}:{run_id}", job.id))
        .bind(started)
        .execute(&self.db)
        .await?;
        let turn: TurnRow = sqlx::query_as("SELECT * FROM turns WHERE id = ?")
            .bind(&turn_id)
            .fetch_one(&self.db)
            .await?;
        drop(create_guard);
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
        Ok((final_turn.status, output.unwrap_or_default(), Some(turn_id)))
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
            "INSERT INTO conversations(id, user_id, bot_id, title, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?)",
        )
        .bind(&conversation_id)
        .bind(&job.user_id)
        .bind(&job.bot_id)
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
