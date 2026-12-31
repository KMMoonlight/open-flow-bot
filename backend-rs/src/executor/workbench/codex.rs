use super::*;
use crate::executor::SandboxMode;
use std::path::PathBuf;

pub(crate) struct Account {
    binary: PathBuf,
    home: PathBuf,
}
pub(crate) struct Launch<'a> {
    pub account: Account,
    pub writable: bool,
    pub prompt: &'a str,
    pub thread: &'a str,
}

pub(super) fn account(c: &ExecutorConfig, scope: &str) -> Option<Account> {
    let storage = PathBuf::from(setting("DEV_CODEX_ROOT"));
    let binary = PathBuf::from(setting("DEV_CLI_BINARY"));
    if !storage.is_absolute()
        || !binary.is_absolute()
        || (c.sandbox_mode != SandboxMode::None && !c.sandbox_network)
    {
        return None;
    }
    let storage = storage.canonicalize().ok()?;
    let binary = binary.canonicalize().ok()?;
    let home = storage.join(crate::executor::scope_root(scope));
    if !binary.is_file()
        || !home.is_dir()
        || home.canonicalize().ok()? != home
        || !home.join("config.toml").is_file()
        || home.join("config.toml").is_symlink()
        || c.sandbox_mode == SandboxMode::Seatbelt && !binary.starts_with("/Applications")
    {
        return None;
    }
    for data in [&c.workspace_dir, &c.files_dir, &c.snapshots_dir] {
        let dir = data.canonicalize().ok()?;
        if storage.starts_with(&dir) || dir.starts_with(&storage) || binary.starts_with(&dir) {
            return None;
        }
    }
    Some(Account { binary, home })
}

impl Launch<'_> {
    pub(crate) fn command(
        &self,
        c: &ExecutorConfig,
        args: Option<&[String]>,
    ) -> Result<(tokio::process::Command, Option<tempfile::NamedTempFile>), String> {
        use tokio::process::Command;
        let bin = self.account.binary.to_string_lossy().into_owned();
        let home = self.account.home.to_string_lossy().into_owned();
        let temp = self.account.home.join("tmp");
        std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
        if temp.canonicalize().ok().as_ref() != Some(&temp) {
            return Err("invalid CLI temporary directory".into());
        }
        let mut command = if let Some(base) = args {
            let mut args = base.to_vec();
            let mut process = Command::new(&c.bwrap_bin);
            if c.sandbox_mode == SandboxMode::Seatbelt {
                let pos = args
                    .iter()
                    .position(|a| a == "-p")
                    .ok_or("missing profile")?;
                args.truncate(pos + 2);
                crate::executor::seatbelt::cli(&mut args)?;
                let path = serde_json::to_string(&home).map_err(|e| e.to_string())?;
                args[pos + 1].push_str(&format!(
                    "\n(allow file-read* file-write* (subpath {path}))"
                ));
                args[pos + 1].push_str(r#"
(allow file-read* (subpath "/private/etc/codex") (literal "/etc"))
(allow mach-lookup (global-name "com.apple.cfprefsd.daemon") (global-name "com.apple.cfprefsd.agent") (local-name "com.apple.cfprefsd.agent"))
(allow user-preference-read (preference-domain "com.openai.codex"))
(allow ipc-posix-shm-read* (ipc-posix-name-prefix "apple.cfprefs."))
"#);
                for ancestor in self.account.home.ancestors().skip(1) {
                    let name = serde_json::to_string(&ancestor.to_string_lossy())
                        .map_err(|e| e.to_string())?;
                    args[pos + 1]
                        .push_str(&format!("\n(allow file-read-metadata (literal {name}))"));
                }
                process.args(args).arg(bin);
            } else {
                let pos = args
                    .iter()
                    .rposition(|a| a == "--")
                    .ok_or("missing sandbox")?;
                args.truncate(pos);
                process.args(args).args([
                    "--ro-bind",
                    &bin,
                    "/wency-codex",
                    "--bind",
                    &home,
                    "/cli-home",
                    "--setenv",
                    "CODEX_HOME",
                    "/cli-home",
                    "--setenv",
                    "HOME",
                    "/cli-home",
                    "--setenv",
                    "TMPDIR",
                    "/cli-home/tmp",
                    "--",
                    "/wency-codex",
                ]);
            }
            process
        } else {
            Command::new(&bin)
        };
        command.args(["exec", "--json", "--sandbox", "read-only"]);
        let schema = if self.writable {
            let file = tempfile::Builder::new()
                .prefix("edit-")
                .suffix(".json")
                .tempfile_in(&temp)
                .map_err(|e| e.to_string())?;
            let definition = json!({
                "type":"object","additionalProperties":false,
                "properties":{"summary":{"type":"string"},"before":{"type":"string"},"after":{"type":"string"}},
                "required":["summary","before","after"]
            });
            serde_json::to_writer(file.as_file(), &definition).map_err(|e| e.to_string())?;
            let path = if args.is_some() && c.sandbox_mode != SandboxMode::Seatbelt {
                PathBuf::from("/cli-home/tmp")
                    .join(file.path().file_name().ok_or("missing schema")?)
            } else {
                file.path().to_path_buf()
            };
            command.arg("--output-schema").arg(path);
            Some(file)
        } else {
            None
        };
        if self.thread.is_empty() {
            command.args(["--web-search", "disabled", "--no-subagents"]);
        } else {
            let id = uuid::Uuid::parse_str(self.thread).map_err(|_| "invalid session")?;
            command.args(["resume", &id.to_string()]);
        }
        command.arg("-");
        Ok((command, schema))
    }
    pub(crate) fn env(&self, cmd: &mut tokio::process::Command) {
        let home = &self.account.home;
        cmd.env("CODEX_HOME", home)
            .env("HOME", home)
            .env("TMPDIR", home.join("tmp"));
    }
}

#[derive(Default)]
pub(crate) struct Stream {
    waiting: Vec<u8>,
    oversize: bool,
    thread: Option<String>,
    logs: std::collections::VecDeque<String>,
    answer: String,
    usage: Option<i64>,
    stage: &'static str,
}
impl Stream {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        for c in bytes {
            if *c == b'\n' {
                if !self.oversize
                    && let Ok(v) = serde_json::from_slice::<Value>(&self.waiting)
                {
                    self.accept(&v)
                }
                self.waiting.clear();
                self.oversize = false;
            } else if self.waiting.len() < 1_048_576 {
                self.waiting.push(*c)
            } else {
                self.oversize = true
            }
        }
    }
    fn accept(&mut self, v: &Value) {
        match v["type"].as_str().unwrap_or_default() {
            "thread.started" if self.thread.is_none() => {
                self.thread = v["thread_id"]
                    .as_str()
                    .and_then(|s| uuid::Uuid::parse_str(s).ok())
                    .map(|id| id.to_string());
                self.stage = "ready";
            }
            "turn.started" => self.stage = "thinking",
            "turn.failed" | "error" => self.stage = "failed",
            "turn.completed" => {
                let u = &v["usage"];
                self.usage = u["input_tokens"]
                    .as_i64()
                    .zip(u["output_tokens"].as_i64())
                    .map(|(a, b)| a.saturating_add(b));
                self.stage = "completed";
            }
            "item.started" if v["item"]["type"] == "command_execution" => self.stage = "command",
            "item.completed" => {
                let item = &v["item"];
                match item["type"].as_str().unwrap_or_default() {
                    "agent_message" => {
                        self.answer = item["text"]
                            .as_str()
                            .unwrap_or_default()
                            .chars()
                            .take(16000)
                            .collect()
                    }
                    "command_execution" => {
                        let cmd = item["command"]
                            .as_str()
                            .unwrap_or_default()
                            .chars()
                            .take(350)
                            .collect::<String>();
                        let result = item["aggregated_output"]
                            .as_str()
                            .unwrap_or_default()
                            .chars()
                            .take(1000)
                            .collect::<String>();
                        self.logs
                            .push_back(format!("$ {cmd}\n{result}\n退出码 {}", item["exit_code"]));
                        if self.logs.len() > 10 {
                            self.logs.pop_front();
                        }
                        self.stage = "thinking";
                    }
                    "file_change" => self.stage = "files",
                    _ => {}
                }
            }
            _ => {}
        }
    }
    pub(crate) fn receipt(&self) -> Value {
        json!({"thread":self.thread,"stage":self.stage,"answer":self.answer,"usage":self.usage,"commands":self.logs})
    }
}
