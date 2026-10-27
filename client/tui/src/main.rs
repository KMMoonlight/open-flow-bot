mod api;
mod app;
mod conf;
mod md;
mod panel;
mod text;
mod ui;
mod ws;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use serde_json::json;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::{cursor, execute, terminal};
use tokio::sync::mpsc::{self, UnboundedSender};

use app::{App, Cmd, Msg};

const HELP: &str = "\
用法: wency [选项]

  -s, --server <URL>    服务地址，如 http://10.0.0.5（首次配对也可直接输入）
  -t, --token <TOKEN>   复用已保存的登录凭证
  -h, --help            显示帮助
  -V, --version         显示版本
";

fn main() {
    let mut server = String::new();
    let mut token = String::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return;
            }
            "-V" | "--version" => {
                println!("wency {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "-s" | "--server" => server = args.next().unwrap_or_default(),
            "-t" | "--token" => token = args.next().unwrap_or_default(),
            other => {
                if let Some(v) = other.strip_prefix("--server=") {
                    server = v.to_string();
                } else if let Some(v) = other.strip_prefix("--token=") {
                    token = v.to_string();
                } else {
                    eprintln!("未知参数: {other}\n{HELP}");
                    std::process::exit(2);
                }
            }
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let _guard = rt.enter();

    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    let api = api::Api::new(&server, if token.is_empty() { None } else { Some(token.clone()) });
    let last_seq = Arc::new(AtomicI64::new(0));
    let ws_started = Arc::new(AtomicBool::new(false));

    {
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            match event::poll(Duration::from_millis(300)) {
                Ok(true) => match event::read() {
                    Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                        if tx.send(Msg::Key(k)).is_err() {
                            return;
                        }
                    }
                    Ok(Event::Paste(s)) => {
                        if tx.send(Msg::Paste(s)).is_err() {
                            return;
                        }
                    }
                    Ok(Event::Resize(..)) => {
                        let _ = tx.send(Msg::Tick);
                    }
                    _ => {}
                },
                Ok(false) => {}
                Err(_) => return,
            }
        });
    }
    {
        let tx = tx.clone();
        rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(200));
            loop {
                tick.tick().await;
                if tx.send(Msg::Tick).is_err() {
                    return;
                }
            }
        });
    }

    terminal::enable_raw_mode().expect("raw mode");
    let mut stdout = std::io::stdout();
    execute!(
        stdout,
        terminal::EnterAlternateScreen,
        cursor::Hide,
        event::EnableBracketedPaste
    )
    .expect("enter screen");
    let backend = ratatui::backend::CrosstermBackend::new(stdout);
    let mut terminal = ratatui::Terminal::new(backend).expect("terminal");

    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        hook(info);
    }));

    let mut app = App::new(server, token);
    api.set_server(&app.server);
    if !app.token.is_empty() {
        api.set_token(Some(app.token.clone()));
    }
    let ctx = Ctx {
        api: api.clone(),
        tx: tx.clone(),
        last_seq: last_seq.clone(),
        ws_started: ws_started.clone(),
    };
    for cmd in app.update(Msg::Start) {
        spawn(&ctx, cmd, app.view.gen);
    }


    loop {
        if terminal.draw(|f| ui::draw(f, &mut app)).is_err() {
            break;
        }
        last_seq.store(app.last_seq, Ordering::Relaxed);
        if app.quit {
            break;
        }
        let Some(msg) = rx.blocking_recv() else {
            break;
        };
        let out = app.update(msg);
        let gen = app.view.gen;
        let mut cmds: Vec<(Cmd, u64)> = out.into_iter().map(|c| (c, gen)).collect();
        while let Ok(next) = rx.try_recv() {
            let out = app.update(next);
            let gen = app.view.gen;
            cmds.extend(out.into_iter().map(|c| (c, gen)));
            if app.quit {
                break;
            }
        }
        for (cmd, gen) in cmds {
            spawn(&ctx, cmd, gen);
        }
        last_seq.store(app.last_seq, Ordering::Relaxed);
        if app.quit {
            break;
        }
    }

    restore();
}

fn restore() {
    let _ = terminal::disable_raw_mode();
    let _ = execute!(
        std::io::stdout(),
        event::DisableBracketedPaste,
        terminal::LeaveAlternateScreen,
        cursor::Show
    );
}

async fn submit_form(
    api: &api::Api,
    kind: panel::FormKind,
    values: Vec<String>,
) -> Result<String, api::E> {
    use panel::FormKind;
    let get = |i: usize| values.get(i).cloned().unwrap_or_default();
    match kind {
        FormKind::BotCreate => {
            api.post_json(
                "/v1/bots",
                json!({
                    "name": get(0),
                    "description": get(1),
                    "system_prompt": get(2),
                    "model": if get(3).is_empty() { serde_json::Value::Null } else { serde_json::Value::String(get(3)) },
                }),
            )
            .await?;
            Ok("Bot 已创建".into())
        }
        FormKind::BotEdit(id) => {
            let mut body = serde_json::Map::new();
            if !get(0).is_empty() {
                body.insert("name".into(), json!(get(0)));
            }
            if !get(1).is_empty() {
                body.insert("description".into(), json!(get(1)));
            }
            if !get(2).is_empty() {
                body.insert("system_prompt".into(), json!(get(2)));
            }
            if !get(3).is_empty() {
                body.insert("model".into(), json!(get(3)));
            }
            api.patch_json(&format!("/v1/bots/{id}"), serde_json::Value::Object(body))
                .await?;
            Ok("Bot 已更新".into())
        }
        FormKind::ProfileUpsert => {
            api.put_json(
                "/v1/model-profiles",
                json!({
                    "model": get(0),
                    "provider": get(1),
                    "context_window": get(2).parse::<i64>().ok(),
                    "supports_images": !matches!(get(3).as_str(), "0" | "false" | "no"),
                }),
            )
            .await?;
            Ok("模型档案已保存".into())
        }
        FormKind::ProviderCreate => {
            api.post_json(
                "/v1/providers",
                json!({
                    "name": get(0),
                    "kind": get(1),
                    "model": get(2),
                    "base_url": get(3),
                    "api_key": get(4),
                    "enabled": true,
                }),
            )
            .await?;
            Ok("供应商已创建".into())
        }
        FormKind::ProviderEdit(name) => {
            let mut body = serde_json::Map::new();
            body.insert("kind".into(), json!(get(0)));
            body.insert("model".into(), json!(get(1)));
            body.insert("base_url".into(), json!(get(2)));
            if !get(3).is_empty() {
                body.insert("api_key".into(), json!(get(3)));
            }
            api.put_json(
                &format!("/v1/providers/{name}"),
                serde_json::Value::Object(body),
            )
            .await?;
            Ok("供应商已更新".into())
        }
        FormKind::JobCreate => {
            let mut body = serde_json::Map::new();
            body.insert("name".into(), json!(get(0)));
            body.insert("schedule".into(), json!(get(1)));
            body.insert("prompt".into(), json!(get(2)));
            if !get(3).is_empty() {
                body.insert("timezone".into(), json!(get(3)));
            }
            api.post_json("/v1/jobs", serde_json::Value::Object(body))
                .await?;
            Ok("定时任务已创建".into())
        }
        FormKind::WebhookCreate => {
            api.post_json(
                "/v1/webhooks",
                json!({
                    "name": get(0),
                    "prompt_template": get(1),
                    "enabled": true,
                }),
            )
            .await?;
            Ok("Webhook 已创建".into())
        }
        FormKind::HookCreate => {
            let kind_value = get(1);
            let events: Vec<String> = get(2)
                .split(',')
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .collect();
            let mut body = serde_json::Map::new();
            body.insert("name".into(), json!(get(0)));
            body.insert("kind".into(), json!(kind_value.clone()));
            body.insert("events".into(), json!(events));
            if kind_value == "http" {
                body.insert("url".into(), json!(get(3)));
            } else {
                body.insert("command".into(), json!(get(3)));
            }
            api.post_json("/v1/lifecycle-hooks", serde_json::Value::Object(body))
                .await?;
            Ok("钩子已创建".into())
        }
        FormKind::McpCreate => {
            api.post_json("/v1/mcp/servers", json!({"name": get(0), "url": get(1)}))
                .await?;
            Ok("MCP 服务器已添加".into())
        }
        FormKind::McpCall => {
            let args: serde_json::Value = serde_json::from_str(&get(1))
                .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
            let v = api
                .post_json("/v1/mcp/call", json!({"name": get(0), "arguments": args}))
                .await?;
            Ok(format!("调用结果 {}", serde_json::to_string(&v).unwrap_or_default()))
        }
        FormKind::SkillUpsert => {
            api.post_json(
                "/v1/skills",
                json!({"name": get(0), "description": get(1), "content": get(2)}),
            )
            .await?;
            Ok("技能已保存".into())
        }
        FormKind::MemoryAdd => {
            api.post_json("/v1/memories", json!({"content": get(0)}))
                .await?;
            Ok("记忆已添加".into())
        }
        FormKind::GoalCreate => {
            api.post_json(
                "/v1/goals",
                json!({"conversation_id": get(0), "objective": get(1)}),
            )
            .await?;
            Ok("目标已创建".into())
        }
        FormKind::SubagentRun => {
            api.post_json("/v1/subagents", json!({"goal": get(0), "background": true}))
                .await?;
            Ok("子代理已启动".into())
        }
        FormKind::DevicePush(id) => {
            api.put_json(
                &format!("/v1/devices/{id}/push"),
                json!({"token": get(0), "provider": if get(1).is_empty() { "webhook".to_string() } else { get(1) }}),
            )
            .await?;
            Ok("推送已注册".into())
        }
        FormKind::MemoryEdit(id) => {
            api.patch_json(&format!("/v1/memories/{id}"), json!({"content": get(0)}))
                .await?;
            Ok("记忆已更新".into())
        }
        FormKind::CredentialPut => {
            api.put_json(
                "/v1/browser/credentials",
                json!({"domain": get(0), "username": get(1), "password": get(2)}),
            )
            .await?;
            Ok("凭据已保存".into())
        }
        FormKind::BotSettings(id) => {
            let raw = get(0);
            let value: serde_json::Value = serde_json::from_str(&raw).map_err(|_| api::E {
                status: None,
                msg: "设置需要是合法 JSON".into(),
            })?;
            api.put_json(&format!("/v1/bots/{id}/settings"), value)
                .await?;
            Ok("Bot 设置已保存".into())
        }
        FormKind::ConfigEdit { key } => {
            let raw = get(0);
            let value: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or(serde_json::Value::String(raw));
            let mut values = serde_json::Map::new();
            values.insert(key, value);
            api.put_json("/v1/config", json!({"values": values})).await?;
            Ok("配置已保存，可能需要重启".into())
        }
        FormKind::JobEdit(id) => {
            let mut body = serde_json::Map::new();
            if !get(0).is_empty() {
                body.insert("name".into(), json!(get(0)));
            }
            if !get(1).is_empty() {
                body.insert("schedule".into(), json!(get(1)));
            }
            if !get(2).is_empty() {
                body.insert("prompt".into(), json!(get(2)));
            }
            if !get(3).is_empty() {
                body.insert("timezone".into(), json!(get(3)));
            }
            api.patch_json(&format!("/v1/jobs/{id}"), serde_json::Value::Object(body))
                .await?;
            Ok("任务已更新".into())
        }
        FormKind::WebhookEdit(id) => {
            let mut body = serde_json::Map::new();
            if !get(0).is_empty() {
                body.insert("name".into(), json!(get(0)));
            }
            if !get(1).is_empty() {
                body.insert("prompt_template".into(), json!(get(1)));
            }
            if !get(2).is_empty() {
                body.insert(
                    "enabled".into(),
                    json!(matches!(get(2).as_str(), "1" | "true" | "yes")),
                );
            }
            api.patch_json(
                &format!("/v1/webhooks/{id}"),
                serde_json::Value::Object(body),
            )
            .await?;
            Ok("Webhook 已更新".into())
        }
        FormKind::HookEdit(id) => {
            let mut body = serde_json::Map::new();
            if !get(0).is_empty() {
                body.insert("name".into(), json!(get(0)));
            }
            if !get(1).is_empty() {
                body.insert(
                    "enabled".into(),
                    json!(matches!(get(1).as_str(), "1" | "true" | "yes")),
                );
            }
            api.patch_json(
                &format!("/v1/lifecycle-hooks/{id}"),
                serde_json::Value::Object(body),
            )
            .await?;
            Ok("钩子已更新".into())
        }
        FormKind::McpEdit(id) => {
            let mut body = serde_json::Map::new();
            if !get(0).is_empty() {
                body.insert("name".into(), json!(get(0)));
            }
            if !get(1).is_empty() {
                body.insert("url".into(), json!(get(1)));
            }
            api.patch_json(
                &format!("/v1/mcp/servers/{id}"),
                serde_json::Value::Object(body),
            )
            .await?;
            Ok("MCP 服务器已更新".into())
        }
        FormKind::CredentialDelete(domain) => {
            api.delete(&format!("/v1/browser/credentials?domain={domain}"))
                .await?;
            Ok("凭据已删除".into())
        }
        FormKind::UserRole(id) => {
            api.patch_json(&format!("/v1/users/{id}"), json!({"role": get(0)}))
                .await?;
            Ok("角色已更新".into())
        }
    }
}

async fn run_act(api: &api::Api, act: panel::Act) -> Result<String, api::E> {
    use panel::Act;
    match act {
        Act::OpenPanel(_)
        | Act::PromptRename(_)
        | Act::PromptHeartbeat(_)
        | Act::Search(_) => unreachable!("resolved in the UI"),
        Act::ConvRename { id, title } => {
            api.patch_json(&format!("/v1/conversations/{id}"), json!({"title": title}))
                .await?;
            Ok("标题已更新".into())
        }
        Act::HeartbeatSet { id, secs } => {
            api.put_json(
                &format!("/v1/conversations/{id}/heartbeat"),
                json!({
                    "prompt": "继续你手上的任务；如果暂时没有推进中的工作，简要汇报当前状态。",
                    "interval_seconds": secs,
                }),
            )
            .await?;
            Ok("已开启心跳".into())
        }
        Act::ConvArchive(id) => {
            api.patch_json(&format!("/v1/conversations/{id}"), json!({"archived": true}))
                .await?;
            Ok("已归档".into())
        }
        Act::ConvDelete(id) => {
            api.delete(&format!("/v1/conversations/{id}")).await?;
            Ok("已删除".into())
        }
        Act::ConvBranch(id) => {
            api.post_json(&format!("/v1/conversations/{id}/branch"), json!({}))
                .await?;
            Ok("已创建分支".into())
        }
        Act::ConvExport(id) => {
            let text = api
                .get_text(&format!("/v1/conversations/{id}/export?format=markdown"))
                .await?;
            let path = std::env::temp_dir().join(format!("wency-{}.md", &id[..8.min(id.len())]));
            std::fs::write(&path, text).map_err(|_| api::E {
                status: None,
                msg: "写入失败".into(),
            })?;
            Ok(format!("已导出 {}", path.display()))
        }
        Act::ConvCompress(id) => {
            api.post_json(&format!("/v1/conversations/{id}/compress"), json!({}))
                .await?;
            Ok("已压缩上下文".into())
        }
        Act::MsgDelete(conv, seq) => {
            api.delete(&format!("/v1/conversations/{conv}/messages/{seq}"))
                .await?;
            Ok("已删除该消息".into())
        }
        Act::MsgRegen(conv, seq) => {
            api.post_json(
                &format!("/v1/conversations/{conv}/messages/{seq}/regenerate"),
                json!({}),
            )
            .await?;
            Ok("已重新生成".into())
        }
        Act::FileDelete(id) => {
            api.delete(&format!("/v1/files/{id}")).await?;
            Ok("已删除文件".into())
        }
        Act::FileText(id) => api.get_text(&format!("/v1/files/{id}/text")).await,
        Act::NotifRead(id) => {
            api.post_json(&format!("/v1/notifications/{id}/read"), json!({}))
                .await?;
            Ok("已标记已读".into())
        }
        Act::NotifReadAll => {
            api.post_json("/v1/notifications/read-all", json!({}))
                .await?;
            Ok("全部已读".into())
        }
        Act::NotifDelete(id) => {
            api.delete(&format!("/v1/notifications/{id}")).await?;
            Ok("已删除".into())
        }
        Act::BotArchive(id) => {
            api.delete(&format!("/v1/bots/{id}")).await?;
            Ok("已归档 Bot".into())
        }
        Act::BotRestore(id) => {
            api.post_json(&format!("/v1/bots/{id}/restore"), json!({}))
                .await?;
            Ok("已恢复 Bot".into())
        }
        Act::BotRename { id, name } => {
            api.patch_json(&format!("/v1/bots/{id}"), json!({"name": name}))
                .await?;
            Ok("Bot 已改名".into())
        }
        Act::SettingEdit { key, value } => {
            let mut values = serde_json::Map::new();
            let parsed = serde_json::from_str::<serde_json::Value>(&value)
                .unwrap_or(serde_json::Value::String(value));
            values.insert(key, parsed);
            api.put_json("/v1/settings", json!({"values": values}))
                .await?;
            Ok("设置已保存".into())
        }
        Act::SecretSet { name, value } => {
            api.put_json(&format!("/v1/secrets/{name}"), json!({"value": value}))
                .await?;
            Ok("密钥已保存".into())
        }
        Act::DeviceRevoke(id) => {
            api.delete(&format!("/v1/devices/{id}")).await?;
            Ok("设备已撤销".into())
        }
        Act::DeviceRotate(id) => {
            api.post_json(&format!("/v1/devices/{id}/rotate"), json!({}))
                .await?;
            Ok("令牌已轮换，请重新配对".into())
        }
        Act::UserCreate { name, email } => {
            let email = if email.trim().is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::Value::String(email)
            };
            api.post_json("/v1/users", json!({"name": name, "email": email}))
                .await?;
            Ok("用户已创建".into())
        }
        Act::UserDelete(id) => {
            api.delete(&format!("/v1/users/{id}")).await?;
            Ok("用户已删除".into())
        }
        Act::SnapshotRestore(id) => {
            api.post_json(&format!("/v1/snapshots/{id}/restore"), json!({}))
                .await?;
            Ok("已回滚到该快照".into())
        }
        Act::BackupCreate => {
            api.post_json("/v1/backups", json!({}))
                .await?;
            Ok("备份已开始".into())
        }
        Act::SkillDelete(name) => {
            api.delete(&format!("/v1/skills/{name}")).await?;
            Ok("技能已删除".into())
        }
        Act::SkillArchive(name) => {
            api.post_json(&format!("/v1/skills/{name}/archive"), json!({}))
                .await?;
            Ok("技能已归档".into())
        }
        Act::MemoryDelete(id) => {
            api.delete(&format!("/v1/memories/{id}")).await?;
            Ok("记忆已删除".into())
        }
        Act::GoalDone(id) => {
            api.patch_json(&format!("/v1/goals/{id}"), json!({"status": "done"}))
                .await?;
            Ok("目标已完成".into())
        }
        Act::GoalDelete(id) => {
            api.delete(&format!("/v1/goals/{id}")).await?;
            Ok("目标已删除".into())
        }
        Act::JobRun(id) => {
            api.post_json(&format!("/v1/jobs/{id}/run"), json!({}))
                .await?;
            Ok("已触发运行".into())
        }
        Act::JobCancel(id) => {
            api.post_json(&format!("/v1/jobs/{id}/cancel"), json!({}))
                .await?;
            Ok("已请求取消".into())
        }
        Act::JobDelete(id) => {
            api.delete(&format!("/v1/jobs/{id}")).await?;
            Ok("任务已删除".into())
        }
        Act::WebhookRotate(id) => {
            api.post_json(&format!("/v1/webhooks/{id}/rotate-secret"), json!({}))
                .await?;
            Ok("密钥已轮换".into())
        }
        Act::WebhookDelete(id) => {
            api.delete(&format!("/v1/webhooks/{id}")).await?;
            Ok("Webhook 已删除".into())
        }
        Act::HookTest(id) => {
            api.post_json(&format!("/v1/lifecycle-hooks/{id}/test"), json!({}))
                .await?;
            Ok("已发送测试".into())
        }
        Act::HookDelete(id) => {
            api.delete(&format!("/v1/lifecycle-hooks/{id}")).await?;
            Ok("钩子已删除".into())
        }
        Act::McpRefresh(id) => {
            api.post_json(&format!("/v1/mcp/servers/{id}/refresh"), json!({}))
                .await?;
            Ok("已刷新".into())
        }
        Act::SubagentCancel(id) => {
            api.post_json(&format!("/v1/subagents/{id}/cancel"), json!({}))
                .await?;
            Ok("已取消子代理".into())
        }
        Act::SnapshotCreate => {
            api.post_json("/v1/snapshots", json!({"label": "tui"}))
                .await?;
            Ok("已创建快照".into())
        }
        Act::BackupVerify(name) => {
            let v = api.get(&format!("/v1/backups/{name}/verify")).await?;
            Ok(format!("校验结果 {v}"))
        }
        Act::SecretRotate => {
            api.post_json("/v1/secrets/rotate", json!({})).await?;
            Ok("主密钥已轮换".into())
        }
        Act::SecretDelete(name) => {
            api.delete(&format!("/v1/secrets/{name}")).await?;
            Ok("密钥已删除".into())
        }
        Act::ConfigRestart => {
            api.post_json("/v1/config/restart", json!({"confirm": true}))
                .await?;
            Ok("后端正在重启".into())
        }
        Act::ConversationInfo(id) => {
            let v = api.get(&format!("/v1/conversations/{id}")).await?;
            Ok(serde_json::to_string_pretty(&v).unwrap_or_default())
        }
        Act::FileDownload(id) => {
            let (name, bytes) = api.download(&id).await?;
            let dir = std::env::var("HOME")
                .map(|home| std::path::PathBuf::from(home).join("Downloads"))
                .unwrap_or_else(|_| std::env::temp_dir());
            let path = dir.join(name);
            std::fs::write(&path, bytes).map_err(|_| api::E {
                status: None,
                msg: "写入失败".into(),
            })?;
            Ok(format!("已保存 {}", path.display()))
        }
        Act::Submit(kind, values) => submit_form(api, kind, values).await,
        Act::PairCode => {
            let v = api.post_json("/v1/pair/codes", json!({})).await?;
            let code = v
                .get("code")
                .and_then(|c| c.as_str())
                .unwrap_or_default()
                .to_string();
            Ok(format!("配对码 {code}（10 分钟内有效）"))
        }
        Act::SearchIndex => {
            let v = api.post_json("/v1/search/index?limit=50", json!({})).await?;
            Ok(format!("索引结果 {v}"))
        }
        Act::SnapshotDiff(id) => {
            let v = api.get(&format!("/v1/snapshots/{id}/diff")).await?;
            Ok(serde_json::to_string_pretty(&v).unwrap_or_default())
        }
        Act::ProfileDelete { provider, model } => {
            api.delete(&format!(
                "/v1/model-profiles?provider={provider}&model={model}"
            ))
            .await?;
            Ok("模型档案已删除".into())
        }
        Act::ProviderDelete(name) => {
            api.delete(&format!("/v1/providers/{name}")).await?;
            Ok("供应商已删除".into())
        }
        Act::McpDelete(id) => {
            api.delete(&format!("/v1/mcp/servers/{id}")).await?;
            Ok("MCP 服务器已删除".into())
        }
        Act::BotSettings(id) => {
            let v = api.get(&format!("/v1/bots/{id}/settings")).await?;
            Ok(serde_json::to_string_pretty(&v).unwrap_or_default())
        }
        Act::HeartbeatStop(id) => {
            api.delete(&format!("/v1/conversations/{id}/heartbeat"))
                .await?;
            Ok("已关闭心跳".into())
        }
        Act::HeartbeatPause(id) => {
            api.post_json(
                &format!("/v1/conversations/{id}/heartbeat/pause"),
                json!({}),
            )
            .await?;
            Ok("已暂停心跳".into())
        }
        Act::HeartbeatResume(id) => {
            api.post_json(
                &format!("/v1/conversations/{id}/heartbeat/resume"),
                json!({}),
            )
            .await?;
            Ok("已恢复心跳".into())
        }
    }
}

struct Ctx {
    api: api::Api,
    tx: UnboundedSender<Msg>,
    last_seq: Arc<AtomicI64>,
    ws_started: Arc<AtomicBool>,
}

fn spawn(ctx: &Ctx, cmd: Cmd, gen: u64) {
    let api = ctx.api.clone();
    let tx = ctx.tx.clone();
    match cmd {
        Cmd::Pair { server, code } => {
            tokio::spawn(async move {
                api.set_server(&server);
                api.set_token(None);
                let res = api.pair(&code).await;
                if let Ok(pair) = &res {
                    api.set_token(Some(pair.token.clone()));
                }
                let _ = tx.send(Msg::Paired(res));
            });
        }
        Cmd::Logout => {
            api.set_token(None);
        }
        Cmd::Boot => {
            let last_seq = ctx.last_seq.clone();
            let ws_started = ctx.ws_started.clone();
            tokio::spawn(async move {
                let res = api.boot().await;
                if res.is_ok() && !ws_started.swap(true, Ordering::Relaxed) {
                    ws::spawn(api.clone(), tx.clone(), last_seq);
                }
                let _ = tx.send(Msg::Booted(res));
            });
        }
        Cmd::Chats => {
            tokio::spawn(async move {
                if let Ok(list) = api.chats().await {
                    let _ = tx.send(Msg::Chats(list));
                }
                if let Ok(bots) = api.bots().await {
                    let _ = tx.send(Msg::Bots(bots));
                }
            });
        }
        Cmd::Detail { path, title } => {
            tokio::spawn(async move {
                let lines = match api.get(&path).await {
                    Ok(value) => {
                        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
                        text.lines().map(|line| line.to_string()).collect()
                    }
                    Err(e) => vec![e.msg],
                };
                let _ = tx.send(Msg::Detail(title, lines));
            });
        }
        Cmd::Unread => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::UnreadCount(api.unread_count().await));
            });
        }
        Cmd::TurnInfo { id } => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::TurnInfo(api.turn(&id).await));
            });
        }
        Cmd::Load { kind, conv, query } => {
            tokio::spawn(async move {
                let res = match kind {
                    panel::Kind::Files => api.files().await,
                    panel::Kind::Notifications => api.notifications().await,
                    panel::Kind::Messages => match conv {
                        Some(conv) => api.messages(&conv).await,
                        None => Ok(Vec::new()),
                    },
                    panel::Kind::Search => api.search(query.as_deref().unwrap_or("")).await,
                    panel::Kind::Bots => api.bot_items().await,
                    panel::Kind::Models => api.model_items().await,
                    panel::Kind::Providers => api.provider_items().await,
                    panel::Kind::Settings => api.setting_items().await,
                    panel::Kind::Secrets => api.secret_items().await,
                    panel::Kind::Devices => api.device_items().await,
                    panel::Kind::Users => api.user_items().await,
                    panel::Kind::Audit => api.audit_items().await,
                    panel::Kind::Metrics => api.metric_items().await,
                    panel::Kind::Snapshots => api.snapshot_items().await,
                    panel::Kind::Backups => api.backup_items().await,
                    panel::Kind::Skills => api.skill_items().await,
                    panel::Kind::Memories => api.memory_items().await,
                    panel::Kind::Goals => api.goal_items().await,
                    panel::Kind::Jobs => api.job_items().await,
                    panel::Kind::Webhooks => api.webhook_items().await,
                    panel::Kind::Hooks => api.hook_items().await,
                    panel::Kind::Plugins => api.plugin_items().await,
                    panel::Kind::Mcp => api.mcp_items().await,
                    panel::Kind::Subagents => api.subagent_items().await,
                    panel::Kind::Credentials => api.credential_items().await,
                    panel::Kind::Config => api.config_items().await,
                    panel::Kind::Info => Ok(Vec::new()),
                };
                let _ = tx.send(Msg::Loaded(kind, res));
            });
        }
        Cmd::Act(act) => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::Acted(run_act(&api, act).await));
            });
        }
        Cmd::Upload { token, path } => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::Uploaded(token, api.upload(&path).await));
            });
        }
        Cmd::CreateBot { name } => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::BotCreated(api.create_bot(&name).await));
            });
        }
        Cmd::NewChat { bot } => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::Created(api.new_chat(&bot).await));
            });
        }
        Cmd::Open { conv } => {
            tokio::spawn(async move {
                let res = api.page(&conv, None, None, 60).await;
                let _ = tx.send(Msg::Opened(gen, res));
            });
        }
        Cmd::Older { conv, before } => {
            tokio::spawn(async move {
                let res = api.page(&conv, Some(before), None, 60).await;
                let _ = tx.send(Msg::Older(gen, res));
            });
        }
        Cmd::Tail { conv, after } => {
            tokio::spawn(async move {
                let res = api.page(&conv, None, Some(after), 60).await;
                let _ = tx.send(Msg::Tail(gen, res));
            });
        }
        Cmd::Send {
            conv,
            text,
            cid,
            attachments,
        } => {
            tokio::spawn(async move {
                let res = api.send(&conv, &text, &cid, &attachments).await;
                let _ = tx.send(Msg::Sent(res));
            });
        }
        Cmd::Cancel { turn } => {
            tokio::spawn(async move {
                let _ = tx.send(Msg::Cancelled(api.cancel(&turn).await));
            });
        }
        Cmd::ApList => {
            tokio::spawn(async move {
                if let Ok(list) = api.approvals().await {
                    let _ = tx.send(Msg::ApList(list));
                }
            });
        }
        Cmd::Decide { id, decision, answer } => {
            tokio::spawn(async move {
                let res = api.decide(&id, &decision, answer.as_deref()).await;
                let _ = tx.send(Msg::Decided(res));
            });
        }
        Cmd::Poll => {
            let last_seq = ctx.last_seq.clone();
            tokio::spawn(async move {
                let since = last_seq.load(Ordering::Relaxed);
                let _ = tx.send(Msg::Poll(api.sync(since).await));
            });
        }
    }
}
