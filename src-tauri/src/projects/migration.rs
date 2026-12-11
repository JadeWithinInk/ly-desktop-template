use super::{Projects, Staging, atomic_file, check_real, invalid};
use crate::i18n::{Text, text};
use crate::settings::Migration;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

#[cfg(test)]
mod tests;

pub(super) const VERSION_FILE: &str = ".version.json";
const VERSION_LIMIT: u64 = 4 * 1024;
const STAGING_PREFIX: &str = ".migrating-";
const JOURNAL: &str = ".migration-journal.json";

pub type ProjectMigration = fn(&ModuleDirs) -> Result<(), String>;

pub trait ProjectModule {
    const NAME: &'static str;
    const MIGRATIONS: &'static [ProjectMigration] = &[];
}

pub struct ModuleDirs {
    portable: PathBuf,
    local: PathBuf,
}

#[allow(dead_code)]
impl ModuleDirs {
    pub fn portable(&self) -> &Path {
        &self.portable
    }

    pub fn local(&self) -> &Path {
        &self.local
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Problem {
    Newer { version: u32, supported: u32 },
    Damaged { reason: Text },
    Failed { reason: Text },
}

pub(super) fn damaged(reason: impl Into<Text>) -> Problem {
    Problem::Damaged {
        reason: reason.into(),
    }
}

fn failed(reason: impl Into<Text>) -> Problem {
    Problem::Failed {
        reason: reason.into(),
    }
}

impl Problem {
    pub(super) fn describe_project(&self) -> Text {
        match self {
            Self::Newer { version, supported } => text!(
                "projects.problem.newer",
                version = *version,
                supported = *supported
            ),
            Self::Damaged { reason } => text!("projects.problem.damaged", reason = reason.clone()),
            Self::Failed { reason } => text!("projects.problem.failed", reason = reason.clone()),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unavailable {
    pub(super) id: String,
    pub(super) name: Option<String>,
    #[serde(flatten)]
    pub(super) problem: Problem,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModuleProblem {
    pub(super) module: String,
    #[serde(flatten)]
    pub(super) problem: Problem,
}

impl ModuleProblem {
    pub(super) fn describe(&self) -> Text {
        let module = self.module.as_str();
        match &self.problem {
            Problem::Newer { version, supported } => text!(
                "projects.moduleProblem.newer",
                module = module,
                version = *version,
                supported = *supported
            ),
            Problem::Damaged { reason } => text!(
                "projects.moduleProblem.damaged",
                module = module,
                reason = reason.clone()
            ),
            Problem::Failed { reason } => text!(
                "projects.moduleProblem.failed",
                module = module,
                reason = reason.clone()
            ),
        }
    }
}

impl fmt::Display for ModuleProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.describe().fmt(f)
    }
}

pub(super) fn version_of<T>(chain: &[T]) -> u32 {
    chain.len() as u32 + 1
}

pub(super) fn parse_version(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v > 0)
}

pub(super) fn raw_name(dir: &Path) -> Option<String> {
    let path = dir.join("project.json");
    if check_real(&path).ok()?.len() > 64 * 1024 {
        return None;
    }
    let value: Value = serde_json::from_reader(File::open(path).ok()?).ok()?;
    value.get("name")?.as_str().map(str::to_owned)
}

pub struct Registry {
    chain: &'static [Migration],
    modules: Vec<Module>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            chain: super::MIGRATIONS,
            modules: Vec::new(),
        }
    }
}

impl Registry {
    pub fn module<T: ProjectModule>(mut self) -> Self {
        self.modules.push(Module {
            name: T::NAME,
            migrations: T::MIGRATIONS,
        });
        self
    }

    #[cfg(test)]
    pub(super) fn chain(mut self, chain: &'static [Migration]) -> Self {
        self.chain = chain;
        self
    }

    pub fn open(self, app_root: &Path) -> Result<Projects, Text> {
        for (index, module) in self.modules.iter().enumerate() {
            let named = !module.name.is_empty()
                && module.name.len() <= 64
                && module
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !named || self.modules[..index].iter().any(|m| m.name == module.name) {
                return Err(text!("projects.moduleNameInvalid", module = module.name));
            }
        }
        Projects::load(app_root, self.chain, self.modules)
            .map_err(|err| text!("projects.openFailed", error = err))
    }
}

pub(super) struct Module {
    name: &'static str,
    migrations: &'static [ProjectMigration],
}

pub(super) fn prepare(modules: &[Module], project: &Path) -> Vec<ModuleProblem> {
    if let Err(err) = recover(project) {
        tracing::error!(project = %project.display(), %err, "中断的模块迁移无法自动恢复");
        return modules
            .iter()
            .map(|module| ModuleProblem {
                module: module.name.to_owned(),
                problem: failed(text!("projects.migration.recoverFailed", error = &err)),
            })
            .collect();
    }
    if let Ok(entries) = fs::read_dir(project) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGING_PREFIX)
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    modules
        .iter()
        .filter_map(|module| {
            let problem = ModuleProblem {
                module: module.name.to_owned(),
                problem: module.prepare(project).err()?,
            };
            tracing::warn!(project = %project.display(), reason = %problem, "模块项目数据不可用");
            Some(problem)
        })
        .collect()
}

fn present(path: &Path) -> io::Result<bool> {
    match check_real(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(invalid(text!(
            "projects.migration.moduleDirUnavailable",
            path = path.display().to_string()
        ))),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[derive(Deserialize)]
struct VersionRecord {
    version: Value,
}

fn read_version(dir: &Path) -> Result<Option<u32>, Problem> {
    let path = dir.join(VERSION_FILE);
    let meta = match check_real(&path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(damaged(err)),
    };
    if !meta.is_file() || meta.len() > VERSION_LIMIT {
        return Err(damaged(text!("projects.migration.versionFileInvalid")));
    }
    let record: VersionRecord = serde_json::from_slice(&fs::read(&path).map_err(damaged)?)
        .map_err(|e| damaged(e.to_string()))?;
    parse_version(Some(&record.version))
        .map(Some)
        .ok_or_else(|| damaged(text!("projects.versionInvalid")))
}

fn write_version(dir: &Path, version: u32) -> io::Result<()> {
    atomic_file(&dir.join(VERSION_FILE), |file| {
        serde_json::to_writer(&mut *file, &json!({ "version": version }))?;
        file.write_all(b"\n")
    })
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let meta = check_real(&source)?;
        if meta.is_dir() {
            copy_tree(&source, &target)?;
        } else if meta.is_file() {
            fs::copy(&source, &target)?;
        } else {
            return Err(invalid(text!(
                "projects.migration.uncopyable",
                path = source.display().to_string()
            )));
        }
    }
    Ok(())
}

struct Move {
    live: PathBuf,
    staged: PathBuf,
    kept: PathBuf,
    existed: bool,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    moves: Vec<JournalMove>,
}

#[derive(Serialize, Deserialize)]
struct JournalMove {
    live: String,
    staged: String,
    kept: String,
    existed: bool,
}

fn relative(project: &Path, path: &Path) -> io::Result<String> {
    let rel = path
        .strip_prefix(project)
        .map_err(|_| invalid(text!("projects.migration.pathOutside")))?;
    rel.components()
        .map(|c| match c {
            Component::Normal(part) => part
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid(text!("projects.migration.pathInvalid"))),
            _ => Err(invalid(text!("projects.migration.pathInvalid"))),
        })
        .collect::<io::Result<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

fn resolve(project: &Path, rel: &str) -> io::Result<PathBuf> {
    let mut path = project.to_path_buf();
    for part in rel.split('/') {
        let mut parts = Path::new(part).components();
        if !matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        ) {
            return Err(invalid(text!("projects.migration.journalPathInvalid")));
        }
        path.push(part);
    }
    Ok(path)
}

fn exists(path: &Path) -> io::Result<bool> {
    match check_real(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn write_journal(project: &Path, moves: &[Move]) -> io::Result<()> {
    let journal = Journal {
        moves: moves
            .iter()
            .map(|m| {
                Ok(JournalMove {
                    live: relative(project, &m.live)?,
                    staged: relative(project, &m.staged)?,
                    kept: relative(project, &m.kept)?,
                    existed: m.existed,
                })
            })
            .collect::<io::Result<_>>()?,
    };
    atomic_file(&project.join(JOURNAL), |file| {
        Ok(serde_json::to_writer(file, &journal)?)
    })
}

// 替换模块目录期间进程被终止时，按日志把每个模块目录推进到迁移后的状态；
// 迁移结果已丢失的，放回备份中的原目录，下次打开时重新迁移。
pub(super) fn recover(project: &Path) -> io::Result<()> {
    let path = project.join(JOURNAL);
    if !exists(&path)? {
        return Ok(());
    }
    if check_real(&path)?.len() > VERSION_LIMIT * 16 {
        return Err(invalid(text!("projects.migration.journalTooLarge")));
    }
    let journal: Journal = serde_json::from_slice(&fs::read(&path)?)?;
    for step in &journal.moves {
        let live = resolve(project, &step.live)?;
        let staged = resolve(project, &step.staged)?;
        let kept = resolve(project, &step.kept)?;
        if exists(&staged)? {
            if step.existed && exists(&live)? && !exists(&kept)? {
                fs::rename(&live, &kept)?;
            }
            if !exists(&live)? {
                fs::rename(&staged, &live)?;
            }
        }
        if !exists(&live)? && exists(&kept)? {
            fs::rename(&kept, &live)?;
        }
        if !exists(&live)? && step.existed {
            return Err(invalid(text!(
                "projects.migration.unrecoverable",
                path = step.live.as_str()
            )));
        }
    }
    fs::remove_file(&path)?;
    tracing::warn!(project = %project.display(), "已按迁移日志恢复中断的模块目录替换");
    Ok(())
}

impl Move {
    fn apply(&self) -> io::Result<()> {
        if self.existed {
            fs::rename(&self.live, &self.kept)?;
        }
        if let Err(err) = fs::rename(&self.staged, &self.live) {
            if self.existed {
                self.restore_original();
            }
            return Err(err);
        }
        Ok(())
    }

    fn undo(&self) -> bool {
        if let Err(err) = fs::rename(&self.live, &self.staged) {
            tracing::error!(path = %self.live.display(), %err, "无法撤回已替换的模块目录");
            return false;
        }
        !self.existed || self.restore_original()
    }

    fn restore_original(&self) -> bool {
        let result = fs::rename(&self.kept, &self.live);
        if let Err(err) = &result {
            tracing::error!(path = %self.live.display(), backup = %self.kept.display(), %err, "无法放回原模块目录，原数据保留在备份中");
        }
        result.is_ok()
    }
}

fn swap(project: &Path, moves: &[Move]) -> io::Result<()> {
    write_journal(project, moves)?;
    for (index, step) in moves.iter().enumerate() {
        if let Err(err) = step.apply() {
            let undone = moves[..index]
                .iter()
                .rev()
                .filter(|step| !step.undo())
                .count()
                == 0;
            let restored = moves
                .iter()
                .all(|m| exists(&m.live).is_ok_and(|live| live == m.existed));
            if undone && restored {
                let _ = fs::remove_file(project.join(JOURNAL));
            }
            return Err(err);
        }
    }
    if let Err(err) = fs::remove_file(project.join(JOURNAL)) {
        tracing::warn!(project = %project.display(), %err, "迁移日志删除失败，下次打开时按日志核对");
    }
    Ok(())
}

impl Module {
    fn version(&self) -> u32 {
        version_of(self.migrations)
    }

    fn prepare(&self, project: &Path) -> Result<(), Problem> {
        let portable = project.join("portable").join(self.name);
        let local = project.join("local").join(self.name);
        let has_portable = present(&portable).map_err(damaged)?;
        let has_local = present(&local).map_err(damaged)?;
        let current = self.version();
        let recorded = if has_portable {
            read_version(&portable)?
        } else {
            None
        };
        let found = match recorded {
            Some(version) => version,
            None if has_portable || has_local => 1,
            None => {
                return fs::create_dir(&portable)
                    .and_then(|_| write_version(&portable, current))
                    .map_err(failed);
            }
        };
        if found > current {
            return Err(Problem::Newer {
                version: found,
                supported: current,
            });
        }
        if found < current {
            self.migrate(project, found, has_portable, has_local)?;
        }
        Ok(())
    }

    fn migrate(
        &self,
        project: &Path,
        from: u32,
        has_portable: bool,
        has_local: bool,
    ) -> Result<(), Problem> {
        let portable = project.join("portable").join(self.name);
        let local = project.join("local").join(self.name);
        let stage = Staging::create(project, STAGING_PREFIX).map_err(failed)?;
        let dirs = ModuleDirs {
            portable: stage.path.join("portable"),
            local: stage.path.join("local"),
        };
        for (source, target, exists) in [
            (&portable, &dirs.portable, has_portable),
            (&local, &dirs.local, has_local),
        ] {
            if exists {
                copy_tree(source, target)
            } else {
                fs::create_dir(target)
            }
            .map_err(|e| failed(text!("projects.migration.stageFailed", error = e)))?;
        }
        match fs::remove_file(dirs.portable.join(VERSION_FILE)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(failed(err)),
            _ => {}
        }
        for (version, step) in (from..).zip(&self.migrations[from as usize - 1..]) {
            catch_unwind(AssertUnwindSafe(|| step(&dirs)))
                .map_or_else(
                    |_| Err(text!("projects.migration.panicked")),
                    |done| done.map_err(Text::from),
                )
                .map_err(|e| {
                    failed(text!(
                        "projects.migration.step",
                        from = version,
                        to = version + 1,
                        error = e
                    ))
                })?;
        }
        for dir in [&dirs.portable, &dirs.local] {
            if !present(dir).map_err(failed)? {
                return Err(failed(text!("projects.migration.dirRemoved")));
            }
        }
        write_version(&dirs.portable, self.version()).map_err(failed)?;
        let has_staged_local = fs::read_dir(&dirs.local).map_err(failed)?.next().is_some();
        let backup =
            project
                .join("backups")
                .join(format!("{}-v{from}-{}", self.name, Uuid::new_v4()));
        fs::create_dir_all(&backup).map_err(failed)?;
        let mut moves = vec![Move {
            live: portable,
            staged: dirs.portable.clone(),
            kept: backup.join("portable"),
            existed: has_portable,
        }];
        if has_local || has_staged_local {
            fs::create_dir_all(project.join("local")).map_err(failed)?;
            moves.push(Move {
                live: local,
                staged: dirs.local.clone(),
                kept: backup.join("local"),
                existed: has_local,
            });
        }
        if let Err(err) = swap(project, &moves) {
            let _ = fs::remove_dir(&backup);
            return Err(failed(text!("projects.migration.swapFailed", error = err)));
        }
        tracing::info!(
            module = self.name,
            from,
            to = self.version(),
            backup = %backup.display(),
            "模块项目数据已迁移，原数据已备份"
        );
        Ok(())
    }
}
