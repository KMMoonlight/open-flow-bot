#[path = "../../../backend-rs/src/desktop/wire.rs"]
mod wire;
use serde_json::json;
use std::{
    io,
    path::Path,
    process::{Child, Command, Stdio},
};

fn launch(root: &Path) -> io::Result<Child> {
    let host = std::env::current_exe()?.with_file_name("desktop-host");
    Command::new(host)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root)
        .env("TMPDIR", root)
        .env("DATA_DIR", root)
        .env("WORKSPACE_DIR", root.join("workspace"))
        .env("FILES_DIR", root.join("files"))
        .env("SNAPSHOTS_DIR", root.join("snapshots"))
        .env("SANDBOX_MODE", "seatbelt")
        .env("SANDBOX_NETWORK", "0")
        .env("WENCY_CHAT_PRESET", "standard")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
}

pub fn check() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let mut child = launch(temp.path())?;
    let data = check_reply(&mut child, std::time::Duration::from_secs(45))?;
    println!("{data}");
    Ok(())
}

fn check_reply(child: &mut Child, timeout: std::time::Duration) -> io::Result<serde_json::Value> {
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + timeout;
    let timed_out = || io::Error::new(io::ErrorKind::TimedOut, "本机执行环境检查超时");
    let result = (|| {
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("缺少本机请求管道"))?;
        let mut output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("缺少本机响应管道"))?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new().spawn(move || {
            let request = wire::write(&mut input, &json!({"protocol":1,"op":"check"}));
            drop(input);
            let _ = tx.send(request.and_then(|()| wire::read(&mut output)));
        })?;
        let data = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|e| match e {
                std::sync::mpsc::RecvTimeoutError::Timeout => timed_out(),
                std::sync::mpsc::RecvTimeoutError::Disconnected => {
                    io::Error::other("本机响应管道已关闭")
                }
            })??;
        if data["op"] != "checked"
            || data["protocol"] != 1
            || data["total"] != 23
            || data["network"] != "blocked"
            || data["sandbox"] != "seatbelt"
            || data["turns"] != 0
            || data["requests"] != 1
            || !data["migrated_to"].as_u64().is_some_and(|v| v > 1)
        {
            return Err(io::Error::other("本机执行环境检查结果不完整"));
        }
        loop {
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(data)
                } else {
                    Err(io::Error::other("本机执行环境检查失败"))
                };
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(timed_out());
            }
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        child.wait()?;
    }
    result
}

#[cfg(test)]
mod probe_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timeout_terminates_and_reaps_child() {
        let mut child = Command::new("/bin/sleep")
            .arg("10")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let err = check_reply(&mut child, Duration::from_millis(100)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(!child.try_wait().unwrap().unwrap().success());
    }

    #[test]
    fn invalid_reply_terminates_and_reaps_child() {
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let err = check_reply(&mut child, Duration::from_secs(2)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Other);
        assert!(child.try_wait().unwrap().is_some());
    }
}

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct Session {
    current: Mutex<Option<Arc<Process>>>,
    opening: Mutex<()>,
    exiting: AtomicBool,
}

struct Process {
    fingerprint: String,
    id: Arc<Mutex<String>>,
    child: Mutex<Child>,
    input: Mutex<Option<std::process::ChildStdin>>,
    receiver: Mutex<mpsc::Receiver<Value>>,
    stopped: AtomicBool,
}

impl Drop for Process {
    fn drop(&mut self) {
        self.stop();
    }
}

fn new_id() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    security_framework::random::SecRandom::default()
        .copy_bytes(&mut bytes)
        .map_err(|_| "无法创建本机会话")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Process {
    fn new(
        id: String,
        fingerprint: String,
        mut child: Child,
        receiver: mpsc::Receiver<Value>,
    ) -> Self {
        let input = Mutex::new(child.stdin.take());
        Self {
            id: Arc::new(Mutex::new(id)),
            fingerprint,
            child: Mutex::new(child),
            input,
            receiver: Mutex::new(receiver),
            stopped: AtomicBool::new(false),
        }
    }
    fn matches(&self, id: &str) -> bool {
        !self.stopped.load(Ordering::Acquire)
            && *self.id.lock().unwrap_or_else(|e| e.into_inner()) == id
    }
    fn rebind(&self, fingerprint: &str, id: &str) -> bool {
        if self.fingerprint != fingerprint
            || self.stopped.load(Ordering::Acquire)
            || !matches!(
                self.child
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .try_wait(),
                Ok(None)
            )
        {
            return false;
        }
        *self.id.lock().unwrap_or_else(|e| e.into_inner()) = id.to_owned();
        true
    }
    fn stop(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut input) = self.input.try_lock() {
            input.take();
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    fn exchange(&self, session: &str, frame: &Value) -> Result<Value, String> {
        let reader = self.receiver.lock().map_err(|_| "本机请求异常")?;
        if !self.matches(session) {
            return Err("本机账号已切换，请重新登录".into());
        }
        {
            let mut input = self.input.lock().map_err(|_| "本机请求异常")?;
            wire::write(input.as_mut().ok_or("本机工作区已关闭")?, frame)
                .map_err(|_| "本机请求传送失败")?;
        }
        let reply = reader
            .recv_timeout(Duration::from_secs(135))
            .map_err(|_| "本机工作区连接中断，请重新登录后核对操作结果")?;
        if !self.matches(session) {
            return Err("本机账号已切换，请重新登录".into());
        }
        Ok(reply)
    }
}

impl Session {
    pub fn close(&self, id: Option<&str>) {
        let process = {
            let mut lock = self.current.lock().unwrap_or_else(|e| e.into_inner());
            if id.is_none() {
                self.exiting.store(true, Ordering::Release);
            }
            if id.is_some_and(|id| !lock.as_ref().is_some_and(|p| p.matches(id))) {
                return;
            }
            lock.take()
        };
        if let Some(process) = process {
            process.stop();
        }
    }
    fn request(&self, id: &str, frame: &Value) -> Result<Value, String> {
        let process = self
            .current
            .lock()
            .map_err(|_| "本机服务异常")?
            .clone()
            .ok_or("本机账号已切换，请重新登录")?;
        let result = process.exchange(id, frame);
        if result.is_err() {
            self.close(Some(id));
        }
        result
    }
}

#[tauri::command]
pub async fn workspace_open(
    app: AppHandle,
    server: String,
    token: String,
    user_id: String,
    device_id: String,
) -> Result<String, String> {
    super::check_server(&server)?;
    tauri::async_runtime::spawn_blocking(move||->Result<String,String>{
        let state=app.state::<Session>();
        let _opening=state.opening.lock().map_err(|_|"本机服务异常")?;
        let digest=|value:&[u8]|Sha256::digest(value).iter().map(|b|format!("{b:02x}")).collect::<String>();
        let account=digest(&serde_json::to_vec(&(&server,&user_id)).unwrap());
        let fingerprint=digest(format!("{account}:{device_id}:{token}").as_bytes());
        let id=new_id()?;
        let previous={
            let mut lock=state.current.lock().map_err(|_|"本机服务异常")?;
            if state.exiting.load(Ordering::Acquire){return Err("本机工作区已关闭".into());}
            if lock.as_ref().is_some_and(|p|p.rebind(&fingerprint,&id)){return Ok(id)}
            lock.take()
        };
        if let Some(process)=previous{process.stop();}
        let root=app.path().app_local_data_dir().map_err(|_|"本机存储不可用")?.join("accounts").join(account);
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&root).map_err(|_|"无法建立本机存储")?;
        if root.symlink_metadata().map_err(|_|"无法读取本机存储")?.is_symlink(){return Err("请检查本机工作区目录".into())}
        if root.join(".desktop-import.json").try_exists().map_err(|_|"无法核对迁移状态")? {
            return Err("上次迁移尚未完成，请重新执行原迁移命令后登录".into());
        }
        let mut child=launch(&root).map_err(|_|"本机运行环境启动失败，请重新安装完整的桌面应用")?;
        let mut stdout=child.stdout.take().unwrap();
        let (sender,receiver)=mpsc::sync_channel(1);
        let process=Arc::new(Process::new(id.clone(),fingerprint,child,receiver));
        let events=app.clone();
        let session=process.id.clone();
        std::thread::spawn(move||{
            while let Ok(frame)=wire::read(&mut stdout){
                if frame["op"]=="event"{
                    let id=session.lock().unwrap_or_else(|e|e.into_inner()).clone();
                    let _=events.emit_to("main","workspace-event",json!({"session":id,"frame":frame["frame"]}));
                }else if sender.send(frame).is_err(){break;}
            }
            let id=session.lock().unwrap_or_else(|e|e.into_inner()).clone();
            let _=events.emit_to("main","workspace-ended",id);
        });
        {
            let mut lock=state.current.lock().map_err(|_|"本机服务异常")?;
            if state.exiting.load(Ordering::Acquire){return Err("本机工作区已关闭".into());}
            *lock=Some(process);
        }
        let reply=state.request(&id,&json!({"protocol":1,"op":"open","user_id":user_id,"device_id":device_id,"server":server,"token":token}))?;
        if reply["protocol"]!=1 || reply["op"]!="opened"{state.close(Some(&id));return Err("请更新桌面运行环境".into())}
        Ok(id)
    }).await.map_err(|_|"本机启动失败")?
}

#[tauri::command]
pub async fn workspace_close(app: AppHandle, session: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Session>().close(Some(&session)))
        .await
        .map_err(|_| "本机工作区关闭失败".into())
}

#[tauri::command]
pub async fn workspace_request(
    app: AppHandle,
    session: String,
    frame: Value,
) -> Result<Value, String> {
    exchange(app,session,json!({"op":"request","path":frame["path"],"method":frame["method"],"data":frame["data"],"contentType":frame["contentType"]})).await
}

#[tauri::command]
pub async fn workspace_project(
    app: AppHandle,
    session: String,
    bot_id: String,
    action: String,
    access: String,
    scope: Option<String>,
    temporary: Option<bool>,
) -> Result<Value, String> {
    use tauri_plugin_dialog::DialogExt;
    let temporary = temporary.unwrap_or(false);
    let mut frame = json!({"op":"project","action":action,"bot_id":bot_id,"access":access,"scope":scope,"temporary":temporary});
    if action == "attach" {
        let mode = match access.as_str() {
            "read" => "只读副本",
            "write" if !temporary => "可修改副本",
            "direct" => "直接读写原文件",
            _ => return Err("请选择访问权限".into()),
        };
        let duration = if temporary { "本次登录" } else { "长期授权" };
        let title = format!("选择文件夹 · {mode} · {duration}");
        let dialog = app.clone();
        let Some(folder) = tauri::async_runtime::spawn_blocking(move || {
            dialog
                .dialog()
                .file()
                .set_title(title)
                .blocking_pick_folder()
        })
        .await
        .map_err(|_| "无法选择目录")?
        else {
            return Ok(json!({"cancelled":true}));
        };
        let selected = folder.into_path().map_err(|_| "需要本机文件夹")?;
        if selected
            .symlink_metadata()
            .map_err(|_| "无法读取目录")?
            .is_symlink()
        {
            return Err("请选择项目所在的原始目录".into());
        }
        let path = selected.canonicalize().map_err(|_| "无法读取目录")?;
        let data = app
            .path()
            .app_local_data_dir()
            .map_err(|_| "本机存储不可用")?
            .canonicalize()
            .map_err(|_| "本机存储不可用")?;
        let home = app.path().home_dir().map_err(|_| "无法确认主目录")?;
        if data.starts_with(&path) || path.starts_with(&data) || home.starts_with(&path) {
            return Err("请选择独立的项目文件夹".into());
        }
        if access == "direct" {
            let dialog = app.clone();
            let parent = app.get_webview_window("main").ok_or("请重新打开工作空间")?;
            let message = format!("{}\n{duration}期间，当前助手的前台操作会直接新增或修改文件。原目录中的删除操作仍由你完成。", path.display());
            let allowed = tauri::async_runtime::spawn_blocking(move || {
                dialog
                    .dialog()
                    .message(message)
                    .parent(&parent)
                    .title("允许直接读写此文件夹？")
                    .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancelCustom(
                        "允许直接读写".into(),
                        "取消".into(),
                    ))
                    .blocking_show()
            })
            .await
            .map_err(|_| "无法确认权限")?;
            if !allowed {
                return Ok(json!({"cancelled":true}));
            }
        }
        frame["path"] = json!(path);
    }
    exchange(app, session, frame).await
}

async fn exchange(app: AppHandle, session: String, frame: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Session>().request(&session, &frame))
        .await
        .map_err(|_| "本机请求失败")?
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[test]
    fn new_handle_invalidates_old_requests_and_late_close() {
        let state = Session::default();
        let id = new_id().unwrap();
        let next = new_id().unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            tx.send(wire::read(&mut out).unwrap()).unwrap();
        });
        let process = Arc::new(Process::new(id.clone(), "account".into(), child, rx));
        *state.current.lock().unwrap() = Some(process.clone());
        assert!(!process.rebind("other", &next));
        assert!(process.rebind("account", &next));
        assert!(state.request(&id, &json!("stale")).is_err());
        state.close(Some(&id));
        assert_eq!(state.request(&next, &json!("current")).unwrap(), "current");
        state.close(Some(&next));
        assert!(process.child.lock().unwrap().try_wait().unwrap().is_some());
    }
    #[test]
    fn logout_interrupts_an_outstanding_request() {
        let state = Arc::new(Session::default());
        let id = new_id().unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = child.stdout.take().unwrap();
        let (ready, reached) = mpsc::channel();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            wire::read(&mut out).unwrap();
            ready.send(()).unwrap();
            assert!(wire::read(&mut out).is_err());
            drop(tx);
        });
        let process = Arc::new(Process::new(id.clone(), "account".into(), child, rx));
        *state.current.lock().unwrap() = Some(process.clone());
        let active = state.clone();
        let handle = id.clone();
        let request = std::thread::spawn(move || active.request(&handle, &json!("wait")));
        reached.recv_timeout(Duration::from_secs(3)).unwrap();
        state.close(Some(&id));
        assert!(request.join().unwrap().is_err());
        assert!(process.child.lock().unwrap().try_wait().unwrap().is_some());
    }
}
