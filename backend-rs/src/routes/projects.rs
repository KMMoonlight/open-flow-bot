use crate::{
    auth::Device,
    db::projects::{
        self, NewProject, ProjectAction, ProjectChoice, ProjectPreview, ProjectRevision,
        ProjectRoom, ProjectSelection, ProjectSummary,
    },
    error::{ApiError, ApiResult},
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    response::Response,
};
use serde::Deserialize;
use std::time::Duration;

pub async fn list(State(s): State<AppState>, d: Device) -> ApiResult<Json<Vec<ProjectSummary>>> {
    Ok(Json(projects::list(&s.db, &s.config, &d).await?))
}
pub async fn create(
    State(s): State<AppState>,
    d: Device,
    Json(b): Json<NewProject>,
) -> ApiResult<Json<ProjectRevision>> {
    Ok(Json(projects::create(&s.db, &s.config, &d, b).await?))
}
#[derive(Deserialize)]
pub struct Page {
    before: Option<i64>,
}
pub async fn room(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Query(q): Query<Page>,
) -> ApiResult<Json<ProjectRoom>> {
    Ok(Json(
        projects::room(&s.db, &s.config, &d, &p, q.before).await?,
    ))
}
pub async fn change(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Json(x): Json<ProjectAction>,
) -> ApiResult<Json<ProjectRevision>> {
    tokio::spawn(async move {
        let (result, job) = projects::change(&s.db, &s.config, &d, &p, x).await?;
        if let Some(job) = job {
            tokio::spawn(crate::services::projects::run(s, job));
        }
        Ok(Json(result))
    })
    .await
    .map_err(ApiError::internal)?
}
#[derive(Deserialize)]
pub struct Source {
    conversation_id: String,
}
pub async fn sources(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Query(q): Query<Source>,
) -> ApiResult<Json<Vec<ProjectChoice>>> {
    Ok(Json(
        projects::choices(&s.db, &s.config, &d, &p, &q.conversation_id).await?,
    ))
}
pub async fn preview(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Json(input): Json<ProjectSelection>,
) -> ApiResult<Json<ProjectPreview>> {
    Ok(Json(
        projects::preview(&s.db, &s.config, &d, &p, &input).await?,
    ))
}
pub async fn download(
    State(s): State<AppState>,
    d: Device,
    Path((p, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let item = projects::download(&s.db, &s.config, &d, &p, &id).await?;
    let filename = if item.kind == "file" {
        item.title
    } else {
        format!("{}-{}.md", item.title, item.id)
    };
    super::review::attachment(filename, item.text.into_bytes())
}
#[derive(Deserialize)]
pub struct Watch {
    revision: i64,
    membership: String,
}
pub async fn changes(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Query(w): Query<Watch>,
) -> ApiResult<Json<ProjectRevision>> {
    let end = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let revision = projects::revision(&s.db, &s.config, &d, &p, &w.membership).await?;
        if revision != w.revision || tokio::time::Instant::now() >= end {
            return Ok(Json(ProjectRevision { id: p, revision }));
        }
        tokio::time::sleep(Duration::from_millis(750)).await;
    }
}

pub(super) async fn private(mut response: Response) -> Response {
    use axum::http::{HeaderValue, header};
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

use projects::exchanges::{
    self, Exchange, ExchangeChange, ExchangeNotice, SharePreview, ShareSelection,
};

pub async fn share_preview(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Json(x): Json<ShareSelection>,
) -> ApiResult<Json<SharePreview>> {
    Ok(Json(exchanges::preview(&s.db, &s.config, &d, &p, x).await?))
}
pub async fn share(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Json(x): Json<ShareSelection>,
) -> ApiResult<Json<ExchangeNotice>> {
    Ok(Json(exchanges::start(&s.db, &s.config, &d, &p, x).await?))
}
pub async fn exchange(
    State(s): State<AppState>,
    d: Device,
    Path((p, id)): Path<(String, String)>,
) -> ApiResult<Json<Exchange>> {
    Ok(Json(exchanges::read(&s.db, &s.config, &d, &p, &id).await?))
}
pub async fn respond(
    State(s): State<AppState>,
    d: Device,
    Path((p, id)): Path<(String, String)>,
    Json(x): Json<ExchangeChange>,
) -> ApiResult<Json<ExchangeNotice>> {
    Ok(Json(
        exchanges::change(&s.db, &s.config, &d, &p, &id, x).await?,
    ))
}
pub async fn edition(
    State(s): State<AppState>,
    d: Device,
    Path((p, id, n)): Path<(String, String, i64)>,
) -> ApiResult<Response> {
    use axum::response::IntoResponse;
    let data = exchanges::read(&s.db, &s.config, &d, &p, &id).await?;
    let item = data
        .editions
        .into_iter()
        .find(|e| e.edition == n)
        .ok_or_else(|| crate::error::ApiError::NotFound("请选择有效版本".into()))?;
    Ok((
        [
            ("content-type", "text/plain; charset=utf-8".to_owned()),
            (
                "content-disposition",
                format!("attachment; filename=\"edition-{n}.txt\""),
            ),
        ],
        item.body,
    )
        .into_response())
}

use projects::session::{ProjectSession, SessionEdit};
pub async fn session(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
) -> ApiResult<Json<ProjectSession>> {
    Ok(Json(
        projects::session::read(&s.db, &s.config, &d, &p).await?,
    ))
}
pub async fn edit_session(
    State(s): State<AppState>,
    d: Device,
    Path(p): Path<String>,
    Json(x): Json<SessionEdit>,
) -> ApiResult<Json<ProjectSession>> {
    tokio::spawn(async move {
        if let Some(work) = projects::session::change(&s.db, &s.config, &d, &p, x).await? {
            tokio::spawn(crate::services::projects::session(s.clone(), work));
        }
        Ok(Json(
            projects::session::read(&s.db, &s.config, &d, &p).await?,
        ))
    })
    .await
    .map_err(ApiError::internal)?
}
