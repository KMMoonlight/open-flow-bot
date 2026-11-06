//! 前端类型的**新鲜度守卫**。
//!
//! 响应结构体上的 `#[ts(export)]` 会在跑测试时写文件，但那只保证"跑过测试后是新的"；
//! 如果改完结构体没跑测试就提交，仓库里的 `.ts` 就悄悄过期了。这里重新生成一遍，
//! 与仓库里的版本逐字比对——不一致就失败。
//!
//! 类型清单来自 `api_types::API_TYPES`（与导出函数同一份，不会各自漂移）。
//!
//! 重新生成：`UPDATE_API_TYPES=1 cargo test --test api_types`。

use std::path::Path;

fn repo_types_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../admin/src/api-types")
}

#[test]
fn generated_types_are_up_to_date() {
    let dir = repo_types_dir();
    let update = std::env::var("UPDATE_API_TYPES").as_deref() == Ok("1");

    for name in personal_agent_backend::api_types::API_TYPES {
        let name = *name;
        let generated = personal_agent_backend::api_types::api_type_source(name)
            .unwrap_or_else(|error| panic!("生成 {name} 失败: {error}"));
        let path = dir.join(format!("{name}.ts"));
        if update {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &generated).unwrap();
            continue;
        }
        let checked_in = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "缺少 {}（{error}）。跑 UPDATE_API_TYPES=1 cargo test --test api_types 生成",
                path.display()
            )
        });
        assert_eq!(
            generated,
            checked_in,
            "{} 已过期：结构体改了但没重新生成前端类型。跑 `cargo test` 会更新它。",
            path.display()
        );
    }
}

/// 生成文件之间的 `import type { X } from "./X"` 必须能找到对应文件。
///
/// 这条守卫是被真事故逼出来的：`#[serde(untagged)]` 联合类型会引用同目录下的其他类型，
/// 如果那些类型没登记进 `API_TYPES`，它的 `.ts` 就不会被生成——**新鲜度守卫照样全绿**
/// （该文件本身内容没错），但 `tsc` 在引用处报 TS2307。只比对文件内容抓不到这个。
#[test]
fn generated_imports_resolve() {
    let dir = repo_types_dir();
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("ts") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for line in text.lines() {
            let Some(rest) = line.split("from \"./").nth(1) else {
                continue;
            };
            let Some(name) = rest.split('"').next() else {
                continue;
            };
            if !dir.join(format!("{name}.ts")).exists() {
                missing.push(format!(
                    "{} 引用了 ./{name}，但没有 {name}.ts（忘了登记进 API_TYPES？）",
                    path.file_name().unwrap().to_string_lossy()
                ));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "生成类型之间有不存在的引用:\n{}",
        missing.join("\n")
    );
}
