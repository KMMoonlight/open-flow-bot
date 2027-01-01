use super::*;
use sha2::{Digest, Sha256};
use std::{
    ffi::{CStr, CString},
    fs::{File, Metadata},
    io::{Error, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::Path,
};
use uuid::Uuid;

const MAX_FILES: usize = 5_000;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;
type Entries = BTreeMap<PathBuf, Entry>;

fn id(meta: &Metadata) -> Identity {
    Identity {
        device: meta.dev(),
        inode: meta.ino(),
    }
}

fn directory(path: &Path) -> Result<File> {
    Ok(File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
        .open(path)?)
}

fn child(dir: &File, name: &CStr, extra: i32) -> std::io::Result<File> {
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC | extra,
            0o600 as libc::c_int,
        )
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn component(path: &Path) -> Result<CString> {
    let value = path
        .file_name()
        .and_then(|v| v.to_str())
        .context("项目文件名需要 UTF-8 编码")?;
    ensure!(
        value != "." && value != ".." && !value.contains('/'),
        "项目路径无效"
    );
    Ok(CString::new(value)?)
}

fn content(file: File, device: u64) -> Result<(Entry, Vec<u8>)> {
    let meta = file.metadata()?;
    ensure!(
        meta.dev() == device && meta.is_file() && meta.nlink() == 1,
        "只支持同一卷内的普通文件，请移除链接"
    );
    ensure!(meta.len() <= MAX_FILE, "单文件最多 64 MB");
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    (&file).take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    ensure!(
        bytes.len() as u64 == meta.len()
            && meta.modified()? == after.modified()?
            && after.nlink() == 1,
        "文件正在变化，请稍后重试"
    );
    let digest = format!("{:x}", Sha256::digest(&bytes));
    Ok((
        Entry {
            id: id(&meta),
            digest: Some(digest),
            mode: meta.mode() & 0o777,
        },
        bytes,
    ))
}

fn scanned(root: &Path, expected: &Identity, dest: Option<&Path>) -> Result<Entries> {
    let mut results = Entries::new();
    let mut directories = vec![(PathBuf::new(), expected.clone())];
    let mut total = 0u64;
    while let Some((rel, identity)) = directories.pop() {
        let path = root.join(&rel);
        let dir = directory(&path)?;
        ensure!(
            id(&dir.metadata()?) == identity,
            "项目目录已变化，请重新选择"
        );
        for entry in fs::read_dir(&path)? {
            let filename = entry?.file_name();
            let label = filename.to_str().context("请使用 UTF-8 文件名")?;
            if label.starts_with('.') || matches!(label, "node_modules" | "target" | "__pycache__")
            {
                continue;
            }
            let key = rel.join(&filename);
            ensure!(
                results.len() < MAX_FILES && key.components().count() <= 48,
                "项目过大，请选择更小的子目录"
            );
            let name = component(&key)?;
            let stat = fs::symlink_metadata(root.join(&key))?;
            ensure!(
                stat.dev() == expected.device
                    && (stat.is_dir() || (stat.is_file() && stat.nlink() == 1)),
                "项目内含链接、其他磁盘或特殊文件，请选择普通目录"
            );
            let source = child(&dir, &name, libc::O_RDONLY)?;
            let meta = source.metadata()?;
            ensure!(id(&stat) == id(&meta), "目录内容已变化，请重试");
            let item = if meta.is_dir() {
                if let Some(dest) = dest {
                    fs::create_dir(dest.join(&key))?;
                }
                directories.push((key.clone(), id(&meta)));
                Entry {
                    id: id(&meta),
                    digest: None,
                    mode: meta.mode() & 0o777,
                }
            } else {
                let (item, data) = content(source, expected.device)?;
                total += data.len() as u64;
                ensure!(total <= MAX_BYTES, "项目最多 256 MB，请选择更小的子目录");
                if let Some(dest) = dest {
                    let mut out = File::options()
                        .write(true)
                        .create_new(true)
                        .mode(0o600 | (item.mode & 0o100))
                        .open(dest.join(&key))?;
                    out.write_all(&data)?;
                }
                item
            };
            results.insert(key, item);
        }
        ensure!(
            id(&directory(&path)?.metadata()?) == identity,
            "项目目录已变化，请重新选择"
        );
    }
    Ok(results)
}

pub(super) fn attach(store: &Store, frame: &Value, existing: &Folders) -> Result<Grant> {
    let path = Path::new(frame["path"].as_str().context("请选择项目目录")?);
    ensure!(
        path.is_absolute() && !path.symlink_metadata()?.is_symlink(),
        "请选择真实项目目录"
    );
    let root = path.canonicalize()?;
    let private = store
        .base
        .parent()
        .filter(|p| p.ends_with("accounts"))
        .unwrap_or(&store.base);
    ensure!(
        root.components().count() > 3 && !root.starts_with(private) && !private.starts_with(&root),
        "请选择独立的项目子目录"
    );
    ensure!(
        !root
            .iter()
            .any(|name| name.as_encoded_bytes().starts_with(b".")),
        "请选择公开的项目子目录"
    );
    let access = frame["access"].as_str().unwrap_or("read");
    let temporary = frame["temporary"].as_bool().unwrap_or(false);
    ensure!(
        matches!(access, "read" | "write" | "direct"),
        "请选择访问权限"
    );
    ensure!(!temporary || access != "write", "手动写回需要长期保留副本");
    ensure!(
        !existing.folders.iter().any(|g| g.root == root),
        "该文件夹已授权，请直接切换。修改权限请先移除原授权"
    );
    let identity = id(&directory(&root)?.metadata()?);
    let scope = format!("{PREFIX}{}", Uuid::new_v4().simple());
    let staging = tempfile::tempdir_in(&store.workspace)?;
    let entries = scanned(&root, &identity, Some(staging.path()))?;
    let copy_id = id(&directory(staging.path())?.metadata()?);
    fs::rename(staging.path(), store.workspace.join(&scope))?;
    Ok(Grant {
        root,
        id: identity,
        scope,
        copy_id,
        access: access.into(),
        temporary,
        entries,
    })
}

pub(super) fn check_copy(workspace: &Path, grant: &Grant) -> Result<()> {
    let dir = directory(&workspace.join(&grant.scope)).context("工作副本丢失，请重新选择")?;
    ensure!(
        id(&dir.metadata()?) == grant.copy_id,
        "工作副本已经更换，请重新选择"
    );
    Ok(())
}

fn publish(
    parent: &File,
    name: &CStr,
    expected: Option<&Entry>,
    data: &[u8],
    device: u64,
) -> Result<Entry> {
    let fd = parent.as_raw_fd();
    let tmp = CString::new(format!(".wency-{}", Uuid::new_v4().simple()))?;
    let out = child(parent, &tmp, libc::O_CREAT | libc::O_EXCL | libc::O_RDWR)?;
    let remove = || unsafe { libc::unlinkat(fd, tmp.as_ptr(), 0) };
    let write = || -> Result<()> {
        (&out).write_all(data)?;
        if let Some(existing) = expected {
            out.set_permissions(fs::Permissions::from_mode(existing.mode))?;
        }
        out.sync_all()?;
        Ok(())
    };
    if let Err(e) = write() {
        remove();
        return Err(e);
    }
    let flags = if expected.is_some() {
        libc::RENAME_SWAP
    } else {
        libc::RENAME_EXCL
    };
    let exchange = || unsafe { libc::renameatx_np(fd, tmp.as_ptr(), fd, name.as_ptr(), flags) };
    if exchange() != 0 {
        let error = Error::last_os_error();
        remove();
        return Err(error).context("原文件已变化或文件系统不支持安全写回");
    }
    if let Some(expected) = expected {
        let original = child(parent, &tmp, libc::O_RDONLY)
            .ok()
            .and_then(|f| content(f, device).ok());
        if !original.is_some_and(|(item, _)| item == *expected) {
            ensure!(
                exchange() == 0,
                "检测到并发修改，请检查目录中的恢复文件 {}",
                tmp.to_string_lossy()
            );
            remove();
            bail!("原文件已变化，请重新选择项目后再保存");
        }
        ensure!(
            remove() == 0,
            "请清理项目中的临时文件 {}",
            tmp.to_string_lossy()
        );
    }
    let meta = out.metadata()?;
    Ok(Entry {
        id: id(&meta),
        digest: Some(format!("{:x}", Sha256::digest(data))),
        mode: meta.mode() & 0o777,
    })
}

fn original_parent(grant: &Grant, key: &Path) -> Result<File> {
    let rel = key.parent().context("目标路径无效")?;
    let parent = directory(&grant.root.join(rel))?;
    let expected = if rel == Path::new("") {
        &grant.id
    } else {
        &grant.entries.get(rel).context("原目录已变化")?.id
    };
    ensure!(
        id(&parent.metadata()?) == *expected
            && id(&directory(&grant.root)?.metadata()?) == grant.id,
        "原项目目录已变化，请重新选择"
    );
    Ok(parent)
}

pub(super) fn refresh(store: &Store, bot: &str, mut folders: Folders, scope: &str) -> Result<()> {
    let grant = folders
        .folders
        .iter_mut()
        .find(|g| g.scope == scope)
        .context("文件夹授权已变化")?;
    let copy = store.workspace.join(scope);
    let working = scanned(&copy, &grant.copy_id, None)?;
    let original = scanned(&grant.root, &grant.id, None)?;
    if original == grant.entries
        && working.len() == original.len()
        && working
            .iter()
            .all(|(k, v)| original.get(k).is_some_and(|o| v.digest == o.digest))
    {
        return Ok(());
    }
    let staging = tempfile::tempdir_in(&store.workspace)?;
    grant.entries = scanned(&grant.root, &grant.id, Some(staging.path()))?;
    grant.copy_id = id(&directory(staging.path())?.metadata()?);
    let parent = directory(&store.workspace)?;
    let name = component(&copy)?;
    let tmp = component(staging.path())?;
    let fd = parent.as_raw_fd();
    let swap =
        || unsafe { libc::renameatx_np(fd, tmp.as_ptr(), fd, name.as_ptr(), libc::RENAME_SWAP) };
    ensure!(swap() == 0, "刷新项目目录失败，请重新选择");
    if let Err(e) = store.update(bot, folders) {
        ensure!(swap() == 0, "请重新授权文件夹");
        return Err(e);
    }
    Ok(())
}

pub(super) fn save(store: &Store, grant: &mut Grant) -> Result<usize> {
    let copy = store.workspace.join(&grant.scope);
    let working = scanned(&copy, &grant.copy_id, None)?;
    let source = scanned(&grant.root, &grant.id, None)?;
    let mut changes = Vec::new();
    for (key, entry) in &working {
        let expected = grant.entries.get(key);
        if expected.is_some_and(|e| e.digest == entry.digest) {
            continue;
        }
        ensure!(
            expected == source.get(key),
            "原项目中的 {} 已变化，已保留本机副本",
            key.display()
        );
        ensure!(
            expected.is_none_or(|e| e.digest.is_some() && entry.digest.is_some()),
            "请保留原文件类型"
        );
        changes.push((key, entry));
    }
    let mut saved = 0;
    let apply = || -> Result<()> {
        for (key, entry) in changes {
            let parent = original_parent(grant, key)?;
            let name = component(key)?;
            let current = if entry.digest.is_none() {
                if unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
                    return Err(Error::last_os_error()).context("无法新建目录");
                }
                let meta = child(&parent, &name, libc::O_DIRECTORY)?.metadata()?;
                Entry {
                    id: id(&meta),
                    digest: None,
                    mode: meta.mode() & 0o777,
                }
            } else {
                let src = File::options()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
                    .open(copy.join(key))?;
                let (version, bytes) = content(src, grant.copy_id.device)?;
                ensure!(version == *entry, "工作副本已变化，请重试");
                let published = publish(
                    &parent,
                    &name,
                    grant.entries.get(key),
                    &bytes,
                    grant.id.device,
                )?;
                saved += 1;
                published
            };
            grant.entries.insert(key.clone(), current);
        }
        Ok(())
    };
    if let Err(error) = apply() {
        if saved > 0 {
            bail!("已保存 {saved} 个文件，其余文件请处理后重试。{error}");
        }
        return Err(error);
    }
    Ok(saved)
}
