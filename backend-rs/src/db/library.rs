use crate::error::ApiResult;
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;

#[derive(Default, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct SkillManifest {
    pub kind: String,
    pub accept: String,
    pub output: String,
    pub multiple: bool,
    pub title: String,
    pub name: String,
    pub description: String,
    pub input: String,
    pub example: String,
    pub check: String,
    pub tools: Vec<String>,
    pub save: bool,
    pub target: Option<usize>,
    pub origin: String,
    pub content: String,
    pub digest: String,
    pub created_at: String,
}

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct SkillRelease {
    pub version: i64,
    #[sqlx(json)]
    pub manifest: SkillManifest,
    pub tested_at: Option<String>,
    pub test_result: Option<String>,
}

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct SkillRun {
    pub id: String,
    pub version: i64,
    pub turn_id: Option<String>,
    pub name: String,
    pub digest: String,
    pub used_at: String,
}

#[derive(Serialize, TS, sqlx::FromRow)]
pub struct SkillInstallation {
    pub id: String,
    pub bot_id: String,
    pub revision: i64,
    pub pinned: Option<i64>,
    pub enabled: bool,
    #[sqlx(skip)]
    pub versions: Vec<SkillRelease>,
    #[sqlx(skip)]
    pub history: Vec<SkillRun>,
}

pub async fn has(db: &SqlitePool, user: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM skill_installations WHERE user_id=?)")
            .bind(user)
            .fetch_one(db)
            .await?,
    )
}

pub async fn list(conn: &mut SqliteConnection, user: &str) -> ApiResult<Vec<SkillInstallation>> {
    let mut entries: Vec<SkillInstallation> = sqlx::query_as(
        "SELECT id,bot_id,revision,pinned,enabled FROM skill_installations
         WHERE user_id=? ORDER BY changed_at DESC,id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    for entry in &mut entries {
        entry.versions = sqlx::query_as(
            "SELECT version,document AS manifest,tested_at,test_result
             FROM skill_releases WHERE skill_id=? ORDER BY version DESC",
        )
        .bind(&entry.id)
        .fetch_all(&mut *conn)
        .await?;
        entry.history = sqlx::query_as(
            "SELECT id,version,turn_id,name,digest,used_at FROM skill_runs
             WHERE skill_id=? ORDER BY used_at DESC,id LIMIT 40",
        )
        .bind(&entry.id)
        .fetch_all(&mut *conn)
        .await?;
    }
    Ok(entries)
}
