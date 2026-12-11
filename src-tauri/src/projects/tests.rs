use super::*;
use std::future::Future;
use std::io::Read;
use std::pin::pin;
use std::sync::mpsc::{self, Receiver};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use tauri::{Listener, Manager};
use tempfile::tempdir;
use tokio::sync::broadcast::error::RecvError;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[test]
fn failed_switch_preserves_previous_project_after_restart() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let first = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let second = hub
        .create("B".into(), "".into())
        .unwrap()
        .projects
        .into_iter()
        .find(|p| p.id != first)
        .unwrap()
        .id;
    fs::remove_file(hub.dir(&second).unwrap().join("project.json")).unwrap();
    assert!(hub.switch(&second).is_err());
    let reopened = Projects::open(data.path()).unwrap().snapshot().unwrap();
    assert_eq!(reopened.active_id.as_deref(), Some(first.as_str()));
}

#[test]
fn importing_same_package_twice_creates_independent_portable_projects() {
    let data = tempdir().unwrap();
    let backup = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let original = hub
        .create("视觉调试".into(), "样板".into())
        .unwrap()
        .active_id
        .unwrap();
    let source = hub.dir(&original).unwrap();
    fs::create_dir(source.join("portable/业务")).unwrap();
    fs::write(source.join("portable/业务/config.json"), b"original").unwrap();
    fs::write(source.join("machine-private"), b"local setting").unwrap();
    let pack = backup.path().join("project.lyproj");
    hub.export(&original, &pack).unwrap();
    hub.import(&pack).unwrap();
    let final_state = hub.import(&pack).unwrap();
    let imports: Vec<_> = final_state
        .projects
        .iter()
        .filter(|p| p.id != original)
        .collect();
    assert_eq!(imports.len(), 2);
    assert_ne!(imports[0].id, imports[1].id);
    let path_a = hub.dir(&imports[0].id).unwrap();
    let path_b = hub.dir(&imports[1].id).unwrap();
    fs::write(path_a.join("portable/业务/config.json"), b"modified").unwrap();
    assert_eq!(
        fs::read(path_b.join("portable/业务/config.json")).unwrap(),
        b"original"
    );
    assert!(!path_a.join("machine-private").exists());
    assert!(!path_b.join("machine-private").exists());
    assert_eq!(final_state.active_id.as_deref(), Some(original.as_str()));
}

#[test]
fn invalid_package_leaves_existing_project_and_catalog_intact() {
    let data = tempdir().unwrap();
    let backup = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let original = hub
        .create("已有项目".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let path = hub.dir(&original).unwrap().join("portable/data.txt");
    fs::write(&path, b"original").unwrap();
    let pack = backup.path().join("original.lyproj");
    hub.export(&original, &pack).unwrap();
    let mut raw = String::new();
    ZipArchive::new(File::open(pack).unwrap())
        .unwrap()
        .by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut raw)
        .unwrap();
    for (case, rel) in [
        ("checksum", "portable/data.txt"),
        ("path", "../outside.txt"),
    ] {
        let bad = backup.path().join(case);
        let mut w = ZipWriter::new(File::create(&bad).unwrap());
        w.start_file(rel, SimpleFileOptions::default()).unwrap();
        w.write_all(b"modified").unwrap();
        w.start_file("manifest.json", SimpleFileOptions::default())
            .unwrap();
        w.write_all(raw.replace("portable/data.txt", rel).as_bytes())
            .unwrap();
        w.finish().unwrap();
        assert!(hub.import(&bad).is_err());
        assert_eq!(hub.snapshot().unwrap().projects.len(), 1);
        assert_eq!(
            hub.snapshot().unwrap().active_id.as_deref(),
            Some(original.as_str())
        );
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(&hub.0.root).unwrap().count(), 3);
    }
}

fn poll(changes: &mut ProjectChanges) -> Option<Result<CurrentProjectChange, RecvError>> {
    match pin!(changes.recv()).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(received) => Some(received),
        Poll::Pending => None,
    }
}

fn pending(changes: &mut ProjectChanges) -> Vec<(Option<String>, Option<String>)> {
    let mut seen = Vec::new();
    while let Some(received) = poll(changes) {
        let change = received.unwrap();
        seen.push((
            change.previous.map(|p| p.name),
            change.current.map(|p| p.name),
        ));
    }
    seen
}

fn change(previous: Option<&str>, current: Option<&str>) -> Vec<(Option<String>, Option<String>)> {
    vec![(previous.map(Into::into), current.map(Into::into))]
}

fn id_of(snapshot: &Snapshot, name: &str) -> String {
    let project = snapshot.projects.iter().find(|p| p.name == name);
    project.unwrap().id.clone()
}

#[test]
fn each_current_project_change_notifies_exactly_once() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let mut changes = hub.subscribe();
    assert!(pending(&mut changes).is_empty());

    let created = hub.create("A".into(), "".into()).unwrap();
    assert_eq!(pending(&mut changes), change(None, Some("A")));
    let a = id_of(&created, "A");

    let second = hub.create("B".into(), "".into()).unwrap();
    let copied = hub.copy(&a, "C".into()).unwrap();
    assert!(pending(&mut changes).is_empty());
    assert!(created.revision < second.revision && second.revision < copied.revision);
    let (b, c) = (id_of(&copied, "B"), id_of(&copied, "C"));

    hub.switch(&b).unwrap();
    assert_eq!(pending(&mut changes), change(Some("A"), Some("B")));
    hub.switch(&b).unwrap();
    hub.delete(&a).unwrap();
    assert!(pending(&mut changes).is_empty());

    hub.delete(&b).unwrap();
    assert_eq!(pending(&mut changes), change(Some("B"), None));
    assert_eq!(hub.current(), None);

    hub.create("D".into(), "".into()).unwrap();
    assert!(pending(&mut changes).is_empty());
    hub.switch(&c).unwrap();
    assert_eq!(pending(&mut changes), change(None, Some("C")));
    assert_eq!(hub.current().unwrap().id, c);
}

#[test]
fn renaming_current_project_notifies_with_unchanged_id() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let a = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let other = hub.create("B".into(), "".into()).unwrap();
    let b = id_of(&other, "B");
    let mut changes = hub.subscribe();
    assert_eq!(pending(&mut changes), change(None, Some("A")));

    hub.rename(&b, "B2".into(), "".into()).unwrap();
    hub.rename(&a, "A".into(), "只改描述".into()).unwrap();
    assert!(pending(&mut changes).is_empty());

    hub.rename(&a, "A2".into(), "".into()).unwrap();
    let renamed = poll(&mut changes).unwrap().unwrap();
    assert_eq!(
        renamed.previous.unwrap(),
        ProjectIdentity {
            id: a.clone(),
            name: "A".into()
        }
    );
    assert_eq!(renamed.current, hub.current());
    assert_eq!(
        hub.current().unwrap(),
        ProjectIdentity {
            id: a,
            name: "A2".into()
        }
    );
    assert!(poll(&mut changes).is_none());
}

#[test]
fn restored_project_is_announced_once_to_each_subscriber() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    hub.create("A".into(), "".into()).unwrap();
    let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
    hub.switch(&b).unwrap();
    drop(hub);

    let reopened = Projects::open(data.path()).unwrap();
    assert_eq!(reopened.current().unwrap().id, b);
    let mut early = reopened.subscribe();
    let mut late = reopened.subscribe();
    assert_eq!(pending(&mut early), change(None, Some("B")));
    assert_eq!(pending(&mut late), change(None, Some("B")));

    fs::remove_dir_all(reopened.dir(&b).unwrap()).unwrap();
    drop(reopened);
    let unselected = Projects::open(data.path()).unwrap();
    assert_eq!(unselected.current(), None);
    assert!(pending(&mut unselected.subscribe()).is_empty());
}

#[test]
fn failed_switch_keeps_current_project_without_notification() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let a = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
    let mut changes = hub.subscribe();
    assert_eq!(pending(&mut changes), change(None, Some("A")));
    let before = hub.snapshot().unwrap().revision;

    fs::remove_file(hub.dir(&b).unwrap().join("project.json")).unwrap();
    assert!(hub.switch(&b).is_err());
    assert!(hub.switch("missing").is_err());
    assert!(pending(&mut changes).is_empty());
    assert_eq!(hub.current().unwrap().id, a);
    assert_eq!(hub.snapshot().unwrap().revision, before);
}

#[test]
fn failing_or_stalled_subscribers_do_not_affect_switching() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let mut doomed = hub.subscribe();
    let listener = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let received = runtime.block_on(doomed.recv());
        std::panic::resume_unwind(Box::new(received));
    });
    drop(hub.subscribe());
    let mut stalled = hub.subscribe();
    let mut healthy = hub.subscribe();

    let a = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    assert!(listener.join().is_err());
    let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
    assert_eq!(pending(&mut healthy), change(None, Some("A")));

    let rounds = events::BACKLOG + 4;
    for round in 0..rounds {
        let target = if round % 2 == 0 { &b } else { &a };
        let switched = hub.switch(target).unwrap();
        assert_eq!(switched.active_id.as_ref(), Some(target));
        assert_eq!(pending(&mut healthy).len(), 1);
    }
    assert_eq!(hub.current().unwrap().id, a);
    assert!(matches!(
        poll(&mut stalled),
        Some(Err(RecvError::Lagged(_)))
    ));
    assert_eq!(pending(&mut stalled).len(), events::BACKLOG);
}

fn listen(app: &tauri::App<tauri::test::MockRuntime>, event: &str) -> Receiver<String> {
    let (sender, received) = mpsc::channel();
    app.listen(event, move |event| {
        let _ = sender.send(event.payload().to_owned());
    });
    received
}

fn next_json(received: &Receiver<String>) -> serde_json::Value {
    let payload = received.recv_timeout(Duration::from_secs(5)).unwrap();
    serde_json::from_str(&payload).unwrap()
}

#[test]
fn interface_receives_latest_snapshot_for_every_change() {
    let data = tempdir().unwrap();
    let backup = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let app = tauri::test::mock_app();
    let received = listen(&app, PROJECTS_CHANGED);
    forward_changes(app.handle(), &hub);

    let created = hub.create("A".into(), "".into()).unwrap();
    let payload = next_json(&received);
    let a = created.active_id.clone().unwrap();
    assert_eq!(payload["activeId"], a);
    assert_eq!(payload["revision"], created.revision);
    assert_eq!(payload["projects"][0]["name"], "A");
    assert!(payload["openedAt"][&a].as_u64().unwrap() > 0);

    let second = hub.create("B".into(), "".into()).unwrap();
    let payload = next_json(&received);
    assert_eq!(payload["revision"], second.revision);
    assert_eq!(payload["activeId"], a);
    assert_eq!(payload["projects"].as_array().unwrap().len(), 2);

    let pack = backup.path().join("a.lyproj");
    hub.export(&a, &pack).unwrap();
    let imported = hub.import(&pack).unwrap();
    let payload = next_json(&received);
    assert_eq!(payload["revision"], imported.revision);
    assert!(imported.revision > second.revision);
    assert_eq!(payload["activeId"], a);
    assert_eq!(payload["projects"].as_array().unwrap().len(), 3);

    hub.rename(&id_of(&imported, "B"), "B2".into(), "".into())
        .unwrap();
    assert_eq!(next_json(&received)["projects"][2]["name"], "B2");
    assert!(received.recv_timeout(Duration::from_millis(200)).is_err());
}

fn package_type() -> PackageType {
    PackageType {
        extension: "lyproj".into(),
        description: "测试项目包".into(),
    }
}

#[test]
fn package_type_comes_from_the_bundle_file_association() {
    let raw = include_str!("../../tauri.conf.json");
    let config: tauri::Config = serde_json::from_str(raw).unwrap();
    let kind = PackageType::from_config(&config).unwrap();
    let json: serde_json::Value = serde_json::from_str(raw).unwrap();
    let association = &json["bundle"]["fileAssociations"][0];
    assert_eq!(kind.extension, association["ext"][0].as_str().unwrap());
    assert_eq!(
        kind.description.to_string(),
        format!("{} 项目包", json["productName"].as_str().unwrap())
    );
    assert_eq!(
        kind.file_name("project-1"),
        format!("project-1.{}", kind.extension)
    );

    let mut bare: serde_json::Value = json.clone();
    bare["bundle"]
        .as_object_mut()
        .unwrap()
        .remove("fileAssociations");
    let bare: tauri::Config = serde_json::from_value(bare).unwrap();
    assert!(PackageType::from_config(&bare).is_err());
}

#[test]
fn launch_arguments_accept_only_existing_package_files() {
    let cwd = tempdir().unwrap();
    let elsewhere = tempdir().unwrap();
    fs::write(cwd.path().join("相对 路径.lyproj"), b"").unwrap();
    fs::write(elsewhere.path().join("UPPER.LYPROJ"), b"").unwrap();
    fs::write(cwd.path().join("note.txt"), b"").unwrap();
    fs::write(cwd.path().join("note.lyproj.txt"), b"").unwrap();
    fs::create_dir(cwd.path().join("folder.lyproj")).unwrap();
    let absolute = elsewhere.path().join("UPPER.LYPROJ");
    let args: Vec<String> = [
        "相对 路径.lyproj",
        absolute.to_str().unwrap(),
        "--flag",
        "",
        "note.txt",
        "note.lyproj.txt",
        "folder.lyproj",
        "missing.lyproj",
        "C:相对 路径.lyproj",
        ".\\相对 路径.lyproj",
        "相对 路径.lyproj",
    ]
    .map(String::from)
    .to_vec();
    let kind = package_type();
    assert_eq!(
        kind.select(&args, cwd.path()),
        [cwd.path().join("相对 路径.lyproj"), absolute.clone()]
    );
    assert_eq!(
        kind.select(&args, Path::new("")),
        [absolute],
        "工作目录未知时只接受绝对路径"
    );

    let many: Vec<String> = (0..launch::MAX_PER_LAUNCH + 3)
        .map(|i| {
            let name = format!("{i}.lyproj");
            fs::write(cwd.path().join(&name), b"").unwrap();
            name
        })
        .collect();
    let selected = kind.select(&many, cwd.path());
    assert_eq!(selected.len(), launch::MAX_PER_LAUNCH);
    assert_eq!(selected[0], cwd.path().join("0.lyproj"));
}

#[test]
fn launch_packages_import_as_new_projects_and_report_each_file() {
    let data = tempdir().unwrap();
    let cwd = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let a = hub
        .create("现有项目".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let original = hub.dir(&a).unwrap().join("portable/data.txt");
    fs::write(&original, b"original").unwrap();
    hub.export(&a, &cwd.path().join("good.lyproj")).unwrap();
    fs::write(cwd.path().join("bad.lyproj"), b"not a zip").unwrap();
    let before = hub.snapshot().unwrap();

    let app = tauri::test::mock_app();
    app.manage(hub.clone());
    app.manage(Packages::new(package_type()));
    let arrived = listen(&app, PROJECTS_IMPORTED);
    let args = ["good.lyproj", "--ignored", "bad.lyproj"].map(String::from);
    receive_packages(app.handle(), &args, cwd.path());
    arrived.recv_timeout(Duration::from_secs(5)).unwrap();

    let packages = app.state::<Packages>();
    let results = serde_json::to_value(packages.take()).unwrap();
    assert!(packages.take().is_empty());
    assert_eq!(results[0]["status"], "imported");
    assert_eq!(results[0]["file"], "good.lyproj");
    assert_eq!(results[0]["project"]["name"], "现有项目");
    assert_eq!(results[1]["status"], "failed");
    assert_eq!(results[1]["file"], "bad.lyproj");
    assert!(!results[1]["error"].as_str().unwrap().is_empty());
    assert_eq!(results.as_array().unwrap().len(), 2);

    let after = hub.snapshot().unwrap();
    let new_id = results[0]["project"]["id"].as_str().unwrap();
    assert_ne!(new_id, a);
    assert_eq!(after.projects.len(), 2);
    assert_eq!(after.active_id.as_deref(), Some(a.as_str()));
    assert_eq!(after.revision, before.revision + 1);
    assert!(!after.opened_at.contains_key(new_id));
    assert_eq!(fs::read(&original).unwrap(), b"original");
    assert_eq!(
        fs::read(hub.dir(new_id).unwrap().join("portable/data.txt")).unwrap(),
        b"original"
    );

    receive_packages(app.handle(), &["note.txt".into()], cwd.path());
    assert!(arrived.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn launch_package_into_empty_list_opens_it_like_other_imports() {
    let data = tempdir().unwrap();
    let source = tempdir().unwrap();
    let cwd = tempdir().unwrap();
    let origin = Projects::open(source.path()).unwrap();
    let id = origin
        .create("来源".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    origin.export(&id, &cwd.path().join("only.lyproj")).unwrap();

    let hub = Projects::open(data.path()).unwrap();
    let app = tauri::test::mock_app();
    app.manage(hub.clone());
    app.manage(Packages::new(package_type()));
    let arrived = listen(&app, PROJECTS_IMPORTED);
    let path = cwd.path().join("only.lyproj");
    receive_packages(app.handle(), &[path.display().to_string()], Path::new(""));
    arrived.recv_timeout(Duration::from_secs(5)).unwrap();
    let imported = hub.snapshot().unwrap();
    let new_id = imported.active_id.clone().unwrap();
    assert_eq!(hub.current().unwrap().name, "来源");
    assert!(imported.opened_at.contains_key(&new_id));
}

fn recent_file(data: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(data.join("projects/recent.json")).unwrap()).unwrap()
}

#[test]
fn opening_a_project_records_the_time_until_it_is_deleted() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let created = hub.create("A".into(), "".into()).unwrap();
    let a = created.active_id.clone().unwrap();
    let first = created.opened_at[&a];
    let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
    assert!(!hub.snapshot().unwrap().opened_at.contains_key(&b));

    std::thread::sleep(Duration::from_millis(5));
    let switched = hub.switch(&b).unwrap();
    assert!(switched.opened_at[&b] > first);
    assert_eq!(switched.opened_at[&a], first);
    assert_eq!(recent_file(data.path())["version"], 1);
    assert_eq!(recent_file(data.path())["openedAt"][&a], first);
    drop(hub);

    let reopened = Projects::open(data.path()).unwrap();
    let restored = reopened.snapshot().unwrap();
    assert_eq!(restored.opened_at[&a], first);
    assert!(restored.opened_at[&b] >= switched.opened_at[&b]);

    reopened.delete(&a).unwrap();
    assert!(!reopened.snapshot().unwrap().opened_at.contains_key(&a));
    assert!(recent_file(data.path())["openedAt"].get(&a).is_none());
    reopened.delete(&b).unwrap();
    assert_eq!(recent_file(data.path())["openedAt"], serde_json::json!({}));
}

#[test]
fn copies_and_imports_start_without_opening_records() {
    let data = tempdir().unwrap();
    let backup = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let a = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let copied = hub.copy(&a, "副本".into()).unwrap();
    let pack = backup.path().join("a.lyproj");
    hub.export(&a, &pack).unwrap();
    let imported = hub.import(&pack).unwrap();
    assert_eq!(imported.projects.len(), 3);
    assert_eq!(imported.opened_at.keys().collect::<Vec<_>>(), [&a]);
    assert_eq!(copied.opened_at.len(), 1);

    let mut archive = ZipArchive::new(File::open(&pack).unwrap()).unwrap();
    let names: Vec<String> = archive.file_names().map(|n| n.unwrap().into()).collect();
    assert_eq!(names, ["manifest.json"]);
    let mut manifest = String::new();
    archive
        .by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(!manifest.contains(&a));
    assert!(!manifest.to_lowercase().contains("opened"));
}

#[test]
fn unreadable_opening_records_fall_back_to_none_without_blocking_startup() {
    for damaged in [&b"{not json"[..], br#"{"version":99,"openedAt":{}}"#] {
        let data = tempdir().unwrap();
        let hub = Projects::open(data.path()).unwrap();
        let a = hub
            .create("A".into(), "".into())
            .unwrap()
            .active_id
            .unwrap();
        let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
        drop(hub);
        let root = data.path().join("projects");
        fs::write(root.join("recent.json"), damaged).unwrap();

        let reopened = Projects::open(data.path()).unwrap();
        let snapshot = reopened.snapshot().unwrap();
        assert_eq!(snapshot.active_id.as_deref(), Some(a.as_str()));
        assert_eq!(snapshot.opened_at.keys().collect::<Vec<_>>(), [&a]);
        assert!(!snapshot.opened_at.contains_key(&b));
        let kept: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with(".damaged-recent-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(root.join(&kept[0])).unwrap(), damaged);
        assert_eq!(
            recent_file(data.path())["openedAt"][&a],
            snapshot.opened_at[&a]
        );
    }
}

#[test]
fn opening_records_drop_unknown_projects_and_never_block_switching() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let a = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
    drop(hub);
    let root = data.path().join("projects");
    let stray = Uuid::new_v4().to_string();
    fs::write(
        root.join("recent.json"),
        format!(r#"{{"version":1,"openedAt":{{"{stray}":1,"{b}":2}}}}"#),
    )
    .unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let opened = hub.snapshot().unwrap().opened_at;
    assert_eq!(opened[&b], 2);
    assert!(opened.contains_key(&a) && !opened.contains_key(&stray));

    fs::remove_file(root.join("recent.json")).unwrap();
    fs::create_dir(root.join("recent.json")).unwrap();
    let switched = hub.switch(&b).unwrap();
    assert_eq!(switched.active_id.as_deref(), Some(b.as_str()));
    assert!(switched.opened_at[&b] > 2);
}

#[test]
fn concurrent_launch_imports_and_switches_keep_a_consistent_catalog() {
    let data = tempdir().unwrap();
    let cwd = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let a = hub
        .create("A".into(), "".into())
        .unwrap()
        .active_id
        .unwrap();
    let b = id_of(&hub.create("B".into(), "".into()).unwrap(), "B");
    hub.export(&a, &cwd.path().join("a.lyproj")).unwrap();
    let app = tauri::test::mock_app();
    app.manage(hub.clone());
    app.manage(Packages::new(package_type()));
    let arrived = listen(&app, PROJECTS_IMPORTED);
    let args = ["a.lyproj".to_owned()];
    for _ in 0..4 {
        receive_packages(app.handle(), &args, cwd.path());
    }
    for round in 0..10 {
        hub.switch(if round % 2 == 0 { &b } else { &a }).unwrap();
    }
    for _ in 0..4 {
        arrived.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    let results = app.state::<Packages>().take();
    assert_eq!(results.len(), 4);
    let snapshot = hub.snapshot().unwrap();
    assert_eq!(snapshot.projects.len(), 6);
    assert_eq!(snapshot.active_id.as_deref(), Some(a.as_str()));
    assert_eq!(snapshot.revision, 2 + 10 + 4);
    let reopened = Projects::open(data.path()).unwrap().snapshot().unwrap();
    assert_eq!(reopened.projects.len(), 6);
    assert_eq!(reopened.active_id.as_deref(), Some(a.as_str()));
}
