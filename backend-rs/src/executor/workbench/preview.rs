use super::*;
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::task::AbortHandle;

struct Live {
    scope: String,
    address: SocketAddr,
    nonce: String,
    abort: AbortHandle,
}
struct Page {
    root: PathBuf,
    path: String,
    nonce: String,
}
static SERVERS: LazyLock<Mutex<HashMap<String, Live>>> = LazyLock::new(Mutex::default);
async fn content(State(page): State<Arc<Page>>, headers: HeaderMap) -> Result<String, StatusCode> {
    let token = headers
        .get("x-preview")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if !crate::services::crypto::constant_time_eq(token, &page.nonce) {
        return Err(StatusCode::NOT_FOUND);
    }
    files::text(&page.root, &page.path).map_err(|_| StatusCode::NOT_FOUND)
}
pub async fn start(scope: &str, root: &Path, path: &str, seconds: u64) -> ApiResult<String> {
    if !matches!(path.to_lowercase().rsplit('.').next(), Some("html" | "htm")) {
        return Err(ApiError::BadRequest("请选择 HTML 入口文件。".into()));
    }
    files::text(root, path)?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(ApiError::internal)?;
    let address = listener.local_addr().map_err(ApiError::internal)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let app = Router::new()
        .route("/", get(content))
        .with_state(Arc::new(Page {
            root: root.to_owned(),
            path: path.into(),
            nonce: nonce.clone(),
        }));
    let mut servers = SERVERS.lock().unwrap_or_else(|e| e.into_inner());
    let user = super::super::scope_root(scope);
    if servers
        .values()
        .filter(|s| super::super::scope_root(&s.scope) == user)
        .count()
        >= 2
    {
        return Err(ApiError::TooManyRequests("可结束一个预览后继续。".into()));
    }
    let key = id.clone();
    let handle = tokio::spawn(async move {
        let _ = tokio::time::timeout(
            Duration::from_secs(seconds),
            axum::serve(listener, app).into_future(),
        )
        .await;
        SERVERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
    });
    servers.insert(
        id.clone(),
        Live {
            scope: scope.to_owned(),
            address,
            nonce,
            abort: handle.abort_handle(),
        },
    );
    Ok(id)
}
pub fn stop_user(user: &str) {
    SERVERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, s| {
            if super::super::scope_root(&s.scope) != user {
                return true;
            }
            s.abort.abort();
            false
        });
}
pub async fn read(scope: &str, id: &str, stop: bool) -> ApiResult<Value> {
    let (address, nonce) = {
        let mut servers = SERVERS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(active) = servers.get(id).filter(|v| v.scope == scope) else {
            return Ok(json!({"status":"expired"}));
        };
        if stop {
            active.abort.abort();
            servers.remove(id);
            return Ok(json!({"status":"killed"}));
        }
        (active.address, active.nonce.clone())
    };
    let response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(ApiError::internal)?
        .get(format!("http://{address}/"))
        .header("x-preview", nonce)
        .send()
        .await
        .map_err(|_| missing())?;
    if !response.status().is_success() {
        return Err(missing());
    }
    let html = response.text().await.map_err(|_| missing())?;
    Ok(json!({"status":"running","port":address.port(),"html":html}))
}
