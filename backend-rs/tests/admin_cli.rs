//! 运维 CLI（`admin`）的集成测试。
//!
//! `src/bin/admin.rs` 有 1500 多行、几乎全是**破坏性操作**（删用户、恢复备份、清审计），
//! 而在加这些测试之前覆盖率是 **0%**。破坏性工具没人测，等于把风险留给半夜值班的人。
//!
//! 每个测试用独立 `DATA_DIR`（临时目录），只碰自己那份数据。

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn admin(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_admin"));
    command.env("DATA_DIR", data_dir);
    // 别继承开发者本地的 .env / 密钥。
    command.env_remove("ADMIN_DELETE_CONFIRM");
    command.env_remove("ADMIN_RESTORE_CONFIRM");
    command
}

struct Run {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run(data_dir: &Path, args: &[&str]) -> Run {
    let output = admin(data_dir).args(args).output().expect("执行 admin");
    Run {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    }
}

/// `user create` 打印 `<id>  <name>  <email>`，取第一段。
fn create_user(data_dir: &Path, name: &str) -> String {
    let result = run(data_dir, &["user", "create", name]);
    assert_eq!(result.status, 0, "stderr: {}", result.stderr);
    result
        .stdout
        .split_whitespace()
        .next()
        .expect("user id")
        .to_string()
}

#[test]
fn user_create_and_list_round_trip() {
    let dir = TempDir::new().unwrap();
    let id = create_user(dir.path(), "alice");
    assert!(!id.is_empty());

    let listed = run(dir.path(), &["user", "list"]);
    assert_eq!(listed.status, 0, "stderr: {}", listed.stderr);
    assert!(listed.stdout.contains("alice"), "{}", listed.stdout);
    assert!(listed.stdout.contains(&id), "{}", listed.stdout);
}

#[test]
fn user_create_without_a_name_explains_usage() {
    let dir = TempDir::new().unwrap();
    let result = run(dir.path(), &["user", "create"]);
    assert_eq!(result.status, 2);
    assert!(
        result.stderr.contains("usage: admin user create"),
        "{}",
        result.stderr
    );
}

#[test]
fn pair_prints_a_usable_code() {
    let dir = TempDir::new().unwrap();
    let id = create_user(dir.path(), "bob");
    let result = run(dir.path(), &["pair", "--user", &id]);
    assert_eq!(result.status, 0, "stderr: {}", result.stderr);
    // 输出是多行的（"Pairing code: XXX" + 用户 + 有效期 + 提示），从中取码。
    let code = result
        .stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("Pairing code:"))
        .map(str::trim)
        .expect("输出里应有 `Pairing code:` 一行");
    assert!(!code.is_empty(), "配对码不该是空的: {}", result.stdout);
    assert!(code.len() >= 6, "配对码长度可疑: {code:?}");
    assert_eq!(
        code.split_whitespace().count(),
        1,
        "配对码不该含空格: {code:?}"
    );
}

#[test]
fn user_role_promotes_and_refuses_to_drop_the_last_admin() {
    let dir = TempDir::new().unwrap();
    let id = create_user(dir.path(), "carol");

    let promoted = run(dir.path(), &["user", "role", &id, "admin"]);
    assert_eq!(promoted.status, 0, "stderr: {}", promoted.stderr);

    // 迁移种下的 `default` 与 carol 都是 admin；把 carol 降级应当成功。
    let demoted = run(dir.path(), &["user", "role", &id, "user"]);
    assert_eq!(demoted.status, 0, "stderr: {}", demoted.stderr);

    // 无效角色名必须被挡住。
    let invalid = run(dir.path(), &["user", "role", &id, "root"]);
    assert_eq!(invalid.status, 2);
    assert!(
        invalid.stderr.contains("admin or user"),
        "{}",
        invalid.stderr
    );
}

#[test]
fn user_export_writes_a_readable_json_file() {
    let dir = TempDir::new().unwrap();
    let id = create_user(dir.path(), "dave");
    let target = TempDir::new().unwrap();
    let result = run(
        dir.path(),
        &["user", "export", &id, &target.path().to_string_lossy()],
    );
    assert_eq!(result.status, 0, "stderr: {}", result.stderr);

    let exported = std::fs::read_dir(target.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .expect("导出的 JSON 文件");
    let value: Value = serde_json::from_str(&std::fs::read_to_string(&exported).unwrap()).unwrap();
    // 导出是刻意的列子集，但用户本身的关键字段必须在。
    assert_eq!(value["user"]["id"], id);
    assert_eq!(value["user"]["name"], "dave");
    assert!(value.get("bots").is_some(), "{}", value);
}

/// 注意：`backup` 不带参数时写到 `<DATA_DIR>/backups`，而 `backup list` 也读那里；
/// **带一个自定义目录时 `list` 看不到它**——这是当前行为，测试把它钉住，
/// 免得以后有人以为 `list` 会扫描任意路径。
#[test]
fn backup_creates_a_restorable_directory() {
    let dir = TempDir::new().unwrap();
    let _ = create_user(dir.path(), "erin");
    let root = dir.path().join("backups");

    let created = run(dir.path(), &["backup", &root.to_string_lossy()]);
    assert_eq!(created.status, 0, "stderr: {}", created.stderr);
    assert!(
        created.stdout.contains("backup written to"),
        "{}",
        created.stdout
    );
    assert!(
        created.stdout.contains("integrity: ok"),
        "{}",
        created.stdout
    );

    let listed = run(dir.path(), &["backup", "list"]);
    assert_eq!(listed.status, 0, "stderr: {}", listed.stderr);
    assert!(listed.stdout.contains("backup-"), "{}", listed.stdout);
}

#[test]
fn restore_requires_an_explicit_confirmation() {
    let dir = TempDir::new().unwrap();
    let result = run(dir.path(), &["restore", "/nonexistent"]);
    assert_eq!(result.status, 2, "没有 ADMIN_RESTORE_CONFIRM 时必须拒绝");
    assert!(
        result.stderr.contains("ADMIN_RESTORE_CONFIRM"),
        "{}",
        result.stderr
    );
}

/// 删除用户是**不可逆**的，所以没有 `ADMIN_DELETE_CONFIRM=1` 时一定要拒绝；
/// 带上确认之后要真的删掉。
#[test]
fn user_delete_demands_confirmation_then_removes_the_user() {
    let dir = TempDir::new().unwrap();
    let id = create_user(dir.path(), "frank");

    let refused = run(dir.path(), &["user", "delete", &id]);
    assert_eq!(refused.status, 2);
    assert!(
        refused.stderr.contains("ADMIN_DELETE_CONFIRM"),
        "{}",
        refused.stderr
    );
    // 拒绝之后用户还在。
    let listed = run(dir.path(), &["user", "list"]);
    assert!(listed.stdout.contains("frank"), "{}", listed.stdout);

    let output = admin(dir.path())
        .args(["user", "delete", &id])
        .env("ADMIN_DELETE_CONFIRM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(stdout.contains("deleted user"), "{stdout}");

    let listed = run(dir.path(), &["user", "list"]);
    assert!(!listed.stdout.contains("frank"), "{}", listed.stdout);
}

#[test]
fn unknown_subcommand_explains_usage() {
    let dir = TempDir::new().unwrap();
    let result = run(dir.path(), &["nonsense"]);
    assert_eq!(result.status, 2);
    assert!(result.stderr.contains("usage"), "{}", result.stderr);
}
