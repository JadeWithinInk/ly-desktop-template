use super::super::{Projects, Snapshot};
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::Read;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

fn title_to_name(mut document: Value) -> Result<Value, String> {
    let fields = document.as_object_mut().ok_or("清单应为对象")?;
    let title = fields.remove("title").ok_or("缺少 title")?;
    fields.insert("name".into(), title);
    Ok(document)
}

fn add_description(mut document: Value) -> Result<Value, String> {
    let fields = document.as_object_mut().ok_or("清单应为对象")?;
    fields
        .entry("description")
        .or_insert_with(|| Value::String(String::new()));
    Ok(document)
}

fn refuse(_: Value) -> Result<Value, String> {
    Err("示例拒绝".into())
}

const CHAIN: &[Migration] = &[title_to_name, add_description];
const BROKEN_CHAIN: &[Migration] = &[refuse];

fn rename_note(dirs: &ModuleDirs) -> Result<(), String> {
    let text = fs::read_to_string(dirs.portable().join("a.txt")).map_err(|e| e.to_string())?;
    fs::remove_file(dirs.portable().join("a.txt")).map_err(|e| e.to_string())?;
    fs::write(dirs.portable().join("b.txt"), text.to_uppercase()).map_err(|e| e.to_string())?;
    fs::write(dirs.local().join("migrated"), "v2").map_err(|e| e.to_string())
}

fn half_done(dirs: &ModuleDirs) -> Result<(), String> {
    fs::write(dirs.portable().join("a.txt"), "改了一半").map_err(|e| e.to_string())?;
    fs::write(dirs.local().join("cache"), "改了一半").map_err(|e| e.to_string())?;
    Err("磁盘内容不符合预期".into())
}

fn panics(_: &ModuleDirs) -> Result<(), String> {
    panic!("迁移函数崩溃")
}

struct Notes;
impl ProjectModule for Notes {
    const NAME: &'static str = "notes";
    const MIGRATIONS: &'static [ProjectMigration] = &[rename_note];
}

struct Fragile;
impl ProjectModule for Fragile {
    const NAME: &'static str = "fragile";
    const MIGRATIONS: &'static [ProjectMigration] = &[half_done];
}

struct Crashing;
impl ProjectModule for Crashing {
    const NAME: &'static str = "crashing";
    const MIGRATIONS: &'static [ProjectMigration] = &[panics];
}

struct Plain;
impl ProjectModule for Plain {
    const NAME: &'static str = "plain";
}

fn registry() -> Registry {
    Registry::default()
        .module::<Notes>()
        .module::<Fragile>()
        .module::<Crashing>()
        .module::<Plain>()
}

fn create(hub: &Projects, name: &str) -> String {
    let known = hub.snapshot().unwrap().projects;
    hub.create(name.into(), String::new())
        .unwrap()
        .projects
        .into_iter()
        .find(|p| known.iter().all(|k| k.id != p.id))
        .unwrap()
        .id
}

fn version_file(dir: &Path) -> Value {
    serde_json::from_slice(&fs::read(dir.join(VERSION_FILE)).unwrap()).unwrap()
}

fn backups(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect();
    found.sort();
    found
}

fn problems(snapshot: &Snapshot, id: &str) -> Vec<(String, String)> {
    snapshot
        .problems
        .get(id)
        .into_iter()
        .flatten()
        .map(|p| {
            let kind = serde_json::to_value(p).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_owned();
            (p.module.clone(), kind)
        })
        .collect()
}

#[test]
fn old_project_file_is_migrated_step_by_step_when_opened_and_backed_up() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let first = create(&hub, "A");
    let second = create(&hub, "B");
    let old = json!({ "version": 1, "id": second, "title": "旧格式" }).to_string();
    let dir = hub.dir(&second).unwrap();
    fs::write(dir.join("project.json"), &old).unwrap();
    let current = json!({ "version": 3, "id": first, "name": "A", "description": "" }).to_string();
    fs::write(hub.dir(&first).unwrap().join("project.json"), &current).unwrap();
    drop(hub);

    let hub = Registry::default().chain(CHAIN).open(data.path()).unwrap();
    let listed = hub.snapshot().unwrap();
    let project = listed.projects.iter().find(|p| p.id == second).unwrap();
    assert_eq!(
        (project.name.as_str(), project.description.as_str()),
        ("旧格式", "")
    );
    assert_eq!(fs::read_to_string(dir.join("project.json")).unwrap(), old);
    assert!(backups(&dir, "project.backup-").is_empty());
    assert_eq!(
        fs::read_to_string(hub.dir(&first).unwrap().join("project.json")).unwrap(),
        current
    );

    hub.switch(&second).unwrap();
    let saved: Value =
        serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap();
    assert_eq!(saved["version"], 3);
    assert_eq!(saved["name"], "旧格式");
    let kept = backups(&dir, "project.backup-");
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), old);

    hub.switch(&first).unwrap();
    hub.switch(&second).unwrap();
    assert_eq!(backups(&dir, "project.backup-").len(), 1);
}

#[test]
fn project_restored_at_startup_is_migrated_immediately() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let id = create(&hub, "A");
    let dir = hub.dir(&id).unwrap();
    fs::write(
        dir.join("project.json"),
        json!({ "version": 2, "id": id, "name": "A" }).to_string(),
    )
    .unwrap();
    drop(hub);

    let hub = Registry::default().chain(CHAIN).open(data.path()).unwrap();
    assert_eq!(hub.current().unwrap().id, id);
    let saved: Value =
        serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap();
    assert_eq!(
        (saved["version"].as_u64(), saved["description"].as_str()),
        (Some(3), Some(""))
    );
    assert_eq!(backups(&dir, "project.backup-").len(), 1);
}

#[test]
fn newer_damaged_and_unmigratable_projects_stay_visible_and_untouched() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let newer = create(&hub, "新版本项目");
    let damaged = create(&hub, "损坏项目");
    let failing = create(&hub, "无法迁移");
    let fine = create(&hub, "正常项目");
    let files = [
        (
            &newer,
            json!({ "version": 7, "id": newer, "name": "新版本项目", "extra": true }).to_string(),
        ),
        (&damaged, "{ 不是 JSON".to_owned()),
        (
            &failing,
            json!({ "version": 1, "id": failing, "name": "无法迁移" }).to_string(),
        ),
        (
            &fine,
            json!({ "version": 2, "id": fine, "name": "正常项目", "description": "" }).to_string(),
        ),
    ];
    for (id, content) in &files {
        fs::write(hub.dir(id).unwrap().join("project.json"), content).unwrap();
    }
    fs::write(
        data.path().join("projects/current.json"),
        format!("\"{newer}\""),
    )
    .unwrap();
    drop(hub);

    let hub = Registry::default()
        .chain(BROKEN_CHAIN)
        .open(data.path())
        .unwrap();
    let snapshot = hub.snapshot().unwrap();
    assert_eq!(snapshot.active_id, None);
    assert!(hub.current().is_none());
    let listed: Vec<_> = snapshot.projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(listed, [fine.as_str()]);
    let shown = serde_json::to_value(&snapshot).unwrap()["unavailable"].clone();
    let shown = shown.as_array().unwrap();
    assert_eq!(shown.len(), 3);
    let by_id = |id: &str| shown.iter().find(|u| u["id"] == id).unwrap().clone();
    assert_eq!(by_id(&newer)["kind"], "newer");
    assert_eq!(by_id(&newer)["version"], 7);
    assert_eq!(by_id(&newer)["supported"], 2);
    assert_eq!(by_id(&newer)["name"], "新版本项目");
    assert_eq!(by_id(&damaged)["kind"], "damaged");
    assert_eq!(by_id(&damaged)["name"], Value::Null);
    assert_eq!(by_id(&failing)["kind"], "failed");
    let reason: crate::i18n::Text =
        serde_json::from_value(by_id(&failing)["reason"].clone()).unwrap();
    assert!(reason.to_string().contains("示例拒绝"));

    for (id, _) in &files[..3] {
        assert!(hub.switch(id).is_err());
        assert!(hub.context(id).is_err());
    }
    hub.switch(&fine).unwrap();
    for (id, content) in &files[..3] {
        let dir = hub.dir(id).unwrap();
        assert_eq!(
            &fs::read_to_string(dir.join("project.json")).unwrap(),
            content
        );
        assert!(backups(&dir, "project.backup-").is_empty());
    }
}

#[test]
fn module_data_is_migrated_with_a_backup_and_new_modules_are_stamped() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let first = create(&hub, "A");
    let second = create(&hub, "B");
    let dir = hub.dir(&second).unwrap();
    fs::create_dir_all(dir.join("portable/notes")).unwrap();
    fs::write(dir.join("portable/notes/a.txt"), "note").unwrap();
    fs::create_dir_all(dir.join("local/notes")).unwrap();
    fs::write(dir.join("local/notes/cache"), "本机").unwrap();
    fs::write(dir.join("portable/settings.json"), "{}").unwrap();
    drop(hub);

    let hub = Registry::default()
        .module::<Notes>()
        .module::<Plain>()
        .open(data.path())
        .unwrap();
    let opened_dir = hub.dir(&first).unwrap();
    assert_eq!(
        version_file(&opened_dir.join("portable/plain"))["version"],
        1
    );
    assert_eq!(
        version_file(&opened_dir.join("portable/notes"))["version"],
        2
    );
    assert!(dir.join("portable/notes/a.txt").exists());
    assert!(!dir.join("portable/notes").join(VERSION_FILE).exists());

    let context = hub.context(&second).unwrap();
    let portable = context.portable_dir("notes").unwrap();
    assert_eq!(fs::read_to_string(portable.join("b.txt")).unwrap(), "NOTE");
    assert!(!portable.join("a.txt").exists());
    assert_eq!(version_file(&portable)["version"], 2);
    let local = context.local_dir("notes").unwrap();
    assert_eq!(fs::read_to_string(local.join("migrated")).unwrap(), "v2");
    assert_eq!(fs::read_to_string(local.join("cache")).unwrap(), "本机");
    assert_eq!(
        fs::read_to_string(dir.join("portable/settings.json")).unwrap(),
        "{}"
    );

    let kept = backups(&dir.join("backups"), "notes-v1-");
    assert_eq!(kept.len(), 1);
    assert_eq!(
        fs::read_to_string(kept[0].join("portable/a.txt")).unwrap(),
        "note"
    );
    assert_eq!(
        fs::read_to_string(kept[0].join("local/cache")).unwrap(),
        "本机"
    );
    assert!(backups(&dir, ".migrating-").is_empty());
    assert!(hub.snapshot().unwrap().problems.is_empty());

    drop(context);
    hub.switch(&second).unwrap();
    assert_eq!(backups(&dir.join("backups"), "notes-").len(), 1);
}

#[test]
fn failed_module_migration_rolls_back_and_reports_only_that_module() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let first = create(&hub, "A");
    let second = create(&hub, "B");
    let dir = hub.dir(&second).unwrap();
    for module in ["fragile", "crashing", "notes"] {
        fs::create_dir_all(dir.join("portable").join(module)).unwrap();
        fs::write(dir.join("portable").join(module).join("a.txt"), "原文").unwrap();
    }
    fs::create_dir_all(dir.join("local/fragile")).unwrap();
    fs::write(dir.join("local/fragile/cache"), "原缓存").unwrap();
    drop(hub);

    let hub = registry().open(data.path()).unwrap();
    assert!(hub.snapshot().unwrap().problems.is_empty());
    hub.switch(&second).unwrap();
    let snapshot = hub.snapshot().unwrap();
    assert_eq!(snapshot.active_id.as_deref(), Some(second.as_str()));
    assert_eq!(
        problems(&snapshot, &second),
        [
            ("fragile".into(), "failed".into()),
            ("crashing".into(), "failed".into())
        ]
    );
    assert!(!snapshot.problems.contains_key(&first));
    let reason = &snapshot.problems[&second][0];
    assert!(reason.to_string().contains("磁盘内容不符合预期"));
    assert!(
        snapshot.problems[&second][1]
            .to_string()
            .contains("异常退出")
    );

    for module in ["fragile", "crashing"] {
        assert_eq!(
            fs::read_to_string(dir.join("portable").join(module).join("a.txt")).unwrap(),
            "原文"
        );
        assert!(
            !dir.join("portable")
                .join(module)
                .join(VERSION_FILE)
                .exists()
        );
    }
    assert_eq!(
        fs::read_to_string(dir.join("local/fragile/cache")).unwrap(),
        "原缓存"
    );
    assert!(backups(&dir, ".migrating-").is_empty());
    assert!(backups(&dir.join("backups"), "fragile-").is_empty());

    let context = hub.context(&second).unwrap();
    let refused = context.portable_dir("fragile").unwrap_err().to_string();
    assert!(
        refused.contains("fragile") && refused.contains("迁移失败"),
        "{refused}"
    );
    assert!(context.local_dir("crashing").is_err());
    assert_eq!(
        fs::read_to_string(context.portable_dir("notes").unwrap().join("b.txt")).unwrap(),
        "原文"
    );

    hub.delete(&second).unwrap();
    assert!(hub.snapshot().unwrap().problems.is_empty());
}

#[test]
fn newer_or_unreadable_module_data_is_locked_and_untouched() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let id = create(&hub, "A");
    let dir = hub.dir(&id).unwrap();
    fs::create_dir_all(dir.join("portable/notes")).unwrap();
    fs::write(
        dir.join("portable/notes").join(VERSION_FILE),
        r#"{"version":9}"#,
    )
    .unwrap();
    fs::write(dir.join("portable/notes/future.bin"), "新格式").unwrap();
    fs::create_dir_all(dir.join("portable/plain")).unwrap();
    fs::write(dir.join("portable/plain").join(VERSION_FILE), "坏").unwrap();
    drop(hub);

    let hub = registry().open(data.path()).unwrap();
    let snapshot = hub.snapshot().unwrap();
    assert_eq!(
        problems(&snapshot, &id),
        [
            ("notes".into(), "newer".into()),
            ("plain".into(), "damaged".into())
        ]
    );
    let shown = serde_json::to_value(&snapshot).unwrap()["problems"][&id][0].clone();
    assert_eq!(
        shown,
        json!({ "module": "notes", "kind": "newer", "version": 9, "supported": 2 })
    );
    let context = hub.context(&id).unwrap();
    assert!(
        context
            .portable_dir("notes")
            .unwrap_err()
            .to_string()
            .contains("更高版本")
    );
    assert!(context.local_dir("notes").is_err());
    assert!(context.portable_dir("plain").is_err());
    assert!(context.portable_dir("fragile").is_ok());
    assert_eq!(
        fs::read_to_string(dir.join("portable/notes").join(VERSION_FILE)).unwrap(),
        r#"{"version":9}"#
    );
    assert_eq!(
        fs::read_to_string(dir.join("portable/plain").join(VERSION_FILE)).unwrap(),
        "坏"
    );
    assert!(!dir.join("local/notes").exists());
    assert!(!dir.join("backups").exists());
}

#[test]
fn copies_are_migrated_while_the_unopened_source_is_left_alone() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    create(&hub, "A");
    let source = create(&hub, "B");
    let dir = hub.dir(&source).unwrap();
    fs::create_dir_all(dir.join("portable/notes")).unwrap();
    fs::write(dir.join("portable/notes/a.txt"), "x").unwrap();
    drop(hub);

    let hub = registry().open(data.path()).unwrap();
    let before: Vec<_> = hub
        .snapshot()
        .unwrap()
        .projects
        .into_iter()
        .map(|p| p.id)
        .collect();
    let snapshot = hub.copy(&source, "B 副本".into()).unwrap();
    let copy = snapshot
        .projects
        .iter()
        .find(|p| !before.contains(&p.id))
        .unwrap();
    let copied = hub.dir(&copy.id).unwrap();
    assert_eq!(
        fs::read_to_string(copied.join("portable/notes/b.txt")).unwrap(),
        "X"
    );
    assert_eq!(version_file(&copied.join("portable/notes"))["version"], 2);
    assert!(dir.join("portable/notes/a.txt").exists());
    assert!(!dir.join("portable/plain").exists());
}

fn rewrite_package(pack: &Path, target: &Path, edit: impl Fn(&str, Vec<u8>) -> Vec<u8>) {
    let mut archive = ZipArchive::new(File::open(pack).unwrap()).unwrap();
    let mut writer = ZipWriter::new(File::create(target).unwrap());
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        writer
            .start_file(&name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&edit(&name, bytes)).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn packages_carry_module_versions_and_old_packages_are_migrated_on_import() {
    let data = tempdir().unwrap();
    let out = tempdir().unwrap();
    let old = Projects::open(data.path()).unwrap();
    let legacy = create(&old, "旧应用的项目");
    let dir = old.dir(&legacy).unwrap();
    fs::create_dir_all(dir.join("portable/notes")).unwrap();
    fs::write(dir.join("portable/notes/a.txt"), "old").unwrap();
    let legacy_pack = out.path().join("legacy.lyproj");
    old.export(&legacy, &legacy_pack).unwrap();
    drop(old);

    let hub = registry().open(data.path()).unwrap();
    let imported = hub.import_project(&legacy_pack).unwrap().1;
    let imported_dir = hub.dir(&imported.id).unwrap();
    assert_eq!(
        fs::read_to_string(imported_dir.join("portable/notes/b.txt")).unwrap(),
        "OLD"
    );
    assert_eq!(
        version_file(&imported_dir.join("portable/notes"))["version"],
        2
    );
    assert!(!hub.snapshot().unwrap().problems.contains_key(&imported.id));

    let current_pack = out.path().join("current.lyproj");
    hub.export(&imported.id, &current_pack).unwrap();
    let archive = ZipArchive::new(File::open(&current_pack).unwrap()).unwrap();
    let names: Vec<_> = archive.file_names().map(Result::unwrap).collect();
    assert!(names.iter().any(|n| n == "portable/notes/.version.json"));
    let again = hub.import_project(&current_pack).unwrap().1;
    let again_dir = hub.dir(&again.id).unwrap();
    assert_eq!(
        fs::read_to_string(again_dir.join("portable/notes/b.txt")).unwrap(),
        "OLD"
    );
    assert!(!again_dir.join("backups").exists());
}

#[test]
fn packages_from_newer_applications_are_refused_without_installing() {
    let data = tempdir().unwrap();
    let out = tempdir().unwrap();
    let hub = registry().open(data.path()).unwrap();
    let id = create(&hub, "A");
    let pack = out.path().join("a.lyproj");
    hub.export(&id, &pack).unwrap();
    let entries = || fs::read_dir(data.path().join("projects")).unwrap().count();
    let before = (hub.snapshot().unwrap().projects.len(), entries());

    let newer_format = out.path().join("format.lyproj");
    rewrite_package(&pack, &newer_format, |name, bytes| {
        if name == "manifest.json" {
            let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
            manifest["version"] = json!(5);
            manifest["future"] = json!(true);
            serde_json::to_vec(&manifest).unwrap()
        } else {
            bytes
        }
    });
    let refused = hub.import(&newer_format).unwrap_err().to_string();
    assert!(
        refused.contains("更高版本") && refused.contains('5'),
        "{refused}"
    );

    let newer_module = out.path().join("module.lyproj");
    let future = br#"{"version":4}"#.to_vec();
    rewrite_package(&pack, &newer_module, |name, bytes| match name {
        "portable/notes/.version.json" => future.clone(),
        "manifest.json" => {
            let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
            let entry = &mut manifest["files"]["portable/notes/.version.json"];
            entry["bytes"] = json!(future.len());
            entry["sha256"] = json!(
                Sha256::digest(&future)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
            serde_json::to_vec(&manifest).unwrap()
        }
        _ => bytes,
    });
    let refused = hub.import(&newer_module).unwrap_err().to_string();
    assert!(
        refused.contains("模块 notes") && refused.contains("更高版本"),
        "{refused}"
    );

    assert_eq!((hub.snapshot().unwrap().projects.len(), entries()), before);
}

#[test]
fn module_names_must_be_valid_and_unique() {
    struct Upper;
    impl ProjectModule for Upper {
        const NAME: &'static str = "Notes";
    }
    let data = tempdir().unwrap();
    assert!(
        Registry::default()
            .module::<Upper>()
            .open(data.path())
            .is_err()
    );
    assert!(
        Registry::default()
            .module::<Notes>()
            .module::<Notes>()
            .open(data.path())
            .is_err()
    );
}

fn journal(dir: &Path, moves: &[(&str, &str, &str, bool)]) {
    let moves: Vec<_> = moves
        .iter()
        .map(|(live, staged, kept, existed)| {
            json!({ "live": live, "staged": staged, "kept": kept, "existed": existed })
        })
        .collect();
    fs::write(dir.join(JOURNAL), json!({ "moves": moves }).to_string()).unwrap();
}

#[test]
fn interrupted_swap_is_completed_from_the_journal_at_startup() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let id = create(&hub, "A");
    let dir = hub.dir(&id).unwrap();
    drop(hub);
    fs::create_dir_all(dir.join("backups/notes-v1-x/portable")).unwrap();
    fs::write(dir.join("backups/notes-v1-x/portable/a.txt"), "note").unwrap();
    fs::create_dir_all(dir.join(".migrating-y/portable")).unwrap();
    fs::write(dir.join(".migrating-y/portable/b.txt"), "NOTE").unwrap();
    write_version(&dir.join(".migrating-y/portable"), 2).unwrap();
    fs::create_dir_all(dir.join(".migrating-y/local")).unwrap();
    fs::write(dir.join(".migrating-y/local/migrated"), "v2").unwrap();
    fs::create_dir_all(dir.join("local/notes")).unwrap();
    fs::write(dir.join("local/notes/cache"), "本机").unwrap();
    journal(
        &dir,
        &[
            (
                "portable/notes",
                ".migrating-y/portable",
                "backups/notes-v1-x/portable",
                true,
            ),
            (
                "local/notes",
                ".migrating-y/local",
                "backups/notes-v1-x/local",
                true,
            ),
        ],
    );

    let hub = Registry::default()
        .module::<Notes>()
        .open(data.path())
        .unwrap();
    assert!(!dir.join(JOURNAL).exists());
    assert_eq!(
        fs::read_to_string(dir.join("portable/notes/b.txt")).unwrap(),
        "NOTE"
    );
    assert_eq!(
        fs::read_to_string(dir.join("backups/notes-v1-x/local/cache")).unwrap(),
        "本机"
    );
    let context = hub.context(&id).unwrap();
    assert_eq!(
        version_file(&context.portable_dir("notes").unwrap())["version"],
        2
    );
    assert!(
        context
            .local_dir("notes")
            .unwrap()
            .join("migrated")
            .exists()
    );
    assert!(backups(&dir, ".migrating-").is_empty());
    assert_eq!(backups(&dir.join("backups"), "notes-").len(), 1);
    assert!(hub.snapshot().unwrap().problems.is_empty());
}

#[test]
fn lost_staging_restores_the_original_and_migrates_again() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let id = create(&hub, "A");
    let dir = hub.dir(&id).unwrap();
    drop(hub);
    fs::create_dir_all(dir.join("backups/notes-v1-x/portable")).unwrap();
    fs::write(dir.join("backups/notes-v1-x/portable/a.txt"), "note").unwrap();
    journal(
        &dir,
        &[(
            "portable/notes",
            ".migrating-y/portable",
            "backups/notes-v1-x/portable",
            true,
        )],
    );

    let hub = Registry::default()
        .module::<Notes>()
        .open(data.path())
        .unwrap();
    let context = hub.context(&id).unwrap();
    let portable = context.portable_dir("notes").unwrap();
    assert_eq!(fs::read_to_string(portable.join("b.txt")).unwrap(), "NOTE");
    assert_eq!(version_file(&portable)["version"], 2);
    assert!(!dir.join(JOURNAL).exists());
    let kept: Vec<_> = backups(&dir.join("backups"), "notes-v1-")
        .into_iter()
        .filter(|b| b.join("portable/a.txt").exists())
        .collect();
    assert_eq!(kept.len(), 1);
}

#[test]
fn unrecoverable_swap_blocks_the_modules_and_keeps_the_journal() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let id = create(&hub, "A");
    let dir = hub.dir(&id).unwrap();
    drop(hub);
    journal(
        &dir,
        &[(
            "portable/notes",
            ".migrating-y/portable",
            "backups/notes-v1-x/portable",
            true,
        )],
    );

    let hub = Registry::default()
        .module::<Notes>()
        .open(data.path())
        .unwrap();
    hub.switch(&id).unwrap();
    assert_eq!(
        problems(&hub.snapshot().unwrap(), &id),
        [("notes".to_owned(), "failed".to_owned())]
    );
    assert!(hub.context(&id).unwrap().portable_dir("notes").is_err());
    assert!(dir.join(JOURNAL).exists());
}

#[test]
fn journal_paths_outside_the_project_are_rejected() {
    let data = tempdir().unwrap();
    let dir = data.path().join("p");
    fs::create_dir_all(&dir).unwrap();
    for bad in ["../x", "a/../b", "C:/x", "", "a//b"] {
        journal(&dir, &[(bad, "s", "k", true)]);
        assert!(recover(&dir).is_err(), "{bad}");
    }
}

#[test]
fn unavailable_projects_can_be_deleted() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let id = create(&hub, "A");
    let dir = hub.dir(&id).unwrap();
    drop(hub);
    let mut document: Value =
        serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap();
    document["version"] = json!(99);
    fs::write(dir.join("project.json"), document.to_string()).unwrap();

    let hub = Projects::open(data.path()).unwrap();
    assert_eq!(hub.snapshot().unwrap().unavailable.len(), 1);
    let snapshot = hub.delete(&id).unwrap();
    assert!(snapshot.unavailable.is_empty());
    assert!(!dir.exists());
    assert!(hub.delete(&id).is_err());
}
