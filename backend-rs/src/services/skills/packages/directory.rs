use super::*;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

pub(super) const PREFIX: &str = "https://skills.sh/";
const MAX_RESPONSE: usize = 512 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(300);
static LEADERS: tokio::sync::Mutex<Option<(Instant, DirectoryPage)>> =
    tokio::sync::Mutex::const_new(None);

#[derive(Clone, Serialize, TS)]
pub struct DirectorySkill {
    pub name: String,
    pub source: String,
    pub installs: u64,
}

#[derive(Clone, Serialize, TS)]
pub struct DirectoryPage {
    pub skills: Vec<DirectorySkill>,
    pub has_more: bool,
}

#[derive(Deserialize)]
struct Response {
    skills: Vec<serde_json::Value>,
    #[serde(rename = "hasMore", default)]
    has_more: bool,
}

#[derive(Deserialize)]
struct Entry {
    source: String,
    #[serde(rename = "skillId")]
    name: String,
    installs: u64,
}

pub(super) fn repository(source: &str) -> ApiResult<(&str, &str)> {
    let (repo, name) = source
        .strip_prefix(PREFIX)
        .and_then(|s| s.rsplit_once('/'))
        .ok_or("请粘贴 skills.sh 的技能详情链接")?;
    if !valid_name(name) || repo.matches('/').count() != 1 || repo.ends_with(".git") {
        return Err("请检查 skills.sh 的仓库和技能名".into());
    }
    source::github(&format!("https://github.com/{repo}"))?;
    Ok((repo, name))
}

fn parse(body: &[u8], browse: bool) -> ApiResult<DirectoryPage> {
    let response: Response = serde_json::from_slice(body)
        .map_err(|_| ApiError::ServiceUnavailable("skills.sh 返回的数据格式有变".into()))?;
    let mut seen = BTreeSet::new();
    let skills = response
        .skills
        .into_iter()
        .filter_map(|entry| {
            let m: Entry = serde_json::from_value(entry).ok()?;
            if !valid_name(&m.name) {
                return None;
            }
            let source = format!("{PREFIX}{}/{}", m.source, m.name);
            if repository(&source).is_err() || !seen.insert(source.to_ascii_lowercase()) {
                return None;
            }
            Some(DirectorySkill {
                name: m.name,
                source,
                installs: m.installs,
            })
        })
        .collect();
    Ok(DirectoryPage {
        skills,
        has_more: browse && response.has_more,
    })
}

async fn fetch(query: &str, page: u32) -> ApiResult<DirectoryPage> {
    let unavailable =
        |_: reqwest::Error| ApiError::ServiceUnavailable("连接 skills.sh 失败".into());
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .user_agent("open-flow-bot-skills")
        .build()
        .map_err(unavailable)?;
    let request = if query.is_empty() {
        client.get(format!("{PREFIX}api/skills/all-time/{page}"))
    } else {
        client
            .get(format!("{PREFIX}api/search"))
            .query(&[("q", query), ("limit", "100")])
    };
    let mut res = request.send().await.map_err(unavailable)?;
    if res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ApiError::TooManyRequests(
            "skills.sh 请求频繁，请稍后重试".into(),
        ));
    }
    if !res.status().is_success() {
        return Err(ApiError::ServiceUnavailable(format!(
            "skills.sh 返回 {}",
            res.status()
        )));
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(unavailable)? {
        if body.len() + chunk.len() > MAX_RESPONSE {
            return Err(ApiError::ServiceUnavailable(
                "skills.sh 返回的数据过大".into(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    parse(&body, query.is_empty())
}

pub async fn directory(query: &str, page: u32) -> ApiResult<DirectoryPage> {
    let query = query.trim();
    if !query.is_empty() && !(2..=128).contains(&query.chars().count()) {
        return Err("请填写 2 至 128 个字符搜索 skills.sh".into());
    }
    if !query.is_empty() && page != 0 {
        return Err("关键词搜索请从首页开始".into());
    }
    if !query.is_empty() || page != 0 {
        return fetch(query, page).await;
    }
    let mut cached = LEADERS.lock().await;
    if let Some((_, page)) = cached
        .as_ref()
        .filter(|(time, _)| time.elapsed() < CACHE_TTL)
    {
        return Ok(page.clone());
    }
    let result = fetch("", 0).await?;
    *cached = Some((Instant::now(), result.clone()));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_sh_keeps_rank_and_distinguishes_repositories() {
        let data = br#"{"skills":[
            {"source":"example.org","skillId":"abc","installs":70},
            {"source":"example.org","skillId":"r/abc","installs":70},
            {"source":"demo/test","skillId":null},
            {"source":"a/b","skillId":"abc","installs":60},
            {"source":"A/b","skillId":"abc","installs":55},
            {"source":"x/y","skillId":"abc","installs":50},
            {"source":"a/b/tree/main","skillId":"abc","installs":40},
            {"source":"x/..","skillId":"abc","installs":30},
            {"source":"a/b","skillId":"a/b","installs":20}
        ],"hasMore":true}"#;
        let page = parse(data, true).unwrap();
        assert!(page.has_more);
        assert_eq!(page.skills.len(), 2);
        assert_eq!(page.skills[0].installs, 60);
        assert_eq!(page.skills[1].source, "https://skills.sh/x/y/abc");
        assert!(!parse(data, false).unwrap().has_more);
        assert!(parse(b"{}", false).is_err());
        assert!(repository("https://skills.sh.evil.com/o/r/abc").is_err());
        assert!(repository("https://skills.sh/o/r/abc#test").is_err());
    }
}
