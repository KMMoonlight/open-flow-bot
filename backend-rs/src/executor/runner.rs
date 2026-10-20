use std::process::Stdio;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::{Duration, timeout};

use super::ExecutorConfig;

#[derive(Debug, Serialize)]
pub struct CommandResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
}

pub async fn run_command(
    config: &ExecutorConfig,
    command: &str,
    cwd: &std::path::Path,
    timeout_secs: u64,
) -> anyhow::Result<CommandResult> {
    let mut process = Command::new("bash");
    process
        .arg("-lc")
        .arg(command)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.as_std_mut().process_group(0);
    }

    let mut child = process.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let cap = config.max_output_bytes;
    let stdout_task = tokio::spawn(read_capped(stdout, cap));
    let stderr_task = tokio::spawn(read_capped(stderr, cap));

    let mut exit_code = None;
    let timed_out = match timeout(Duration::from_secs(timeout_secs.max(1)), child.wait()).await {
        Ok(Ok(status)) => {
            exit_code = status.code();
            false
        }
        Ok(Err(error)) => return Err(error.into()),
        Err(_) => {
            #[cfg(unix)]
            if let Some(pid) = child.id() {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = child.start_kill();
            let _ = child.wait().await;
            true
        }
    };

    let (stdout, stdout_truncated) = stdout_task.await?;
    let (stderr, stderr_truncated) = stderr_task.await?;
    Ok(CommandResult {
        exit_code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
        truncated: stdout_truncated || stderr_truncated,
    })
}

async fn read_capped<R: AsyncRead + Unpin>(reader: Option<R>, cap: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = reader else {
        return (vec![], false);
    };
    let mut output = Vec::with_capacity(cap.min(8192));
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(n) => {
                if output.len() < cap {
                    let remaining = cap - output.len();
                    output.extend_from_slice(&buffer[..n.min(remaining)]);
                }
                if output.len() >= cap {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (output, truncated)
}
