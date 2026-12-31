use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[derive(Debug, Clone)]
enum Ts {
    Object(Vec<Field>),
    Union(Vec<Ts>),
    Array(Box<Ts>),
    Ref(String),
    Str,
    Num,
    Bool,
    AnyObject,
    Literal(String),
    Null,
}

#[derive(Debug, Clone)]
struct Field {
    name: String,
    ty: Ts,
    optional: bool,
}

fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn split_top(text: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for ch in text.chars() {
        match ch {
            '<' | '{' | '[' | '(' => {
                depth += 1;
                current.push(ch);
            }
            '>' | '}' | ']' | ')' => {
                depth -= 1;
                current.push(ch);
            }
            c if c == sep && depth == 0 => {
                parts.push(current.trim().to_string());
                current.clear();
            }
            c => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

fn parse_type(text: &str, known: &BTreeMap<String, ()>) -> Ts {
    let text = text.trim();
    let parts = split_top(text, '|');
    if parts.len() > 1 {
        let types: Vec<Ts> = parts.iter().map(|p| parse_type(p, known)).collect();
        return Ts::Union(types);
    }
    if let Some(inner) = text.strip_suffix("[]") {
        return Ts::Array(Box::new(parse_type(inner, known)));
    }
    if text == "Array<undefined>" {
        return Ts::AnyObject;
    }
    if let Some(rest) = text.strip_prefix("Array<") {
        if let Some(inner) = rest.strip_suffix('>') {
            return Ts::Array(Box::new(parse_type(inner, known)));
        }
    }
    match text {
        "string" => Ts::Str,
        "number" => Ts::Num,
        "boolean" => Ts::Bool,
        "null" => Ts::Null,
        "unknown" | "any" => Ts::AnyObject,
        "Record<string, unknown>" | "Record<string, any>" => Ts::AnyObject,
        other if other.starts_with('"') && other.ends_with('"') => {
            Ts::Literal(other.trim_matches('"').to_string())
        }
        other if other.starts_with("import(") => {
            let name = other
                .rsplit(").")
                .next()
                .unwrap_or(other)
                .trim()
                .to_string();
            if known.contains_key(&name) {
                Ts::Ref(name)
            } else {
                panic!("认不出的 TS 类型 `{other}`（解析成 `{name}`）")
            }
        }
        other => {
            if known.contains_key(other) {
                Ts::Ref(other.to_string())
            } else {
                panic!("认不出的 TS 类型 `{other}`——ts-rs 换了输出格式就同步改这里")
            }
        }
    }
}

fn parse_body(body: &str, known: &BTreeMap<String, ()>) -> Ts {
    let body = body.trim();
    if !body.starts_with('{') {
        return parse_type(body, known);
    }
    let inner = body.trim_start_matches('{').trim_end_matches('}');
    let mut fields = Vec::new();
    for chunk in split_top(inner, ',') {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            continue;
        }
        let (name, rest) = chunk
            .split_once(':')
            .unwrap_or_else(|| panic!("字段声明看不懂: `{chunk}`"));
        let mut name = name.trim().to_string();
        let optional = name.ends_with('?');
        if optional {
            name.pop();
        }
        fields.push(Field {
            name,
            ty: parse_type(rest, known),
            optional,
        });
    }
    Ts::Object(fields)
}

fn load_ts_types(dir: &Path) -> BTreeMap<String, Ts> {
    let mut names = BTreeMap::new();
    let mut raw = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("读 api-types 目录").flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "ts") {
            continue;
        }
        let text = strip_comments(&std::fs::read_to_string(&path).unwrap());
        let Some(at) = text.find("export type ") else {
            continue;
        };
        let rest = &text[at + "export type ".len()..];
        let Some((name, body)) = rest.split_once('=') else {
            continue;
        };
        let name = name.trim().to_string();
        let body = body.trim().trim_end_matches(';');
        names.insert(name.clone(), ());
        raw.insert(name, body.to_string());
    }
    let mut out = BTreeMap::new();
    for (name, body) in raw {
        out.insert(name, parse_body(&body, &names));
    }
    out
}

fn to_schema(ty: &Ts) -> Value {
    match ty {
        Ts::Str => json!({"type": "string"}),
        Ts::Num => json!({"type": "number"}),
        Ts::Bool => json!({"type": "boolean"}),
        Ts::Null => json!({"type": "null"}),
        Ts::Literal(value) => json!({"type": "string", "enum": [value]}),
        Ts::AnyObject => json!({"type": "object", "additionalProperties": true}),
        Ts::Ref(name) => json!({"$ref": format!("#/components/schemas/{name}")}),
        Ts::Array(inner) => json!({"type": "array", "items": to_schema(inner)}),
        Ts::Union(parts) => {
            let non_null: Vec<&Ts> = parts
                .iter()
                .filter(|part| !matches!(part, Ts::Null))
                .collect();
            let nullable = non_null.len() != parts.len();
            if non_null.len() == 1 {
                let mut schema = to_schema(non_null[0]);
                if nullable {
                    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
                        schema["type"] = json!([kind, "null"]);
                        return schema;
                    }
                    return json!({"anyOf": [schema, {"type": "null"}]});
                }
                return schema;
            }
            if non_null.iter().all(|part| matches!(part, Ts::Literal(_))) {
                let values: Vec<Value> = non_null
                    .iter()
                    .map(|part| match part {
                        Ts::Literal(value) => Value::String(value.clone()),
                        _ => unreachable!(),
                    })
                    .collect();
                let mut schema = json!({"type": "string", "enum": values});
                if nullable {
                    schema["type"] = json!(["string", "null"]);
                }
                return schema;
            }
            json!({"anyOf": non_null.iter().map(|part| to_schema(part)).collect::<Vec<_>>()})
        }
        Ts::Object(fields) => {
            let mut properties = Map::new();
            let mut required = Vec::new();
            for field in fields {
                let mut schema = to_schema(&field.ty);
                if !field.optional {
                    required.push(Value::String(field.name.clone()));
                } else if let Some(object) = schema.as_object_mut() {
                    if let Some(kind) = object.get("type").and_then(Value::as_str) {
                        object.insert("type".into(), json!([kind, "null"]));
                    }
                }
                properties.insert(field.name.clone(), schema);
            }
            let mut schema = Map::new();
            schema.insert("type".into(), json!("object"));
            if !required.is_empty() {
                schema.insert("required".into(), Value::Array(required));
            }
            schema.insert("properties".into(), Value::Object(properties));
            Value::Object(schema)
        }
    }
}

fn routes() -> Vec<(String, String, String, String)> {
    let source =
        std::fs::read_to_string(root().join("src/routes/mod.rs")).expect("读 routes/mod.rs");
    let source = strip_comments(&source);
    let mut out = Vec::new();
    for chunk in source.split(".route(").skip(1) {
        let Some(open) = chunk.find('"') else {
            continue;
        };
        let after_open = &chunk[open + 1..];
        let Some(close) = after_open.find('"') else {
            continue;
        };
        let path = &after_open[..close];
        let rest = &after_open[close + 1..];
        for method in ["get", "post", "put", "patch", "delete"] {
            let needle = format!("{method}(");
            let Some(at) = rest.find(&needle) else {
                continue;
            };
            let after = &rest[at + needle.len()..];
            let Some(end) = after.find(')') else {
                continue;
            };
            let handler = after[..end].trim();
            if let Some((module, name)) = handler.split_once("::") {
                out.push((
                    path.to_string(),
                    method.to_uppercase(),
                    module.to_string(),
                    name.to_string(),
                ));
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResponseType {
    Json(String),
    NoContent,
}

fn handler_response_type(module: &str, handler: &str) -> Option<ResponseType> {
    let path = root().join("src/routes").join(format!("{module}.rs"));
    let source = strip_comments(&std::fs::read_to_string(&path).ok()?);
    let needle = format!("pub async fn {handler}(");
    let at = source.find(&needle)?;
    let after = &source[at..];
    let arrow = after.find("->")?;
    let body = &after[arrow..];
    let end = body.find('{')?;
    let signature = &body[..end];
    if signature.contains("StatusCode") && !signature.contains("Json<") {
        return Some(ResponseType::NoContent);
    }
    let inner = signature.split("Json<").nth(1)?;
    let mut depth = 0i32;
    let mut out = String::new();
    for ch in inner.chars() {
        match ch {
            '<' => {
                depth += 1;
                out.push(ch);
            }
            '>' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                out.push(ch);
            }
            c => out.push(c),
        }
    }
    Some(ResponseType::Json(out.trim().to_string()))
}

fn response_schema(inner: &str, known: &BTreeMap<String, Ts>) -> Option<Value> {
    let unqualified = |name: &str| -> String {
        name.trim()
            .rsplit("::")
            .next()
            .unwrap_or(name)
            .trim()
            .to_string()
    };
    if let Some(rest) = inner.strip_prefix("Vec<") {
        let name = unqualified(rest.trim_end_matches('>').trim());
        if known.contains_key(&name) {
            return Some(json!({
                "type": "array",
                "items": {"$ref": format!("#/components/schemas/{name}")}
            }));
        }
        return None;
    }
    let name = unqualified(inner);
    known
        .contains_key(&name)
        .then(|| json!({"$ref": format!("#/components/schemas/{name}")}))
}

fn generate() -> Value {
    let types = load_ts_types(&root().join("../admin/src/api-types"));
    let mut spec: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("openapi.json")).expect("读 openapi.json"),
    )
    .expect("openapi.json 是合法 JSON");

    let mut schemas = Map::new();
    for (name, ty) in &types {
        schemas.insert(name.clone(), to_schema(ty));
    }
    if let Some(existing) = spec["components"]["schemas"].as_object() {
        for (name, value) in existing {
            if !schemas.contains_key(name) {
                schemas.insert(name.clone(), value.clone());
            }
        }
    }
    spec["components"]["schemas"] = Value::Object(schemas);

    for (path, method, module, handler) in routes() {
        let Some(response_type) = handler_response_type(&module, &handler) else {
            continue;
        };
        let Some(operation) = spec["paths"]
            .get_mut(&path)
            .and_then(|entry| entry.get_mut(method.to_lowercase()))
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        let Some(responses) = operation
            .get_mut("responses")
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        match response_type {
            ResponseType::NoContent => {
                if responses.remove("200").is_some() {
                    responses.insert("204".into(), json!({"description": "成功，无响应体"}));
                    let mut ordered = Map::new();
                    let mut keys: Vec<String> = responses.keys().cloned().collect();
                    keys.sort();
                    for key in keys {
                        ordered.insert(key.clone(), responses[&key].clone());
                    }
                    *responses = ordered;
                }
            }
            ResponseType::Json(inner) => {
                let Some(schema) = response_schema(&inner, &types) else {
                    continue;
                };
                let status = if responses.contains_key("202") {
                    "202"
                } else if responses.contains_key("201") {
                    "201"
                } else {
                    "200"
                };
                let Some(ok) = responses.get_mut(status).and_then(Value::as_object_mut) else {
                    continue;
                };
                ok.insert(
                    "content".into(),
                    json!({"application/json": {"schema": schema}}),
                );
            }
        }
    }
    spec
}

fn render(spec: &Value) -> String {
    let mut text = serde_json::to_string_pretty(spec).expect("序列化 openapi.json");
    text.push('\n');
    text
}

#[test]
fn openapi_response_schemas_are_up_to_date() {
    let spec = generate();
    let rendered = render(&spec);
    let path = root().join("openapi.json");
    if std::env::var("UPDATE_OPENAPI").is_ok() {
        std::fs::write(&path, &rendered).expect("写 openapi.json");
        return;
    }
    let current = std::fs::read_to_string(&path).expect("读 openapi.json");
    assert!(
        current == rendered,
        "openapi.json 与生成的响应 schema 不一致——跑 `UPDATE_OPENAPI=1 cargo test --test openapi_schema` 重新生成"
    );
}

#[test]
fn every_schema_reference_resolves() {
    let spec = generate();
    let schemas = spec["components"]["schemas"]
        .as_object()
        .expect("components.schemas");
    let mut missing = Vec::new();
    fn walk(value: &Value, schemas: &Map<String, Value>, missing: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref") {
                    if let Some(name) = reference.strip_prefix("#/components/schemas/") {
                        if !schemas.contains_key(name) {
                            missing.push(name.to_string());
                        }
                    }
                }
                for (_, child) in map {
                    walk(child, schemas, missing);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, schemas, missing);
                }
            }
            _ => {}
        }
    }
    walk(&spec, schemas, &mut missing);
    assert!(missing.is_empty(), "悬空的 $ref: {missing:?}");
}

#[test]
fn key_endpoints_have_response_schemas() {
    let spec = generate();
    let conversation = "/v1/conversations/{conversation_id}";
    let direct = &spec["paths"][format!("{conversation}/turns")]["post"]["responses"];
    assert_eq!(
        direct["202"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/TurnResponse"
    );
    assert!(direct["409"].is_object());
    assert!(direct["429"].is_object());
    for (suffix, method) in [
        ("", "get"),
        ("", "post"),
        ("", "delete"),
        ("/{item_id}", "patch"),
        ("/{item_id}", "delete"),
        ("/pause", "post"),
        ("/resume", "post"),
        ("/reorder", "post"),
    ] {
        let op = &spec["paths"][format!("{conversation}/queue{suffix}")][method];
        assert_eq!(
            op["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/QueueResponse"
        );
    }
    let cases = [
        (
            "/v1/drafts/resolve",
            "post",
            "#/components/schemas/DraftStatus",
        ),
        (
            "/v1/teams/{team_id}",
            "get",
            "#/components/schemas/TeamPage",
        ),
        ("/v1/teams/{team_id}", "put", "#/components/schemas/BotTeam"),
        (
            "/v1/conversations/{conversation_id}/branch-preview",
            "get",
            "#/components/schemas/BranchPreview",
        ),
        (
            "/v1/snapshots/{snapshot_id}/restore-preview",
            "get",
            "#/components/schemas/RecoveryPlan",
        ),
        (
            "/v1/snapshots/{snapshot_id}/restore",
            "post",
            "#/components/schemas/RecoveryReceipt",
        ),
        (
            "/v1/snapshots/{snapshot_id}/restore-prepare",
            "post",
            "#/components/schemas/RecoveryReceipt",
        ),
        (
            "/v1/snapshots/recoveries",
            "get",
            "#/components/schemas/RecoveryHistory",
        ),
        (
            "/v1/turns/{turn_id}/pause",
            "post",
            "#/components/schemas/TurnResponse",
        ),
        (
            "/v1/turns/{turn_id}/resume",
            "post",
            "#/components/schemas/TurnResponse",
        ),
        (
            "/v1/turns/{turn_id}/side",
            "get",
            "#/components/schemas/SidePage",
        ),
        (
            "/v1/turns/{turn_id}/review",
            "get",
            "#/components/schemas/TaskReview",
        ),
        (
            "/v1/turns/{turn_id}/review/files/{key}",
            "get",
            "#/components/schemas/ReviewText",
        ),
        (
            "/v1/turns/{turn_id}/review/accept",
            "post",
            "#/components/schemas/TaskReview",
        ),
        (
            "/v1/turns/{turn_id}/review/withdraw",
            "post",
            "#/components/schemas/TaskReview",
        ),
        (
            "/v1/turns/{turn_id}/instructions",
            "post",
            "#/components/schemas/TurnInstruction",
        ),
        (
            "/v1/turns/{turn_id}/instructions",
            "get",
            "#/components/schemas/InstructionPage",
        ),
        (
            "/v1/conversations/{conversation_id}/instructions",
            "get",
            "#/components/schemas/InstructionPage",
        ),
        (
            "/v1/turns/{turn_id}/execution",
            "get",
            "#/components/schemas/ExecutionDetail",
        ),
        (
            "/v1/executions",
            "get",
            "#/components/schemas/ExecutionPage",
        ),
        (
            "/v1/executions/decisions",
            "get",
            "#/components/schemas/DecisionPage",
        ),
        (
            "/v1/turns/{turn_id}",
            "get",
            "#/components/schemas/TurnResponse",
        ),
        (
            "/v1/notifications",
            "get",
            "#/components/schemas/NotificationList",
        ),
    ];
    for (path, method, expected) in cases {
        let schema = &spec["paths"][path][method]["responses"]["200"]["content"]["application/json"]
            ["schema"];
        let reference = schema["$ref"].as_str().unwrap_or_default();
        assert_eq!(
            reference, expected,
            "{method} {path} 的 200 响应 schema 应指向 {expected}，实际 {schema}"
        );
    }
    for (suffix, name) in [("side", "SideAnswer"), ("review/revise", "ReviewLink")] {
        let path = format!("/v1/turns/{{turn_id}}/{suffix}");
        assert_eq!(
            spec["paths"][&path]["post"]["responses"]["202"]["content"]["application/json"]["schema"]
                ["$ref"],
            format!("#/components/schemas/{name}")
        );
    }
    let bots = &spec["paths"]["/v1/bots"]["get"]["responses"]["200"]["content"]["application/json"]
        ["schema"];
    assert_eq!(bots["type"], "array", "{bots}");
    assert_eq!(
        bots["items"]["$ref"], "#/components/schemas/BotResponse",
        "{bots}"
    );

    let mut with_schema = 0;
    let mut total = 0;
    for operations in spec["paths"].as_object().expect("paths").values() {
        for operation in operations.as_object().expect("operations").values() {
            let Some(ok) = operation["responses"]["200"].as_object() else {
                continue;
            };
            total += 1;
            if ok.get("content").is_some() {
                with_schema += 1;
            }
        }
    }
    assert!(
        with_schema * 3 > total,
        "{with_schema}/{total} 个 200 响应有 schema——低于一半说明映射失效了"
    );
}
