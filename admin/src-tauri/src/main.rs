mod host;
mod updates;

use security_framework::os::macos::code_signing::{Flags, SecCode, SecRequirement};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Duration};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewWindowBuilder, WindowEvent,
    ipc::CapabilityBuilder,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    webview::NewWindowResponse,
};
use tauri_plugin_http::reqwest::{Client, redirect::Policy};

const ADDRESS_ERROR: &str = "请填写 HTTPS 服务器地址，本机可用 http://127.0.0.1 加端口";
const CONNECTION_ERROR: &str = "连接失败，请检查服务器地址、网络和 HTTPS 证书后重试";
const STATUS_ERROR: &str = "该地址未返回 OpenFlow 服务状态，请检查服务器地址";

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
    .map_err(|_| "服务器连接配置失败，请重新打开 OpenFlow")
}

fn keychain_service(identifier: &str, local_binary: Option<&[u8]>) -> String {
    match local_binary {
        Some(bytes) => {
            let digest: String = Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            format!("{identifier}.local.{digest}")
        }
        None => identifier.to_owned(),
    }
}

fn session_service(app: &AppHandle) -> Result<&'static str, &'static str> {
    static SERVICE: OnceLock<Result<String, &'static str>> = OnceLock::new();
    SERVICE
        .get_or_init(|| {
            let identifier = &app.config().identifier;
            let signed = SecCode::for_self(Flags::NONE).and_then(|code| {
                let requirement = "anchor apple generic".parse::<SecRequirement>()?;
                code.check_validity(Flags::NONE, &requirement)
            });
            if signed.is_ok() {
                return Ok(keychain_service(identifier, None));
            }
            let binary = std::env::current_exe()
                .and_then(std::fs::read)
                .map_err(|_| "无法识别本机应用版本，请重新打开 OpenFlow")?;
            Ok(keychain_service(identifier, Some(&binary)))
        })
        .as_deref()
        .map_err(|error| *error)
}

#[tauri::command]
async fn read_session(app: AppHandle, server: String) -> Result<Option<String>, &'static str> {
    check_server(&server)?;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(get_generic_password(session_service(&app)?, &server)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok()))
    })
    .await
    .map_err(|_| "钥匙串读取失败")?
}

#[tauri::command]
async fn write_session(
    app: AppHandle,
    server: String,
    token: Option<String>,
) -> Result<(), &'static str> {
    check_server(&server)?;
    tauri::async_runtime::spawn_blocking(move || {
        let service = session_service(&app)?;
        match token {
            Some(value) => set_generic_password(service, &server, value.as_bytes()),
            None => delete_generic_password(service, &server),
        }
        .map_err(|_| "钥匙串更新失败")
    })
    .await
    .map_err(|_| "钥匙串更新失败")?
}

#[tauri::command]
async fn open_saved_file(app: AppHandle, path: std::path::PathBuf, mode: String) -> Result<(), ()> {
    use tauri_plugin_fs::FsExt;
    if !path.is_absolute()
        || !app.fs_scope().is_allowed(&path)
        || !path.is_file()
        || path.is_symlink()
    {
        return Err(());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if mode == "reveal" {
            return tauri_plugin_opener::reveal_item_in_dir(path).map_err(|_| ());
        }
        if mode == "text" {
            return tauri_plugin_opener::open_path(path, Some("TextEdit")).map_err(|_| ());
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .ok_or(())?;
        let formats = [
            "txt", "md", "markdown", "csv", "tsv", "pdf", "docx", "xlsx", "pptx", "png", "jpg",
            "jpeg", "gif", "webp", "avif", "bmp", "mp3", "m4a", "wav", "mp4", "mov", "json",
        ];
        if mode != "open"
            || !formats
                .iter()
                .any(|item| extension.eq_ignore_ascii_case(item))
        {
            return Err(());
        }
        tauri_plugin_opener::open_path(path, None::<&str>).map_err(|_| ())
    })
    .await
    .map_err(|_| ())?
}

#[tauri::command]
fn show_workspace(app: AppHandle) {
    show(&app);
}

struct TrayActions {
    open: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

fn tray_labels(locale: &str) -> (&'static str, &'static str) {
    match locale {
        "en-US" => ("Show OpenFlow", "Quit OpenFlow"),
        _ => ("打开 OpenFlow", "退出 OpenFlow"),
    }
}

#[tauri::command]
fn set_tray_locale(actions: tauri::State<'_, TrayActions>, locale: &str) -> Result<(), ()> {
    let (open, quit) = tray_labels(locale);
    actions.open.set_text(open).map_err(|_| ())?;
    actions.quit.set_text(quit).map_err(|_| ())
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-local-runtime"))
    {
        if let Err(error) = host::check() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .manage(host::Session::default())
        .manage(updates::Updates::default())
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
            host::workspace_open,
            host::workspace_close,
            host::workspace_project,
            host::workspace_request,
            updates::check_update,
            updates::download_update,
            updates::install_update,
            updates::cancel_update_download,
            prepare_server,
            read_session,
            show_workspace,
            set_tray_locale,
            open_saved_file,
            write_session
        ])
        .setup(|app| {
            let (open_label, quit_label) = tray_labels("zh-CN");
            let open = MenuItem::with_id(app, "open", open_label, true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", quit_label, true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            app.manage(TrayActions { open, quit });
            if updates::await_restart(&app.package_info().version).is_err() {
                std::process::exit(1);
            }
            WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .on_navigation(|url| {
                    (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                        || (cfg!(debug_assertions)
                            && url.origin().ascii_serialization() == "http://127.0.0.1:1420")
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("OpenFlow")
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
        .expect("OpenFlow 启动失败")
        .run(|app, event| {
            if let RunEvent::ExitRequested { ref api, .. } = event {
                if app.state::<updates::Updates>().installing() {
                    api.prevent_exit();
                }
            }
            if let RunEvent::Exit = event {
                app.state::<host::Session>().close(None);
                app.state::<updates::Updates>().finish_restart();
            }
            if let RunEvent::Reopen { .. } = event {
                show(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_locale_uses_the_same_default_as_the_workspace() {
        assert_eq!(tray_labels("en-US"), ("Show OpenFlow", "Quit OpenFlow"));
        assert_eq!(tray_labels("zh-CN"), ("打开 OpenFlow", "退出 OpenFlow"));
        assert_eq!(tray_labels("unknown"), tray_labels("zh-CN"));
    }

    #[test]
    fn session_service_isolates_local_rebuilds() {
        let id = "app.wency.desktop";
        let local = keychain_service(id, Some(b"build-one"));
        assert_eq!(keychain_service(id, None), id);
        assert_eq!(local, keychain_service(id, Some(b"build-one")));
        assert_ne!(local, keychain_service(id, Some(b"build-two")));
        assert_ne!(
            local,
            keychain_service("app.wency.desktop.pilot", Some(b"build-one"))
        );
        assert_ne!(local, id);
    }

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
