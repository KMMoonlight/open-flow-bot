use super::{ExecutorConfig, create_inner, lock, repo_dir};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const DOWNLOAD_LIMIT: u64 = 8 * 1024 * 1024;
pub(crate) const TEXT_LIMIT: usize = 128 * 1024;
pub(crate) const MAX_FILES: usize = 200;

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct Coverage {
    pub omitted: BTreeMap<String, u64>,
    pub partial: bool,
}
impl Coverage {
    pub(super) fn omit(&mut self, path: &str, size: u64) {
        if self.omitted.len() < MAX_FILES && valid_path(path) {
            self.omitted.insert(path.to_owned(), size);
        } else {
            self.partial = true;
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Version {
    pub commit: String,
    pub tree: String,
    pub coverage: Coverage,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Change {
    pub path: String,
    pub kind: String,
    pub size: Option<u64>,
    pub old_size: Option<u64>,
    pub reason: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Capture {
    pub version: Version,
    pub compared: bool,
    pub changes: Vec<Change>,
    pub truncated: bool,
}
#[derive(Serialize, Deserialize, Default)]
pub(crate) struct Availability {
    pub base: bool,
    pub end: bool,
    pub current: Option<bool>,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Content {
    pub bytes: Option<String>,
    pub diff: Option<String>,
    pub truncated: bool,
    pub binary: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Capture {
        scope: String,
        phase: String,
        base: Option<Version>,
        paths: Vec<String>,
    },
    Status {
        scope: String,
        base: Option<String>,
        end: Option<String>,
    },
    File {
        scope: String,
        base: Option<String>,
        end: String,
        path: String,
        diff: bool,
    },
}

pub(crate) fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.split('/').all(|p| {
            !matches!(p, "" | "." | "..")
                && !p.eq_ignore_ascii_case(".git")
                && !p.eq_ignore_ascii_case(".worktrees")
        })
}

fn object(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}
pub(super) async fn git(
    config: &ExecutorConfig,
    scope: &str,
    args: &[&str],
) -> Result<std::process::Output> {
    super::git_command(config, scope, args, false).await
}
pub(super) async fn oid(cfg: &ExecutorConfig, scope: &str, spec: &str) -> Result<String> {
    let bytes = git(cfg, scope, &["rev-parse", "--verify", spec])
        .await?
        .stdout;
    let result = String::from_utf8(bytes)?.trim().to_owned();
    ensure!(object(&result));
    Ok(result)
}
pub(super) async fn retained(cfg: &ExecutorConfig, scope: &str, id: Option<&str>) -> bool {
    let Some(id) = id.filter(|v| object(v)) else {
        return false;
    };
    git(cfg, scope, &["merge-base", "--is-ancestor", id, "HEAD"])
        .await
        .is_ok()
}

#[derive(Debug, PartialEq)]
pub(super) struct Entry {
    pub(super) hash: String,
    pub(super) mode: String,
    pub(super) size: Option<u64>,
}
impl Entry {
    pub(super) fn regular(&self) -> bool {
        matches!(self.mode.as_str(), "100644" | "100755") && self.size.is_some()
    }
}
pub(super) type Files = BTreeMap<String, Entry>;

pub(super) async fn manifest(
    cfg: &ExecutorConfig,
    scope: &str,
    id: &str,
    path: Option<&str>,
) -> Result<(Files, bool)> {
    ensure!(object(id));
    let mut args = vec![
        "--literal-pathspecs",
        "ls-tree",
        "-rlz",
        "--full-tree",
        id,
        "--",
    ];
    if let Some(p) = path {
        ensure!(valid_path(p));
        args.push(p);
    }
    let raw = git(cfg, scope, &args).await?.stdout;
    let mut files = Files::new();
    let mut partial = false;
    for entry in raw.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        ensure!(files.len() < 50000, "manifest limit");
        let Ok(line) = std::str::from_utf8(entry) else {
            partial = true;
            continue;
        };
        let Some((meta, name)) = line.split_once('\t') else {
            partial = true;
            continue;
        };
        let fields: Vec<_> = meta.split_ascii_whitespace().collect();
        if fields.len() != 4 || !object(fields[2]) || !valid_path(name) {
            partial = true;
            continue;
        }
        files.insert(
            name.into(),
            Entry {
                hash: fields[2].to_owned(),
                mode: fields[0].to_owned(),
                size: fields[3].parse().ok(),
            },
        );
    }
    Ok((files, partial))
}

fn compare(
    before: Option<&Files>,
    after: &Files,
    base: Option<&Version>,
    end: &Version,
    paths: Vec<String>,
) -> (Vec<Change>, bool) {
    let mut requested = BTreeSet::new();
    let mut truncated = paths.len() > MAX_FILES;
    for p in paths.into_iter().take(MAX_FILES) {
        if valid_path(&p) {
            requested.insert(p);
        }
    }
    let mut others = BTreeSet::new();
    if let Some(old) = before {
        for name in old.keys().chain(after.keys()) {
            if old.get(name) != after.get(name) {
                others.insert(name.clone());
            }
        }
    }
    for revision in base.into_iter().chain([end]) {
        others.extend(revision.coverage.omitted.keys().cloned());
    }
    let mut changes = Vec::new();
    for path in requested.iter().chain(others.difference(&requested)) {
        if changes.len() >= MAX_FILES {
            truncated = true;
            break;
        }
        let a = before.and_then(|f| f.get(path));
        let b = after.get(path);
        let large = end.coverage.omitted.get(path);
        let old_large = base.and_then(|v| v.coverage.omitted.get(path));
        let reason = if large.is_some() || old_large.is_some() {
            Some("oversize")
        } else if a.into_iter().chain(b).any(|entry| !entry.regular()) {
            Some("special")
        } else if before.is_none() {
            Some("baseline")
        } else if a.is_none() && b.is_none() {
            Some("excluded")
        } else {
            None
        };
        let kind = if reason.is_some() {
            "unavailable"
        } else {
            match (a, b) {
                (None, Some(_)) => "added",
                (Some(_), None) => "deleted",
                _ if a == b => "unchanged",
                _ => "modified",
            }
        };
        changes.push(Change {
            path: path.clone(),
            kind: kind.into(),
            size: large.copied().or_else(|| b.and_then(|e| e.size)),
            old_size: old_large.copied().or_else(|| a.and_then(|e| e.size)),
            reason: reason.map(String::from),
        });
    }
    (changes, truncated)
}

async fn capture(
    cfg: &ExecutorConfig,
    scope: &str,
    phase: &str,
    base: Option<Version>,
    paths: Vec<String>,
) -> Result<Capture> {
    let label = match phase {
        "start" => "task start",
        "check" => "before verification",
        "checked" => "after verification",
        "end" => "task end",
        _ => anyhow::bail!("invalid phase"),
    };
    let (_, coverage) = create_inner(cfg, scope, label, false).await?;
    let version = Version {
        commit: oid(cfg, scope, "HEAD").await?,
        tree: oid(cfg, scope, "HEAD^{tree}").await?,
        coverage,
    };
    let mut result = Capture {
        version,
        changes: vec![],
        truncated: false,
        compared: false,
    };
    if phase == "end" {
        let (after, partial) = manifest(cfg, scope, &result.version.commit, None).await?;
        let mut before = None;
        if let Some(start) = base.as_ref() {
            if retained(cfg, scope, Some(&start.commit)).await
                && oid(cfg, scope, &format!("{}^{{tree}}", start.commit)).await? == start.tree
            {
                let (files, incomplete) = manifest(cfg, scope, &start.commit, None).await?;
                result.truncated = incomplete;
                before = Some(files);
            }
        }
        result.compared = before.is_some();
        let (changes, truncated) = compare(
            before.as_ref(),
            &after,
            base.as_ref(),
            &result.version,
            paths,
        );
        result.changes = changes;
        result.truncated |= truncated || partial;
    }
    Ok(result)
}

async fn current(cfg: &ExecutorConfig, scope: &str, end: &str) -> Result<bool> {
    ensure!(object(end));
    let workspace = cfg.workspace_for(scope);
    ensure!(
        workspace.is_dir()
            && workspace.canonicalize()? == cfg.workspace_dir.canonicalize()?.join(scope)
    );
    if !super::git(
        cfg,
        scope,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
            end,
            "--",
        ],
    )
    .await?
    .stdout
    .is_empty()
    {
        return Ok(false);
    }
    Ok(super::git(
        cfg,
        scope,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
    .await?
    .stdout
    .is_empty())
}
async fn entry(cfg: &ExecutorConfig, scope: &str, id: &str, path: &str) -> Result<Option<Entry>> {
    ensure!(retained(cfg, scope, Some(id)).await);
    let (mut map, _) = manifest(cfg, scope, id, Some(path)).await?;
    let entry = map.remove(path);
    if let Some(e) = entry.as_ref() {
        ensure!(e.regular() && e.size.is_some_and(|n| n <= DOWNLOAD_LIMIT));
    }
    Ok(entry)
}
async fn file(
    cfg: &ExecutorConfig,
    scope: &str,
    base: Option<String>,
    end: String,
    path: String,
    diff: bool,
) -> Result<Content> {
    ensure!(valid_path(&path));
    let after = entry(cfg, scope, &end, &path).await?;
    let mut result = Content {
        bytes: None,
        diff: None,
        truncated: false,
        binary: false,
    };
    if !diff {
        let entry = after.ok_or_else(|| anyhow::anyhow!("missing file"))?;
        let bytes = git(cfg, scope, &["cat-file", "blob", &entry.hash])
            .await?
            .stdout;
        ensure!(Some(bytes.len() as u64) == entry.size);
        result.binary = bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
        result.bytes = Some(STANDARD.encode(bytes));
    } else {
        let base = base.ok_or_else(|| anyhow::anyhow!("missing baseline"))?;
        let before = entry(cfg, scope, &base, &path).await?;
        ensure!(before.is_some() || after.is_some());
        ensure!(
            before
                .iter()
                .chain(&after)
                .all(|e| e.size.is_some_and(|s| s <= TEXT_LIMIT as u64))
        );
        let raw = git(
            cfg,
            scope,
            &[
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--no-color",
                "--no-relative",
                &base,
                &end,
                "--",
                &path,
            ],
        )
        .await?
        .stdout;
        let text = String::from_utf8_lossy(&raw);
        result.truncated = raw.len() > TEXT_LIMIT;
        result.binary = text.lines().any(|l| l.starts_with("Binary files "));
        result.diff = Some(text.chars().take(TEXT_LIMIT).collect());
    }
    Ok(result)
}
pub(crate) async fn run(config: &ExecutorConfig, request: Request) -> Result<Value> {
    let scope = match &request {
        Request::Capture { scope, .. }
        | Request::Status { scope, .. }
        | Request::File { scope, .. } => scope.clone(),
    };
    ensure!(config.snapshots_enabled && super::super::safe_scope(&scope) == scope);
    let _guard = lock(&scope).await;
    if !matches!(&request, Request::Capture { .. }) {
        let repository = repo_dir(config, &scope);
        ensure!(
            repository.canonicalize()?
                == config
                    .snapshots_dir
                    .canonicalize()?
                    .join(&scope)
                    .join("repo.git")
        );
        ensure!(repository.join("HEAD").is_file());
    }
    match request {
        Request::Capture {
            phase, base, paths, ..
        } => Ok(json!(capture(config, &scope, &phase, base, paths).await?)),
        Request::Status { base, end, .. } => {
            let baseline = retained(config, &scope, base.as_deref()).await;
            let available = retained(config, &scope, end.as_deref()).await;
            let current = if available {
                current(config, &scope, end.as_deref().unwrap_or_default())
                    .await
                    .ok()
            } else {
                None
            };
            Ok(json!(Availability {
                base: baseline,
                end: available,
                current
            }))
        }
        Request::File {
            base,
            end,
            path,
            diff,
            ..
        } => Ok(json!(file(config, &scope, base, end, path, diff).await?)),
    }
}
