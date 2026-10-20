use std::path::PathBuf;

use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::FromRow;

use crate::auth::Device;
use crate::db::now_iso;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const MAX_FILE_BYTES: usize = 50 * 1024 * 1024;

#[derive(Debug, FromRow)]
struct FileRow {
    id: String,
    sha256: String,
    name: String,
    mime: String,
    size: i64,
    path: String,
    created_at: String,
}

pub async fn upload(
    State(state): State<AppState>,
    _device: Device,
    mut multipart: Multipart,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let mut upload = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|error| ApiError::BadRequest(format!("invalid multipart: {error}")))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let name = field.file_name().unwrap_or("upload.bin").to_string();
        let mime = field
            .content_type()
            .unwrap_or("application/octet-stream")
            .to_string();
        let data = field
            .bytes()
            .await
            .map_err(|error| ApiError::BadRequest(format!("read upload failed: {error}")))?;
        upload = Some((name, mime, data));
        break;
    }
    let Some((name, mime, data)) = upload else {
        return Err(ApiError::BadRequest("file field is required".into()));
    };
    if data.len() > MAX_FILE_BYTES {
        return Err(ApiError::BadRequest("file is larger than 50MB".into()));
    }
    let digest = format!("{:x}", Sha256::digest(&data));
    let files_dir = state.config.files_dir();
    tokio::fs::create_dir_all(&files_dir)
        .await
        .map_err(ApiError::internal)?;
    let path = files_dir.join(&digest);
    if !path.exists() {
        tokio::fs::write(&path, &data)
            .await
            .map_err(ApiError::internal)?;
    }
    let file_id = uuid::Uuid::new_v4().simple().to_string();
    let created = now_iso();
    sqlx::query(
        "INSERT INTO files(id, sha256, name, mime, size, path, created_at) VALUES(?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&file_id)
    .bind(&digest)
    .bind(name.chars().take(200).collect::<String>())
    .bind(&mime)
    .bind(data.len() as i64)
    .bind(path.to_string_lossy().to_string())
    .bind(&created)
    .execute(&state.db)
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": file_id,
            "name": name.chars().take(200).collect::<String>(),
            "mime": mime,
            "size": data.len(),
            "sha256": digest,
            "created_at": created,
        })),
    ))
}

pub async fn list(State(state): State<AppState>, _device: Device) -> ApiResult<Json<Value>> {
    let rows: Vec<FileRow> =
        sqlx::query_as("SELECT * FROM files ORDER BY created_at DESC LIMIT 100")
            .fetch_all(&state.db)
            .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "name": row.name,
                "mime": row.mime,
                "size": row.size,
                "sha256": row.sha256,
                "created_at": row.created_at,
            })
        })
        .collect();
    Ok(Json(Value::Array(items)))
}

pub async fn download(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    _device: Device,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let row: Option<FileRow> = sqlx::query_as("SELECT * FROM files WHERE id = ?")
        .bind(&file_id)
        .fetch_optional(&state.db)
        .await?;
    let Some(row) = row else {
        return Err(ApiError::NotFound("file not found".into()));
    };
    let files_dir = std::fs::canonicalize(state.config.files_dir()).map_err(ApiError::internal)?;
    let path = std::fs::canonicalize(PathBuf::from(&row.path))
        .map_err(|_| ApiError::NotFound("file is missing".into()))?;
    if !path.starts_with(&files_dir) {
        return Err(ApiError::NotFound("file is missing".into()));
    }
    let data = tokio::fs::read(&path).await.map_err(ApiError::internal)?;
    let total = data.len();

    let mut response_headers = HeaderMap::new();
    response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    let disposition = format!("inline; filename*=UTF-8''{}", percent_encode(&row.name));
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        response_headers.insert(header::CONTENT_DISPOSITION, value);
    }

    if let Some(range) = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
    {
        let (start, end) = parse_range(range, total)
            .ok_or_else(|| ApiError::BadRequest("invalid range".into()))?;
        let chunk = data[start..=end].to_vec();
        if let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) {
            response_headers.insert(header::CONTENT_RANGE, value);
        }
        let mut response = Response::new(Body::from(chunk));
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        response_headers.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&(end - start + 1).to_string()).unwrap(),
        );
        *response.headers_mut() = response_headers;
        if let Ok(value) = HeaderValue::from_str(&row.mime) {
            response.headers_mut().insert(header::CONTENT_TYPE, value);
        }
        return Ok(response);
    }

    response_headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&total.to_string()).unwrap(),
    );
    if let Ok(value) = HeaderValue::from_str(&row.mime) {
        response_headers.insert(header::CONTENT_TYPE, value);
    }
    let mut response = Response::new(Body::from(data));
    *response.headers_mut() = response_headers;
    Ok(response.into_response())
}

fn parse_range(value: &str, total: usize) -> Option<(usize, usize)> {
    let value = value.strip_prefix("bytes=")?;
    let (start, end) = value.split_once('-')?;
    let start = if start.is_empty() {
        0
    } else {
        start.parse().ok()?
    };
    let end = if end.is_empty() {
        total.saturating_sub(1)
    } else {
        end.parse::<usize>().ok()?.min(total.saturating_sub(1))
    };
    if total == 0 || start > end || start >= total {
        return None;
    }
    Some((start, end))
}

fn percent_encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}
