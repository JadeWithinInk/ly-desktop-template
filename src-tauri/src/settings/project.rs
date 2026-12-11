use super::{
    FROZEN, Fault, Migration, ModuleSettings, Preferences, Registered, broken, damaged_message,
    load_area, newer_message, persist, read_versioned, settle, sibling, valid_name,
};
use crate::projects::{ProjectContext, Projects};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use tauri::State;

pub(crate) const PROJECT_FILE: &str = "settings.json";
const MIGRATIONS: &[Migration] = &[];
const NO_PROJECT: &str = "当前没有打开的项目，请先选择或新建项目";

#[derive(Default, Serialize, Deserialize)]
struct Document {
    #[serde(default)]
    schema: u32,
    #[serde(default)]
    modules: Map<String, Value>,
}

impl Document {
    fn empty() -> Self {
        Self {
            schema: MIGRATIONS.len() as u32 + 1,
            modules: Map::new(),
        }
    }
}

fn read_document(bytes: &[u8]) -> Result<(Document, bool), Fault> {
    let (value, migrated) = read_versioned(bytes, MIGRATIONS)?;
    if !value.is_object() {
        return Err(broken("设置内容应为对象"));
    }
    let mut document: Document = serde_json::from_value(value).map_err(broken)?;
    document.schema = MIGRATIONS.len() as u32 + 1;
    Ok((document, migrated))
}

#[derive(Default)]
struct Notice {
    file: Option<String>,
    modules: HashMap<&'static str, Option<String>>,
}

impl Notice {
    fn problem(&self, module: &str) -> Option<String> {
        match self.modules.get(module) {
            Some(problem) => problem.clone(),
            None => self.file.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct ProjectNotices(Mutex<HashMap<String, Notice>>);

impl ProjectNotices {
    fn with<R>(&self, project: &str, change: impl FnOnce(&mut Notice) -> R) -> R {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        change(all.entry(project.to_owned()).or_default())
    }
}

pub(crate) struct ProjectStore<'a> {
    id: &'a str,
    portable: PathBuf,
    local: &'a dyn Fn() -> io::Result<PathBuf>,
    notices: &'a ProjectNotices,
}

struct Opened {
    document: Document,
    frozen: Option<String>,
}

struct Slot {
    stored: Option<Value>,
    problem: Option<String>,
}

impl<'a> ProjectStore<'a> {
    pub(crate) fn new(
        id: &'a str,
        portable: PathBuf,
        local: &'a dyn Fn() -> io::Result<PathBuf>,
        notices: &'a ProjectNotices,
    ) -> Self {
        Self {
            id,
            portable,
            local,
            notices,
        }
    }

    fn path(&self) -> PathBuf {
        self.portable.join(PROJECT_FILE)
    }

    fn local(&self) -> Result<PathBuf, String> {
        (self.local)().map_err(|e| e.to_string())
    }

    fn temp(local: &Path) -> PathBuf {
        local.join(format!(".settings-{}.tmp", uuid::Uuid::new_v4()))
    }

    fn open(&self, module: &Registered) -> Result<Opened, String> {
        if !valid_name(module.name) {
            return Err(format!("设置模块名无效：{}", module.name));
        }
        let path = self.path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Opened {
                    document: Document::empty(),
                    frozen: None,
                });
            }
            Err(e) => return Err(e.to_string()),
        };
        let (mut document, migrated) = match read_document(&bytes) {
            Ok(read) => read,
            Err(Fault::Newer(version)) => {
                return Ok(Opened {
                    document: Document::empty(),
                    frozen: Some(format!(
                        "项目设置文件来自更高版本（{version}），当前显示默认值，且不能在本版本修改。"
                    )),
                });
            }
            Err(Fault::Broken(reason)) => {
                let (backup, name) = sibling(&self.local()?, "broken");
                fs::rename(&path, &backup).map_err(|e| e.to_string())?;
                tracing::warn!(project = self.id, file=%backup.display(), %reason, "项目设置文件已备份，已恢复默认值");
                self.notices.with(self.id, |notice| {
                    notice.file = Some(format!(
                        "项目设置文件无法读取，已恢复默认值。原文件保留为 local/{name}"
                    ));
                    notice.modules.clear();
                });
                return Ok(Opened {
                    document: Document::empty(),
                    frozen: None,
                });
            }
        };
        let loaded = load_area([module], &mut document.modules);
        let migrated = migrated || loaded.migrated;
        if migrated || !loaded.damaged.is_empty() {
            let local = self.local()?;
            let kept = settle(
                &path,
                &local,
                &Self::temp(&local),
                &document,
                migrated,
                !loaded.damaged.is_empty(),
            )?
            .map(|name| format!("local/{name}"))
            .unwrap_or_default();
            for (name, reason) in loaded.damaged {
                tracing::warn!(project = self.id, module = name, file = kept, %reason, "项目设置模块已备份，已恢复默认值");
                self.notices.with(self.id, |notice| {
                    notice.modules.insert(name, Some(damaged_message(&kept)));
                });
            }
        }
        Ok(Opened {
            document,
            frozen: loaded.newer.first().map(|&(_, v)| newer_message(v)),
        })
    }

    fn save(&self, document: &Document) -> Result<(), String> {
        let local = self.local()?;
        persist(&self.path(), &Self::temp(&local), document)
    }

    fn settled(&self, module: &Registered) {
        self.notices.with(self.id, |notice| {
            notice.modules.insert(module.name, None);
        });
    }

    fn read(&self, module: &Registered) -> Result<Slot, String> {
        let opened = self.open(module)?;
        if let Some(problem) = opened.frozen {
            return Ok(Slot {
                stored: None,
                problem: Some(problem),
            });
        }
        let stored = opened
            .document
            .modules
            .get(module.name)
            .and_then(|raw| raw.get("data"))
            .and_then(|data| (module.check)(data.clone()).ok());
        Ok(Slot {
            stored,
            problem: self.notices.with(self.id, |n| n.problem(module.name)),
        })
    }

    fn write(&self, module: &Registered, value: Value) -> Result<Value, String> {
        let mut opened = self.open(module)?;
        if opened.frozen.is_some() {
            return Err(FROZEN.into());
        }
        let data = (module.check)(value)?;
        opened
            .document
            .modules
            .insert(module.name.into(), module.entry(&data));
        self.save(&opened.document)?;
        self.settled(module);
        Ok(data)
    }

    fn clear(&self, module: &Registered) -> Result<(), String> {
        let mut opened = self.open(module)?;
        if opened.frozen.is_some() {
            return Err(FROZEN.into());
        }
        if opened.document.modules.remove(module.name).is_some() {
            self.save(&opened.document)?;
        }
        self.settled(module);
        Ok(())
    }
}

fn typed<T: ModuleSettings>(value: Option<Value>) -> Result<Option<T>, String> {
    value
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())
}

impl ProjectContext {
    fn stored<T: ModuleSettings>(&self) -> Result<Option<T>, String> {
        typed(
            self.with_settings(|store| store.read(&Registered::of::<T>()))?
                .stored,
        )
    }

    pub fn settings<T: ModuleSettings>(&self) -> Result<T, String> {
        Ok(self.stored::<T>()?.unwrap_or_default())
    }

    fn module_view(&self, module: &Registered) -> Result<ProjectModuleView, String> {
        let slot = self.with_settings(|store| store.read(module))?;
        Ok(ProjectModuleView {
            project_id: self.id().to_owned(),
            value: slot.stored.unwrap_or_else(module.default),
            problem: slot.problem,
        })
    }

    fn set_module_value(
        &self,
        module: &Registered,
        value: Value,
    ) -> Result<ProjectModuleView, String> {
        Ok(ProjectModuleView {
            project_id: self.id().to_owned(),
            value: self.with_settings(|store| store.write(module, value))?,
            problem: None,
        })
    }
}

#[allow(dead_code)]
impl ProjectContext {
    pub fn update_settings<T: ModuleSettings>(
        &self,
        change: impl FnOnce(&mut T),
    ) -> Result<T, String> {
        let module = Registered::of::<T>();
        self.with_settings(|store| {
            let mut next: T = typed(store.read(&module)?.stored)?.unwrap_or_default();
            change(&mut next);
            let value = serde_json::to_value(&next).map_err(|e| e.to_string())?;
            store.write(&module, value)?;
            Ok(next)
        })
    }

    pub fn clear_settings<T: ModuleSettings>(&self) -> Result<(), String> {
        self.with_settings(|store| store.clear(&Registered::of::<T>()))
    }

    pub fn effective<T: ModuleSettings>(&self, preferences: &Preferences) -> Result<T, String> {
        Ok(match self.stored::<T>()? {
            Some(value) => value,
            None => preferences.module::<T>(),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectModuleView {
    project_id: String,
    value: Value,
    problem: Option<String>,
}

fn current_view(
    preferences: &Preferences,
    projects: &Projects,
    module: &str,
) -> Result<ProjectModuleView, String> {
    let module = preferences.project_registered(module)?;
    let current = projects.current().ok_or(NO_PROJECT)?;
    projects
        .context(&current.id)
        .map_err(|e| e.to_string())?
        .module_view(module)
}

fn save_view(
    preferences: &Preferences,
    projects: &Projects,
    project_id: &str,
    module: &str,
    value: Value,
) -> Result<ProjectModuleView, String> {
    let module = preferences.project_registered(module)?;
    projects
        .context(project_id)
        .map_err(|e| e.to_string())?
        .set_module_value(module, value)
}

#[tauri::command(async)]
pub fn project_settings_get(
    module: String,
    preferences: State<'_, Preferences>,
    projects: State<'_, Projects>,
) -> Result<ProjectModuleView, String> {
    current_view(&preferences, &projects, &module)
}

#[tauri::command(async)]
pub fn project_settings_set(
    project_id: String,
    module: String,
    value: Value,
    preferences: State<'_, Preferences>,
    projects: State<'_, Projects>,
) -> Result<ProjectModuleView, String> {
    save_view(&preferences, &projects, &project_id, &module, value)
}

#[cfg(test)]
mod tests;
