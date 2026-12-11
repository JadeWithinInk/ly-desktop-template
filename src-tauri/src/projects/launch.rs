use super::{Project, Projects};
use crate::i18n::{Text, text};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager, Runtime};

pub const PROJECTS_IMPORTED: &str = "projects:imported";
pub(super) const MAX_PER_LAUNCH: usize = 16;
const MAX_PENDING: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct PackageType {
    pub extension: String,
    pub description: Text,
}

impl PackageType {
    pub fn from_config(config: &tauri::Config) -> Result<Self, Text> {
        let association = config
            .bundle
            .file_associations
            .iter()
            .flatten()
            .next()
            .ok_or_else(|| text!("projects.launch.noAssociation"))?;
        let extension = association
            .ext
            .first()
            .map(|ext| ext.0.clone())
            .filter(|ext| !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()))
            .ok_or_else(|| text!("projects.launch.extensionInvalid"))?;
        let product = config.product_name.as_deref().unwrap_or(extension.as_str());
        let description = text!("projects.launch.description", product = product);
        Ok(Self {
            extension,
            description,
        })
    }

    pub fn file_name(&self, stem: &str) -> String {
        format!("{stem}.{}", self.extension)
    }

    fn matches(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(&self.extension))
    }

    pub fn select(&self, args: &[String], cwd: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = Vec::new();
        for arg in args {
            let path = cwd.join(arg);
            if !path.is_absolute()
                || !self.matches(&path)
                || !fs::metadata(&path).is_ok_and(|m| m.is_file())
            {
                tracing::info!(arg, cwd = %cwd.display(), "忽略不是项目包文件的启动参数");
            } else if found.len() == MAX_PER_LAUNCH {
                tracing::warn!(
                    arg,
                    "一次启动最多导入 {MAX_PER_LAUNCH} 个项目包，已忽略其余文件"
                );
            } else if !found.contains(&path) {
                found.push(path);
            }
        }
        found
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum PackageImport {
    Imported { file: String, project: Project },
    Failed { file: String, error: Text },
}

#[derive(Clone)]
pub struct Packages(Arc<PackagesInner>);

struct PackagesInner {
    kind: PackageType,
    pending: Mutex<Vec<PackageImport>>,
}

impl Packages {
    pub fn new(kind: PackageType) -> Self {
        Self(Arc::new(PackagesInner {
            kind,
            pending: Mutex::new(Vec::new()),
        }))
    }

    pub fn kind(&self) -> &PackageType {
        &self.0.kind
    }

    fn pending(&self) -> MutexGuard<'_, Vec<PackageImport>> {
        self.0
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, results: Vec<PackageImport>) {
        let mut pending = self.pending();
        pending.extend(results);
        let excess = pending.len().saturating_sub(MAX_PENDING);
        if excess > 0 {
            tracing::warn!(excess, "界面长时间未取走导入结果，已丢弃最早的记录");
            pending.drain(..excess);
        }
    }

    pub fn take(&self) -> Vec<PackageImport> {
        std::mem::take(&mut *self.pending())
    }
}

fn import_one(projects: &Projects, path: &Path) -> PackageImport {
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match projects.import_project(path) {
        Ok((_, project)) => {
            tracing::info!(path = %path.display(), project = %project.id, "已从启动参数导入项目");
            PackageImport::Imported { file, project }
        }
        Err(err) => {
            tracing::warn!(path = %path.display(), %err, "无法从启动参数导入项目");
            PackageImport::Failed {
                file,
                error: Text::from(err),
            }
        }
    }
}

pub fn receive_packages<R: Runtime>(app: &AppHandle<R>, args: &[String], cwd: &Path) {
    let packages = app.state::<Packages>().inner().clone();
    let projects = app.state::<Projects>().inner().clone();
    let (app, args, cwd) = (app.clone(), args.to_vec(), cwd.to_path_buf());
    tauri::async_runtime::spawn_blocking(move || {
        let paths = packages.kind().select(&args, &cwd);
        if paths.is_empty() {
            return;
        }
        let results = paths.iter().map(|p| import_one(&projects, p)).collect();
        packages.push(results);
        if let Err(err) = app.emit(PROJECTS_IMPORTED, ()) {
            tracing::warn!(%err, "无法通知界面项目包导入结果");
        }
    });
}
