use super::*;
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

pub(super) async fn read_source(
    s: &AppState,
    user: &str,
    src: &BoardSource,
    row: db::models::FileRow,
) -> ApiResult<String> {
    if row.id != src.id
        || row.name != src.name
        || row.sha256 != src.sha256
        || !crate::services::teams::text_file(&row.name, row.size)
    {
        return Err(store::changed());
    }
    let path = crate::services::review::attachment_path(s, user, &row).await?;
    let bytes = tokio::fs::read(path).await.map_err(|_| store::missing())?;
    if bytes.len() != row.size as usize || digest(&bytes) != src.sha256 || bytes.contains(&0) {
        return Err(store::changed());
    }
    String::from_utf8(bytes).map_err(|_| bad("请选择 UTF-8 文本"))
}

type Rows = Vec<Vec<String>>;
pub(crate) fn records(s: &str) -> Result<Rows, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(s.trim_start_matches('\u{feff}').as_bytes());
    let mut rows = vec![];
    for result in reader.records() {
        let row = result.map_err(|_| "CSV 列数有差异，请核对字段和引号")?;
        if row.is_empty() || row.len() > 200 || rows.len() > 5000 {
            return Err("请按每份 5000 行、200 列以内提交".into());
        }
        rows.push(row.iter().map(str::to_string).collect());
    }
    if rows.len() < 2 {
        return Err("请提供标题行和数据行".into());
    }
    Ok(rows)
}

pub(crate) fn compare(
    inputs: &[String],
    output: &str,
    target: Option<usize>,
) -> Result<String, String> {
    let actual = records(output)?;
    let mut ordered = vec![];
    let mut expected = BTreeSet::new();
    let mut total = 0;
    let sources = inputs
        .iter()
        .map(|s| records(s))
        .collect::<Result<Vec<_>, _>>()?;
    for (index, rows) in sources.iter().enumerate() {
        if rows[0] != actual[0] {
            return Err(format!("请按第 {} 份原件的字段和顺序核对表头", index + 1));
        }
        for row in rows.iter().skip(1) {
            total += 1;
            if expected.insert(row) {
                ordered.push(row);
            }
        }
    }
    if ordered.len() > 5000 {
        return Err(format!(
            "原件去重后共 {} 行，请按每批 5000 行以内合并",
            ordered.len()
        ));
    }
    let n = actual.len() - 1;
    let set: BTreeSet<_> = actual.iter().skip(1).collect();
    let extra = set.difference(&expected).count();
    let missing = expected.difference(&set).count();
    let goal = target.map_or(String::new(), |count| format!("目标 {count} 行，"));
    let msg = format!(
        "原件 {total} 行，去重后 {} 行，{goal}实得 {n} 行，重复 {} 行，缺失 {missing} 行，额外 {extra} 行",
        ordered.len(),
        n - set.len()
    );
    if let Some(i) = ordered
        .iter()
        .copied()
        .zip(&actual[1..])
        .position(|(a, b)| a != b)
        .or_else(|| (ordered.len() != n).then_some(n.min(ordered.len())))
    {
        return Err(format!(
            "{msg}。请从第 {} 条数据起按原件首次出现的顺序核对",
            i + 1
        ));
    }
    if target.is_some_and(|count| count != n) {
        return Err(format!("{msg}。请核对业务目标行数"));
    }
    Ok(format!("{msg}。表头、完整行内容和首次出现顺序一致"))
}
pub(super) async fn verify(
    conn: &mut SqliteConnection,
    s: &AppState,
    user: &str,
    b: &TaskBoard,
    task: &BoardTask,
) -> ApiResult<Result<String, String>> {
    let spec = &task.spec;
    let source = b
        .tasks
        .iter()
        .find(|t| Some(&t.spec.key) == spec.depends.first())
        .ok_or_else(store::missing)?;
    let output = last(source)?;
    let (name, bytes, sha) = store::file(conn, user, &b.id, &output.id).await?;
    if output.state != "completed"
        || output.sha256.as_deref() != Some(&sha)
        || digest(&bytes) != sha
        || output.output.as_deref() != Some(&name)
    {
        return Err(store::changed());
    }
    let mut inputs = vec![];
    for src in &source.sources {
        let row = store::source(conn, user, &src.id).await?;
        inputs.push(read_source(s, user, src, row).await?);
    }
    let content = std::str::from_utf8(&bytes).map_err(|_| store::changed())?;
    Ok(check_file(&name, &inputs, content, spec.rows))
}

fn check_file(
    name: &str,
    inputs: &[String],
    content: &str,
    rows: Option<usize>,
) -> Result<String, String> {
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if extension == "csv" {
        return compare(inputs, content, rows);
    }
    if rows.is_some() || content.trim().is_empty() || content.contains('\0') {
        return Err("请检查文件内容和核验条件".into());
    }
    let checked = match extension.as_str() {
        "json" => {
            serde_json::from_str::<serde_json::Value>(content)
                .map_err(|e| format!("JSON 第 {} 行第 {} 列格式有误", e.line(), e.column()))?;
            "JSON 格式正确"
        }
        "txt" | "md" => "文本非空",
        _ => return Err("请选择 TXT、MD、JSON 或 CSV 文件".into()),
    };
    Ok(format!(
        "文件版本一致，{checked}，共 {} 行。内容请人工确认",
        content.lines().count()
    ))
}
pub(super) async fn check_delivery(
    conn: &mut SqliteConnection,
    s: &AppState,
    u: &str,
    b: &TaskBoard,
) -> ApiResult<()> {
    let members = teams::members(conn, u, &b.team_id).await?;
    let team = teams::owned(conn, u, &b.team_id).await?;
    if team.coordinator_id != b.coordinator
        || !members
            .iter()
            .any(|m| m.enabled && m.available && m.bot_id == b.coordinator)
    {
        return Err(store::changed());
    }
    for t in &b.tasks {
        let run = last(t)?;
        if t.state != "review"
            || run.state != "completed"
            || run.summary.is_empty()
            || !members.iter().any(|m| {
                m.enabled
                    && m.available
                    && m.bot_id == t.spec.owner
                    && m.role == t.role
                    && ((t.sources.is_empty() && t.spec.depends.is_empty())
                        || (team.allow_files && m.allow_files))
            })
            || super::dispatch::versions(b, t)? != run.versions
        {
            return Err(store::changed());
        }
        for src in &t.sources {
            let row = store::source(conn, u, &src.id).await?;
            read_source(s, u, src, row).await?;
        }
        let (name, bytes, sha) = store::file(conn, u, &b.id, &run.id).await?;
        if Some(&name) != run.output.as_ref()
            || Some(&sha) != run.sha256.as_ref()
            || sha != digest(&bytes)
            || bytes.is_empty()
        {
            return Err(store::changed());
        }
        if t.spec.kind == "verify" && verify(conn, s, u, b, t).await?.is_err() {
            return Err(store::changed());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_recounts_the_selected_bytes() {
        let a = "id,title\r\n1,\"甲,乙\"\r\n2,\"a\nb\"\r\n3,c";
        let b = "id,title\n3,c\n4,d\n5,e";
        let inputs = vec![a.to_string(), b.to_string()];
        let good = format!("{a}\n4,d\n5,e");
        assert!(compare(&inputs, &good, Some(5)).is_ok());
        assert!(
            compare(&inputs, &good, None)
                .unwrap()
                .contains("原件 6 行，去重后 5 行")
        );
        assert!(
            compare(&inputs, &good, Some(4))
                .unwrap_err()
                .contains("目标 4 行")
        );
        assert!(
            compare(&inputs, &format!("{a}\n5,e\n4,d"), None)
                .unwrap_err()
                .contains("第 4 条数据起按原件首次出现的顺序")
        );
        assert!(
            compare(&inputs, &format!("{good}\n3,c"), None)
                .unwrap_err()
                .contains("重复 1 行")
        );
        assert!(
            compare(&inputs, &good.replace("5,e", "5,f"), None)
                .unwrap_err()
                .contains("缺失 1 行")
        );
        assert!(compare(&inputs, &good.replace("id,title", "title,id"), None).is_err());
    }
    #[test]
    fn follows_upload_order_even_with_repeated_rows_and_matching_totals() {
        let inputs = vec!["id\nB\nA\nB".into(), "id\nA\nC".into()];
        let check = compare(&inputs, "id\nB\nA\nC", None).unwrap();
        assert!(check.contains("原件 5 行，去重后 3 行"));
        assert!(compare(&inputs, "id\nA\nB\nC", Some(3)).is_err());
        assert!(compare(&inputs, "id\nB\nA\nB", Some(3)).is_err());
        assert!(
            compare(&inputs, "id\nB\nA", None)
                .unwrap_err()
                .contains("第 3 条")
        );
    }
}

#[cfg(test)]
mod generic_checks {
    use super::check_file;

    #[test]
    fn checks_only_the_format_claimed() {
        assert!(
            check_file("test.md", &[], "# 说明", None)
                .unwrap()
                .contains("人工确认")
        );
        assert!(check_file("test.txt", &[], "   ", None).is_err());
        assert!(check_file("test.json", &[], "{", None).is_err());
        assert!(check_file("test.json", &[], "{}", None).is_ok());
        assert!(check_file("test.md", &[], "ok", Some(2)).is_err());
        assert!(check_file("test.csv", &["x\n1\n".into()], "x\n2\n", None).is_err());
    }
}
