use super::*;
use crate::services::boards::evidence;
use std::{collections::BTreeSet, fs};

const PACKAGES: &[&str] = &[
    include_str!("catalog/csv/SKILL.md"),
    include_str!("catalog/project/SKILL.md"),
    include_str!("catalog/records/SKILL.md"),
];

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    MergeRows,
    Headings,
    DatedLinks,
}

#[derive(Deserialize)]
pub(super) struct Recipe {
    operation: Operation,
    pub accept: String,
    pub output: String,
    #[serde(default)]
    headings: Vec<(String, Vec<String>)>,
    #[serde(default)]
    columns: Vec<String>,
    #[serde(default)]
    sample: String,
    #[serde(default)]
    expected: String,
}
impl Recipe {
    pub fn multiple(&self) -> bool {
        self.operation == Operation::MergeRows
    }
}

fn field<'a>(document: &'a str, key: &str) -> ApiResult<&'a str> {
    document
        .split_once(key)
        .and_then(|(_, v)| v.lines().next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("请检查技能说明"))
}

fn package(kind: &str) -> ApiResult<&'static str> {
    PACKAGES
        .iter()
        .copied()
        .find(|s| {
            field(s, "name: wency-").ok() == Some(kind) || field(s, "legacy: ").ok() == Some(kind)
        })
        .ok_or_else(|| bad("请选择目录中的技能"))
}

pub(super) fn recipe(kind: &str) -> ApiResult<Recipe> {
    serde_json::from_str(field(package(kind)?, "metadata: ")?).map_err(ApiError::internal)
}

pub(crate) fn catalog() -> ApiResult<Vec<SkillManifest>> {
    PACKAGES
        .iter()
        .map(|doc| {
            let kind = field(doc, "name: wency-")?;
            compile(kind, recipe(kind)?.multiple(), None, "可信目录".into(), 1)
        })
        .collect()
}

pub(super) fn compile(
    kind: &str,
    save: bool,
    target: Option<usize>,
    origin: String,
    version: i64,
) -> ApiResult<SkillManifest> {
    let mut tools = vec!["skill_view".into(), "read_file".into()];
    let doc = package(kind)?;
    let spec = recipe(kind)?;
    let title = field(doc, "\n# ")?;
    let description = field(doc, "description: ")?;
    let input = field(doc, "## 输入\n")?;
    let example = field(doc, "## 示例\n")?;
    let check = field(doc, "## 核验\n")?;
    let steps = doc
        .split_once("## 步骤\n")
        .and_then(|(_, section)| section.split_once("\n## "))
        .map(|(steps, _)| steps.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("请补充技能步骤"))?;
    if target.is_some_and(|v| !spec.multiple() || !(1..=5000).contains(&v)) {
        return Err(bad("请为表格填写 1 至 5000 的目标行数"));
    }
    if save {
        tools.push("write_file".into());
    }
    let destination = if save {
        "按本次任务指定的文件名保存副本，附上核验结果。"
    } else {
        "在对话中展示结果与核验依据。"
    };
    let condition = target
        .map(|n| format!("，目标 {n} 条数据"))
        .unwrap_or_default();
    let name = format!("wency-{kind}");
    let workflow = if origin.starts_with("已验收任务板") {
        "\n## 交付流程\n先交付副本，再独立对照原始输入逐项复核。记录差异并修正后复验。\n"
    } else if origin.starts_with("已验收任务") {
        "\n## 交付流程\n保留原件，汇总本次产物、版本与检查结果，交给用户确认。\n"
    } else {
        ""
    };
    let content = format!(
        "---\nname: {name}\ndescription: {description}\nmetadata:\n  version: \"{version}\"\n  maintainer: Wency\n---\n\n# {title}\n\n## 输入\n{input}\n\n## 步骤\n{steps}\n{destination}\n\n## 示例\n{example}\n\n## 核验\n{check}{condition}。\n{workflow}\n## 所需工具\n{}\n",
        tools.join(", ")
    );
    Ok(SkillManifest {
        kind: kind.into(),
        multiple: spec.multiple(),
        accept: spec.accept,
        output: spec.output,
        title: title.into(),
        name,
        description: description.into(),
        input: input.into(),
        example: example.into(),
        check: format!("{check}{condition}"),
        tools,
        save,
        target,
        origin,
        digest: digest(&content),
        content,
        created_at: db::now_iso(),
    })
}
fn plain(cell: &str) -> String {
    if cell
        .trim_start_matches(|ch: char| ch.is_whitespace() || ch.is_control() || ch == '\u{feff}')
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        && !cell.parse::<f64>().is_ok_and(f64::is_finite)
    {
        format!("'{cell}")
    } else {
        cell.into()
    }
}
fn csv_bytes(w: csv::Writer<Vec<u8>>) -> ApiResult<String> {
    String::from_utf8(w.into_inner().map_err(ApiError::internal)?).map_err(ApiError::internal)
}
fn merge(files: &[String], target: Option<usize>) -> ApiResult<(String, String)> {
    if !(2..=8).contains(&files.len()) {
        return Err(bad("请选择 2 至 8 份 CSV"));
    }
    let mut headers = None;
    let mut seen = BTreeSet::new();
    let mut out = csv::Writer::from_writer(Vec::new());
    let mut normalized = vec![];
    for input in files {
        let mut writer = csv::Writer::from_writer(Vec::new());
        let rows = evidence::records(input).map_err(|e| bad(&e))?;
        if headers.as_ref().is_some_and(|v| v != &rows[0]) {
            return Err(bad("请核对表头字段和顺序"));
        }
        for (index, raw) in rows.into_iter().enumerate() {
            let row: Vec<_> = raw.iter().map(|s| plain(s)).collect();
            writer.write_record(&row).map_err(ApiError::internal)?;
            if index == 0 {
                if headers.is_some() {
                    continue;
                }
                headers = Some(raw);
            } else if !seen.insert(row.clone()) {
                continue;
            }
            if seen.len() > 5000 {
                return Err(bad("请分批合并，每次输出至多 5000 条"));
            }
            out.write_record(row).map_err(ApiError::internal)?;
        }
        normalized.push(csv_bytes(writer)?);
    }
    let output = csv_bytes(out)?;
    let check = evidence::compare(&normalized, &output, target).map_err(|e| bad(&e))?;
    Ok((output, check))
}
fn headings(input: &str, title: &str, spec: &Recipe) -> (String, String) {
    let mut body = format!("# {title}\n\n");
    let mut n = 0;
    for (label, keys) in &spec.headings {
        let line = input.lines().position(|l| {
            l.trim_start().starts_with('#')
                && keys.iter().any(|k| l.to_lowercase().contains(k.as_str()))
        });
        if let Some(i) = line {
            n += 1;
            body += &format!("- {label} · 第 {} 行\n", i + 1);
        } else {
            body += &format!("- 待补充{label}章节\n");
        }
    }
    (body, format!("已定位 {n} / {} 项说明", spec.headings.len()))
}
fn dated_links(input: &str, title: &str, spec: &Recipe) -> ApiResult<(String, String)> {
    let rows = evidence::records(input).map_err(|e| bad(&e))?;
    if rows[0] != spec.columns || rows[0].len() != 3 {
        return Err(bad(&format!("请按 {} 整理表头", spec.columns.join(","))));
    }
    let mut seen = BTreeSet::new();
    let mut entries = vec![];
    for row in rows.into_iter().skip(1) {
        let date = chrono::NaiveDate::parse_from_str(&row[0], "%Y-%m-%d")
            .map_err(|_| bad("请核对日期"))?;
        let url = reqwest::Url::parse(&row[2]).map_err(|_| bad("请核对来源链接"))?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || row[1].trim().is_empty()
        {
            return Err(bad("请填写标题和 HTTPS 来源链接"));
        }
        if seen.insert(url.clone()) {
            let title = row[1].replace(
                ['\n', '\r', '<', '>', '[', ']', '(', ')', '\\', '*', '`'],
                " ",
            );
            entries.push((date, format!("- {date} {title} <{url}>\n")));
        }
    }
    entries.sort_by_key(|row| row.0);
    let summary = format!(
        "{} 至 {} · {} 条记录",
        entries[0].0,
        entries.last().unwrap().0,
        entries.len()
    );
    let mut body = format!("# {title}\n\n{summary}\n\n");
    for (_, line) in entries {
        body += &line
    }
    Ok((body, summary))
}
pub(super) fn run(m: &SkillManifest, files: &[String]) -> ApiResult<SkillOutput> {
    let spec = recipe(&m.kind)?;
    let (body, result) = match (&spec.operation, files) {
        (Operation::MergeRows, _) => merge(files, m.target)?,
        (Operation::Headings, [input]) => headings(input, &m.title, &spec),
        (Operation::DatedLinks, [input]) => dated_links(input, &m.title, &spec)?,
        _ => return Err(bad("请根据模板的输入说明选择文件")),
    };
    if body.len() > 1024 * 1024 {
        return Err(bad("请分批处理，每批输出至多 1 MB"));
    }
    Ok(SkillOutput {
        name: spec.output,
        digest: digest(&body),
        body,
        result,
    })
}
pub(super) fn trial(m: &SkillManifest) -> ApiResult<String> {
    let tmp = tempfile::Builder::new()
        .prefix("wency-skill-")
        .tempdir()
        .map_err(ApiError::internal)?;
    let target = m.target.unwrap_or(5);
    let spec = recipe(&m.kind)?;
    let data = if spec.multiple() {
        let mut a = String::from("id,名称\n");
        let mut b = a.clone();
        for i in 1..=target {
            let line = format!("{i},\"项目,{i}\"\n");
            if i <= (target / 2 + 1) {
                a += &line;
            }
            if i > target / 2 {
                b += &line;
            }
        }
        vec![a, b]
    } else {
        vec![spec.sample.clone()]
    };
    let mut files = vec![];
    for (i, body) in data.into_iter().enumerate() {
        let path = tmp.path().join(i.to_string());
        fs::write(&path, body).map_err(ApiError::internal)?;
        files.push(fs::read_to_string(path).map_err(ApiError::internal)?);
    }
    let output = run(m, &files)?;
    let ok = if spec.multiple() {
        evidence::records(&output.body).is_ok_and(|rows| rows.len() == target + 1)
    } else {
        output.result.contains(&spec.expected) || output.body.matches(&spec.expected).count() == 1
    };
    if m.save {
        let path = tmp.path().join(&output.name);
        fs::write(&path, &output.body).map_err(ApiError::internal)?;
        if digest(fs::read(path).map_err(ApiError::internal)?) != output.digest {
            return Err(store::stale());
        }
    }
    if !ok {
        return Err(store::stale());
    }
    Ok(output.result)
}
