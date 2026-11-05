use serde_json::{Value, json};

use crate::services::subagents;

use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn subagent(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let goal = arguments
            .get("goal")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let runtime = self
            .runtime
            .get()
            .ok_or("subagent runtime is not ready")?
            .clone();
        let background = arguments
            .get("background")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(tasks) = arguments.get("tasks") {
            if !goal.is_empty() {
                return Err("pass either goal or tasks, not both".into());
            }
            let tasks = tasks.as_array().ok_or("tasks must be an array")?;
            let tasks: Vec<subagents::SubagentTask> = tasks
                .iter()
                .map(|task| {
                    Ok(subagents::SubagentTask {
                        goal: task
                            .get("goal")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        context: task
                            .get("context")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        output_schema: task.get("output_schema").cloned(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let results = subagents::run_tasks(
                &runtime,
                &self.context.db,
                &tasks,
                Some(&context.conversation_id),
                Some(&context.turn_id),
                &context.user_id,
                &context.bot_id,
                background,
            )
            .await
            .map_err(|error| error.to_string())?;
            let results: Vec<Value> = results
                .into_iter()
                .enumerate()
                .map(|(index, result)| match result {
                    Ok(result) => result.to_json(),
                    Err(error) => json!({
                        "index": index,
                        "status": "failed",
                        "error": error.to_string(),
                    }),
                })
                .collect();
            return Ok(json!({"results": results}));
        }
        let output_schema = arguments.get("output_schema");
        let result = if background {
            subagents::start_background_subagent(
                &runtime,
                &self.context.db,
                goal,
                Some(&context.conversation_id),
                Some(&context.turn_id),
                &context.user_id,
                &context.bot_id,
                output_schema,
            )
            .await
        } else {
            subagents::run_subagent(
                &runtime,
                &self.context.db,
                goal,
                Some(&context.conversation_id),
                Some(&context.turn_id),
                &context.user_id,
                &context.bot_id,
                output_schema,
            )
            .await
        }
        .map_err(|error| error.to_string())?;
        Ok(result.to_json())
    }

    pub(super) async fn subagent_status(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let run_id = arguments
            .get("run_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        subagents::run_status(&self.context.db, &context.user_id, &context.bot_id, run_id)
            .await
            .map_err(|error| error.to_string())
    }
}
