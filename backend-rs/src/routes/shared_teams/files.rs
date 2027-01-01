use super::*;
use crate::db::teams::files::{Attachment, Filters, SharedFile};
use axum::{
    extract::{FromRequest, Multipart, Request},
    http::header,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

fn invalid() -> ApiError {
    ApiError::BadRequest("请选择 128 KiB 以内的 UTF-8 文本文件（TXT、MD、CSV、JSON）".into())
}

fn unavailable() -> ApiError {
    ApiError::NotFound("请重新分享群成员可见的文件，或移除此附件".into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Upload {
    name: String,
    text: String,
}

struct UploadContext<'a> {
    room: &'a str,
    acc: &'a Access,
    user: &'a str,
    quota: i64,
}

impl UploadContext<'_> {
    async fn stage(
        &self,
        db: &mut SqliteConnection,
        name: String,
        bytes: Vec<u8>,
    ) -> ApiResult<TeamFile> {
        let size = bytes.len() as i64;
        if name.chars().count() > 200
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
            || !crate::services::teams::text_file(&name, size)
            || bytes.contains(&0)
            || std::str::from_utf8(&bytes).is_err()
        {
            return Err(invalid());
        }
        sqlx::query(
            "DELETE FROM shared_files WHERE message_id IS NULL AND created_at<=unixepoch()-86400",
        )
        .execute(&mut *db)
        .await?;
        let quota =
            crate::db::account_limits::storage_limit(&mut *db, self.user, self.quota).await?;
        if quota > 0
            && crate::db::files::used_bytes(&mut *db, self.user)
                .await?
                .saturating_add(size)
                > quota
        {
            return Err(ApiError::PayloadTooLarge(
                "账号文件空间不足，请整理文件后重试".into(),
            ));
        }
        let id = format!("tf-{}", id());
        sqlx::query("INSERT INTO shared_files(id,team_id,member_id,name,sha256,content) VALUES(?,?,?,?,?,?)")
            .bind(&id).bind(self.room).bind(&self.acc.id).bind(&name)
            .bind(format!("{:x}",Sha256::digest(&bytes))).bind(bytes).execute(db).await?;
        Ok(TeamFile { id, name, size })
    }
}

pub(super) async fn upload(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    req: Request,
) -> ApiResult<(StatusCode, Json<TeamFile>)> {
    let (name, data) = if req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|t| t.to_str().ok())
        .is_some_and(|s| s.starts_with("multipart/"))
    {
        let mut form = Multipart::from_request(req, &state)
            .await
            .map_err(|_| invalid())?;
        let file = form
            .next_field()
            .await
            .map_err(|_| invalid())?
            .filter(|f| f.name() == Some("file"))
            .ok_or_else(invalid)?;
        let name = file.file_name().ok_or_else(invalid)?.to_owned();
        let bytes = file.bytes().await.map_err(|_| invalid())?.to_vec();
        if form.next_field().await.map_err(|_| invalid())?.is_some() {
            return Err(invalid());
        }
        (name, bytes)
    } else {
        let Json(input) = Json::<Upload>::from_request(req, &state)
            .await
            .map_err(|_| invalid())?;
        (input.name, input.text.into_bytes())
    };
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_send(&state)?;
    let ctx = UploadContext {
        room: &room,
        acc: &acc,
        user: &d.user_id,
        quota: state.config.user_storage_quota_bytes,
    };
    let file = ctx.stage(&mut tx, name, data).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(file)))
}

pub(super) async fn prepare(
    db: &mut SqliteConnection,
    room: &str,
    acc: &Access,
    user: &str,
    quota: i64,
    boundary: i64,
    items: Vec<Attachment>,
) -> ApiResult<Vec<TeamFile>> {
    let ctx = UploadContext {
        room,
        acc,
        user,
        quota,
    };
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for item in items {
        files.push(match item {
            Attachment::Upload{name,base64}=>{
                if base64.len()>174764 {return Err(invalid());}
                ctx.stage(db,name,STANDARD.decode(base64).map_err(|_|invalid())?).await?
            }
            Attachment::Shared{id}=>{
                if !seen.insert(id.clone()){return Err(ApiError::BadRequest("同一文件只需添加一次".into()));}
                let (name,size)=sqlx::query_as("SELECT f.name,length(f.content) FROM shared_files f LEFT JOIN shared_messages m ON m.team_id=f.team_id AND m.id=f.message_id
                    WHERE f.id=? AND f.team_id=? AND f.content IS NOT NULL AND (m.seq>? OR (f.message_id IS NULL AND f.member_id=? AND f.created_at>unixepoch()-86400))")
                    .bind(&id).bind(room).bind(boundary).bind(&acc.id).fetch_optional(&mut *db).await?.ok_or_else(unavailable)?;
                TeamFile{id,name,size}
            }
        });
    }
    Ok(files)
}

const SOURCE: &str =
    "FROM shared_files f JOIN shared_messages m ON m.team_id=f.team_id AND m.id=f.message_id
    WHERE f.team_id=?1 AND m.seq>?2 AND f.content IS NOT NULL";

pub(super) async fn list(
    State(state): State<AppState>,
    d: Device,
    Path(room): Path<String>,
    Query(q): Query<Filters>,
) -> ApiResult<Json<Vec<SharedFile>>> {
    if q.q.chars().count() > 240 {
        return Err(ApiError::BadRequest("请输入 240 字以内的文件名".into()));
    }
    let mut tx = state.db.begin().await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    let items=sqlx::query_as(&format!("SELECT f.id,f.name,length(f.content) AS size,f.pinned,f.member_id=?3 AS mine,m.display_name AS author,f.message_id,m.seq,m.created_at
        {SOURCE} AND (NOT ?4 OR f.member_id=?3) AND (NOT ?5 OR f.pinned) AND instr(lower(f.name),lower(?6))>0 ORDER BY m.seq DESC,f.rowid LIMIT 21 OFFSET ?7"))
        .bind(&room).bind(acc.visible_after).bind(&acc.id).bind(q.mine).bind(q.pinned).bind(q.q.trim()).bind(q.offset)
        .fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(items))
}

pub(super) async fn bytes(
    db: &mut SqliteConnection,
    room: &str,
    boundary: i64,
    file: &str,
) -> ApiResult<(String, Vec<u8>)> {
    let (name, hash, data): (String, String, Vec<u8>) = sqlx::query_as(&format!(
        "SELECT f.name,f.sha256,f.content {SOURCE} AND f.id=?3"
    ))
    .bind(room)
    .bind(boundary)
    .bind(file)
    .fetch_optional(db)
    .await?
    .ok_or_else(unavailable)?;
    if format!("{:x}", Sha256::digest(&data)) != hash {
        return Err(unavailable());
    }
    Ok((name, data))
}

pub(super) async fn download(
    State(state): State<AppState>,
    d: Device,
    Path((room, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let mut tx = state.db.begin().await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    let (name, data) = bytes(&mut tx, &room, acc.visible_after, &file).await?;
    tx.commit().await?;
    let disposition = format!(
        "attachment; filename*=UTF-8''{}",
        crate::routes::files::percent_encode(&name)
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, &disposition),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        data,
    )
        .into_response())
}

#[derive(Deserialize)]
pub(super) struct Pin {
    pinned: bool,
}

pub(super) async fn pin(
    State(state): State<AppState>,
    d: Device,
    Path((room, file)): Path<(String, String)>,
    Json(input): Json<Pin>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    acc.require_send(&state)?;
    if sqlx::query(&format!(
        "UPDATE shared_files SET pinned=?4 WHERE id IN (SELECT f.id {SOURCE} AND f.id=?3)"
    ))
    .bind(&room)
    .bind(acc.visible_after)
    .bind(&file)
    .bind(input.pinned)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 1
    {
        return Err(unavailable());
    }
    commit(&state, tx, &room, Change::new("files")).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn withdraw(
    State(state): State<AppState>,
    d: Device,
    Path((room, file)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let acc = access(&mut tx, &d, &room, false).await?;
    if sqlx::query(
        "DELETE FROM shared_files WHERE id=? AND team_id=? AND member_id=? AND message_id IS NULL",
    )
    .bind(&file)
    .bind(&room)
    .bind(&acc.id)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1
    {
        tx.commit().await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    acc.require_send(&state)?;
    let sender: String = sqlx::query_scalar(&format!("SELECT f.member_id {SOURCE} AND f.id=?3"))
        .bind(&room)
        .bind(acc.visible_after)
        .bind(&file)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(unavailable)?;
    if sender != acc.id {
        acc.require_owner()?;
    }
    sqlx::query("UPDATE shared_files SET content=NULL,pinned=0 WHERE id=?")
        .bind(&file)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE shared_assignments SET status='blocked',reason='files',finished_at=? WHERE team_id=?
        AND status IN ('queued','running') AND EXISTS (SELECT 1 FROM shared_messages m,json_each(m.files) j
        WHERE m.id=shared_assignments.message_id AND json_extract(j.value,'$.id')=?)")
        .bind(now_iso()).bind(&room).bind(&file).execute(&mut *tx).await?;
    commit(&state, tx, &room, Change::new("files")).await?;
    Ok(StatusCode::NO_CONTENT)
}
