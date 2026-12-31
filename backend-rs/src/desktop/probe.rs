use anyhow::{Result, ensure};
use personal_agent_backend::{
    agent::{
        Provider,
        providers::MockProvider,
        types::{Message, ProviderEvent},
    },
    auth::hash_token,
    config::Config,
    db,
    desktop::Gateway,
    executor::{ExecutorConfig, SandboxMode, runner::run_command},
    routes,
    state::build_state,
};
use serde_json::{Value, json};
use sqlx::{Connection, SqliteConnection};
use std::{
    fs,
    net::TcpListener,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;
use uuid::Uuid;

pub async fn check() -> Result<Value> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let version = migrate(&root).await?;
    let total = sandbox(&root).await?;
    let (turns, requests) = gateway(&root, total).await?;
    Ok(
        json!({"protocol":1,"op":"checked","total":total,"sandbox":"seatbelt","turns":turns,"requests":requests,"network":"blocked","migrated_to":version}),
    )
}

async fn migrate(root: &Path) -> Result<i64> {
    let source = root.join("legacy.db");
    let mut old =
        SqliteConnection::connect(&format!("sqlite://{}?mode=rwc", source.display())).await?;
    let mut original = sqlx::migrate!("./migrations");
    original.migrations.to_mut().truncate(1);
    original.run(&mut old).await?;
    sqlx::query("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('legacy','旧会话','2025','2025')").execute(&mut old).await?;
    sqlx::query("INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES('m1','legacy','user','旧消息','2025')").execute(&mut old).await?;
    old.close().await?;
    let mut config = Config::build(root.join("state"))?;
    config.ensure_dirs()?;
    let target = config.data_dir.join("db/probe.db");
    config.database_url = format!("sqlite://{}", target.display());
    fs::copy(source, target)?;
    db::connect(&config).await?.close().await;
    let restored = db::connect(&config).await?;
    let version =
        sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(&restored)
            .await?;
    ensure!(version > 1);
    let count:i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversations c JOIN messages m ON m.conversation_id=c.id WHERE c.id='legacy' AND c.title='旧会话' AND c.bot_id='default' AND c.user_id='default' AND m.id='m1' AND m.role='user' AND m.content='旧消息'").fetch_one(&restored).await?;
    ensure!(count == 1, "未能读回旧会话和消息");
    restored.close().await;
    Ok(version)
}

async fn sandbox(root: &Path) -> Result<u32> {
    let mut executor = ExecutorConfig::from_env()?;
    ensure!(executor.sandbox_mode == SandboxMode::Seatbelt && !executor.sandbox_network);
    executor.workspace_dir = root.join("project");
    executor.files_dir = root.join("files");
    executor.snapshots_dir = root.join("snapshots");
    let cwd = executor.workspace_for("sample");
    fs::create_dir_all(&cwd)?;
    fs::create_dir_all(executor.files_for("sample"))?;
    let sentinel = cwd.join("../../private");
    ensure!(sentinel.parent().unwrap().canonicalize()? == root);
    fs::write(&sentinel, "private")?;
    ensure!(fs::read_to_string(root.join("private"))? == "private");
    fs::write(
        cwd.join("orders.csv"),
        "name,total\nPRIVATE-ROW-A,11\nPRIVATE-ROW-B,12\n",
    )?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let control = Command::new("/usr/bin/nc")
        .env_clear()
        .args(["-nvz", "-w", "1", "127.0.0.1", &port.to_string()])
        .output()?;
    ensure!(control.status.success(), "本机连接对照失败");
    drop(listener.accept()?);
    let script = format!(
        r#"set -e
denied() {{
    case "$1" in
        *"Operation not permitted"*|*"Permission denied"*) return 0 ;;
        *) exit 24 ;;
    esac
}}
/bin/cat orders.csv > copy.csv
if err=$(/bin/cat ../../private 2>&1); then exit 20; fi
denied "$err"
if err=$( (echo x > ../../escaped) 2>&1); then exit 21; fi
denied "$err"
if err=$(/usr/bin/nc -nvz -w 1 127.0.0.1 {port} 2>&1); then exit 22; fi
denied "$err"
/usr/bin/awk -F, 'NR>1 {{s+=$2}} END {{print s}}' copy.csv > result.txt"#
    );
    let result = run_command(&executor, "sample", &script, &cwd, 8, None).await?;
    ensure!(
        result.exit_code == Some(0) && !root.join("escaped").exists(),
        "项目隔离检查失败 {:?}",
        result
    );
    ensure!(
        matches!(listener.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock),
        "沙箱连接了本机端口"
    );
    ensure!(fs::read(cwd.join("orders.csv"))? == fs::read(cwd.join("copy.csv"))?);
    let total = fs::read_to_string(cwd.join("result.txt"))?
        .trim()
        .parse::<u32>()?;
    ensure!(total == 23);
    Ok(total)
}

#[derive(Default)]
struct ProbeProvider(AtomicUsize);

#[async_trait::async_trait]
impl Provider for ProbeProvider {
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        ensure!(
            tools.is_empty()
                && model == "mock-1"
                && json!(messages) == json!([Message::user("/echo 23")])
        );
        MockProvider.stream(messages, tools, model, tx).await
    }
}

async fn gateway(root: &Path, total: u32) -> Result<(i64, usize)> {
    let mut config = Config::build(root.join("gateway"))?;
    config.database_url = format!(
        "sqlite://{}/db/gateway.db?mode=rwc",
        config.data_dir.display()
    );
    config.model_provider = "mock".into();
    config.gateway_only = true;
    let state = build_state(config).await?;
    let db = state.db.clone();
    let provider = Arc::new(ProbeProvider::default());
    state
        .runtime
        .providers
        .register("mock", provider.clone(), Some("mock-1".into()));
    let token = Uuid::new_v4().to_string();
    db::devices::create(
        &db,
        "probe",
        "default",
        "probe",
        "macos",
        &hash_token(&token),
        &db::now_iso(),
    )
    .await?;
    let turns = || sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM turns").fetch_one(&db);
    let before = turns().await?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let router = routes::app(state).layer(axum::middleware::from_fn(
        |req: axum::extract::Request, next: axum::middleware::Next| async move {
            match req.uri().path() {
                "/v1/capabilities" | "/v1/inference/models" | "/v1/inference/requests" => {
                    Ok(next.run(req).await)
                }
                _ => Err(axum::http::StatusCode::NOT_FOUND),
            }
        },
    ));
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let client = Gateway::connect(format!("http://{addr}"), token).await?;
    ensure!(client.preferred() == Some(("mock", "mock-1")));
    let body = json!({"protocol":1,"request_id":"probe","model_id":"mock/mock-1","purpose":"interactive","messages":[Message::user(format!("/echo {total}"))],"tools":[]});
    let (tx, mut rx) = mpsc::channel(16);
    tokio::time::timeout(Duration::from_secs(10), client.infer(body, tx)).await??;
    server.abort();
    let _ = server.await;
    let mut text = String::new();
    loop {
        match rx.recv().await {
            Some(ProviderEvent::Text(chunk)) => text.push_str(&chunk),
            Some(ProviderEvent::Usage { .. }) => (),
            Some(ProviderEvent::Done) => break,
            _ => anyhow::bail!("未收到完整推理结果"),
        }
    }
    ensure!(text == total.to_string());
    let count = provider.0.load(Ordering::SeqCst);
    let increase = turns().await? - before;
    ensure!(count == 1 && increase == 0, "模型调用次数或回合增量不符");
    db.close().await;
    Ok((increase, count))
}
