//! Browser login credentials stored in the encrypted secret vault.
//!
//! Credentials never enter the model conversation: users save them through
//! `PUT /v1/browser/credentials`, the `browser` tool can only list site
//! metadata, fill a form, or delete an entry. The password is decrypted inside
//! the backend and passed to the browser sidecar only for the duration of one
//! fill action.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::services::secrets::SecretStore;

pub const SECRET_PREFIX: &str = "browser_credential.";
const MAX_SITE_CHARS: usize = 253;
const MAX_USERNAME_CHARS: usize = 320;
const MAX_PASSWORD_CHARS: usize = 1_024;
const MAX_SELECTOR_CHARS: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BrowserCredential {
    pub site: String,
    pub username: String,
    pub password: String,
    /// Origin components remembered at save time. Older entries omit them and
    /// are still accepted, but new fills are restricted to the same scheme and
    /// port as the URL the user saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username_selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_selector: Option<String>,
}

/// Normalize a URL or bare host into the vault key. Ports and paths are
/// ignored so the same login works on every page of a site.
pub fn normalize_site(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("site is required".into());
    }
    let parsed = if raw.contains("://") {
        reqwest::Url::parse(raw).map_err(|_| "site must be a URL or hostname".to_string())?
    } else {
        reqwest::Url::parse(&format!("https://{raw}"))
            .map_err(|_| "site must be a URL or hostname".to_string())?
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("site must use http or https".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("site must not contain credentials".into());
    }
    let host = parsed
        .host_str()
        .ok_or("site must include a hostname")?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() || host.chars().count() > MAX_SITE_CHARS {
        return Err("invalid site hostname".into());
    }
    if host.starts_with('[') || host.contains(':') {
        return Err("IPv6 sites are not supported for browser credentials".into());
    }
    Ok(host)
}

fn secret_name(host: &str) -> String {
    let name = format!("{SECRET_PREFIX}{host}");
    if name.len() <= 64 {
        return name;
    }
    let digest = format!("{:x}", Sha256::digest(host.as_bytes()));
    format!("{SECRET_PREFIX}{}", &digest[..32])
}

fn validate_selector(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > MAX_SELECTOR_CHARS || value.contains(['\n', '\r']) {
        return Err("selector is invalid".into());
    }
    Ok(Some(value.to_string()))
}

fn validate(credential: &BrowserCredential) -> Result<BrowserCredential, String> {
    let site = normalize_site(&credential.site)?;
    // Keep the exact scheme and port from the saved URL so a later fill can
    // reject a downgrade to http or a different application on the same host.
    let raw_site = credential.site.trim();
    let origin = if raw_site.contains("://") {
        reqwest::Url::parse(raw_site)
    } else {
        reqwest::Url::parse(&format!("https://{raw_site}"))
    }
    .map_err(|_| "site must be a URL or hostname".to_string())?;
    let scheme = Some(origin.scheme().to_string());
    let port = origin.port_or_known_default();
    let username = credential.username.trim();
    if username.chars().count() > MAX_USERNAME_CHARS {
        return Err("username is too long".into());
    }
    if credential.password.is_empty() || credential.password.chars().count() > MAX_PASSWORD_CHARS {
        return Err(format!(
            "password must be 1-{MAX_PASSWORD_CHARS} characters"
        ));
    }
    if credential.password.contains(['\n', '\r']) {
        return Err("password must not contain newlines".into());
    }
    Ok(BrowserCredential {
        site,
        username: username.to_string(),
        password: credential.password.clone(),
        scheme,
        port,
        username_selector: validate_selector(credential.username_selector.as_deref())?,
        password_selector: validate_selector(credential.password_selector.as_deref())?,
    })
}

/// 浏览器凭据的对外形状。
///
/// **`password` 永不出现**——它是写进密钥库的，读出来只用于自动填充。
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct BrowserCredentialView {
    pub site: String,
    pub username: String,
    /// 保存时记住的 origin 组件；老条目可能没有。
    pub scheme: Option<String>,
    pub port: Option<u16>,
    pub username_selector: Option<String>,
    pub password_selector: Option<String>,
    /// `list` 才有；`save` 的回执里没有这一项。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl BrowserCredentialView {
    fn from_credential(credential: &BrowserCredential) -> Self {
        Self {
            site: credential.site.clone(),
            username: credential.username.clone(),
            scheme: credential.scheme.clone(),
            port: credential.port,
            username_selector: credential.username_selector.clone(),
            password_selector: credential.password_selector.clone(),
            updated_at: None,
        }
    }
}

pub async fn save(
    secrets: &SecretStore,
    user_id: &str,
    credential: BrowserCredential,
) -> Result<BrowserCredentialView, String> {
    let credential = validate(&credential)?;
    let encoded = serde_json::to_string(&credential).map_err(|error| error.to_string())?;
    let name = secret_name(&credential.site);
    secrets.put(user_id, &name, &encoded).await?;
    Ok(BrowserCredentialView::from_credential(&credential))
}

pub async fn get(
    secrets: &SecretStore,
    user_id: &str,
    site: &str,
) -> Result<Option<BrowserCredential>, String> {
    let site = normalize_site(site)?;
    let Some(raw) = secrets.get(user_id, &secret_name(&site)).await? else {
        return Ok(None);
    };
    let credential: BrowserCredential = serde_json::from_str(&raw)
        .map_err(|_| "stored browser credential is invalid".to_string())?;
    Ok(Some(credential))
}

pub async fn list(
    secrets: &SecretStore,
    user_id: &str,
) -> Result<Vec<BrowserCredentialView>, String> {
    let entries = secrets.list(user_id).await?;
    let mut output = vec![];
    for entry in entries {
        let name = entry.name.as_str();
        if !name.starts_with(SECRET_PREFIX) {
            continue;
        }
        let Ok(Some(raw)) = secrets.get(user_id, name).await else {
            continue;
        };
        let Ok(credential) = serde_json::from_str::<BrowserCredential>(&raw) else {
            continue;
        };
        let mut view = BrowserCredentialView::from_credential(&credential);
        view.updated_at = Some(entry.updated_at.clone());
        output.push(view);
    }
    output.sort_by(|left, right| left.site.cmp(&right.site));
    Ok(output)
}

pub async fn delete(secrets: &SecretStore, user_id: &str, site: &str) -> Result<bool, String> {
    let site = normalize_site(site)?;
    secrets.delete(user_id, &secret_name(&site)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_sites_and_rejects_tricky_urls() {
        assert_eq!(
            normalize_site("https://Example.COM/login?x=1").unwrap(),
            "example.com"
        );
        assert_eq!(normalize_site("example.com:8443").unwrap(), "example.com");
        assert!(normalize_site("file:///tmp/x").is_err());
        assert!(normalize_site("https://user:pass@example.com").is_err());
        assert!(normalize_site("https://[::1]/").is_err());
    }

    #[test]
    fn validates_credentials_and_selectors() {
        let valid = BrowserCredential {
            site: "Example.com".into(),
            username: " alice ".into(),
            password: "hunter2".into(),
            scheme: None,
            port: None,
            username_selector: Some("#user".into()),
            password_selector: None,
        };
        let checked = validate(&valid).unwrap();
        assert_eq!(checked.site, "example.com");
        assert_eq!(checked.username, "alice");
        assert_eq!(checked.scheme.as_deref(), Some("https"));
        assert_eq!(checked.port, Some(443));

        let mut custom_port = valid.clone();
        custom_port.site = "http://example.com:8080/login".into();
        let checked = validate(&custom_port).unwrap();
        assert_eq!(checked.scheme.as_deref(), Some("http"));
        assert_eq!(checked.port, Some(8080));

        let mut invalid = valid.clone();
        invalid.password = "a\nb".into();
        assert!(validate(&invalid).is_err());
        let mut invalid = valid.clone();
        invalid.username_selector = Some("a\nb".into());
        assert!(validate(&invalid).is_err());
    }

    #[test]
    fn long_hosts_get_a_hashed_secret_name() {
        let host = format!("{}.example.com", "a".repeat(200));
        assert!(secret_name(&host).len() <= 64);
        assert!(secret_name(&host).starts_with(SECRET_PREFIX));
    }
}
