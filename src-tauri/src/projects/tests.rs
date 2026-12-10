use super::*;
use std::future::Future;
use std::io::Read;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use tauri::Listener;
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
        assert_eq!(fs::read_dir(&hub.0.root).unwrap().count(), 2);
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

#[test]
fn interface_receives_latest_snapshot_when_current_project_changes() {
    let data = tempdir().unwrap();
    let hub = Projects::open(data.path()).unwrap();
    let app = tauri::test::mock_app();
    let (sender, received) = std::sync::mpsc::channel();
    app.listen(CURRENT_PROJECT_CHANGED, move |event| {
        let _ = sender.send(event.payload().to_owned());
    });
    forward_changes(app.handle(), &hub);

    let created = hub.create("A".into(), "".into()).unwrap();
    let payload = received.recv_timeout(Duration::from_secs(5)).unwrap();
    let payload: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(payload["activeId"], created.active_id.unwrap());
    assert_eq!(payload["revision"], created.revision);
    assert_eq!(payload["projects"][0]["name"], "A");

    hub.create("B".into(), "".into()).unwrap();
    assert!(received.recv_timeout(Duration::from_millis(200)).is_err());
}
