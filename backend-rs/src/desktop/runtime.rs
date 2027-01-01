use super::Gateway;
use crate::{
    agent::executor_client::ExecutorClient,
    auth,
    config::Config,
    db,
    executor::{ExecutorConfig, SandboxMode},
    routes,
    state::{AppState, build_with_executor},
};
use anyhow::{Context, Result, ensure};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::{Value, json};
use std::{fs::File, time::Duration};
use tower::ServiceExt;

pub struct Workspace {
    pub state: AppState,
    router: axum::Router,
    key: String,
    _lock: File,
    browser: Option<tokio::process::Child>,
}

impl Workspace {
    pub async fn open(hello: &Value) -> Result<Self> {
        let gateway = Gateway::connect(
            hello["server"].as_str().context("服务器地址缺失")?.into(),
            hello["token"].as_str().context("请重新登录")?.into(),
        )
        .await?;
        ensure!(
            gateway.identity["local_agent"] == true
                && gateway.identity["user_id"] == hello["user_id"]
                && gateway.identity["device_id"] == hello["device_id"],
            "账号已切换"
        );
        let mut config = Config::from_env()?;
        ensure!(!config.gateway_only);
        config.ensure_dirs()?;
        let lock = File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(config.data_dir.join("host.lock"))?;
        lock.try_lock().context("此账号的本机工作区已打开")?;
        ensure!(
            !config.data_dir.join(".desktop-import.json").try_exists()?,
            "上次迁移尚未完成，请重新执行原迁移命令后登录"
        );
        let mut executor = ExecutorConfig::from_env()?;
        ensure!(
            executor.sandbox_mode == SandboxMode::Seatbelt && !executor.sandbox_network,
            "本机沙箱检查失败"
        );
        executor.token = uuid::Uuid::new_v4().to_string();
        let browser = super::browser::launch(&mut executor, &config.data_dir).await;
        config.browser_enabled = browser.is_some();
        config.provider_retries = 1;
        config.rate_limit_enabled = false;
        config.model_fallback = None;
        config.model_provider = gateway.preferred().map(|p| p.0).unwrap_or_default().into();
        config.bot_teams_enabled = true;
        config.turn_pause_enabled = true;
        config.execution_records_enabled = true;
        config.conversation_queue_enabled = true;
        config.turn_instructions_enabled = true;
        super::grants::initialize(&config).await?;
        let state = build_with_executor(config, ExecutorClient::local(executor)).await?;
        super::bindings::init(&state.db).await?;
        gateway.register(&state.runtime.providers)?;
        let key = uuid::Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO devices(id,user_id,name,platform,token_hash,created_at) VALUES('local','default','本机','macos',?,?) ON CONFLICT(id) DO UPDATE SET token_hash=excluded.token_hash,revoked_at=NULL")
            .bind(auth::hash_token(&key)).bind(db::now_iso()).execute(&state.db).await?;
        if let Some((provider, model)) = gateway.preferred() {
            for (name, value) in [("model_provider", provider), ("model", model)] {
                sqlx::query("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
                    .bind(name).bind(value).execute(&state.db).await?;
            }
        }
        state.restore_work().await?;
        state.memories.start_sync();
        if state.config.scheduler_enabled {
            state.scheduler.start().await;
        }
        tokio::spawn(crate::services::conversation_queue::dispatcher::run(
            state.clone(),
        ));
        let mcp = state.mcp.clone();
        tokio::spawn(async move {
            let _ = mcp.refresh_all().await;
        });
        let router = routes::app(state.clone());
        if gateway.identity["shared_teams"] == 1 {
            tokio::spawn(gateway.clone().run_groups(state.db.clone()));
        }
        let watch = state.clone();
        tokio::spawn(async move {
            let mut expires = tokio::time::Instant::now() + Duration::from_secs(180);
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                match gateway.get("/v1/capabilities").await {
                    Ok(v)
                        if v["local_agent"] == true
                            && v["device_id"] == gateway.identity["device_id"]
                            && v["user_id"] == gateway.identity["user_id"] =>
                    {
                        expires = tokio::time::Instant::now() + Duration::from_secs(180);
                        continue;
                    }
                    Err(e)
                        if !e
                            .downcast_ref::<reqwest::Error>()
                            .and_then(|e| e.status())
                            .is_some_and(|s| matches!(s.as_u16(), 401 | 403))
                            && tokio::time::Instant::now() < expires =>
                    {
                        continue;
                    }
                    _ => {}
                }
                let _ = watch.executor.resources("default", "stop").await;
                std::process::exit(3);
            }
        });
        Ok(Self {
            router,
            state,
            key,
            _lock: lock,
            browser,
        })
    }

    pub async fn request(&self, frame: &Value) -> Result<Value> {
        if frame["op"] == "project" {
            return super::grants::action(&self.state, frame).await;
        }
        let path = frame["path"].as_str().context("需要请求路径")?;
        let route = path.split('?').next().unwrap_or_default();
        if route == "/v1/local-bindings" && frame["method"] == "POST" {
            let data = BASE64_STANDARD.decode(frame["data"].as_str().context("请提供本机助手")?)?;
            super::bindings::store(&self.state.db, serde_json::from_slice(&data)?).await?;
            return Ok(
                json!({"status":200,"headers":{"content-type":"application/json"},"data":"e30="}),
            );
        }
        let family = route
            .strip_prefix("/v1/")
            .and_then(|p| p.split('/').next())
            .context("需要本机路径")?;
        ensure!(
            matches!(
                family,
                "me" | "approvals"
                    | "avatars"
                    | "board-notes"
                    | "boards"
                    | "bots"
                    | "browser"
                    | "conversations"
                    | "documents"
                    | "drafts"
                    | "executions"
                    | "file-checks"
                    | "files"
                    | "goals"
                    | "heartbeat"
                    | "hooks"
                    | "job-runs"
                    | "jobs"
                    | "lifecycle-hooks"
                    | "lookup"
                    | "mcp"
                    | "memories"
                    | "memory-control"
                    | "model-choices"
                    | "models"
                    | "notifications"
                    | "projects"
                    | "reports"
                    | "routines"
                    | "search"
                    | "secrets"
                    | "settings"
                    | "skill-library"
                    | "skill-packages"
                    | "skills"
                    | "snapshots"
                    | "subagents"
                    | "sync"
                    | "teams"
                    | "turns"
                    | "workspace"
            ),
            "该操作不在本机工作区内"
        );
        let mut request = Request::builder()
            .uri(path)
            .method(frame["method"].as_str().unwrap_or("GET"))
            .header("authorization", format!("Bearer {}", self.key));
        if let Some(content) = frame["contentType"].as_str() {
            request = request.header("content-type", content);
        }
        let bytes = BASE64_STANDARD.decode(frame["data"].as_str().unwrap_or(""))?;
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::from(bytes))?)
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let data = to_bytes(body, 51 * 1024 * 1024).await?;
        let mut headers = serde_json::Map::new();
        for name in [
            "content-type",
            "content-disposition",
            "etag",
            "cache-control",
        ] {
            if let Some(value) = parts.headers.get(name).and_then(|v| v.to_str().ok()) {
                headers.insert(name.into(), json!(value));
            }
        }
        Ok(
            json!({"status":parts.status.as_u16(),"headers":headers,"data":BASE64_STANDARD.encode(data)}),
        )
    }

    pub async fn stop(&mut self) {
        if let Some(browser) = self.browser.as_mut() {
            browser.stdin.take();
            let _ = tokio::time::timeout(Duration::from_secs(2), browser.wait()).await;
        }
        let _ = self.state.executor.resources("default", "stop").await;
        super::grants::end_session().await;
    }
}
