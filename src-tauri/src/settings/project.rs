use super::{
    Fault, Migration, ModuleSettings, Preferences, Registered, broken, damaged_message, frozen,
    load_area, newer_message, persist, plain, read_versioned, settle, sibling, valid_name,
};
use crate::i18n::{Text, text};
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
        return Err(broken(text!("settings.notObject")));
    }
    let mut document: Document = serde_json::from_value(value).map_err(|e| broken(plain(e)))?;
    document.schema = MIGRATIONS.len() as u32 + 1;
    Ok((document, migrated))
}

#[derive(Default)]
struct Notice {
    file: Option<Text>,
    modules: HashMap<&'static str, Option<Text>>,
}

impl Notice {
    fn problem(&self, module: &str) -> Option<Text> {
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
    frozen: Option<Text>,
}

struct Slot {
    stored: Option<Value>,
    problem: Option<Text>,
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

    fn local(&self) -> Result<PathBuf, Text> {
        Ok((self.local)()?)
    }

    fn temp(local: &Path) -> PathBuf {
        local.join(format!(".settings-{}.tmp", uuid::Uuid::new_v4()))
    }

    fn open(&self, module: &Registered) -> Result<Opened, Text> {
        if !valid_name(module.name) {
            return Err(text!("settings.moduleNameInvalid", name = module.name));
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
            Err(e) => return Err(e.into()),
        };
        let (mut document, migrated) = match read_document(&bytes) {
            Ok(read) => read,
            Err(Fault::Newer(version)) => {
                return Ok(Opened {
                    document: Document::empty(),
                    frozen: Some(text!("settings.projectNewer", version = version)),
                });
            }
            Err(Fault::Broken(reason)) => {
                let (backup, name) = sibling(&self.local()?, "broken");
                fs::rename(&path, &backup)?;
                tracing::warn!(project = self.id, file=%backup.display(), %reason, "项目设置文件已备份，已恢复默认值");
                self.notices.with(self.id, |notice| {
                    notice.file = Some(text!("settings.projectDamaged", file = name));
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

    fn save(&self, document: &Document) -> Result<(), Text> {
        let local = self.local()?;
        persist(&self.path(), &Self::temp(&local), document)
    }

    fn settled(&self, module: &Registered) {
        self.notices.with(self.id, |notice| {
            notice.modules.insert(module.name, None);
        });
    }

    fn read(&self, module: &Registered) -> Result<Slot, Text> {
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

    fn write(&self, module: &Registered, value: Value) -> Result<Value, Text> {
        let mut opened = self.open(module)?;
        if opened.frozen.is_some() {
            return Err(frozen());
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

    fn clear(&self, module: &Registered) -> Result<(), Text> {
        let mut opened = self.open(module)?;
        if opened.frozen.is_some() {
            return Err(frozen());
        }
        if opened.document.modules.remove(module.name).is_some() {
            self.save(&opened.document)?;
        }
        self.settled(module);
        Ok(())
    }
}

fn typed<T: ModuleSettings>(value: Option<Value>) -> Result<Option<T>, Text> {
    value.map(serde_json::from_value).transpose().map_err(plain)
}

impl ProjectContext {
    fn stored<T: ModuleSettings>(&self) -> Result<Option<T>, Text> {
        typed(
            self.with_settings(|store| store.read(&Registered::of::<T>()))?
                .stored,
        )
    }

    pub fn settings<T: ModuleSettings>(&self) -> Result<T, Text> {
        Ok(self.stored::<T>()?.unwrap_or_default())
    }

    fn module_view(&self, module: &Registered) -> Result<ProjectModuleView, Text> {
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
    ) -> Result<ProjectModuleView, Text> {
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
    ) -> Result<T, Text> {
        let module = Registered::of::<T>();
        self.with_settings(|store| {
            let mut next: T = typed(store.read(&module)?.stored)?.unwrap_or_default();
            change(&mut next);
            let value = serde_json::to_value(&next).map_err(plain)?;
            store.write(&module, value)?;
            Ok(next)
        })
    }

    pub fn clear_settings<T: ModuleSettings>(&self) -> Result<(), Text> {
        self.with_settings(|store| store.clear(&Registered::of::<T>()))
    }

    pub fn effective<T: ModuleSettings>(&self, preferences: &Preferences) -> Result<T, Text> {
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
    problem: Option<Text>,
}

fn current_view(
    preferences: &Preferences,
    projects: &Projects,
    module: &str,
) -> Result<ProjectModuleView, Text> {
    let module = preferences.project_registered(module)?;
    let current = projects
        .current()
        .ok_or_else(|| text!("settings.noProject"))?;
    projects.context(&current.id)?.module_view(module)
}

fn save_view(
    preferences: &Preferences,
    projects: &Projects,
    project_id: &str,
    module: &str,
    value: Value,
) -> Result<ProjectModuleView, Text> {
    let module = preferences.project_registered(module)?;
    projects
        .context(project_id)?
        .set_module_value(module, value)
}

#[tauri::command(async)]
pub fn project_settings_get(
    module: String,
    preferences: State<'_, Preferences>,
    projects: State<'_, Projects>,
) -> Result<ProjectModuleView, Text> {
    current_view(&preferences, &projects, &module)
}

#[tauri::command(async)]
pub fn project_settings_set(
    project_id: String,
    module: String,
    value: Value,
    preferences: State<'_, Preferences>,
    projects: State<'_, Projects>,
) -> Result<ProjectModuleView, Text> {
    save_view(&preferences, &projects, &project_id, &module, value)
}

#[cfg(test)]
mod tests;
