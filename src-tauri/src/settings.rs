use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

#[cfg(test)]
mod tests;

pub type Migration = fn(Value) -> Result<Value, String>;

const MIGRATIONS: &[Migration] = &[add_module_area];

fn add_module_area(mut document: Value) -> Result<Value, String> {
    document
        .as_object_mut()
        .ok_or("设置内容应为对象")?
        .insert("modules".into(), Value::Object(Map::new()));
    Ok(document)
}

pub(crate) fn migrate(mut value: Value, from: u32, chain: &[Migration]) -> Result<Value, String> {
    for (version, step) in (from..).zip(&chain[from as usize - 1..]) {
        value = step(value).map_err(|e| format!("v{version} → v{} 迁移失败：{e}", version + 1))?;
    }
    Ok(value)
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub mcp_enabled: bool,
    pub mcp_port: u16,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            mcp_enabled: false,
            mcp_port: 8765,
        }
    }
}

pub trait ModuleSettings: Serialize + DeserializeOwned + Default {
    const NAME: &'static str;
    const MIGRATIONS: &'static [Migration] = &[];

    fn validate(&self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Document {
    #[serde(default)]
    schema: u32,
    #[serde(flatten)]
    settings: Settings,
    #[serde(default)]
    modules: Map<String, Value>,
}

#[derive(Deserialize)]
struct Entry {
    version: u32,
    data: Value,
}

enum Fault {
    Newer(u32),
    Broken(String),
}

fn broken(reason: impl ToString) -> Fault {
    Fault::Broken(reason.to_string())
}

fn check<T: ModuleSettings>(data: Value) -> Result<Value, String> {
    let typed: T = serde_json::from_value(data).map_err(|e| format!("设置内容无效：{e}"))?;
    typed.validate()?;
    serde_json::to_value(typed).map_err(|e| e.to_string())
}

fn default_value<T: ModuleSettings>() -> Value {
    serde_json::to_value(T::default()).unwrap_or_default()
}

struct Registered {
    name: &'static str,
    migrations: &'static [Migration],
    check: fn(Value) -> Result<Value, String>,
    default: fn() -> Value,
}

impl Registered {
    fn version(&self) -> u32 {
        self.migrations.len() as u32 + 1
    }

    fn entry(&self, data: &Value) -> Value {
        json!({ "version": self.version(), "data": data })
    }

    fn load(&self, raw: &Value) -> Result<Option<Value>, Fault> {
        let entry = Entry::deserialize(raw).map_err(broken)?;
        if entry.version == 0 {
            return Err(broken("版本字段无效"));
        }
        if entry.version > self.version() {
            return Err(Fault::Newer(entry.version));
        }
        let data = migrate(entry.data, entry.version, self.migrations).map_err(Fault::Broken)?;
        let data = (self.check)(data).map_err(Fault::Broken)?;
        Ok((entry.version < self.version()).then(|| self.entry(&data)))
    }

    fn view(&self, state: &State) -> ModuleView {
        let issue = state.issues.get(self.name);
        let value = state
            .document
            .modules
            .get(self.name)
            .filter(|_| !issue.is_some_and(|i| i.frozen))
            .and_then(|raw| raw.get("data"))
            .and_then(|data| (self.check)(data.clone()).ok())
            .unwrap_or_else(self.default);
        ModuleView {
            value,
            problem: issue.map(|i| i.message.clone()),
        }
    }
}

struct Issue {
    message: String,
    frozen: bool,
}

struct State {
    document: Document,
    issues: HashMap<&'static str, Issue>,
}

#[derive(Debug, Serialize)]
pub struct ModuleView {
    value: Value,
    problem: Option<String>,
}

#[derive(Serialize)]
pub struct SettingsView {
    #[serde(flatten)]
    settings: Settings,
    problem: Option<String>,
}

pub struct Registry {
    chain: &'static [Migration],
    modules: Vec<Registered>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            chain: MIGRATIONS,
            modules: Vec::new(),
        }
    }
}

impl Registry {
    pub fn module<T: ModuleSettings>(mut self) -> Self {
        self.modules.push(Registered {
            name: T::NAME,
            migrations: T::MIGRATIONS,
            check: check::<T>,
            default: default_value::<T>,
        });
        self
    }

    pub fn open(self, root: &Path) -> Result<Preferences, String> {
        for (index, module) in self.modules.iter().enumerate() {
            let named = !module.name.is_empty()
                && module
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !named || self.modules[..index].iter().any(|m| m.name == module.name) {
                return Err(format!("设置模块名无效或重复：{}", module.name));
            }
        }
        let path = root.join("settings.json");
        let mut state = State {
            document: Document {
                schema: self.chain.len() as u32 + 1,
                ..Default::default()
            },
            issues: HashMap::new(),
        };
        let mut problem = None;
        match fs::read(&path) {
            Ok(bytes) => match read_document(&bytes, self.chain) {
                Ok((document, migrated)) => {
                    state.document = document;
                    self.load_modules(root, &path, &mut state, migrated)?;
                }
                Err(Fault::Newer(version)) => {
                    return Err(format!("设置版本 {version} 高于本应用支持的版本"));
                }
                Err(Fault::Broken(reason)) => {
                    let (backup, name) = sibling(root, "broken");
                    fs::rename(&path, &backup).map_err(|e| e.to_string())?;
                    tracing::warn!(file=%backup.display(), %reason, "设置文件已备份，已恢复默认值");
                    let message = format!("设置文件无法读取，已恢复默认值。原文件保留为 {name}");
                    for module in &self.modules {
                        state.issues.insert(
                            module.name,
                            Issue {
                                message: message.clone(),
                                frozen: false,
                            },
                        );
                    }
                    problem = Some(message);
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        Ok(Preferences {
            path,
            modules: self.modules,
            problem,
            current: Mutex::new(state),
        })
    }

    fn load_modules(
        &self,
        root: &Path,
        path: &Path,
        state: &mut State,
        mut migrated: bool,
    ) -> Result<(), String> {
        let mut damaged = Vec::new();
        for module in &self.modules {
            let Some(raw) = state.document.modules.get(module.name) else {
                continue;
            };
            match module.load(raw) {
                Ok(None) => {}
                Ok(Some(entry)) => {
                    state.document.modules.insert(module.name.into(), entry);
                    migrated = true;
                }
                Err(Fault::Newer(version)) => {
                    tracing::warn!(module = module.name, version, "模块设置版本高于本应用");
                    state.issues.insert(
                        module.name,
                        Issue {
                            message: format!(
                                "此模块的设置来自更高版本（{version}），当前显示默认值，且不能在本版本修改。"
                            ),
                            frozen: true,
                        },
                    );
                }
                Err(Fault::Broken(reason)) => {
                    state.document.modules.remove(module.name);
                    damaged.push((module.name, reason));
                }
            }
        }
        if !migrated && damaged.is_empty() {
            return Ok(());
        }
        let (backup, name) = sibling(
            root,
            if damaged.is_empty() {
                "backup"
            } else {
                "broken"
            },
        );
        fs::copy(path, &backup).map_err(|e| format!("无法备份设置文件：{e}"))?;
        persist(path, &state.document)?;
        if migrated {
            tracing::info!(file=%backup.display(), "设置已迁移，原文件已备份");
        }
        for (module, reason) in damaged {
            tracing::warn!(module, file=%backup.display(), %reason, "模块设置已备份，已恢复默认值");
            state.issues.insert(
                module,
                Issue {
                    message: format!("此模块的设置无法读取，已恢复默认值。原设置文件保留为 {name}"),
                    frozen: false,
                },
            );
        }
        Ok(())
    }
}

fn read_document(bytes: &[u8], chain: &[Migration]) -> Result<(Document, bool), Fault> {
    let value: Value = serde_json::from_slice(bytes).map_err(broken)?;
    let current = chain.len() as u32 + 1;
    let found = match value.get("schema") {
        None => 1,
        Some(schema) => schema
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
            .ok_or_else(|| broken("版本字段无效"))?,
    };
    if found > current {
        return Err(Fault::Newer(found));
    }
    let value = migrate(value, found, chain).map_err(Fault::Broken)?;
    let mut document: Document = serde_json::from_value(value).map_err(broken)?;
    if document.settings.mcp_port == 0 {
        return Err(broken("MCP 端口无效"));
    }
    document.schema = current;
    Ok((document, found < current))
}

fn sibling(root: &Path, kind: &str) -> (PathBuf, String) {
    let name = format!("settings.{kind}-{}.json", uuid::Uuid::new_v4());
    (root.join(&name), name)
}

fn persist(path: &Path, document: &Document) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec_pretty(document).map_err(|e| e.to_string())?)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

pub struct Preferences {
    path: PathBuf,
    modules: Vec<Registered>,
    problem: Option<String>,
    current: Mutex<State>,
}
impl Preferences {
    fn read(&self) -> MutexGuard<'_, State> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> Result<MutexGuard<'_, State>, String> {
        self.current.lock().map_err(|_| "设置锁不可用".into())
    }

    fn view(&self, settings: Settings) -> SettingsView {
        SettingsView {
            settings,
            problem: self.problem.clone(),
        }
    }

    pub fn get(&self) -> Settings {
        self.read().document.settings.clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let mut guard = self.write()?;
        let mut next = guard.document.clone();
        change(&mut next.settings);
        persist(&self.path, &next)?;
        guard.document = next;
        Ok(guard.document.settings.clone())
    }

    fn registered(&self, name: &str) -> Result<&Registered, String> {
        self.modules
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| format!("未注册的设置模块：{name}"))
    }

    fn store(&self, module: &Registered, state: &mut State, value: Value) -> Result<Value, String> {
        if state.issues.get(module.name).is_some_and(|i| i.frozen) {
            return Err("此模块的设置来自更高版本，不能在本版本修改".into());
        }
        let data = (module.check)(value)?;
        let mut next = state.document.clone();
        next.modules.insert(module.name.into(), module.entry(&data));
        persist(&self.path, &next)?;
        state.document = next;
        state.issues.remove(module.name);
        Ok(data)
    }

    pub fn module_view(&self, name: &str) -> Result<ModuleView, String> {
        Ok(self.registered(name)?.view(&self.read()))
    }

    pub fn set_module_value(&self, name: &str, value: Value) -> Result<ModuleView, String> {
        let module = self.registered(name)?;
        let value = self.store(module, &mut *self.write()?, value)?;
        Ok(ModuleView {
            value,
            problem: None,
        })
    }
}

#[allow(dead_code)]
impl Preferences {
    pub fn module<T: ModuleSettings>(&self) -> T {
        self.module_view(T::NAME)
            .ok()
            .and_then(|view| serde_json::from_value(view.value).ok())
            .unwrap_or_default()
    }

    pub fn update_module<T: ModuleSettings>(
        &self,
        change: impl FnOnce(&mut T),
    ) -> Result<T, String> {
        let module = self.registered(T::NAME)?;
        let mut guard = self.write()?;
        let mut next: T =
            serde_json::from_value(module.view(&guard).value).map_err(|e| e.to_string())?;
        change(&mut next);
        let value = serde_json::to_value(&next).map_err(|e| e.to_string())?;
        self.store(module, &mut guard, value)?;
        Ok(next)
    }
}

#[tauri::command]
pub fn get_settings(state: tauri::State<Preferences>) -> SettingsView {
    state.view(state.get())
}
#[tauri::command]
pub fn set_theme(theme: Theme, state: tauri::State<Preferences>) -> Result<SettingsView, String> {
    Ok(state.view(state.update(|s| s.theme = theme)?))
}
#[tauri::command]
pub fn module_settings_get(
    module: String,
    state: tauri::State<Preferences>,
) -> Result<ModuleView, String> {
    state.module_view(&module)
}
#[tauri::command]
pub fn module_settings_set(
    module: String,
    value: Value,
    state: tauri::State<Preferences>,
) -> Result<ModuleView, String> {
    state.set_module_value(&module, value)
}
