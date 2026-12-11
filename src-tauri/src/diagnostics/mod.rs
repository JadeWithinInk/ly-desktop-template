use crate::i18n::{Text, text};
use crate::logging;
use crate::projects::atomic_file;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub mod session;
mod support;
#[cfg(test)]
mod tests;
pub mod upload;

pub use support::*;

pub const LOG_BUDGET: u64 = 64 * 1024 * 1024;
const MODULE_BUDGET: u64 = 16 * 1024 * 1024;
const SETTINGS_LIMIT: u64 = 8 * 1024 * 1024;
// i18n-exempt 写入诊断包的占位值，只给技术支持看
const REDACTED: &str = "<已隐去>";
const SECRET_HINTS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "credential",
    "privatekey",
    "apikey",
    "accesskey",
    "authorization",
    "cookie",
];

pub(crate) fn contents() -> Vec<(&'static str, Text)> {
    vec![
        ("manifest.json", text!("diagnostics.contents.manifest")),
        ("app.json", text!("diagnostics.contents.app")),
        ("settings.json", text!("diagnostics.contents.settings")),
        ("license.json", text!("diagnostics.contents.license")),
        ("projects.json", text!("diagnostics.contents.projects")),
        ("services.json", text!("diagnostics.contents.services")),
        (
            "logs/",
            text!(
                "diagnostics.contents.logs",
                limit = LOG_BUDGET / 1024 / 1024
            ),
        ),
    ]
}

pub(crate) fn module_contents(name: &str) -> Text {
    text!("diagnostics.contents.module", name = name)
}

fn described(path: &str) -> String {
    contents()
        .into_iter()
        .find(|(p, _)| *p == path)
        .map(|(_, d)| d.to_string())
        .unwrap_or_default()
}

pub(crate) fn excluded() -> Vec<Text> {
    vec![
        text!("diagnostics.excluded.licensing"),
        text!("diagnostics.excluded.activation"),
        text!("diagnostics.excluded.projects"),
        text!("diagnostics.excluded.secrets"),
        text!("diagnostics.excluded.other"),
    ]
}

pub trait DiagnosticsModule: Send + Sync + 'static {
    const NAME: &'static str;

    fn collect(&self, files: &mut ModuleFiles) -> Result<(), String>;
}

pub struct ModuleFiles {
    files: Vec<(String, Vec<u8>)>,
    used: u64,
}

impl ModuleFiles {
    pub fn add(&mut self, name: &str, contents: impl Into<Vec<u8>>) -> Result<(), String> {
        let valid = (1..=64).contains(&name.len())
            && !name.starts_with('.')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if !valid {
            // i18n-exempt 模块收集错误只写入诊断包清单与日志
            return Err(format!("诊断文件名无效：{name}"));
        }
        if self.files.iter().any(|(n, _)| n == name) {
            // i18n-exempt 模块收集错误只写入诊断包清单与日志
            return Err(format!("诊断文件重复：{name}"));
        }
        let contents = contents.into();
        if self.used + contents.len() as u64 > MODULE_BUDGET {
            return Err(format!(
                // i18n-exempt 模块收集错误只写入诊断包清单与日志
                "模块诊断内容超过 {} MiB",
                MODULE_BUDGET / 1024 / 1024
            ));
        }
        self.used += contents.len() as u64;
        self.files.push((name.to_owned(), contents));
        Ok(())
    }

    pub fn add_json(&mut self, name: &str, value: &impl Serialize) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
        self.add(name, bytes)
    }
}

type Collect = Box<dyn Fn(&mut ModuleFiles) -> Result<(), String> + Send + Sync>;

pub(crate) struct Registered {
    name: &'static str,
    collect: Collect,
}

#[derive(Default)]
pub struct Registry {
    modules: Vec<Registered>,
}

impl Registry {
    pub fn module<T: DiagnosticsModule>(mut self, module: T) -> Self {
        self.modules.push(Registered {
            name: T::NAME,
            collect: Box::new(move |files| module.collect(files)),
        });
        self
    }

    pub fn build(self) -> Result<Diagnostics, Text> {
        for (index, module) in self.modules.iter().enumerate() {
            let named = !module.name.is_empty()
                && module
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !named || self.modules[..index].iter().any(|m| m.name == module.name) {
                return Err(text!("diagnostics.invalidModule", name = module.name));
            }
        }
        Ok(Diagnostics(Arc::new(self.modules)))
    }
}

pub struct Diagnostics(Arc<Vec<Registered>>);

impl Diagnostics {
    pub(crate) fn module_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.0.iter().map(|m| m.name)
    }
}

pub(crate) struct Sources {
    pub app: Value,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub license: Value,
    pub services: Value,
    pub current_project: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    path: String,
    bytes: u64,
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated_from: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Omitted {
    name: String,
    bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModuleOutcome {
    name: &'static str,
    files: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format: &'static str,
    version: u32,
    created_at: String,
    files: Vec<Listed>,
    log_budget_bytes: u64,
    omitted_logs: Vec<Omitted>,
    modules: Vec<ModuleOutcome>,
    notes: Vec<String>,
    excluded: Vec<String>,
}

struct Bundle<W: Write + Seek> {
    zip: ZipWriter<W>,
    manifest: Manifest,
}

impl<W: Write + Seek> Bundle<W> {
    fn options() -> SimpleFileOptions {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(true)
    }

    fn add(&mut self, path: &str, bytes: &[u8], description: String) -> io::Result<()> {
        self.zip.start_file(path, Self::options())?;
        self.zip.write_all(bytes)?;
        self.manifest.files.push(Listed {
            path: path.to_owned(),
            bytes: bytes.len() as u64,
            description,
            truncated_from: None,
        });
        Ok(())
    }

    fn add_json(&mut self, path: &str, value: &Value, description: String) -> io::Result<()> {
        self.add(path, &serde_json::to_vec_pretty(value)?, description)
    }
}

fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > limit {
        // i18n-exempt 只写入诊断包的说明
        return Err(io::Error::other("文件不是普通文件或过大"));
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn sensitive(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    key.ends_with("key") || key == "pin" || SECRET_HINTS.iter().any(|h| key.contains(h))
}

fn redact(value: &mut Value) -> usize {
    match value {
        Value::Object(fields) => fields
            .iter_mut()
            .map(|(key, value)| {
                if sensitive(key) && !value.is_null() {
                    *value = Value::String(REDACTED.into());
                    1
                } else {
                    redact(value)
                }
            })
            .sum(),
        Value::Array(items) => items.iter_mut().map(redact).sum(),
        _ => 0,
    }
}

fn settings(data_dir: &Path, notes: &mut Vec<String>) -> Option<Value> {
    let path = data_dir.join("settings.json");
    match read_limited(&path, SETTINGS_LIMIT) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(mut value) => {
                let hidden = redact(&mut value);
                if hidden > 0 {
                    notes.push(format!(
                        // i18n-exempt 诊断包清单中的说明，只给技术支持看
                        "settings.json 中有 {hidden} 个疑似凭据的字段值已隐去"
                    ));
                }
                Some(value)
            }
            Err(e) => {
                // i18n-exempt 诊断包清单中的说明，只给技术支持看
                notes.push(format!("settings.json 无法解析，未纳入：{e}"));
                None
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // i18n-exempt 诊断包清单中的说明，只给技术支持看
            notes.push("尚未生成 settings.json，应用使用默认设置".into());
            None
        }
        Err(e) => {
            // i18n-exempt 诊断包清单中的说明，只给技术支持看
            notes.push(format!("无法读取 settings.json：{e}"));
            None
        }
    }
}

fn project_entry(dir: &Path, id: &str, current: Option<&str>) -> Value {
    let read = || -> Result<u64, String> {
        let bytes =
            read_limited(&dir.join("project.json"), 64 * 1024).map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if value.get("id").and_then(Value::as_str) != Some(id) {
            // i18n-exempt 写入诊断包的项目概况，只给技术支持看
            return Err("项目编号与目录不符".into());
        }
        let version = value
            .get("version")
            .and_then(Value::as_u64)
            // i18n-exempt 写入诊断包的项目概况，只给技术支持看
            .ok_or("缺少格式版本")?;
        let portable = dir
            .join("portable")
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir());
        if !portable {
            // i18n-exempt 写入诊断包的项目概况，只给技术支持看
            return Err("项目资源目录不可用".into());
        }
        Ok(version)
    };
    let mut entry = json!({ "id": id, "current": current == Some(id) });
    match read() {
        Ok(version) => entry["formatVersion"] = version.into(),
        Err(problem) => entry["problem"] = problem.into(),
    }
    entry
}

fn projects(data_dir: &Path, current: Option<&str>) -> Value {
    let root = data_dir.join("projects");
    let mut items = Vec::new();
    let mut leftovers = Map::new();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let canonical = uuid::Uuid::parse_str(&name)
                .ok()
                .is_some_and(|id| id.to_string() == name);
            if canonical && entry.file_type().is_ok_and(|t| t.is_dir()) {
                items.push(project_entry(&entry.path(), &name, current));
            } else if let Some(kind) = [".new-", ".deleted-", ".write-", ".damaged-current-"]
                .into_iter()
                .find(|prefix| name.starts_with(prefix))
            {
                let counter = leftovers
                    .entry(kind.trim_matches(['.', '-']))
                    .or_insert(json!(0));
                *counter = json!(counter.as_u64().unwrap_or(0) + 1);
            }
        }
    }
    items.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    json!({
        "count": items.len(),
        "currentId": current,
        "projects": items,
        "leftovers": leftovers,
    })
}

struct LogFile {
    name: String,
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
}

fn log_files(dir: &Path) -> Vec<LogFile> {
    let mut files: Vec<LogFile> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let meta = entry.path().symlink_metadata().ok()?;
            (meta.is_file() && logging::is_log_file(&name)).then(|| LogFile {
                path: entry.path(),
                bytes: meta.len(),
                modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                name,
            })
        })
        .collect();
    files.sort_by(|a, b| {
        (b.name == logging::CURRENT, b.modified, &b.name).cmp(&(
            a.name == logging::CURRENT,
            a.modified,
            &a.name,
        ))
    });
    files
}

fn add_logs<W: Write + Seek>(bundle: &mut Bundle<W>, dir: &Path, budget: u64) -> io::Result<()> {
    let mut remaining = budget;
    for file in log_files(dir) {
        if remaining == 0 {
            bundle.manifest.omitted_logs.push(Omitted {
                name: file.name,
                bytes: file.bytes,
            });
            continue;
        }
        let path = format!("logs/{}", file.name);
        let mut source = match File::open(&file.path) {
            Ok(source) => source,
            Err(e) => {
                bundle
                    .manifest
                    .notes
                    // i18n-exempt 诊断包清单中的说明，只给技术支持看
                    .push(format!("无法读取日志 {}：{e}", file.name));
                continue;
            }
        };
        bundle.zip.start_file(&path, Bundle::<W>::options())?;
        let (written, truncated_from) = if file.bytes <= remaining {
            (
                io::copy(&mut source.take(file.bytes), &mut bundle.zip)?,
                None,
            )
        } else {
            source.seek(SeekFrom::Start(file.bytes - remaining))?;
            let mut reader = BufReader::new(source.take(remaining));
            let mut partial = Vec::new();
            let skipped = reader.read_until(b'\n', &mut partial)? as u64;
            let header = format!(
                // i18n-exempt 写入诊断包日志文件的截断说明
                "（此文件超出诊断包的日志总量上限，仅保留末尾 {} 字节）\n",
                remaining - skipped
            );
            bundle.zip.write_all(header.as_bytes())?;
            let copied = io::copy(&mut reader, &mut bundle.zip)?;
            (header.len() as u64 + copied, Some(file.bytes))
        };
        remaining = remaining.saturating_sub(file.bytes.min(remaining));
        bundle.manifest.files.push(Listed {
            path,
            bytes: written,
            description: if file.name == logging::CURRENT {
                // i18n-exempt 诊断包清单中的说明，只给技术支持看
                "当前写入的运行日志".into()
            } else {
                // i18n-exempt 诊断包清单中的说明，只给技术支持看
                "保留期内的日志归档".into()
            },
            truncated_from,
        });
    }
    Ok(())
}

fn add_modules<W: Write + Seek>(bundle: &mut Bundle<W>, modules: &[Registered]) -> io::Result<()> {
    for module in modules {
        let mut files = ModuleFiles {
            files: Vec::new(),
            used: 0,
        };
        let result = panic::catch_unwind(AssertUnwindSafe(|| (module.collect)(&mut files)))
            // i18n-exempt 诊断包清单中的模块收集结果，只给技术支持看
            .unwrap_or_else(|_| Err("收集时发生内部错误，详情见日志".into()));
        let outcome = match result {
            Ok(()) => {
                for (name, contents) in &files.files {
                    bundle.add(
                        &format!("modules/{}/{name}", module.name),
                        contents,
                        module_contents(module.name).to_string(),
                    )?;
                }
                ModuleOutcome {
                    name: module.name,
                    files: files.files.len(),
                    error: None,
                }
            }
            Err(error) => {
                tracing::warn!(module = module.name, %error, "业务模块诊断信息收集失败");
                ModuleOutcome {
                    name: module.name,
                    files: 0,
                    error: Some(error),
                }
            }
        };
        bundle.manifest.modules.push(outcome);
    }
    Ok(())
}

fn write_bundle<W: Write + Seek>(
    sources: &Sources,
    modules: &[Registered],
    out: W,
    log_budget: u64,
) -> io::Result<()> {
    let mut bundle = Bundle {
        zip: ZipWriter::new(out),
        manifest: Manifest {
            format: "ly-desktop-diagnostics",
            version: 1,
            created_at: chrono::Local::now().to_rfc3339(),
            files: Vec::new(),
            log_budget_bytes: log_budget,
            omitted_logs: Vec::new(),
            modules: Vec::new(),
            notes: Vec::new(),
            excluded: excluded().iter().map(Text::to_string).collect(),
        },
    };
    bundle.add_json("app.json", &sources.app, described("app.json"))?;
    if let Some(value) = settings(&sources.data_dir, &mut bundle.manifest.notes) {
        bundle.add_json("settings.json", &value, described("settings.json"))?;
    }
    bundle.add_json("license.json", &sources.license, described("license.json"))?;
    bundle.add_json(
        "projects.json",
        &projects(&sources.data_dir, sources.current_project.as_deref()),
        described("projects.json"),
    )?;
    bundle.add_json(
        "services.json",
        &sources.services,
        described("services.json"),
    )?;
    add_modules(&mut bundle, modules)?;
    add_logs(&mut bundle, &sources.log_dir, log_budget)?;
    let mut manifest = serde_json::to_vec_pretty(&bundle.manifest)?;
    manifest.push(b'\n');
    bundle
        .zip
        .start_file("manifest.json", Bundle::<W>::options())?;
    bundle.zip.write_all(&manifest)?;
    bundle.zip.finish()?;
    Ok(())
}

fn export(
    sources: &Sources,
    modules: &[Registered],
    target: &Path,
    log_budget: u64,
) -> io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other(text!("diagnostics.export.noFolder")))?
        .canonicalize()?;
    if parent.starts_with(sources.data_dir.canonicalize()?) {
        return Err(io::Error::other(text!("diagnostics.export.insideDataDir")));
    }
    atomic_file(target, |file| {
        write_bundle(sources, modules, file, log_budget)
    })
}

#[cfg(windows)]
fn os_info() -> Value {
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
    };
    let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let text = |name: &str| -> Option<String> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut buffer = [0u16; 256];
        let mut size = (buffer.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (status == 0).then(|| {
            String::from_utf16_lossy(&buffer[..buffer.iter().position(|c| *c == 0).unwrap_or(0)])
        })
    };
    let name: Vec<u16> = "UBR\0".encode_utf16().collect();
    let mut revision = 0u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            (&mut revision as *mut u32).cast(),
            &mut size,
        )
    };
    json!({
        "family": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "productName": text("ProductName"),
        "displayVersion": text("DisplayVersion"),
        "build": text("CurrentBuildNumber"),
        "revision": (status == 0).then_some(revision),
    })
}

#[cfg(not(windows))]
fn os_info() -> Value {
    json!({ "family": std::env::consts::OS, "arch": std::env::consts::ARCH })
}

fn update_config() -> Value {
    let config: Value =
        serde_json::from_str(include_str!("../../updater.json")).unwrap_or(Value::Null);
    json!({
        "enabled": config.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        "endpoint": config.get("endpoint").and_then(Value::as_str).unwrap_or_default(),
        "publicKeyConfigured": config
            .get("publicKey")
            .and_then(Value::as_str)
            .is_some_and(|k| !k.trim().is_empty()),
    })
}

pub(crate) struct Snapshot {
    pub(crate) info: crate::AppInfo,
    mcp: Value,
    current_project: Option<String>,
}

impl Snapshot {
    pub async fn take(app: &AppHandle) -> Self {
        let info = app.state::<crate::AppInfo>().inner().clone();
        let preferences = app.state::<crate::settings::Preferences>().get();
        let mcp = app
            .state::<crate::mcp::Mcp>()
            .status(preferences.mcp_port)
            .await;
        let current_project = app
            .state::<crate::projects::Projects>()
            .current()
            .map(|p| p.id);
        Self {
            info,
            mcp: serde_json::to_value(mcp).unwrap_or(Value::Null),
            current_project,
        }
    }

    pub fn sources(self) -> Sources {
        logging::flush();
        let info = self.info;
        Sources {
            app: json!({
                "name": info.name,
                "version": info.version,
                "commit": info.commit,
                "builtAt": info.built_at,
                "dataDir": info.data_dir,
                "logDir": info.log_dir,
                "exportedAt": chrono::Local::now().to_rfc3339(),
                "os": os_info(),
            }),
            license: serde_json::to_value(crate::licensing::current_status())
                .unwrap_or(Value::Null),
            services: json!({
                "mcp": self.mcp,
                "update": update_config(),
                "diagnosticsUpload": upload::summary(),
            }),
            data_dir: info.data_dir,
            log_dir: info.log_dir,
            current_project: self.current_project,
        }
    }
}

#[tauri::command]
pub async fn diagnostics_export(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Diagnostics>,
) -> Result<Option<String>, Text> {
    let selected = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter(text!("diagnostics.export.filter").localized(), &["zip"])
        .set_file_name(format!(
            "diagnostics-{}.zip",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ))
        .save_file()
        .await;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let target = selected.path().to_path_buf();
    let snapshot = Snapshot::take(&app).await;
    let modules = state.0.clone();
    tracing::info!(path = %target.display(), "开始导出诊断包");
    let result = tauri::async_runtime::spawn_blocking(move || {
        export(&snapshot.sources(), &modules, &target, LOG_BUDGET).map(|_| target)
    })
    .await
    .map_err(|e| text!("diagnostics.export.aborted", error = e.to_string()))?;
    match result {
        Ok(target) => {
            tracing::info!(path = %target.display(), "诊断包已导出");
            Ok(Some(target.display().to_string()))
        }
        Err(error) => {
            tracing::warn!(%error, "诊断包导出失败");
            Err(text!("diagnostics.export.failed", error = &error))
        }
    }
}
