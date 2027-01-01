use serde_yaml_ng::{Mapping, Value};

pub(super) fn split(raw: &str) -> Result<(&str, &str), String> {
    let raw = raw.trim_start_matches('\u{feff}');
    let rest = raw
        .strip_prefix("---\n")
        .or_else(|| raw.strip_prefix("---\r\n"))
        .ok_or("请在 SKILL.md 开头用 --- 包围 name 和 description")?;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Ok((&rest[..offset], &rest[offset + line.len()..]));
        }
        if line.contains('\0') {
            return Err("请检查 SKILL.md 开头的 YAML 格式".into());
        }
        offset += line.len();
        if offset > 16384 {
            return Err("请将技能的 YAML 头部缩短至 16 KB 以内".into());
        }
    }
    Err("请检查 SKILL.md 的 YAML 头部和结束分隔线".into())
}

pub(super) fn validate_body(body: &str) -> Result<(), String> {
    if body.trim().is_empty() || body.chars().count() > 100_000 || body.contains('\0') {
        return Err("请填写 1 至 100000 字的技能正文".into());
    }
    Ok(())
}

pub(super) fn validate_description(description: &str) -> Result<(), String> {
    if description.is_empty() || description.chars().count() > 1024 || description.contains('\0') {
        return Err("请在 SKILL.md 中填写 1 至 1024 字的 description".into());
    }
    Ok(())
}

fn parse_header(head: &str) -> Result<Mapping, String> {
    serde_yaml_ng::from_str(head).map_err(|_| "请检查 SKILL.md 开头的 YAML 格式".into())
}

pub(super) fn stored_header(head: &str) -> Mapping {
    let mut header = parse_header(head).unwrap_or_default();
    for line in head.lines() {
        if let Some(text) = line.strip_prefix("description:") {
            let text = text.trim();
            if !header.get("description").is_some_and(Value::is_string)
                || (!text.starts_with(['\'', '"']) && text.contains(" #"))
            {
                header.insert("description".into(), text.trim_matches(['\'', '"']).into());
            }
        }
        if let Some(value) = line.strip_prefix("pinned:") {
            header.entry("pinned".into()).or_insert(value.trim().into());
        }
    }
    header
}

fn single_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

pub(super) fn field(header: &Mapping, key: &str) -> String {
    match header.get(key) {
        Some(Value::String(value)) => single_line(value),
        Some(Value::Number(value)) => value.to_string(),
        _ => String::new(),
    }
}

pub(super) fn pinned(header: &Mapping) -> Option<bool> {
    header.get("pinned").map(|v| {
        v.as_bool().unwrap_or_else(|| {
            matches!(
                field(header, "pinned").to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on"
            )
        })
    })
}

pub(super) fn render(
    name: &str,
    description: &str,
    content: &str,
    pin: Option<bool>,
    previous: Option<Mapping>,
) -> Result<String, String> {
    let mut description = single_line(description);
    let content = content.trim_start_matches('\u{feff}');
    let mut header = previous.unwrap_or_default();
    let mut pin = pin.or_else(|| pinned(&header));
    let body = if content.lines().next() == Some("---") {
        let (head, body) = split(content)?;
        let imported = parse_header(head)?;
        if field(&imported, "name") != name {
            return Err("请让 SKILL.md 的 name 与技能名称一致".into());
        }
        let imported_description = field(&imported, "description");
        validate_description(&imported_description)?;
        if !description.is_empty() && description != imported_description {
            return Err("请让 SKILL.md 的 description 与技能描述一致".into());
        }
        description = imported_description;
        if let Some(value) = imported.get("compatibility") {
            let s = value.as_str().unwrap_or_default().trim();
            if s.is_empty() || s.chars().count() > 500 {
                return Err("请在 compatibility 中填写 1 至 500 字的环境要求".into());
            }
        }
        if imported.get("metadata").is_some_and(|m| !m.is_mapping()) {
            return Err("请用键值对填写 metadata".into());
        }
        if imported.get("pinned").is_some_and(|v| !v.is_bool()) {
            return Err("请将 pinned 设为 true 或 false".into());
        }
        pin = pin.or_else(|| pinned(&imported));
        header = imported;
        body
    } else {
        content
    };
    validate_description(&description)?;
    validate_body(body)?;
    header.insert("name".into(), name.into());
    header.insert("description".into(), description.into());
    if pin.unwrap_or_default() {
        header.insert("pinned".into(), true.into());
    } else {
        header.remove("pinned");
    }
    let head = serde_yaml_ng::to_string(&header).map_err(|_| "请检查技能的 YAML 头部")?;
    if head.len() > 16384 {
        return Err("请将技能的 YAML 头部缩短至 16 KB 以内".into());
    }
    Ok(format!("---\n{head}---\n\n{}\n", body.trim()))
}
