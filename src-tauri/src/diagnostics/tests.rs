use super::*;
use crate::projects::Projects;
use std::{collections::BTreeMap, time::Duration};
use tempfile::{TempDir, tempdir};
use zip::ZipArchive;

const MARKERS: &[&str] = &[
    "LICENSING-STORE-MARKER",
    "PORTABLE-CONTENT-MARKER",
    "LOCAL-CONTENT-MARKER",
    "SECRET-API-TOKEN-123",
    "SECRET-PASSWORD-456",
    "机密项目名称",
    "机密项目描述",
];

struct Workspace {
    data: TempDir,
    out: TempDir,
    projects: Projects,
}

impl Workspace {
    fn new() -> Self {
        let data = tempdir().unwrap();
        let projects = Projects::open(data.path()).unwrap();
        Self {
            out: tempdir().unwrap(),
            data,
            projects,
        }
    }

    fn root(&self) -> &Path {
        self.data.path()
    }

    fn log_dir(&self) -> PathBuf {
        let dir = self.root().join("logs");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sources(&self) -> Sources {
        Sources {
            app: json!({ "name": "测试应用", "version": "1.0.0" }),
            data_dir: self.root().to_path_buf(),
            log_dir: self.log_dir(),
            license: serde_json::to_value(crate::licensing::current_status()).unwrap(),
            services: json!({ "mcp": { "enabled": false }, "update": update_config() }),
            current_project: self.projects.current().map(|p| p.id),
        }
    }

    fn export(&self, registry: Registry, budget: u64) -> BTreeMap<String, Vec<u8>> {
        let target = self.out.path().join("diagnostics.zip");
        let modules = registry.build().unwrap();
        export(&self.sources(), &modules.0, &target, budget).unwrap();
        let mut archive = ZipArchive::new(File::open(&target).unwrap()).unwrap();
        (0..archive.len())
            .map(|i| {
                let mut entry = archive.by_index(i).unwrap();
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                (entry.name().unwrap().into_owned(), bytes)
            })
            .collect()
    }
}

struct NoteSummary(Projects);

impl DiagnosticsModule for NoteSummary {
    const NAME: &'static str = "example-note";

    fn collect(&self, files: &mut ModuleFiles) -> Result<(), String> {
        let current = self.0.current().ok_or("没有当前项目")?;
        let dir = self
            .0
            .context(&current.id)
            .and_then(|project| project.portable_dir(Self::NAME))
            .map_err(|err| err.to_string())?;
        let text = fs::read_to_string(dir.join("note.txt")).map_err(|err| err.to_string())?;
        files.add_json(
            "summary.json",
            &json!({ "noteChars": text.chars().count() }),
        )
    }
}

fn manifest(entries: &BTreeMap<String, Vec<u8>>) -> Value {
    serde_json::from_slice(&entries["manifest.json"]).unwrap()
}

fn json_of(entries: &BTreeMap<String, Vec<u8>>, name: &str) -> Value {
    serde_json::from_slice(&entries[name]).unwrap()
}

#[test]
fn bundle_excludes_licensing_store_credentials_and_project_contents() {
    let ws = Workspace::new();
    let store = ws.root().join("licensing").join("current");
    fs::create_dir_all(&store).unwrap();
    for file in ["identity.bin", "anchor.bin", "state.bin"] {
        fs::write(store.join(file), MARKERS[0]).unwrap();
    }
    fs::write(
        ws.root().join("licensing").join("instance.lock"),
        MARKERS[0],
    )
    .unwrap();
    let project = ws.projects.create_for_test("机密项目名称");
    let dir = ws.root().join("projects").join(project.id());
    let document: Value =
        serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap();
    let mut document = document;
    document["description"] = MARKERS[6].into();
    fs::write(dir.join("project.json"), document.to_string()).unwrap();
    fs::write(
        project
            .portable_dir("example-note")
            .unwrap()
            .join("note.txt"),
        MARKERS[1],
    )
    .unwrap();
    fs::write(
        project
            .local_dir("example-note")
            .unwrap()
            .join("saved-at.txt"),
        MARKERS[2],
    )
    .unwrap();
    fs::write(
        ws.root().join("settings.json"),
        json!({
            "schema": 2,
            "theme": "dark",
            "mcpEnabled": false,
            "mcpPort": 8765,
            "modules": {
                "example": { "version": 1, "data": { "pageSize": 80 } },
                "vendor": { "version": 1, "data": {
                    "host": "10.0.0.8",
                    "apiToken": MARKERS[3],
                    "login": { "password": MARKERS[4], "user": "operator" },
                    "signingKey": MARKERS[3],
                } }
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(ws.root().join("settings.backup-1.json"), MARKERS[4]).unwrap();
    fs::write(ws.log_dir().join(logging::CURRENT), "INFO 应用启动\n").unwrap();
    fs::write(ws.log_dir().join("unrelated.txt"), MARKERS[3]).unwrap();

    let registry = Registry::default().module(NoteSummary(ws.projects.clone()));
    let entries = ws.export(registry, LOG_BUDGET);

    assert_eq!(
        entries.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "app.json",
            "license.json",
            "logs/desktop_rCURRENT.txt",
            "manifest.json",
            "modules/example-note/summary.json",
            "projects.json",
            "services.json",
            "settings.json",
        ]
    );
    for (name, bytes) in &entries {
        let text = String::from_utf8_lossy(bytes);
        for marker in MARKERS {
            assert!(!text.contains(marker), "{name} 含有不应导出的内容 {marker}");
        }
    }

    let settings = json_of(&entries, "settings.json");
    assert_eq!(settings["theme"], "dark");
    assert_eq!(settings["modules"]["example"]["data"]["pageSize"], 80);
    let vendor = &settings["modules"]["vendor"]["data"];
    assert_eq!(vendor["host"], "10.0.0.8");
    assert_eq!(vendor["login"]["user"], "operator");
    for hidden in [
        &vendor["apiToken"],
        &vendor["login"]["password"],
        &vendor["signingKey"],
    ] {
        assert_eq!(hidden, REDACTED);
    }

    let license = json_of(&entries, "license.json");
    let mut keys: Vec<_> = license.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "configured",
            "expiresAt",
            "licenseId",
            "message",
            "state",
            "warningAt"
        ]
    );

    let projects = json_of(&entries, "projects.json");
    assert_eq!(projects["count"], 1);
    assert_eq!(projects["currentId"], project.id());
    assert_eq!(
        projects["projects"][0],
        json!({ "id": project.id(), "current": true, "formatVersion": 1 })
    );

    let summary = json_of(&entries, "modules/example-note/summary.json");
    assert_eq!(summary["noteChars"], MARKERS[1].chars().count());

    let manifest = manifest(&entries);
    let listed: Vec<_> = manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(listed.len(), entries.len() - 1);
    assert!(listed.iter().all(|path| entries.contains_key(*path)));
    assert!(
        manifest["notes"][0]
            .as_str()
            .unwrap()
            .contains("3 个疑似凭据")
    );
}

fn write_log(dir: &Path, name: &str, lines: usize, age: u64) -> String {
    let text: String = (0..lines)
        .map(|i| format!("{name} 第 {i:03} 行\n"))
        .collect();
    let path = dir.join(name);
    fs::write(&path, &text).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(age))
        .unwrap();
    text
}

#[test]
fn log_budget_keeps_newest_files_and_marks_truncation() {
    let ws = Workspace::new();
    let dir = ws.log_dir();
    let current = write_log(&dir, logging::CURRENT, 10, 3600);
    let newer = "desktop_r2026-12-09_08-00-00.txt";
    let older = "desktop_r2026-12-01_08-00-00.txt";
    let newer_text = write_log(&dir, newer, 10, 60);
    let older_text = write_log(&dir, older, 10, 600);
    let budget = (current.len() + newer_text.len() / 2) as u64;

    let entries = ws.export(Registry::default(), budget);

    assert_eq!(
        entries[&format!("logs/{}", logging::CURRENT)],
        current.as_bytes()
    );
    let kept = String::from_utf8(entries[&format!("logs/{newer}")].clone()).unwrap();
    assert!(kept.starts_with("（此文件超出诊断包的日志总量上限"));
    assert!(kept.ends_with(&format!("{}\n", newer_text.lines().last().unwrap())));
    assert!(!kept.contains(&format!("{newer} 第 000 行")));
    assert!(kept.lines().skip(1).all(|line| line.starts_with(newer)));
    assert!(!entries.contains_key(&format!("logs/{older}")));

    let manifest = manifest(&entries);
    let truncated = manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == format!("logs/{newer}"))
        .unwrap();
    assert_eq!(truncated["truncatedFrom"], newer_text.len());
    assert_eq!(
        manifest["omittedLogs"],
        json!([{ "name": older, "bytes": older_text.len() }])
    );
    assert_eq!(manifest["logBudgetBytes"], budget);
}

struct Counter;
impl DiagnosticsModule for Counter {
    const NAME: &'static str = "counter";
    fn collect(&self, files: &mut ModuleFiles) -> Result<(), String> {
        files.add_json("state.json", &json!({ "queued": 3 }))?;
        files.add("note.txt", "正常")?;
        assert!(files.add("../escape.txt", "x").is_err());
        assert!(files.add("note.txt", "again").is_err());
        assert!(
            files
                .add("big.bin", vec![0; MODULE_BUDGET as usize])
                .is_err()
        );
        Ok(())
    }
}

struct Failing;
impl DiagnosticsModule for Failing {
    const NAME: &'static str = "failing";
    fn collect(&self, files: &mut ModuleFiles) -> Result<(), String> {
        files.add("partial.txt", "半成品")?;
        Err("设备未连接".into())
    }
}

struct Panicking;
impl DiagnosticsModule for Panicking {
    const NAME: &'static str = "panicking";
    fn collect(&self, _: &mut ModuleFiles) -> Result<(), String> {
        panic!("模块收集崩溃")
    }
}

#[test]
fn registered_modules_add_entries_and_failures_stay_isolated() {
    let ws = Workspace::new();
    let registry = Registry::default()
        .module(Failing)
        .module(Panicking)
        .module(Counter);
    let entries = ws.export(registry, LOG_BUDGET);

    assert_eq!(json_of(&entries, "modules/counter/state.json")["queued"], 3);
    assert_eq!(entries["modules/counter/note.txt"], "正常".as_bytes());
    assert!(!entries.keys().any(|k| k.starts_with("modules/failing/")));
    assert!(!entries.keys().any(|k| k.starts_with("modules/panicking/")));
    let manifest = manifest(&entries);
    assert_eq!(
        manifest["modules"],
        json!([
            { "name": "failing", "files": 0, "error": "设备未连接" },
            { "name": "panicking", "files": 0, "error": "收集时发生内部错误，详情见日志" },
            { "name": "counter", "files": 2 },
        ])
    );
}

#[test]
fn module_names_must_be_valid_and_unique() {
    assert!(
        Registry::default()
            .module(Counter)
            .module(Counter)
            .build()
            .is_err()
    );
    struct Bad;
    impl DiagnosticsModule for Bad {
        const NAME: &'static str = "Bad/Name";
        fn collect(&self, _: &mut ModuleFiles) -> Result<(), String> {
            Ok(())
        }
    }
    assert!(Registry::default().module(Bad).build().is_err());
    assert!(
        Registry::default()
            .module(Counter)
            .module(Failing)
            .build()
            .is_ok()
    );
}

#[test]
fn export_refuses_data_dir_and_leaves_no_partial_file() {
    let ws = Workspace::new();
    let modules = Registry::default().build().unwrap();
    let inside = ws.root().join("logs").join("diagnostics.zip");
    fs::create_dir_all(inside.parent().unwrap()).unwrap();
    assert!(export(&ws.sources(), &modules.0, &inside, LOG_BUDGET).is_err());
    assert!(!inside.exists());

    let missing = ws.out.path().join("missing").join("diagnostics.zip");
    assert!(export(&ws.sources(), &modules.0, &missing, LOG_BUDGET).is_err());
    assert_eq!(fs::read_dir(ws.out.path()).unwrap().count(), 0);
}

#[test]
fn unreadable_projects_and_leftovers_are_reported_without_contents() {
    let ws = Workspace::new();
    let good = ws.projects.create_for_test("A");
    let broken = uuid::Uuid::new_v4().to_string();
    let broken_dir = ws.root().join("projects").join(&broken);
    fs::create_dir_all(&broken_dir).unwrap();
    fs::write(broken_dir.join("project.json"), "{ 机密项目名称").unwrap();
    fs::create_dir_all(ws.root().join("projects").join(".deleted-x")).unwrap();
    let overview = projects(ws.root(), Some(good.id()));
    assert_eq!(overview["count"], 2);
    assert_eq!(overview["leftovers"], json!({ "deleted": 1 }));
    let broken_entry = overview["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == broken)
        .unwrap();
    assert!(broken_entry["problem"].is_string());
    assert!(!overview.to_string().contains("机密项目名称"));
}

#[test]
fn sensitive_keys_cover_common_credential_names() {
    for key in [
        "password",
        "dbPassword",
        "api_key",
        "apiKey",
        "accessToken",
        "clientSecret",
        "pin",
        "privateKey",
    ] {
        assert!(sensitive(key), "{key}");
    }
    for key in [
        "pageSize",
        "host",
        "user",
        "theme",
        "mcpPort",
        "keyboardLayout",
    ] {
        assert!(!sensitive(key), "{key}");
    }
}
