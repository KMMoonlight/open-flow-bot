use crate::error::ApiResult;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

#[derive(Serialize, sqlx::FromRow)]
pub struct ProjectItem {
    pub id: String,
    pub seq: i64,
    pub member: String,
    pub name: String,
    pub kind: String,
    pub state: String,
    pub revision: i64,
    pub title: String,
    pub text: String,
    pub related: Option<String>,
    pub approval: Option<String>,
    pub approved_by: Option<String>,
    pub receipt: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
pub async fn project_contributions(pool: &SqlitePool, user: &str) -> ApiResult<Vec<ProjectItem>> {
    Ok(sqlx::query_as("SELECT i.* FROM project_items i JOIN project_members m ON i.member=m.id AND i.project=m.project
        WHERE i.actor=? AND m.user_id=? AND m.status='active' AND i.kind IN ('message','instruction','excerpt','file') ORDER BY i.seq")
        .bind(user).bind(user).fetch_all(pool).await?)
}

pub async fn reports(pool: &SqlitePool, user: &str) -> ApiResult<Value> {
    let rows: Vec<(String, sqlx::types::Json<Value>)> = sqlx::query_as(
        "SELECT kind,body FROM weekly_records WHERE user_id=? ORDER BY updated_at DESC,rowid DESC",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    let mut result = json!({"documents":null,"links":[],"drafts":[],"plans":[]});
    for (kind, sqlx::types::Json(record)) in rows {
        let key = match kind.as_str() {
            "link" => "links",
            "draft" => "drafts",
            "plan" => "plans",
            _ => continue,
        };
        result[key].as_array_mut().unwrap().push(record);
    }
    Ok(result)
}
#[derive(Serialize, sqlx::FromRow)]
pub struct BoardNote {
    pub id: String,
    pub board_id: String,
    pub source: String,
    pub body: String,
    pub created_at: String,
}

pub async fn boards(pool: &SqlitePool, user: &str) -> ApiResult<Vec<sqlx::types::Json<Value>>> {
    Ok(
        sqlx::query_scalar("SELECT body FROM team_boards WHERE user_id=? ORDER BY rowid DESC")
            .bind(user)
            .fetch_all(pool)
            .await?,
    )
}
pub async fn board_notes(pool: &SqlitePool, user: &str) -> ApiResult<Vec<BoardNote>> {
    Ok(sqlx::query_as("SELECT id,board_id,source,body,created_at FROM board_notes WHERE user_id=? ORDER BY rowid DESC").bind(user).fetch_all(pool).await?)
}
pub async fn bound_worktree(
    db: &SqlitePool,
    user: &str,
    conversation: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT directory FROM dev_worktrees WHERE user_id=? AND conversation_id=?")
        .bind(user)
        .bind(conversation)
        .fetch_optional(db)
        .await
}
