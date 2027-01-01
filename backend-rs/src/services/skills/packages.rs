use super::{SkillMeta, SkillStore, valid_name};
use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf, sync::Mutex};
use ts_rs::TS;

mod directory;
mod source;
pub use directory::{DirectoryPage, DirectorySkill, directory};
pub use source::{Upload, prepare};
pub(super) static WRITE: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize, TS)]
pub struct SkillPackage {
    pub name: String,
    pub description: String,
    pub source: String,
    pub path: String,
    pub version: String,
    pub digest: String,
    pub tools: Vec<String>,
    pub compatibility: String,
    pub files: Vec<String>,
    pub scripts: Vec<String>,
    pub dependencies: Vec<String>,
    pub bytes: usize,
}

#[derive(Serialize, TS)]
pub struct MarketSkill {
    pub name: String,
    pub title: String,
    pub description: String,
    pub source: String,
    pub category: String,
}

#[derive(Serialize, Deserialize, TS)]
pub struct InstalledSkill {
    pub package: SkillPackage,
    pub enabled: bool,
    pub revision: String,
    pub updated_at: String,
}

#[derive(Serialize, TS)]
pub struct PackagePreview {
    pub choices: Vec<String>,
    pub package: Option<SkillPackage>,
    pub content: String,
}

pub struct Prepared {
    pub preview: PackagePreview,
    files: BTreeMap<String, Vec<u8>>,
}

impl Prepared {
    fn choices(choices: Vec<String>) -> Self {
        Self {
            preview: PackagePreview {
                choices,
                package: None,
                content: String::new(),
            },
            files: BTreeMap::new(),
        }
    }
    pub fn selected(&self) -> ApiResult<&SkillPackage> {
        self.preview.package.as_ref().ok_or_else(|| {
            ApiError::BadRequest(format!(
                "请选择一个技能目录：{}",
                self.preview.choices.join("、")
            ))
        })
    }
}

fn missing() -> ApiError {
    ApiError::NotFound("找不到已安装的技能，请刷新列表".into())
}
fn changed() -> ApiError {
    ApiError::Conflict("技能已变化，请刷新后重新核对".into())
}

impl SkillStore {
    fn packages_dir(&self) -> PathBuf {
        self.root.join(".installed")
    }
    fn metadata_path(&self, name: &str) -> PathBuf {
        self.packages_dir().join(format!("{name}.json"))
    }
    fn content_dir(&self, item: &InstalledSkill) -> PathBuf {
        self.packages_dir()
            .join(format!("{}-{}", item.package.name, item.package.digest))
    }
    pub(super) fn installed_exists(&self, name: &str) -> bool {
        self.metadata_path(name).exists()
    }

    pub fn installed(&self, name: &str) -> ApiResult<InstalledSkill> {
        if !valid_name(name) {
            return Err(missing());
        }
        let raw = fs::read(self.metadata_path(name)).map_err(|_| missing())?;
        let item: InstalledSkill = serde_json::from_slice(&raw).map_err(ApiError::internal)?;
        if item.package.name != name
            || item.package.digest.len() != 64
            || !item.package.digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(changed());
        }
        Ok(item)
    }

    pub fn installations(&self) -> ApiResult<Vec<InstalledSkill>> {
        let dir = self.packages_dir();
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut items = vec![];
        for entry in fs::read_dir(dir).map_err(ApiError::internal)? {
            let entry = entry.map_err(ApiError::internal)?;
            if let Some(name) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".json"))
                && valid_name(name)
            {
                items.push(self.installed(name)?);
            }
        }
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    pub fn package_detail(&self, name: &str) -> ApiResult<PackagePreview> {
        let item = self.installed(name)?;
        let content =
            fs::read_to_string(self.content_dir(&item).join("SKILL.md")).map_err(|_| changed())?;
        Ok(PackagePreview {
            choices: vec![],
            package: Some(item.package),
            content,
        })
    }

    pub(super) fn active_path(&self, name: &str) -> Option<PathBuf> {
        self.installed(name)
            .ok()
            .filter(|i| i.enabled)
            .map(|i| self.content_dir(&i))
    }

    pub(super) fn package_skill(&self, item: InstalledSkill) -> Option<SkillMeta> {
        if !item.enabled {
            return None;
        }
        let path = self.content_dir(&item).join("SKILL.md");
        let raw = fs::read_to_string(&path).ok()?;
        let content = super::document::split(&raw).ok()?.1.trim().to_owned();
        Some(SkillMeta {
            name: item.package.name,
            description: item.package.description,
            content,
            path: path.to_string_lossy().into_owned(),
            updated_at: item.updated_at,
            pinned: true,
        })
    }

    pub fn installed_index(&self) -> Vec<(String, String)> {
        self.installations()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.enabled)
            .map(|i| (i.package.name, i.package.description))
            .collect()
    }

    fn publish(&self, item: &InstalledSkill) -> ApiResult<()> {
        let mut file =
            tempfile::NamedTempFile::new_in(self.packages_dir()).map_err(ApiError::internal)?;
        serde_json::to_writer(&mut file, item).map_err(ApiError::internal)?;
        file.flush().map_err(ApiError::internal)?;
        file.persist(self.metadata_path(&item.package.name))
            .map_err(ApiError::internal)?;
        Ok(())
    }

    pub fn install(&self, prepared: Prepared, revision: Option<&str>) -> ApiResult<InstalledSkill> {
        let package = prepared.preview.package.ok_or("请选择技能目录")?;
        let name = &package.name;
        let dir = self.packages_dir();
        fs::create_dir_all(&dir).map_err(ApiError::internal)?;
        let stage = tempfile::tempdir_in(&dir).map_err(ApiError::internal)?;
        for (path, body) in prepared.files {
            let target = stage.path().join(path);
            fs::create_dir_all(target.parent().unwrap()).map_err(ApiError::internal)?;
            fs::File::create_new(&target)
                .and_then(|mut f| f.write_all(&body))
                .map_err(|_| {
                    ApiError::BadRequest("技能文件重名或写入失败，请检查文件和存储空间".into())
                })?;
        }
        let _guard = WRITE.lock().map_err(ApiError::internal)?;
        if self.root.join(name).exists() {
            return Err(ApiError::Conflict(format!("已有同名个人技能「{name}」")));
        }
        let previous = if let Some(revision) = revision {
            let item = self.installed(name)?;
            if item.revision != revision
                || item.package.source != package.source
                || (package.source != "local" && item.package.path != package.path)
            {
                return Err(changed());
            }
            if item.package.digest == package.digest {
                return Err(ApiError::Conflict("已是当前版本".into()));
            }
            Some(item)
        } else {
            if self.installed_exists(name) {
                return Err(ApiError::Conflict(format!(
                    "已安装「{name}」，可在已安装中更新"
                )));
            }
            if self.installations()?.len() >= 128 {
                return Err(ApiError::Conflict(
                    "已达到 128 个技能的上限，卸载后可继续安装".into(),
                ));
            }
            None
        };
        let item = InstalledSkill {
            package,
            enabled: previous.as_ref().is_none_or(|p| p.enabled),
            revision: uuid::Uuid::new_v4().to_string(),
            updated_at: crate::db::now_iso(),
        };
        let target = self.content_dir(&item);
        if target.exists() {
            fs::remove_dir_all(&target).map_err(ApiError::internal)?
        }
        fs::rename(stage.path(), &target).map_err(ApiError::internal)?;
        if let Err(e) = self.publish(&item) {
            let _ = fs::remove_dir_all(target);
            return Err(e);
        }
        if let Some(old) = previous {
            if let Err(error) = fs::remove_dir_all(self.content_dir(&old)) {
                tracing::warn!(%error,"old skill cleanup failed")
            }
        }
        Ok(item)
    }

    pub fn change_package(&self, name: &str, revision: &str, action: &str) -> ApiResult<()> {
        let _guard = WRITE.lock().map_err(ApiError::internal)?;
        let mut item = self.installed(name)?;
        if item.revision != revision {
            return Err(changed());
        }
        match action {
            "enable" | "disable" => {
                item.enabled = action == "enable";
                item.revision = uuid::Uuid::new_v4().to_string();
                self.publish(&item)
            }
            "uninstall" => {
                let path = self.metadata_path(name);
                let retired =
                    tempfile::tempdir_in(self.packages_dir()).map_err(ApiError::internal)?;
                let old = retired.path().join("state");
                fs::rename(&path, &old).map_err(ApiError::internal)?;
                if let Err(e) = fs::rename(self.content_dir(&item), retired.path().join("files")) {
                    fs::rename(old, path).map_err(ApiError::internal)?;
                    return Err(ApiError::internal(e));
                }
                retired.close().map_err(ApiError::internal)
            }
            _ => Err("请选择启用、停用或卸载".into()),
        }
    }
}
