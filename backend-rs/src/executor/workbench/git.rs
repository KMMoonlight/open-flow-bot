use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

async fn git(c: &ExecutorConfig, user: &str, dir: &Path, args: &[&str]) -> ApiResult<String> {
    let output = worktrees::git(c, user, dir, args)
        .await
        .map_err(|_| ApiError::Conflict("请刷新仓库状态，核对当前分支和工作目录。".into()))?;
    String::from_utf8(output.stdout)
        .map_err(|_| ApiError::BadRequest("请选择使用 UTF-8 路径的仓库。".into()))
}
async fn head(c: &ExecutorConfig, user: &str, dir: &Path) -> ApiResult<String> {
    Ok(git(c, user, dir, &["rev-parse", "--verify", "HEAD"])
        .await?
        .trim()
        .into())
}
fn object(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn paths(raw: &str) -> Vec<DevChange> {
    raw.split('\0')
        .filter_map(|row| {
            let name = row.get(3..)?;
            if !files::visible(name) {
                return None;
            }
            Some(DevChange {
                path: name.into(),
                status: row[..2].trim().to_string(),
            })
        })
        .collect()
}
const STATUS: &[&str] = &[
    "status",
    "--porcelain=v1",
    "-z",
    "--no-renames",
    "--untracked-files=all",
];
pub async fn inspect(
    c: &ExecutorConfig,
    r: &Operation,
    root: &Path,
    include_patch: bool,
) -> ApiResult<DevSnapshot> {
    let owner = super::super::scope_root(&r.scope);
    let main = files::root(c, &owner)?;
    let mut s = DevSnapshot {
        files: files::scan(root).await?,
        ..Default::default()
    };
    let mut hash = Sha256::new();
    hash.update(r.scope.as_bytes());
    hash.update(serde_json::to_vec(&s.files).map_err(ApiError::internal)?);
    if main.join(".git").is_dir()
        && !main.join(".git").is_symlink()
        && root.join(".git").exists()
        && !root.join(".git").is_symlink()
    {
        s.head = head(c, &owner, root).await?;
        if !object(&s.head) {
            return Err(stale());
        }
        s.branch = git(c, &owner, root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .await?
            .trim()
            .into();
        s.main_head = if main == root {
            s.head.clone()
        } else {
            head(c, &owner, &main).await?
        };
        s.main_branch = if main == root {
            s.branch.clone()
        } else {
            git(c, &owner, &main, &["rev-parse", "--abbrev-ref", "HEAD"])
                .await?
                .trim()
                .into()
        };
        let raw = git(c, &owner, root, STATUS).await?;
        s.dirty = !raw.is_empty();
        s.main_dirty = if main == root {
            s.dirty
        } else {
            !git(c, &owner, &main, STATUS).await?.is_empty()
        };
        s.changes = paths(&raw);
        hash.update(
            serde_json::to_vec(&(
                &s.head,
                &s.main_head,
                &s.main_branch,
                &s.branch,
                s.main_dirty,
                &raw,
            ))
            .map_err(ApiError::internal)?,
        );
        if include_patch {
            let against = r.base.as_deref().filter(|b| object(b)).unwrap_or("HEAD");
            let names = git(
                c,
                &owner,
                root,
                &["diff", "--name-only", "--no-renames", "-z", against, "--"],
            )
            .await?;
            let names = names
                .split('\0')
                .filter(|p| files::visible(p))
                .collect::<BTreeSet<_>>();
            s.compared = names.iter().map(|p| p.to_string()).collect();
            if !names.is_empty() {
                let mut args = vec![
                    "--literal-pathspecs",
                    "diff",
                    "--no-color",
                    "--no-renames",
                    "--no-ext-diff",
                    "--no-textconv",
                    against,
                    "--",
                ];
                args.extend(names.iter().copied());
                let text = git(c, &owner, root, &args).await?;
                s.truncated = text.len() > 256 * 1024;
                s.patch = text.chars().take(256 * 1024).collect();
            }
            for change in &s.changes {
                if change.status != "??" {
                    continue;
                }
                if s.patch.len() >= 256 * 1024 {
                    s.truncated = true;
                    break;
                }
                s.patch.push_str(&format!(
                    "diff --git a/{0} b/{0}\n--- /dev/null\n+++ b/{0}\n",
                    change.path
                ));
                if let Ok(text) = files::text(root, &change.path) {
                    for line in text.lines() {
                        if s.patch.len() + line.len() > 256 * 1024 {
                            s.truncated = true;
                            break;
                        }
                        s.patch.push_str(&format!("+{line}\n"));
                    }
                } else {
                    s.patch.push_str("二进制文件或较大的文件\n");
                }
            }
        }
    }
    s.revision = format!("{:x}", hash.finalize());
    Ok(s)
}

pub async fn commit(
    c: &ExecutorConfig,
    r: &Operation,
    dir: &Path,
    s: &DevSnapshot,
) -> ApiResult<String> {
    let user = super::super::scope_root(&r.scope);
    let msg = r.text.trim();
    if s.head.is_empty()
        || s.branch == "HEAD"
        || msg.is_empty()
        || msg.len() > 512
        || msg.chars().any(char::is_control)
        || r.paths.is_empty()
        || r.paths.len() > 256
        || r.paths
            .iter()
            .any(|p| !s.changes.iter().any(|v| &v.path == p))
    {
        return Err(ApiError::BadRequest(
            "请选择本次修改的文件，填写一行提交说明。".into(),
        ));
    }
    let mut add = vec!["--literal-pathspecs", "add", "-A", "--"];
    add.extend(r.paths.iter().map(String::as_str));
    git(c, &user, dir, &add).await?;
    let mut args = vec![
        "--literal-pathspecs",
        "-c",
        "user.name=open flow bot",
        "-c",
        "user.email=workspace@localhost",
        "commit",
        "--no-gpg-sign",
        "--only",
        "-m",
        msg,
        "--",
    ];
    args.extend(r.paths.iter().map(String::as_str));
    git(c, &user, dir, &args).await?;
    head(c, &user, dir).await
}
pub async fn merge(c: &ExecutorConfig, r: &Operation, s: &DevSnapshot) -> ApiResult<String> {
    let user = super::super::scope_root(&r.scope);
    let dir = files::root(c, &user)?;
    let branch = format!(
        "wency-subagent/{}",
        r.scope.rsplit('/').next().unwrap_or_default()
    );
    if r.scope == user
        || !object(&s.head)
        || s.branch != branch
        || s.dirty
        || s.main_dirty
        || s.main_branch == "HEAD"
        || s.head == s.main_head
    {
        return Err(ApiError::Conflict(
            "请先提交工作树的修改，核对主工作区状态后合并。".into(),
        ));
    }
    git(
        c,
        &user,
        &dir,
        &["merge-base", "--is-ancestor", &s.main_head, &s.head],
    )
    .await
    .map_err(|_| {
        ApiError::Conflict("两个分支都有新提交，请先在工作树中整合主分支的修改。".into())
    })?;
    if head(c, &user, &dir).await? != s.main_head {
        return Err(stale());
    }
    git(
        c,
        &user,
        &dir,
        &["merge", "--ff-only", "--no-edit", &s.head],
    )
    .await?;
    head(c, &user, &dir).await
}
