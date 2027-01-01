use super::*;
use crate::updates::Updates;
use std::os::unix::fs::symlink;

fn test_release(bytes: &[u8]) -> Release {
    Release {
        repository_url: "https://github.com/KMMoonlight/open-flow-bot".into(),
        tag: format!("v{}", env!("CARGO_PKG_VERSION")),
        name: "OpenFlow.dmg".into(),
        size: bytes.len() as u64,
        digest: Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    }
}

#[test]
fn rechecks_contents_and_mounts_only_a_private_snapshot() {
    let work = private_dir(Path::new("/private/tmp")).unwrap();
    assert_eq!(
        work.path().metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    let input = work.path().join("saved.dmg");
    let image = work.path().join("image.dmg");
    let item = test_release(b"original");
    assert_eq!(verified_copy(&item, &input, &image), Err("missing"));
    fs::write(&input, b"original").unwrap();
    let link = work.path().join("alias.dmg");
    symlink(&input, &link).unwrap();
    assert_eq!(verified_copy(&item, &link, &image), Err("missing"));
    verified_copy(&item, &input, &image).unwrap();
    fs::write(&input, b"modified").unwrap();
    assert_eq!(fs::read(&image).unwrap(), b"original");
    assert!(
        xattr::get(&image, "com.apple.quarantine")
            .unwrap()
            .is_some()
    );
    assert_eq!(
        verified_copy(&item, &input, &work.path().join("bad.dmg")),
        Err("integrity")
    );
    fs::write(&input, b"short").unwrap();
    assert_eq!(
        verified_copy(&item, &input, &work.path().join("short.dmg")),
        Err("integrity")
    );
}

#[test]
fn limits_replacement_to_an_installed_app() {
    for path in [
        "/Volumes/OpenFlow/OpenFlow.app/Contents/MacOS/open-flow-bot",
        "/private/var/folders/a/AppTranslocation/q/OpenFlow.app/Contents/MacOS/open-flow-bot",
        "/Users/test/target/release/open-flow-bot",
        "/Applications/OpenFlow.app/Contents/MacOS/other",
    ] {
        assert_eq!(installed_bundle(Path::new(path)), Err("location"));
    }
    let bundle = Path::new("/Applications/OpenFlow.app");
    assert_eq!(installed_bundle(&bundle.join(EXECUTABLE)).unwrap(), bundle);
}

#[test]
fn swaps_whole_bundles_and_recovers_the_original_if_restart_fails() {
    let work = tempfile::tempdir().unwrap();
    let current = work.path().join("My app.app");
    fs::create_dir(&current).unwrap();
    fs::write(current.join("version"), "old").unwrap();
    for success in [false, true] {
        let stage = private_dir(work.path()).unwrap();
        let next = stage.path().join("OpenFlow.app");
        fs::create_dir(&next).unwrap();
        fs::write(next.join("version"), "new").unwrap();
        let result = replace(&current, stage, || {
            assert_eq!(fs::read(current.join("version"))?, b"new");
            assert_eq!(fs::read(next.join("version"))?, b"old");
            if success {
                Ok(())
            } else {
                Err(io::ErrorKind::ConnectionRefused.into())
            }
        });
        assert_eq!(result, if success { Ok(()) } else { Err("restart") });
        assert_eq!(
            fs::read(current.join("version")).unwrap(),
            if success { b"new" } else { b"old" }
        );
        assert_eq!(work.path().read_dir().unwrap().count(), 1);
    }
}

#[test]
fn holds_the_new_workspace_until_the_old_host_closes() {
    assert!(connect("../other", "1.0.0", Path::new("/app")).is_err());
    let state = Updates::default();
    let work = private_dir(Path::new("/private/tmp")).unwrap();
    let token = work
        .path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let exe = Path::new("/Applications/OpenFlow.app").join(EXECUTABLE);
    let listener = UnixListener::bind(work.path().join("ready")).unwrap();
    let expected = greeting("1.0.0", &exe);
    let child = std::thread::spawn(move || connect(&token, "1.0.0", &exe));
    let (mut stream, _) = listener.accept().unwrap();
    let mut reply = vec![0; expected.len()];
    stream.read_exact(&mut reply).unwrap();
    assert_eq!(reply, expected);
    assert!(!child.is_finished());
    let mut restart = state.restart.lock().unwrap();
    assert!(state.installing());
    *restart = Some(stream);
    drop(restart);
    assert!(!state.installing());
    state.finish_restart();
    child.join().unwrap().unwrap();
}

#[test]
#[ignore = "requires a locally built macOS DMG and permission to mount it"]
fn stages_the_built_installer_and_rolls_back_in_isolation() {
    let input = PathBuf::from(env::var_os("OPENFLOW_TEST_DMG").unwrap());
    let item = test_release(&fs::read(&input).unwrap());
    let work = private_dir(Path::new("/private/tmp")).unwrap();
    let image = work.path().join("image.dmg");
    verified_copy(&item, &input, &image).unwrap();
    let bundle = work.path().join("Installed.app");
    let stage = private_dir(work.path()).unwrap();
    let staged = stage.path().join("OpenFlow.app");
    extract(&image, &work.path().join("mount"), &staged).unwrap();
    let version = item.tag.trim_start_matches('v');
    identity(&staged, "app.wency.desktop", version).unwrap();
    assert_eq!(identity(&staged, "other", version), Err("identity"));
    assert_eq!(
        identity(&staged, "app.wency.desktop", "0.0.0"),
        Err("identity")
    );
    assert!(
        xattr::get(&staged, "com.apple.quarantine")
            .unwrap()
            .is_some()
    );
    assert!(run(Command::new("/usr/bin/ditto")
        .arg(env::var_os("OPENFLOW_TEST_OLD_APP").unwrap())
        .arg(&bundle)));
    verify_signature(&bundle, &staged).unwrap();
    let original = fs::read(bundle.join("Contents/Info.plist")).unwrap();
    assert_eq!(
        replace(&bundle, stage, || {
            identity(&bundle, "app.wency.desktop", version).unwrap();
            fs::write(bundle.join("Contents/Info.plist"), b"changed")?;
            assert_eq!(verify_signature(&staged, &bundle), Err("identity"));
            Err::<(), _>(io::ErrorKind::ConnectionRefused.into())
        }),
        Err("restart")
    );
    assert_eq!(
        fs::read(bundle.join("Contents/Info.plist")).unwrap(),
        original
    );
}

#[test]
#[ignore = "requires a local macOS app build and Launch Services"]
fn local_build_reports_its_version_before_opening_the_workspace() {
    let work = private_dir(Path::new("/private/tmp")).unwrap();
    let bundle = work.path().join("OpenFlow.app");
    assert!(run(Command::new("/usr/bin/ditto")
        .arg(env::var_os("OPENFLOW_TEST_APP").unwrap())
        .arg(&bundle)));
    let version = env!("CARGO_PKG_VERSION");
    identity(&bundle, "app.wency.desktop", version).unwrap();
    let mut child = launch(&bundle, version, work.path()).unwrap();
    child.write_all(b"abort").unwrap();
    assert_eq!(child.read(&mut [0]).unwrap(), 0);
}
