use super::*;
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
    const MIGRATIONS: &'static [Migration] = &[seconds_to_millis, rename_timeout];
}

fn take_number(data: &mut Value, key: &str) -> Result<u64, String> {
    data.as_object_mut()
        .and_then(|fields| fields.remove(key))
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("缺少 {key}"))
}

fn seconds_to_millis(mut data: Value) -> Result<Value, String> {
    let seconds = take_number(&mut data, "timeoutSeconds")?;
    data["timeoutMillis"] = json!(seconds * 1000);
    Ok(data)
}

fn rename_timeout(mut data: Value) -> Result<Value, String> {
    let millis = take_number(&mut data, "timeoutMillis")?;
    data["timeoutMs"] = json!(millis);
    Ok(data)
}

fn hoist_page_size(mut document: Value) -> Result<Value, String> {
    let size = take_number(&mut document, "listingPageSize")?;
    document
        .get_mut("modules")
        .and_then(Value::as_object_mut)
        .ok_or("缺少模块设置区")?
        .insert(
            "listing".into(),
            json!({ "version": 1, "data": { "pageSize": size } }),
        );
    Ok(document)
}

const LONGER_CHAIN: &[Migration] = &[add_module_area, hoist_page_size];

fn modules() -> Registry {
    Registry::default()
        .module::<Listing>()
        .module::<Labels>()
        .module::<Timing>()
}

fn seeded(content: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("settings.json"), content).unwrap();
    dir
}

fn stored(dir: &TempDir) -> Value {
    serde_json::from_slice(&fs::read(dir.path().join("settings.json")).unwrap()).unwrap()
}

fn extras(dir: &TempDir, kind: &str) -> Vec<PathBuf> {
    let prefix = format!("settings.{kind}-");
    fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect()
}

fn file_count(dir: &TempDir) -> usize {
    fs::read_dir(dir.path()).unwrap().count()
}

#[test]
fn first_launch_uses_defaults_without_writing_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = modules().open(dir.path()).unwrap();
    let settings = prefs.get();
    assert!(matches!(settings.theme, Theme::System));
    assert!(!settings.mcp_enabled);
    assert_eq!(settings.mcp_port, 8765);
    assert_eq!(prefs.module::<Listing>(), Listing::default());
    let view = prefs.module_view("listing").unwrap();
    assert_eq!(view.value, json!({ "pageSize": 50 }));
    assert!(view.problem.is_none() && prefs.problem.is_none());
    assert_eq!(file_count(&dir), 0);
}

#[test]
fn framework_and_module_settings_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = modules().open(dir.path()).unwrap();
    prefs
        .update(|s| {
            s.theme = Theme::Dark;
            s.mcp_enabled = true;
            s.mcp_port = 9100;
        })
        .unwrap();
    prefs
        .set_module_value("listing", json!({ "pageSize": 80 }))
        .unwrap();
    let saved = prefs
        .update_module::<Labels>(|s| s.prefix = "QA".into())
        .unwrap();
    assert_eq!(saved.prefix, "QA");
    assert_eq!(
        stored(&dir),
        json!({
            "schema": 2,
            "theme": "dark",
            "mcpEnabled": true,
            "mcpPort": 9100,
            "diagnosticsAutoSend": false,
            "updateChannel": "stable",
            "closeToTray": false,
            "launchAtLogin": false,
            "startHidden": false,
            "trayHintShown": false,
            "language": "system",
            "modules": {
                "labels": { "version": 1, "data": { "prefix": "QA" } },
                "listing": { "version": 1, "data": { "pageSize": 80 } },
            },
        })
    );

    let reopened = modules().open(dir.path()).unwrap();
    let settings = reopened.get();
    assert!(matches!(settings.theme, Theme::Dark));
    assert!(settings.mcp_enabled);
    assert_eq!(settings.mcp_port, 9100);
    assert_eq!(reopened.module::<Listing>().page_size, 80);
    assert_eq!(reopened.module::<Labels>().prefix, "QA");
    assert_eq!(file_count(&dir), 1);
}

#[test]
fn rejected_module_value_keeps_saved_value_and_file() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = modules().open(dir.path()).unwrap();
    prefs
        .set_module_value("listing", json!({ "pageSize": 80 }))
        .unwrap();
    let before = fs::read(dir.path().join("settings.json")).unwrap();

    let out_of_range = prefs.set_module_value("listing", json!({ "pageSize": 5 }));
    assert_eq!(
        out_of_range.unwrap_err().to_string(),
        "每页条数范围为 10–200"
    );
    let wrong_type = prefs.set_module_value("listing", json!({ "pageSize": "many" }));
    assert!(
        wrong_type
            .unwrap_err()
            .to_string()
            .starts_with("设置内容无效")
    );
    assert!(prefs.update_module::<Listing>(|s| s.page_size = 0).is_err());
    let unknown = prefs.set_module_value("absent", json!({}));
    assert_eq!(unknown.unwrap_err().to_string(), "未注册的设置模块：absent");
    assert!(prefs.module_view("absent").is_err());

    assert_eq!(prefs.module::<Listing>().page_size, 80);
    assert_eq!(fs::read(dir.path().join("settings.json")).unwrap(), before);
}

#[test]
fn damaged_module_falls_back_alone_and_original_file_is_kept() {
    let original = r#"{
        "schema": 2,
        "theme": "light",
        "mcpEnabled": true,
        "mcpPort": 9200,
        "modules": {
            "listing": { "version": 1, "data": { "pageSize": "many" } },
            "labels": { "version": 1, "data": { "prefix": "QA" } },
            "timing": { "version": 3, "data": { "timeoutMs": 900 } }
        }
    }"#;
    let dir = seeded(original);
    let prefs = modules().open(dir.path()).unwrap();

    let settings = prefs.get();
    assert!(matches!(settings.theme, Theme::Light));
    assert!(settings.mcp_enabled);
    assert_eq!(settings.mcp_port, 9200);
    assert!(prefs.problem.is_none());
    assert_eq!(prefs.module::<Labels>().prefix, "QA");
    assert_eq!(prefs.module::<Timing>().timeout_ms, 900);
    assert!(prefs.module_view("labels").unwrap().problem.is_none());

    let backups = extras(&dir, "broken");
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
    let damaged = prefs.module_view("listing").unwrap();
    assert_eq!(damaged.value, json!({ "pageSize": 50 }));
    let problem = damaged.problem.unwrap().to_string();
    assert!(problem.contains("已恢复默认值"));
    assert!(problem.contains(backups[0].file_name().unwrap().to_str().unwrap()));
    let file = stored(&dir);
    assert!(file["modules"].get("listing").is_none());
    assert_eq!(file["modules"]["labels"]["data"]["prefix"], "QA");

    prefs
        .set_module_value("listing", json!({ "pageSize": 20 }))
        .unwrap();
    assert!(prefs.module_view("listing").unwrap().problem.is_none());
    let reopened = modules().open(dir.path()).unwrap();
    assert_eq!(reopened.module::<Listing>().page_size, 20);
    assert!(reopened.module_view("listing").unwrap().problem.is_none());
    assert_eq!(extras(&dir, "broken").len(), 1);
}

#[test]
fn module_failing_validation_or_envelope_is_reset_like_a_damaged_one() {
    for entry in [
        json!({ "version": 1, "data": { "pageSize": 5 } }),
        json!({ "version": 0, "data": { "pageSize": 80 } }),
        json!({ "data": { "pageSize": 80 } }),
        json!("text"),
    ] {
        let dir = seeded(
            &json!({ "schema": 2, "theme": "dark", "modules": { "listing": entry } }).to_string(),
        );
        let prefs = modules().open(dir.path()).unwrap();
        assert!(matches!(prefs.get().theme, Theme::Dark));
        assert_eq!(prefs.module::<Listing>(), Listing::default());
        assert!(prefs.module_view("listing").unwrap().problem.is_some());
        assert_eq!(extras(&dir, "broken").len(), 1);
    }
}

#[test]
fn unregistered_module_data_is_preserved_verbatim() {
    let legacy = json!({ "version": 7, "data": { "nested": [1, { "k": null }] }, "note": "x" });
    let dir = seeded(
        &json!({
            "schema": 2,
            "modules": { "retired": legacy, "listing": { "version": 1, "data": { "pageSize": 80 } } },
        })
        .to_string(),
    );
    let without = Registry::default()
        .module::<Labels>()
        .open(dir.path())
        .unwrap();
    without.update(|s| s.theme = Theme::Dark).unwrap();
    without
        .update_module::<Labels>(|s| s.prefix = "QA".into())
        .unwrap();
    assert!(without.module_view("listing").is_err());

    let file = stored(&dir);
    assert_eq!(file["modules"]["retired"], legacy);
    assert_eq!(file["modules"]["listing"]["data"]["pageSize"], 80);
    assert_eq!(file_count(&dir), 1);
    assert_eq!(
        modules()
            .open(dir.path())
            .unwrap()
            .module::<Listing>()
            .page_size,
        80
    );
}

#[test]
fn update_channel_defaults_to_stable_without_migration_and_persists() {
    let dir =
        seeded(r#"{"schema":2,"theme":"dark","mcpEnabled":false,"mcpPort":8765,"modules":{}}"#);
    let prefs = modules().open(dir.path()).unwrap();
    assert_eq!(prefs.get().update_channel, UpdateChannel::Stable);
    assert_eq!(file_count(&dir), 1);
    prefs
        .update(|s| s.update_channel = UpdateChannel::Beta)
        .unwrap();
    assert_eq!(stored(&dir)["updateChannel"], "beta");
    assert_eq!(
        modules().open(dir.path()).unwrap().get().update_channel,
        UpdateChannel::Beta
    );
}

#[test]
fn tray_and_autostart_fields_default_off_without_migration_and_persist() {
    let dir =
        seeded(r#"{"schema":2,"theme":"dark","mcpEnabled":false,"mcpPort":8765,"modules":{}}"#);
    let prefs = modules().open(dir.path()).unwrap();
    let settings = prefs.get();
    assert!(!settings.close_to_tray);
    assert!(!settings.launch_at_login);
    assert!(!settings.start_hidden);
    assert!(!settings.tray_hint_shown);
    assert_eq!(file_count(&dir), 1);
    prefs
        .update(|s| {
            s.close_to_tray = true;
            s.launch_at_login = true;
            s.start_hidden = true;
        })
        .unwrap();
    let file = stored(&dir);
    assert_eq!(file["schema"], 2);
    assert_eq!(file["closeToTray"], true);
    assert_eq!(file["launchAtLogin"], true);
    assert_eq!(file["startHidden"], true);
    let reopened = modules().open(dir.path()).unwrap().get();
    assert!(reopened.close_to_tray && reopened.launch_at_login && reopened.start_hidden);
}

#[test]
fn version_one_file_is_migrated_with_user_settings_and_backup() {
    let original = r#"{"schema":1,"theme":"dark","mcpEnabled":true,"mcpPort":9000}"#;
    let dir = seeded(original);
    let prefs = modules().open(dir.path()).unwrap();
    let settings = prefs.get();
    assert!(matches!(settings.theme, Theme::Dark));
    assert!(settings.mcp_enabled);
    assert_eq!(settings.mcp_port, 9000);
    assert!(prefs.problem.is_none());

    assert_eq!(
        stored(&dir),
        json!({
            "schema": 2,
            "theme": "dark",
            "mcpEnabled": true,
            "mcpPort": 9000,
            "diagnosticsAutoSend": false,
            "updateChannel": "stable",
            "closeToTray": false,
            "launchAtLogin": false,
            "startHidden": false,
            "trayHintShown": false,
            "language": "system",
            "modules": {},
        })
    );
    let backups = extras(&dir, "backup");
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
    assert!(extras(&dir, "broken").is_empty());

    modules().open(dir.path()).unwrap();
    assert_eq!(extras(&dir, "backup").len(), 1);
}

#[test]
fn file_without_schema_field_is_read_as_version_one() {
    let dir = seeded(r#"{"theme":"light"}"#);
    let prefs = modules().open(dir.path()).unwrap();
    assert!(matches!(prefs.get().theme, Theme::Light));
    assert_eq!(stored(&dir)["schema"], 2);
}

#[test]
fn migrations_run_one_version_at_a_time_from_the_stored_version() {
    let registry = || Registry {
        chain: LONGER_CHAIN,
        ..modules()
    };
    let from_v1 = seeded(r#"{"schema":1,"theme":"dark","mcpPort":9000,"listingPageSize":120}"#);
    let prefs = registry().open(from_v1.path()).unwrap();
    assert!(matches!(prefs.get().theme, Theme::Dark));
    assert_eq!(prefs.get().mcp_port, 9000);
    assert_eq!(prefs.module::<Listing>().page_size, 120);
    let file = stored(&from_v1);
    assert_eq!(file["schema"], 3);
    assert!(file.get("listingPageSize").is_none());
    assert_eq!(extras(&from_v1, "backup").len(), 1);

    let from_v2 = seeded(r#"{"schema":2,"listingPageSize":30,"modules":{"retired":{"a":1}}}"#);
    let prefs = registry().open(from_v2.path()).unwrap();
    assert_eq!(prefs.module::<Listing>().page_size, 30);
    assert_eq!(stored(&from_v2)["modules"]["retired"], json!({ "a": 1 }));

    let current = seeded(r#"{"schema":3,"theme":"light","modules":{}}"#);
    registry().open(current.path()).unwrap();
    assert_eq!(file_count(&current), 1);
}

#[test]
fn failed_migration_step_is_handled_as_a_damaged_file() {
    let original = r#"{"schema":2,"theme":"dark","modules":{}}"#;
    let dir = seeded(original);
    let prefs = Registry {
        chain: LONGER_CHAIN,
        ..modules()
    }
    .open(dir.path())
    .unwrap();
    assert!(matches!(prefs.get().theme, Theme::System));
    let backups = extras(&dir, "broken");
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
}

#[test]
fn module_settings_migrate_through_each_module_version() {
    let original = r#"{"schema":2,"theme":"dark","modules":{"timing":{"version":1,"data":{"timeoutSeconds":2}}}}"#;
    let dir = seeded(original);
    let prefs = modules().open(dir.path()).unwrap();
    assert_eq!(prefs.module::<Timing>().timeout_ms, 2000);
    assert!(prefs.module_view("timing").unwrap().problem.is_none());
    assert_eq!(
        stored(&dir)["modules"]["timing"],
        json!({ "version": 3, "data": { "timeoutMs": 2000 } })
    );
    let backups = extras(&dir, "backup");
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);

    let from_v2 =
        seeded(r#"{"schema":2,"modules":{"timing":{"version":2,"data":{"timeoutMillis":750}}}}"#);
    let prefs = modules().open(from_v2.path()).unwrap();
    assert_eq!(prefs.module::<Timing>().timeout_ms, 750);

    let unmigratable = seeded(
        r#"{"schema":2,"theme":"dark","modules":{"timing":{"version":1,"data":{"timeoutMillis":750}}}}"#,
    );
    let prefs = modules().open(unmigratable.path()).unwrap();
    assert!(matches!(prefs.get().theme, Theme::Dark));
    assert_eq!(prefs.module::<Timing>(), Timing::default());
    assert!(prefs.module_view("timing").unwrap().problem.is_some());
    assert_eq!(extras(&unmigratable, "broken").len(), 1);
}

#[test]
fn newer_schema_is_refused_and_file_left_untouched() {
    let original = r#"{"schema":3,"theme":"dark","future":true}"#;
    let dir = seeded(original);
    let error = modules().open(dir.path()).err().unwrap();
    assert_eq!(error.to_string(), "设置版本 3 高于本应用支持的版本");
    assert_eq!(
        fs::read_to_string(dir.path().join("settings.json")).unwrap(),
        original
    );
    assert_eq!(file_count(&dir), 1);
}

#[test]
fn newer_module_version_is_read_only_and_kept_in_the_file() {
    let future = json!({ "version": 9, "data": { "pageSize": 80, "density": "compact" } });
    let original = json!({ "schema": 2, "theme": "dark", "modules": { "listing": future } });
    let dir = seeded(&original.to_string());
    let prefs = modules().open(dir.path()).unwrap();
    assert_eq!(file_count(&dir), 1);

    let view = prefs.module_view("listing").unwrap();
    assert_eq!(view.value, json!({ "pageSize": 50 }));
    assert!(view.problem.unwrap().to_string().contains("更高版本"));
    assert!(
        prefs
            .set_module_value("listing", json!({ "pageSize": 20 }))
            .is_err()
    );
    assert!(
        prefs
            .update_module::<Listing>(|s| s.page_size = 20)
            .is_err()
    );

    prefs.update(|s| s.theme = Theme::Light).unwrap();
    prefs
        .update_module::<Labels>(|s| s.prefix = "QA".into())
        .unwrap();
    assert_eq!(stored(&dir)["modules"]["listing"], future);
    assert!(extras(&dir, "broken").is_empty());
}

#[test]
fn damaged_file_is_backed_up_and_defaults_are_reported() {
    for original in [
        "{ not json",
        "[]",
        r#"{"schema":0,"theme":"dark"}"#,
        r#"{"schema":"2","theme":"dark"}"#,
        r#"{"schema":2,"theme":"neon"}"#,
        r#"{"schema":2,"mcpPort":0}"#,
        r#"{"schema":2,"modules":[]}"#,
    ] {
        let dir = seeded(original);
        let prefs = modules().open(dir.path()).unwrap();
        let settings = prefs.get();
        assert!(matches!(settings.theme, Theme::System), "{original}");
        assert_eq!(settings.mcp_port, 8765);

        let backups = extras(&dir, "broken");
        assert_eq!(backups.len(), 1, "{original}");
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
        assert!(!dir.path().join("settings.json").exists());
        let name = backups[0].file_name().unwrap().to_str().unwrap();
        assert!(prefs.problem.as_ref().unwrap().to_string().contains(name));
        assert!(
            prefs
                .module_view("listing")
                .unwrap()
                .problem
                .unwrap()
                .to_string()
                .contains(name)
        );

        prefs.update(|s| s.theme = Theme::Dark).unwrap();
        assert_eq!(stored(&dir)["schema"], 2);
    }
}

#[test]
fn invalid_or_duplicate_module_names_stop_startup() {
    #[derive(Default, Serialize, Deserialize)]
    struct Unnamed;
    impl ModuleSettings for Unnamed {
        const NAME: &'static str = "Bad Name";
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(
        Registry::default()
            .module::<Unnamed>()
            .open(dir.path())
            .is_err()
    );
    assert!(modules().module::<Listing>().open(dir.path()).is_err());
}
