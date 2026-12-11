use super::*;
use crate::settings::Registry;
use serde_json::json;
use tempfile::TempDir;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Listing {
    page_size: u32,
}
impl Default for Listing {
    fn default() -> Self {
        Self { page_size: 50 }
    }
}
impl ModuleSettings for Listing {
    const NAME: &'static str = "listing";

    fn validate(&self) -> Result<(), crate::i18n::Text> {
        if (10..=200).contains(&self.page_size) {
            Ok(())
        } else {
            Err("每页条数范围为 10–200".into())
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Labels {
    prefix: String,
}
impl ModuleSettings for Labels {
    const NAME: &'static str = "labels";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Timing {
    timeout_ms: u32,
}
impl Default for Timing {
    fn default() -> Self {
        Self { timeout_ms: 500 }
    }
}
impl ModuleSettings for Timing {
    const NAME: &'static str = "timing";
    const MIGRATIONS: &'static [Migration] = &[seconds_to_millis];
}

fn seconds_to_millis(mut data: Value) -> Result<Value, String> {
    let seconds = data
        .as_object_mut()
        .and_then(|fields| fields.remove("timeoutSeconds"))
        .and_then(|v| v.as_u64())
        .ok_or("缺少 timeoutSeconds")?;
    data["timeoutMs"] = json!(seconds * 1000);
    Ok(data)
}

struct Fixture {
    _data: TempDir,
    preferences: Preferences,
    projects: Projects,
}

fn fixture() -> Fixture {
    let data = tempfile::tempdir().unwrap();
    let preferences = Registry::default()
        .module::<Listing>()
        .project_module::<Listing>()
        .project_module::<Labels>()
        .project_module::<Timing>()
        .open(data.path())
        .unwrap();
    let projects = Projects::open(data.path()).unwrap();
    Fixture {
        _data: data,
        preferences,
        projects,
    }
}

fn file(project: &ProjectContext) -> PathBuf {
    project.dir_for_test().join("portable").join(PROJECT_FILE)
}

fn seed(project: &ProjectContext, content: &str) {
    fs::write(file(project), content).unwrap();
}

fn stored(project: &ProjectContext) -> Value {
    serde_json::from_slice(&fs::read(file(project)).unwrap()).unwrap()
}

fn local_files(project: &ProjectContext, kind: &str) -> Vec<PathBuf> {
    let prefix = format!("settings.{kind}-");
    match fs::read_dir(project.dir_for_test().join("local")) {
        Ok(entries) => entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn missing_file_reads_defaults_without_touching_the_project() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    assert_eq!(project.settings::<Listing>().unwrap(), Listing::default());
    let view = current_view(&f.preferences, &f.projects, "listing").unwrap();
    assert_eq!(view.project_id, project.id());
    assert_eq!(view.value, json!({ "pageSize": 50 }));
    assert!(view.problem.is_none());
    assert!(names(&project.dir_for_test().join("portable")).is_empty());
    assert!(!project.dir_for_test().join("local").exists());
}

#[test]
fn values_are_saved_in_the_project_file_and_read_back() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    save_view(
        &f.preferences,
        &f.projects,
        project.id(),
        "listing",
        json!({ "pageSize": 80 }),
    )
    .unwrap();
    let saved = project
        .update_settings::<Labels>(|s| s.prefix = "QA".into())
        .unwrap();
    assert_eq!(saved.prefix, "QA");
    assert_eq!(
        stored(&project),
        json!({
            "schema": 1,
            "modules": {
                "labels": { "version": 1, "data": { "prefix": "QA" } },
                "listing": { "version": 1, "data": { "pageSize": 80 } },
            },
        })
    );
    assert_eq!(
        names(&project.dir_for_test().join("portable")),
        [PROJECT_FILE]
    );
    assert!(names(&project.dir_for_test().join("local")).is_empty());

    let again = f.projects.context(project.id()).unwrap();
    assert_eq!(again.settings::<Listing>().unwrap().page_size, 80);
    let view = current_view(&f.preferences, &f.projects, "labels").unwrap();
    assert_eq!(view.value, json!({ "prefix": "QA" }));
}

#[test]
fn rejected_values_keep_the_saved_file() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    project
        .update_settings::<Listing>(|s| s.page_size = 80)
        .unwrap();
    let before = fs::read(file(&project)).unwrap();
    let save = |module: &str, value: Value| {
        save_view(&f.preferences, &f.projects, project.id(), module, value)
    };

    assert_eq!(
        save("listing", json!({ "pageSize": 5 }))
            .unwrap_err()
            .to_string(),
        "每页条数范围为 10–200"
    );
    assert!(
        save("listing", json!({ "pageSize": "many" }))
            .unwrap_err()
            .to_string()
            .starts_with("设置内容无效")
    );
    assert_eq!(
        save("absent", json!({})).unwrap_err().to_string(),
        "未注册的项目设置模块：absent"
    );
    assert!(
        project
            .update_settings::<Listing>(|s| s.page_size = 0)
            .is_err()
    );
    assert_eq!(fs::read(file(&project)).unwrap(), before);
}

#[test]
fn reads_and_writes_follow_the_current_project() {
    let f = fixture();
    assert_eq!(
        current_view(&f.preferences, &f.projects, "listing").unwrap_err(),
        text!("settings.noProject")
    );
    let first = f.projects.create_for_test("A");
    let second = f.projects.create_for_test("B");
    first
        .update_settings::<Listing>(|s| s.page_size = 80)
        .unwrap();
    assert_eq!(
        current_view(&f.preferences, &f.projects, "listing")
            .unwrap()
            .value,
        json!({ "pageSize": 80 })
    );

    f.projects.switch(second.id()).unwrap();
    let view = current_view(&f.preferences, &f.projects, "listing").unwrap();
    assert_eq!(
        (view.project_id.as_str(), view.value),
        (second.id(), json!({ "pageSize": 50 }))
    );
    save_view(
        &f.preferences,
        &f.projects,
        &view.project_id,
        "listing",
        json!({ "pageSize": 120 }),
    )
    .unwrap();
    first
        .update_settings::<Listing>(|s| s.page_size = 90)
        .unwrap();

    assert_eq!(second.settings::<Listing>().unwrap().page_size, 120);
    assert_eq!(first.settings::<Listing>().unwrap().page_size, 90);
    f.projects.switch(first.id()).unwrap();
    assert_eq!(
        current_view(&f.preferences, &f.projects, "listing")
            .unwrap()
            .value,
        json!({ "pageSize": 90 })
    );
}

#[test]
fn deleted_project_refuses_settings_without_recreating_it() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    project
        .update_settings::<Listing>(|s| s.page_size = 80)
        .unwrap();
    f.projects.delete(project.id()).unwrap();

    assert_eq!(
        current_view(&f.preferences, &f.projects, "listing").unwrap_err(),
        text!("settings.noProject")
    );
    assert!(project.settings::<Listing>().is_err());
    assert!(project.update_settings::<Listing>(|_| {}).is_err());
    assert!(
        save_view(
            &f.preferences,
            &f.projects,
            project.id(),
            "listing",
            json!({ "pageSize": 20 })
        )
        .is_err()
    );
    assert!(!project.dir_for_test().exists());
}

#[test]
fn module_migration_backs_up_into_local_and_writes_back() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    let original = r#"{"schema":1,"modules":{"timing":{"version":1,"data":{"timeoutSeconds":2}},"labels":{"version":1,"data":{"prefix":"QA"}}}}"#;
    seed(&project, original);

    assert_eq!(project.settings::<Timing>().unwrap().timeout_ms, 2000);
    let file = stored(&project);
    assert_eq!(
        file["modules"]["timing"],
        json!({ "version": 2, "data": { "timeoutMs": 2000 } })
    );
    assert_eq!(file["modules"]["labels"]["data"]["prefix"], "QA");
    let backups = local_files(&project, "backup");
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
    assert!(local_files(&project, "broken").is_empty());
    assert!(
        current_view(&f.preferences, &f.projects, "timing")
            .unwrap()
            .problem
            .is_none()
    );

    project.settings::<Timing>().unwrap();
    assert_eq!(local_files(&project, "backup").len(), 1);
    assert_eq!(
        names(&project.dir_for_test().join("portable")),
        [PROJECT_FILE]
    );
}

#[test]
fn damaged_module_is_reset_alone_and_reported_until_saved() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    let original = r#"{"schema":1,"modules":{"listing":{"version":1,"data":{"pageSize":"many"}},"labels":{"version":1,"data":{"prefix":"QA"}},"timing":{"version":1,"data":{}}}}"#;
    seed(&project, original);

    let view = current_view(&f.preferences, &f.projects, "listing").unwrap();
    assert_eq!(view.value, json!({ "pageSize": 50 }));
    let backups = local_files(&project, "broken");
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
    let name = backups[0].file_name().unwrap().to_str().unwrap();
    let problem = view.problem.unwrap().to_string();
    assert!(problem.contains("已恢复默认值") && problem.contains(&format!("local/{name}")));
    let file = stored(&project);
    assert!(file["modules"].get("listing").is_none());
    assert_eq!(file["modules"]["labels"]["data"]["prefix"], "QA");
    assert_eq!(file["modules"]["timing"]["data"], json!({}));

    assert_eq!(project.settings::<Labels>().unwrap().prefix, "QA");
    assert!(
        current_view(&f.preferences, &f.projects, "labels")
            .unwrap()
            .problem
            .is_none()
    );
    let again = current_view(&f.preferences, &f.projects, "listing").unwrap();
    assert_eq!(again.problem.map(|p| p.to_string()), Some(problem));

    let saved = save_view(
        &f.preferences,
        &f.projects,
        project.id(),
        "listing",
        json!({ "pageSize": 20 }),
    )
    .unwrap();
    assert!(saved.problem.is_none());
    assert!(
        current_view(&f.preferences, &f.projects, "listing")
            .unwrap()
            .problem
            .is_none()
    );
    assert_eq!(local_files(&project, "broken").len(), 1);
}

#[test]
fn failed_module_migration_is_handled_as_damage() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    seed(
        &project,
        r#"{"schema":1,"modules":{"timing":{"version":1,"data":{"timeoutMs":750}}}}"#,
    );
    assert_eq!(project.settings::<Timing>().unwrap(), Timing::default());
    assert!(
        current_view(&f.preferences, &f.projects, "timing")
            .unwrap()
            .problem
            .is_some()
    );
    assert_eq!(local_files(&project, "broken").len(), 1);
    assert!(stored(&project)["modules"].get("timing").is_none());
}

#[test]
fn unreadable_file_is_moved_to_local_and_every_module_reports_it() {
    for original in [
        "{ not json",
        "[]",
        r#"{"schema":0}"#,
        r#"{"schema":"1"}"#,
        r#"{"schema":1,"modules":[]}"#,
    ] {
        let f = fixture();
        let project = f.projects.create_for_test("A");
        seed(&project, original);

        let view = current_view(&f.preferences, &f.projects, "listing").unwrap();
        assert_eq!(view.value, json!({ "pageSize": 50 }), "{original}");
        let backups = local_files(&project, "broken");
        assert_eq!(backups.len(), 1, "{original}");
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
        assert!(!file(&project).exists());
        let name = backups[0].file_name().unwrap().to_str().unwrap();
        assert!(
            view.problem
                .unwrap()
                .to_string()
                .contains(&format!("local/{name}"))
        );
        assert!(
            current_view(&f.preferences, &f.projects, "labels")
                .unwrap()
                .problem
                .is_some()
        );

        project
            .update_settings::<Labels>(|s| s.prefix = "QA".into())
            .unwrap();
        assert!(
            current_view(&f.preferences, &f.projects, "labels")
                .unwrap()
                .problem
                .is_none()
        );
        assert!(
            current_view(&f.preferences, &f.projects, "listing")
                .unwrap()
                .problem
                .is_some()
        );
        assert_eq!(stored(&project)["schema"], 1);
        assert_eq!(local_files(&project, "broken").len(), 1);
    }
}

#[test]
fn newer_module_version_is_read_only_and_kept() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    let future = json!({ "version": 9, "data": { "pageSize": 80, "density": "compact" } });
    seed(
        &project,
        &json!({ "schema": 1, "modules": { "listing": future } }).to_string(),
    );

    let view = current_view(&f.preferences, &f.projects, "listing").unwrap();
    assert_eq!(view.value, json!({ "pageSize": 50 }));
    assert!(view.problem.unwrap().to_string().contains("更高版本"));
    assert_eq!(project.settings::<Listing>().unwrap(), Listing::default());
    assert_eq!(
        save_view(
            &f.preferences,
            &f.projects,
            project.id(),
            "listing",
            json!({ "pageSize": 20 })
        )
        .unwrap_err(),
        frozen()
    );
    assert!(project.update_settings::<Listing>(|_| {}).is_err());
    assert!(project.clear_settings::<Listing>().is_err());

    project
        .update_settings::<Labels>(|s| s.prefix = "QA".into())
        .unwrap();
    assert_eq!(stored(&project)["modules"]["listing"], future);
    assert!(local_files(&project, "broken").is_empty());
}

#[test]
fn newer_file_schema_freezes_every_module_and_keeps_the_file() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    let original =
        r#"{"schema":2,"modules":{"labels":{"version":1,"data":{"prefix":"QA"}}},"future":true}"#;
    seed(&project, original);

    let view = current_view(&f.preferences, &f.projects, "labels").unwrap();
    assert_eq!(view.value, json!({ "prefix": "" }));
    assert!(view.problem.unwrap().to_string().contains("更高版本（2）"));
    assert!(project.update_settings::<Labels>(|_| {}).is_err());
    assert!(
        save_view(
            &f.preferences,
            &f.projects,
            project.id(),
            "listing",
            json!({ "pageSize": 20 })
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(file(&project)).unwrap(), original);
    assert!(!project.dir_for_test().join("local").exists());
}

#[test]
fn unregistered_module_data_is_preserved_verbatim() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    let legacy = json!({ "version": 7, "data": { "nested": [1, { "k": null }] }, "note": "x" });
    seed(
        &project,
        &json!({ "schema": 1, "modules": { "retired": legacy } }).to_string(),
    );
    project
        .update_settings::<Labels>(|s| s.prefix = "QA".into())
        .unwrap();
    project.clear_settings::<Labels>().unwrap();
    assert_eq!(
        stored(&project),
        json!({ "schema": 1, "modules": { "retired": legacy } })
    );
}

#[test]
fn effective_value_prefers_the_project_and_falls_back_to_the_app() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    f.preferences
        .update_module::<Listing>(|s| s.page_size = 30)
        .unwrap();
    assert_eq!(
        project
            .effective::<Listing>(&f.preferences)
            .unwrap()
            .page_size,
        30
    );

    project
        .update_settings::<Listing>(|s| s.page_size = 80)
        .unwrap();
    assert_eq!(
        project
            .effective::<Listing>(&f.preferences)
            .unwrap()
            .page_size,
        80
    );

    project.clear_settings::<Listing>().unwrap();
    assert_eq!(
        project
            .effective::<Listing>(&f.preferences)
            .unwrap()
            .page_size,
        30
    );
    assert_eq!(stored(&project)["modules"], json!({}));

    seed(
        &project,
        &json!({ "schema": 1, "modules": { "listing": { "version": 9, "data": {} } } }).to_string(),
    );
    assert_eq!(
        project
            .effective::<Listing>(&f.preferences)
            .unwrap()
            .page_size,
        30
    );
}

#[test]
fn reserved_file_name_is_not_a_module_directory() {
    let f = fixture();
    let project = f.projects.create_for_test("A");
    assert!(project.portable_dir("settings.json").is_err());
    assert!(project.portable_dir("Settings.JSON").is_err());
    assert!(project.local_dir("settings.json").is_ok());
}
