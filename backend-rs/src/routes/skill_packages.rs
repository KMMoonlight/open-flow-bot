use crate::{
    auth::Device,
    error::{ApiError, ApiResult},
    services::{
        audit,
        skills::{
            SkillStore,
            packages::{self, InstalledSkill, MarketSkill, PackagePreview, Prepared},
        },
    },
    state::AppState,
};
use axum::{
    Json,
    extract::{Multipart, Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

#[derive(Serialize, TS)]
pub struct SkillMarket {
    pub catalog: Vec<MarketSkill>,
    pub installed: Vec<InstalledSkill>,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PackageRequest {
    source: String,
    path: Option<String>,
    digest: Option<String>,
    revision: Option<String>,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PackageChange {
    action: String,
    revision: String,
}

fn store(state: &AppState, device: &Device) -> SkillStore {
    SkillStore::new(state.config.skills_dir_for_user(&device.user_id))
}

pub async fn list(State(state): State<AppState>, device: Device) -> ApiResult<Json<SkillMarket>> {
    Ok(Json(SkillMarket {
        catalog: packages::market()?,
        installed: store(&state, &device).installations()?,
    }))
}

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
    #[serde(default)]
    page: u32,
}

pub async fn search(
    _device: Device,
    Query(input): Query<Search>,
) -> ApiResult<Json<packages::DirectoryPage>> {
    Ok(Json(packages::directory(&input.q, input.page).await?))
}

pub async fn detail(
    State(state): State<AppState>,
    device: Device,
    Path(name): Path<String>,
) -> ApiResult<Json<PackagePreview>> {
    Ok(Json(store(&state, &device).package_detail(&name)?))
}

async fn read(mut form: Multipart) -> ApiResult<(PackageRequest, Prepared)> {
    let mut request = None;
    let mut files = vec![];
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|_| "请检查上传格式，文件合计最多 12 MB")?
    {
        let key = field.name().unwrap_or_default().to_owned();
        let filename = field.file_name().map(str::to_string);
        let body = field
            .bytes()
            .await
            .map_err(|_| "读取上传失败，请检查文件大小")?;
        match key.as_str() {
            "request" if request.is_none() && body.len() <= 4096 => {
                request = Some(
                    serde_json::from_slice::<PackageRequest>(&body)
                        .map_err(|_| "请检查安装参数")?,
                )
            }
            "file" if files.len() < 256 => {
                files.push((filename.ok_or("缺少文件名")?, body.to_vec()))
            }
            _ => return Err("请检查安装参数，单次最多上传 256 个文件".into()),
        }
    }
    let request = request.ok_or("请选择技能来源")?;
    let prepared = packages::prepare(&request.source, request.path.clone(), files).await?;
    Ok((request, prepared))
}

pub async fn preview(_device: Device, form: Multipart) -> ApiResult<Json<PackagePreview>> {
    Ok(Json(read(form).await?.1.preview))
}

pub async fn install(
    State(state): State<AppState>,
    device: Device,
    form: Multipart,
) -> ApiResult<Json<InstalledSkill>> {
    let (request, prepared) = read(form).await?;
    let package = prepared.selected()?;
    if request.digest.as_ref() != Some(&package.digest)
        && !(request.digest.is_none()
            && request.revision.is_none()
            && request.path.is_none()
            && (package.source.starts_with("market:")
                || package.source.starts_with("https://skills.sh/")))
    {
        return Err(ApiError::Conflict("技能内容已变化，请重新预览".into()));
    }
    let store = store(&state, &device);
    let updated = request.revision.is_some();
    let item =
        tokio::task::spawn_blocking(move || store.install(prepared, request.revision.as_deref()))
            .await
            .map_err(ApiError::internal)??;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        if updated {
            "skill.updated"
        } else {
            "skill.installed"
        },
        Some(&item.package.name),
        json!({"source":item.package.source,"digest":item.package.digest}),
    )
    .await;
    Ok(Json(item))
}

pub async fn change(
    State(state): State<AppState>,
    device: Device,
    Path(name): Path<String>,
    Json(input): Json<PackageChange>,
) -> ApiResult<StatusCode> {
    if input.action == "uninstall"
        && super::skills::job_skill_references(&state, &device.user_id)
            .await?
            .contains_key(&name)
    {
        return Err(ApiError::Conflict(
            "定时任务正在使用此技能，请先在任务中移除引用".into(),
        ));
    }
    let store = store(&state, &device);
    let id = name.clone();
    let action = input.action.clone();
    tokio::task::spawn_blocking(move || store.change_package(&id, &input.revision, &input.action))
        .await
        .map_err(ApiError::internal)??;
    let _ = audit::record(
        &state.db,
        Some(&device.id),
        "skill.changed",
        Some(&name),
        json!({"action":action}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
