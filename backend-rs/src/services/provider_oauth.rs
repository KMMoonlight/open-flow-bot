use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use crate::agent::providers::ProviderRouter;
use crate::config::Config;
use crate::db::now_iso;
use crate::services::secrets::SecretStore;

/// OAuth tokens are server-wide infrastructure credentials, not per-user
/// secrets. Store them under a reserved scope so they never show up in a
/// user's vault listing.
pub const SERVER_SCOPE: &str = "server";
const PROVIDER_NAME_MAX: usize = 64;
const HEADER_LIMIT: usize = 20;
const EXPIRY_MARGIN_SECONDS: i64 = 120;

#[derive(Clone, Debug, FromRow)]
pub struct OAuthProfile {
    pub provider: String,
    pub api_mode: String,
    pub base_url: String,
    pub model: Option<String>,
    pub token_url: String,
    pub client_id: String,
    pub scope: Option<String>,
    pub token_style: String,
    pub extra_headers_json: Option<String>,
    pub account_header: Option<String>,
    pub account_id: Option<String>,
    pub access_secret: String,
    pub refresh_secret: Option<String>,
    pub expires_at: Option<String>,
    pub enabled: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl OAuthProfile {
    pub fn extra_headers(&self) -> Result<Vec<(String, String)>, String> {
        let mut headers = match self.extra_headers_json.as_deref() {
            Some(raw) if !raw.trim().is_empty() => {
                let value: Value =
                    serde_json::from_str(raw).map_err(|_| "invalid extra_headers".to_string())?;
                let mut headers = vec![];
                for item in value
                    .as_array()
                    .ok_or_else(|| "invalid extra_headers".to_string())?
                {
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "invalid extra_headers".to_string())?;
                    let value = item
                        .get("value")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "invalid extra_headers".to_string())?;
                    headers.push((name.to_string(), value.to_string()));
                }
                headers
            }
            _ => vec![],
        };
        if let (Some(name), Some(value)) = (&self.account_header, &self.account_id) {
            if !name.trim().is_empty() && !value.trim().is_empty() {
                headers.push((name.clone(), value.clone()));
            }
        }
        Ok(headers)
    }

    pub fn api_mode(&self) -> &str {
        &self.api_mode
    }
}

#[derive(Clone, Debug)]
pub struct ProfileInput {
    pub provider: String,
    pub api_mode: String,
    pub base_url: String,
    pub model: Option<String>,
    pub token_url: String,
    pub client_id: String,
    pub scope: Option<String>,
    pub token_style: String,
    pub extra_headers: Vec<(String, String)>,
    pub account_header: Option<String>,
    pub account_id: Option<String>,
    /// Empty/None preserves the stored access token on update.
    pub access_token: Option<String>,
    /// `None` preserves the stored refresh token, `Some("")` clears it.
    pub refresh_token: Option<String>,
    /// `None` preserves the stored expiry unless a new access token was given.
    pub expires_at: Option<String>,
    pub enabled: Option<bool>,
}

impl ProfileInput {
    pub fn new(provider: &str) -> Self {
        Self {
            provider: provider.to_string(),
            api_mode: "chat".into(),
            base_url: String::new(),
            model: None,
            token_url: String::new(),
            client_id: String::new(),
            scope: None,
            token_style: "form".into(),
            extra_headers: vec![],
            account_header: None,
            account_id: None,
            access_token: None,
            refresh_token: None,
            expires_at: None,
            enabled: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub name: &'static str,
    pub provider: &'static str,
    pub api_mode: &'static str,
    pub base_url: &'static str,
    pub token_url: &'static str,
    pub authorize_url: &'static str,
    pub client_id: &'static str,
    pub scope: &'static str,
    pub token_style: &'static str,
    pub model: &'static str,
    pub redirect_uri: &'static str,
    pub extra_headers: &'static [(&'static str, &'static str)],
    pub account_header: Option<&'static str>,
}

/// Built-in subscription presets. Client ids are the public OAuth clients
/// shipped by the first-party CLI tools.
pub fn preset(name: &str) -> Option<Preset> {
    match name.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "claude" | "claude-max" => Some(Preset {
            name: "anthropic",
            provider: "anthropic_oauth",
            api_mode: "anthropic",
            base_url: "https://api.anthropic.com/v1",
            token_url: "https://console.anthropic.com/v1/oauth/token",
            authorize_url: "https://claude.ai/oauth/authorize",
            client_id: "9d1c250a-e61b-44d9-88ed-5944d1962f5e",
            scope: "org:create_api_key user:profile user:inference",
            token_style: "json",
            model: "claude-sonnet-5-5",
            redirect_uri: "https://console.anthropic.com/oauth/code/callback",
            extra_headers: &[("anthropic-beta", "oauth-2025-04-20")],
            account_header: None,
        }),
        "openai" | "codex" | "openai-codex" | "chatgpt" => Some(Preset {
            name: "openai-codex",
            provider: "openai_codex",
            api_mode: "responses",
            base_url: "https://chatgpt.com/backend-api/codex",
            token_url: "https://auth.openai.com/oauth/token",
            authorize_url: "https://auth.openai.com/oauth/authorize",
            client_id: "app_EMoamEEZ73f0CkXaXp7hrann",
            scope: "openid profile email offline_access",
            token_style: "form",
            model: "gpt-5-codex",
            redirect_uri: "http://localhost:1455/auth/callback",
            extra_headers: &[
                ("OpenAI-Beta", "responses=experimental"),
                ("originator", "wency"),
            ],
            account_header: Some("chatgpt-account-id"),
        }),
        _ => None,
    }
}

pub fn preset_names() -> Vec<&'static str> {
    vec!["anthropic", "openai-codex"]
}

pub fn access_secret_name(provider: &str) -> String {
    format!("provider_oauth:{provider}:access")
}

pub fn refresh_secret_name(provider: &str) -> String {
    format!("provider_oauth:{provider}:refresh")
}

pub async fn list_profiles(db: &SqlitePool) -> Result<Vec<OAuthProfile>, String> {
    sqlx::query_as(&format!(
        "SELECT {} FROM provider_oauth ORDER BY provider ASC",
        crate::db::models::PROVIDER_OAUTH_COLUMNS
    ))
    .fetch_all(db)
    .await
    .map_err(|error| error.to_string())
}

pub async fn get_profile(db: &SqlitePool, provider: &str) -> Result<Option<OAuthProfile>, String> {
    sqlx::query_as(&format!(
        "SELECT {} FROM provider_oauth WHERE provider = ?",
        crate::db::models::PROVIDER_OAUTH_COLUMNS
    ))
    .bind(provider)
    .fetch_optional(db)
    .await
    .map_err(|error| error.to_string())
}

fn valid_provider_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= PROVIDER_NAME_MAX
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
        && value != "."
        && value != ".."
}

fn reserved_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization"
            | "x-api-key"
            | "host"
            | "content-length"
            | "content-type"
            | "transfer-encoding"
            | "connection"
    )
}

pub fn validate_headers(headers: &[(String, String)]) -> Result<(), String> {
    if headers.len() > HEADER_LIMIT {
        return Err(format!("at most {HEADER_LIMIT} extra headers are allowed"));
    }
    for (name, value) in headers {
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
        {
            return Err(format!("invalid header name: {name:?}"));
        }
        if reserved_header(name) {
            return Err(format!(
                "header {name} is managed by the provider and cannot be overridden"
            ));
        }
        if value.len() > 4096 || value.contains('\r') || value.contains('\n') {
            return Err(format!("invalid value for header {name}"));
        }
    }
    Ok(())
}

async fn validate_url(config: &Config, raw: &str, label: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(format!("{label} is required"));
    }
    let url = reqwest::Url::parse(raw).map_err(|_| format!("{label} is not a valid URL"))?;
    if url.fragment().is_some() {
        return Err(format!("{label} must not contain a fragment"));
    }
    if url.username() != "" || url.password().is_some() {
        return Err(format!("{label} must not contain credentials"));
    }
    crate::agent::tools::ensure_public_url(&url, config.allow_private_urls, &config.web_blocklist)
        .await
        .map_err(|error| format!("{label}: {error}"))?;
    Ok(raw.trim_end_matches('/').to_string())
}

async fn validate_input(config: &Config, input: &ProfileInput) -> Result<ProfileInput, String> {
    let mut input = input.clone();
    input.provider = input.provider.trim().to_string();
    if !valid_provider_name(&input.provider) {
        return Err("provider must be 1-64 characters of letters, digits, '.', '_' or '-'".into());
    }
    if !matches!(input.api_mode.as_str(), "chat" | "responses" | "anthropic") {
        return Err("api mode must be chat, responses or anthropic".into());
    }
    if !matches!(input.token_style.as_str(), "form" | "json") {
        return Err("token style must be form or json".into());
    }
    input.base_url = validate_url(config, &input.base_url, "base URL").await?;
    input.token_url = validate_url(config, &input.token_url, "token URL").await?;
    validate_headers(&input.extra_headers)?;
    if let Some(header) = &input.account_header {
        if header.trim().is_empty() {
            return Err("account header must not be empty".into());
        }
        if reserved_header(header) {
            return Err(format!("header {header} is managed by the provider"));
        }
    }
    if let Some(expires_at) = &input.expires_at {
        DateTime::parse_from_rfc3339(expires_at)
            .map_err(|_| "expires_at must be an RFC3339 timestamp".to_string())?;
    }
    if let Some(model) = &input.model {
        if model.trim().is_empty() || model.len() > 200 {
            return Err("invalid model".into());
        }
    }
    Ok(input)
}

fn headers_json(headers: &[(String, String)]) -> String {
    Value::Array(
        headers
            .iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect(),
    )
    .to_string()
}

pub async fn upsert_profile(
    db: &SqlitePool,
    config: &Config,
    secrets: &SecretStore,
    input: ProfileInput,
) -> Result<OAuthProfile, String> {
    let input = validate_input(config, &input).await?;
    let existing = get_profile(db, &input.provider).await?;
    let now = now_iso();
    let access_name = access_secret_name(&input.provider);

    let new_access = input
        .access_token
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(token) = &new_access {
        secrets.put(SERVER_SCOPE, &access_name, token).await?;
    } else if secrets.get(SERVER_SCOPE, &access_name).await?.is_none() {
        return Err("access_token is required".into());
    }

    let refresh_name = refresh_secret_name(&input.provider);
    let refresh_secret = match input.refresh_token.as_deref() {
        Some("") => {
            secrets.delete(SERVER_SCOPE, &refresh_name).await?;
            None
        }
        Some(token) => {
            secrets
                .put(SERVER_SCOPE, &refresh_name, token.trim())
                .await?;
            Some(refresh_name)
        }
        None => existing.as_ref().and_then(|row| row.refresh_secret.clone()),
    };

    // A new access token without a stated expiry replaces the old expiry:
    // keeping it could immediately force a refresh with an unrelated token.
    let expires_at = if new_access.is_some() {
        input.expires_at.clone()
    } else {
        input
            .expires_at
            .clone()
            .or_else(|| existing.as_ref().and_then(|row| row.expires_at.clone()))
    };
    let enabled = input.enabled.unwrap_or_else(|| {
        existing
            .as_ref()
            .map(|row| row.enabled != 0)
            .unwrap_or(true)
    });
    let created_at = existing
        .as_ref()
        .map(|row| row.created_at.clone())
        .unwrap_or_else(|| now.clone());

    sqlx::query(
        "INSERT INTO provider_oauth(provider, api_mode, base_url, model, token_url, client_id, scope, token_style, extra_headers_json, account_header, account_id, access_secret, refresh_secret, expires_at, enabled, created_at, updated_at) VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(provider) DO UPDATE SET api_mode = excluded.api_mode, base_url = excluded.base_url, model = excluded.model, token_url = excluded.token_url, client_id = excluded.client_id, scope = excluded.scope, token_style = excluded.token_style, extra_headers_json = excluded.extra_headers_json, account_header = excluded.account_header, account_id = excluded.account_id, access_secret = excluded.access_secret, refresh_secret = excluded.refresh_secret, expires_at = excluded.expires_at, enabled = excluded.enabled, updated_at = excluded.updated_at",
    )
    .bind(&input.provider)
    .bind(&input.api_mode)
    .bind(&input.base_url)
    .bind(input.model.as_deref())
    .bind(&input.token_url)
    .bind(&input.client_id)
    .bind(input.scope.as_deref())
    .bind(&input.token_style)
    .bind(headers_json(&input.extra_headers))
    .bind(input.account_header.as_deref())
    .bind(input.account_id.as_deref())
    .bind(&access_name)
    .bind(refresh_secret.as_deref())
    .bind(expires_at.as_deref())
    .bind(if enabled { 1i64 } else { 0i64 })
    .bind(&created_at)
    .bind(&now)
    .execute(db)
    .await
    .map_err(|error| error.to_string())?;

    get_profile(db, &input.provider)
        .await?
        .ok_or_else(|| "profile was not saved".to_string())
}

pub async fn delete_profile(
    db: &SqlitePool,
    secrets: &SecretStore,
    provider: &str,
) -> Result<bool, String> {
    let removed = sqlx::query("DELETE FROM provider_oauth WHERE provider = ?")
        .bind(provider)
        .execute(db)
        .await
        .map_err(|error| error.to_string())?;
    secrets
        .delete(SERVER_SCOPE, &access_secret_name(provider))
        .await?;
    secrets
        .delete(SERVER_SCOPE, &refresh_secret_name(provider))
        .await?;
    Ok(removed.rows_affected() > 0)
}

fn token_is_fresh(expires_at: Option<&str>) -> bool {
    let Some(expires_at) = expires_at else {
        // No expiry information: treat the token as usable and rely on the
        // provider's 401 response to trigger a refresh.
        return true;
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(expires_at) else {
        return false;
    };
    parsed.with_timezone(&Utc) > Utc::now() + chrono::Duration::seconds(EXPIRY_MARGIN_SECONDS)
}

fn string_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn expiry_from_response(value: &Value) -> Option<String> {
    if let Some(expires_in) = value.get("expires_in").and_then(Value::as_i64) {
        let seconds = expires_in.clamp(60, 365 * 24 * 3600);
        return Some(
            (Utc::now() + chrono::Duration::seconds(seconds))
                .to_rfc3339_opts(SecondsFormat::Secs, true),
        );
    }
    let absolute = value
        .get("expires_at")
        .or_else(|| value.get("expiresAt"))
        .and_then(Value::as_i64)?;
    let seconds = if absolute > 10_000_000_000 {
        absolute / 1000
    } else {
        absolute
    };
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Secs, true))
}

#[derive(Clone)]
struct TokenRequest<'a> {
    grant_type: &'a str,
    code: Option<&'a str>,
    refresh_token: Option<&'a str>,
    redirect_uri: Option<&'a str>,
    client_id: &'a str,
    code_verifier: Option<&'a str>,
    state: Option<&'a str>,
    scope: Option<&'a str>,
}

async fn request_token(
    client: &reqwest::Client,
    profile: &OAuthProfile,
    request: &TokenRequest<'_>,
) -> Result<Value, String> {
    let mut fields: Vec<(&str, String)> = vec![("grant_type", request.grant_type.to_string())];
    if let Some(value) = request.code {
        fields.push(("code", value.to_string()));
    }
    if let Some(value) = request.refresh_token {
        fields.push(("refresh_token", value.to_string()));
    }
    if let Some(value) = request.redirect_uri {
        fields.push(("redirect_uri", value.to_string()));
    }
    if !request.client_id.is_empty() {
        fields.push(("client_id", request.client_id.to_string()));
    }
    if let Some(value) = request.code_verifier {
        fields.push(("code_verifier", value.to_string()));
    }
    if let Some(value) = request.state {
        fields.push(("state", value.to_string()));
    }
    if let Some(value) = request.scope.filter(|value| !value.trim().is_empty()) {
        fields.push(("scope", value.to_string()));
    }

    let builder = client
        .post(&profile.token_url)
        .header("accept", "application/json");
    let builder = if profile.token_style == "json" {
        let object = fields
            .iter()
            .map(|(name, value)| (name.to_string(), Value::String(value.clone())))
            .collect::<serde_json::Map<String, Value>>();
        builder.json(&Value::Object(object))
    } else {
        builder.form(&fields)
    };
    let response = builder.send().await.map_err(|error| {
        // reqwest's Display does not include request headers or bodies.
        format!("token endpoint request failed: {error}")
    })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let value: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if !status.is_success() {
        let detail = string_field(&value, "error_description")
            .or_else(|| string_field(&value, "error"))
            .unwrap_or_else(|| body.chars().take(300).collect());
        return Err(format!("token endpoint returned {status}: {detail}"));
    }
    if !value.is_object() {
        return Err("token endpoint returned a non-JSON response".into());
    }
    if string_field(&value, "access_token").is_none() {
        return Err("token endpoint response has no access_token".into());
    }
    Ok(value)
}

async fn persist_refreshed_token(
    db: &SqlitePool,
    secrets: &SecretStore,
    profile: &OAuthProfile,
    token: &Value,
) -> Result<String, String> {
    let access = string_field(token, "access_token")
        .ok_or_else(|| "token endpoint response has no access_token".to_string())?;
    secrets
        .put(SERVER_SCOPE, &profile.access_secret, &access)
        .await?;
    let refresh_name = profile
        .refresh_secret
        .clone()
        .unwrap_or_else(|| refresh_secret_name(&profile.provider));
    if let Some(refresh) = string_field(token, "refresh_token") {
        // Providers rotate refresh tokens: persist the new value immediately or
        // the next refresh will be rejected.
        secrets.put(SERVER_SCOPE, &refresh_name, &refresh).await?;
    }
    let expires_at = expiry_from_response(token);
    sqlx::query(
        "UPDATE provider_oauth SET refresh_secret = ?, expires_at = ?, updated_at = ? WHERE provider = ?",
    )
    .bind(&refresh_name)
    .bind(expires_at.as_deref())
    .bind(now_iso())
    .bind(&profile.provider)
    .execute(db)
    .await
    .map_err(|error| error.to_string())?;
    Ok(access)
}

async fn refresh_access_token(
    db: &SqlitePool,
    secrets: &SecretStore,
    profile: &OAuthProfile,
) -> Result<String, String> {
    let refresh_name = profile
        .refresh_secret
        .as_deref()
        .ok_or_else(|| "OAuth token expired and no refresh token is stored".to_string())?;
    let refresh = secrets
        .get(SERVER_SCOPE, refresh_name)
        .await?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "stored refresh token is missing".to_string())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let token = request_token(
        &client,
        profile,
        &TokenRequest {
            grant_type: "refresh_token",
            code: None,
            refresh_token: Some(&refresh),
            redirect_uri: None,
            client_id: &profile.client_id,
            code_verifier: None,
            state: None,
            scope: profile.scope.as_deref(),
        },
    )
    .await?;
    persist_refreshed_token(db, secrets, profile, &token).await
}

/// Return a usable access token, refreshing it first when it is expired or
/// when `force` is set after the provider rejected the current token.
pub async fn ensure_token(
    db: &SqlitePool,
    secrets: &SecretStore,
    provider: &str,
    force: bool,
) -> Result<String, String> {
    let profile = get_profile(db, provider)
        .await?
        .ok_or_else(|| format!("OAuth provider '{provider}' is not configured"))?;
    if profile.enabled == 0 {
        return Err(format!("OAuth provider '{provider}' is disabled"));
    }
    if !force && token_is_fresh(profile.expires_at.as_deref()) {
        if let Some(access) = secrets.get(SERVER_SCOPE, &profile.access_secret).await? {
            if !access.is_empty() {
                return Ok(access);
            }
        }
        return Err(format!(
            "OAuth access token for '{provider}' is missing from the secret vault"
        ));
    }
    refresh_access_token(db, secrets, &profile).await
}

/// Force a refresh; used by `admin oauth refresh`.
pub async fn refresh_profile(
    db: &SqlitePool,
    secrets: &SecretStore,
    provider: &str,
) -> Result<String, String> {
    let profile = get_profile(db, provider)
        .await?
        .ok_or_else(|| format!("OAuth provider '{provider}' is not configured"))?;
    refresh_access_token(db, secrets, &profile).await
}

fn jwt_payload(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| URL_SAFE_NO_PAD.decode(format!("{payload}==")))
        .or_else(|_| STANDARD_NO_PAD.decode(payload))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Exchange an authorization code for tokens during `admin oauth login`.
/// The returned JSON is the raw token endpoint response.
pub async fn exchange_authorization_code(
    preset: &Preset,
    code: &str,
    code_verifier: &str,
    state: Option<&str>,
) -> Result<Value, String> {
    let profile = OAuthProfile {
        provider: preset.provider.to_string(),
        api_mode: preset.api_mode.to_string(),
        base_url: preset.base_url.to_string(),
        model: Some(preset.model.to_string()),
        token_url: preset.token_url.to_string(),
        client_id: preset.client_id.to_string(),
        scope: Some(preset.scope.to_string()),
        token_style: preset.token_style.to_string(),
        extra_headers_json: None,
        account_header: preset.account_header.map(str::to_string),
        account_id: None,
        access_secret: String::new(),
        refresh_secret: None,
        expires_at: None,
        enabled: 1,
        created_at: String::new(),
        updated_at: String::new(),
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    request_token(
        &client,
        &profile,
        &TokenRequest {
            grant_type: "authorization_code",
            code: Some(code),
            refresh_token: None,
            redirect_uri: Some(preset.redirect_uri),
            client_id: preset.client_id,
            code_verifier: Some(code_verifier),
            state,
            scope: Some(preset.scope),
        },
    )
    .await
}

/// Expiry embedded in a JWT access token, used when importing credentials
/// that do not record an explicit lifetime.
pub fn expiry_from_token(token: &str) -> Option<String> {
    let value = jwt_payload(token)?;
    let exp = value.get("exp").and_then(Value::as_i64)?;
    DateTime::<Utc>::from_timestamp(exp, 0)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Decode the ChatGPT account id embedded in an id/access token. The Codex
/// backend requires it in `chatgpt-account-id`.
pub fn account_id_from_token(token: &str) -> Option<String> {
    let value = jwt_payload(token)?;
    let object = value.as_object()?;
    object
        .get("https://api.openai.com/auth.chatgpt_account_id")
        .or_else(|| object.get("chatgpt_account_id"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            object
                .get("https://api.openai.com/auth")
                .and_then(Value::as_object)
                .and_then(|auth| auth.get("chatgpt_account_id"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
}

/// Register every enabled profile with the provider router. Invalid profiles
/// are skipped with a warning so one broken row cannot prevent startup.
pub async fn register_providers(
    router: &ProviderRouter,
    db: &SqlitePool,
    config: &Arc<Config>,
    secrets: &SecretStore,
) -> usize {
    let profiles = match list_profiles(db).await {
        Ok(profiles) => profiles,
        Err(error) => {
            tracing::warn!(error = %error, "failed to load OAuth provider profiles");
            return 0;
        }
    };
    if !profiles.is_empty() && !secrets.enabled() {
        tracing::warn!(
            profiles = profiles.len(),
            "OAuth provider profiles are configured but SECRETS_KEY is missing; skipping registration"
        );
        return 0;
    }
    let mut registered = 0;
    for profile in profiles.into_iter().filter(|profile| profile.enabled != 0) {
        if let Err(error) = profile.extra_headers() {
            tracing::warn!(
                provider = %profile.provider,
                error = %error,
                "skipping OAuth provider with invalid headers"
            );
            continue;
        }
        if !matches!(
            profile.api_mode.as_str(),
            "chat" | "responses" | "anthropic"
        ) {
            tracing::warn!(
                provider = %profile.provider,
                mode = %profile.api_mode,
                "skipping OAuth provider with unknown api mode"
            );
            continue;
        }
        let name = profile.provider.clone();
        let model = profile.model.clone();
        let provider = Arc::new(crate::agent::oauth_provider::OAuthProvider::new(
            profile,
            config.clone(),
            db.clone(),
            secrets.clone(),
        ));
        router.register(&name, provider, model);
        registered += 1;
    }
    registered
}
