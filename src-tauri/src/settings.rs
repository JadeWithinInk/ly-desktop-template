use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

mod project;
#[cfg(test)]
mod tests;

pub use project::*;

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub mcp_enabled: bool,
    pub mcp_port: u16,
    pub diagnostics_auto_send: bool,
    pub update_channel: UpdateChannel,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            mcp_enabled: false,
            mcp_port: 8765,
            diagnostics_auto_send: false,
            update_channel: UpdateChannel::Stable,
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

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn newer_message(version: u32) -> String {
    format!("此模块的设置来自更高版本（{version}），当前显示默认值，且不能在本版本修改。")
}

fn damaged_message(kept: &str) -> String {
    format!("此模块的设置无法读取，已恢复默认值。原设置文件保留为 {kept}")
}

const FROZEN: &str = "此模块的设置来自更高版本，不能在本版本修改";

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
    fn of<T: ModuleSettings>() -> Self {
        Self {
            name: T::NAME,
            migrations: T::MIGRATIONS,
            check: check::<T>,
            default: default_value::<T>,
        }
    }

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

#[derive(Default)]
struct Loaded {
    migrated: bool,
    damaged: Vec<(&'static str, String)>,
    newer: Vec<(&'static str, u32)>,
}

fn load_area<'a>(
    modules: impl IntoIterator<Item = &'a Registered>,
    area: &mut Map<String, Value>,
) -> Loaded {
    let mut loaded = Loaded::default();
    for module in modules {
        let Some(raw) = area.get(module.name) else {
            continue;
        };
        match module.load(raw) {
            Ok(None) => {}
            Ok(Some(entry)) => {
                area.insert(module.name.into(), entry);
                loaded.migrated = true;
            }
            Err(Fault::Newer(version)) => {
                tracing::warn!(module = module.name, version, "模块设置版本高于本应用");
                loaded.newer.push((module.name, version));
            }
            Err(Fault::Broken(reason)) => {
                area.remove(module.name);
                loaded.damaged.push((module.name, reason));
            }
        }
    }
    loaded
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
    project_modules: Vec<Registered>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            chain: MIGRATIONS,
            modules: Vec::new(),
            project_modules: Vec::new(),
        }
    }
}

fn check_names(modules: &[Registered]) -> Result<(), String> {
    for (index, module) in modules.iter().enumerate() {
        if !valid_name(module.name) || modules[..index].iter().any(|m| m.name == module.name) {
            return Err(format!("设置模块名无效或重复：{}", module.name));
        }
    }
    Ok(())
}

impl Registry {
    pub fn module<T: ModuleSettings>(mut self) -> Self {
        self.modules.push(Registered::of::<T>());
        self
    }

    pub fn project_module<T: ModuleSettings>(mut self) -> Self {
        self.project_modules.push(Registered::of::<T>());
        self
    }

    pub fn open(self, root: &Path) -> Result<Preferences, String> {
        check_names(&self.modules)?;
        check_names(&self.project_modules)?;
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
            project_modules: self.project_modules,
            problem,
            current: Mutex::new(state),
        })
    }

    fn load_modules(
        &self,
        root: &Path,
        path: &Path,
        state: &mut State,
        migrated: bool,
    ) -> Result<(), String> {
        let loaded = load_area(&self.modules, &mut state.document.modules);
        for (module, version) in loaded.newer {
            state.issues.insert(
                module,
                Issue {
                    message: newer_message(version),
                    frozen: true,
                },
            );
        }
        let Some(name) = settle(
            path,
            root,
            &path.with_extension("tmp"),
            &state.document,
            migrated || loaded.migrated,
            !loaded.damaged.is_empty(),
        )?
        else {
            return Ok(());
        };
        for (module, reason) in loaded.damaged {
            tracing::warn!(module, file = name, %reason, "模块设置已备份，已恢复默认值");
            state.issues.insert(
                module,
                Issue {
                    message: damaged_message(&name),
                    frozen: false,
                },
            );
        }
        Ok(())
    }
}

fn settle(
    path: &Path,
    backups: &Path,
    temp: &Path,
    document: &impl Serialize,
    migrated: bool,
    damaged: bool,
) -> Result<Option<String>, String> {
    if !migrated && !damaged {
        return Ok(None);
    }
    let (backup, name) = sibling(backups, if damaged { "broken" } else { "backup" });
    fs::copy(path, &backup).map_err(|e| format!("无法备份设置文件：{e}"))?;
    persist(path, temp, document)?;
    if migrated {
        tracing::info!(file=%backup.display(), "设置已迁移，原文件已备份");
    }
    Ok(Some(name))
}

fn read_versioned(bytes: &[u8], chain: &[Migration]) -> Result<(Value, bool), Fault> {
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
    Ok((value, found < current))
}

fn read_document(bytes: &[u8], chain: &[Migration]) -> Result<(Document, bool), Fault> {
    let (value, migrated) = read_versioned(bytes, chain)?;
    let mut document: Document = serde_json::from_value(value).map_err(broken)?;
    if document.settings.mcp_port == 0 {
        return Err(broken("MCP 端口无效"));
    }
    document.schema = chain.len() as u32 + 1;
    Ok((document, migrated))
}

fn sibling(root: &Path, kind: &str) -> (PathBuf, String) {
    let name = format!("settings.{kind}-{}.json", uuid::Uuid::new_v4());
    (root.join(&name), name)
}

fn persist(path: &Path, temp: &Path, document: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(document).map_err(|e| e.to_string())?;
    let written = fs::File::create(temp).and_then(|mut file| {
        file.write_all(&bytes)?;
        file.sync_all()
    });
    let result = written.and_then(|_| fs::rename(temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map_err(|e| e.to_string())
}

pub struct Preferences {
    path: PathBuf,
    modules: Vec<Registered>,
    project_modules: Vec<Registered>,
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
        persist(&self.path, &self.path.with_extension("tmp"), &next)?;
        guard.document = next;
        Ok(guard.document.settings.clone())
    }

    fn registered(&self, name: &str) -> Result<&Registered, String> {
        self.modules
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| format!("未注册的设置模块：{name}"))
    }

    fn project_registered(&self, name: &str) -> Result<&Registered, String> {
        self.project_modules
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| format!("未注册的项目设置模块：{name}"))
    }

    fn store(&self, module: &Registered, state: &mut State, value: Value) -> Result<Value, String> {
        if state.issues.get(module.name).is_some_and(|i| i.frozen) {
            return Err(FROZEN.into());
        }
        let data = (module.check)(value)?;
        let mut next = state.document.clone();
        next.modules.insert(module.name.into(), module.entry(&data));
        persist(&self.path, &self.path.with_extension("tmp"), &next)?;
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
/// 应用设置变化后广播给所有窗口，辅助窗口据此跟随主题等设置。
pub const SETTINGS_CHANGED: &str = "settings:changed";

fn announce(app: &tauri::AppHandle, view: SettingsView) -> SettingsView {
    use tauri::Emitter;
    if let Err(e) = app.emit(SETTINGS_CHANGED, &view) {
        tracing::warn!(reason = %e, "无法向界面通知设置变化");
    }
    view
}

#[tauri::command]
pub fn set_theme(
    app: tauri::AppHandle,
    theme: Theme,
    state: tauri::State<Preferences>,
) -> Result<SettingsView, String> {
    Ok(announce(
        &app,
        state.view(state.update(|s| s.theme = theme)?),
    ))
}
#[tauri::command]
pub fn set_update_channel(
    app: tauri::AppHandle,
    channel: UpdateChannel,
    state: tauri::State<Preferences>,
) -> Result<SettingsView, String> {
    Ok(announce(
        &app,
        state.view(state.update(|s| s.update_channel = channel)?),
    ))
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
