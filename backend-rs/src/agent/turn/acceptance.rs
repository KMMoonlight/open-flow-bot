use crate::{
    agent::{
        runtime::{AgentRuntime, turn_scope},
        types::ToolCall,
    },
    db::models::TurnRow,
    services::review::evidence::test_command,
};
use sqlx::types::Json;

pub(super) fn test(call: &ToolCall) -> bool {
    call.name == "shell"
        && call.arguments["command"]
            .as_str()
            .and_then(test_command)
            .is_some()
}

#[derive(sqlx::FromRow)]
struct Proof {
    call_json: Json<ToolCall>,
    status: String,
    target: String,
    evidence: Option<String>,
    file_version: Option<String>,
    test_tree: Option<String>,
    plan_step: Option<i64>,
}

#[derive(Default)]
pub(crate) struct Verdict {
    pub blocked: Option<String>,
    pub evidence: Vec<String>,
}

fn wants_tests(text: &str) -> bool {
    let text = text.to_lowercase();
    ![
        "如何",
        "怎么",
        "解释",
        "what is",
        "how to",
        "how do",
        "不要运行",
        "不运行",
        "跳过测试",
        "无需测试",
        "不用跑",
        "do not run",
        "skip tests",
        "don't run",
    ]
    .iter()
    .any(|w| text.contains(w))
        && [
            "运行测试",
            "运行单元测试",
            "执行测试",
            "跑测试",
            "跑一遍测试",
            "测试通过",
            "跑通测试",
            "run tests",
            "run the tests",
            "run unit tests",
            "cargo test",
            "npm test",
            "pytest",
            "go test",
            "node --test",
        ]
        .iter()
        .any(|w| text.contains(w))
}
#[derive(Default)]
struct Requirements<'a> {
    writes: Vec<&'a str>,
    unnamed: bool,
    tests: Option<bool>,
    suites: Vec<&'static str>,
}

impl<'a> Requirements<'a> {
    fn from_inputs(inputs: impl IntoIterator<Item = &'a str>) -> Self {
        static WRITE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)写入|保存到|创建文件|新建文件|修改文件|\b(?:(?:write|create)(?: (?:the )?files?)?|save to)\b").unwrap()
        });
        static NEXT_ACTION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)(?:并|然后|再|后)(?:读取|核对|查看|删除|检查|保留|运行)|\b(?:and|then) (?:read|inspect|delete|run|keep)\b").unwrap()
        });
        static SKIP_WRITE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)(?:不要|不用|无需|不得|不许|禁止|不需要|请勿|取消|(?:^|请|\s)别|不再|不)(?:再)?(?:写|保存|创建|新建|修改|生成)|只读|(?:do not|don't|never|without|no need to) (?:write|save|create|modify)").unwrap()
        });
        static SKIP_TEST: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)(?:不要|不用|无需|不需要|请勿|别|不再|不|取消|跳过)(?:再)?(?:跑|运行|执行)?(?:单元)?测试|(?:do not run|don't run|skip) (?:the )?tests").unwrap()
        });
        let mut required = Self::default();
        for input in inputs {
            let mut more = false;
            for clause in input.split(['。', '，', ',', '!', '！', '？', '?', '\n', '；', ';'])
            {
                let lower = clause.to_lowercase();
                if ["如何", "怎么", "解释", "how to ", "how do ", "what is "]
                    .iter()
                    .any(|s| lower.contains(s))
                {
                    more = false;
                    continue;
                }
                if SKIP_TEST.is_match(clause) {
                    required.tests = Some(false);
                    required.suites.clear();
                } else if wants_tests(clause) {
                    required.tests = Some(true);
                    for suite in ["npm test", "cargo test", "go test", "pytest", "node --test"] {
                        if lower.contains(suite) && !required.suites.contains(&suite) {
                            required.suites.push(suite);
                        }
                    }
                }
                if SKIP_WRITE.is_match(clause) {
                    let cancelled = filenames(clause);
                    required.writes.retain(|p| !mentions(&cancelled, p));
                    required.unnamed = false;
                    more = false;
                    continue;
                }
                if let Some(marker) = WRITE.find(clause) {
                    if ["改为", "改成", "改写入", "instead"]
                        .iter()
                        .any(|s| lower.contains(s))
                    {
                        required.writes.clear();
                        required.unnamed = false;
                    }
                    let outputs = &clause[marker.end()..];
                    let files = filenames(NEXT_ACTION.split(outputs).next().unwrap_or_default());
                    required.unnamed |= files.is_empty();
                    required.writes.extend(files);
                    more = true;
                } else if more {
                    let names = filenames(clause);
                    more = names.first().is_some_and(|n| {
                        clause
                            .trim_start_matches([' ', '、', '`', '"'])
                            .starts_with(n)
                    }) && !["读取", "查看", "删除", "检查", "保留", "read ", "delete "]
                        .iter()
                        .any(|s| lower.contains(s));
                    if more {
                        required.writes.extend(names);
                    }
                }
            }
        }
        required
    }

    fn missing_write(&self, verified: &[&str], plan: bool) -> Option<String> {
        if let Some(path) = self.writes.iter().find(|name| {
            let name = name.trim_start_matches("./");
            !verified.contains(&name)
        }) {
            Some(format!("需要目标文件的写入回执和当前版本 · {path}"))
        } else if plan && self.unnamed && verified.is_empty() {
            Some("需要目标文件的写入回执和当前版本".into())
        } else {
            None
        }
    }
}

pub(super) fn filenames(task: &str) -> Vec<&str> {
    static FILES: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[\w./-]+\.[a-zA-Z][a-zA-Z0-9]{0,9}(?:\b|(?-u:\b))").unwrap()
    });
    static JOIN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\.[a-zA-Z][a-zA-Z0-9]{0,9}(和|与|以及|及|并写入|并保存到)").unwrap()
    });
    let mut paths = Vec::new();
    for item in FILES.find_iter(task) {
        let name = item.as_str();
        let mut start = 0;
        for hit in JOIN.captures_iter(name) {
            let separator = hit.get(1).unwrap();
            paths.push(&name[start..separator.start()]);
            start = separator.end();
        }
        paths.push(&name[start..]);
    }
    paths
}
fn mentions(names: &[&str], path: &str) -> bool {
    let path = path.trim_start_matches("./");
    !path.is_empty()
        && (names.is_empty()
            || names.iter().any(|name| {
                let name = name.trim_start_matches("./");
                name == path
                    || (!name.contains('/') && path.ends_with(&format!("/{name}")))
                    || name
                        .strip_suffix(path)
                        .is_some_and(|prefix| prefix.chars().last().is_some_and(|c| !c.is_ascii()))
            }))
}

pub(crate) async fn check(
    runtime: &AgentRuntime,
    turn: &TurnRow,
    task: &str,
    step: Option<i64>,
    finalizing: bool,
) -> Result<Verdict, sqlx::Error> {
    let runs: Vec<Proof> = sqlx::query_as(
        "WITH RECURSIVE lineage(id,upto) AS (
            SELECT ?,NULL
            UNION
            SELECT p.turn_id,min(p.completed,c.completed,coalesce(l.upto,p.completed))
            FROM lineage l JOIN chat_plans c ON c.turn_id=l.id
            JOIN chat_plans p ON p.turn_id=c.revision AND p.conversation_id=c.conversation_id
            WHERE ? AND p.completed>0 AND c.completed>0
         ), relevant AS (
            SELECT r.rowid AS serial,r.call_json,r.status,r.target,r.evidence,r.file_version,r.test_tree,r.plan_step
            FROM lineage l JOIN tool_runs r ON r.turn_id=l.id
            WHERE l.upto IS NULL OR r.plan_step BETWEEN 1 AND l.upto
         )
         SELECT * FROM relevant r WHERE NOT EXISTS(
            SELECT 1 FROM relevant n WHERE n.target=r.target AND n.serial>r.serial
            AND n.status IN ('ok','confirmed') AND (? OR n.plan_step IS r.plan_step)
         ) ORDER BY r.serial DESC"
    ).bind(&turn.id).bind(finalizing && step.is_some()).bind(finalizing)
        .fetch_all(&runtime.db).await?;
    let mut out = Verdict::default();
    let scope = turn_scope(turn);
    let mut tree = None;
    let mut saw_test = false;
    let mut suites = Vec::new();
    let inputs = if step.is_none() && turn.origin == "interactive" {
        crate::db::messages::turn_user_inputs(&runtime.db, &turn.id).await?
    } else {
        Vec::new()
    };
    let requirements = if inputs.is_empty() {
        Requirements::from_inputs([task])
    } else {
        Requirements::from_inputs(
            inputs
                .iter()
                .map(|text| crate::services::memories::user_request(text)),
        )
    };
    let mut verified = Vec::new();
    let mut read = false;
    let names = filenames(task);
    let mut seen = std::collections::HashSet::new();
    for r in &runs {
        let here = r.plan_step == step;
        if !here && !finalizing {
            continue;
        }
        let c = &r.call_json;
        let failed = !matches!(r.status.as_str(), "ok" | "confirmed");
        let label = r.evidence.as_deref().unwrap_or(&r.target);
        if test(c) {
            if requirements.tests == Some(false) && step.is_none() {
                continue;
            }
            saw_test |= here;
            if here {
                suites.push(
                    c.arguments["command"]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase(),
                );
            }
            if failed {
                out.blocked = Some(label.into());
                break;
            }
            if r.test_tree.is_none() {
                out.blocked = Some(format!(
                    "{label} · 请确认实际运行的测试数量和受检文件版本后复测"
                ));
                break;
            }
            if tree.is_none() {
                tree = runtime.registry.executor().tree_version(&scope).await
            }
            if tree != r.test_tree {
                out.blocked = Some(format!("{label} · 受检版本已变化，请复测"));
                break;
            }
            if here {
                out.evidence.push(label.to_owned())
            }
            continue;
        }
        if failed {
            if step.is_some() && here || matches!(r.status.as_str(), "unknown" | "started") {
                out.blocked = Some(label.into());
                break;
            }
            continue;
        }
        let path = c.arguments["path"]
            .as_str()
            .or(c.arguments["to"].as_str())
            .unwrap_or_default();
        if c.name == "read_file"
            && here
            && mentions(&names, path)
            && r.file_version.is_some()
            && ["读取", "阅读", "检查", "查看", "核对", "read ", "inspect "]
                .iter()
                .any(|w| task.to_lowercase().contains(w))
        {
            read = true;
            out.evidence.push(label.to_owned());
        }
        if matches!(
            c.name.as_str(),
            "write_file" | "move_file" | "patch" | "delete_file"
        ) {
            let relevant = here
                && mentions(&names, path)
                && [
                    "写入", "保存", "修订", "创建", "输出", "删除", "新建", "生成", "修改", "移动",
                    "修复", "write", "save", "create", "patch", "update", "delete", "fix", "edit",
                    "move",
                ]
                .iter()
                .any(|w| task.to_lowercase().contains(w));
            let relative = path.trim().trim_start_matches("./");
            let fresh = seen.insert(relative);
            if c.name == "move_file"
                && let Some(from) = c.arguments["from"].as_str()
            {
                seen.insert(from.trim().trim_start_matches("./"));
            }
            if fresh && let Some(version) = r.file_version.as_deref() {
                let actual = runtime
                    .registry
                    .executor()
                    .file_state(&scope, path)
                    .await
                    .ok();
                if actual.as_ref().and_then(|v| v["version"].as_str()) != Some(version) {
                    out.blocked =
                        Some(format!("{path} 当前版本与写入回执不一致，请重新读取并核对"));
                    break;
                }
            }
            if here
                && fresh
                && c.name != "delete_file"
                && r.file_version
                    .as_deref()
                    .is_some_and(|v| !v.is_empty() && v != "missing")
            {
                verified.push(relative);
            }
            if relevant && fresh && (r.file_version.is_some() || r.status == "confirmed") {
                out.evidence.push(label.to_owned());
            }
        } else if here
            && r.evidence.is_some()
            && !matches!(
                c.name.as_str(),
                "read_file" | "shell" | "process" | "execute_code"
            )
            && task.contains(&c.name)
        {
            out.evidence.push(label.to_owned());
        }
    }
    let action = task.trim().to_lowercase();
    if out.blocked.is_none() {
        let missing_suite = requirements
            .suites
            .iter()
            .any(|cmd| !suites.iter().any(|s| s.contains(cmd)));
        if requirements.tests == Some(true) && (!saw_test || missing_suite) {
            out.blocked = Some("需要运行对应测试并确认至少一项通过".into())
        } else if let Some(missing) = requirements.missing_write(&verified, step.is_some()) {
            out.blocked = Some(missing)
        } else if !read
            && step.is_some()
            && ["读取", "阅读文件", "阅读需求文件", "read file"]
                .iter()
                .any(|w| action.starts_with(w))
        {
            out.blocked = Some("需要读取对应文件".into())
        }
    }
    if let Some(reason) = &out.blocked {
        out.evidence.insert(0, reason.clone())
    }
    out.evidence.truncate(12);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignored_tests_do_not_verify_delivery() {
        for text in [
            "Ran 1 test in 0.001s\nOK (skipped=1)",
            "running 1 test\ntest result: ok. 0 passed; 0 failed; 1 ignored",
            "# tests 2\n# pass 0",
            "Tests:       2 skipped, 2 total",
            "Tests  2 skipped (2)",
            "ok   example.org/sample  0.003s [no tests to run]",
            "=== 2 skipped in 0.1s ===",
        ] {
            assert_eq!(
                crate::services::review::evidence::reported_tests(Some(
                    &serde_json::json!({"stdout":text})
                )),
                Some(0)
            )
        }
    }

    #[test]
    fn mixed_summaries_only_count_passes() {
        for (text, n) in [
            ("Tests: 2 skipped, 3 passed, 5 total", 3),
            ("Tests  1 passed | 2 skipped (3)", 1),
            (
                "ok   example.org/a  0.003s [no tests to run]\nok   example.org/b  0.003s",
                1,
            ),
            ("=== 1 skipped, 2 passed in 0.1s ===", 2),
        ] {
            assert_eq!(
                crate::services::review::evidence::reported_tests(Some(
                    &serde_json::json!({"stdout":text})
                )),
                Some(n)
            );
        }
    }

    #[test]
    fn each_output_needs_its_own_receipt() {
        let req = Requirements::from_inputs(["读取 input.txt 后写入 a.txt、b.txt，c.txt"]);
        assert_eq!(req.writes, ["a.txt", "b.txt", "c.txt"]);
        assert!(
            req.missing_write(&["input.txt", "b.txt", "c.txt"], false)
                .is_some()
        );
        assert!(
            req.missing_write(&["a.txt", "b.txt", "c.txt"], false)
                .is_none()
        );
        assert_eq!(
            Requirements::from_inputs(["分别写入甲.txt和乙.txt并读取丙.txt"]).writes,
            ["甲.txt", "乙.txt"]
        );
        assert!(
            Requirements::from_inputs(["write a.txt and dir/a.txt"])
                .missing_write(&["dir/a.txt"], false)
                .is_some()
        );
        assert_eq!(
            Requirements::from_inputs(["写入甲.tar.gz和目录/乙.txt、和平.txt"]).writes,
            ["甲.tar.gz", "目录/乙.txt", "和平.txt"]
        );
        assert!(
            Requirements::from_inputs(["写入报告.txt"])
                .missing_write(&["告.txt"], false)
                .is_some()
        );
    }

    #[test]
    fn instructions_update_the_original_requirements() {
        let req = Requirements::from_inputs([
            "写入 a.txt 并运行测试",
            "改为写入 b.txt",
            "还要写入 c.txt",
            "不用跑测试",
        ]);
        assert_eq!(req.writes, ["b.txt", "c.txt"]);
        assert_eq!(req.tests, Some(false));
        let req = Requirements::from_inputs(["写入报告.txt", "不要写文件，直接回答", "运行测试"]);
        assert!(req.writes.is_empty());
        assert_eq!(req.tests, Some(true));
    }

    #[test]
    fn explicit_checks_only() {
        assert!(
            Requirements::from_inputs(["读取 input.txt，不要修改文件。", "do not write files"])
                .missing_write(&[], true)
                .is_none()
        );
        assert_eq!(
            Requirements::from_inputs(["不要修改文件 a.txt，写入 b.txt"]).writes,
            ["b.txt"]
        );
        assert!(wants_tests("运行测试并确认通过"));
        assert!(!wants_tests("不要运行测试"));
        assert!(!mentions(&filenames("写入 report.md"), "other.md"));
        assert!(mentions(&filenames("写入报告.txt"), "报告.txt"));
        assert!(test_command("echo test").is_none());
        assert!(test_command("cargo test --no-run").is_none());
    }
}
