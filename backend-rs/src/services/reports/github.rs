use super::*;
use reqwest::{Client, StatusCode, header};
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::time::Duration as StdDuration;

pub(super) fn repository(value: &str) -> ApiResult<String> {
    let value = value.trim();
    if value.split('/').count() != 2
        || value.split('/').any(|s| {
            s.is_empty()
                || s.len() > 100
                || matches!(s, "." | "..")
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err(bad("请填写 GitHub 仓库，如 team/project"));
    }
    Ok(value.to_ascii_lowercase())
}
fn unreachable() -> ApiError {
    ApiError::ServiceUnavailable("读取 GitHub 已中断，请稍后重试".into())
}
fn invalid() -> ApiError {
    ApiError::ServiceUnavailable("请核对 GitHub 的响应和读取范围".into())
}
pub(super) fn client() -> ApiResult<Client> {
    Client::builder()
        .no_proxy()
        .timeout(StdDuration::from_secs(15))
        .connect_timeout(StdDuration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("WencyBot-reports/1")
        .build()
        .map_err(|_| unreachable())
}
async fn get<T: DeserializeOwned>(http: &Client, path: &str, secret: &str) -> ApiResult<(T, bool)> {
    let root = fixture()
        .map(|host| format!("{host}/github"))
        .unwrap_or_else(|| "https://api.github.com".into());
    if fixture().is_some() != secret.starts_with("fixture-") {
        return Err(invalid());
    }
    let mut r = http
        .get(format!("{root}{path}"))
        .bearer_auth(secret)
        .header(header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .send()
        .await
        .map_err(|_| unreachable())?;
    let h = r.headers();
    match r.status() {
        StatusCode::OK => {}
        StatusCode::UNAUTHORIZED => {
            return Err(ApiError::Forbidden("GitHub 授权已过期，请重新授权".into()));
        }
        StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN
            if r.status() == StatusCode::TOO_MANY_REQUESTS
                || h.get("x-ratelimit-remaining").is_some_and(|v| v == "0")
                || h.contains_key("retry-after") =>
        {
            let wait = h
                .get("retry-after")
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                .map(|n| format!("{n} 秒后"))
                .or_else(|| {
                    h.get("x-ratelimit-reset")
                        .and_then(|v| {
                            DateTime::<Utc>::from_timestamp(v.to_str().ok()?.parse().ok()?, 0)
                        })
                        .map(|v| format!("{} 后", v.format("%Y-%m-%d %H:%M UTC")))
                })
                .unwrap_or("稍后".into());
            return Err(ApiError::TooManyRequests(format!(
                "GitHub 已限流，请在 {wait}重试"
            )));
        }
        StatusCode::NOT_FOUND | StatusCode::FORBIDDEN => {
            return Err(ApiError::Forbidden(
                "请核对仓库名称、Pull requests 读取权限和组织授权".into(),
            ));
        }
        _ => return Err(unreachable()),
    }
    let more = h
        .get_all(header::LINK)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| v.contains("rel=\"next\""));
    let mut bytes = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| unreachable())? {
        if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(invalid());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((serde_json::from_slice(&bytes).map_err(|_| invalid())?, more))
}
#[derive(Deserialize)]
struct Account {
    login: String,
}
#[derive(Deserialize)]
struct Item {
    number: i64,
    title: String,
    merged_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
}
fn path(repo: &str, page: usize, count: usize) -> String {
    format!(
        "/repos/{repo}/pulls?state=closed&sort=updated&direction=desc&per_page={count}&page={page}"
    )
}
pub async fn test(repo: &str, secret: &str) -> ApiResult<String> {
    if secret.is_empty() || secret.len() > 1024 || !secret.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(bad("请填写 GitHub 细粒度访问令牌"));
    }
    let http = client()?;
    let (account, _) = get::<Account>(&http, "/user", secret).await?;
    if account.login.is_empty() || account.login.len() > 100 {
        return Err(invalid());
    }
    let _ = get::<Vec<Item>>(&http, &path(repo, 1, 1), secret).await?;
    Ok(account.login)
}
pub async fn collect(
    ctx: &Context,
    u: &str,
    source: &ReportLink,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> ApiResult<Vec<PullSource>> {
    let secret = ctx.token(u, source).await?;
    let client = client()?;
    let repo = repository(&source.scope)?;
    let mut unique = BTreeMap::new();
    for page in 1..=25 {
        let mut conn = ctx.db.acquire().await?;
        let now = link(&mut conn, u, &source.id, "github").await?;
        if now.revision != source.revision {
            return Err(store::changed());
        }
        drop(conn);
        let (items, more) = get::<Vec<Item>>(&client, &path(&repo, page, 100), &secret).await?;
        if items.len() > 100 || items.is_empty() && more {
            return Err(invalid());
        }
        let exhausted = items.last().is_some_and(|pr| pr.updated_at < start);
        for pr in items {
            let Some(merged) = pr.merged_at.filter(|m| *m >= start && *m < end) else {
                continue;
            };
            if pr.number <= 0 || pr.title.len() > 4096 || merged > pr.updated_at {
                return Err(invalid());
            }
            let title = pr.title.split_whitespace().collect::<Vec<_>>().join(" ");
            unique.entry(pr.number).or_insert(PullSource {
                number: pr.number,
                title,
                url: format!("https://github.com/{repo}/pull/{}", pr.number),
                merged_at: iso(merged),
            });
            if unique.len() > 300 {
                return Err(bad("本期超过 300 条，请缩小报告范围"));
            }
        }
        if !more || exhausted {
            let mut result: Vec<_> = unique.into_values().collect();
            result.sort_by(|a, b| a.merged_at.cmp(&b.merged_at).then(a.number.cmp(&b.number)));
            return Ok(result);
        }
    }
    Err(bad("翻页已达本次读取上限，请缩小报告范围"))
}
