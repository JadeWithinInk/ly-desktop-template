#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crash;
mod diagnostics;
mod example_note;
mod example_settings;
mod instance;
mod licensing;
mod logging;
mod mcp;
mod projects;
mod settings;
mod tasks;
mod unsaved;
mod updates;
mod window_state;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::SystemTime;
use tauri::Manager;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    name: String,
    version: String,
    commit: String,
    built_at: String,
    data_dir: PathBuf,
    log_dir: PathBuf,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeConfig {
    log_retention_days: u16,
}

#[tauri::command]
fn app_info(state: tauri::State<AppInfo>) -> AppInfo {
    state.inner().clone()
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let instance = app.state::<instance::Instance>();
            let root = instance.root().to_path_buf();
            let log_dir = root.join("logs");
            let config: RuntimeConfig = serde_json::from_str(include_str!("../runtime.json"))?;
            app.manage(logging::initialize(
                log_dir.clone(),
                config.log_retention_days,
            )?);
            tracing::info!(data_dir = %root.display(), "应用启动");
            window_state::open(app.handle(), &root)?;
            let unsaved = unsaved::Unsaved::default();
            unsaved::attach_main(app.handle(), &unsaved);
            app.manage(unsaved);
            let preferences = settings::Registry::default()
                .module::<example_settings::ExampleSettings>()
                .project_module::<example_settings::ExampleProjectSettings>()
                .open(&root)?;
            let projects = projects::Registry::default()
                .module::<example_note::NoteData>()
                .open(&root)?;
            projects::forward_changes(app.handle(), &projects);
            let tasks = tasks::Tasks::new(projects.clone());
            tasks::forward_changes(app.handle(), &tasks);
            let server = mcp::Mcp::new(projects.clone(), tasks.clone());
            if let Err(e) = tauri::async_runtime::block_on(server.restore(&preferences)) {
                tracing::warn!(reason=%e,"无法恢复 MCP 监听");
            }
            app.manage(
                diagnostics::Registry::default()
                    .module(example_note::NoteDiagnostics(projects.clone()))
                    .build()?,
            );
            app.manage(server);
            app.manage(preferences);
            app.manage(projects);
            app.manage(tasks);
            // 运行时的 app.config() 由 tauri-codegen 生成，其中 bundle.fileAssociations 恒为空
            let bundled: tauri::Config = serde_json::from_str(include_str!("../tauri.conf.json"))?;
            app.manage(projects::Packages::new(projects::PackageType::from_config(
                &bundled,
            )?));
            let launch = instance::Launch::current();
            if updates::relaunched_after_update(&root, &launch.args, SystemTime::now()) {
                tracing::info!("更新安装后按原启动参数重启，不再重复导入项目包");
            } else {
                projects::receive_packages(app.handle(), &launch.args, &launch.cwd);
            }
            instance.listen(app.handle());
            app.manage(updates::Updates::default());
            licensing::initialize(root.clone());
            let built_at = env!("APP_BUILD_SECONDS")
                .parse()
                .ok()
                .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                .map(|d| d.to_rfc3339())
                .unwrap_or_default();
            app.manage(AppInfo {
                name: app
                    .config()
                    .product_name
                    .clone()
                    .unwrap_or_else(|| app.package_info().name.clone()),
                version: app.package_info().version.to_string(),
                commit: env!("APP_COMMIT").into(),
                built_at,
                data_dir: root.clone(),
                log_dir,
            });
            diagnostics::start_session(app.handle(), &root);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            settings::get_settings,
            settings::set_theme,
            settings::module_settings_get,
            settings::module_settings_set,
            settings::project_settings_get,
            settings::project_settings_set,
            logging::open_current_log,
            crash::log_frontend_error,
            diagnostics::diagnostics_export,
            diagnostics::diagnostics_upload_status,
            diagnostics::diagnostics_upload_start,
            diagnostics::diagnostics_auto_send_set,
            diagnostics::diagnostics_crash_dismiss,
            mcp::mcp_status,
            mcp::mcp_configure,
            updates::update_check,
            updates::update_install,
            updates::update_progress,
            licensing::license_status,
            licensing::license_activate,
            licensing::license_sync,
            example_note::example_note_read,
            example_note::example_note_write,
            example_note::example_report_start,
            tasks::tasks_list,
            tasks::tasks_cancel,
            tasks::tasks_clear,
            unsaved::unsaved_report,
            unsaved::window_close_ack,
            unsaved::window_close_resolve,
            projects::projects_list,
            projects::projects_create,
            projects::projects_rename,
            projects::projects_switch,
            projects::projects_delete,
            projects::projects_copy,
            projects::projects_import,
            projects::projects_export,
            projects::projects_take_imported
        ])
        .build(tauri::generate_context!())?;
    let root = instance::data_dir(&app.path().app_local_data_dir()?)?;
    let acquired = tauri::async_runtime::block_on(instance::acquire(
        &app.config().identifier,
        &root,
        &instance::Launch::current(),
        instance::FORWARD_TIMEOUT,
    ))?;
    match acquired {
        instance::Acquired::Primary(instance) => app.manage(instance),
        instance::Acquired::Forwarded => return Ok(()),
    };
    app.run(|app, event| {
        let exiting = matches!(event, tauri::RunEvent::Exit);
        tasks::on_exit(app, event);
        if exiting {
            diagnostics::end_session(app);
        }
    });
    Ok(())
}

fn main() {
    if let Err(failure) = crash::guard(|| run().map_err(|e| e.to_string())) {
        eprintln!("{}：{}", failure.title, failure.message);
        crash::hide_windows();
        rfd::MessageDialog::new()
            .set_title(failure.title)
            .set_description(failure.message)
            .set_level(rfd::MessageLevel::Error)
            .show();
        std::process::exit(1);
    }
}
