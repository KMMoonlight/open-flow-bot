use super::{TeamAccess, TeamFile, access, id};
use crate::error::{ApiError, ApiResult};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashSet;

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Attachment {
    Upload { name: String, base64: String },
    Shared { id: String },
}

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
pub struct SharedFile {
    pub id: String,
    pub name: String,
    pub size: i64,
    pub pinned: bool,
    pub mine: bool,
    pub author: String,
    pub message_id: String,
    pub seq: i64,
    pub created_at: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filters {
    pub q: String,
    pub mine: bool,
    pub pinned: bool,
    pub offset: u32,
}

fn missing() -> ApiError {
    ApiError::NotFound("群文件已撤回或访问权限已变更，请查看最新群文件".into())
}

const SOURCE: &str =
    "FROM team_files f JOIN team_messages m ON m.team_id=f.team_id AND m.id=f.message_id
    WHERE f.team_id=?1 AND m.seq>?2 AND f.content IS NOT NULL";

pub async fn list(
    db: &SqlitePool,
    user: &str,
    tid: &str,
    filters: Filters,
) -> ApiResult<Vec<SharedFile>> {
    if filters.q.chars().count() > 240 {
        return Err(ApiError::BadRequest("请输入 240 字以内的文件名".into()));
    }
    let mut tx = db.begin().await?;
    let acc = access(&mut tx, user, tid, false).await?;
    let items = sqlx::query_as(&format!(
        "SELECT f.id,f.name,f.size,f.pinned,f.uploaded_by=?3 AS mine,
         coalesce(m.display_name,'成员') AS author,f.message_id,m.seq,m.created_at
         {SOURCE} AND (NOT ?4 OR f.uploaded_by=?3) AND (NOT ?5 OR f.pinned)
         AND instr(lower(f.name),lower(?6))>0 ORDER BY m.seq DESC,f.rowid LIMIT 21 OFFSET ?7"
    ))
    .bind(tid)
    .bind(acc.visible_after)
    .bind(user)
    .bind(filters.mine)
    .bind(filters.pinned)
    .bind(filters.q.trim())
    .bind(filters.offset)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(items)
}

pub async fn read(
    db: &SqlitePool,
    user: &str,
    tid: &str,
    fid: &str,
) -> ApiResult<(String, Vec<u8>)> {
    let mut tx = db.begin().await?;
    let acc = access(&mut tx, user, tid, false).await?;
    let (name, digest, bytes): (String, String, Vec<u8>) = sqlx::query_as(&format!(
        "SELECT f.name,f.sha256,f.content {SOURCE} AND f.id=?3"
    ))
    .bind(tid)
    .bind(acc.visible_after)
    .bind(fid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(missing)?;
    tx.commit().await?;
    if format!("{:x}", Sha256::digest(&bytes)) != digest {
        return Err(missing());
    }
    Ok((name, bytes))
}

pub async fn change(
    db: &SqlitePool,
    user: &str,
    tid: &str,
    fid: &str,
    pin: Option<bool>,
) -> ApiResult<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, user, tid, false).await?;
    let sender: String = sqlx::query_scalar(&format!("SELECT f.uploaded_by {SOURCE} AND f.id=?3"))
        .bind(tid)
        .bind(acc.visible_after)
        .bind(fid)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(missing)?;
    if acc.team.my_role == "observer"
        || (pin.is_none() && sender != user && acc.team.my_role != "owner")
    {
        return Err(ApiError::Forbidden(
            "当前角色可以查看群文件，撤回请联系发送者或群主".into(),
        ));
    }
    if let Some(pinned) = pin {
        sqlx::query("UPDATE team_files SET pinned=? WHERE team_id=? AND id=?")
            .bind(pinned)
            .bind(tid)
            .bind(fid)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE team_files SET content=NULL,pinned=0 WHERE team_id=? AND id=?")
            .bind(tid)
            .bind(fid)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE team_assignments SET status='blocked',reason='files',finished_at=?1
            WHERE team_id=?2 AND status IN ('queued','running') AND session_id IN (
              SELECT s.id FROM team_sessions s JOIN team_file_links l ON l.team_id=s.team_id AND l.message_id=s.message_id
              WHERE s.team_id=?2 AND l.file_id=?3)")
            .bind(super::super::now_iso()).bind(tid).bind(fid).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn audience(db: &mut SqliteConnection, tid: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(max(visible_after),0) FROM team_people WHERE team_id=? AND status='active'")
        .bind(tid).fetch_one(db).await?)
}

pub(super) async fn publish(
    db: &mut SqliteConnection,
    user: &str,
    acc: &TeamAccess,
    mid: &str,
    attachments: &[Attachment],
    quota: i64,
) -> ApiResult<Vec<TeamFile>> {
    if attachments.is_empty() {
        return Ok(vec![]);
    }
    if !acc.team.shared {
        return Err(ApiError::Conflict("请在共享群中发送群文件".into()));
    }
    let tid = &acc.team.id;
    let quota = crate::db::account_limits::storage_limit(&mut *db, user, quota).await?;
    let boundary = audience(db, tid).await?;
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for item in attachments {
        let file = match item {
            Attachment::Upload { name, base64 } => {
                let invalid = || {
                    ApiError::BadRequest(
                        "请选择 128 KiB 以内的 UTF-8 文本文件（TXT、MD、CSV、JSON）".into(),
                    )
                };
                if name.chars().count() > 200
                    || name.contains(['/', '\\'])
                    || name.chars().any(char::is_control)
                    || base64.len() > 174764
                {
                    return Err(invalid());
                }
                let bytes = STANDARD.decode(base64).map_err(|_| invalid())?;
                let size = bytes.len() as i64;
                if !crate::services::teams::text_file(name, size)
                    || bytes.contains(&0)
                    || std::str::from_utf8(&bytes).is_err()
                {
                    return Err(invalid());
                }
                if quota > 0
                    && super::super::files::used_bytes(&mut *db, user)
                        .await?
                        .saturating_add(size)
                        > quota
                {
                    return Err(ApiError::PayloadTooLarge(
                        "账号文件空间不足，请整理文件后重试".into(),
                    ));
                }
                let fid = format!("tf-{}", id());
                sqlx::query("INSERT INTO team_files(id,team_id,message_id,uploaded_by,name,size,sha256,content) VALUES(?,?,?,?,?,?,?,?)")
                    .bind(&fid).bind(tid).bind(mid).bind(user).bind(name).bind(size)
                    .bind(format!("{:x}",Sha256::digest(&bytes))).bind(bytes).execute(&mut *db).await?;
                TeamFile {
                    id: fid,
                    name: name.clone(),
                    size,
                }
            }
            Attachment::Shared { id } => {
                if !seen.insert(id) {
                    return Err(ApiError::BadRequest("同一文件只需添加一次".into()));
                }
                let (name, size) =
                    sqlx::query_as(&format!("SELECT f.name,f.size {SOURCE} AND f.id=?3"))
                        .bind(tid)
                        .bind(boundary)
                        .bind(id)
                        .fetch_optional(&mut *db)
                        .await?
                        .ok_or_else(|| {
                            ApiError::NotFound(
                                "请重新分享全体群成员可见的文件，或移除此附件".into(),
                            )
                        })?;
                TeamFile {
                    id: id.clone(),
                    name,
                    size,
                }
            }
        };
        files.push(file);
    }
    Ok(files)
}
