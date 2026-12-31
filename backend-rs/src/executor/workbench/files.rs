use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;

pub fn visible(name: &str) -> bool {
    snapshots::review::valid_path(name)
        && name.split('/').all(|s| {
            let key = s.to_ascii_lowercase();
            !matches!(
                key.as_str(),
                "target"
                    | "node_modules"
                    | ".ssh"
                    | ".aws"
                    | ".gnupg"
                    | ".venv"
                    | ".npmrc"
                    | ".netrc"
                    | "credentials"
                    | "id_rsa"
                    | "id_ed25519"
                    | ".ds_store"
            ) && !key.starts_with(".env")
                && !key.ends_with(".pem")
                && !key.ends_with(".key")
        })
}
pub fn root(c: &ExecutorConfig, scope: &str) -> ApiResult<PathBuf> {
    let owner = super::super::scope_root(scope);
    let root = guard::scoped_root(&c.workspace_dir, &owner).map_err(|_| missing())?;
    guard::scoped_root(&c.files_dir, &owner).map_err(|_| missing())?;
    if scope == owner {
        return Ok(root);
    }
    let name = scope
        .strip_prefix(&format!("{owner}/.worktrees/"))
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 64
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .ok_or_else(missing)?;
    let path = root.join(".worktrees").join(name);
    if path.canonicalize().ok().as_ref() != Some(&path) || !path.is_dir() {
        return Err(missing());
    }
    Ok(path)
}

pub fn path(root: &Path, name: &str) -> ApiResult<PathBuf> {
    if !visible(name) {
        return Err(missing());
    }
    let path = root.join(name);
    if path.canonicalize().ok().as_ref() != Some(&path) || !path.is_file() {
        return Err(missing());
    }
    Ok(path)
}
fn open(path: &Path) -> ApiResult<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "macos")]
    if crate::desktop::grants::enabled() {
        return guard::regular(path, &mut opts).map_err(|_| missing());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path).map_err(|_| missing())?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(missing());
    }
    Ok(file)
}
pub fn text(root: &Path, name: &str) -> ApiResult<String> {
    let mut bytes = Vec::new();
    open(&path(root, name)?)?
        .take(262_145)
        .read_to_end(&mut bytes)
        .map_err(|_| missing())?;
    if bytes.len() > 262_144 {
        return Err(ApiError::PayloadTooLarge(
            "在线编辑支持 256 KB 以内的文件。".into(),
        ));
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|t| !t.contains('\0'))
        .ok_or_else(|| ApiError::BadRequest("请选择 UTF-8 文本文件。".into()))
}

fn collect(
    root: &Path,
    dir: &Path,
    files: &mut BTreeMap<String, DevFile>,
    budget: &mut (usize, u64),
) -> ApiResult<()> {
    let large = || ApiError::PayloadTooLarge("工作台支持 5000 个条目、合计 128 MB 的项目。".into());
    for entry in std::fs::read_dir(dir).map_err(|_| missing())? {
        budget.0 = budget.0.checked_sub(1).ok_or_else(large)?;
        let entry = entry.map_err(|_| missing())?;
        let full = entry.path();
        let Some(rel) = full
            .strip_prefix(root)
            .ok()
            .and_then(Path::to_str)
            .filter(|s| visible(s))
        else {
            continue;
        };
        let ty = entry.file_type().map_err(|_| missing())?;
        if ty.is_dir() {
            if full.canonicalize().ok().as_ref() != Some(&full) {
                return Err(missing());
            }
            collect(root, &full, files, budget)?;
        } else if ty.is_file() {
            let file = open(&full)?;
            let metadata = file.metadata().map_err(|_| missing())?;
            let size = metadata.len();
            budget.1 = budget.1.checked_sub(size).ok_or_else(large)?;
            let mut hash = Sha256::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                hash.update(metadata.permissions().mode().to_le_bytes());
            }
            let mut bytes = Vec::new();
            file.take(size + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| missing())?;
            if bytes.len() as u64 != size {
                return Err(stale());
            }
            hash.update(&bytes);
            files.insert(
                rel.into(),
                DevFile {
                    path: rel.into(),
                    size,
                    version: format!("{:x}", hash.finalize()),
                    editable: size <= 262_144
                        && !bytes.contains(&0)
                        && std::str::from_utf8(&bytes).is_ok(),
                },
            );
        }
    }
    Ok(())
}
pub async fn scan(root: &Path) -> ApiResult<Vec<DevFile>> {
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut files = BTreeMap::new();
        collect(&root, &root, &mut files, &mut (5000, 128 * 1024 * 1024))?;
        Ok(files.into_values().collect())
    })
    .await
    .map_err(ApiError::internal)?
}
pub async fn save(
    c: &ExecutorConfig,
    scope: &str,
    root: &Path,
    name: &str,
    content: &str,
) -> ApiResult<()> {
    let path = path(root, name)?;
    let before = text(root, name)?;
    if content.len() > 262_144 || content.contains('\0') {
        return Err(ApiError::PayloadTooLarge(
            "请保存 256 KB 以内的文本。".into(),
        ));
    }
    let _quota = super::super::limits::reserve_write(c, scope, &path, content.len()).await?;
    snapshots::auto_snapshot(c, scope, "before workbench edit")
        .await
        .map_err(ApiError::internal)?;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(missing)?)
        .map_err(ApiError::internal)?;
    temp.as_file()
        .set_permissions(path.metadata().map_err(|_| missing())?.permissions())
        .map_err(ApiError::internal)?;
    temp.write_all(content.as_bytes())
        .map_err(ApiError::internal)?;
    temp.as_file().sync_all().map_err(ApiError::internal)?;
    if text(root, name)? != before {
        return Err(stale());
    }
    temp.persist(path).map_err(ApiError::internal)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_scope_excludes_metadata_and_siblings() {
        for p in [
            ".git/config",
            "copy/.env.local",
            "/usr/bin/git",
            ".worktrees/second/README",
            "sub/../outside",
            "key.pem",
            "../abc",
        ] {
            assert!(!visible(p));
        }
        assert!(visible("src/有 空格.ts"));
    }
}
