use super::*;
use crate::{
    agent::{executor_client::ExecutorClient, tools::ToolCallContext},
    executor::ExecutorConfig,
    state::build_with_executor,
};
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
};

#[tokio::test]
async fn project_copy_and_seatbelt() -> Result<()> {
    if std::env::var_os("WENCY_GRANT_TEST").is_none() {
        let dir = tempfile::Builder::new().prefix("wency-grant-").tempdir()?;
        let root = dir.path().canonicalize()?;
        let data = root.join("state");
        for stage in ["exercise", "reopen"] {
            let outcome = Command::new(std::env::current_exe()?)
                .env_clear()
                .current_dir(&root)
                .env("WENCY_GRANT_TEST", stage)
                .env("HOME", &root)
                .env("TMPDIR", &root)
                .env("PATH", "/usr/bin:/bin")
                .env("DATA_DIR", &data)
                .env("FILES_DIR", data.join("files"))
                .env("WORKSPACE_DIR", data.join("workspace"))
                .env("SNAPSHOTS_DIR", data.join("snapshots"))
                .env("SANDBOX_MODE", "seatbelt")
                .env("SANDBOX_NETWORK", "0")
                .env("SNAPSHOTS_ENABLED", "0")
                .args([
                    "--exact",
                    "desktop::grants::tests::project_copy_and_seatbelt",
                    "--nocapture",
                ])
                .status()?;
            ensure!(outcome.success());
        }
        return Ok(());
    }
    let root = std::env::current_dir()?;
    let original = root.join("订单 项目");
    ensure!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("wency-grant-")
    );
    let reopening = std::env::var("WENCY_GRANT_TEST")? == "reopen";
    if !reopening {
        fs::create_dir(&original)?;
        fs::write(original.join("input.txt"), "原文件")?;
        fs::write(original.join(".env"), "hidden")?;
    }
    let config = Config::from_env()?;
    config.ensure_dirs()?;
    initialize(&config).await?;
    let state =
        build_with_executor(config, ExecutorClient::local(ExecutorConfig::from_env()?)).await?;
    let ctx = ToolCallContext {
        user_id: "default".into(),
        bot_id: "default".into(),
        ..Default::default()
    };
    let workspace = state.config.workspace_dir();
    let frame = |op: &str, access: &str| json!({"action":op,"path":original,"bot_id":"default","access":access});
    let read = frame("attach", "read");
    let write = frame("attach", "write");
    let save = frame("save", "");
    let revoke = frame("revoke", "");
    let e = &state.executor;
    if reopening {
        let status = action(&state, &frame("status", "")).await?;
        assert_eq!(status["folders"].as_array().unwrap().len(), 1);
        assert_eq!(action(&state, &frame("select", "")).await.is_err(), true);
        assert_eq!(status["access"], "write");
        let scope = ctx.executor_scope();
        assert_eq!(
            e.read(&scope, "out/result.txt", 0, 200)
                .await
                .map_err(anyhow::Error::msg)?["content"],
            "修改"
        );
        assert_eq!(action(&state, &save).await?["saved"], 1);
        assert_eq!(
            fs::read_to_string(original.join("out/second.txt"))?,
            "第二个"
        );
        assert_eq!(action(&state, &save).await?["saved"], 0);
        let changed = root.join("moved");
        fs::rename(&original, &changed)?;
        fs::create_dir(&original)?;
        assert!(action(&state, &save).await.is_err());
        assert_eq!(fs::read_dir(&original)?.count(), 0);
        action(&state, &revoke).await?;
        return Ok(());
    }
    assert_eq!(ctx.executor_scope(), "default");
    let other = root.join("private");
    fs::write(&other, "private")?;
    let link = original.join("link");
    symlink(&other, &link)?;
    assert!(action(&state, &read).await.is_err());
    fs::remove_file(&link)?;
    fs::hard_link(&other, &link)?;
    assert!(action(&state, &read).await.is_err());
    fs::remove_file(&link)?;
    assert_eq!(action(&state, &read).await?["files"], 1);
    let ro = ctx.executor_scope();
    assert_ne!(ro, base_scope("default", "other"));
    assert_eq!(
        e.read(&ro, "input.txt", 0, 200)
            .await
            .map_err(anyhow::Error::msg)?["content"],
        "原文件"
    );
    assert!(e.read(&ro, ".env", 0, 200).await.is_err());
    assert!(e.write(&ro, "output.txt", "forbidden").await.is_err());
    let command = e
        .exec(&ro, "cat input.txt; echo x > output.txt", None, 4)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(command["stdout"], "原文件");
    assert_ne!(command["exit_code"], 0);
    assert!(!workspace.join(&ro).join("output.txt").exists());
    assert!(action(&state, &save).await.is_err());
    let extra = root.join("direct");
    fs::create_dir(&extra)?;
    fs::write(extra.join("amount"), "23")?;
    let mut attach = json!({"action":"attach","access":"direct","path":extra,"bot_id":"default","temporary":true});
    let direct = action(&state, &attach).await?;
    let live = ctx.executor_scope();
    assert_ne!(live, ro);
    assert_eq!(direct["folders"].as_array().unwrap().len(), 2);
    assert!(action(&state, &attach).await.is_err());
    assert!(e.read(&ro, "input.txt", 0, 200).await.is_err());
    e.write(&live, "amount", "35")
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(fs::read_to_string(extra.join("amount"))?, "35");
    fs::write(extra.join("amount"), "43")?;
    let res = e
        .exec(&live, "cat amount > confirmed", None, 5)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(res["exit_code"], 0);
    assert_eq!(fs::read_to_string(extra.join("confirmed"))?, "43");
    let failed = e
        .exec(&live, "echo partial > amount; exit 1", None, 5)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(failed["exit_code"], 1);
    assert_eq!(fs::read_to_string(extra.join("amount"))?, "43");
    assert_eq!(
        e.read(&live, "amount", 0, 10)
            .await
            .map_err(anyhow::Error::msg)?["content"],
        "43"
    );
    assert!(e.process_start(&live, "true", None).await.is_err());
    fs::write(workspace.join(&live).join("amount"), "pending")?;
    fs::write(extra.join("amount"), "external")?;
    assert!(super::direct(&live, true).await.is_err());
    assert_eq!(fs::read_to_string(extra.join("amount"))?, "external");
    let fallback = action(&state, &frame("status", "")).await?;
    assert_eq!(fallback["access"], "write");
    assert_eq!(fallback["temporary"], true);
    assert!(
        action(
            &state,
            &json!({"action":"select","scope":live,"bot_id":"other"})
        )
        .await
        .is_err()
    );
    action(
        &state,
        &json!({"action":"select","scope":"","bot_id":"default"}),
    )
    .await?;
    assert_eq!(ctx.executor_scope(), "default");
    assert!(e.write(&live, "amount", "99").await.is_err());
    action(
        &state,
        &json!({"action":"select","scope":ro,"bot_id":"default"}),
    )
    .await?;
    assert_eq!(ctx.executor_scope(), ro);
    attach["action"] = json!("revoke");
    attach["scope"] = json!(live);
    action(&state, &attach).await?;
    assert!(extra.join("amount").is_file());
    assert!(!workspace.join(&live).exists());
    action(&state, &revoke).await?;
    assert!(!workspace.join(&ro).exists());
    assert!(e.read(&ro, "input.txt", 0, 200).await.is_err());
    sqlx::query(
        "INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c','T','2025','2025')",
    )
    .execute(&state.db)
    .await?;
    sqlx::query(
        "INSERT INTO turns(id,conversation_id,status,created_at) VALUES('t','c','running','2025')",
    )
    .execute(&state.db)
    .await?;
    assert!(action(&state, &write).await.is_err());
    sqlx::query("UPDATE turns SET status='completed' WHERE id='t'")
        .execute(&state.db)
        .await?;
    action(&state, &write).await?;
    let rw = ctx.executor_scope();
    assert_ne!(ro, rw);
    let attachment = state.config.files_dir_for_user("default").join("original");
    fs::write(&attachment, "attachment")?;
    let blocked = e
        .exec(&rw, "echo x > \"$WENCY_FILES/original\"", None, 4)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_ne!(blocked["exit_code"], 0);
    assert!(
        e.write(&rw, attachment.to_str().unwrap(), "x")
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(&attachment)?, "attachment");
    e.write(&rw, "input.txt", "修改")
        .await
        .map_err(anyhow::Error::msg)?;
    let command = e
        .exec(&rw, "mkdir out && cat input.txt > out/result.txt", None, 4)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(command["exit_code"], 0);
    assert_eq!(fs::read_to_string(original.join("input.txt"))?, "原文件");
    assert!(!original.join("out/result.txt").exists());
    assert_eq!(action(&state, &save).await?["saved"], 2);
    assert_eq!(fs::read_to_string(original.join("out/result.txt"))?, "修改");
    assert_eq!(action(&state, &save).await?["saved"], 0);
    fs::write(original.join("input.txt"), "外部编辑")?;
    e.write(&rw, "input.txt", "再次修改")
        .await
        .map_err(anyhow::Error::msg)?;
    assert!(action(&state, &save).await.is_err());
    assert_eq!(fs::read_to_string(original.join("input.txt"))?, "外部编辑");
    fs::remove_file(original.join("input.txt"))?;
    symlink(&other, original.join("input.txt"))?;
    assert!(action(&state, &save).await.is_err());
    assert_eq!(fs::read_to_string(&other)?, "private");
    let indirect = workspace.join(&rw).join("link");
    symlink(&other, &indirect)?;
    assert!(e.read(&rw, "link", 0, 200).await.is_err());
    use crate::executor::guard;
    assert!(guard::read(&indirect).is_err());
    assert!(guard::write(&indirect, b"x", false).await.is_err());
    fs::remove_file(&indirect)?;
    fs::hard_link(&other, &indirect)?;
    assert!(guard::read(&indirect).is_err());
    assert!(guard::write(&indirect, b"x", false).await.is_err());
    let child = workspace.join(&rw).join("nested");
    symlink(&root, &child)?;
    assert!(guard::read(&child.join("private")).is_err());
    assert!(
        guard::write(&child.join("private"), b"x", false)
            .await
            .is_err()
    );
    assert!(e.write(&rw, "link", "forbidden").await.is_err());
    assert_eq!(fs::read_to_string(&other)?, "private");
    let job = e
        .process_start(&rw, "sleep 30", None)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(job["status"], "running");
    assert!(
        e.read(&rw, "input.txt", 0, 200)
            .await
            .unwrap_err()
            .contains("后台进程")
    );
    assert!(
        e.write(&rw, "blocked.txt", "x")
            .await
            .unwrap_err()
            .contains("后台进程")
    );
    assert!(
        action(&state, &save)
            .await
            .unwrap_err()
            .to_string()
            .contains("后台进程")
    );
    sqlx::query("UPDATE turns SET status='waiting_approval' WHERE id='t'")
        .execute(&state.db)
        .await?;
    sqlx::query("INSERT INTO approvals(id,turn_id,tool_call_id,tool_name,action_json,reason,status,created_at,expires_at) VALUES('a','t','x','shell','{}','exercise','pending','2025','2099')").execute(&state.db).await?;
    action(&state, &revoke).await?;
    assert_eq!(
        e.resources(&rw, "status")
            .await
            .map_err(anyhow::Error::msg)?["active"],
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM approvals WHERE id='a'")
            .fetch_one(&state.db)
            .await?,
        "cancelled"
    );
    assert_eq!(ctx.executor_scope(), "default");
    assert!(!workspace.join(rw).exists());
    fs::remove_file(original.join("input.txt"))?;
    action(&state, &write).await?;
    let scope = ctx.executor_scope();
    e.write(&scope, "first.txt", "第一个")
        .await
        .map_err(anyhow::Error::msg)?;
    e.write(&scope, "out/second.txt", "第二个")
        .await
        .map_err(anyhow::Error::msg)?;
    fs::set_permissions(original.join("out"), fs::Permissions::from_mode(0o500))?;
    let error = action(&state, &save).await.unwrap_err();
    fs::set_permissions(original.join("out"), fs::Permissions::from_mode(0o700))?;
    assert!(error.to_string().contains("已保存 1 个文件"), "{error}");
    assert_eq!(fs::read_to_string(original.join("first.txt"))?, "第一个");
    assert!(!original.join("out/second.txt").exists());
    let legacy = BTreeMap::from([(
        "default",
        STORE
            .get()
            .unwrap()
            .folders("default")
            .selected()
            .unwrap()
            .clone(),
    )]);
    let old = tempfile::tempdir()?;
    fs::write(
        old.path().join("workspace-grants.json"),
        serde_json::to_vec(&legacy)?,
    )?;
    assert_eq!(
        load_grants(old.path())?["default"]
            .selected()
            .unwrap()
            .scope,
        scope
    );
    attach["action"] = json!("attach");
    action(&state, &attach).await?;
    action(
        &state,
        &json!({"action":"select","scope":scope,"bot_id":"default"}),
    )
    .await?;
    Ok(())
}
