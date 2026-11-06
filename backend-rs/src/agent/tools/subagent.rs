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
        let host = self.host().ok_or("subagent runtime is not ready")?;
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
            let call = super::SubagentCall {
                goal: String::new(),
                tasks,
                output_schema: None,
                background,
                parent_conversation_id: Some(context.conversation_id.clone()),
                parent_turn_id: Some(context.turn_id.clone()),
                user_id: context.user_id.clone(),
                bot_id: context.bot_id.clone(),
            };
            let results = host
                .run_subagent_tasks(call)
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
        let call = super::SubagentCall {
            goal: goal.to_string(),
            tasks: Vec::new(),
            output_schema: arguments.get("output_schema").cloned(),
            background,
            parent_conversation_id: Some(context.conversation_id.clone()),
            parent_turn_id: Some(context.turn_id.clone()),
            user_id: context.user_id.clone(),
            bot_id: context.bot_id.clone(),
        };
        let result = host
            .run_subagent(call)
            .await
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
