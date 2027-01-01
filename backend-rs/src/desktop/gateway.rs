use crate::agent::{
    Provider,
    model_capabilities::{Capabilities, levels},
    model_catalog::Model,
    providers::{ProviderRouter, RequestOptions},
    sse::SseBuffer,
    types::{Message, ProviderEvent, ToolCall},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::mpsc;

#[derive(Clone)]
pub struct Gateway {
    client: reqwest::Client,
    server: String,
    token: String,
    pub identity: Value,
    pub menu: Value,
}

impl Gateway {
    pub async fn connect(server: String, token: String) -> Result<Self> {
        let url = reqwest::Url::parse(&server)?;
        ensure!(
            server == url.origin().ascii_serialization()
                && (url.scheme() == "https"
                    || (url.scheme() == "http"
                        && matches!(url.host_str(), Some("localhost" | "127.0.0.1")))),
            "请检查服务器地址"
        );
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut gateway = Self {
            client,
            server,
            token,
            identity: Value::Null,
            menu: Value::Null,
        };
        gateway.identity = gateway.get("/v1/capabilities").await?;
        ensure!(
            gateway.identity["mode"] == "gateway"
                && gateway.identity["local_agent"] == true
                && gateway.identity["protocol"] == 1
                && gateway.identity["inference"] == 1
                && gateway.identity["user_id"].is_string(),
            "请更新网关或桌面应用"
        );
        gateway.menu = gateway.get("/v1/inference/models").await?;
        ensure!(gateway.menu["protocol"] == 1, "模型目录版本不匹配");
        Ok(gateway)
    }

    pub(crate) async fn get(&self, path: &str) -> Result<Value> {
        Ok(self
            .client
            .get(format!("{}{path}", self.server))
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(15))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    pub(crate) fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.client
            .post(format!("{}{path}", self.server))
            .bearer_auth(&self.token)
    }

    pub fn preferred(&self) -> Option<(&str, &str)> {
        let item = &self.menu["follow"];
        let item = if item.is_object() {
            item
        } else {
            &self.menu["options"][0]
        };
        Some((item["provider"].as_str()?, item["model"].as_str()?))
    }

    pub(crate) fn register(&self, router: &ProviderRouter) -> Result<()> {
        let mut by_name: BTreeMap<String, Vec<Model>> = BTreeMap::new();
        for item in self.menu["options"].as_array().context("无效模型目录")? {
            let name = item["provider"].as_str().context("未指定模型服务")?;
            let id = item["model"].as_str().context("未指定模型")?;
            let mut caps = Capabilities::for_model(name, id, item);
            caps.supports_images = item["supports_images"].as_bool();
            caps.supports_tools = item["supports_tools"].as_bool();
            caps.supports_reasoning = item["supports_reasoning"].as_bool();
            caps.supports_reasoning_effort = item["supports_reasoning_effort"].as_bool();
            caps.context_window = item["context_window"].as_i64();
            caps.max_output_tokens = item["max_output_tokens"].as_i64();
            caps.reasoning.levels = levels(
                item["efforts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            );
            caps.preferred_effort = item["effort"].as_str().map(String::from);
            by_name.entry(name.into()).or_default().push(Model {
                id: id.into(),
                name: item["name"].as_str().map(String::from),
                capabilities: caps,
            });
        }
        for name in router.names() {
            router.unregister(&name);
        }
        by_name.entry("mock".into()).or_default();
        for (name, models) in by_name {
            let default = self
                .preferred()
                .filter(|v| v.0 == name)
                .map(|v| v.1.to_string())
                .or_else(|| models.first().map(|m| m.id.clone()));
            router.register_catalog(
                &name,
                Arc::new(Remote(self.clone(), name.clone())),
                default,
                models,
            );
        }
        Ok(())
    }

    pub async fn infer(&self, body: Value, tx: mpsc::Sender<ProviderEvent>) -> Result<()> {
        let id = body["request_id"].as_str().context("缺少推理编号")?;
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        );
        let mut abort = Cancel(None);
        let result = self.receive(&body, &tx, id, &mut abort).await;
        if !tx.is_closed() && result.is_err() {
            abort.0 = None;
            if let Ok(receipt) = self.get(&format!("/v1/inference/requests/{id}")).await {
                let status = receipt["status"].as_str().unwrap_or_default();
                return result.context(format!("请求 {id} 已登记，状态为 {status}"));
            }
        }
        result
    }

    async fn receive(
        &self,
        body: &Value,
        tx: &mpsc::Sender<ProviderEvent>,
        id: &str,
        abort: &mut Cancel,
    ) -> Result<()> {
        let mut response = self
            .post("/v1/inference/requests")
            .json(&body)
            .send()
            .await?;
        if !response.status().is_success() {
            abort.0 = None;
            let status = response.status();
            let detail = response.json::<Value>().await.unwrap_or_default();
            bail!(
                "网关 {status} {}",
                detail["detail"].as_str().unwrap_or("请核对模型权限与用量")
            )
        }
        ensure!(
            response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("text/event-stream")),
            "已有推理记录，请核对请求 {id}"
        );
        abort.0 = Some((self.clone(), id.to_owned()));
        let mut buffer = SseBuffer::new();
        let mut pending = Vec::<ToolCall>::new();
        let mut seq = 0;
        loop {
            let bytes = tokio::select! {
                _=tx.closed()=>bail!("已停止"),
                bytes=response.chunk()=>bytes?.context("网关连接中断")?,
            };
            for line in buffer.push(&bytes) {
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let event: Value = serde_json::from_str(data)?;
                seq += 1;
                ensure!(
                    event["request_id"] == id && event["seq"] == seq,
                    "推理事件顺序异常"
                );
                let item = match event["type"].as_str() {
                    Some("accepted") if seq == 1 && event["model_id"] == body["model_id"] => {
                        continue;
                    }
                    _ if seq == 1 => bail!("网关未确认请求"),
                    Some("text_delta") => {
                        ProviderEvent::Text(event["text"].as_str().context("无效回复")?.into())
                    }
                    Some("reasoning") => ProviderEvent::Reasoning(event["value"].clone()),
                    Some("tool_calls") => {
                        let calls: Vec<ToolCall> = serde_json::from_value(event["calls"].clone())?;
                        ensure!(
                            crate::agent::sse::valid_calls(pending.iter().chain(&calls))
                                && calls
                                    .iter()
                                    .all(|call| body["tools"].as_array().is_some_and(|ts| ts
                                        .iter()
                                        .any(|t| t["function"]["name"] == call.name))),
                            "模型返回了无效工具调用"
                        );
                        pending.extend(calls);
                        continue;
                    }
                    Some("usage") => ProviderEvent::Usage {
                        input_tokens: event["input_tokens"].as_i64().context("无效用量")?,
                        output_tokens: event["output_tokens"].as_i64().context("无效用量")?,
                    },
                    Some("done") => {
                        abort.0 = None;
                        if !pending.is_empty() {
                            tx.send(ProviderEvent::ToolCalls(pending)).await?;
                        }
                        tx.send(ProviderEvent::Done).await?;
                        return Ok(());
                    }
                    Some("error") => {
                        abort.0 = None;
                        bail!("{}", event["detail"].as_str().unwrap_or("推理失败"))
                    }
                    _ => bail!("未知推理事件"),
                };
                tx.send(item).await?;
            }
        }
    }
}

struct Cancel(Option<(Gateway, String)>);
impl Drop for Cancel {
    fn drop(&mut self) {
        if let Some((gateway, id)) = self.0.take() {
            tokio::spawn(async move {
                let _ = gateway
                    .post(&format!("/v1/inference/requests/{id}/cancel"))
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await;
            });
        }
    }
}

struct Remote(Gateway, String);

#[async_trait::async_trait]
impl Provider for Remote {
    fn protocol(&self) -> &str {
        &self.1
    }
    async fn stream(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> Result<()> {
        self.stream_with_options(messages, tools, model, Default::default(), tx)
            .await
    }
    async fn stream_with_options(
        &self,
        messages: Vec<Message>,
        tools: Vec<Value>,
        model: &str,
        options: RequestOptions,
        tx: mpsc::Sender<ProviderEvent>,
    ) -> Result<()> {
        let model_id = format!("{}/{model}", self.1);
        ensure!(
            self.0.menu["options"]
                .as_array()
                .is_some_and(|items| items.iter().any(|v| v["model_id"] == model_id)),
            "请从网关可用模型中重新选择"
        );
        self.0.infer(json!({"protocol":1,"request_id":uuid::Uuid::new_v4().to_string(),"model_id":model_id,"messages":messages,"tools":tools,"options":options}),tx).await
    }
}
