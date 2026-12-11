use super::{
    Diagnostics, Snapshot, contents, excluded, module_contents,
    session::{self, PreviousRun, Session},
    upload::{self, AppMeta, Config, Job, Request, Trigger},
};
use crate::i18n::{Text, text};
use crate::settings::Preferences;
use crate::tasks::{NewTask, Tasks};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{AppHandle, Manager};

pub struct Support {
    dir: PathBuf,
    session: Session,
    busy: Arc<AtomicBool>,
}

struct Busy(Arc<AtomicBool>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    path: String,
    description: Text,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadStatus {
    configured: bool,
    problem: Option<Text>,
    destination: Option<String>,
    max_bytes: u64,
    auto_send: bool,
    sending: bool,
    pending_crash: Option<PreviousRun>,
    contents: Vec<Item>,
    excluded: Vec<Text>,
    description_limit: usize,
    contact_limit: usize,
}

fn status(app: &AppHandle) -> UploadStatus {
    let (configured, target, problem) = match Config::bundled() {
        Ok(config) => match config.target() {
            Ok(target) => (config.enabled, target, None),
            Err(problem) => (true, None, Some(problem)),
        },
        Err(problem) => (true, None, Some(problem)),
    };
    let support = app.try_state::<Support>();
    let mut contents: Vec<Item> = contents()
        .into_iter()
        .map(|(path, description)| Item {
            path: path.into(),
            description,
        })
        .collect();
    if let Some(diagnostics) = app.try_state::<Diagnostics>() {
        contents.extend(diagnostics.module_names().map(|name| Item {
            path: format!("modules/{name}/"),
            description: module_contents(name),
        }));
    }
    UploadStatus {
        configured,
        problem,
        destination: target
            .as_ref()
            .and_then(|t| t.endpoint.host_str().map(str::to_owned)),
        max_bytes: target.as_ref().map_or(0, |t| t.max_bytes),
        auto_send: app
            .try_state::<Preferences>()
            .is_some_and(|p| p.get().diagnostics_auto_send),
        sending: support
            .as_ref()
            .is_some_and(|s| s.busy.load(Ordering::SeqCst)),
        pending_crash: target
            .is_some()
            .then(|| support.and_then(|s| s.session.pending()))
            .flatten(),
        contents,
        excluded: excluded(),
        description_limit: upload::DESCRIPTION_LIMIT,
        contact_limit: upload::CONTACT_LIMIT,
    }
}

fn start(app: &AppHandle, request: Request) -> Result<u64, Text> {
    let target = Config::bundled()?.ready()?;
    let request = request.checked()?;
    let support = app
        .try_state::<Support>()
        .ok_or_else(|| text!("diagnostics.upload.notReady"))?;
    if support.busy.swap(true, Ordering::SeqCst) {
        return Err(text!("diagnostics.upload.busy"));
    }
    let busy = Busy(support.busy.clone());
    let dir = support.dir.clone();
    let title = match request.previous_run {
        Some(_) => text!("diagnostics.upload.titleAfterCrash"),
        None => text!("diagnostics.upload.title"),
    };
    let modules = app.state::<Diagnostics>().0.clone();
    let handle = app.clone();
    app.state::<Tasks>().start(
        NewTask {
            module: upload::MODULE,
            title,
            project_id: None,
        },
        move |task| async move {
            let _busy = busy;
            let snapshot = Snapshot::take(&handle).await;
            let info = &snapshot.info;
            let app = AppMeta {
                name: info.name.clone(),
                version: info.version.clone(),
                commit: info.commit.clone(),
                built_at: info.built_at.clone(),
            };
            tauri::async_runtime::spawn_blocking(move || {
                Job::new(snapshot.sources(), modules, dir, target, app, request)
                    .deliver(Arc::new(task))
            })
            .await
            .map_err(|e| text!("diagnostics.upload.aborted", error = e.to_string()))?
        },
    )
}

pub fn start_session(app: &AppHandle, root: &Path) {
    session::watch_panics();
    let dir = root.join("diagnostics");
    let session = Session::begin(&dir, &app.package_info().version.to_string());
    app.manage(Support {
        dir,
        session,
        busy: Arc::default(),
    });
    send_after_crash(app);
}

fn send_after_crash(app: &AppHandle) {
    let support = app.state::<Support>();
    if support.session.pending().is_none() || Config::bundled().and_then(|c| c.ready()).is_err() {
        return;
    }
    if !app.state::<Preferences>().get().diagnostics_auto_send {
        tracing::info!("上次运行未正常结束，等待用户确认是否发送诊断包");
        return;
    }
    let previous_run = support.session.take_pending();
    let request = Request {
        trigger: Trigger::Automatic,
        description: String::new(),
        contact: String::new(),
        previous_run,
    };
    match start(app, request) {
        Ok(task) => tracing::info!(task, "上次运行未正常结束，已按设置自动发送诊断包"),
        Err(reason) => tracing::warn!(%reason, "无法自动发送诊断包"),
    }
}

pub fn end_session(app: &AppHandle) {
    if let Some(support) = app.try_state::<Support>() {
        support.session.end(session::panicked());
    }
}

pub fn resume_session(app: &AppHandle) {
    if let Some(support) = app.try_state::<Support>() {
        support.session.resume();
    }
}

#[tauri::command]
pub fn diagnostics_upload_status(app: AppHandle) -> UploadStatus {
    status(&app)
}

#[tauri::command]
pub fn diagnostics_upload_start(
    app: AppHandle,
    description: String,
    contact: String,
    after_crash: bool,
) -> Result<u64, Text> {
    let support = app.try_state::<Support>();
    let previous_run = support
        .as_ref()
        .filter(|_| after_crash)
        .and_then(|s| s.session.pending());
    let started = start(
        &app,
        Request {
            trigger: Trigger::Manual,
            description,
            contact,
            previous_run,
        },
    )?;
    if after_crash && let Some(support) = support {
        support.session.take_pending();
    }
    Ok(started)
}

#[tauri::command]
pub fn diagnostics_auto_send_set(app: AppHandle, enabled: bool) -> Result<UploadStatus, Text> {
    Config::bundled()?.ready()?;
    app.state::<Preferences>()
        .update(|s| s.diagnostics_auto_send = enabled)?;
    tracing::info!(enabled, "已更改异常退出后自动发送诊断包的设置");
    Ok(status(&app))
}

#[tauri::command]
pub fn diagnostics_crash_dismiss(app: AppHandle) -> UploadStatus {
    if let Some(support) = app.try_state::<Support>() {
        support.session.take_pending();
    }
    status(&app)
}
