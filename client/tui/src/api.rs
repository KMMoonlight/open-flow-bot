use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct E {
    pub status: Option<u16>,
    pub msg: String,
}

impl std::fmt::Display for E {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.msg)
    }
}

fn err(status: u16, body: &str) -> E {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("detail").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    let msg = match status {
        401 => "登录已失效，请重新配对".to_string(),
        403 => "没有权限".to_string(),
        409 => "会话正在执行中".to_string(),
        429 => "操作太频繁".to_string(),
        _ if !detail.is_empty() => detail,
        _ => format!("请求失败 {status}"),
    };
    E { status: Some(status), msg }
}

enum Body {
    Json(Value),
    Form(reqwest::multipart::Form),
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    base: Arc<RwLock<String>>,
    token: Arc<RwLock<Option<String>>>,
}

pub struct Pair {
    pub token: String,
}

#[derive(Clone, Default)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub meta: String,
    pub body: Vec<String>,
}

#[derive(Clone, Default)]
pub struct TurnInfo {
    pub status: String,
    pub total_tokens: i64,
    pub cost_usd: f64,
}

#[derive(Clone, Default)]
pub struct Upload {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub bot_id: String,
}

#[derive(Clone, Default)]
pub struct Bot {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Default)]
pub struct Row {
    pub seq: i64,
    pub id: String,
    pub role: String,
    pub text: String,
    pub streaming: bool,
}

pub struct Page {
    pub rows: Vec<Row>,
    pub first_seq: i64,
    pub last_seq: i64,
    pub has_more: bool,
}

#[derive(Clone, Default)]
pub struct Q {
    pub text: String,
    pub options: Vec<String>,
    pub multi: bool,
}

#[derive(Clone, Default)]
pub struct Approval {
    pub id: String,
    pub tool: String,
    pub arg: String,
    pub reason: Option<String>,
    pub questions: Vec<Q>,
    pub allow_skip: bool,
}

pub struct Boot {
    pub name: String,
    pub last_seq: i64,
    pub approvals: Vec<Approval>,
    pub chats: Vec<Chat>,
    pub bots: Vec<Bot>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

impl Api {
    pub fn new(server: &str, token: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        Self {
            http,
            base: Arc::new(RwLock::new(server.trim_end_matches('/').to_string())),
            token: Arc::new(RwLock::new(token)),
        }
    }

    pub fn server(&self) -> String {
        self.base.read().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn token(&self) -> Option<String> {
        self.token.read().ok().and_then(|v| v.clone())
    }

    pub fn set_server(&self, server: &str) {
        if let Ok(mut base) = self.base.write() {
            *base = server.trim_end_matches('/').to_string();
        }
    }

    pub fn set_token(&self, token: Option<String>) {
        if let Ok(mut slot) = self.token.write() {
            *slot = token;
        }
    }

    pub fn ws_url(&self) -> String {
        let base = self.server();
        let base = if let Some(rest) = base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            format!("ws://{base}")
        };
        format!("{base}/v1/stream")
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, E> {
        let body = body.map(Body::Json);
        self.request(method, path, body).await
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Body>,
    ) -> Result<Value, E> {
        let url = format!("{}{}", self.server(), path);
        let mut req = self.http.request(method, &url);
        if let Some(token) = self.token() {
            req = req.bearer_auth(token);
        }
        match body {
            Some(Body::Json(value)) => req = req.json(&value),
            Some(Body::Form(form)) => req = req.multipart(form),
            None => {}
        }
        let resp = req.send().await.map_err(|_| E {
            status: None,
            msg: "无法连接服务器".to_string(),
        })?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(err(status, &text));
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|_| E {
            status: Some(status),
            msg: "响应格式错误".to_string(),
        })
    }

    pub async fn get(&self, path: &str) -> Result<Value, E> {
        self.call(reqwest::Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, E> {
        self.call(reqwest::Method::POST, path, Some(body)).await
    }

    pub async fn pair(&self, code: &str) -> Result<Pair, E> {
        let body = json!({
            "code": code.trim(),
            "device_name": device_name(),
            "platform": std::env::consts::OS,
        });
        let v = self.post("/v1/pair", body).await.map_err(|e| crate::api::E {
            status: e.status,
            msg: if e.status == Some(401) {
                "配对码无效或已过期".to_string()
            } else {
                e.msg
            },
        })?;
        Ok(Pair {
            token: s(&v, "token"),
        })
    }

    pub async fn boot(&self) -> Result<Boot, E> {
        let me = self.get("/v1/me").await?;
        let name = me
            .get("user")
            .map(|u| s(u, "name"))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| s(&me, "name"));
        let sync = self.get("/v1/sync?since_seq=0&limit=1").await?;
        let last_seq = sync.get("last_seq").and_then(Value::as_i64).unwrap_or(0);
        let approvals = parse_approvals(sync.get("approvals"));
        let chats = self.chats().await?;
        let bots = self.bots().await?;
        Ok(Boot {
            name,
            last_seq,
            approvals,
            chats,
            bots,
        })
    }

    pub async fn sync(&self, since: i64) -> Result<Value, E> {
        self.get(&format!("/v1/sync?since_seq={since}")).await
    }

    pub async fn chats(&self) -> Result<Vec<Chat>, E> {
        let v = self.get("/v1/conversations?limit=100").await?;
        let mut out = Vec::new();
        if let Some(items) = v.as_array() {
            for it in items {
                out.push(Chat {
                    id: s(it, "id"),
                    title: s(it, "title"),
                    bot_id: s(it, "bot_id"),
                });
            }
        }
        Ok(out)
    }

    pub async fn bots(&self) -> Result<Vec<Bot>, E> {
        let v = self.get("/v1/bots").await?;
        let mut out = Vec::new();
        if let Some(items) = v.as_array() {
            for it in items {
                out.push(Bot {
                    id: s(it, "id"),
                    name: s(it, "name"),
                });
            }
        }
        Ok(out)
    }

    pub async fn create_bot(&self, name: &str) -> Result<Bot, E> {
        let v = self.post("/v1/bots", json!({ "name": name })).await?;
        Ok(Bot {
            id: s(&v, "id"),
            name: s(&v, "name"),
        })
    }

    pub async fn new_chat(&self, bot: &str) -> Result<Chat, E> {
        let body = if bot.is_empty() {
            json!({})
        } else {
            json!({ "bot_id": bot })
        };
        let v = self.post("/v1/conversations", body).await?;
        Ok(Chat {
            id: s(&v, "id"),
            title: s(&v, "title"),
            bot_id: s(&v, "bot_id"),
        })
    }

    pub async fn page(
        &self,
        conv: &str,
        before: Option<i64>,
        after: Option<i64>,
        limit: u32,
    ) -> Result<Page, E> {
        let mut path = format!("/v1/conversations/{conv}/messages?limit={limit}");
        match (before, after) {
            (Some(b), _) => path.push_str(&format!("&before_seq={b}")),
            (None, Some(a)) => path.push_str(&format!("&after_seq={a}")),
            (None, None) => path.push_str(&format!("&before_seq={}", i64::MAX)),
        }
        let v = self.get(&path).await?;
        let rows = v
            .get("messages")
            .and_then(Value::as_array)
            .map(|items| items.iter().map(row_of).collect())
            .unwrap_or_default();
        Ok(Page {
            rows,
            first_seq: v.get("first_seq").and_then(Value::as_i64).unwrap_or(0),
            last_seq: v.get("last_seq").and_then(Value::as_i64).unwrap_or(0),
            has_more: v.get("has_more").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    pub async fn post_json(&self, path: &str, body: Value) -> Result<Value, E> {
        self.post(path, body).await
    }

    pub async fn patch_json(&self, path: &str, body: Value) -> Result<Value, E> {
        self.call(reqwest::Method::PATCH, path, Some(body)).await
    }

    pub async fn put_json(&self, path: &str, body: Value) -> Result<Value, E> {
        self.call(reqwest::Method::PUT, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<(), E> {
        self.call(reqwest::Method::DELETE, path, None).await.map(|_| ())
    }

    pub async fn get_text(&self, path: &str) -> Result<String, E> {
        let url = format!("{}{}", self.server(), path);
        let mut req = self.http.request(reqwest::Method::GET, &url);
        if let Some(token) = self.token() {
            req = req.bearer_auth(token);
        }
        let resp = req.send().await.map_err(|_| E {
            status: None,
            msg: "无法连接服务器".to_string(),
        })?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(err(status, &text));
        }
        Ok(text)
    }

    pub async fn files(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/files?limit=100").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            let size = it.get("size").and_then(Value::as_i64).unwrap_or(0);
            out.push(Item {
                id: s(it, "id"),
                title: s(it, "name"),
                meta: format!("{}  {}", human_size(size), short_time(&s(it, "created_at"))),
                body: vec![
                    format!("类型  {}", s(it, "mime")),
                    format!("大小  {}", human_size(size)),
                    format!("时间  {}", s(it, "created_at")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn notifications(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/notifications?limit=100").await?;
        let items = v
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for it in &items {
            let unread = it.get("read_at").map(Value::is_null).unwrap_or(true);
            out.push(Item {
                id: s(it, "id"),
                title: format!(
                    "{}{}",
                    if unread { "● " } else { "" },
                    s(it, "title")
                ),
                meta: short_time(&s(it, "created_at")),
                body: vec![s(it, "body"), format!("类型  {}", s(it, "type"))],
            });
        }
        Ok(out)
    }

    pub async fn unread_count(&self) -> i64 {
        self.get("/v1/notifications/unread-count")
            .await
            .ok()
            .and_then(|v| {
                v.get("unread_count")
                    .or_else(|| v.get("count"))
                    .and_then(Value::as_i64)
            })
            .unwrap_or(0)
    }

    pub async fn messages(&self, conv: &str) -> Result<Vec<Item>, E> {
        let page = self.page(conv, None, None, 50).await?;
        let mut out = Vec::new();
        for row in page.rows {
            let role = match row.role.as_str() {
                "user" => "你",
                "assistant" => "助手",
                other => other,
            };
            out.push(Item {
                id: format!("{}", row.seq),
                title: format!("{role}  {}", crate::text::one_line(&row.text, 60)),
                meta: format!("#{}", row.seq),
                body: crate::text::wrap(&crate::text::clean(&row.text), 60),
            });
        }
        out.reverse();
        Ok(out)
    }

    pub async fn search(&self, query: &str) -> Result<Vec<Item>, E> {
        let encoded = urlencode(query);
        let v = self
            .get(&format!("/v1/search?q={encoded}&limit=50"))
            .await?;
        let mut out = Vec::new();
        for it in v
            .get("hits")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let seq = it.get("seq").and_then(Value::as_i64).unwrap_or(0);
            out.push(Item {
                id: s(it, "conversation_id"),
                title: s(it, "snippet"),
                meta: format!("{} · #{}", s(it, "conversation_title"), seq),
                body: vec![
                    format!("对话  {}", s(it, "conversation_title")),
                    format!("角色  {}", s(it, "role")),
                    format!("时间  {}", s(it, "created_at")),
                    String::new(),
                    s(it, "snippet"),
                ],
            });
        }
        Ok(out)
    }

    pub async fn bot_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/bots?include_archived=true").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            let prompt = s(it, "system_prompt");
            let model = s(it, "model");
            let archived = !it.get("archived_at").map(Value::is_null).unwrap_or(true);
            let meta = if model.is_empty() {
                format!("人设 {} 字", prompt.chars().count())
            } else {
                model.clone()
            };
            out.push(Item {
                id: s(it, "id"),
                title: format!(
                    "{}{}",
                    if archived { "○ " } else { "● " },
                    s(it, "name")
                ),
                meta,
                body: vec![
                    format!("名称  {}", s(it, "name")),
                    format!("描述  {}", s(it, "description")),
                    format!("模型  {model}"),
                    format!("状态  {}", if archived { "已归档" } else { "使用中" }),
                    String::new(),
                    "人设：".to_string(),
                    prompt,
                ],
            });
        }
        Ok(out)
    }

    pub async fn model_items(&self) -> Result<Vec<Item>, E> {
        let mut out = Vec::new();
        if let Ok(v) = self.get("/v1/model-profiles").await {
            for it in v
                .get("profiles")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                let window = it
                    .get("context_window")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let images = it
                    .get("supports_images")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push(Item {
                    id: format!("profile:{}", s(it, "model")),
                    title: s(it, "model"),
                    meta: format!("{}k{}", window / 1000, if images { " · 图" } else { "" }),
                    body: vec![
                        format!("供应商  {}", s(it, "provider")),
                        format!("上下文  {} tokens", window),
                        format!("图片  {}", if images { "支持" } else { "不支持" }),
                    ],
                });
            }
        }
        let v = self.get("/v1/models").await?;
        for it in v
            .get("data")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let id = s(it, "id");
            if out.iter().any(|row| row.title == id) {
                continue;
            }
            out.push(Item {
                id: id.clone(),
                title: id.clone(),
                meta: s(it, "owned_by"),
                body: vec![format!("id  {id}"), format!("所属  {}", s(it, "owned_by"))],
            });
        }
        Ok(out)
    }

    pub async fn provider_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/providers").await?;
        let mut out = Vec::new();
        for it in v
            .get("connections")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let configured = it
                .get("configured")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let enabled = it.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            out.push(Item {
                id: s(it, "name"),
                title: format!(
                    "{}{}",
                    if enabled { "● " } else { "○ " },
                    s(it, "name")
                ),
                meta: if configured {
                    "已配置".to_string()
                } else {
                    "缺密钥".to_string()
                },
                body: vec![
                    format!("类型  {}", s(it, "kind")),
                    format!("地址  {}", s(it, "base_url")),
                    format!("模型  {}", s(it, "model")),
                    format!("启用  {}", if enabled { "是" } else { "否" }),
                ],
            });
        }
        Ok(out)
    }

    pub async fn setting_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/settings").await?;
        let mut out = Vec::new();
        if let Some(map) = v.as_object() {
            for (key, value) in map {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                out.push(Item {
                    id: key.clone(),
                    title: key.clone(),
                    meta: crate::text::trunc(&text, 40),
                    body: vec![format!("{key} = {text}")],
                });
            }
        }
        Ok(out)
    }

    pub async fn secret_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/secrets").await?;
        let mut out = Vec::new();
        let list = v
            .get("secrets")
            .and_then(Value::as_array)
            .or_else(|| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        for it in list {
            let name = it
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| s(it, "name"));
            let set = it
                .get("configured")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            out.push(Item {
                id: name.clone(),
                title: format!("{}{name}", if set { "● " } else { "○ " }),
                meta: if set { "已设置" } else { "空" }.to_string(),
                body: vec![name.clone()],
            });
        }
        Ok(out)
    }

    pub async fn device_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/devices").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            let revoked = it.get("revoked_at").map(Value::is_null).map(|v| !v).unwrap_or(false);
            out.push(Item {
                id: s(it, "id"),
                title: format!(
                    "{}{}",
                    if revoked { "○ " } else { "● " },
                    s(it, "name")
                ),
                meta: format!("{} · {}", s(it, "platform"), short_time(&s(it, "last_seen_at"))),
                body: vec![
                    format!("名称  {}", s(it, "name")),
                    format!("平台  {}", s(it, "platform")),
                    format!("最近  {}", s(it, "last_seen_at")),
                    format!("创建  {}", s(it, "created_at")),
                    format!("撤销  {}", if revoked { "是" } else { "否" }),
                ],
            });
        }
        Ok(out)
    }

    pub async fn user_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/users").await?;
        let mut out = Vec::new();
        for it in v
            .get("users")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            out.push(Item {
                id: s(it, "id"),
                title: s(it, "name"),
                meta: s(it, "role"),
                body: vec![
                    format!("id  {}", s(it, "id")),
                    format!("邮箱  {}", s(it, "email")),
                    format!("角色  {}", s(it, "role")),
                    format!("创建  {}", s(it, "created_at")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn audit_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/audit?limit=100").await?;
        let mut out = Vec::new();
        for it in v
            .get("entries")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let detail = it.get("detail").cloned().unwrap_or(Value::Null);
            out.push(Item {
                id: it.get("id").map(|v| v.to_string()).unwrap_or_default(),
                title: s(it, "action"),
                meta: short_time(&s(it, "created_at")),
                body: vec![
                    format!("动作  {}", s(it, "action")),
                    format!("对象  {}", s(it, "target")),
                    format!("设备  {}", s(it, "device_id")),
                    format!("时间  {}", s(it, "created_at")),
                    String::new(),
                    detail.to_string(),
                ],
            });
        }
        Ok(out)
    }

    pub async fn metric_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/metrics").await?;
        let mut out = Vec::new();
        for (label, path) in [("health", "/v1/health"), ("ready", "/v1/ready")] {
            let status = match self.get(path).await {
                Ok(value) => format!("{} {}", value.get("status").and_then(Value::as_str).unwrap_or(""), value.get("database").map(|v| v.to_string()).unwrap_or_default()),
                Err(_) => "不可用".to_string(),
            };
            out.push(Item {
                id: label.to_string(),
                title: label.to_string(),
                meta: status.clone(),
                body: vec![format!("{label} = {status}")],
            });
        }
        if let Some(map) = v.as_object() {
            for (key, value) in map {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                out.push(Item {
                    id: key.clone(),
                    title: key.clone(),
                    meta: text.clone(),
                    body: vec![format!("{key} = {text}")],
                });
            }
        }
        Ok(out)
    }

    pub async fn snapshot_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/snapshots?limit=50").await?;
        let mut out = Vec::new();
        for it in v
            .get("snapshots")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let id = s(it, "id");
            out.push(Item {
                id: id.clone(),
                title: format!("{}{}", s(it, "label"), if s(it, "label").is_empty() { id.clone() } else { String::new() }),
                meta: short_time(&s(it, "created_at")),
                body: vec![
                    format!("id  {id}"),
                    format!("标签  {}", s(it, "label")),
                    format!("时间  {}", s(it, "created_at")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn backup_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/backups").await?;
        let mut out = Vec::new();
        for it in v
            .get("backups")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let name = s(it, "name");
            out.push(Item {
                id: name.clone(),
                title: name.clone(),
                meta: human_size(it.get("size").and_then(Value::as_i64).unwrap_or(0)),
                body: vec![
                    format!("文件  {name}"),
                    format!("时间  {}", s(it, "created_at")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn skill_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/skills").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            let pinned = it.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            out.push(Item {
                id: s(it, "name"),
                title: format!("{}{}", if pinned { "● " } else { "  " }, s(it, "name")),
                meta: short_time(&s(it, "updated_at")),
                body: vec![
                    format!("名称  {}", s(it, "name")),
                    format!("说明  {}", s(it, "description")),
                    format!("更新  {}", s(it, "updated_at")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn memory_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/memories?limit=100").await?;
        let mut out = Vec::new();
        for it in v
            .get("entries")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            out.push(Item {
                id: s(it, "id"),
                title: crate::text::one_line(&s(it, "content"), 50),
                meta: format!("{} {}", s(it, "source"), short_time(&s(it, "created_at"))),
                body: crate::text::wrap(&s(it, "content"), 60),
            });
        }
        Ok(out)
    }

    pub async fn goal_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/goals").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            out.push(Item {
                id: s(it, "id"),
                title: crate::text::one_line(&s(it, "objective"), 50),
                meta: s(it, "status"),
                body: crate::text::wrap(&s(it, "objective"), 60),
            });
        }
        Ok(out)
    }

    pub async fn job_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/jobs").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            let enabled = it.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            out.push(Item {
                id: s(it, "id"),
                title: format!("{}{}", if enabled { "● " } else { "○ " }, s(it, "name")),
                meta: s(it, "schedule"),
                body: vec![
                    format!("调度  {}", s(it, "schedule")),
                    format!("时区  {}", s(it, "timezone")),
                    format!("下次  {}", s(it, "next_run_at")),
                    format!("上次  {}", s(it, "last_run_at")),
                    format!("状态  {}", s(it, "last_status")),
                    String::new(),
                    s(it, "prompt"),
                ],
            });
        }
        Ok(out)
    }

    pub async fn webhook_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/webhooks").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            out.push(Item {
                id: s(it, "id"),
                title: s(it, "name"),
                meta: if it.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
                    "启用".into()
                } else {
                    "停用".to_string()
                },
                body: vec![
                    format!("id  {}", s(it, "id")),
                    format!("密钥  {}", s(it, "secret")),
                    format!("模板  {}", s(it, "prompt_template")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn hook_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/lifecycle-hooks").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            out.push(Item {
                id: s(it, "id"),
                title: s(it, "name"),
                meta: s(it, "kind"),
                body: vec![
                    format!("名称  {}", s(it, "name")),
                    format!("类型  {}", s(it, "kind")),
                    format!("事件  {}", it.get("events").cloned().unwrap_or(Value::Null)),
                    format!("启用  {}", it.get("enabled").and_then(Value::as_bool).unwrap_or(false)),
                ],
            });
        }
        Ok(out)
    }

    pub async fn plugin_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/plugins").await?;
        let list = v
            .get("plugins")
            .and_then(Value::as_array)
            .or_else(|| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for it in &list {
            let name = s(it, "name");
            out.push(Item {
                id: name.clone(),
                title: name.clone(),
                meta: s(it, "version"),
                body: vec![
                    format!("名称  {name}"),
                    format!("版本  {}", s(it, "version")),
                    format!("说明  {}", s(it, "description")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn mcp_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/mcp/servers").await?;
        let mut out = Vec::new();
        for it in v.as_array().map(Vec::as_slice).unwrap_or_default() {
            out.push(Item {
                id: s(it, "id"),
                title: s(it, "name"),
                meta: s(it, "transport"),
                body: vec![
                    format!("名称  {}", s(it, "name")),
                    format!("传输  {}", s(it, "transport")),
                    format!("地址  {}", s(it, "url")),
                    format!("命令  {}", s(it, "command")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn subagent_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/subagents?limit=100").await?;
        let list = v
            .get("runs")
            .and_then(Value::as_array)
            .or_else(|| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for it in &list {
            let id = s(it, "id");
            out.push(Item {
                id,
                title: crate::text::one_line(&s(it, "goal"), 50),
                meta: s(it, "status"),
                body: vec![
                    format!("状态  {}", s(it, "status")),
                    format!("开始  {}", s(it, "created_at")),
                    String::new(),
                    s(it, "error"),
                ],
            });
        }
        Ok(out)
    }

    pub async fn credential_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/browser/credentials").await?;
        let list = v
            .get("credentials")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for it in &list {
            let domain = s(it, "domain");
            out.push(Item {
                id: domain.clone(),
                title: domain.clone(),
                meta: s(it, "username"),
                body: vec![
                    format!("域名  {domain}"),
                    format!("用户  {}", s(it, "username")),
                    format!("更新  {}", s(it, "updated_at")),
                ],
            });
        }
        Ok(out)
    }

    pub async fn config_items(&self) -> Result<Vec<Item>, E> {
        let v = self.get("/v1/config").await?;
        let mut out = Vec::new();
        for section in v
            .get("sections")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let section_title = s(section, "title");
            for group in section
                .get("groups")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                for field in group
                    .get("fields")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                {
                    let key = s(field, "key");
                    let configured = field
                        .get("configured")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let value = field
                        .get("value")
                        .map(|v| match v {
                            Value::String(text) => text.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    out.push(Item {
                        id: key.clone(),
                        title: format!(
                            "{}{}",
                            if configured { "● " } else { "○ " },
                            key
                        ),
                        meta: crate::text::trunc(&value, 30),
                        body: vec![
                            format!("分组  {section_title}"),
                            format!("键    {key}"),
                            format!("值    {value}"),
                            format!("已配置 {}", if configured { "是" } else { "否" }),
                        ],
                    });
                }
            }
        }
        Ok(out)
    }

    pub async fn turn(&self, id: &str) -> Result<TurnInfo, E> {
        let v = self.get(&format!("/v1/turns/{id}")).await?;
        let usage = v.get("usage").cloned().unwrap_or(Value::Null);
        Ok(TurnInfo {
            status: s(&v, "status"),
            total_tokens: usage.get("total_tokens").and_then(Value::as_i64).unwrap_or(0),
            cost_usd: usage.get("cost_usd").and_then(Value::as_f64).unwrap_or(0.0),
        })
    }

    pub async fn download(&self, id: &str) -> Result<(String, Vec<u8>), E> {
        let url = format!("{}/v1/files/{id}", self.server());
        let mut req = self.http.request(reqwest::Method::GET, &url);
        if let Some(token) = self.token() {
            req = req.bearer_auth(token);
        }
        let resp = req.send().await.map_err(|_| E {
            status: None,
            msg: "无法连接服务器".to_string(),
        })?;
        let status = resp.status().as_u16();
        let name = resp
            .headers()
            .get("content-disposition")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| {
                value
                    .split("filename=")
                    .nth(1)
                    .map(|v| v.trim_matches('"').to_string())
            })
            .unwrap_or_else(|| format!("file-{id}"));
        let bytes = resp.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(E {
                status: Some(status),
                msg: "下载失败".to_string(),
            });
        }
        Ok((name, bytes))
    }

    pub async fn upload(&self, path: &str) -> Result<Upload, E> {
        let bytes = tokio::fs::read(path).await.map_err(|_| E {
            status: None,
            msg: "读不到这个文件".to_string(),
        })?;
        let name = std::path::Path::new(path)
            .file_name()
            .map(|v| v.to_string_lossy().to_string())
            .unwrap_or_else(|| "upload.bin".to_string());
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(name.clone())
            .mime_str(&mime_for(&name))
            .map_err(|_| E {
                status: None,
                msg: "文件类型不支持".to_string(),
            })?;
        let form = reqwest::multipart::Form::new().part("file", part);
        let v = self
            .request(reqwest::Method::POST, "/v1/files", Some(Body::Form(form)))
            .await?;
        Ok(Upload {
            id: s(&v, "id"),
            name: s(&v, "name"),
        })
    }

    pub async fn send(
        &self,
        conv: &str,
        text: &str,
        cid: &str,
        attachments: &[String],
    ) -> Result<(), E> {
        let body = json!({ "text": text, "client_msg_id": cid, "attachments": attachments });
        self.post(&format!("/v1/conversations/{conv}/turns"), body)
            .await
            .map(|_| ())
    }

    pub async fn cancel(&self, turn: &str) -> Result<(), E> {
        self.post(&format!("/v1/turns/{turn}/cancel"), Value::Null)
            .await
            .map(|_| ())
    }

    pub async fn approvals(&self) -> Result<Vec<Approval>, E> {
        let v = self.get("/v1/approvals?status=pending&limit=50").await?;
        Ok(parse_approvals(Some(&v)))
    }

    pub async fn decide(&self, id: &str, decision: &str, answer: Option<&str>) -> Result<(), E> {
        let body = json!({ "decision": decision, "answer": answer });
        self.post(&format!("/v1/approvals/{id}/decision"), body)
            .await
            .map(|_| ())
    }
}

pub fn row_of(v: &Value) -> Row {
    let content = s(v, "content");
    let draft = s(v, "draft_content");
    let streaming = content.is_empty() && v.get("is_draft").and_then(Value::as_bool).unwrap_or(false);
    let text = if content.is_empty() { draft } else { content };
    Row {
        seq: v.get("seq").and_then(Value::as_i64).unwrap_or(0),
        id: s(v, "id"),
        role: s(v, "role"),
        text,
        streaming,
    }
}

pub fn parse_approvals(v: Option<&Value>) -> Vec<Approval> {
    let Some(items) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .map(|it| {
            let tool = s(it, "tool");
            let action = it.get("action").cloned().unwrap_or(Value::Null);
            let mut questions = Vec::new();
            if tool == "ask_user" {
                if let Some(list) = action.get("questions").and_then(Value::as_array) {
                    for q in list {
                        questions.push(Q {
                            text: s(q, "question"),
                            options: q
                                .get("options")
                                .and_then(Value::as_array)
                                .map(|o| o.iter().filter_map(Value::as_str).map(str::to_string).collect())
                                .unwrap_or_default(),
                            multi: q.get("multi_select").and_then(Value::as_bool).unwrap_or(false),
                        });
                    }
                } else if action.get("question").is_some() {
                    questions.push(Q {
                        text: s(&action, "question"),
                        options: action
                            .get("options")
                            .and_then(Value::as_array)
                            .map(|o| o.iter().filter_map(Value::as_str).map(str::to_string).collect())
                            .unwrap_or_default(),
                        multi: false,
                    });
                }
            }
            let arg = ["command", "path", "file_path", "query", "url", "pattern", "title"]
                .iter()
                .find_map(|k| {
                    action
                        .get(*k)
                        .and_then(Value::as_str)
                        .filter(|v| !v.trim().is_empty())
                })
                .map(|v| crate::text::one_line(v, 72))
                .unwrap_or_default();
            Approval {
                id: s(it, "id"),
                tool,
                arg,
                allow_skip: action.get("allow_skip").and_then(Value::as_bool).unwrap_or(true),
                reason: it.get("reason").and_then(Value::as_str).map(str::to_string),
                questions,
            }
        })
        .collect()
}

fn urlencode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

pub fn human_size(size: i64) -> String {
    let size = size.max(0) as f64;
    if size < 1024.0 {
        format!("{size:.0}B")
    } else if size < 1024.0 * 1024.0 {
        format!("{:.0}K", size / 1024.0)
    } else {
        format!("{:.1}M", size / 1024.0 / 1024.0)
    }
}

pub fn short_time(stamp: &str) -> String {
    if stamp.len() < 16 {
        return stamp.to_string();
    }
    format!("{} {}", &stamp[5..10], &stamp[11..16])
}

fn mime_for(name: &str) -> String {
    let ext = std::path::Path::new(name)
        .extension()
        .map(|v| v.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "md" | "txt" | "log" | "csv" => "text/plain",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

fn device_name() -> String {
    let host = std::env::var("HOSTNAME")
        .ok()
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|v| v.trim().to_string())
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "cli".to_string());
    format!("tui/{host}")
}
