use super::stream::ProviderCall;
use crate::{
    agent::{
        policy::tool_permitted,
        runtime::{AgentRuntime, turn_scope},
        types::ToolCall,
    },
    db::models::TurnRow,
};
use serde_json::{Value, json};
use sqlx::SqliteConnection;

pub(crate) async fn record(
    db: &mut SqliteConnection,
    id: &str,
    call: &ToolCall,
    version: &str,
) -> Result<(), sqlx::Error> {
    if !matches!(
        call.name.as_str(),
        "write_file" | "patch" | "move_file" | "delete_file"
    ) {
        return Ok(());
    }
    let a = &call.arguments;
    let paths = [
        (
            a["path"].as_str().or(a["to"].as_str()),
            version,
            &a["_wency_effect"]["version"],
        ),
        (a["from"].as_str(), "missing", &a["_wency_effect"]["source"]),
    ];
    for (path, version, expected) in paths {
        if let Some(path) = path {
            sqlx::query("UPDATE file_changes SET original=CASE WHEN coalesce(version,baseline)=? THEN original ELSE NULL END,baseline=CASE WHEN coalesce(version,baseline)=? THEN baseline ELSE 'conflict' END,version=? WHERE turn_id=? AND path=?")
                .bind(expected.as_str()).bind(expected.as_str()).bind(version).bind(id).bind(path.trim()).execute(&mut *db).await?;
        }
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Change {
    original: Option<Vec<u8>>,
    path: String,
    baseline: String,
    version: String,
}

impl AgentRuntime {
    pub(super) async fn change_request(
        &self,
        t: &TurnRow,
        request: &str,
        allowed: &[String],
        disabled: &[String],
    ) -> anyhow::Result<Option<ProviderCall>> {
        let mut words = request.split_whitespace();
        let merge = match words.next() {
            Some("撤销上次修改") => false,
            Some("合并子任务") => true,
            _ => return Ok(None),
        };
        let scope = turn_scope(t);
        let source = if merge {
            let id = words.next().unwrap_or_default();
            sqlx::query_as::<_,(String,Option<String>)>("SELECT s.child_turn_id,s.worktree_path FROM subagent_runs s JOIN turns p ON p.id=s.parent_turn_id WHERE s.id=? AND s.user_id=? AND s.bot_id=? AND p.conversation_id=? AND s.status='completed' AND s.worktree_path IS NOT NULL")
                .bind(id).bind(&t.user_id).bind(&t.bot_id).bind(&t.conversation_id).fetch_optional(&self.db).await?
        } else {
            sqlx::query_as("SELECT id,workspace_subdir FROM turns WHERE conversation_id=? AND user_id=? AND bot_id=? AND status IN ('completed','cancelled','failed','interrupted') AND workspace_subdir IS ? AND EXISTS(SELECT 1 FROM file_changes WHERE turn_id=turns.id AND version IS NOT NULL) ORDER BY rowid DESC LIMIT 1")
                .bind(&t.conversation_id).bind(&t.user_id).bind(&t.bot_id).bind(&t.workspace_subdir).fetch_optional(&self.db).await?
        };
        let filter = words.collect::<Vec<_>>().join(" ");
        let mut calls = vec![];
        let mut conflicts = vec![];
        let mut size = 0;
        if let Some((id, sub)) = source
            && tool_permitted("read_file", allowed, disabled)
        {
            let changes:Vec<Change>=sqlx::query_as("SELECT * FROM file_changes WHERE turn_id=? AND version IS NOT NULL AND (?='' OR path=?) ORDER BY path LIMIT 51")
                .bind(id).bind(&filter).bind(&filter).fetch_all(&self.db).await?;
            let guard = crate::services::redact::Redactor::load(&self.db, &self.config, &t.user_id)
                .await
                .map_err(anyhow::Error::msg)?;
            for change in changes {
                let path = change.path;
                let current = self
                    .registry
                    .executor()
                    .file_copy(&scope, &path)
                    .await
                    .unwrap_or_default();
                let original = change.original.and_then(|v| String::from_utf8(v).ok());
                let baseline_known = change.baseline == "missing" || original.is_some();
                if !baseline_known
                    || current["sensitive"] != false
                    || !tool_permitted("read_file", allowed, disabled)
                    || calls.len() >= 50
                    || size > 2_000_000
                {
                    conflicts.push(path);
                    continue;
                }
                let content = if merge {
                    if current["original"].as_str() != original.as_deref()
                        || (current["version"] == "missing") != (change.baseline == "missing")
                    {
                        conflicts.push(path);
                        continue;
                    }
                    let child_scope = format!("{scope}/{}", sub.as_deref().unwrap_or_default());
                    let child = self
                        .registry
                        .executor()
                        .file_copy(&child_scope, &path)
                        .await
                        .unwrap_or_default();
                    if child["version"] != change.version
                        || (child["version"] != "missing" && !child["original"].is_string())
                    {
                        conflicts.push(path);
                        continue;
                    }
                    child["original"].as_str().map(str::to_string)
                } else {
                    if current["version"] != change.version {
                        conflicts.push(path);
                        continue;
                    }
                    original
                };
                if current["version"] == "missing" && content.is_none() {
                    continue;
                }
                let name = if content.is_some() {
                    "write_file"
                } else {
                    "delete_file"
                };
                if !tool_permitted(name, allowed, disabled)
                    || content.as_ref().is_some_and(|s| guard.plain(s) != *s)
                {
                    conflicts.push(path);
                    continue;
                }
                let mut args = json!({"path":path,"_expected_version":current["version"]});
                if let Some(data) = content {
                    size += data.len();
                    args["content"] = Value::String(data);
                }
                calls.push(ToolCall {
                    id: uuid::Uuid::new_v4().simple().to_string(),
                    name: name.into(),
                    raw_arguments: args.to_string(),
                    arguments: args,
                })
            }
        }
        let text = if !conflicts.is_empty() {
            calls.clear();
            format!(
                "已保留当前文件。请核对版本、权限或可用备份后再操作，涉及 {}",
                conflicts.join("、")
            )
        } else if calls.is_empty() {
            "当前对话中没有匹配的文件修改。".into()
        } else {
            String::new()
        };
        let message_id = uuid::Uuid::new_v4().simple().to_string();
        let message_seq = self.begin_assistant_draft(t, &message_id).await?;
        Ok(Some(ProviderCall {
            route: None,
            masked_arguments: true,
            message_id,
            message_seq,
            text,
            calls,
            reasoning: vec![],
        }))
    }
}
