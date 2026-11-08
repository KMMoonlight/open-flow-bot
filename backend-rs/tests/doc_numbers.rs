//! 文档里的数字 vs 代码里的实测。
//!
//! 这些数字（各层还剩几处 SQL、`Json<Value>` 还剩几处、生成了几个类型文件）以前是用
//! `grep` 数一眼写进文档的，于是反复出现同一类错误：
//!
//! - `grep -c "sqlx::query"` **会把注释里提到的 `sqlx::query_as` 也算进去**；
//! - 只扫 `routes/ services/ agent/ bin/`，**漏掉顶层 `src/*.rs`**；
//! - 表格几行加起来不等于声称的合计。
//!
//! 这个测试把"文档声明"与"实测"钉在一起：改代码不更新文档会红，改文档写错数也会红。
//! 数的时候跳过 `//` 行注释与块注释——这是上面那条错误的直接来源。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(root().join(relative))
        .unwrap_or_else(|error| panic!("读不到 {relative}: {error}"))
}

/// 统计一个文件里真正的 `sqlx::query*` 调用，**跳过注释**。
fn count_calls(path: &Path) -> usize {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut total = 0;
    let mut in_block = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if in_block {
            if trimmed.contains("*/") {
                in_block = false;
            }
            continue;
        }
        if trimmed.starts_with("/*") {
            if !trimmed.contains("*/") {
                in_block = true;
            }
            continue;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        for needle in ["sqlx::query(", "sqlx::query_as(", "sqlx::query_scalar("] {
            total += line.matches(needle).count();
        }
    }
    total
}

fn count_dir(relative: &str) -> usize {
    let dir = root().join(relative);
    let mut total = 0;
    let mut stack = vec![dir];
    while let Some(path) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                total += count_calls(&path);
            }
        }
    }
    total
}

/// 从 markdown 表格里取"某个首列标签对应行的**最后一个**以数字开头的格子"。
///
/// 取最后一个而不是第一个：这些表格是"开工 → 现在"两列，第一个数字是开工前的。
fn table_number(doc: &str, row_prefix: &str) -> usize {
    let row = doc
        .lines()
        .find(|line| line.starts_with(row_prefix))
        .unwrap_or_else(|| panic!("文档里找不到以 `{row_prefix}` 开头的表格行"));
    row.split('|')
        .filter_map(|cell| {
            let cleaned = cell.trim().trim_start_matches('*').trim();
            let digits: String = cleaned.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty()).then(|| digits.parse::<usize>().ok())?
        })
        .next_back()
        .unwrap_or_else(|| panic!("`{row_prefix}` 那一行里没有以数字开头的格子"))
}

#[test]
fn sql_layer_counts_in_batch_3_doc_match_the_code() {
    let doc = read("../docs/refactor-batch-3.md");

    let measured = BTreeMap::from([
        ("| `routes/` |", count_dir("src/routes")),
        ("| `services/` |", count_dir("src/services")),
        ("| `agent/` |", count_dir("src/agent")),
        (
            "| `bin/admin.rs`",
            count_calls(&root().join("src/bin/admin.rs")),
        ),
        ("| `db/` |", count_dir("src/db")),
    ]);

    for (row, actual) in measured {
        let claimed = table_number(&doc, row);
        assert_eq!(
            claimed, actual,
            "`{row}` 那一行写 {claimed}，实测 {actual}——改代码要同步改 docs/refactor-batch-3.md"
        );
    }

    // 顶层模块必须已经收编干净（曾经整块漏在统计外）。
    assert_eq!(
        count_calls(&root().join("src/auth.rs")),
        0,
        "src/auth.rs 还有直接 SQL"
    );
    assert_eq!(
        count_calls(&root().join("src/config_center.rs")),
        0,
        "src/config_center.rs 还有直接 SQL"
    );
}

#[test]
fn unttyped_route_responses_match_the_documented_five() {
    // 本批范围只到 `src/routes/`。执行器的 `src/executor/routes.rs` 另有一批，
    // 响应来自子进程/浏览器侧车，不在 #21 范围内（文档已声明）。
    let mut total = 0;
    let mut stack = vec![root().join("src/routes")];
    while let Some(path) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let source = std::fs::read_to_string(&path).unwrap_or_default();
                for line in source.lines() {
                    if line.trim().starts_with("//") {
                        continue;
                    }
                    total += line.matches("ApiResult<Json<Value>>").count();
                }
            }
        }
    }
    assert_eq!(
        total, 5,
        "`src/routes/` 的 `ApiResult<Json<Value>>` 应为 5（snapshots 4 + mcp/call 1），实测 {total}"
    );
}

#[test]
fn generated_type_files_match_the_registry() {
    let registry = read("src/api_types.rs");
    let start = registry.find("api_types!").expect("找到 api_types! 调用");
    let end = registry[start..]
        .find("\n}\n")
        .map(|offset| start + offset)
        .expect("找到 api_types! 的结尾");
    let registrations = registry[start..end]
        .lines()
        .filter(|line| line.trim_start().starts_with('"'))
        .count();

    let generated = std::fs::read_dir(root().join("../admin/src/api-types"))
        .expect("读 admin/src/api-types")
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "ts"))
        .count();

    assert_eq!(
        registrations, generated,
        "`api_types!` 注册 {registrations} 条，但生成了 {generated} 个 .ts——跑 `UPDATE_API_TYPES=1 cargo test --test api_types`"
    );

    let doc = read("../docs/refactor-batch-6.md");
    let claimed = table_number(&doc, "| 注册并生成的前端类型 |");
    assert_eq!(
        claimed, generated,
        "refactor-batch-6.md 说生成 {claimed} 个，实际 {generated} 个"
    );
}
