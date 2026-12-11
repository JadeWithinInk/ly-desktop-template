use super::{Projects, check_real, invalid, package};
use crate::i18n::{Text, text};
use crate::settings::{PROJECT_FILE, ProjectStore};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct ProjectContext {
    id: String,
    name: String,
    dir: PathBuf,
    blocked: Vec<(String, Text)>,
    hub: Projects,
}

impl fmt::Debug for ProjectContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectContext")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

fn ensure_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    if !check_real(path)?.is_dir() {
        return Err(invalid(text!(
            "projects.dirUnavailable",
            path = path.display().to_string()
        )));
    }
    Ok(())
}

impl Projects {
    pub fn context(&self, id: &str) -> io::Result<ProjectContext> {
        let mut opened = self.opened()?;
        let (project, dir) = self.ensure(&mut opened, id)?;
        let blocked = opened
            .get(id)
            .into_iter()
            .flatten()
            .map(|problem| (problem.module.clone(), problem.describe()))
            .collect();
        Ok(ProjectContext {
            id: project.id,
            name: project.name,
            dir,
            hub: self.clone(),
            blocked,
        })
    }
}

impl ProjectContext {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn portable_dir(&self, module: &str) -> io::Result<PathBuf> {
        self.module_dir("portable", module)
    }

    pub fn local_dir(&self, module: &str) -> io::Result<PathBuf> {
        self.module_dir("local", module)
    }

    pub(crate) fn with_settings<T>(
        &self,
        work: impl FnOnce(&ProjectStore) -> Result<T, crate::i18n::Text>,
    ) -> Result<T, crate::i18n::Text> {
        let state = self.hub.state()?;
        if !state.projects.iter().any(|p| p.id == self.id) {
            return Err(text!("projects.notFound"));
        }
        let portable = self.dir.join("portable");
        let usable = check_real(&self.dir)
            .and_then(|_| check_real(&portable))
            .and_then(|m| {
                m.is_dir()
                    .then_some(())
                    .ok_or_else(|| invalid(text!("projects.portableUnavailable")))
            });
        usable?;
        let local = || {
            let path = self.dir.join("local");
            ensure_dir(&path)?;
            Ok(path)
        };
        work(&ProjectStore::new(
            &self.id,
            portable,
            &local,
            &self.hub.0.settings,
        ))
    }

    fn module_dir(&self, area: &str, module: &str) -> io::Result<PathBuf> {
        if module.chars().count() > 64 || !package::valid_part(module) {
            return Err(invalid(text!("projects.moduleInvalid", module = module)));
        }
        if area == "portable" && module.eq_ignore_ascii_case(PROJECT_FILE) {
            return Err(invalid(text!(
                "projects.moduleReserved",
                file = PROJECT_FILE
            )));
        }
        if let Some((_, reason)) = self.blocked.iter().find(|(name, _)| name == module) {
            return Err(invalid(reason.clone()));
        }
        check_real(&self.dir)?;
        let mut path = self.dir.join(area);
        ensure_dir(&path)?;
        path.push(module);
        ensure_dir(&path)?;
        Ok(path)
    }
}

#[cfg(test)]
impl Projects {
    pub fn create_for_test(&self, name: &str) -> ProjectContext {
        let known = self.snapshot().unwrap().projects;
        let created = self
            .create(name.into(), String::new())
            .unwrap()
            .projects
            .into_iter()
            .find(|p| known.iter().all(|k| k.id != p.id))
            .unwrap();
        self.context(&created.id).unwrap()
    }
}

#[cfg(test)]
impl ProjectContext {
    pub fn dir_for_test(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::fs::File;
    use tempfile::tempdir;
    use zip::ZipArchive;

    fn added(hub: &Projects, known: &[&str]) -> ProjectContext {
        let snapshot = hub.snapshot().unwrap();
        let project = snapshot
            .projects
            .iter()
            .find(|p| !known.contains(&p.id.as_str()))
            .unwrap();
        hub.context(&project.id).unwrap()
    }

    #[test]
    fn module_directories_stay_inside_their_project_area() {
        let data = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let project = hub.create_for_test("A");
        let root = hub.dir(project.id()).unwrap();
        assert_eq!(
            project.portable_dir("视觉").unwrap(),
            root.join("portable/视觉")
        );
        assert_eq!(
            project.local_dir("vision-cache").unwrap(),
            root.join("local/vision-cache")
        );
        assert!(root.join("portable/视觉").is_dir());
        assert!(root.join("local/vision-cache").is_dir());
        let too_long = "x".repeat(65);
        for module in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "../outside",
            "C:",
            "con",
            "尾随空格 ",
            "尾随点.",
            "换\n行",
            too_long.as_str(),
        ] {
            assert!(project.portable_dir(module).is_err(), "{module:?}");
            assert!(project.local_dir(module).is_err(), "{module:?}");
        }
        assert_eq!(fs::read_dir(root.join("portable")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(root.join("local")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&hub.0.root).unwrap().count(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn junction_in_place_of_module_directory_is_rejected() {
        let data = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let project = hub.create_for_test("A");
        let root = hub.dir(project.id()).unwrap();
        fs::create_dir(root.join("local")).unwrap();
        for area in ["portable", "local"] {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(root.join(area).join("linked"))
                .arg(outside.path())
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        assert!(project.portable_dir("linked").is_err());
        assert!(project.local_dir("linked").is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn portable_data_travels_with_copy_and_package_while_local_data_stays() {
        let data = tempdir().unwrap();
        let backup = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let original = hub.create_for_test("原项目");
        fs::write(
            original.portable_dir("notes").unwrap().join("note.txt"),
            "随项目迁移",
        )
        .unwrap();
        fs::write(
            original.local_dir("notes").unwrap().join("cache.bin"),
            "仅限本机",
        )
        .unwrap();

        hub.copy(original.id(), "副本".into()).unwrap();
        let copied = added(&hub, &[original.id()]);
        let pack = backup.path().join("project.lyproj");
        hub.export(original.id(), &pack).unwrap();
        hub.import(&pack).unwrap();
        let imported = added(&hub, &[original.id(), copied.id()]);

        let archive = ZipArchive::new(File::open(&pack).unwrap()).unwrap();
        let mut packed: Vec<_> = archive.file_names().map(Result::unwrap).collect();
        packed.sort();
        assert_eq!(packed, ["manifest.json", "portable/notes/note.txt"]);

        for project in [&copied, &imported] {
            let root = hub.dir(project.id()).unwrap();
            assert!(!root.join("local").exists());
            assert_eq!(
                fs::read_to_string(project.portable_dir("notes").unwrap().join("note.txt"))
                    .unwrap(),
                "随项目迁移"
            );
            assert_eq!(
                fs::read_dir(project.local_dir("notes").unwrap())
                    .unwrap()
                    .count(),
                0
            );
        }
        assert_eq!(
            fs::read_to_string(original.local_dir("notes").unwrap().join("cache.bin")).unwrap(),
            "仅限本机"
        );
    }

    #[derive(Serialize, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Report {
        report_title: String,
    }

    impl Default for Report {
        fn default() -> Self {
            Self {
                report_title: "示例报告".into(),
            }
        }
    }

    impl crate::settings::ModuleSettings for Report {
        const NAME: &'static str = "example-report";

        fn validate(&self) -> Result<(), crate::i18n::Text> {
            if self.report_title.is_empty() {
                Err("标题不能为空".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn project_settings_travel_with_copy_and_package_but_backups_stay() {
        let data = tempdir().unwrap();
        let backup = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let original = hub.create_for_test("原项目");
        let root = hub.dir(original.id()).unwrap();
        fs::write(
            root.join("portable").join(PROJECT_FILE),
            r#"{"schema":1,"modules":{"example-report":{"version":1,"data":{"reportTitle":""}}}}"#,
        )
        .unwrap();
        assert_eq!(
            original.settings::<Report>().unwrap().report_title,
            "示例报告"
        );
        original
            .update_settings::<Report>(|s| s.report_title = "随项目走".into())
            .unwrap();
        assert_eq!(fs::read_dir(root.join("local")).unwrap().count(), 1);

        hub.copy(original.id(), "副本".into()).unwrap();
        let copied = added(&hub, &[original.id()]);
        let pack = backup.path().join("project.lyproj");
        hub.export(original.id(), &pack).unwrap();
        hub.import(&pack).unwrap();
        let imported = added(&hub, &[original.id(), copied.id()]);

        let archive = ZipArchive::new(File::open(&pack).unwrap()).unwrap();
        let mut packed: Vec<_> = archive.file_names().map(Result::unwrap).collect();
        packed.sort();
        assert_eq!(packed, ["manifest.json", "portable/settings.json"]);
        for project in [&copied, &imported] {
            assert_eq!(
                project.settings::<Report>().unwrap().report_title,
                "随项目走"
            );
            assert!(!hub.dir(project.id()).unwrap().join("local").exists());
        }
        copied
            .update_settings::<Report>(|s| s.report_title = "副本标题".into())
            .unwrap();
        assert_eq!(
            original.settings::<Report>().unwrap().report_title,
            "随项目走"
        );
    }

    #[test]
    fn context_keeps_its_project_after_switch() {
        let data = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let first = hub.create_for_test("A");
        let second = hub.create_for_test("B");
        fs::write(first.portable_dir("notes").unwrap().join("note.txt"), "A").unwrap();
        assert_eq!(hub.current().unwrap().id, first.id());

        hub.switch(second.id()).unwrap();
        let current = hub.current().unwrap();
        assert_eq!(
            (current.id.as_str(), current.name.as_str()),
            (second.id(), "B")
        );
        fs::write(first.portable_dir("notes").unwrap().join("late.txt"), "A").unwrap();
        let pinned = hub
            .context(first.id())
            .unwrap()
            .portable_dir("notes")
            .unwrap();
        assert_eq!(fs::read_to_string(pinned.join("note.txt")).unwrap(), "A");
        assert!(pinned.join("late.txt").exists());
        assert_eq!(
            fs::read_dir(second.portable_dir("notes").unwrap())
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn deleted_project_drops_local_data_and_refuses_its_context() {
        let data = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let project = hub.create_for_test("A");
        let root = hub.dir(project.id()).unwrap();
        fs::write(project.local_dir("cache").unwrap().join("data"), "x").unwrap();

        hub.delete(project.id()).unwrap();
        assert!(hub.current().is_none());
        assert!(hub.context(project.id()).is_err());
        assert!(hub.context("not-a-project").is_err());
        assert!(project.portable_dir("notes").is_err());
        assert!(project.local_dir("cache").is_err());
        assert!(!root.exists());
        assert_eq!(fs::read_dir(&hub.0.root).unwrap().count(), 2);
    }
}
