#[path = "../desktop/wire.rs"]
mod wire;

use anyhow::{Result, ensure};
#[path = "../desktop/catalog.rs"]
mod catalog;
#[path = "../desktop/probe.rs"]
mod probe;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--mcp") {
        return catalog::serve(&args.next().unwrap_or_default());
    }
    host()
}

#[tokio::main]
async fn host() -> Result<()> {
    let hello = wire::read(&mut std::io::stdin())?;
    ensure!(hello["protocol"] == 1, "桌面协议版本不匹配");
    if hello["op"] == "check" {
        let report = probe::check().await?;
        wire::write(&mut std::io::stdout(), &report)?;
        return Ok(());
    }
    ensure!(hello["op"] == "open", "请更新桌面应用");
    serve(hello).await
}

use serde_json::{Value, json};

async fn serve(hello: Value) -> Result<()> {
    let mut local = personal_agent_backend::desktop::Workspace::open(&hello).await?;
    let mut events = local.state.bus.subscribe();
    let (out, mut replies) = tokio::sync::mpsc::channel::<Value>(128);
    let (input, mut requests) = tokio::sync::mpsc::channel::<Value>(16);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        while let Ok(value) = wire::read(&mut stdin) {
            if input.blocking_send(value).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        let mut stdout = std::io::stdout();
        while let Some(value) = replies.blocking_recv() {
            if wire::write(&mut stdout, &value).is_err() {
                break;
            }
        }
    });
    out.send(json!({"op":"opened","protocol":1})).await?;
    let tx = out.clone();
    tokio::spawn(async move {
        loop {
            let event = match events.recv().await {
                Ok(frame) => json!(frame),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    json!({"type":"hello","server_seq":0,"replay_truncated":true})
                }
                Err(_) => break,
            };
            if tx.send(json!({"op":"event","frame":event})).await.is_err() {
                break;
            }
        }
    });
    while let Some(frame) = requests.recv().await {
        if frame["op"] == "close" {
            break;
        }
        let reply = match local.request(&frame).await {
            Ok(value) => value,
            Err(error) => json!({"error":error.to_string()}),
        };
        if out.send(reply).await.is_err() {
            break;
        }
    }
    local.stop().await;
    Ok(())
}
