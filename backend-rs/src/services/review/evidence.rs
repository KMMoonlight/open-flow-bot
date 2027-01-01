use crate::{
    agent::{
        executor_client::ExecutorClient,
        runtime::{AgentRuntime, edited_paths, turn_scope},
        tools::{ToolCallContext, ToolContext},
        types::ToolCall,
    },
    db::{
        models::{ReviewCheck, TurnRow},
        reviews as store,
    },
    executor::snapshots::review::{Capture, Request, Version, valid_path},
    services::conversation_queue::fingerprint,
};
use serde_json::Value;
use std::collections::HashSet;

async fn capture(
    client: &ExecutorClient,
    scope: &str,
    phase: &str,
    base: Option<Version>,
    paths: Vec<String>,
) -> Option<Capture> {
    client
        .review(Request::Capture {
            scope: scope.into(),
            phase: phase.into(),
            base,
            paths,
        })
        .await
        .ok()
}
fn covered(v: &Version) -> bool {
    !v.coverage.partial && v.coverage.omitted.is_empty()
}

pub(crate) async fn start(runtime: &AgentRuntime, t: &TurnRow) {
    if !runtime.config.review_for(&t.user_id) {
        return;
    }
    let scope = turn_scope(t);
    if !matches!(store::open(&runtime.db, &t.id, &scope).await, Ok(true)) || t.started_at.is_some()
    {
        return;
    }
    if let Some(snapshot) =
        capture(runtime.registry.executor(), &scope, "start", None, vec![]).await
    {
        if let Ok(data) = serde_json::to_string(&snapshot.version) {
            if let Err(error) = store::start(&runtime.db, &t.id, &data).await {
                tracing::warn!(%error,"failed to persist task baseline");
            }
        }
    }
}

pub(crate) async fn observe(runtime: &AgentRuntime, t: &TurnRow, call: &ToolCall) {
    if !runtime.config.review_for(&t.user_id) {
        return;
    }
    let mut paths = edited_paths(call);
    let output = match call.name.as_str() {
        "read_file" => None,
        "send_file" => Some(false),
        _ => Some(true),
    };
    if matches!(call.name.as_str(), "read_file" | "send_file") {
        if let Some(path) = call.arguments.get("path").and_then(Value::as_str) {
            paths.push(path.to_owned());
        }
    }
    for path in paths.into_iter().take(100) {
        let path = path
            .strip_prefix("/workspace/")
            .unwrap_or(&path)
            .trim_start_matches("./");
        if valid_path(path) && !path.starts_with("skill:") {
            let _ = store::remember(&runtime.db, &t.id, path, output).await;
        }
    }
}

pub(crate) async fn stopped(runtime: &AgentRuntime, t: &TurnRow) {
    if !runtime.config.review_for(&t.user_id) {
        return;
    }
    let Ok(paths) = store::stopped_outputs(&runtime.db, &t.id).await else {
        return;
    };
    if paths.is_empty() {
        return;
    }
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        freeze(runtime, t, Some(paths)),
    )
    .await;
}

pub(crate) async fn finish(runtime: &AgentRuntime, t: &TurnRow) {
    if !runtime.config.review_for(&t.user_id) {
        if let Err(error) =
            store::finish_existing_request(&runtime.db, &t.id, &t.user_id, &turn_scope(t)).await
        {
            tracing::warn!(%error, "failed to preserve existing sign-off request");
        }
        return;
    }
    freeze(runtime, t, None).await;
}

async fn freeze(runtime: &AgentRuntime, t: &TurnRow, stopped: Option<Vec<String>>) {
    let Ok(Some(row)) = store::get(&runtime.db, &t.user_id, &t.id).await else {
        return;
    };
    if row.scope != turn_scope(t) {
        return;
    }
    let baseline = row.start_json.and_then(|s| serde_json::from_str(&s).ok());
    let paths = match &stopped {
        Some(paths) => paths.clone(),
        None => store::paths(&runtime.db, &t.id).await.unwrap_or_default(),
    };
    let mut snapshot = capture(
        runtime.registry.executor(),
        &row.scope,
        "end",
        baseline,
        paths,
    )
    .await;
    if let (Some(s), Some(paths)) = (&mut snapshot, &stopped) {
        s.changes.retain(|change| paths.contains(&change.path));
        s.truncated = true;
    }
    let data = snapshot
        .as_ref()
        .and_then(|s| serde_json::to_string(s).ok());
    let status = match store::checks(&runtime.db, &t.id).await {
        Ok(mut checks) => verification(&mut checks, snapshot.as_ref().map(|s| &s.version), false),
        Err(_) => "missing",
    };
    let result = match (stopped, &data) {
        (Some(_), Some(json)) => store::save_stopped(&runtime.db, &t.id, json, status).await,
        (Some(_), None) => return,
        _ => store::end(&runtime.db, &t.id, data.as_deref(), status).await,
    };
    if let Err(error) = result {
        tracing::warn!(%error,"failed to save task results");
    }
}

pub(crate) fn test_command(command: &str) -> Option<String> {
    if command.len() > 2048
        || !command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" ._:/-,=".contains(&b))
    {
        return None;
    }
    let words: Vec<_> = command.split_whitespace().collect();
    if words.iter().any(|w| {
        matches!(
            *w,
            "--help"
                | "-h"
                | "-V"
                | "--version"
                | "--no-run"
                | "--collect-only"
                | "--co"
                | "--list"
                | "--dry-run"
                | "--if-present"
                | "--ignore-scripts"
                | "--list-tests"
                | "--list-tests-only"
                | "--test-only"
                | "--plan"
                | "--listTests"
                | "--passWithNoTests"
                | "--showConfig"
        )
    }) {
        return None;
    }
    let n = match words.as_slice() {
        [
            "cargo" | "go" | "npm" | "pnpm" | "yarn" | "bun" | "dotnet" | "deno",
            "test",
            ..,
        ] => 2,
        ["npm" | "pnpm" | "yarn" | "bun", "run", "test", ..] => 3,
        ["python" | "python3", "-B", "-m", "unittest" | "pytest", ..] => 4,
        ["python" | "python3", "-m", "unittest" | "pytest", ..] => 3,
        ["pytest" | "vitest" | "jest", ..] => 1,
        ["node", "--test", ..] => 2,
        ["npx", "vitest" | "jest" | "playwright", ..] => 2,
        _ => return None,
    };
    if words.starts_with(&["npx", "playwright"]) && words.get(2) != Some(&"test") {
        return None;
    }
    let mut visible = words[..n].join(" ");
    for &arg in &words[n..] {
        if !matches!(
            arg,
            "--locked"
                | "--all-targets"
                | "--all"
                | "--workspace"
                | "--offline"
                | "--test"
                | "--run"
                | "--runInBand"
                | "run"
                | "test"
                | "-q"
                | "-v"
                | "./..."
        ) {
            visible.push_str(" …");
            break;
        }
        visible.push(' ');
        visible.push_str(arg);
    }
    Some(visible)
}
pub(crate) struct Check {
    id: String,
    scope: String,
    before: Option<Version>,
}
pub(crate) async fn before_command(
    ctx: &ToolContext,
    t: &ToolCallContext,
    command: &str,
    cwd: Option<&str>,
) -> Option<Check> {
    if !ctx.config.review_for(&t.user_id) {
        return None;
    }
    let display = test_command(command)?;
    let scope = t.executor_scope();
    let key = fingerprint(command, &[cwd.unwrap_or(".").to_owned()]);
    let before = capture(&ctx.executor, &scope, "check", None, vec![])
        .await
        .map(|s| s.version);
    let id = uuid::Uuid::new_v4().simple().to_string();
    let tree = before.as_ref().map(|v| v.tree.as_str());
    if store::begin_check(&ctx.db, &t.turn_id, &id, &display, &key, tree)
        .await
        .ok()?
    {
        Some(Check { id, scope, before })
    } else {
        None
    }
}
pub(crate) fn reported_tests(result: Option<&Value>) -> Option<u32> {
    static COUNTS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?m)^(?:Ran ([0-9]{1,7}) tests? in [0-9.]+s|running ([0-9]{1,7}) tests?|# tests ([0-9]{1,7}))\r?$").unwrap()
    });
    let result = result?;
    static PASSED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?m)^(?:test result: ok\. (\d+) passed;|# pass (\d+)\r?$)").unwrap()
    });
    static SKIPPED: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?m)^OK \(skipped=(\d+)\)\r?$").unwrap());
    let mut passed = None;
    let mut skipped = 0;
    let mut total = None;
    for key in ["stdout", "stderr"] {
        let Some(value) = result.get(key).and_then(Value::as_str) else {
            continue;
        };
        for hit in PASSED.captures_iter(value).take(128) {
            let n = hit
                .iter()
                .skip(1)
                .flatten()
                .next()?
                .as_str()
                .parse::<u32>()
                .ok()?;
            passed = Some(passed.unwrap_or(0u32).saturating_add(n));
        }
        if let Some(m) = SKIPPED.captures(value) {
            skipped = m[1].parse().ok()?
        }
        for hit in COUNTS.captures_iter(value).take(128) {
            let count = hit
                .iter()
                .skip(1)
                .flatten()
                .next()?
                .as_str()
                .parse::<u32>()
                .ok()?;
            total = Some(total.unwrap_or(0u32).saturating_add(count));
        }
    }
    if passed.is_some() {
        return passed;
    }
    if total.is_none() {
        static PASSES: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(\d+) passed\b").unwrap());
        static SUMMARY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)^(?:[ =]*(?:\d+ (?:passed|skipped|deselected)|no tests (?:ran|found)|collected 0 items)| *Tests:?\s+)").unwrap()
        });
        static GO: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"^ok\s+\S+\s+(?:[\d.]+s|\(cached\))").unwrap()
        });
        let mut count = None;
        for line in ["stdout", "stderr"]
            .iter()
            .filter_map(|k| result[*k].as_str())
            .flat_map(str::lines)
        {
            let n = if GO.is_match(line) {
                u32::from(!line.contains("[no tests to run]") && !line.contains("[no test files]"))
            } else if SUMMARY.is_match(line) {
                PASSES
                    .captures(line)
                    .and_then(|hit| hit[1].parse().ok())
                    .unwrap_or(0)
            } else {
                continue;
            };
            count = Some(count.unwrap_or(0u32).saturating_add(n));
        }
        return count;
    }
    total.map(|v| v.saturating_sub(skipped))
}

pub(crate) async fn after_command(ctx: &ToolContext, check: Check, result: Option<&Value>) {
    let after = capture(&ctx.executor, &check.scope, "checked", None, vec![]).await;
    let (code, status, summary) = outcome(result, check.before, after);
    if let Err(error) = store::finish_check(&ctx.db, &check.id, code, status, &summary).await {
        tracing::warn!(%error,"failed to save verification result");
    }
}

fn outcome(
    result: Option<&Value>,
    before: Option<Version>,
    after: Option<Capture>,
) -> (Option<i64>, &'static str, String) {
    let timed_out = result
        .and_then(|v| v.get("timed_out"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let code = result
        .and_then(|v| v.get("exit_code"))
        .and_then(Value::as_i64);
    let count = reported_tests(result);
    let no_tests = code == Some(0)
        || (code == Some(5)
            && result
                .and_then(|r| r["stderr"].as_str())
                .is_some_and(|text| text.lines().any(|s| s.trim() == "NO TESTS RAN")));
    let (status, summary) = match (code, before, after) {
        _ if timed_out => ("failed", "测试超时"),
        (None, _, _) => ("missing", "退出码待确认"),
        _ if no_tests && count == Some(0) => ("not_run", "命令已结束，运行了 0 项测试"),
        (Some(c), _, _) if c != 0 => ("failed", "测试命令返回错误"),
        (Some(0), Some(a), Some(b)) if a.tree != b.version.tree => ("stale", "测试期间文件有变化"),
        (Some(0), Some(a), Some(b)) if covered(&a) && covered(&b.version) => {
            ("passed", "测试命令执行成功")
        }
        _ => ("missing", "已保存退出码，缺少完整受检版本"),
    };
    let summary = match count {
        Some(n) if n > 0 => format!("{n} 项测试 · {summary}"),
        _ => summary.to_owned(),
    };
    (code, status, summary)
}

pub(super) fn verification(
    checks: &mut [ReviewCheck],
    version: Option<&Version>,
    changed: bool,
) -> &'static str {
    if checks.is_empty() {
        return "not_run";
    }
    let mut seen = HashSet::new();
    let mut failed = false;
    let mut stale = false;
    let mut empty = false;
    let mut passed = false;
    let mut missing = checks.len() > 100;
    for row in checks.iter_mut() {
        if row.status == "passed" {
            if let (Some(v), Some(tree)) = (version, row.version.as_deref()) {
                if changed || tree != v.tree {
                    row.status = "stale".into();
                    row.summary = "验证后文件有变化".into();
                } else if !covered(v) {
                    row.status = "missing".into();
                }
            } else {
                row.status = "missing".into();
            }
        }
        if !seen.insert(&row.command_key) {
            continue;
        }
        match row.status.as_str() {
            "failed" => failed = true,
            "stale" => stale = true,
            "passed" => passed = true,
            "not_run" => empty = true,
            _ => missing = true,
        }
    }
    if failed {
        "failed"
    } else if stale {
        "stale"
    } else if missing || (empty && passed) {
        "missing"
    } else if empty {
        "not_run"
    } else {
        "passed"
    }
}

#[cfg(test)]
mod tests {
    use super::{ReviewCheck, Version, outcome, reported_tests, test_command, verification};
    use serde_json::json;

    #[test]
    fn test_counts_keep_exit_code_and_exclude_console_text() {
        for code in [0, 5] {
            let empty = json!({"exit_code":code,"stderr":"Ran 0 tests in 0.001s\nNO TESTS RAN\n"});
            let (exit, status, _) = outcome(Some(&empty), None, None);
            assert_eq!((exit, status), (Some(code), "not_run"));
        }
        let error = json!({"exit_code":1,"stderr":"PRIVATE\nRan 1 test in 0.000s\nFAILED"});
        let (exit, status, summary) = outcome(Some(&error), None, None);
        assert_eq!((exit, status), (Some(1), "failed"));
        assert!(summary.contains("1 项测试") && !summary.contains("PRIVATE"));
        assert_eq!(
            reported_tests(Some(
                &json!({"stdout":"running 1 test\nrunning 2 tests\nrunning 0 tests"})
            )),
            Some(3)
        );
        assert_eq!(
            outcome(Some(&json!({"exit_code":0})), None, None).1,
            "missing"
        );
        assert_eq!(
            outcome(Some(&json!({"timed_out":true})), None, None).1,
            "failed"
        );
    }

    #[test]
    fn a_pass_only_supersedes_the_same_test_and_requires_a_matching_tree() {
        let version = Version {
            commit: "end".into(),
            tree: "tree".into(),
            coverage: Default::default(),
        };
        let receipt = |key: &str, status: &str| ReviewCheck {
            command: "test".into(),
            command_key: key.into(),
            started_at: "t".into(),
            ended_at: Some("t".into()),
            version: Some("tree".into()),
            exit_code: Some(if status == "passed" { 0 } else { 1 }),
            summary: "summary".into(),
            status: status.into(),
        };
        let aggregate = |rows: &mut [ReviewCheck]| verification(rows, Some(&version), false);
        assert_eq!(
            aggregate(&mut [receipt("a", "passed"), receipt("b", "failed")]),
            "failed"
        );
        assert_eq!(
            aggregate(&mut [receipt("a", "passed"), receipt("a", "failed")]),
            "passed"
        );
        assert_eq!(
            aggregate(&mut [receipt("a", "passed"), receipt("b", "missing")]),
            "missing"
        );
        let mut row = receipt("a", "passed");
        row.version = Some("different".into());
        assert_eq!(aggregate(&mut [row]), "stale");
        assert_eq!(aggregate(&mut []), "not_run");
    }
    #[test]
    fn evidence_is_scoped_to_test_runners_and_sanitizes_parameters() {
        for other in [
            "echo success",
            "npm test || true",
            "npm test --if-present",
            "cargo test --no-run",
            "pytest --version",
            "cargo test; echo done",
            "npm test\ntrue",
            "python3 -c pass",
            "npx playwright install",
        ] {
            assert_eq!(test_command(other), None, "{other}");
        }
        assert_eq!(
            test_command("cargo test --locked").unwrap(),
            "cargo test --locked"
        );
        assert_eq!(
            test_command("python3 -B -m unittest").unwrap(),
            "python3 -B -m unittest"
        );
        assert_eq!(
            test_command("npm test --token=PRIVATE").unwrap(),
            "npm test …"
        );
    }
}
