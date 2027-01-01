mod document;
pub mod packages;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::db::now_iso;

pub async fn record_usage(db: &SqlitePool, user_id: &str, skill: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO skill_usage(user_id, skill, use_count, last_used_at) VALUES(?, ?, 1, ?) \
         ON CONFLICT(user_id, skill) DO UPDATE SET use_count = use_count + 1, last_used_at = excluded.last_used_at",
    )
    .bind(user_id)
    .bind(skill)
    .bind(now_iso())
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Clone)]
pub struct SkillStore {
    root: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    pub content: String,
    pub path: String,
    pub updated_at: String,
    pub pinned: bool,
}

impl SkillStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn list(&self) -> Vec<SkillMeta> {
        let mut skills = self.personal();
        skills.extend(
            self.installations()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|item| self.package_skill(item)),
        );
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        skills
    }

    pub fn personal(&self) -> Vec<SkillMeta> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return vec![];
        };
        let mut skills: Vec<SkillMeta> = entries
            .flatten()
            .filter(|entry| entry.path().is_dir() && entry.file_name() != ".installed")
            .filter_map(|entry| read_skill(&entry.path()))
            .collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        skills
    }

    pub fn get(&self, name: &str) -> Option<SkillMeta> {
        if !valid_name(name) {
            return None;
        }
        read_skill(&self.root.join(name)).or_else(|| self.package_skill(self.installed(name).ok()?))
    }

    pub fn upsert(
        &self,
        name: &str,
        description: &str,
        content: &str,
        pinned: Option<bool>,
    ) -> Result<SkillMeta, String> {
        self.store(name, description, content, pinned, false)
    }

    pub(crate) fn store(
        &self,
        name: &str,
        description: &str,
        content: &str,
        pinned: Option<bool>,
        create_only: bool,
    ) -> Result<SkillMeta, String> {
        let invalid = "名称请用 1 至 64 个小写字母或数字，单词之间可用一个短横线";
        if !valid_name(name) {
            return Err(invalid.into());
        }
        let _guard = packages::WRITE.lock().map_err(|e| e.to_string())?;
        if self.installed_exists(name) {
            return Err("已安装同名技能，请换个名称或在已安装中管理".into());
        }
        let directory = self.root.join(name);
        let path = directory.join("SKILL.md");
        let new_skill = create_only || !path.is_file();
        if new_skill && (name.contains('_') || name.contains("--") || name.ends_with('-')) {
            return Err(invalid.into());
        }
        let previous = if new_skill {
            None
        } else {
            let raw = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
            document::split(&raw)
                .ok()
                .map(|(head, _)| document::stored_header(head))
        };
        let rendered = document::render(name, description, content, pinned, previous)?;
        if create_only {
            std::fs::create_dir_all(&self.root).map_err(|error| error.to_string())?;
            std::fs::create_dir(&directory).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    "已有同名技能，请换个名称或明确更新原技能。".to_string()
                } else {
                    error.to_string()
                }
            })?;
        } else {
            std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        }
        let write = || -> std::io::Result<()> {
            let mut file = tempfile::NamedTempFile::new_in(&directory)?;
            file.write_all(rendered.as_bytes())?;
            file.persist(&path)?;
            Ok(())
        };
        if let Err(error) = write() {
            if create_only {
                let _ = std::fs::remove_dir(&directory);
            }
            return Err(error.to_string());
        }
        read_skill(&directory).ok_or_else(|| "skill could not be read back".to_string())
    }

    pub(crate) fn change_scope(
        &self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let name = args["name"].as_str().unwrap_or_default();
        let action = args["action"].as_str().unwrap_or_default();
        if !valid_name(name) || self.installed_exists(name) {
            return Err("请核对个人技能名称。".into());
        }
        let root = self.root.join(name);
        if root.is_symlink() {
            return Err("invalid skill path".into());
        }
        let mut current = Vec::new();
        if action == "update" {
            let previous = if root.join("SKILL.md").is_file() {
                let raw = self.read_file(name, "SKILL.md")?;
                document::split(&raw)
                    .ok()
                    .map(|(head, _)| document::stored_header(head))
            } else {
                None
            };
            document::render(
                name,
                args["description"].as_str().unwrap_or_default(),
                args["content"].as_str().unwrap_or_default(),
                args["pinned"].as_bool(),
                previous,
            )?;
        }
        if action == "write_file" && args["content"].as_str().is_some_and(|s| s.len() > 200_000) {
            return Err("skill file is larger than 200KB".into());
        }
        if !root.is_dir() && action != "update" {
            return Err("skill not found".into());
        }
        if matches!(action, "delete_file" | "write_file") {
            let (_, path) = self.skill_target(name, args["path"].as_str().unwrap_or_default())?;
            if path.is_file() || action == "delete_file" {
                current.push(path);
            } else if path.exists() {
                return Err("not a file".into());
            }
        } else if action == "delete" {
            let mut dirs = vec![root.clone()];
            while let Some(dir) = dirs.pop() {
                for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
                    let path = entry.map_err(|e| e.to_string())?.path();
                    if path.is_symlink() {
                        return Err("invalid skill path".into());
                    }
                    if path.is_dir() {
                        dirs.push(path);
                    } else {
                        current.push(path);
                    }
                }
            }
        } else if root.join("SKILL.md").exists() {
            current.push(root.join("SKILL.md"));
        }
        current.sort();
        let mut states = Vec::new();
        for path in current {
            let metadata = path.symlink_metadata().map_err(|e| e.to_string())?;
            if !metadata.is_file()
                || !path
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
            {
                return Err("invalid skill file".into());
            }
            use sha2::{Digest, Sha256};
            let mut hash = Sha256::new();
            let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
            states.push((path, format!("{:x}", hash.finalize())));
        }
        Ok(
            serde_json::json!({"kind":action,"version":crate::auth::hash_token(&serde_json::json!([root.exists(),states]).to_string())}),
        )
    }

    pub fn archive(&self, name: &str) -> Result<bool, String> {
        if !valid_name(name) {
            return Err("invalid skill name".into());
        }
        let directory = self.root.join(name);
        if !directory.exists() {
            return Ok(false);
        }
        let archive_root = self.root.join(".archive");
        std::fs::create_dir_all(&archive_root).map_err(|error| error.to_string())?;
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let destination = archive_root.join(format!("{name}-{suffix}"));
        std::fs::rename(&directory, destination).map_err(|error| error.to_string())?;
        Ok(true)
    }

    pub fn delete(&self, name: &str) -> Result<bool, String> {
        if !valid_name(name) {
            return Err("invalid skill name".into());
        }
        let directory = self.root.join(name);
        if !directory.exists() {
            return Ok(false);
        }
        let canonical_root =
            std::fs::canonicalize(&self.root).map_err(|error| error.to_string())?;
        let canonical_dir = std::fs::canonicalize(&directory).map_err(|error| error.to_string())?;
        if !canonical_dir.starts_with(&canonical_root) {
            return Err("invalid skill path".into());
        }
        std::fs::remove_dir_all(&canonical_dir).map_err(|error| error.to_string())?;
        Ok(true)
    }

    pub fn index_text(&self) -> String {
        let skills = self.personal();
        if skills.is_empty() {
            return String::new();
        }
        let mut text = String::from("## Available skills\n");
        for skill in skills {
            text.push_str(&format!("- {}: {}\n", skill.name, skill.description));
        }
        text
    }

    pub fn read_file(&self, name: &str, relative: &str) -> Result<String, String> {
        if !valid_name(name) {
            return Err("invalid skill name".into());
        }
        let relative = relative.trim();
        if relative.is_empty() {
            return Err("path is required".into());
        }
        if Path::new(relative).is_absolute() {
            return Err("path must be relative to the skill directory".into());
        }
        let root = self
            .active_path(name)
            .unwrap_or_else(|| self.root.join(name));
        if !root.is_dir() {
            return Err("skill not found".into());
        }
        let root = std::fs::canonicalize(&root).map_err(|error| error.to_string())?;
        let resolved =
            std::fs::canonicalize(root.join(relative)).map_err(|_| "file not found".to_string())?;
        if !resolved.starts_with(&root) {
            return Err("path escapes the skill directory".into());
        }
        if !resolved.is_file() {
            return Err("not a file".into());
        }
        let size = std::fs::metadata(&resolved)
            .map(|meta| meta.len())
            .unwrap_or(0);
        if size > 200_000 {
            return Err("skill file is larger than 200KB".into());
        }
        std::fs::read_to_string(&resolved).map_err(|_| "file is not valid UTF-8 text".into())
    }

    pub fn write_file(&self, name: &str, relative: &str, content: &str) -> Result<(), String> {
        let (root, target) = self.skill_target(name, relative)?;
        if content.len() > 200_000 {
            return Err("skill file is larger than 200KB".into());
        }
        if std::fs::symlink_metadata(&target).is_ok() {
            let existing = std::fs::canonicalize(&target)
                .map_err(|_| "target is a dangling symlink".to_string())?;
            if !existing.starts_with(&root) {
                return Err("path escapes the skill directory".into());
            }
            if existing.is_dir() {
                return Err("target is a directory".into());
            }
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            let parent = std::fs::canonicalize(parent).map_err(|error| error.to_string())?;
            if !parent.starts_with(&root) {
                return Err("path escapes the skill directory".into());
            }
        }
        std::fs::write(&target, content).map_err(|error| error.to_string())
    }

    pub fn delete_file(&self, name: &str, relative: &str) -> Result<(), String> {
        let (root, target) = self.skill_target(name, relative)?;
        let metadata =
            std::fs::symlink_metadata(&target).map_err(|_| "file not found".to_string())?;
        if metadata.file_type().is_symlink() {
            return Err("refusing to delete a symlink".into());
        }
        let resolved = std::fs::canonicalize(&target).map_err(|_| "file not found".to_string())?;
        if !resolved.starts_with(&root) {
            return Err("path escapes the skill directory".into());
        }
        if !metadata.is_file() {
            return Err("not a file".into());
        }
        std::fs::remove_file(&resolved).map_err(|error| error.to_string())
    }

    fn skill_target(&self, name: &str, relative: &str) -> Result<(PathBuf, PathBuf), String> {
        if !valid_name(name) {
            return Err("invalid skill name".into());
        }
        let relative = relative.trim();
        if relative.is_empty() {
            return Err("path is required".into());
        }
        let candidate = Path::new(relative);
        if candidate.is_absolute()
            || candidate
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err("path must be a normal relative path".into());
        }
        if candidate.to_string_lossy().eq_ignore_ascii_case("SKILL.md") {
            return Err("use the update action to edit SKILL.md".into());
        }
        let root = self.root.join(name);
        if !root.is_dir() {
            return Err("skill not found".into());
        }
        let root = std::fs::canonicalize(root).map_err(|error| error.to_string())?;
        let target = root.join(candidate);
        if !target.starts_with(&root) {
            return Err("path escapes the skill directory".into());
        }
        Ok((root, target))
    }

    pub fn context_for(&self, names: &[String]) -> String {
        let mut text = String::new();
        for name in names {
            if let Some(skill) = self.get(name) {
                text.push_str(&format!("\n## Skill: {}\n{}\n", skill.name, skill.content));
            }
        }
        text
    }
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    name.len() <= 64
        && chars.all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '-'
                || character == '_'
        })
}

fn read_skill(directory: &Path) -> Option<SkillMeta> {
    let path = directory.join("SKILL.md");
    let raw = std::fs::read_to_string(&path).ok()?;
    let (front, body) = document::split(&raw).unwrap_or(("", &raw));
    let directory_name = directory
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    let header = document::stored_header(front);
    let updated_at = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .map(|time| DateTime::<Utc>::from(time).to_rfc3339())
        .unwrap_or_default();
    Some(SkillMeta {
        name: directory_name,
        description: document::field(&header, "description"),
        content: body.trim().to_string(),
        path: path.to_string_lossy().to_string(),
        updated_at,
        pinned: document::pinned(&header).unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_skill_preserves_legacy_name_description_and_pin() {
        let dir = tempfile::tempdir().unwrap();
        let store = SkillStore::new(dir.path().into());
        let folder = dir.path().join("old_name");
        std::fs::create_dir(&folder).unwrap();
        for description in ["会议: 核对负责人", "会议 #2", "true"] {
            let text = format!(
                "---\nname: old_name\ndescription: {description}\npinned: true\n---\n原步骤"
            );
            std::fs::write(folder.join("SKILL.md"), text).unwrap();
            let before = store.get("old_name").unwrap();
            assert_eq!(before.description, description);
            let after = store
                .upsert("old_name", description, "新步骤", None)
                .unwrap();
            assert!(after.pinned);
            assert_eq!(after.description, description);
        }
        assert!(store.upsert("new_name", "说明", "步骤", None).is_err());
    }

    #[test]
    fn create_does_not_replace_an_existing_skill() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = SkillStore::new(dir.path().to_path_buf());
        store
            .store("summary", "first", "original", None, true)
            .unwrap();
        assert!(
            store
                .store("summary", "second", "changed", Some(true), true)
                .is_err()
        );
        let original = store.get("summary").unwrap();
        assert_eq!(original.description, "first");
        assert!(!original.pinned);
        assert!(
            std::fs::read_to_string(dir.path().join("summary/SKILL.md"))
                .unwrap()
                .contains("original")
        );
    }

    #[test]
    fn reads_skill_reference_files_without_escaping() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = SkillStore::new(dir.path().to_path_buf());
        store.upsert("demo", "demo", "body", None).unwrap();
        let skill_dir = dir.path().join("demo");
        std::fs::create_dir_all(skill_dir.join("references")).unwrap();
        std::fs::write(skill_dir.join("references/api.md"), "reference").unwrap();
        assert_eq!(
            store.read_file("demo", "references/api.md").unwrap(),
            "reference"
        );
        assert!(store.read_file("demo", "../secret").is_err());
        assert!(store.read_file("demo", "/etc/passwd").is_err());

        store
            .write_file("demo", "references/guide.md", "guide v1")
            .unwrap();
        assert_eq!(
            store.read_file("demo", "references/guide.md").unwrap(),
            "guide v1"
        );
        assert!(store.write_file("demo", "SKILL.md", "nope").is_err());
        assert!(store.write_file("demo", "skill.md", "nope").is_err());
        assert!(store.write_file("demo", "../escape.md", "nope").is_err());
        assert!(
            store
                .write_file("missing", "references/x.md", "nope")
                .is_err()
        );
        store.delete_file("demo", "references/guide.md").unwrap();
        assert!(store.read_file("demo", "references/guide.md").is_err());
        assert!(store.delete_file("demo", "SKILL.md").is_err());
        assert!(store.delete_file("demo", "references/guide.md").is_err());

        let outside = tempfile::TempDir::new().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "secret").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                outside.path().join("secret.txt"),
                skill_dir.join("link.txt"),
            )
            .unwrap();
            assert!(store.read_file("demo", "link.txt").is_err());
            assert!(store.write_file("demo", "link.txt", "overwrite").is_err());
            assert!(store.delete_file("demo", "link.txt").is_err());
            assert_eq!(
                std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
                "secret"
            );

            std::os::unix::fs::symlink(
                outside.path().join("created.txt"),
                skill_dir.join("dangling.txt"),
            )
            .unwrap();
            assert!(store.write_file("demo", "dangling.txt", "escape").is_err());
            assert!(!outside.path().join("created.txt").exists());
        }
    }
}
