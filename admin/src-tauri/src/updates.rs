mod install;

pub use install::await_restart;
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State, Url, ipc::Channel};
use tauri_plugin_fs::FsExt;
use tauri_plugin_http::reqwest::{Client, Response, StatusCode, redirect::Policy};
use tokio::sync::watch;
use xattr::FileExt;

const LATEST_RELEASE_URL: &str = "https://api.github.com/repositories/1426357465/releases/latest";
const MAX_SIZE: u64 = 512 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Release {
    repository_url: String,
    tag: String,
    name: String,
    size: u64,
    digest: String,
}

impl Release {
    fn notes_url(&self) -> String {
        format!("{}/releases/tag/{}", self.repository_url, self.tag)
    }

    fn download_url(&self) -> String {
        format!(
            "{}/releases/download/{}/{}",
            self.repository_url, self.tag, self.name
        )
    }

    fn verify(&self, size: u64, hash: Sha256) -> Result<()> {
        let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if size != self.size || digest != self.digest {
            return Err("integrity");
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Updates {
    operation: tokio::sync::Mutex<()>,
    release: Mutex<Option<Release>>,
    download: Mutex<Option<watch::Sender<()>>>,
    saved: Mutex<Option<(Release, PathBuf)>>,
    restart: Mutex<Option<UnixStream>>,
}

impl Updates {
    pub fn installing(&self) -> bool {
        self.restart.try_lock().is_err()
    }

    pub fn finish_restart(&self) {
        if let Some(mut child) = self.restart.lock().unwrap().take() {
            let _ = child.write_all(b"start");
        }
    }

    fn installer(&self, name: &str) -> Result<(Release, PathBuf)> {
        let release = self.release.lock().unwrap();
        self.saved
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(item, _)| item.name == name && Some(item) == release.as_ref())
            .cloned()
            .ok_or("expired")
    }
}

fn select_release(body: &Value, current: &Version, arch: &str) -> Result<Option<Release>> {
    if body["draft"] != false || body["prerelease"] != false {
        return Err("unpublished");
    }
    let tag = body["tag_name"].as_str().ok_or("invalid")?;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).map_err(|_| "invalid")?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err("invalid");
    }
    if !version.cmp_precedence(current).is_gt() {
        return Ok(None);
    }
    let repository_url = body["html_url"]
        .as_str()
        .and_then(|url| url.strip_suffix(&format!("/releases/tag/{tag}")))
        .ok_or("invalid")?;
    let repository = repository_url
        .strip_prefix("https://github.com/KMMoonlight/")
        .ok_or("invalid")?;
    if matches!(repository, "" | "." | "..")
        || !repository
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err("invalid");
    }
    let targets = match arch {
        "aarch64" => ["aarch64", "arm64", "universal"],
        "x86_64" => ["x64", "x86_64", "universal"],
        _ => return Err("incompatible"),
    };
    let assets = body["assets"].as_array().ok_or("invalid")?;
    for name in targets.into_iter().flat_map(|target| {
        [
            format!("OpenFlow_{version}_{target}.dmg"),
            format!("OpenFlow-{version}-macOS-{target}.dmg"),
        ]
    }) {
        let Some(asset) = assets
            .iter()
            .find(|a| a["name"] == name && a["state"] == "uploaded")
        else {
            continue;
        };
        let size = asset["size"]
            .as_u64()
            .filter(|n| (1..=MAX_SIZE).contains(n))
            .ok_or("invalid")?;
        let digest = asset["digest"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha256:"))
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("invalid")?;
        return Ok(Some(Release {
            repository_url: repository_url.into(),
            tag: tag.into(),
            name,
            size,
            digest: digest.to_ascii_lowercase(),
        }));
    }
    Err("incompatible")
}

fn trusted_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

fn client(timeout: u64, policy: Policy) -> Result<Client> {
    Client::builder()
        .user_agent("OpenFlow-Desktop")
        .timeout(Duration::from_secs(timeout))
        .read_timeout(Duration::from_secs(30))
        .redirect(policy)
        .build()
        .map_err(|_| "network")
}

async fn latest(current: &Version) -> Result<Option<Release>> {
    let response = client(15, Policy::none())?
        .get(LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "network")?;
    read_latest(response, current).await
}

async fn read_latest(mut response: Response, current: &Version) -> Result<Option<Release>> {
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => return Err("unpublished"),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => return Err("limited"),
        status if status.is_redirection() => return Err("invalid"),
        _ => return Err("network"),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "network")? {
        if bytes.len() + chunk.len() > 1024 * 1024 {
            return Err("invalid");
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = serde_json::from_slice(&bytes).map_err(|_| "invalid")?;
    select_release(&body, current, std::env::consts::ARCH)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Value {
    let state = app.state::<Updates>();
    let current = &app.package_info().version;
    let mut report = json!({"current":current.to_string()});
    let Ok(_guard) = state.operation.try_lock() else {
        return json!({"current":current.to_string(), "issue":"busy"});
    };
    let result = latest(current).await;
    match result {
        Ok(release) => {
            if let Some(item) = &release {
                report["release"] = json!({
                    "version":item.tag.trim_start_matches('v'),
                    "name":item.name,
                    "size":item.size,
                    "url":item.notes_url()
                });
            }
            {
                let mut saved = state.saved.lock().unwrap();
                if let Some((_, path)) = saved
                    .as_ref()
                    .filter(|(item, _)| Some(item) == release.as_ref())
                {
                    report["saved"] = json!(path);
                } else {
                    *saved = None;
                }
            }
            *state.release.lock().unwrap() = release;
        }
        Err(issue) => {
            if !matches!(issue, "network" | "limited") {
                *state.release.lock().unwrap() = None;
                *state.saved.lock().unwrap() = None;
            }
            report["issue"] = issue.into();
        }
    }
    report
}

async fn save_package(
    mut response: Response,
    item: &Release,
    path: &Path,
    progress: impl Fn(u8),
) -> Result<()> {
    if response.status() != StatusCode::OK {
        return Err("download");
    }
    if response.content_length().is_some_and(|n| n != item.size) {
        return Err("integrity");
    }
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("save")?).map_err(|_| "save")?;
    let mut hash = Sha256::new();
    let mut received = 0;
    let mut percent = 0;
    while let Some(chunk) = response.chunk().await.map_err(|_| "download")? {
        received += chunk.len() as u64;
        if received > item.size {
            return Err("integrity");
        }
        file.write_all(&chunk).map_err(|_| "save")?;
        hash.update(&chunk);
        let next = (received * 100 / item.size) as u8;
        if next > percent {
            progress(next);
            percent = next;
        }
    }
    item.verify(received, hash)?;
    quarantine(file.as_file()).map_err(|_| "save")?;
    file.persist(path).map_err(|_| "save")?;
    Ok(())
}

fn quarantine(file: &std::fs::File) -> std::io::Result<()> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    file.set_xattr(
        "com.apple.quarantine",
        format!("0081;{time:x};OpenFlow;").as_bytes(),
    )
}

async fn download(item: &Release, path: &Path, progress: Channel<u8>) -> Result<()> {
    let policy = Policy::custom(|attempt| {
        if attempt.previous().len() <= 3 && trusted_redirect(attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    let response = client(900, policy)?
        .get(item.download_url())
        .send()
        .await
        .map_err(|_| "download")?;
    save_package(response, item, path, |value| {
        let _ = progress.send(value);
    })
    .await
}

#[tauri::command]
pub async fn download_update(
    app: AppHandle,
    state: State<'_, Updates>,
    name: String,
    path: PathBuf,
    progress: Channel<u8>,
) -> Result<()> {
    let _guard = state.operation.try_lock().map_err(|_| "busy")?;
    if !path.is_absolute()
        || !app.fs_scope().is_allowed(&path)
        || path.is_symlink()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("dmg"))
    {
        return Err("save");
    }
    let item = state
        .release
        .lock()
        .unwrap()
        .clone()
        .filter(|item| item.name == name)
        .ok_or("expired")?;
    let (send, mut cancel) = watch::channel(());
    *state.download.lock().unwrap() = Some(send);
    let result = tokio::select! {
        biased;
        _ = cancel.changed() => Err("cancelled"),
        result = download(&item, &path, progress) => result,
    };
    *state.download.lock().unwrap() = None;
    if result.is_ok() {
        *state.saved.lock().unwrap() = Some((item, path));
    }
    result
}

#[tauri::command]
pub async fn install_update(app: AppHandle, name: String) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Updates>();
        let _guard = state.operation.try_lock().map_err(|_| "busy")?;
        let mut restart = state.restart.try_lock().map_err(|_| "busy")?;
        if restart.is_some() {
            return Err("busy");
        }
        let (item, path) = state.installer(&name)?;
        let result = install::install(
            &item,
            &path,
            &app.config().identifier,
            &app.package_info().version,
        );
        if matches!(
            result,
            Err("integrity" | "missing" | "identity" | "expired")
        ) {
            *state.saved.lock().unwrap() = None;
        }
        *restart = Some(result?);
        drop(restart);
        app.exit(0);
        Ok(())
    })
    .await
    .map_err(|_| "install")?
}

#[tauri::command]
pub fn cancel_update_download(state: State<'_, Updates>) {
    if let Some(cancel) = state.download.lock().unwrap().as_ref() {
        let _ = cancel.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn release() -> Value {
        json!({
            "tag_name":"v0.10.0","draft":false,"prerelease":false,
            "html_url":"https://github.com/KMMoonlight/open-flow-bot/releases/tag/v0.10.0",
            "assets":(["universal","x64","aarch64"].map(|arch| json!({
                "state":"uploaded","name":format!("OpenFlow_0.10.0_{arch}.dmg"),
                "size":3,"digest":format!("sha256:{DIGEST}")
            })))
        })
    }

    fn select(body: &Value) -> Result<Option<Release>> {
        select_release(body, &Version::new(0, 9, 0), "aarch64")
    }

    #[tokio::test]
    #[ignore = "requires access to the public GitHub API"]
    async fn checks_live_github_release() {
        let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        let result = latest(&current).await;
        println!("{result:?}");
        assert!(matches!(
            result,
            Ok(_) | Err("unpublished" | "incompatible")
        ));
        if result == Err("unpublished") {
            let response = client(15, Policy::none())
                .unwrap()
                .get(LATEST_RELEASE_URL.trim_end_matches("/latest"))
                .query(&[("per_page", 1)])
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn resolves_release_links_after_a_repository_rename() {
        let current = Version::new(0, 9, 0);
        for name in ["open-flow-bot", "renamed"] {
            let mut body = release();
            let repository = format!("https://github.com/KMMoonlight/{name}");
            body["html_url"] = json!(format!("{repository}/releases/tag/v0.10.0"));
            let response = tauri::http::Response::new(body.to_string()).into();
            let item = read_latest(response, &current).await.unwrap().unwrap();
            assert_eq!(item.notes_url(), body["html_url"]);
            assert_eq!(
                item.download_url(),
                format!("{repository}/releases/download/v0.10.0/{}", item.name)
            );
        }
    }

    #[test]
    fn rejects_untrusted_release_links_and_mismatched_tags() {
        let mut body = release();
        for url in [
            "http://github.com/KMMoonlight/open-flow-bot/releases/tag/v0.10.0",
            "https://github.com.example/KMMoonlight/open-flow-bot/releases/tag/v0.10.0",
            "https://github.com/other/open-flow-bot/releases/tag/v0.10.0",
            "https://github.com/KMMoonlight/../other/releases/tag/v0.10.0",
            "https://github.com/KMMoonlight/%2e%2e/releases/tag/v0.10.0",
            "https://github.com/KMMoonlight/open-flow-bot/releases/tag/v1.0.0",
        ] {
            body["html_url"] = json!(url);
            assert_eq!(select(&body), Err("invalid"), "{url}");
        }
    }

    #[tokio::test]
    async fn distinguishes_unpublished_releases_from_redirects_and_outages() {
        for (status, issue) in [
            (404, "unpublished"),
            (301, "invalid"),
            (302, "invalid"),
            (403, "limited"),
            (429, "limited"),
            (503, "network"),
        ] {
            let response = tauri::http::Response::builder()
                .status(status)
                .body("")
                .unwrap()
                .into();
            assert_eq!(
                read_latest(response, &Version::new(0, 1, 1)).await,
                Err(issue)
            );
        }
    }

    #[test]
    fn matches_chip_before_universal_and_compares_semver() {
        let mut body = release();
        assert_eq!(
            select(&body).unwrap().unwrap().name,
            "OpenFlow_0.10.0_aarch64.dmg"
        );
        assert_eq!(
            select_release(&body, &Version::new(0, 9, 0), "x86_64")
                .unwrap()
                .unwrap()
                .name,
            "OpenFlow_0.10.0_x64.dmg"
        );
        body["tag_name"] = json!("0.10.0");
        body["html_url"] =
            json!("https://github.com/KMMoonlight/open-flow-bot/releases/tag/0.10.0");
        body["assets"][2]["name"] = json!("OpenFlow-0.10.0-macOS-arm64.dmg");
        assert_eq!(
            select(&body).unwrap().unwrap().name,
            "OpenFlow-0.10.0-macOS-arm64.dmg"
        );
        body["assets"][2]["name"] = json!("OpenFlow_0.10.1_aarch64.dmg");
        assert!(
            select(&body)
                .unwrap()
                .unwrap()
                .name
                .ends_with("universal.dmg")
        );
        body["assets"][0]["state"] = json!("new");
        assert_eq!(select(&body).unwrap_err(), "incompatible");
        for tag in ["v0.9.0", "0.8.10"] {
            body["tag_name"] = json!(tag);
            assert!(select(&body).unwrap().is_none());
        }
    }

    #[test]
    fn ignores_drafts_prereleases_and_invalid_assets() {
        for key in ["draft", "prerelease"] {
            let mut body = release();
            body[key] = json!(true);
            assert_eq!(select(&body).unwrap_err(), "unpublished");
        }
        for tag in ["v0.10.0-beta.1", "latest", "v1.2.3/../bad"] {
            let mut body = release();
            body["tag_name"] = json!(tag);
            assert_eq!(select(&body).unwrap_err(), "invalid");
        }
        for (key, value) in [
            ("size", json!(0)),
            ("size", json!(MAX_SIZE + 1)),
            ("digest", json!(null)),
            ("digest", json!("sha256:1234")),
        ] {
            let mut body = release();
            body["assets"][2][key] = value;
            assert_eq!(select(&body).unwrap_err(), "invalid");
        }
    }

    #[test]
    fn redirects_only_to_https_release_storage() {
        assert!(trusted_redirect(
            &Url::parse("https://release-assets.githubusercontent.com/blob?token=1").unwrap()
        ));
        for url in [
            "http://objects.githubusercontent.com/blob",
            "https://objects.githubusercontent.com.bad.example/",
            "https://example.org/",
            "https://user@objects.githubusercontent.com/",
            "https://objects.githubusercontent.com:9000/blob",
        ] {
            assert!(!trusted_redirect(&Url::parse(url).unwrap()));
        }
    }

    fn response(bytes: &'static str) -> Response {
        tauri::http::Response::new(bytes).into()
    }

    #[test]
    fn installer_requires_the_same_download_and_release_including_checksum() {
        let state = Updates::default();
        let mut item = select(&release()).unwrap().unwrap();
        let path = PathBuf::from("/tmp/update.dmg");
        *state.release.lock().unwrap() = Some(item.clone());
        assert_eq!(state.installer(&item.name), Err("expired"));
        *state.saved.lock().unwrap() = Some((item.clone(), path.clone()));
        assert_eq!(state.installer("../other.dmg"), Err("expired"));
        assert_eq!(state.installer(&item.name), Ok((item.clone(), path)));
        item.digest = "0".repeat(64);
        *state.release.lock().unwrap() = Some(item.clone());
        assert_eq!(state.installer(&item.name), Err("expired"));
    }

    #[tokio::test]
    async fn verifies_before_publishing_and_preserves_the_previous_file_on_failure() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("update.dmg");
        std::fs::write(&path, b"previous").unwrap();
        let item = select(&release()).unwrap().unwrap();
        for bytes in ["xyz", "ab", "abcd"] {
            assert_eq!(
                save_package(response(bytes), &item, &path, |_| {}).await,
                Err("integrity")
            );
            assert_eq!(std::fs::read(&path).unwrap(), b"previous");
            assert_eq!(temp.path().read_dir().unwrap().count(), 1);
        }
        let progress = std::cell::Cell::new(0);
        save_package(response("abc"), &item, &path, |value| progress.set(value))
            .await
            .unwrap();
        assert_eq!(progress.get(), 100);
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert!(xattr::get(&path, "com.apple.quarantine").unwrap().is_some());
    }
}
