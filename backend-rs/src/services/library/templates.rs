use super::*;
use crate::services::boards::evidence;
use std::{collections::BTreeSet, fs};

#[derive(PartialEq)]
enum Operation {
    MergeRows,
    Headings,
    DatedLinks,
}

pub(super) struct Recipe {
    operation: Operation,
    pub accept: &'static str,
    pub output: &'static str,
}

impl Recipe {
    pub fn multiple(&self) -> bool {
        self.operation == Operation::MergeRows
    }
}

pub(super) fn recipe(kind: &str) -> ApiResult<Recipe> {
    let (operation, accept, output) = match kind {
        "csv" => (Operation::MergeRows, ".csv", "merged.csv"),
        "project" => (Operation::Headings, ".md", "inspection.md"),
        "records" | "weekly" => (Operation::DatedLinks, ".csv", "records.md"),
        _ => return Err(bad("请检查技能的文件处理方式")),
    };
    Ok(Recipe {
        operation,
        accept,
        output,
    })
}

pub(super) fn draft(
    kind: &str,
    save: bool,
    target: Option<usize>,
    origin: String,
) -> ApiResult<SkillManifest> {
    let spec = recipe(kind)?;
    let (input, action, check) = match spec.operation {
        Operation::MergeRows => (
            "2 至 8 份同表头 CSV",
            "按完整行合并去重",
            "核对表头、行数和首次出现顺序",
        ),
        Operation::Headings => (
            "一份 Markdown 文档",
            "定位标题、安装、运行和测试章节",
            "列出命中行号和缺失章节",
        ),
        Operation::DatedLinks => (
            "一份含日期、标题、链接的 CSV",
            "按日期整理记录并按链接去重",
            "核对日期范围、记录数和来源",
        ),
    };
    let title = format!("{origin} · {action}");
    let name = format!("delivery-{kind}-{}", &uuid()[..8]);
    let content = format!(
        "---\nname: {name}\ndescription: {title}\nmetadata:\n  version: \"1\"\n---\n\n# {title}\n\n## 输入\n{input}\n\n## 步骤\n{action}。保留原件，逐项复核交付结果。\n{DISPLAY}\n\n## 示例\n{}\n\n## 核验\n{check}。\n",
        spec.output
    );
    let mut manifest = SkillManifest {
        kind: kind.into(),
        multiple: spec.multiple(),
        accept: spec.accept.into(),
        output: spec.output.into(),
        name,
        description: title.clone(),
        title,
        input: input.into(),
        example: spec.output.into(),
        check: check.into(),
        tools: vec!["skill_view".into(), "read_file".into()],
        save: false,
        target: None,
        origin,
        digest: String::new(),
        content,
        created_at: db::now_iso(),
    };
    render(&mut manifest, save, target, 1)?;
    Ok(manifest)
}

pub(super) fn revise(
    previous: &SkillManifest,
    save: bool,
    target: Option<usize>,
    version: i64,
) -> ApiResult<SkillManifest> {
    let spec = recipe(&previous.kind)?;
    let mut m = previous.clone();
    m.multiple = spec.multiple();
    m.accept = spec.accept.into();
    m.output = spec.output.into();
    render(&mut m, save, target, version)?;
    Ok(m)
}

const DISPLAY: &str = "在对话中展示结果与核验依据。";
const SAVE: &str = "按本次任务指定的文件名保存副本，附上核验结果。";

fn render(m: &mut SkillManifest, save: bool, target: Option<usize>, version: i64) -> ApiResult<()> {
    if target.is_some_and(|v| !m.multiple || !(1..=5000).contains(&v)) {
        return Err(bad("请为表格填写 1 至 5000 的目标行数"));
    }
    m.save = save;
    m.tools.retain(|t| t != "write_file");
    if save {
        m.tools.push("write_file".into());
    }
    let prior_check = format!("{}。", m.check);
    if let Some(n) = m.target
        && let Some(check) = m.check.strip_suffix(&format!("，目标 {n} 条数据"))
    {
        m.check = check.to_string();
    }
    m.target = target;
    if let Some(n) = target {
        m.check.push_str(&format!("，目标 {n} 条数据"));
    }
    let mut content = String::new();
    for line in m.content.lines().take_while(|line| *line != "## 所需工具") {
        match line {
            DISPLAY | SAVE => content.push_str(if save { SAVE } else { DISPLAY }),
            line if line.starts_with("  version:") => {
                content.push_str(&format!("  version: \"{version}\""))
            }
            line if line == prior_check => content.push_str(&format!("{}。", m.check)),
            _ => content.push_str(line),
        }
        content.push('\n');
    }
    content.truncate(content.trim_end().len());
    content.push_str(&format!("\n\n## 所需工具\n{}\n", m.tools.join(", ")));
    m.content = content;
    m.digest = digest(&m.content);
    m.created_at = db::now_iso();
    Ok(())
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
fn headings(input: &str, title: &str) -> (String, String) {
    let sections: [(&str, &[&str]); 4] = [
        ("项目标题", &["# "]),
        ("安装", &["安装", "install", "setup"]),
        ("运行", &["运行", "启动", "start", "run"]),
        ("测试", &["测试", "test"]),
    ];
    let mut body = format!("# {title}\n\n");
    let mut n = 0;
    for (label, keys) in &sections {
        let line = input.lines().position(|l| {
            l.trim_start().starts_with('#') && keys.iter().any(|k| l.to_lowercase().contains(*k))
        });
        if let Some(i) = line {
            n += 1;
            body += &format!("- {label} · 第 {} 行\n", i + 1);
        } else {
            body += &format!("- 待补充{label}章节\n");
        }
    }
    (body, format!("已定位 {n} / {} 项说明", sections.len()))
}
fn dated_links(input: &str, title: &str) -> ApiResult<(String, String)> {
    let columns = ["日期", "标题", "链接"];
    let rows = evidence::records(input).map_err(|e| bad(&e))?;
    if rows[0] != columns {
        return Err(bad(&format!("请按 {} 整理表头", columns.join(","))));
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
        (Operation::Headings, [input]) => headings(input, &m.title),
        (Operation::DatedLinks, [input]) => dated_links(input, &m.title)?,
        _ => return Err(bad("请根据技能的输入说明选择文件")),
    };
    if body.len() > 1024 * 1024 {
        return Err(bad("请分批处理，每批输出至多 1 MB"));
    }
    Ok(SkillOutput {
        name: spec.output.into(),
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
    let data = match spec.operation {
        Operation::MergeRows => {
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
        }
        Operation::Headings => vec!["# 示例\n## 安装\n## 运行\n## 测试".into()],
        Operation::DatedLinks => vec!["日期,标题,链接\n2026-01-01,记录,https://example.org/1\n2026-01-01,记录,https://example.org/1".into()],
    };
    let mut files = vec![];
    for (i, body) in data.into_iter().enumerate() {
        let path = tmp.path().join(i.to_string());
        fs::write(&path, body).map_err(ApiError::internal)?;
        files.push(fs::read_to_string(path).map_err(ApiError::internal)?);
    }
    let output = run(m, &files)?;
    let ok = match spec.operation {
        Operation::MergeRows => {
            evidence::records(&output.body).is_ok_and(|rows| rows.len() == target + 1)
        }
        Operation::Headings => output.result.contains("4 / 4"),
        Operation::DatedLinks => output.body.matches("https://example.org/1").count() == 1,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_versions_keep_source_and_replace_checks() {
        let first = draft("csv", true, Some(5), "已验收任务板 · 2 步".into()).unwrap();
        assert!(first.content.contains(&first.origin));
        assert!(first.content.contains(SAVE));
        assert!(first.content.contains("目标 5 条数据"));
        assert!(first.tools.iter().any(|t| t == "write_file"));
        let second = revise(&first, false, Some(2), 2).unwrap();
        assert_eq!(first.name, second.name);
        assert!(!second.content.contains("目标 5 条数据"));
        assert!(second.content.contains("目标 2 条数据"));
        assert!(!second.content.contains(SAVE));
        assert!(!second.content.contains("write_file"));
        assert!(second.content.contains(DISPLAY));
        assert_eq!(second.digest, digest(&second.content));
        let third = revise(&second, true, None, 3).unwrap();
        assert_eq!(third.content.matches("## 所需工具").count(), 1);
        assert!(!third.content.contains("条数据"));
        assert!(third.content.contains("version: \"3\""));
        assert!(revise(&third, true, Some(5001), 4).is_err());
        assert!(draft("project", false, Some(2), "已验收任务".into()).is_err());
    }
}
