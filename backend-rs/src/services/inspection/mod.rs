use crate::{
    db,
    error::{ApiError, ApiResult},
    services::{boards, review},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, process::Stdio, sync::LazyLock, time::Duration};
use tokio::{process::Command, sync::Semaphore};
use ts_rs::TS;

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CheckFile {
    pub kind: String,
    pub id: String,
    pub key: Option<String>,
    pub sha256: Option<String>,
}
#[derive(Serialize, Deserialize, TS)]
pub struct CheckTable {
    pub name: String,
    pub count: usize,
    pub rows: Vec<Vec<String>>,
    pub types: Vec<String>,
    pub totals: Vec<String>,
    pub formulas: usize,
}
#[derive(Serialize, Deserialize, TS)]
pub struct CheckPage {
    pub number: usize,
    pub image: String,
    pub text: String,
    pub findings: Vec<String>,
    pub ocr_confidence: Option<f64>,
}
#[derive(Serialize, Deserialize, TS, Default)]
pub struct CheckOutput {
    #[serde(default)]
    pub tables: Vec<CheckTable>,
    #[serde(default)]
    pub pages: Vec<CheckPage>,
    #[serde(default)]
    pub findings: Vec<String>,
    pub html: Option<String>,
    pub text: Option<String>,
}
#[derive(Serialize, TS)]
pub struct DocumentCheck {
    pub name: String,
    pub format: String,
    pub sha256: String,
    pub size: usize,
    pub state: String,
    pub output: CheckOutput,
}
fn conflict() -> ApiError {
    ApiError::Conflict("文件版本已更新，请重新检查".into())
}
fn missing() -> ApiError {
    ApiError::NotFound("请选择本次交付或我的文件中的原件".into())
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub async fn original(
    state: &AppState,
    user: &str,
    input: &CheckFile,
) -> ApiResult<(String, Vec<u8>)> {
    let (name, bytes) = match input.kind.as_str() {
        "upload" => {
            let row = db::files::find_for_user(&state.db, &input.id, user)
                .await?
                .ok_or_else(missing)?;
            let path = review::attachment_path(state, user, &row).await?;
            let data = tokio::fs::read(path).await.map_err(|_| conflict())?;
            if digest(&data) != row.sha256 {
                return Err(conflict());
            }
            (row.name, data)
        }
        "turn" if state.config.review_for(user) => {
            review::download(
                state,
                user,
                &input.id,
                input.key.as_deref().ok_or_else(missing)?,
            )
            .await?
        }
        "board" => {
            boards::download(
                state,
                user,
                &input.id,
                input.key.as_deref().ok_or_else(missing)?,
            )
            .await?
        }
        _ => return Err(missing()),
    };
    if input.sha256.as_ref().is_some_and(|h| *h != digest(&bytes)) {
        return Err(conflict());
    }
    Ok((name, bytes))
}
const MAX_BYTES: usize = 12 * 1024 * 1024;
const MAX_OUTPUT: u64 = 14 * 1024 * 1024;
static WORKERS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));
fn limited(text: &str) -> CheckOutput {
    CheckOutput {
        findings: vec![text.into()],
        ..Default::default()
    }
}
pub async fn check(state: &AppState, user: &str, input: &CheckFile) -> ApiResult<DocumentCheck> {
    if !state.config.permits("file_review", user) {
        return Err(ApiError::Forbidden("可从文件列表下载原件".into()));
    }
    let _permit = WORKERS
        .try_acquire()
        .map_err(|_| ApiError::TooManyRequests("文件检查正在进行，请稍后重试".into()))?;
    let (name, bytes) = original(state, user, input).await?;
    let ext = Path::new(&name)
        .extension()
        .and_then(|p| p.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let allowed = std::env::var("FILE_REVIEW_FORMATS")
        .unwrap_or_else(|_| "csv,xlsx,md,docx,pptx,pdf,html,htm".into());
    let sha256 = digest(&bytes);
    let output = if bytes.len() > MAX_BYTES {
        limited("文件超过 12 MB 预览范围，可下载原件")
    } else if !matches!(
        ext.as_str(),
        "csv" | "xlsx" | "md" | "docx" | "pptx" | "pdf" | "htm" | "html"
    ) || !allowed
        .split(',')
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(&ext))
    {
        limited("此格式可直接下载原件")
    } else {
        render(&bytes, &ext)
            .await
            .unwrap_or_else(|_| limited("预览生成中断，可重试或下载原件"))
    };
    let result = if output.findings.is_empty()
        && output.pages.iter().all(|p| p.findings.is_empty())
        && (!output.tables.is_empty()
            || !output.pages.is_empty()
            || output.html.is_some()
            || output.text.is_some())
    {
        "checked"
    } else {
        "review"
    };
    Ok(DocumentCheck {
        name,
        format: ext,
        sha256,
        size: bytes.len(),
        state: result.into(),
        output,
    })
}
async fn render(bytes: &[u8], ext: &str) -> anyhow::Result<CheckOutput> {
    let root = tempfile::Builder::new()
        .prefix("wency-inspect-")
        .tempdir()?;
    let path = root.path().canonicalize()?;
    tokio::fs::write(path.join(format!("source.{ext}")), bytes).await?;
    tokio::fs::write(path.join("inspect_file.py"), include_str!("worker.py")).await?;
    let python = std::env::var("FILE_REVIEW_PYTHON").unwrap_or_else(|_| "python3".to_owned());
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("/usr/bin/sandbox-exec");
        c.arg("-p").arg("(version 1)(allow default)(deny network-outbound (remote ip))(deny network-inbound (local ip))").arg(&python);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new(python);
    cmd.current_dir(&path)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &path)
        .env("TMPDIR", &path)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .args(["-I", "-B", "inspect_file.py", ext])
        .arg(if std::env::var("FILE_REVIEW_OCR").as_deref() == Ok("1") {
            "ocr"
        } else {
            "text"
        })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn()?;
    #[cfg(unix)]
    let guard = Group(child.id().map(|p| p as i32));
    let status = tokio::time::timeout(Duration::from_secs(55), child.wait()).await??;
    #[cfg(unix)]
    drop(guard);
    anyhow::ensure!(status.success(), "worker ended");
    let file = path.join("check.json");
    let meta = tokio::fs::symlink_metadata(&file).await?;
    anyhow::ensure!(meta.is_file() && meta.len() <= MAX_OUTPUT, "worker size");
    Ok(serde_json::from_slice(&tokio::fs::read(file).await?)?)
}
#[cfg(unix)]
struct Group(Option<i32>);
#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0.filter(|p| *p > 1) {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
}
