use super::{PackageImport, Packages, Projects, Snapshot};
use crate::i18n::Text;
use std::io;
use tauri::{AppHandle, Emitter, Runtime, State};
use tokio::sync::broadcast::error::RecvError;

pub const PROJECTS_CHANGED: &str = "projects:changed";

pub fn forward_changes<R: Runtime>(app: &AppHandle<R>, projects: &Projects) {
    let mut changes = projects.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match changes.recv().await {
                Ok(change) => tracing::info!(
                    previous = change.previous.map(|p| p.id),
                    current = change.current.map(|p| p.id),
                    "当前项目已变化"
                ),
                Err(RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "当前项目变化通知积压")
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
    let (app, projects) = (app.clone(), projects.clone());
    let mut revisions = projects.revisions();
    tauri::async_runtime::spawn(async move {
        while revisions.changed().await.is_ok() {
            let sent = projects
                .snapshot()
                .map_err(|e| e.to_string())
                .and_then(|s| app.emit(PROJECTS_CHANGED, s).map_err(|e| e.to_string()));
            if let Err(error) = sent {
                tracing::warn!(%error, "无法向界面通知项目变化");
            }
        }
    });
}

async fn blocking<T: Send + 'static>(
    projects: &Projects,
    work: impl FnOnce(Projects) -> io::Result<T> + Send + 'static,
) -> Result<T, Text> {
    let projects = projects.clone();
    tauri::async_runtime::spawn_blocking(move || work(projects))
        .await
        .map_err(|e| Text::Raw(e.to_string()))?
        .map_err(Text::from)
}

#[tauri::command]
pub fn projects_list(state: State<'_, Projects>) -> Result<Snapshot, Text> {
    state.snapshot().map_err(Text::from)
}

#[tauri::command]
pub async fn projects_create(
    state: State<'_, Projects>,
    name: String,
    description: String,
) -> Result<Snapshot, Text> {
    blocking(&state, move |p| p.create(name, description)).await
}

#[tauri::command]
pub async fn projects_switch(state: State<'_, Projects>, id: String) -> Result<Snapshot, Text> {
    blocking(&state, move |p| p.switch(&id)).await
}

#[tauri::command]
pub async fn projects_rename(
    state: State<'_, Projects>,
    id: String,
    name: String,
    description: String,
) -> Result<Snapshot, Text> {
    blocking(&state, move |p| p.rename(&id, name, description)).await
}

/// 绑定该项目的其他窗口有未保存修改时拒绝删除，见 [`crate::windowing::ensure_project_saved`]。
#[tauri::command]
pub async fn projects_delete(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Projects>,
    id: String,
) -> Result<Snapshot, Text> {
    crate::windowing::ensure_project_saved(&app, &id, window.label())?;
    blocking(&state, move |p| p.delete(&id)).await
}

#[tauri::command]
pub async fn projects_copy(
    state: State<'_, Projects>,
    id: String,
    name: String,
) -> Result<Snapshot, Text> {
    blocking(&state, move |p| p.copy(&id, name)).await
}

#[tauri::command]
pub async fn projects_import(
    state: State<'_, Projects>,
    packages: State<'_, Packages>,
    window: tauri::WebviewWindow,
) -> Result<Snapshot, Text> {
    let kind = packages.kind();
    let selected = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter(kind.description.localized(), &[&kind.extension])
        .pick_file()
        .await;
    match selected {
        Some(path) => blocking(&state, move |p| p.import(path.path())).await,
        None => state.snapshot().map_err(Text::from),
    }
}

#[tauri::command]
pub async fn projects_export(
    state: State<'_, Projects>,
    packages: State<'_, Packages>,
    window: tauri::WebviewWindow,
    id: String,
) -> Result<Option<String>, Text> {
    let kind = packages.kind();
    let path = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .add_filter(kind.description.localized(), &[&kind.extension])
        .set_file_name(kind.file_name(&format!("project-{id}")))
        .save_file()
        .await;
    let Some(path) = path else { return Ok(None) };
    blocking(&state, move |p| {
        p.export(&id, path.path())?;
        Ok(Some(path.path().display().to_string()))
    })
    .await
}

#[tauri::command]
pub fn projects_take_imported(packages: State<'_, Packages>) -> Vec<PackageImport> {
    packages.take()
}
