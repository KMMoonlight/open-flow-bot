use serde_json::{Value, json};

use crate::services::audit;
use crate::services::jobs::{self, JobChanges};

use super::*;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn cronjob(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> Result<Value, String> {
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "create" => {
                let schedule = arguments
                    .get("schedule")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("schedule is required for create")?;
                let prompt = arguments
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("prompt is required for create")?;
                let timezone = arguments
                    .get("timezone")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("UTC");
                let name = arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        prompt
                            .lines()
                            .next()
                            .unwrap_or("Scheduled task")
                            .chars()
                            .take(80)
                            .collect()
                    });
                let skills = self.cron_skills(arguments, context)?;
                let enabled = arguments
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let max_retries = arguments
                    .get("max_retries")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let retry_backoff_seconds = arguments
                    .get("retry_backoff_seconds")
                    .and_then(Value::as_i64)
                    .unwrap_or(60);
                let idle_only = arguments
                    .get("idle_only")
                    .and_then(Value::as_bool)
                    .unwrap_or_default();
                let catch_up_max = arguments
                    .get("catch_up_max")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let source = crate::db::turns::get(&self.context.db, &context.turn_id)
                    .await
                    .map_err(|error| error.to_string())?
                    .filter(|turn| {
                        turn.origin == "interactive"
                            && turn.user_id == context.user_id
                            && turn.bot_id == context.bot_id
                            && turn.conversation_id == context.conversation_id
                    });
                let row = jobs::create_job(
                    &self.context.db,
                    jobs::JobInput {
                        user_id: &context.user_id,
                        bot_id: &context.bot_id,
                        name: &name,
                        schedule,
                        prompt,
                        command: None,
                        timezone,
                        conversation_id: source.as_ref().map(|turn| turn.conversation_id.as_str()),
                        skills: &skills,
                        enabled,
                        max_retries,
                        retry_backoff_seconds,
                        catch_up_max,
                        idle_only,
                    },
                )
                .await
                .map_err(|error| error.to_string())?;
                self.audit_job(
                    context,
                    "job.created",
                    &row.id,
                    json!({
                        "name": row.name,
                        "schedule": row.schedule,
                    }),
                )
                .await;
                Ok(jobs::serialize_job(&row))
            }
            "list" => {
                let rows = jobs::list_jobs(&self.context.db, &context.user_id)
                    .await
                    .map_err(|error| error.to_string())?;
                let items: Vec<Value> = rows
                    .iter()
                    .filter(|row| row.bot_id == context.bot_id)
                    .map(jobs::serialize_job)
                    .collect();
                Ok(json!({"jobs": items}))
            }
            "get" => {
                let job = self.scoped_job(arguments, context, guard).await?;
                Ok(jobs::serialize_job(&job))
            }
            "runs" => {
                let job = self.scoped_job(arguments, context, guard).await?;
                let runs = jobs::list_runs(&self.context.db, &job.id, 20)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(json!({"job_id": job.id, "runs": runs}))
            }
            "update" => {
                let job = self.scoped_job(arguments, context, guard).await?;
                let skills = if arguments.get("skills").is_some() {
                    Some(self.cron_skills(arguments, context)?)
                } else {
                    None
                };
                let changes = JobChanges {
                    name: arguments
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    schedule: arguments
                        .get("schedule")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    prompt: arguments
                        .get("prompt")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    command: None,
                    timezone: arguments
                        .get("timezone")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    conversation_id: None,
                    skills,
                    enabled: arguments.get("enabled").and_then(Value::as_bool),
                    max_retries: arguments.get("max_retries").and_then(Value::as_i64),
                    retry_backoff_seconds: arguments
                        .get("retry_backoff_seconds")
                        .and_then(Value::as_i64),
                    catch_up_max: arguments.get("catch_up_max").and_then(Value::as_i64),
                    idle_only: arguments.get("idle_only").and_then(Value::as_bool),
                };
                let job = jobs::update_checked_job(&self.context.db, job, changes)
                    .await
                    .map_err(|error| error.to_string())?
                    .ok_or("job not found")?;
                self.audit_job(
                    context,
                    "job.updated",
                    &job.id,
                    json!({
                        "enabled": job.enabled != 0,
                    }),
                )
                .await;
                Ok(jobs::serialize_job(&job))
            }
            "pause" | "resume" => {
                let job = self.scoped_job(arguments, context, guard).await?;
                let enabled = action == "resume";
                let job = jobs::update_checked_job(
                    &self.context.db,
                    job,
                    JobChanges {
                        name: None,
                        schedule: None,
                        prompt: None,
                        command: None,
                        timezone: None,
                        conversation_id: None,
                        skills: None,
                        enabled: Some(enabled),
                        max_retries: None,
                        retry_backoff_seconds: None,
                        catch_up_max: None,
                        idle_only: None,
                    },
                )
                .await
                .map_err(|error| error.to_string())?
                .ok_or("job not found")?;
                let verb = if enabled { "job.resumed" } else { "job.paused" };
                self.audit_job(context, verb, &job.id, json!({})).await;
                Ok(jobs::serialize_job(&job))
            }
            "run" => {
                let job = self.scoped_job(arguments, context, guard).await?;
                let scheduler = self
                    .scheduler
                    .get()
                    .cloned()
                    .ok_or("scheduler is not ready")?;
                self.audit_job(
                    context,
                    "job.triggered",
                    &job.id,
                    json!({
                        "trigger": "manual",
                    }),
                )
                .await;
                let run = scheduler
                    .run_checked_job(&job, "manual")
                    .await
                    .map_err(|error| error.to_string())?;
                let status = run
                    .as_ref()
                    .and_then(|value| value.get("status"))
                    .and_then(Value::as_str)
                    .unwrap_or("triggered");
                Ok(json!({"status": status, "run": run}))
            }
            "remove" => {
                let job = self.scoped_job(arguments, context, guard).await?;
                if !jobs::delete_checked_job(&self.context.db, &job)
                    .await
                    .map_err(|error| error.to_string())?
                {
                    return Err("计划已变更，请重新核对。".into());
                }
                self.audit_job(context, "job.deleted", &job.id, json!({}))
                    .await;
                Ok(json!({"deleted": true}))
            }
            _ => Err(
                "action must be create, list, get, update, pause, resume, run, runs or remove"
                    .into(),
            ),
        }
    }

    fn cron_skills(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Vec<String>, String> {
        let skills: Vec<String> = match arguments.get("skills") {
            None => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect(),
            Some(_) => return Err("skills must be an array of skill names".into()),
        };
        let store = SkillStore::new(self.context.config.skills_dir_for_user(&context.user_id));
        for skill in &skills {
            if store.get(skill).is_none() {
                return Err(format!("skill not found: {skill}"));
            }
        }
        Ok(skills)
    }

    async fn scoped_job(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
        guard: &crate::services::redact::Redactor,
    ) -> Result<jobs::JobRow, String> {
        let job_id = arguments
            .get("job_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("job_id is required")?;
        let job = jobs::get_job(&self.context.db, job_id)
            .await
            .map_err(|error| error.to_string())?
            .filter(|row| row.user_id == context.user_id && row.bot_id == context.bot_id)
            .ok_or_else(|| "job not found".to_string())?;
        if let Some(expected) = arguments.get("current_plan") {
            let mut current = jobs::approval_scope(&job);
            guard.clean(&mut current);
            if current != *expected {
                return Err("计划已变更，请重新核对。".into());
            }
        }
        Ok(job)
    }

    async fn audit_job(
        &self,
        context: &ToolCallContext,
        action: &str,
        job_id: &str,
        detail: Value,
    ) {
        let _ = audit::record_scoped(
            &self.context.db,
            None,
            Some(&context.user_id),
            Some(&context.bot_id),
            action,
            Some(job_id),
            detail,
        )
        .await;
    }
}
