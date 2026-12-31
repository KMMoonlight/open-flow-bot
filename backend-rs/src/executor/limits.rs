use super::{ExecutorConfig, scope_root};
use crate::error::{ApiError, ApiResult};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tokio::process::{Child, Command};

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Policy {
    pub simultaneous: u64,
    pub cpu_seconds: u64,
    pub memory_bytes: u64,
    pub storage_bytes: u64,
    pub wall_seconds: u64,
}
impl Policy {
    fn read() -> anyhow::Result<Self> {
        fn limit(key: &str, default: u64, min: u64, max: u64) -> anyhow::Result<u64> {
            let Ok(raw) = std::env::var(key) else {
                return Ok(default);
            };
            if raw.trim().is_empty() {
                return Ok(default);
            }
            let n = raw.trim().parse::<u64>()?;
            anyhow::ensure!((min..=max).contains(&n), "{key} requires {min}..{max}");
            Ok(n)
        }
        Ok(Self {
            simultaneous: limit("EXEC_USER_JOBS", 32, 1, 256)?,
            cpu_seconds: limit("EXEC_CPU_SECONDS", 0, 0, 86400)?,
            memory_bytes: limit("EXEC_MEMORY_MB", 0, 0, 1024 * 1024)? * 1024 * 1024,
            storage_bytes: limit("EXEC_USER_STORAGE_BYTES", 0, 0, i64::MAX as u64)?,
            wall_seconds: limit("EXEC_WALL_SECONDS", 3600, 1, 86400)?,
        })
    }
    pub fn validate() -> anyhow::Result<()> {
        Self::read().map(|_| ())
    }
}

type Jobs = HashMap<u32, String>;
static ACTIVE: LazyLock<Mutex<HashMap<PathBuf, Jobs>>> = LazyLock::new(Mutex::default);
static WRITES: LazyLock<Vec<tokio::sync::Mutex<()>>> =
    LazyLock::new(|| (0..127).map(|_| tokio::sync::Mutex::new(())).collect());

#[derive(Clone)]
struct Roots {
    workspace: PathBuf,
    files: PathBuf,
    marker: PathBuf,
}
impl Roots {
    fn of(config: &ExecutorConfig, scope: &str) -> anyhow::Result<Self> {
        anyhow::ensure!(scope == super::safe_scope(scope), "invalid account scope");
        let owner = scope_root(scope);
        Ok(Self {
            workspace: config.workspace_for(&owner),
            files: config.files_for(&owner),
            marker: config.snapshots_dir.join(format!(".suspended-{owner}")),
        })
    }
    fn enabled(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.marker.try_exists()?,
            "账号执行已暂停，请联系管理员启用。"
        );
        Ok(())
    }
    async fn size(&self) -> anyhow::Result<u64> {
        let roots = [self.workspace.clone(), self.files.clone()];
        tokio::task::spawn_blocking(move || disk_usage(roots)).await?
    }
}

fn disk_usage(roots: impl IntoIterator<Item = PathBuf>) -> anyhow::Result<u64> {
    let mut pending: Vec<PathBuf> = roots.into_iter().collect();
    let mut total = 0u64;
    let mut visited = 0usize;
    while let Some(path) = pending.pop() {
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if meta.is_dir() {
            for e in std::fs::read_dir(&path)? {
                visited += 1;
                anyhow::ensure!(visited <= 500_000, "工作区条目已达上限，请先整理文件。");
                pending.push(e?.path());
            }
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    Ok(total)
}

pub(super) async fn reserve_write(
    c: &ExecutorConfig,
    scope: &str,
    path: &Path,
    bytes: usize,
) -> ApiResult<tokio::sync::MutexGuard<'static, ()>> {
    let roots = Roots::of(c, scope).map_err(ApiError::internal)?;
    let stripe = scope_root(scope)
        .bytes()
        .fold(0usize, |h, b| (h * 31 + b as usize) % WRITES.len());
    let guard = WRITES[stripe].lock().await;
    roots
        .enabled()
        .map_err(|e| ApiError::Forbidden(e.to_string()))?;
    let cap = Policy::read().map_err(ApiError::internal)?.storage_bytes;
    if cap > 0 {
        let old = tokio::fs::symlink_metadata(path)
            .await
            .map_or(0, |m| if m.is_file() { m.len() } else { 0 });
        let grow = (bytes as u64).saturating_sub(old);
        if grow > 0
            && roots
                .size()
                .await
                .map_err(ApiError::internal)?
                .saturating_add(grow)
                > cap
        {
            return Err(ApiError::PayloadTooLarge(
                "工作区空间已满，可整理文件后继续。".into(),
            ));
        }
    }
    Ok(guard)
}

#[cfg(unix)]
fn configure(cmd: &mut Command, p: Policy) {
    use std::os::unix::process::CommandExt;
    cmd.as_std_mut().process_group(0);
    unsafe {
        cmd.pre_exec(move || {
            for (kind, value) in [
                (libc::RLIMIT_CPU, p.cpu_seconds),
                (libc::RLIMIT_FSIZE, p.storage_bytes),
                #[cfg(target_os = "linux")]
                (libc::RLIMIT_AS, p.memory_bytes),
            ] {
                if value > 0 {
                    let r = libc::rlimit {
                        rlim_cur: value as _,
                        rlim_max: value as _,
                    };
                    if libc::setrlimit(kind, &r) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
            }
            Ok(())
        });
    }
}
pub(super) fn kill_group(pid: u32) {
    #[cfg(unix)]
    if pid > 1 && pid <= i32::MAX as u32 {
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = pid;
}
#[cfg(target_os = "macos")]
async fn rss(pid: u32) -> Option<u64> {
    let out = Command::new("/bin/ps")
        .args(["-ax", "-o", "pgid=,rss="])
        .env_clear()
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                if fields.next()?.parse::<u32>().ok()? != pid {
                    return None;
                }
                fields.next()?.parse::<u64>().ok()
            })
            .sum::<u64>()
            .saturating_mul(1024),
    )
}

pub(super) struct Lease {
    key: PathBuf,
    pid: u32,
    watcher: tokio::task::JoinHandle<()>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.watcher.abort();
        let mut live = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(jobs) = live.get_mut(&self.key) {
            if jobs.remove(&self.pid).is_some() {
                kill_group(self.pid);
            }
            if jobs.is_empty() {
                live.remove(&self.key);
            }
        }
    }
}
impl Lease {
    pub fn reason(&self) -> Option<String> {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.key)?
            .get(&self.pid)
            .filter(|s| !s.is_empty())
            .cloned()
    }
}

pub(super) async fn spawn(
    c: &ExecutorConfig,
    scope: &str,
    cmd: &mut Command,
) -> anyhow::Result<(Child, Lease)> {
    let roots = Roots::of(c, scope)?;
    let p = Policy::read()?;
    if p.storage_bytes > 0 {
        anyhow::ensure!(
            roots.size().await? < p.storage_bytes,
            "工作区空间已满，可整理文件后继续。"
        );
    }
    #[cfg(unix)]
    configure(cmd, p);
    cmd.kill_on_drop(true);
    let key = roots.workspace.clone();
    let (child, pid) = {
        let mut live = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        roots.enabled()?;
        anyhow::ensure!(
            live.get(&key).map_or(0, HashMap::len) < p.simultaneous as usize,
            "当前账号执行位已满，请等待一项任务结束。"
        );
        let child = cmd.spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| anyhow::anyhow!("missing process identifier"))?;
        live.entry(key.clone())
            .or_default()
            .insert(pid, String::new());
        (child, pid)
    };
    let watcher = tokio::spawn(async move {
        let monitor = async {
            if p.storage_bytes == 0 && (!cfg!(target_os = "macos") || p.memory_bytes == 0) {
                std::future::pending::<()>().await;
            }
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                #[cfg(target_os = "macos")]
                if p.memory_bytes > 0 && rss(pid).await.is_none_or(|n| n > p.memory_bytes) {
                    return "memory_limit";
                }
                if p.storage_bytes > 0 && roots.size().await.map_or(true, |n| n > p.storage_bytes) {
                    return "storage_limit";
                }
            }
        };
        let reason = tokio::time::timeout(Duration::from_secs(p.wall_seconds), monitor)
            .await
            .unwrap_or("time_limit");
        let mut live = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(record) = live.get_mut(&roots.workspace).and_then(|j| j.get_mut(&pid)) {
            if record.is_empty() {
                *record = reason.into();
                kill_group(pid);
            }
        }
    });
    Ok((child, Lease { key, pid, watcher }))
}

pub(super) fn running_in(c: &ExecutorConfig, scope: &str) -> bool {
    ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&c.workspace_for(&scope_root(scope)))
        .is_some_and(|jobs| !jobs.is_empty())
}

pub(super) async fn control(
    c: &ExecutorConfig,
    scope: &str,
    action: &str,
) -> ApiResult<serde_json::Value> {
    if scope_root(scope) != scope {
        return Err(ApiError::BadRequest("请使用账号范围。".into()));
    }
    let roots = Roots::of(c, scope).map_err(ApiError::internal)?;
    let in_scope = |root: &PathBuf| {
        root == &roots.workspace
            || (scope == "default"
                && root.parent() == Some(c.workspace_dir.as_path())
                && root
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(crate::desktop::grants::managed))
    };
    let mut stopped = 0;
    {
        let mut live = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        match action {
            "suspend" | "stop" => {
                super::workbench::stop_previews(scope);
                if action == "suspend" {
                    std::fs::write(&roots.marker, b"1").map_err(ApiError::internal)?;
                }
                for (root, jobs) in live.iter_mut() {
                    if !in_scope(root) {
                        continue;
                    }
                    for (pid, reason) in jobs {
                        *reason = "cancelled".into();
                        kill_group(*pid);
                        stopped += 1;
                    }
                }
            }
            "resume" => match std::fs::remove_file(&roots.marker) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(ApiError::internal(e)),
            },
            "status" => {}
            _ => return Err(ApiError::BadRequest("请选择账号资源操作。".into())),
        }
    }
    let count = || {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(path, _)| in_scope(path))
            .map(|(_, jobs)| jobs.len())
            .sum::<usize>()
    };
    if stopped > 0 {
        for _ in 0..80 {
            if count() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    let size = if action == "status" {
        Some(roots.size().await.map_err(ApiError::internal)?)
    } else {
        None
    };
    Ok(
        serde_json::json!({"active":count(),"signalled":stopped,"bytes":size,
        "suspended":roots.marker.try_exists().map_err(ApiError::internal)?,
        "sandbox":c.sandbox_mode.label(),"network":c.sandbox_network,
        "limits":Policy::read().map_err(ApiError::internal)?}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_are_counted_across_worktrees_and_links_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".worktrees/other")).unwrap();
        std::fs::write(tmp.path().join("a"), b"abc").unwrap();
        std::fs::write(tmp.path().join(".worktrees/other/b"), b"qwert").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path(), tmp.path().join("loop")).unwrap();
        assert_eq!(disk_usage([tmp.path().to_owned()]).unwrap(), 8);
    }
}
