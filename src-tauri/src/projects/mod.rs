mod commands;
mod context;
mod events;
mod launch;
mod migration;
mod package;
mod recent;

pub use commands::*;
pub use context::ProjectContext;
pub use events::*;
pub use launch::*;
#[allow(unused_imports)]
pub use migration::{ModuleDirs, ProjectMigration};
pub use migration::{ProjectModule, Registry};

use crate::i18n::{Text, text};
use crate::settings::{Migration, migrate};
use migration::{Module, ModuleProblem, Problem, Unavailable, damaged, version_of};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{broadcast, watch};
use uuid::Uuid;

const MIGRATIONS: &[Migration] = &[];

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    projects: Vec<Project>,
    unavailable: Vec<Unavailable>,
    problems: BTreeMap<String, Vec<ModuleProblem>>,
    active_id: Option<String>,
    opened_at: BTreeMap<String, u64>,
    revision: u64,
}

#[derive(Serialize, Deserialize)]
struct Metadata {
    version: u32,
    #[serde(flatten)]
    project: Project,
}

#[derive(Clone)]
pub struct Projects(Arc<Inner>);

struct Inner {
    root: PathBuf,
    chain: &'static [Migration],
    modules: Vec<Module>,
    opened: Mutex<HashMap<String, Vec<ModuleProblem>>>,
    state: Mutex<Snapshot>,
    current: Mutex<Option<ProjectIdentity>>,
    changes: broadcast::Sender<CurrentProjectChange>,
    revisions: watch::Sender<u64>,
    settings: crate::settings::ProjectNotices,
}

fn error(message: Text) -> io::Error {
    io::Error::other(message)
}

fn invalid(message: impl Into<Text>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn unique_path(parent: &Path, prefix: &str) -> PathBuf {
    parent.join(format!("{prefix}{}", Uuid::new_v4()))
}

fn check_real(path: &Path) -> io::Result<fs::Metadata> {
    let m = path.symlink_metadata()?;
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0 {
        return Err(invalid(text!(
            "projects.reparsePoint",
            path = path.display().to_string()
        )));
    }
    if m.is_symlink() {
        return Err(invalid(text!(
            "projects.link",
            path = path.display().to_string()
        )));
    }
    Ok(m)
}

pub fn atomic_file<T>(
    target: &Path,
    write: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    let parent = target
        .parent()
        .ok_or_else(|| invalid(text!("projects.noParent")))?;
    let temp = unique_path(parent, ".write-");
    let mut file = File::create_new(&temp)?;
    let result = write(&mut file).and_then(|value| file.sync_all().map(|_| value));
    drop(file);
    let result = result.and_then(|value| fs::rename(&temp, target).map(|_| value));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

struct Staging {
    path: PathBuf,
}

impl Staging {
    fn create(parent: &Path, prefix: &str) -> io::Result<Self> {
        let path = unique_path(parent, prefix);
        fs::create_dir(&path)?;
        Ok(Self { path })
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // commit 后目录已改名；失败时只删除本次创建的暂存目录。
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn read_metadata(dir: &Path, chain: &[Migration]) -> Result<(Project, bool), Problem> {
    check_real(dir).map_err(damaged)?;
    let path = dir.join("project.json");
    if check_real(&path).map_err(damaged)?.len() > 64 * 1024 {
        return Err(damaged(text!("projects.metadataTooLarge")));
    }
    let value: Value = serde_json::from_reader(File::open(path).map_err(damaged)?)
        .map_err(|e| damaged(e.to_string()))?;
    let supported = version_of(chain);
    let version = migration::parse_version(value.get("version"))
        .ok_or_else(|| damaged(text!("projects.versionInvalid")))?;
    if version > supported {
        return Err(Problem::Newer { version, supported });
    }
    let value = migrate(value, version, chain).map_err(|reason| Problem::Failed { reason })?;
    let document: Metadata = serde_json::from_value(value).map_err(|e| damaged(e.to_string()))?;
    if dir.file_name().and_then(|v| v.to_str()) != Some(document.project.id.as_str()) {
        return Err(damaged(text!("projects.idMismatch")));
    }
    if !check_real(&dir.join("portable")).map_err(damaged)?.is_dir() {
        return Err(damaged(text!("projects.portableUnavailable")));
    }
    Ok((document.project, version < supported))
}

fn write_metadata(dir: &Path, project: &Project, version: u32) -> io::Result<()> {
    atomic_file(&dir.join("project.json"), |file| {
        Ok(serde_json::to_writer_pretty(
            file,
            &Metadata {
                version,
                project: project.clone(),
            },
        )?)
    })
}

fn new_project(name: String, description: String) -> io::Result<Project> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 120 || description.chars().count() > 2000 {
        return Err(invalid(text!("projects.nameInvalid")));
    }
    Ok(Project {
        id: Uuid::new_v4().to_string(),
        name: name.to_string(),
        description: description.trim().to_owned(),
    })
}

impl Projects {
    #[cfg(test)]
    pub fn open(app_root: &Path) -> Result<Self, Text> {
        Registry::default().open(app_root)
    }

    fn load(
        app_root: &Path,
        chain: &'static [Migration],
        modules: Vec<Module>,
    ) -> io::Result<Self> {
        let root = app_root.join("projects");
        fs::create_dir_all(&root)?;
        check_real(&root)?;
        let mut projects = Vec::new();
        let mut unavailable = Vec::new();
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str() else { continue };
            if Uuid::parse_str(id).is_err() {
                continue;
            }
            let path = entry.path();
            if let Err(err) = migration::recover(&path) {
                tracing::error!(project = id, %err, "中断的模块迁移无法自动恢复");
            }
            match read_metadata(&path, chain) {
                Ok((project, _)) => projects.push(project),
                Err(problem) => {
                    tracing::warn!(project = id, reason = %problem.describe_project(), "项目无法打开，已在列表中标出");
                    unavailable.push(Unavailable {
                        id: id.to_owned(),
                        name: migration::raw_name(&path),
                        problem,
                    });
                }
            }
        }
        projects.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        unavailable.sort_by(|a, b| a.id.cmp(&b.id));
        let active_path = root.join("current.json");
        let saved: Option<String> = match fs::read(&active_path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(id) => id,
                Err(err) => {
                    let backup = unique_path(&root, ".damaged-current-");
                    fs::rename(&active_path, &backup)?;
                    tracing::warn!(%err, backup=?backup, "已保留损坏的当前项目记录");
                    None
                }
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let active_id = saved.filter(|id| projects.iter().any(|p| p.id == *id));
        let mut opened_at = recent::load(&root, &projects);
        if let Some(id) = &active_id {
            opened_at.insert(id.clone(), recent::now());
            recent::save(&root, &opened_at);
        }
        let state = Snapshot {
            projects,
            unavailable,
            problems: BTreeMap::new(),
            active_id,
            opened_at,
            revision: 0,
        };
        let hub = Self(Arc::new(Inner {
            root,
            chain,
            modules,
            opened: Mutex::new(HashMap::new()),
            current: Mutex::new(state.current()),
            changes: broadcast::channel(events::BACKLOG).0,
            revisions: watch::channel(0).0,
            settings: Default::default(),
            state: Mutex::new(state),
        }));
        if let Some(id) = hub.snapshot()?.active_id {
            let opened = hub
                .opened()
                .and_then(|mut opened| hub.ensure(&mut opened, &id));
            if let Err(err) = opened {
                tracing::warn!(project = %id, %err, "无法完成当前项目的数据迁移");
            }
        }
        Ok(hub)
    }

    fn opened(&self) -> io::Result<MutexGuard<'_, HashMap<String, Vec<ModuleProblem>>>> {
        self.0
            .opened
            .lock()
            .map_err(|_| error(text!("projects.stateUnavailable")))
    }

    fn version(&self) -> u32 {
        version_of(self.0.chain)
    }

    fn ensure(
        &self,
        opened: &mut HashMap<String, Vec<ModuleProblem>>,
        id: &str,
    ) -> io::Result<(Project, PathBuf)> {
        let dir = self.dir(id)?;
        if !self.state()?.projects.iter().any(|p| p.id == id) {
            return Err(error(text!("projects.notFound")));
        }
        let (project, migrated) =
            read_metadata(&dir, self.0.chain).map_err(|p| invalid(p.describe_project()))?;
        if migrated {
            let backup = dir.join(format!("project.backup-{}.json", Uuid::new_v4()));
            fs::copy(dir.join("project.json"), &backup)?;
            write_metadata(&dir, &project, self.version())?;
            tracing::info!(project = id, backup = %backup.display(), "项目清单已迁移，原文件已备份");
        }
        if !opened.contains_key(id) {
            let problems = migration::prepare(&self.0.modules, &dir);
            if !problems.is_empty() {
                let mut state = self.state()?;
                state.problems.insert(id.to_owned(), problems.clone());
                self.commit(&mut state);
            }
            opened.insert(id.to_owned(), problems);
        }
        Ok((project, dir))
    }

    fn state(&self) -> io::Result<MutexGuard<'_, Snapshot>> {
        self.0
            .state
            .lock()
            .map_err(|_| error(text!("projects.stateUnavailable")))
    }

    fn dir(&self, id: &str) -> io::Result<PathBuf> {
        if Uuid::parse_str(id).ok().map(|v| v.to_string()).as_deref() != Some(id) {
            return Err(invalid(text!("projects.idInvalid")));
        }
        Ok(self.0.root.join(id))
    }

    fn save_current(&self, id: Option<&str>) -> io::Result<()> {
        atomic_file(&self.0.root.join("current.json"), |f| {
            serde_json::to_writer(&mut *f, &id)?;
            f.write_all(b"\n")
        })
    }

    fn snapshot(&self) -> io::Result<Snapshot> {
        Ok(self.state()?.clone())
    }

    /// 列表中（可以打开的）项目的名称；不在列表中时为 `None`。
    pub fn name_of(&self, id: &str) -> Option<String> {
        let state = self.state().ok()?;
        state
            .projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
    }

    fn stage(&self, staged: &Staging, project: &Project) -> io::Result<Vec<ModuleProblem>> {
        write_metadata(&staged.path, project, self.version())?;
        Ok(migration::prepare(&self.0.modules, &staged.path))
    }

    fn install(
        &self,
        staged: Staging,
        project: Project,
        problems: Vec<ModuleProblem>,
    ) -> io::Result<Snapshot> {
        let target = self.dir(&project.id)?;
        let mut opened = self.opened()?;
        let mut state = self.state()?;
        fs::rename(&staged.path, &target)?;
        if state.projects.is_empty() {
            if let Err(e) = self.save_current(Some(&project.id)) {
                if let Err(rollback) = fs::rename(&target, &staged.path) {
                    return Err(error(text!(
                        "projects.saveCurrentFailed",
                        error = &e,
                        rollback = &rollback
                    )));
                }
                return Err(e);
            }
            state.active_id = Some(project.id.clone());
            self.record_opened(&mut state, &project.id);
        }
        if !problems.is_empty() {
            state.problems.insert(project.id.clone(), problems.clone());
        }
        opened.insert(project.id.clone(), problems);
        state.projects.push(project);
        state
            .projects
            .sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok(self.commit(&mut state))
    }

    pub(crate) fn create(&self, name: String, description: String) -> io::Result<Snapshot> {
        let project = new_project(name, description)?;
        let staged = Staging::create(&self.0.root, ".new-")?;
        fs::create_dir(staged.path.join("portable"))?;
        let problems = self.stage(&staged, &project)?;
        self.install(staged, project, problems)
    }

    fn source(&self, id: &str) -> io::Result<(Project, PathBuf)> {
        let dir = self.dir(id)?;
        if !self.state()?.projects.iter().any(|p| p.id == id) {
            return Err(error(text!("projects.notFound")));
        }
        let (project, _) =
            read_metadata(&dir, self.0.chain).map_err(|p| invalid(p.describe_project()))?;
        Ok((project, dir))
    }

    pub(crate) fn switch(&self, id: &str) -> io::Result<Snapshot> {
        let mut opened = self.opened()?;
        self.ensure(&mut opened, id)?;
        let mut state = self.state()?;
        self.save_current(Some(id))?;
        state.active_id = Some(id.to_owned());
        self.record_opened(&mut state, id);
        Ok(self.commit(&mut state))
    }

    fn rename(&self, id: &str, name: String, description: String) -> io::Result<Snapshot> {
        let mut project = new_project(name, description)?;
        let mut opened = self.opened()?;
        let (_, dir) = self.ensure(&mut opened, id)?;
        let mut state = self.state()?;
        let entry = state
            .projects
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| error(text!("projects.notFound")))?;
        project.id = id.to_owned();
        write_metadata(&dir, &project, self.version())?;
        *entry = project;
        state
            .projects
            .sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok(self.commit(&mut state))
    }

    pub(crate) fn delete(&self, id: &str) -> io::Result<Snapshot> {
        let mut opened = self.opened()?;
        let mut state = self.state()?;
        let listed = state.projects.iter().position(|p| p.id == id);
        let unopenable = state.unavailable.iter().position(|p| p.id == id);
        if listed.is_none() && unopenable.is_none() {
            return Err(error(text!("projects.notFound")));
        }
        let path = self.dir(id)?;
        check_real(&path)?;
        let trash = unique_path(&self.0.root, ".deleted-");
        fs::rename(&path, &trash)?;
        if state.active_id.as_deref() == Some(id) {
            if let Err(e) = self.save_current(None) {
                fs::rename(&trash, &path)?;
                return Err(e);
            }
            state.active_id = None;
        }
        if let Some(idx) = listed {
            state.projects.remove(idx);
        }
        if let Some(idx) = unopenable {
            state.unavailable.remove(idx);
        }
        state.problems.remove(id);
        opened.remove(id);
        self.forget_opened(&mut state, id);
        let snapshot = self.commit(&mut state);
        drop(state);
        drop(opened);
        if let Err(err) = fs::remove_dir_all(&trash) {
            tracing::warn!(path=?trash,%err,"项目已从列表移除，资料目录仍待清理");
        }
        Ok(snapshot)
    }

    fn copy(&self, id: &str, name: String) -> io::Result<Snapshot> {
        let (source, path) = self.source(id)?;
        let project = new_project(name, source.description)?;
        let staged = Staging::create(&self.0.root, ".new-")?;
        package::copy_portable(&path, &staged.path)?;
        let problems = self.stage(&staged, &project)?;
        self.install(staged, project, problems)
    }

    fn import(&self, path: &Path) -> io::Result<Snapshot> {
        self.import_project(path).map(|(snapshot, _)| snapshot)
    }

    fn import_project(&self, path: &Path) -> io::Result<(Snapshot, Project)> {
        let staged = Staging::create(&self.0.root, ".new-")?;
        let project = package::unpack(path, &staged.path)?;
        let problems = self.stage(&staged, &project)?;
        if let Some(newer) = problems.iter().find_map(|p| match p.problem {
            Problem::Newer { version, supported } => Some((&p.module, version, supported)),
            _ => None,
        }) {
            let (module, version, supported) = newer;
            return Err(invalid(text!(
                "projects.package.moduleNewer",
                module = module.as_str(),
                version = version,
                supported = supported
            )));
        }
        Ok((self.install(staged, project.clone(), problems)?, project))
    }

    fn export(&self, id: &str, target: &Path) -> io::Result<()> {
        let (project, path) = self.source(id)?;
        let parent = target
            .parent()
            .ok_or_else(|| invalid(text!("projects.exportTargetMissing")))?
            .canonicalize()?;
        let app_root = self
            .0
            .root
            .parent()
            .ok_or_else(|| invalid(text!("projects.dataDirMissing")))?
            .canonicalize()?;
        if parent.starts_with(app_root) {
            return Err(invalid(text!("projects.exportInsideData")));
        }
        atomic_file(target, |f| package::pack(&path, project, f))
    }
}

#[cfg(test)]
mod tests;
