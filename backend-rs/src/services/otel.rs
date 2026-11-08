use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde_json::{Value, json};

use crate::config::Config;

#[derive(Clone)]
pub struct OtelExporter {
    endpoint: Option<String>,
    service_name: String,
    client: reqwest::Client,
}

/// 一条要上报的 span。
///
/// 8 个字段里 4 个是 id/名字（都是 `&str`），按位置传容易把 `trace_id` 和 `span_id`
/// 写反——那会生成一条谁都对不上的链路。
pub struct SpanRecord<'a> {
    pub trace_id: &'a str,
    pub span_id: &'a str,
    pub parent_span_id: Option<&'a str>,
    pub name: &'a str,
    pub start_ns: u128,
    pub end_ns: u128,
    pub attributes: Value,
    pub error: bool,
}

impl OtelExporter {
    pub fn new(config: &Config) -> Self {
        Self {
            endpoint: config.otel_endpoint.clone(),
            service_name: "personal-agent".into(),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .expect("otel http client"),
        }
    }

    pub fn enabled(&self) -> bool {
        self.endpoint.is_some()
    }

    pub fn new_span_id() -> String {
        let mut bytes = [0u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        hex(&bytes)
    }

    pub async fn record_span(&self, span: SpanRecord<'_>) {
        let SpanRecord {
            trace_id,
            span_id,
            parent_span_id,
            name,
            start_ns,
            end_ns,
            attributes,
            error,
        } = span;
        let Some(endpoint) = &self.endpoint else {
            return;
        };
        let url = if endpoint.trim_end_matches('/').ends_with("/v1/traces") {
            endpoint.trim_end_matches('/').to_string()
        } else {
            format!("{}/v1/traces", endpoint.trim_end_matches('/'))
        };
        let mut span = json!({
            "traceId": trace_id,
            "spanId": span_id,
            "name": name,
            "kind": 1,
            "startTimeUnixNano": start_ns.to_string(),
            "endTimeUnixNano": end_ns.to_string(),
            "attributes": attributes_to_otel(&attributes),
            "status": {"code": if error { 2 } else { 1 }},
        });
        if let Some(parent) = parent_span_id {
            span["parentSpanId"] = json!(parent);
        }
        let body = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [{
                        "key": "service.name",
                        "value": {"stringValue": self.service_name}
                    }]
                },
                "scopeSpans": [{
                    "scope": {"name": "personal-agent-backend"},
                    "spans": [span]
                }]
            }]
        });
        if let Err(error) = self.client.post(url).json(&body).send().await {
            tracing::debug!(%error, "otel export failed");
        }
    }
}

pub fn now_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

fn attributes_to_otel(attributes: &Value) -> Vec<Value> {
    attributes
        .as_object()
        .map(|object| {
            object
                .iter()
                .map(|(key, value)| {
                    let value = match value {
                        Value::Number(number) => json!({"intValue": number.to_string()}),
                        Value::Bool(value) => json!({"boolValue": value}),
                        _ => json!({"stringValue": value.as_str().unwrap_or_default()}),
                    };
                    json!({"key": key, "value": value})
                })
                .collect()
        })
        .unwrap_or_default()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otel_attributes_are_typed() {
        let attributes = attributes_to_otel(&json!({
            "turn.id": "abc",
            "duration_ms": 12,
            "ok": true
        }));
        assert_eq!(attributes.len(), 3);
        let duration = attributes
            .iter()
            .find(|attribute| attribute["key"] == "duration_ms")
            .unwrap();
        assert_eq!(duration["value"]["intValue"], "12");
    }
}
