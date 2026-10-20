use std::path::{Path, PathBuf};

use serde::Serialize;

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
}

impl SkillStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn list(&self) -> Vec<SkillMeta> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return vec![];
        };
        let mut skills: Vec<SkillMeta> = entries
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| read_skill(&entry.path()))
            .collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        skills
    }

    pub fn get(&self, name: &str) -> Option<SkillMeta> {
        if !valid_name(name) {
            return None;
        }
        read_skill(&self.root.join(name))
    }

    pub fn upsert(
        &self,
        name: &str,
        description: &str,
        content: &str,
    ) -> Result<SkillMeta, String> {
        if !valid_name(name) {
            return Err("name must match [a-z0-9][a-z0-9_-]{0,63}".into());
        }
        if content.chars().count() > 100_000 {
            return Err("skill content is too large (max 100000 chars)".into());
        }
        let directory = self.root.join(name);
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let description = description.trim().replace('\n', " ");
        let body = content.trim();
        let rendered = format!("---\nname: {name}\ndescription: {description}\n---\n\n{body}\n");
        std::fs::write(directory.join("SKILL.md"), rendered).map_err(|error| error.to_string())?;
        read_skill(&directory).ok_or_else(|| "skill could not be read back".to_string())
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
        let skills = self.list();
        if skills.is_empty() {
            return String::new();
        }
        let mut text = String::from("## Available skills\n");
        for skill in skills {
            text.push_str(&format!("- {}: {}\n", skill.name, skill.description));
        }
        text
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
    let (front, body) = split_frontmatter(&raw);
    let directory_name = directory
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut name = directory_name.clone();
    let mut description = String::new();
    for line in front.lines() {
        if let Some(value) = line.strip_prefix("name:") {
            name = value
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
        } else if let Some(value) = line.strip_prefix("description:") {
            description = value
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
        }
    }
    let updated_at = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs().to_string())
        .unwrap_or_default();
    Some(SkillMeta {
        name,
        description,
        content: body.trim().to_string(),
        path: path.to_string_lossy().to_string(),
        updated_at,
    })
}

fn split_frontmatter(raw: &str) -> (&str, &str) {
    let trimmed = raw.strip_prefix("---").unwrap_or(raw);
    if let Some(end) = trimmed.find("\n---") {
        let front = &trimmed[..end];
        let body = trimmed[end + 4..].trim_start_matches('\n');
        (front, body)
    } else {
        ("", raw)
    }
}
