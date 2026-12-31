use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::time::Duration;
use tauri::{
    ipc::CapabilityBuilder,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    webview::NewWindowResponse,
    AppHandle, Manager, RunEvent, Url, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_http::reqwest::{redirect::Policy, Client};

const ADDRESS_ERROR: &str = "请填写 HTTPS 服务器地址，本机可用 http://127.0.0.1 加端口";
const CONNECTION_ERROR: &str = "连接失败，请检查服务器地址、网络和 HTTPS 证书后重试";
const STATUS_ERROR: &str = "该地址未返回 Wency 服务状态，请检查服务器地址";

fn check_server(server: &str) -> Result<(), &'static str> {
    let url = Url::parse(server).map_err(|_| ADDRESS_ERROR)?;
    let host = url.host_str().ok_or(ADDRESS_ERROR)?;
    let local = matches!(host, "127.0.0.1" | "localhost");
    if (url.scheme() != "https" && !(local && url.scheme() == "http"))
        || server != url.origin().ascii_serialization()
        || url.port() == Some(0)
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return Err(ADDRESS_ERROR);
    }
    Ok(())
}

async fn probe(server: &str) -> Result<(), &'static str> {
    let mut response = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| CONNECTION_ERROR)?
        .get(format!("{server}/v1/setup/status"))
        .send()
        .await
        .map_err(|_| CONNECTION_ERROR)?;
    if !response.status().is_success() {
        return Err(STATUS_ERROR);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| CONNECTION_ERROR)? {
        if bytes.len() + chunk.len() > 16384 {
            return Err(STATUS_ERROR);
        }
        bytes.extend_from_slice(&chunk);
    }
    let body: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| STATUS_ERROR)?;
    if !["needs_setup", "needs_pairing", "needs_password"]
        .iter()
        .all(|key| body[key].is_boolean())
    {
        return Err(STATUS_ERROR);
    }
    Ok(())
}

#[tauri::command]
async fn prepare_server(app: AppHandle, server: String, verify: bool) -> Result<(), &'static str> {
    check_server(&server)?;
    if verify {
        probe(&server).await?;
    }
    app.add_capability(
        CapabilityBuilder::new("workspace-api")
            .window("main")
            .permission_scoped("http:default", vec![format!("{server}/v1/*")], vec![]),
    )
    .map_err(|_| "服务器连接配置失败，请重新打开 Wency")
}

#[tauri::command]
async fn read_session(app: AppHandle, server: String) -> Result<Option<String>, &'static str> {
    check_server(&server)?;
    Ok(get_generic_password(&app.config().identifier, &server)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok()))
}

#[tauri::command]
async fn write_session(
    app: AppHandle,
    server: String,
    token: Option<String>,
) -> Result<(), &'static str> {
    check_server(&server)?;
    let service = &app.config().identifier;
    match token {
        Some(value) => set_generic_password(service, &server, value.as_bytes()),
        None => delete_generic_password(service, &server),
    }
    .map_err(|_| "钥匙串更新失败")
}

#[tauri::command]
fn show_workspace(app: AppHandle) {
    show(&app);
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_http::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            prepare_server,
            read_session,
            show_workspace,
            write_session
        ])
        .setup(|app| {
            WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .on_navigation(|url| {
                    (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                        || (cfg!(debug_assertions)
                            && url.origin().ascii_serialization() == "http://127.0.0.1:1420")
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            let open = MenuItem::with_id(app, "open", "打开 Wency", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出 Wency", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Wency")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("Wency 启动失败")
        .run(|app, event| {
            if let RunEvent::Reopen { .. } = event {
                show(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restrict_server_scope() {
        for server in [
            "https://wency.example",
            "https://wency.example:8443",
            "http://localhost:8080",
            "http://127.0.0.1:3000",
        ] {
            assert!(check_server(server).is_ok(), "{server}");
        }
        for server in [
            "http://example.com",
            "http://localhost.evil",
            "file:///tmp",
            "https://name:pw@example.com",
            "https://*.example.com",
            "https://example.com:0",
            "https://example.com/path",
            "https://example.com?a",
            "https://example.com#b",
        ] {
            assert!(check_server(server).is_err(), "{server}");
        }
    }
}
