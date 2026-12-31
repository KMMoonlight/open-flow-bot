use super::*;
use crate::services::boards::evidence;
use std::{collections::BTreeSet, fs};

pub(super) const KINDS: [&str; 3] = ["csv", "project", "weekly"];
pub(super) fn compile(
    kind: &str,
    save: bool,
    target: Option<usize>,
    origin: String,
    version: i64,
) -> ApiResult<SkillManifest> {
    let mut tools = vec!["skill_view".into(), "read_file".into()];
    let (title, description, input, example, check, steps) = match kind {
        "csv" => (
            "合并 CSV",
            "合并多份表头一致的表格，按完整行去重，保留首次出现的顺序",
            "选择 2 至 8 份 UTF-8 CSV，第一行为相同表头，每份至多 5000 条记录",
            "两份各 3 条、重合 1 条的表格合并为 merged.csv，共 5 条记录",
            "核对表头、完整行内容、去重后行数和首次出现顺序",
            "按选择顺序解析 CSV 引号和换行。核对字段名和顺序。将公式文本按普通文本保存，按全部字段去重。输出一份带单个表头的 UTF-8 CSV。",
        ),
        "project" => (
            "项目巡检",
            "从 README 核对项目说明、启动和测试步骤",
            "选择一份项目说明 README.md，建议包含安装、运行与测试章节",
            "项目说明齐全，已找到安装、运行和测试步骤，共 4 项",
            "逐项列出命中的行号和待补充的章节",
            "读取说明文档，依次核对项目标题、安装、启动和测试章节。逐项列出证据行和补充建议，标明此次检查范围为说明文档。",
        ),
        "weekly" => (
            "周报草稿",
            "从选定的工作清单生成按日期排序的周报草稿",
            "选择一份 UTF-8 CSV，表头为 日期,标题,链接，日期格式为 YYYY-MM-DD，链接使用 HTTPS",
            "周报草稿含 3 条工作记录，每条附来源链接",
            "按链接去重，核对日期范围、记录数和每一条来源",
            "读取选定周期的工作记录。按日期和原始顺序整理，以链接为依据去重，写出周期、总数和带来源的逐条摘要。交给用户审阅。",
        ),
        _ => return Err(bad("请选择目录中的模板")),
    };
    if target.is_some_and(|v| kind != "csv" || !(1..=5000).contains(&v)) {
        return Err(bad("请为 CSV 填写 1 至 5000 的目标行数"));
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
fn inspect(input: &str) -> (String, String) {
    let mut body = String::from("# 项目说明巡检\n\n");
    let mut n = 0;
    for (label, keys) in [
        ("项目标题", &["# "][..]),
        ("安装", &["安装", "install", "setup"][..]),
        ("运行", &["运行", "启动", "start", "run"][..]),
        ("测试", &["测试", "test"][..]),
    ] {
        let line = input.lines().position(|l| {
            l.trim_start().starts_with('#') && keys.iter().any(|k| l.to_lowercase().contains(k))
        });
        if let Some(i) = line {
            n += 1;
            body += &format!("- {label} · 第 {} 行\n", i + 1);
        } else {
            body += &format!("- 待补充{label}章节\n");
        }
    }
    (body, format!("已定位 {n} / 4 项说明"))
}
fn weekly(input: &str) -> ApiResult<(String, String)> {
    let rows = evidence::records(input).map_err(|e| bad(&e))?;
    if rows[0] != ["日期", "标题", "链接"] {
        return Err(bad("请按 日期,标题,链接 整理表头"));
    }
    let mut seen = BTreeSet::new();
    let mut entries = vec![];
    for row in rows.into_iter().skip(1) {
        let date = chrono::NaiveDate::parse_from_str(&row[0], "%Y-%m-%d")
            .map_err(|_| bad("请核对日期"))?;
        let url = reqwest::Url::parse(&row[2]).map_err(|_| bad("请核对工作记录的链接"))?;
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
        "{} 至 {} · {} 条工作记录",
        entries[0].0,
        entries.last().unwrap().0,
        entries.len()
    );
    let mut body = format!("# 周报草稿\n\n{summary}\n\n");
    for (_, line) in entries {
        body += &line
    }
    Ok((body, summary))
}
pub(super) fn run(m: &SkillManifest, files: &[String]) -> ApiResult<SkillOutput> {
    let (name, (body, result)) = match (m.kind.as_str(), files) {
        ("csv", _) => ("merged.csv", merge(files, m.target)?),
        ("project", [input]) => ("inspection.md", inspect(input)),
        ("weekly", [input]) => ("weekly.md", weekly(input)?),
        _ => return Err(bad("请根据模板的输入说明选择文件")),
    };
    if body.len() > 1024 * 1024 {
        return Err(bad("请分批处理，每批输出至多 1 MB"));
    }
    Ok(SkillOutput {
        name: name.into(),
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
    let data=match m.kind.as_str(){
        "csv"=>{
            let mut a=String::from("id,名称\n");
            let mut b=a.clone();
            for i in 1..=target{
                let line=format!("{i},\"项目,{i}\"\n");
                if i<=(target/2+1){a+=&line;}
                if i > target / 2 { b += &line; }
            }
            vec![a,b]
        },
        "project"=>vec!["# 示例\n## 安装\n## 运行\n## 测试".into()],
        _=>vec!["日期,标题,链接\n2026-01-01,记录,https://example.org/1\n2026-01-01,记录,https://example.org/1".into()],
    };
    let mut files = vec![];
    for (i, body) in data.into_iter().enumerate() {
        let path = tmp.path().join(i.to_string());
        fs::write(&path, body).map_err(ApiError::internal)?;
        files.push(fs::read_to_string(path).map_err(ApiError::internal)?);
    }
    let output = run(m, &files)?;
    let ok = match m.kind.as_str() {
        "csv" => evidence::records(&output.body).is_ok_and(|rows| rows.len() == target + 1),
        "project" => output.result.contains("4 / 4"),
        _ => output.body.matches("https://example.org/1").count() == 1,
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
