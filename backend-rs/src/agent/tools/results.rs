use super::{ToolCallContext, ToolRegistry};
use serde_json::{Value, json};

impl ToolRegistry {
    pub(super) async fn read_tool_result(
        &self,
        args: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let id = args["ref"].as_i64().ok_or("ref is required")?;
        let row:Option<(String,String)>=sqlx::query_as(
            "SELECT m.content,json_extract(r.call_json,'$.name') FROM messages m JOIN turns t ON m.turn_id=t.id
             JOIN tool_runs r ON r.request_id=m.id AND r.turn_id=t.id WHERE m.seq=? AND m.role='tool'
             AND m.conversation_id=? AND t.user_id=? AND t.bot_id=? AND m.draft_content IS NULL")
            .bind(id).bind(&context.conversation_id).bind(&context.user_id).bind(&context.bot_id)
            .fetch_optional(&self.context.db).await.map_err(|e|e.to_string())?;
        let (content, source) = row.ok_or("result unavailable")?;
        let settings = crate::services::settings::load_layers(
            &self.context.db,
            &context.user_id,
            &context.bot_id,
        )
        .await
        .map_err(|e| e.to_string())?
        .merged;
        if source == "read_tool_result"
            || !crate::agent::policy::tool_permitted(
                &source,
                &settings.allowed_tools,
                &settings.disabled_tools,
            )
        {
            return Err("result unavailable".into());
        }
        let guard = crate::services::redact::Redactor::load(
            &self.context.db,
            &self.context.config,
            &context.user_id,
        )
        .await?;
        excerpt(&guard.external(&content), args)
    }
}

fn excerpt(content: &str, args: &Value) -> Result<Value, String> {
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(2000).clamp(1, 8000) as usize;
    let total = content.chars().count();
    if offset > total || args["offset"].as_i64().is_some_and(|n| n < 0) {
        return Err("offset outside result".into());
    }
    let keyword = args["keyword"].as_str().unwrap_or_default();
    if keyword.chars().count() > 256 {
        return Err("keyword too long".into());
    }
    let tail = &content[content
        .char_indices()
        .nth(offset)
        .map_or(content.len(), |(pos, _)| pos)..];
    let Some(hit) = tail.find(keyword) else {
        return Ok(json!({"ref":args["ref"],"total":total,"found":false}));
    };
    let start = offset + tail[..hit].chars().count();
    let text = tail[hit..].chars().take(limit).collect::<String>();
    let end = start + text.chars().count();
    Ok(
        json!({"ref":args["ref"],"total":total,"offset":start,"next":(end<total).then_some(end),"content":text}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_positions_are_characters() {
        let source = "开头🙂第一行\n错误信息";
        let part = excerpt(source, &json!({"keyword":"错误","offset":2,"limit":2})).unwrap();
        assert_eq!(part["content"], "错误");
        assert_eq!(part["next"], 9);
        assert_eq!(
            excerpt(source, &json!({"offset":9})).unwrap()["content"],
            "信息"
        );
        assert_eq!(
            excerpt(source, &json!({"offset":4,"keyword":"开头"})).unwrap()["found"],
            false
        );
        assert!(excerpt(source, &json!({"offset":99})).is_err());
    }
}
