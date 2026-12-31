use super::*;
use serde_yaml_ng::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
    time::Duration,
};

const MAX_ARCHIVE: usize = 32 * 1024 * 1024;
const MAX_TOTAL: usize = 12 * 1024 * 1024;
const MAX_COUNT: usize = 256;
const DOC: &str = "SKILL.md";
pub type Upload = Vec<(String, Vec<u8>)>;

pub fn market() -> ApiResult<Vec<MarketSkill>> {
    let mut items: Vec<_> = crate::services::library::catalog()?
        .into_iter()
        .map(|m| MarketSkill {
            category: if m.kind == "project" {
                "开发"
            } else {
                "办公"
            }
            .into(),
            source: format!("market:{}", m.name),
            name: m.name,
            title: m.title,
            description: m.description,
        })
        .collect();
    for (name, title, category, description) in [
        (
            "pdf",
            "PDF 文档",
            "办公",
            "读取、创建和检查 PDF，核对页面渲染和排版。",
        ),
        (
            "jupyter-notebook",
            "Jupyter 笔记本",
            "数据",
            "创建和修改用于实验、分析或教学的笔记本。",
        ),
        (
            "gh-address-comments",
            "处理代码评审",
            "开发",
            "整理当前分支的 GitHub 评审意见并逐条处理。",
        ),
        (
            "playwright",
            "浏览器操作",
            "开发",
            "从终端操作浏览器，复现交互、采集页面和截图。",
        ),
        (
            "notion-meeting-intelligence",
            "会议准备",
            "办公",
            "根据 Notion 资料整理议程和参会者阅读材料。",
        ),
        (
            "gh-fix-ci",
            "检查 CI 失败",
            "开发",
            "定位 GitHub Actions 失败的检查，整理日志与修复计划。",
        ),
    ] {
        items.push(MarketSkill {
            name: name.into(),
            title: title.into(),
            category: category.into(),
            description: description.into(),
            source: format!("https://github.com/openai/skills/tree/main/skills/.curated/{name}"),
        });
    }
    Ok(items)
}

pub(super) fn github(source: &str) -> ApiResult<(String, String)> {
    let rest = source
        .strip_prefix("https://github.com/")
        .ok_or("请粘贴 GitHub 公开仓库或技能目录的 HTTPS 链接")?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let owner = parts.next().unwrap_or_default();
    let repo = parts.next().unwrap_or_default().trim_end_matches(".git");
    let mode = parts.next();
    let branch = match mode {
        None => "HEAD",
        Some("tree" | "blob") => parts.next().ok_or("请补充 GitHub 分支")?,
        _ => return Err("请使用仓库、目录或 SKILL.md 链接".into()),
    };
    for s in [owner, repo, branch] {
        if s.is_empty()
            || s.len() > 128
            || matches!(s, "." | "..")
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err("请检查 GitHub 用户、仓库和分支名".into());
        }
    }
    let mut path = parts.collect::<Vec<_>>();
    if mode == Some("blob") && path.pop() != Some(DOC) {
        return Err("请选择 SKILL.md 文件".into());
    }
    let path = path.join("/");
    if !path.is_empty() {
        check_path(&path)?
    }
    Ok((
        format!("https://codeload.github.com/{owner}/{repo}/zip/{branch}"),
        path,
    ))
}

async fn fetch(url: &str) -> ApiResult<Vec<u8>> {
    let unavailable = |_: reqwest::Error| {
        ApiError::ServiceUnavailable("连接 GitHub 失败，请重试或改用本地 ZIP".into())
    };
    let mut res = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(25))
        .user_agent("Wency-Skills")
        .build()
        .map_err(unavailable)?
        .get(url)
        .send()
        .await
        .map_err(unavailable)?;
    if !res.status().is_success() {
        return Err(format!(
            "GitHub 返回 {}，请检查公开仓库和分支，或选择本地 ZIP",
            res.status()
        )
        .into());
    }
    let mut bytes = vec![];
    while let Some(chunk) = res.chunk().await.map_err(unavailable)? {
        if bytes.len() + chunk.len() > MAX_ARCHIVE {
            return Err("仓库超过 32 MB，请下载后选择本地技能文件夹".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn check_path(path: &str) -> ApiResult<()> {
    if path.len() > 512
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|p| {
            matches!(p, "" | "." | "..")
                || p.len() > 200
                || p.trim() != p
                || p.eq_ignore_ascii_case(".git")
        })
    {
        return Err("技能包包含无效路径，请检查目录和文件名".into());
    }
    Ok(())
}
fn skip(path: &str) -> bool {
    path.split('/').any(|p| {
        matches!(
            p,
            "__MACOSX" | ".DS_Store" | "__pycache__" | "node_modules" | ".venv"
        )
    })
}
fn directory_root(
    zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    paths: &[(usize, String)],
    name: &str,
) -> ApiResult<String> {
    let mut root = None;
    let mut count = 0;
    for (i, path) in paths {
        let Some(parent) = path
            .strip_suffix(DOC)
            .filter(|s| s.is_empty() || s.ends_with('/'))
        else {
            continue;
        };
        count += 1;
        if count > 512 {
            return Err("技能目录超过 512 个，请从 GitHub 指定子目录".into());
        }
        let file = zip.by_index(*i).map_err(|_| "读取技能目录失败")?;
        if file.is_symlink() {
            continue;
        }
        let mut buf = Vec::new();
        file.take(16400)
            .read_to_end(&mut buf)
            .map_err(|_| "读取技能说明失败")?;
        let raw = String::from_utf8_lossy(&buf);
        let Ok((header, _)) = split(&raw) else {
            continue;
        };
        let Ok(meta) = serde_yaml_ng::from_str::<Value>(header) else {
            continue;
        };
        if scalar(&meta["name"]) == name {
            if root.is_some() {
                return Err(format!("仓库中有多个「{name}」，请从 GitHub 指定目录").into());
            }
            root = Some(parent.trim_end_matches('/').to_owned());
        }
    }
    root.ok_or_else(|| format!("仓库中未找到「{name}」，请核对技能来源").into())
}

fn read_zip(
    source: String,
    bytes: Vec<u8>,
    folder: &str,
    choice: Option<&str>,
) -> ApiResult<Prepared> {
    let github = source != "local";
    let invalid = |_| ApiError::BadRequest("请使用完整的 ZIP 文件".into());
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    if zip.len() > 16000 {
        return Err("压缩包条目过多，请选择单个技能文件夹".into());
    }
    let commit = if github {
        String::from_utf8_lossy(zip.comment())
            .chars()
            .take(12)
            .collect()
    } else {
        String::new()
    };
    let mut paths = vec![];
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(invalid)?;
        if f.is_dir() {
            continue;
        }
        let mut path = f.name();
        if github {
            path = path.split_once('/').ok_or("仓库目录无效")?.1
        }
        if skip(path) {
            continue;
        }
        check_path(path)?;
        paths.push((i, path.to_owned()));
    }
    let root = if source.starts_with(directory::PREFIX) {
        let (_, name) = directory::repository(&source)?;
        let selected = directory_root(&mut zip, &paths, name)?;
        if choice.is_some_and(|path| path != selected) {
            return Err("技能目录已变化，请核对来源".into());
        }
        selected
    } else {
        match select(paths.iter().map(|(_, s)| s.as_str()), folder, choice)? {
            Selection::One(root) => root,
            Selection::Many(choices) => return Ok(Prepared::choices(choices)),
        }
    };
    let base = prefix(&root);
    let mut files = vec![];
    let mut size = 0;
    for (i, path) in paths {
        if !path.starts_with(&base) {
            continue;
        }
        let f = zip.by_index(i).map_err(invalid)?;
        if f.is_symlink()
            || f.unix_mode()
                .is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000))
        {
            return Err("请将技能包中的链接替换为普通文件".into());
        }
        if files.len() >= MAX_COUNT || f.size() > (MAX_TOTAL - size) as u64 {
            return Err("单个技能最多 256 个文件，解压后合计 12 MB".into());
        }
        let mut data = vec![];
        f.take((MAX_TOTAL - size + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|_| "读取 ZIP 文件失败")?;
        size += data.len();
        if size > MAX_TOTAL {
            return Err("解压后的技能超过 12 MB".into());
        }
        files.push((path, data));
    }
    assemble(source, root, files, commit)
}

fn prefix(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!("{path}/")
    }
}

enum Selection {
    One(String),
    Many(Vec<String>),
}

fn select<'a>(
    paths: impl Iterator<Item = &'a str>,
    folder: &str,
    choice: Option<&str>,
) -> ApiResult<Selection> {
    let start = prefix(folder);
    let roots: Vec<_> = paths
        .filter(|s| s.starts_with(&start))
        .filter_map(|s| s.strip_suffix(DOC))
        .filter(|s| s.is_empty() || s.ends_with('/'))
        .map(|s| s.trim_end_matches('/').to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if roots.is_empty() {
        return Err("所选目录中没有 SKILL.md，请重新选择".into());
    }
    if let Some(chosen) = choice {
        if roots.iter().any(|s| s == chosen) {
            return Ok(Selection::One(chosen.into()));
        }
        return Err("未找到指定的技能目录，请重新选择".into());
    }
    if roots.len() == 1 || roots[0] == folder {
        return Ok(Selection::One(roots[0].clone()));
    }
    if roots.len() > 512 {
        return Err("技能目录超过 512 个，请指定子目录".into());
    }
    Ok(Selection::Many(roots))
}

pub(super) fn split(raw: &str) -> ApiResult<(&str, &str)> {
    let raw = raw.trim_start_matches('\u{feff}');
    let rest = raw
        .strip_prefix("---\n")
        .or_else(|| raw.strip_prefix("---\r\n"))
        .ok_or("请在 SKILL.md 开头用 --- 包围 name 和 description")?;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Ok((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
        if offset > 16384 {
            break;
        }
    }
    Err("请检查 SKILL.md 的 YAML 头部和结束分隔线".into())
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn parse(
    source: String,
    path: String,
    files: BTreeMap<String, Vec<u8>>,
    commit: String,
) -> ApiResult<Prepared> {
    let raw = std::str::from_utf8(files.get(DOC).ok_or("缺少 SKILL.md")?)
        .map_err(|_| "请使用 UTF-8 编码的 SKILL.md")?;
    let (head, body) = split(raw)?;
    if body.trim().is_empty() || body.chars().count() > 100000 || raw.contains('\0') {
        return Err("请填写 1 至 100000 字的技能正文".into());
    }
    let meta: Value =
        serde_yaml_ng::from_str(head).map_err(|_| "请检查 SKILL.md 开头的 YAML 格式")?;
    let name = scalar(&meta["name"]);
    if !valid_name(&name) {
        return Err(
            "name 需以小写字母或数字开头，仅含小写字母、数字、短横线或下划线，最多 64 位".into(),
        );
    }
    let description = scalar(&meta["description"]);
    if description.is_empty() || description.chars().count() > 1024 {
        return Err("请在 SKILL.md 中填写 1 至 1024 字的 description".into());
    }
    let mut hash = Sha256::new();
    let mut scripts = vec![];
    let mut dependencies = vec![];
    for (key, data) in &files {
        hash.update((key.len() as u64).to_be_bytes());
        hash.update(key);
        hash.update((data.len() as u64).to_be_bytes());
        hash.update(data);
        let lower = key.to_ascii_lowercase();
        let file = lower.rsplit('/').next().unwrap_or_default();
        if matches!(
            file,
            "pyproject.toml"
                | "package.json"
                | "cargo.toml"
                | "pipfile"
                | "environment.yml"
                | "gemfile"
                | "go.mod"
                | "uv.lock"
        ) || file.starts_with("requirements")
        {
            dependencies.push(key.clone());
        } else if lower.starts_with("scripts/")
            || data.starts_with(b"#!")
            || matches!(
                file.rsplit('.').next(),
                Some(
                    "py" | "js"
                        | "cjs"
                        | "mjs"
                        | "ts"
                        | "sh"
                        | "bash"
                        | "zsh"
                        | "cmd"
                        | "bat"
                        | "ps1"
                        | "exe"
                        | "rb"
                        | "pl"
                        | "wasm"
                )
            )
        {
            scripts.push(key.clone());
        }
    }
    let digest = format!("{:x}", hash.finalize());
    let version = [
        scalar(&meta["metadata"]["version"]),
        scalar(&meta["version"]),
        commit,
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or_else(|| digest[..12].to_owned());
    let mut tools = match &meta["allowed-tools"] {
        Value::Sequence(list) => list.iter().map(scalar).filter(|s| !s.is_empty()).collect(),
        v => scalar(v)
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    };
    if source.starts_with("market:") {
        let m = crate::services::library::catalog()?
            .into_iter()
            .find(|m| m.name == name)
            .ok_or("请选择市场中的技能")?;
        tools = m.tools;
    }
    let package = SkillPackage {
        name,
        description,
        source,
        path,
        version,
        digest,
        tools,
        compatibility: scalar(&meta["compatibility"]),
        files: files.keys().cloned().collect(),
        bytes: files.values().map(Vec::len).sum(),
        scripts,
        dependencies,
    };
    Ok(Prepared {
        preview: PackagePreview {
            choices: vec![],
            package: Some(package),
            content: raw.to_owned(),
        },
        files,
    })
}

pub async fn prepare(
    source: &str,
    choice: Option<String>,
    mut uploads: Upload,
) -> ApiResult<Prepared> {
    let mut source = match source.trim().strip_prefix("https://www.skills.sh/") {
        Some(rest) => format!("{}{rest}", directory::PREFIX),
        None => source.trim().to_owned(),
    };
    if source.len() > 1200 || source.contains(['?', '#']) {
        return Err("请使用不带查询参数和锚点的技能地址".into());
    }
    if source != "local" {
        if !uploads.is_empty() {
            return Err("每次请选择一种来源".into());
        }
        if let Some(name) = source.strip_prefix("market:") {
            let m = crate::services::library::catalog()?
                .into_iter()
                .find(|m| m.name == name)
                .ok_or("市场中没有此技能")?;
            uploads.push((DOC.into(), m.content.into_bytes()));
        } else {
            let (url, path) = if source.starts_with(directory::PREFIX) {
                source = source.trim_end_matches('/').to_owned();
                let (repo, _) = directory::repository(&source)?;
                github(&format!("https://github.com/{repo}"))?
            } else {
                github(&source)?
            };
            let bytes = fetch(&url).await?;
            return tokio::task::spawn_blocking(move || {
                read_zip(source, bytes, &path, choice.as_deref())
            })
            .await
            .map_err(ApiError::internal)?;
        }
    }
    tokio::task::spawn_blocking(move || {
        if uploads.len() == 1 {
            let (name, data) = uploads.pop().unwrap();
            if name.to_lowercase().ends_with(".zip") {
                return read_zip(source, data, "", choice.as_deref());
            } else if !name.contains('/') && name.to_lowercase().ends_with(".md") {
                uploads.push((DOC.into(), data));
            } else {
                uploads.push((name, data))
            }
        }
        uploads.retain(|(path, _)| !skip(path));
        for (path, _) in &uploads {
            check_path(path)?
        }
        match select(
            uploads.iter().map(|(s, _)| s.as_str()),
            "",
            choice.as_deref(),
        )? {
            Selection::One(root) => assemble(source, root, uploads, String::new()),
            Selection::Many(choices) => Ok(Prepared::choices(choices)),
        }
    })
    .await
    .map_err(ApiError::internal)?
}
fn assemble(source: String, root: String, uploads: Upload, commit: String) -> ApiResult<Prepared> {
    let base = prefix(&root);
    let mut files = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut total = 0;
    for (path, data) in uploads {
        let Some(relative) = path.strip_prefix(&base) else {
            continue;
        };
        total += data.len();
        if files.len() >= MAX_COUNT || total > MAX_TOTAL {
            return Err("单个技能最多 256 个文件，合计 12 MB".into());
        }
        if !seen.insert(relative.to_lowercase()) {
            return Err("技能包中有同名文件，请检查大小写".into());
        }
        files.insert(relative.to_owned(), data);
    }
    parse(source, root, files, commit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    const GOOD: &str = "---\nname: brief\ndescription: concise summary\n---\nSummarize";
    fn archive(names: &[&str], link: bool) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(vec![]));
        let options = SimpleFileOptions::default();
        for name in names {
            zip.start_file(*name, options).unwrap();
            zip.write_all(GOOD.as_bytes()).unwrap();
        }
        if link {
            zip.add_symlink("notes", "../data", options).unwrap()
        }
        zip.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn zip_selection_and_archive_boundaries() {
        let bytes = archive(
            &[
                "demo/a/SKILL.md",
                "demo/b/SKILL.md",
                "demo/b/references/help.md",
                "demo/other.md",
            ],
            false,
        );
        let input = || vec![("bundle.zip".into(), bytes.clone())];
        let preview = prepare("local", None, input()).await.unwrap();
        assert_eq!(preview.preview.choices, ["demo/a", "demo/b"]);
        let selected = prepare("local", Some("demo/b".into()), input())
            .await
            .unwrap();
        assert_eq!(
            selected.selected().unwrap().files,
            ["SKILL.md", "references/help.md"]
        );
        assert!(
            prepare("local", Some("demo".into()), input())
                .await
                .is_err()
        );
        for (other, link) in [
            ("../escape", false),
            ("/escape", false),
            ("C:\\bad", false),
            ("docs/a", true),
            ("skill.md", false),
        ] {
            let bytes = archive(&["SKILL.md", other], link);
            assert!(
                prepare("local", None, vec![("bad.zip".into(), bytes)])
                    .await
                    .is_err(),
                "{other}"
            );
        }
        let big = vec![
            ("SKILL.md".into(), GOOD.as_bytes().to_vec()),
            ("asset".into(), vec![0; MAX_TOTAL]),
        ];
        assert!(prepare("local", None, big).await.is_err());
    }

    #[tokio::test]
    async fn managed_files_remain_separate_from_personal_skills() {
        let dir = tempfile::tempdir().unwrap();
        let store = SkillStore::new(dir.path().into());
        let input = || {
            vec![
                ("SKILL.md".into(), GOOD.replace('\n', "\r\n").into_bytes()),
                ("references/a".into(), b"guide".to_vec()),
            ]
        };
        store.upsert("brief", "mine", "private", None).unwrap();
        assert!(
            store
                .install(prepare("local", None, input()).await.unwrap(), None)
                .is_err()
        );
        assert_eq!(store.get("brief").unwrap().content, "private");
        store.delete("brief").unwrap();
        let item = store
            .install(prepare("local", None, input()).await.unwrap(), None)
            .unwrap();
        assert_eq!(store.read_file("brief", "references/a").unwrap(), "guide");
        assert!(store.write_file("brief", "references/a", "change").is_err());
        assert!(store.read_file("brief", "../brief.json").is_err());
        assert!(store.context_for(&["brief".into()]).contains("Summarize"));
        store
            .change_package("brief", &item.revision, "disable")
            .unwrap();
        assert!(store.get("brief").is_none());
        assert!(store.context_for(&["brief".into()]).is_empty());
        assert!(store.read_file("brief", "references/a").is_err());
        assert!(store.upsert("brief", "name", "other", None).is_err());
        let disabled = store.installed("brief").unwrap();
        store
            .change_package("brief", &disabled.revision, "uninstall")
            .unwrap();
        assert!(store.installations().unwrap().is_empty());
        assert_eq!(fs::read_dir(store.packages_dir()).unwrap().count(), 0);
    }

    #[test]
    fn skills_sh_selects_by_manifest_and_rejects_substitution() {
        let source = "https://skills.sh/o/r/brief";
        let mut zip = ZipWriter::new(Cursor::new(vec![]));
        for (path, data) in [
            (
                "r-HEAD/skills/brief/SKILL.md",
                GOOD.replace("brief", "other"),
            ),
            ("r-HEAD/skills/summary/SKILL.md", GOOD.to_owned()),
            ("r-HEAD/skills/summary/guide.md", "notes".into()),
        ] {
            zip.start_file(path, SimpleFileOptions::default()).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        let repo = zip.finish().unwrap().into_inner();
        let selected = read_zip(source.into(), repo.clone(), "", None).unwrap();
        let m = selected.selected().unwrap();
        assert_eq!(m.name, "brief");
        assert_eq!(m.path, "skills/summary");
        assert_eq!(m.files, ["SKILL.md", "guide.md"]);
        assert_eq!(m.source, source);
        assert!(read_zip(source.into(), repo.clone(), "", Some("skills/brief")).is_err());
        assert!(read_zip("https://skills.sh/o/r/missing".into(), repo, "", None).is_err());
        assert!(
            read_zip(
                source.into(),
                archive(&["r/a/SKILL.md", "r/b/SKILL.md"], false),
                "",
                None
            )
            .is_err()
        );
    }

    #[test]
    fn github_is_limited_to_public_repository_addresses() {
        for address in [
            "https://github.com.evil.com/a/b",
            "http://github.com/a/b",
            "https://github.com/user/../repo",
            "https://github.com/o/r/tree/main/../x",
            "https://github.com/o/r/blob/main/a.txt",
        ] {
            assert!(github(address).is_err());
        }
        assert_eq!(
            github("https://github.com/o/r.git").unwrap().0,
            "https://codeload.github.com/o/r/zip/HEAD"
        );
        let url = "https://github.com/o/r/blob/main/dir/SKILL.md";
        let (endpoint, folder) = github(url).unwrap();
        assert_eq!(endpoint, "https://codeload.github.com/o/r/zip/main");
        let repo = archive(&["r-main/dir/SKILL.md", "r-main/ignored/SKILL.md"], false);
        let result = read_zip(url.into(), repo, &folder, None).unwrap();
        assert_eq!(result.selected().unwrap().path, "dir");
    }
}
