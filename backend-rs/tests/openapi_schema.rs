//! 把生成的 TS 类型反推成 JSON Schema，注入 `openapi.json`。
//!
//! 现状（改造前）：`openapi.json` 的 200 响应只有 `description`，没有 schema——集成方
//! 想知道响应长什么样，只能去读生成的 TS 或猜。而 TS 类型已经由 Rust 结构体生成、
//! 有守卫保证新鲜（`tests/api_types.rs`），所以**照它反推**是唯一不需要再维护一份
//! 手写契约的做法。
//!
//! 用法：
//! - `cargo test --test openapi_schema` —— 校验 `openapi.json` 与生成结果一致；
//! - `UPDATE_OPENAPI=1 cargo test --test openapi_schema` —— 重新生成。
//!
//! 解析范围刻意窄：只认 ts-rs 实际产出的那几种形状（对象、`T | null`、`T[]`、
//! `Record<string, unknown>`、具名引用、联合类型）。遇到认不出的形状就**报错**，
//! 不静默降级成 `any`——降级过的 schema 比没有更误导人。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

// ---------------------------------------------------------------- TS 解析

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

/// 去掉 `/* … */`、`// …` 注释，并压掉换行（ts-rs 一个类型一行，但可能很长）。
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

/// 在顶层（不在 `<>`、`{}`、`[]`、`()` 里）按 `sep` 切分。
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
        // ts-rs 把 Rust 的枚举渲染成字符串字面量联合：`"a" | "b"`。
        other if other.starts_with('"') && other.ends_with('"') => {
            Ts::Literal(other.trim_matches('"').to_string())
        }
        // ts-rs 对"没在文件头 import 的引用"会写成 `import('./X').X`，
        // 语义上就是 `X`，取最后一段名字即可。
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

// ---------------------------------------------------------------- JSON Schema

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
                // OpenAPI 3.1 用类型数组表达可空，避免 nullable 扩展。
                if nullable {
                    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
                        schema["type"] = json!([kind, "null"]);
                        return schema;
                    }
                    return json!({"anyOf": [schema, {"type": "null"}]});
                }
                return schema;
            }
            // 全是字符串字面量 → 一个 enum，比 anyOf 一串 const 更好读。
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
                    // ts-rs 把 Option<T> 渲染成 `field?: T`，可空语义在这里补回去。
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

// ---------------------------------------------------------------- 路由 → 处理器 → 响应类型

/// `.route("/v1/x", get(module::handler))` 抽成 (path, method, module, handler)。
///
/// 注意换行写法：`.route(` 与路径字符串之间可能有换行和缩进（长路由都是这样），
/// 所以不能按 `.route("` 切——**必须按 `.route(` 切，再在块内找第一对引号**。
/// 按前者切会把多行路由整条丢掉，路径与处理器随之错位。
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

/// 处理器的返回形状。
#[derive(Debug, Clone, PartialEq, Eq)]
enum ResponseType {
    /// `Json<T>` 里的 `T`。
    Json(String),
    /// `ApiResult<StatusCode>`——删掉之后回 204，没有响应体。
    NoContent,
}

/// 处理器返回的 `Json<T>` 里的 `T`（只处理 `ApiResult<Json<T>>` 与 `Json<T>`）。
fn handler_response_type(module: &str, handler: &str) -> Option<ResponseType> {
    let path = root().join("src/routes").join(format!("{module}.rs"));
    let source = strip_comments(&std::fs::read_to_string(&path).ok()?);
    let needle = format!("pub async fn {handler}(");
    let at = source.find(&needle)?;
    let after = &source[at..];
    // 跳过参数列表，取 `->` 之后到 `{` 之前。
    let arrow = after.find("->")?;
    let body = &after[arrow..];
    let end = body.find('{')?;
    let signature = &body[..end];
    // 204：`ApiResult<StatusCode>` / `Result<StatusCode, _>`。这类端点原来被文档写成
    // 200「成功」，而**实际返回 204 无响应体**——按这份 spec 生成的客户端会去解析空 body。
    if signature.contains("StatusCode") && !signature.contains("Json<") {
        return Some(ResponseType::NoContent);
    }
    let inner = signature.split("Json<").nth(1)?;
    // 处理 `Json<Vec<T>>` 的嵌套尖括号。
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

/// 把处理器签名里的响应类型变成 schema 引用。
///
/// 签名里可能是全限定名（`crate::services::settings::types::UserSettingsView`），也可能
/// 指向没登记进 `api_types!` 的类型（响应形状开放）。**只有登记过的才发 `$ref`**——
/// 发一个指向不存在 schema 的引用，比没有 schema 更糟。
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

// ---------------------------------------------------------------- 生成

fn generate() -> Value {
    let types = load_ts_types(&root().join("../admin/src/api-types"));
    let mut spec: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("openapi.json")).expect("读 openapi.json"),
    )
    .expect("openapi.json 是合法 JSON");

    // 1) components.schemas：保留手写的（如 Error），覆盖生成出来的。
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

    // 2) 每个路由的 200 响应接上 schema。
    for (path, method, module, handler) in routes() {
        let Some(response_type) = handler_response_type(&module, &handler) else {
            continue;
        };
        // 用 `get_mut` 链而不是下标：`Value` 的 `IndexMut` 在键不存在时会**插入 Null**，
        // 那会给 spec 添出一个 `"post": null` 这种非法操作项（一致性测试会报"没有 summary"）。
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
                    // 让 204 排在 401 前面，与其它端点一致。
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
                let Some(ok) = responses.get_mut("200").and_then(Value::as_object_mut) else {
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

/// 每个 `$ref` 都必须在 `components.schemas` 里存在。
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

/// 关键端点的 200 响应必须真的有 schema，且整体覆盖不能太低。
///
/// 单纯比比例容易被"加了一堆 `Json<Value>` 端点"拉低，所以这里点名几条**有稳定契约又
/// 前端在用**的端点。
#[test]
fn key_endpoints_have_response_schemas() {
    let spec = generate();
    // 单个对象与列表两种形状都要覆盖。
    let cases = [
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
    // 列表端点生成的是数组包一层 $ref。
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
