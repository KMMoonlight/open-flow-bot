//! A deliberately small JSON Schema validator for structured subagent output.
//!
//! Only a subset is supported. Schemas that use any other validation keyword
//! are rejected up front instead of being silently ignored, so a successful
//! validation never gives a false sense of conformance.
//!
//! Supported: boolean schemas, `type` (string or array of type names),
//! `enum`, `required`, `properties`, `additionalProperties` (boolean), and
//! `items`. Annotations such as `description`, `title`, `default`, `examples`,
//! `$schema` and `$id` are ignored.

use serde_json::Value;

/// Check that a schema only uses supported keywords and has the right shapes.
pub fn check_schema(schema: &Value) -> Result<(), String> {
    check_schema_at(schema, "$")
}

fn check_schema_at(schema: &Value, path: &str) -> Result<(), String> {
    match schema {
        Value::Bool(_) => Ok(()),
        Value::Object(map) => {
            for key in map.keys() {
                match key.as_str() {
                    "type"
                    | "properties"
                    | "required"
                    | "items"
                    | "enum"
                    | "additionalProperties" => {}
                    "description" | "title" | "default" | "examples" | "$schema" | "$id" => {}
                    other => {
                        return Err(format!(
                            "unsupported JSON Schema keyword `{other}` at {path}"
                        ));
                    }
                }
            }
            if let Some(kind) = map.get("type") {
                check_type(kind, path)?;
            }
            if let Some(required) = map.get("required") {
                let Some(items) = required.as_array() else {
                    return Err(format!("`required` at {path} must be an array"));
                };
                if items.iter().any(|item| !item.is_string()) {
                    return Err(format!("`required` at {path} must contain only strings"));
                }
            }
            if let Some(properties) = map.get("properties") {
                let Some(properties) = properties.as_object() else {
                    return Err(format!("`properties` at {path} must be an object"));
                };
                for (name, child) in properties {
                    check_schema_at(child, &format!("{path}.properties.{name}"))?;
                }
            }
            if let Some(items) = map.get("items") {
                check_schema_at(items, &format!("{path}.items"))?;
            }
            if let Some(enum_values) = map.get("enum") {
                let Some(values) = enum_values.as_array() else {
                    return Err(format!("`enum` at {path} must be an array"));
                };
                if values.is_empty() {
                    return Err(format!("`enum` at {path} must not be empty"));
                }
            }
            if let Some(additional) = map.get("additionalProperties") {
                if !additional.is_boolean() {
                    return Err(format!(
                        "`additionalProperties` at {path} must be a boolean"
                    ));
                }
            }
            Ok(())
        }
        _ => Err(format!("schema at {path} must be an object or boolean")),
    }
}

fn check_type(kind: &Value, path: &str) -> Result<(), String> {
    match kind {
        Value::String(name) => check_type_name(name, path),
        Value::Array(names) => {
            if names.is_empty() {
                return Err(format!("`type` at {path} must not be empty"));
            }
            for name in names {
                let Some(name) = name.as_str() else {
                    return Err(format!("`type` at {path} must contain only strings"));
                };
                check_type_name(name, path)?;
            }
            Ok(())
        }
        _ => Err(format!(
            "`type` at {path} must be a string or array of strings"
        )),
    }
}

fn check_type_name(name: &str, path: &str) -> Result<(), String> {
    if matches!(
        name,
        "object" | "array" | "string" | "number" | "integer" | "boolean" | "null"
    ) {
        Ok(())
    } else {
        Err(format!("unsupported type `{name}` at {path}"))
    }
}

/// Validate `value` against a schema that passed [`check_schema`].
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    validate_at(schema, value, "$")
}

fn validate_at(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    match schema {
        Value::Bool(true) => Ok(()),
        Value::Bool(false) => Err(format!("{path} is not allowed by the schema")),
        Value::Object(map) => {
            if let Some(enum_values) = map.get("enum").and_then(Value::as_array) {
                if !enum_values.contains(value) {
                    return Err(format!("{path} is not one of the allowed values"));
                }
            }
            if let Some(kind) = map.get("type") {
                let matches = match kind {
                    Value::String(name) => type_matches(name, value),
                    Value::Array(names) => names
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|name| type_matches(name, value)),
                    _ => false,
                };
                if !matches {
                    return Err(format!(
                        "{path} has the wrong type (expected {})",
                        describe_type(kind)
                    ));
                }
            }
            if let Some(object) = value.as_object() {
                if let Some(required) = map.get("required").and_then(Value::as_array) {
                    for name in required.iter().filter_map(Value::as_str) {
                        if !object.contains_key(name) {
                            return Err(format!("{path}.{name} is required"));
                        }
                    }
                }
                let properties = map.get("properties").and_then(Value::as_object);
                if let Some(properties) = properties {
                    for (name, child) in properties {
                        if let Some(child_value) = object.get(name) {
                            validate_at(child, child_value, &format!("{path}.{name}"))?;
                        }
                    }
                }
                if map.get("additionalProperties").and_then(Value::as_bool) == Some(false) {
                    for name in object.keys() {
                        if properties.is_none_or(|properties| !properties.contains_key(name)) {
                            return Err(format!("{path}.{name} is not an allowed property"));
                        }
                    }
                }
            }
            if let Some(items) = map.get("items") {
                if let Some(array) = value.as_array() {
                    for (index, item) in array.iter().enumerate() {
                        validate_at(items, item, &format!("{path}[{index}]"))?;
                    }
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn type_matches(name: &str, value: &Value) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => {
            value.as_i64().is_some()
                || value.as_u64().is_some()
                || value.as_f64().is_some_and(|number| number.fract() == 0.0)
        }
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    }
}

fn describe_type(kind: &Value) -> String {
    match kind {
        Value::String(name) => name.clone(),
        Value::Array(names) => names
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" or "),
        _ => "a valid type".into(),
    }
}

/// Pull a JSON value out of a model answer that may include prose or a
/// Markdown code fence. Returns the first complete JSON object/array.
pub fn extract_json(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    if let Ok(value) = serde_json::from_str(trimmed) {
        return Ok(value);
    }
    if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest);
        let rest = rest.strip_suffix("```").unwrap_or(rest).trim();
        if let Ok(value) = serde_json::from_str(rest) {
            return Ok(value);
        }
    }
    // Scan for a balanced object/array, ignoring braces inside strings.
    let bytes = trimmed.as_bytes();
    let start = trimmed
        .char_indices()
        .find(|(_, character)| matches!(character, '{' | '['))
        .map(|(index, _)| index)
        .ok_or_else(|| "output does not contain JSON".to_string())?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for index in start..bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let candidate = &trimmed[start..=index];
                    if let Ok(value) = serde_json::from_str(candidate) {
                        return Ok(value);
                    }
                }
            }
            _ => {}
        }
    }
    Err("output does not contain complete JSON".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_the_supported_subset() {
        let schema = json!({
            "type": "object",
            "required": ["answer", "items"],
            "additionalProperties": false,
            "properties": {
                "answer": {"type": "integer"},
                "label": {"type": ["string", "null"], "enum": ["ok", "no", null]},
                "items": {"type": "array", "items": {"type": "string"}}
            }
        });
        check_schema(&schema).unwrap();
        validate(
            &schema,
            &json!({"answer": 42, "items": ["a"], "label": "ok"}),
        )
        .unwrap();
        assert!(
            validate(&schema, &json!({"answer": 42, "items": ["a"], "extra": 1}))
                .unwrap_err()
                .contains("not an allowed property")
        );
        assert!(
            validate(&schema, &json!({"answer": "42", "items": ["a"]}))
                .unwrap_err()
                .contains("wrong type")
        );
        assert!(
            validate(&schema, &json!({"answer": 42}))
                .unwrap_err()
                .contains("items is required")
        );
        assert!(
            validate(&schema, &json!({"answer": 42, "items": [1]}))
                .unwrap_err()
                .contains("$.items[0]")
        );
        assert!(
            validate(
                &schema,
                &json!({"answer": 42, "items": ["a"], "label": "maybe"})
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_unsupported_schema_keywords() {
        let error = check_schema(&json!({
            "type": "object",
            "properties": {"name": {"type": "string", "pattern": "^x$"}}
        }))
        .unwrap_err();
        assert!(
            error.contains("unsupported JSON Schema keyword `pattern`"),
            "{error}"
        );
        assert!(check_schema(&json!({"type": "object", "oneOf": []})).is_err());
        assert!(check_schema(&json!({"type": "date"})).is_err());
        assert!(check_schema(&json!({"additionalProperties": {"type": "string"}})).is_err());
        check_schema(&json!(true)).unwrap();
        check_schema(&json!(false)).unwrap();
    }

    #[test]
    fn extracts_json_from_prose_and_fences() {
        assert_eq!(extract_json("{\"a\": 1}").unwrap(), json!({"a": 1}));
        assert_eq!(
            extract_json("result:\n```json\n{\"a\": \"}\"}\n```").unwrap(),
            json!({"a": "}"})
        );
        assert_eq!(
            extract_json("Here you go: {\"a\": [1, 2]} thanks").unwrap(),
            json!({"a": [1, 2]})
        );
        assert!(extract_json("no json here").is_err());
        assert!(extract_json("{\"a\": ").is_err());
    }
}
