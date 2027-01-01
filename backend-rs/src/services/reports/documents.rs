use super::*;
use reqwest::{Method, StatusCode, Url};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadDocument {
    pub link: String,
    pub revision: i64,
    pub file: String,
}
#[derive(Serialize, ts_rs::TS)]
pub struct DocumentText {
    pub name: String,
    pub text: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewDocument {
    pub turn: String,
    pub target: String,
    pub target_revision: i64,
    pub body: String,
    #[serde(default)]
    pub files: Vec<String>,
}

fn client() -> ApiResult<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("open-flow-bot-reports/1")
        .build()
        .map_err(|_| unavailable())
}

fn unavailable() -> ApiError {
    ApiError::ServiceUnavailable("请管理员连接 WebDAV 文档目录".into())
}
fn reconnect() -> ApiError {
    ApiError::Forbidden("请核对服务账号、目录和应用密码后重新连接".into())
}

pub(crate) fn root() -> ApiResult<Url> {
    let raw = std::env::var("WENCY_WEBDAV_ROOT").map_err(|_| unavailable())?;
    let mut url = Url::parse(raw.trim()).map_err(|_| unavailable())?;
    let local =
        cfg!(debug_assertions) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1");
    if (!local && url.scheme() != "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(unavailable());
    }
    url.path_segments_mut()
        .map_err(|_| unavailable())?
        .pop_if_empty()
        .push("");
    Ok(url)
}

fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 196
        && !s.starts_with('.')
        && s == s.trim()
        && !s.contains(['/', '\\', ':', '?', '#', '%'])
        && !s.chars().any(char::is_control)
}
pub(super) fn folder(raw: &str) -> ApiResult<String> {
    let path = raw.trim().trim_matches('/');
    if path.len() > 500 || path.split('/').count() > 8 || !path.split('/').all(segment) {
        return Err(bad("请填写文档目录名，例如 团队/周报"));
    }
    Ok(path.to_owned())
}

fn endpoint(dest: &ReportLink, name: &str) -> ApiResult<Url> {
    let mut url = root()?;
    if dest.kind != "webdav" || dest.service.as_deref() != Some(url.as_str()) {
        return Err(reconnect());
    }
    if !name.is_empty() && !segment(name) {
        return Err(bad("请选择此目录内的文件名"));
    }
    let subdir = folder(&dest.scope)?;
    url.path_segments_mut()
        .map_err(|_| unavailable())?
        .pop_if_empty()
        .extend(subdir.split('/'))
        .push(name);
    Ok(url)
}
pub(super) async fn verify(dest: &ReportLink, secret: &str) -> ApiResult<()> {
    if secret.trim().is_empty() || secret.len() > 4096 {
        return Err(reconnect());
    }
    let r=client()?.request(Method::from_bytes(b"PROPFIND").expect("method"),endpoint(dest,"")?)
        .header("Depth","0").basic_auth(&dest.account,Some(secret))
        .header("Content-Type","application/xml")
        .body(r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#)
        .send().await.map_err(|_|unavailable())?;
    if r.status() != StatusCode::MULTI_STATUS {
        return Err(reconnect());
    }
    let raw = bounded(r, 65536).await?;
    if !String::from_utf8_lossy(&raw)
        .to_lowercase()
        .contains("collection")
    {
        return Err(reconnect());
    }
    Ok(())
}

async fn bounded(mut r: reqwest::Response, max: usize) -> ApiResult<Vec<u8>> {
    let mut data = Vec::new();
    while let Some(block) = r.chunk().await.map_err(|_| unavailable())? {
        if data.len() + block.len() > max {
            return Err(ApiError::PayloadTooLarge("请选择较小的文档".into()));
        }
        data.extend_from_slice(&block);
    }
    Ok(data)
}

impl Context {
    pub async fn read_document(&self, device: &Device, b: ReadDocument) -> ApiResult<DocumentText> {
        let user = &device.user_id;
        self.allow(user, "webdav_documents")?;
        let dest = link(&mut *self.db.acquire().await?, user, &b.link, "webdav").await?;
        if dest.revision != b.revision {
            return Err(store::changed());
        }
        let url = endpoint(&dest, &b.file)?;
        let token = self.token(user, &dest).await?;
        let res = client()?
            .get(url)
            .basic_auth(&dest.account, Some(token))
            .send()
            .await
            .map_err(|_| unavailable())?;
        match res.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Err(bad("请核对目录中的文件名")),
            _ => return Err(reconnect()),
        }
        let text = String::from_utf8(bounded(res, 512 * 1024).await?)
            .map_err(|_| bad("请选择 UTF-8 文本文档"))?;
        if text.contains('\0') {
            return Err(bad("请选择 UTF-8 文本文档"));
        }
        let mut tx = self.db.begin().await?;
        if link(&mut tx, user, &b.link, "webdav").await?.revision != b.revision
            || !db::devices::current_in(&mut tx, device).await?
        {
            return Err(store::changed());
        }
        log(
            &mut tx,
            user,
            Some(&device.id),
            &b.link,
            "read_document",
            b.revision,
        )
        .await?;
        tx.commit().await?;
        Ok(DocumentText { name: b.file, text })
    }

    pub async fn new_document(&self, device: &Device, b: NewDocument) -> ApiResult<ReportDraft> {
        let u = &device.user_id;
        self.allow(u, "webdav_documents")?;
        self.allow(u, "report_delivery")?;
        if b.body.trim().is_empty() || b.body.len() > 128000 {
            return Err(bad("请填写 128 KB 以内的正文"));
        }
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if !db::devices::current_in(&mut tx, device).await? {
            return Err(ApiError::Unauthorized("请登录后继续".into()));
        }
        let dest = link(&mut tx, u, &b.target, "webdav").await?;
        let source = store::original(&mut tx, u, &b.turn).await?;
        if dest.bot_id != source.bot || dest.revision != b.target_revision {
            return Err(store::changed());
        }
        let files = store::manifest(&mut tx, u, &b.files).await?;
        let id = id();
        let now = db::now_iso();
        let d = ReportDraft {
            plan: format!("document-{id}"),
            id,
            revision: 1,
            state: "draft".into(),
            trial: false,
            repo: source.title.clone(),
            source: source.turn.clone(),
            target: b.target,
            start: now.clone(),
            end: now.clone(),
            checked_at: now,
            pulls: vec![],
            body: b.body,
            source_revision: source.seq,
            target_revision: b.target_revision,
            confirmed_by: None,
            confirmed_at: None,
            approved_version: None,
            delivery_key: None,
            receipt: None,
            detail: String::new(),
            chat: Some(source),
            files,
            digest: None,
        };
        store::save(&mut tx, u, &d).await?;
        log(&mut tx, u, Some(&device.id), &d.id, "document_draft", 1).await?;
        tx.commit().await?;
        Ok(d)
    }

    pub(super) async fn package(&self, user: &str, d: &ReportDraft) -> ApiResult<Vec<u8>> {
        if d.files.is_empty() {
            return Ok(d.body.as_bytes().to_vec());
        }
        let root = tokio::fs::canonicalize(self.config.files_dir_for_user(user))
            .await
            .map_err(|_| store::missing())?;
        let mut payloads = vec![];
        for f in &d.files {
            let row = db::files::find_for_user(&self.db, &f.id, user)
                .await?
                .ok_or_else(store::missing)?;
            let path = tokio::fs::canonicalize(&row.path)
                .await
                .map_err(|_| store::missing())?;
            if !path.starts_with(&root)
                || row.sha256 != f.sha256
                || row.size != f.size
                || !segment(&f.name)
            {
                return Err(bad("请重新选择本次需要的文件"));
            }
            let bytes = tokio::fs::read(path).await.map_err(|_| store::missing())?;
            if digest(&bytes) != f.sha256 {
                return Err(store::changed());
            }
            payloads.push((f.name.clone(), bytes));
        }
        let mut bundle = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        bundle
            .start_file("正文.md", opts)
            .map_err(ApiError::internal)?;
        bundle
            .write_all(d.body.as_bytes())
            .map_err(ApiError::internal)?;
        for (i, (name, data)) in payloads.iter().enumerate() {
            bundle
                .start_file(format!("{:02}-{name}", i + 1), opts)
                .map_err(ApiError::internal)?;
            bundle.write_all(data).map_err(ApiError::internal)?;
        }
        Ok(bundle.finish().map_err(ApiError::internal)?.into_inner())
    }
}

pub(super) fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn filename(d: &ReportDraft, prefix: &str) -> String {
    let version = d.approved_version.unwrap_or(d.revision);
    let extension = if d.files.is_empty() { "md" } else { "zip" };
    format!("{prefix}-{}-v{version}.{extension}", d.id)
}

impl Context {
    pub(super) async fn remote_receipt(
        &self,
        user: &str,
        dest: &ReportLink,
        d: &ReportDraft,
        payload: Vec<u8>,
        check: bool,
    ) -> delivery::Receipt {
        use delivery::Receipt::*;
        let Ok(client) = client() else {
            return Unknown;
        };
        let Ok(mut url) = endpoint(dest, &filename(d, "open-flow-bot")) else {
            return Unknown;
        };
        let Ok(secret) = self.token(user, dest).await else {
            return Unknown;
        };
        let mut rejected = false;
        if !check {
            let response = client
                .put(url.clone())
                .basic_auth(&dest.account, Some(&secret))
                .header("If-None-Match", "*")
                .header(
                    "Content-Type",
                    if d.files.is_empty() {
                        "text/markdown; charset=utf-8"
                    } else {
                        "application/zip"
                    },
                )
                .body(payload)
                .send()
                .await;
            rejected = response.is_ok_and(|r| {
                matches!(
                    r.status().as_u16(),
                    400 | 401 | 403 | 404 | 405 | 409 | 413 | 415 | 423 | 507
                )
            });
        }
        let read = |url: &Url| {
            client
                .get(url.clone())
                .basic_auth(&dest.account, Some(&secret))
                .header("Cache-Control", "no-cache")
                .send()
        };
        let Ok(mut res) = read(&url).await else {
            return Unknown;
        };
        if check && res.status() == StatusCode::NOT_FOUND {
            let Ok(legacy) = endpoint(dest, &filename(d, "Wency")) else {
                return Unknown;
            };
            let Ok(response) = read(&legacy).await else {
                return Unknown;
            };
            url = legacy;
            res = response;
        }
        match res.status() {
            StatusCode::OK => {
                let Ok(body) = bounded(res, 18 * 1024 * 1024).await else {
                    return Unknown;
                };
                if d.digest.as_deref() == Some(digest(&body).as_str()) {
                    Received(url.to_string())
                } else {
                    Unknown
                }
            }
            StatusCode::NOT_FOUND if check || rejected => Absent,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if rejected => Absent,
            _ => Unknown,
        }
    }
}
