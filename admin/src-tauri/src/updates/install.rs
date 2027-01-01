use super::{Release, Result, quarantine};
use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, Permissions},
    io::{self, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::{Builder, TempDir};

const EXECUTABLE: &str = "Contents/MacOS/open-flow-bot";
const RESTART_ARG: &str = "--openflow-update";
const TIMEOUT: Duration = Duration::from_secs(60);

fn private_dir(parent: &Path) -> Result<TempDir> {
    Builder::new()
        .prefix(".openflow-")
        .rand_bytes(20)
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(|_| "install")
}

fn verified_copy(item: &Release, path: &Path, image: &Path) -> Result<()> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut input = File::from(open(path, flags, Mode::empty()).map_err(|_| "missing")?);
    let meta = input.metadata().map_err(|_| "missing")?;
    if !meta.is_file() || meta.len() != item.size {
        return Err("integrity");
    }
    let mut output = File::create_new(image).map_err(|_| "install")?;
    let mut hash = Sha256::new();
    let mut copied = 0;
    let mut buffer = [0; 65536];
    loop {
        let n = input.read(&mut buffer).map_err(|_| "missing")?;
        if n == 0 {
            break;
        }
        copied += n as u64;
        if copied > item.size {
            return Err("integrity");
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(|_| "install")?;
    }
    item.verify(copied, hash)?;
    quarantine(&output).map_err(|_| "install")
}

fn run(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success())
}

fn extract(image: &Path, mount: &Path, staged: &Path) -> Result<()> {
    fs::create_dir(mount).map_err(|_| "install")?;
    if !run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(mount)
        .arg(image))
    {
        return Err("install");
    }
    let source = mount.join("OpenFlow.app");
    let copied = !source.is_symlink()
        && source.is_dir()
        && run(Command::new("/usr/bin/ditto").arg(&source).arg(staged));
    if !run(Command::new("/usr/bin/hdiutil").arg("detach").arg(mount)) || !copied {
        return Err("install");
    }
    quarantine(&File::open(staged).map_err(|_| "install")?).map_err(|_| "install")
}

fn identity(bundle: &Path, identifier: &str, version: &str) -> Result<()> {
    for name in [
        "Contents/Info.plist",
        EXECUTABLE,
        "Contents/MacOS/desktop-host",
    ] {
        let file = bundle.join(name);
        if !file.is_file() || file.canonicalize().as_deref().ok() != Some(&file) {
            return Err("identity");
        }
    }
    let info =
        plist::Value::from_file(bundle.join("Contents/Info.plist")).map_err(|_| "identity")?;
    let entries = info.as_dictionary().ok_or("identity")?;
    for (key, expected) in [
        ("CFBundleIdentifier", identifier),
        ("CFBundleExecutable", "open-flow-bot"),
        ("CFBundleShortVersionString", version),
    ] {
        if entries.get(key).and_then(plist::Value::as_string) != Some(expected) {
            return Err("identity");
        }
    }
    Ok(())
}

fn verify_signature(current: &Path, staged: &Path) -> Result<()> {
    let signature = Command::new("/usr/bin/codesign")
        .args(["-dv", "-r-"])
        .arg(current)
        .output()
        .map_err(|_| "identity")?;
    if !signature.status.success() {
        return Err("identity");
    }
    let details = String::from_utf8_lossy(&signature.stderr);
    let mut verify = Command::new("/usr/bin/codesign");
    verify.args(["--verify", "--deep", "--strict"]);
    if !details.lines().any(|line| line == "Signature=adhoc") {
        let text = String::from_utf8_lossy(&signature.stdout);
        let requirement = text
            .lines()
            .chain(details.lines())
            .find_map(|line| line.strip_prefix("designated => "))
            .ok_or("identity")?;
        verify.arg(format!("-R={requirement}"));
    }
    if !run(verify.arg(staged)) {
        return Err("identity");
    }
    Ok(())
}

fn greeting(version: &str, executable: &Path) -> Vec<u8> {
    let mut bytes = version.as_bytes().to_vec();
    bytes.push(0);
    bytes.extend_from_slice(executable.as_os_str().as_encoded_bytes());
    bytes
}

fn connect(token: &str, version: &str, executable: &Path) -> io::Result<()> {
    let suffix = token.strip_prefix(".openflow-").unwrap_or_default();
    if suffix.len() != 20 || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut stream = UnixStream::connect(Path::new("/private/tmp").join(token).join("ready"))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.write_all(&greeting(version, executable))?;
    let mut start = [0; 5];
    stream.read_exact(&mut start)?;
    if &start != b"start" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub fn await_restart(version: &Version) -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() == Some(RESTART_ARG.as_ref()) {
        let token = args.next().ok_or(io::ErrorKind::InvalidInput)?;
        connect(
            &token.to_string_lossy(),
            &version.to_string(),
            &env::current_exe()?.canonicalize()?,
        )?;
    }
    Ok(())
}

fn launch(bundle: &Path, version: &str, work: &Path) -> io::Result<UnixStream> {
    let listener = UnixListener::bind(work.join("ready"))?;
    listener.set_nonblocking(true)?;
    let mut open = Command::new("/usr/bin/open")
        .arg("-n")
        .arg(bundle)
        .args(["--args", RESTART_ARG])
        .arg(work.file_name().unwrap())
        .spawn()?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if open.try_wait()?.is_some_and(|status| !status.success()) {
            return Err(io::ErrorKind::ConnectionRefused.into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let expected = greeting(version, &bundle.join(EXECUTABLE));
                let mut reply = vec![0; expected.len()];
                stream.read_exact(&mut reply)?;
                if reply != expected {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                return Ok(stream);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::park_timeout(Duration::from_millis(50));
            }
            Err(err) => return Err(err),
        }
    }
}

fn replace<T>(bundle: &Path, stage: TempDir, restart: impl FnOnce() -> io::Result<T>) -> Result<T> {
    let staged = stage.path().join("OpenFlow.app");
    let swap = || renameat_with(CWD, &staged, CWD, bundle, RenameFlags::EXCHANGE);
    swap().map_err(|_| "location")?;
    match restart() {
        Ok(child) => Ok(child),
        Err(_) => {
            if swap().is_err() {
                let _ = stage.keep();
                return Err("restore");
            }
            Err("restart")
        }
    }
}

fn installed_bundle(exe: &Path) -> Result<PathBuf> {
    let bundle = exe.ancestors().nth(3).ok_or("location")?;
    if bundle.extension().is_none_or(|ext| ext != "app")
        || bundle.join(EXECUTABLE) != exe
        || bundle.starts_with("/Volumes")
        || bundle
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation")
    {
        return Err("location");
    }
    Ok(bundle.to_owned())
}

pub(super) fn install(
    item: &Release,
    path: &Path,
    identifier: &str,
    current: &Version,
) -> Result<UnixStream> {
    let exe = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| "location")?;
    let bundle = installed_bundle(&exe)?;
    let version = item.tag.trim_start_matches('v');
    if !Version::parse(version).is_ok_and(|v| v.cmp_precedence(current).is_gt()) {
        return Err("expired");
    }
    identity(&bundle, identifier, &current.to_string()).map_err(|_| "location")?;
    let stage = private_dir(bundle.parent().ok_or("location")?).map_err(|_| "location")?;
    let staged = stage.path().join("OpenFlow.app");
    let work = private_dir(Path::new("/private/tmp"))?;
    let image = work.path().join("update.dmg");
    verified_copy(item, path, &image)?;
    extract(&image, &work.path().join("mount"), &staged)?;
    identity(&staged, identifier, version)?;
    verify_signature(&bundle, &staged)?;
    replace(&bundle, stage, || launch(&bundle, version, work.path()))
}

#[cfg(test)]
mod tests;
