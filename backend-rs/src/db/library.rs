use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use ts_rs::TS;
#[derive(Clone, Serialize, Deserialize, TS)]
pub struct SkillManifest {
    pub kind: String,
    #[serde(default)]
    pub accept: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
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
#[derive(Serialize, TS)]
pub struct SkillRelease {
    pub version: i64,
    pub manifest: SkillManifest,
    pub tested_at: Option<String>,
    pub test_result: Option<String>,
    pub missing: Vec<String>,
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
#[derive(Serialize, TS)]
pub struct SkillInstallation {
    pub id: String,
    pub bot_id: String,
    pub revision: i64,
    pub pinned: Option<i64>,
    pub enabled: bool,
    pub versions: Vec<SkillRelease>,
    pub history: Vec<SkillRun>,
}
pub fn missing() -> ApiError {
    ApiError::NotFound("请重新选择技能和 Bot".into())
}
pub fn stale() -> ApiError {
    ApiError::Conflict("技能版本已更新，请刷新后再试".into())
}
pub async fn has(db: &SqlitePool, user: &str) -> ApiResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM skill_installations WHERE user_id=?)")
            .bind(user)
            .fetch_one(db)
            .await?,
    )
}
pub async fn ids(conn: &mut SqliteConnection, user: &str) -> ApiResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM skill_installations WHERE user_id=? ORDER BY changed_at DESC,id",
    )
    .bind(user)
    .fetch_all(conn)
    .await?)
}
pub async fn get(
    conn: &mut SqliteConnection,
    user: &str,
    id: &str,
) -> ApiResult<SkillInstallation> {
    let (bot_id, revision, pinned, enabled): (String, i64, Option<i64>, bool) = sqlx::query_as(
        "SELECT bot_id,revision,pinned,enabled FROM skill_installations WHERE id=? AND user_id=?",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(missing)?;
    let mut versions = vec![];
    for (version,raw,tested_at,test_result) in sqlx::query_as::<_,(i64,String,Option<String>,Option<String>)>(
        "SELECT version,document,tested_at,test_result FROM skill_releases WHERE skill_id=? ORDER BY version DESC")
        .bind(id).fetch_all(&mut *conn).await?{
        let manifest=serde_json::from_str(&raw).map_err(|_|stale())?;
        versions.push(SkillRelease{version,manifest,tested_at,test_result,missing:vec![]});
    }
    let history=sqlx::query_as("SELECT id,version,turn_id,name,digest,used_at FROM skill_runs WHERE skill_id=? ORDER BY used_at DESC,id LIMIT 40").bind(id).fetch_all(conn).await?;
    Ok(SkillInstallation {
        id: id.into(),
        bot_id,
        revision,
        pinned,
        enabled,
        versions,
        history,
    })
}
pub async fn create(conn: &mut SqliteConnection, user: &str, bot: &str, id: &str) -> ApiResult<()> {
    let n=sqlx::query("INSERT INTO skill_installations(id,user_id,bot_id,changed_at) SELECT ?,user_id,id,? FROM bots
        WHERE id=? AND user_id=? AND archived_at IS NULL AND (SELECT count(*) FROM skill_installations WHERE user_id=?)<48")
        .bind(id).bind(super::now_iso()).bind(bot).bind(user).bind(user).execute(conn).await?;
    if n.rows_affected() != 1 {
        return Err(missing());
    }
    Ok(())
}
pub async fn add(
    conn: &mut SqliteConnection,
    id: &str,
    version: i64,
    data: &SkillManifest,
) -> ApiResult<()> {
    if !(1..=40).contains(&version) {
        return Err(ApiError::Conflict(
            "已保留 40 版，可新建技能继续维护".into(),
        ));
    }
    let data = serde_json::to_string(data).map_err(|_| stale())?;
    sqlx::query("INSERT INTO skill_releases(skill_id,version,document) VALUES(?,?,?)")
        .bind(id)
        .bind(version)
        .bind(data)
        .execute(conn)
        .await?;
    Ok(())
}
pub async fn tested(
    conn: &mut SqliteConnection,
    id: &str,
    version: i64,
    result: &str,
) -> ApiResult<()> {
    sqlx::query(
        "UPDATE skill_releases SET tested_at=?,test_result=? WHERE skill_id=? AND version=?",
    )
    .bind(super::now_iso())
    .bind(result)
    .bind(id)
    .bind(version)
    .execute(conn)
    .await?;
    Ok(())
}
pub async fn save(
    conn: &mut SqliteConnection,
    user: &str,
    item: &SkillInstallation,
) -> ApiResult<()> {
    let n = sqlx::query(
        "UPDATE skill_installations SET enabled=?,pinned=?,revision=revision+1,changed_at=?
        WHERE user_id=? AND id=? AND revision=?",
    )
    .bind(item.enabled)
    .bind(item.pinned)
    .bind(super::now_iso())
    .bind(user)
    .bind(&item.id)
    .bind(item.revision)
    .execute(conn)
    .await?;
    if n.rows_affected() != 1 {
        return Err(stale());
    }
    Ok(())
}
pub async fn active(
    pool: &SqlitePool,
    user: &str,
    bot: &str,
) -> ApiResult<Vec<(String, i64, SkillManifest)>> {
    let entries=sqlx::query_as::<_,(String,i64,String)>("SELECT i.id,r.version,r.document FROM skill_installations i
        JOIN skill_releases r ON r.skill_id=i.id AND r.version=i.pinned JOIN bots b ON b.id=i.bot_id AND b.user_id=i.user_id
        WHERE i.user_id=? AND i.bot_id=? AND i.enabled=1 AND r.tested_at IS NOT NULL AND b.archived_at IS NULL ORDER BY i.id")
        .bind(user).bind(bot).fetch_all(pool).await?;
    entries
        .into_iter()
        .map(|(id, v, raw)| Ok((id, v, serde_json::from_str(&raw).map_err(|_| stale())?)))
        .collect()
}
pub async fn record(
    pool: &SqlitePool,
    user: &str,
    bot: &str,
    id: &str,
    run: &SkillRun,
) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let version:Option<i64>=sqlx::query_scalar("SELECT i.pinned FROM skill_installations i JOIN bots b ON b.id=i.bot_id AND b.user_id=i.user_id
        WHERE i.user_id=? AND i.bot_id=? AND i.id=? AND i.enabled=1 AND b.archived_at IS NULL")
        .bind(user).bind(bot).bind(id).fetch_optional(&mut *tx).await?;
    if version != Some(run.version) {
        return Err(stale());
    }
    if let Some(turn) = &run.turn_id {
        let previous: Option<i64> =
            sqlx::query_scalar("SELECT version FROM skill_runs WHERE turn_id=? AND skill_id=?")
                .bind(turn)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(used) = previous {
            return if used == run.version {
                Ok(())
            } else {
                Err(stale())
            };
        }
    }
    sqlx::query("INSERT INTO skill_runs(id,skill_id,version,turn_id,name,digest,used_at) VALUES(?,?,?,?,?,?,?)")
        .bind(&run.id).bind(id).bind(run.version).bind(&run.turn_id).bind(&run.name).bind(&run.digest).bind(&run.used_at)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn amend_tools(
    conn: &mut SqliteConnection,
    bot: &crate::services::users::BotRow,
    next: &str,
) -> ApiResult<()> {
    let n=sqlx::query("UPDATE bots SET settings_json=?,updated_at=? WHERE user_id=? AND id=? AND settings_json=? AND archived_at IS NULL")
        .bind(next).bind(super::now_iso()).bind(&bot.user_id).bind(&bot.id).bind(&bot.settings_json).execute(conn).await?;
    if n.rows_affected() != 1 {
        return Err(stale());
    }
    Ok(())
}
