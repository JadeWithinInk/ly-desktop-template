use crate::i18n::{Text, text};
use crate::projects::{ProjectContext, Projects};
use serde::Serialize;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime, State};
use tokio::{sync::watch, task::JoinError};
use tokio_util::sync::CancellationToken;

pub const TASKS_CHANGED: &str = "tasks:changed";
const EMIT_INTERVAL: Duration = Duration::from_millis(200);
const EXIT_GRACE: Duration = Duration::from_secs(3);
const KEEP_FINISHED: usize = 50;
fn cancelled_text() -> Text {
    text!("tasks.cancelled")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub id: u64,
    pub title: Text,
    pub module: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub status: TaskStatus,
    pub progress: Option<f64>,
    pub step: Text,
    pub message: Option<Text>,
    pub cancel_requested: bool,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    tasks: Vec<TaskInfo>,
    revision: u64,
}

pub struct NewTask {
    pub module: &'static str,
    pub title: Text,
    pub project_id: Option<String>,
}

struct Entry {
    info: TaskInfo,
    cancel: CancellationToken,
}

#[derive(Default)]
struct Registry {
    entries: Vec<Entry>,
    revision: u64,
    next_id: u64,
}

impl Registry {
    fn running(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|e| e.info.status == TaskStatus::Running)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            tasks: self.entries.iter().map(|e| e.info.clone()).collect(),
            revision: self.revision,
        }
    }
}

#[derive(Clone)]
pub struct Tasks(Arc<Inner>);

struct Inner {
    projects: Projects,
    registry: Mutex<Registry>,
    changed: watch::Sender<u64>,
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

fn failure_text(error: JoinError) -> Text {
    if !error.is_panic() {
        return text!("tasks.aborted", error = error.to_string());
    }
    let payload = error.into_panic();
    let reason = payload
        .downcast_ref::<&str>()
        .map(|s| Text::from(*s))
        .or_else(|| payload.downcast_ref::<String>().map(Text::from))
        .unwrap_or_else(|| text!("tasks.unknownReason"));
    text!("tasks.panicked", reason = reason)
}

impl Tasks {
    pub fn new(projects: Projects) -> Self {
        Self(Arc::new(Inner {
            projects,
            registry: Mutex::default(),
            changed: watch::channel(0).0,
        }))
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.0
            .registry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn commit(&self, registry: &mut Registry) {
        registry.revision += 1;
        self.0.changed.send_replace(registry.revision);
    }

    pub fn snapshot(&self) -> Snapshot {
        self.registry().snapshot()
    }

    pub fn start<F, Fut>(&self, task: NewTask, body: F) -> Result<u64, Text>
    where
        F: FnOnce(TaskHandle) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Text, Text>> + Send + 'static,
    {
        let project = task
            .project_id
            .as_deref()
            .map(|id| self.0.projects.context(id))
            .transpose()
            .map_err(|e| text!("tasks.projectUnavailable", error = e))?;
        let project_id = project.as_ref().map(|p| p.id().to_owned());
        let cancel = CancellationToken::new();
        let id = {
            let mut registry = self.registry();
            registry.next_id += 1;
            let id = registry.next_id;
            registry.entries.insert(
                0,
                Entry {
                    info: TaskInfo {
                        id,
                        title: task.title,
                        module: task.module.into(),
                        project_id: project_id.clone(),
                        project_name: project.as_ref().map(|p| p.name().to_owned()),
                        status: TaskStatus::Running,
                        progress: None,
                        step: Text::Raw(String::new()),
                        message: None,
                        cancel_requested: false,
                        started_at: now(),
                        finished_at: None,
                    },
                    cancel: cancel.clone(),
                },
            );
            self.commit(&mut registry);
            id
        };
        tracing::info!(task = id, module = task.module, project = ?project_id, "后台任务已开始");
        let handle = TaskHandle {
            id,
            tasks: self.clone(),
            cancel,
            project_id,
        };
        let tasks = self.clone();
        tauri::async_runtime::spawn(async move {
            let outcome = tokio::spawn(async move { body(handle).await }).await;
            tasks.finish(id, outcome);
        });
        Ok(id)
    }

    fn finish(&self, id: u64, outcome: Result<Result<Text, Text>, JoinError>) {
        let mut registry = self.registry();
        let Some(entry) = registry.entries.iter_mut().find(|e| e.info.id == id) else {
            return;
        };
        let (status, message) = match outcome {
            Ok(Ok(message)) => (TaskStatus::Succeeded, message),
            Ok(Err(_)) if entry.cancel.is_cancelled() => (TaskStatus::Cancelled, cancelled_text()),
            Ok(Err(error)) => (TaskStatus::Failed, error),
            Err(error) => {
                let message = failure_text(error);
                tracing::error!(task = id, module = entry.info.module, %message, "后台任务 panic");
                (TaskStatus::Failed, message)
            }
        };
        match status {
            TaskStatus::Failed => {
                tracing::warn!(task = id, module = entry.info.module, %message, "后台任务失败")
            }
            _ => tracing::info!(task = id, ?status, "后台任务已结束"),
        }
        entry.info.status = status;
        entry.info.message = Some(message);
        entry.info.finished_at = Some(now());
        let mut finished = 0;
        registry.entries.retain(|e| {
            if e.info.status == TaskStatus::Running {
                return true;
            }
            finished += 1;
            finished <= KEEP_FINISHED
        });
        self.commit(&mut registry);
    }

    pub fn cancel(&self, id: u64) -> Result<Snapshot, Text> {
        let mut registry = self.registry();
        let entry = registry
            .entries
            .iter_mut()
            .find(|e| e.info.id == id)
            .ok_or_else(|| text!("tasks.notFound"))?;
        if entry.info.status == TaskStatus::Running && !entry.info.cancel_requested {
            entry.cancel.cancel();
            entry.info.cancel_requested = true;
            tracing::info!(task = id, "已请求取消后台任务");
            self.commit(&mut registry);
        }
        Ok(registry.snapshot())
    }

    pub fn clear_finished(&self) -> Snapshot {
        let mut registry = self.registry();
        let before = registry.entries.len();
        registry
            .entries
            .retain(|e| e.info.status == TaskStatus::Running);
        if registry.entries.len() != before {
            self.commit(&mut registry);
        }
        registry.snapshot()
    }

    fn running_titles(&self) -> Vec<String> {
        self.registry()
            .running()
            .map(|e| e.info.title.to_string())
            .collect()
    }

    async fn idle(&self) {
        let mut changes = self.0.changed.subscribe();
        while !self.running_titles().is_empty() {
            if changes.changed().await.is_err() {
                break;
            }
        }
    }

    pub fn shutdown(&self, grace: Duration) {
        let ids: Vec<u64> = self.registry().running().map(|e| e.info.id).collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            let _ = self.cancel(*id);
        }
        tracing::info!(count = ids.len(), "应用退出，已请求取消进行中的后台任务");
        let waited = tauri::async_runtime::block_on(async {
            tokio::time::timeout(grace, self.idle()).await
        });
        if waited.is_err() {
            tracing::warn!(tasks = ?self.running_titles(), "退出等待超时，未结束的后台任务随进程终止");
        }
    }

    #[cfg(test)]
    pub async fn wait(&self, id: u64) -> TaskInfo {
        let mut changes = self.0.changed.subscribe();
        loop {
            let found = self
                .snapshot()
                .tasks
                .into_iter()
                .find(|t| t.id == id && t.status != TaskStatus::Running);
            if let Some(info) = found {
                return info;
            }
            changes.changed().await.unwrap();
        }
    }
}

#[derive(Clone)]
pub struct TaskHandle {
    id: u64,
    tasks: Tasks,
    cancel: CancellationToken,
    project_id: Option<String>,
}

impl TaskHandle {
    pub fn progress(&self, ratio: Option<f64>, step: impl Into<Text>) {
        let mut registry = self.tasks.registry();
        let Some(entry) = registry
            .entries
            .iter_mut()
            .find(|e| e.info.id == self.id && e.info.status == TaskStatus::Running)
        else {
            return;
        };
        entry.info.progress = ratio.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        entry.info.step = step.into();
        self.tasks.commit(&mut registry);
    }

    pub fn check(&self) -> Result<(), Text> {
        if self.cancel.is_cancelled() {
            Err(cancelled_text())
        } else {
            Ok(())
        }
    }

    pub async fn cancelled(&self) {
        self.cancel.cancelled().await
    }

    pub async fn sleep(&self, duration: Duration) -> Result<(), Text> {
        tokio::select! {
            biased;
            _ = self.cancelled() => Err(cancelled_text()),
            _ = tokio::time::sleep(duration) => Ok(()),
        }
    }

    pub fn project(&self) -> Result<ProjectContext, Text> {
        let id = self
            .project_id
            .as_deref()
            .ok_or_else(|| text!("tasks.noProject"))?;
        self.tasks
            .0
            .projects
            .context(id)
            .map_err(|e| text!("tasks.projectGone", error = e))
    }
}

pub fn forward_changes<R: Runtime>(app: &AppHandle<R>, tasks: &Tasks) {
    let app = app.clone();
    tauri::async_runtime::spawn(throttled(tasks.clone(), EMIT_INTERVAL, move |snapshot| {
        if let Err(error) = app.emit(TASKS_CHANGED, snapshot) {
            tracing::warn!(%error, "无法向界面通知后台任务变化");
        }
    }));
}

async fn throttled(tasks: Tasks, interval: Duration, mut emit: impl FnMut(Snapshot)) {
    let mut changes = tasks.0.changed.subscribe();
    while changes.changed().await.is_ok() {
        changes.borrow_and_update();
        emit(tasks.snapshot());
        tokio::time::sleep(interval).await;
    }
}

pub fn on_exit<R: Runtime>(app: &AppHandle<R>, event: RunEvent) {
    if let RunEvent::Exit = event
        && let Some(tasks) = app.try_state::<Tasks>()
    {
        tasks.shutdown(EXIT_GRACE);
    }
}

#[tauri::command]
pub fn tasks_list(tasks: State<'_, Tasks>) -> Snapshot {
    tasks.snapshot()
}

#[tauri::command]
pub fn tasks_cancel(tasks: State<'_, Tasks>, id: u64) -> Result<Snapshot, Text> {
    tasks.cancel(id)
}

#[tauri::command]
pub fn tasks_clear(tasks: State<'_, Tasks>) -> Snapshot {
    tasks.clear_finished()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tauri::Listener;
    use tempfile::{TempDir, tempdir};
    use tokio::sync::oneshot;

    fn workspace() -> (TempDir, Projects, Tasks) {
        let dir = tempdir().unwrap();
        let projects = Projects::open(dir.path()).unwrap();
        let tasks = Tasks::new(projects.clone());
        (dir, projects, tasks)
    }

    fn task(project_id: Option<&str>) -> NewTask {
        NewTask {
            module: "test",
            title: "测试任务".into(),
            project_id: project_id.map(Into::into),
        }
    }

    fn info(tasks: &Tasks, id: u64) -> TaskInfo {
        tasks
            .snapshot()
            .tasks
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }

    #[tokio::test]
    async fn progress_and_result_are_recorded_in_order() {
        let (_dir, _projects, tasks) = workspace();
        let (reported, wait_reported) = oneshot::channel();
        let (release, released) = oneshot::channel::<()>();
        let id = tasks
            .start(task(None), |task| async move {
                task.progress(Some(1.5), "第 1 步");
                task.progress(Some(0.5), "第 2 步");
                reported.send(()).unwrap();
                released.await.unwrap();
                Ok("完成".into())
            })
            .unwrap();
        let started = tasks.snapshot().revision;
        wait_reported.await.unwrap();
        let running = info(&tasks, id);
        assert_eq!(running.status, TaskStatus::Running);
        assert_eq!(
            (running.progress, running.step.to_string().as_str()),
            (Some(0.5), "第 2 步")
        );
        assert!(running.finished_at.is_none());
        assert!(tasks.snapshot().revision >= started + 2);

        release.send(()).unwrap();
        let done = tasks.wait(id).await;
        assert_eq!(done.status, TaskStatus::Succeeded);
        assert_eq!(
            done.message.as_ref().map(ToString::to_string).as_deref(),
            Some("完成")
        );
        assert!(done.finished_at.is_some());

        let failed = tasks
            .start(task(None), |_| async { Err("磁盘已满".into()) })
            .unwrap();
        let failed = tasks.wait(failed).await;
        assert_eq!(failed.status, TaskStatus::Failed);
        assert_eq!(
            failed.message.as_ref().map(ToString::to_string).as_deref(),
            Some("磁盘已满")
        );

        let snapshot = tasks.snapshot();
        assert_eq!(snapshot.tasks.len(), 2);
        assert_eq!(snapshot.tasks[0].id, failed.id);
        assert!(tasks.clear_finished().tasks.is_empty());
        assert!(tasks.cancel(id).is_err());
    }

    #[tokio::test]
    async fn cancellation_is_cooperative() {
        let (_dir, _projects, tasks) = workspace();
        let id = tasks
            .start(task(None), |task| async move {
                task.sleep(Duration::from_secs(60)).await?;
                Ok("不应完成".into())
            })
            .unwrap();
        let requested = tasks.cancel(id).unwrap();
        assert!(requested.tasks[0].cancel_requested);
        let revision = requested.revision;
        assert_eq!(tasks.cancel(id).unwrap().revision, revision);
        let cancelled = tasks.wait(id).await;
        assert_eq!(cancelled.status, TaskStatus::Cancelled);
        assert_eq!(cancelled.message, Some(cancelled_text()));

        let (go, gate) = oneshot::channel::<()>();
        let stubborn = tasks
            .start(task(None), |_| async move {
                gate.await.unwrap();
                Ok("已忽略取消".into())
            })
            .unwrap();
        tasks.cancel(stubborn).unwrap();
        go.send(()).unwrap();
        assert_eq!(tasks.wait(stubborn).await.status, TaskStatus::Succeeded);
    }

    #[tokio::test]
    async fn panic_fails_only_its_own_task() {
        let (_dir, _projects, tasks) = workspace();
        let (go, gate) = oneshot::channel::<()>();
        let survivor = tasks
            .start(task(None), |_| async move {
                gate.await.unwrap();
                Ok("仍然完成".into())
            })
            .unwrap();
        let broken = tasks
            .start(task(None), |_| async { panic!("示例故障") })
            .unwrap();
        let broken = tasks.wait(broken).await;
        assert_eq!(broken.status, TaskStatus::Failed);
        assert!(broken.message.unwrap().to_string().contains("示例故障"));
        assert_eq!(info(&tasks, survivor).status, TaskStatus::Running);
        go.send(()).unwrap();
        assert_eq!(tasks.wait(survivor).await.status, TaskStatus::Succeeded);
    }

    #[tokio::test]
    async fn task_keeps_its_project_after_switch_and_fails_after_delete() {
        let (_dir, projects, tasks) = workspace();
        let a = projects.create_for_test("A");
        let b = projects.create_for_test("B");
        assert_eq!(projects.current().unwrap().id, a.id());

        let (go, gate) = oneshot::channel::<()>();
        let id = tasks
            .start(task(Some(a.id())), |task| async move {
                gate.await.unwrap();
                let project = task.project()?;
                let dir = project.portable_dir("test").map_err(|e| e.to_string())?;
                fs::write(dir.join("out.txt"), "结果").map_err(|e| e.to_string())?;
                Ok(project.id().into())
            })
            .unwrap();
        projects.switch(b.id()).unwrap();
        go.send(()).unwrap();
        let done = tasks.wait(id).await;
        assert_eq!(done.status, TaskStatus::Succeeded);
        assert_eq!(
            done.message.as_ref().map(ToString::to_string).as_deref(),
            Some(a.id())
        );
        assert_eq!(done.project_id.as_deref(), Some(a.id()));
        assert_eq!(done.project_name.as_deref(), Some("A"));
        assert!(a.portable_dir("test").unwrap().join("out.txt").exists());
        assert!(!b.portable_dir("test").unwrap().join("out.txt").exists());

        let (go, gate) = oneshot::channel::<()>();
        let id = tasks
            .start(task(Some(a.id())), |task| async move {
                gate.await.unwrap();
                task.project()?;
                Ok("不应完成".into())
            })
            .unwrap();
        projects.delete(a.id()).unwrap();
        go.send(()).unwrap();
        let failed = tasks.wait(id).await;
        assert_eq!(failed.status, TaskStatus::Failed);
        assert!(failed.message.unwrap().to_string().contains("项目已不可用"));

        let before = tasks.snapshot().revision;
        assert!(
            tasks
                .start(task(Some(a.id())), |_| async { Ok(Text::from("")) })
                .is_err()
        );
        assert_eq!(tasks.snapshot().revision, before);
    }

    #[test]
    fn interface_receives_throttled_snapshots_with_increasing_revisions() {
        let (_dir, _projects, tasks) = workspace();
        let app = tauri::test::mock_app();
        let (sender, received) = std::sync::mpsc::channel();
        app.listen(TASKS_CHANGED, move |event| {
            let _ = sender.send(event.payload().to_owned());
        });
        forward_changes(app.handle(), &tasks);

        let (go, gate) = std::sync::mpsc::channel::<()>();
        let id = tasks
            .start(task(None), move |task| async move {
                for step in 1..=200 {
                    task.progress(Some(f64::from(step) / 200.0), format!("{step}"));
                }
                let _ = tokio::task::spawn_blocking(move || gate.recv()).await;
                Ok("完成".into())
            })
            .unwrap();
        let mut events = Vec::new();
        loop {
            let payload = received.recv_timeout(Duration::from_secs(5)).unwrap();
            let snapshot: serde_json::Value = serde_json::from_str(&payload).unwrap();
            let last = snapshot["tasks"][0]["step"] == "200";
            events.push(snapshot);
            if last {
                break;
            }
        }
        assert!(events.len() < 20, "{} 次推送未被节流", events.len());
        assert!(
            events
                .windows(2)
                .all(|w| w[0]["revision"].as_u64() < w[1]["revision"].as_u64())
        );
        go.send(()).unwrap();
        loop {
            let payload = received.recv_timeout(Duration::from_secs(5)).unwrap();
            let snapshot: serde_json::Value = serde_json::from_str(&payload).unwrap();
            if snapshot["tasks"][0]["status"] == "succeeded" {
                assert_eq!(snapshot["tasks"][0]["id"], id);
                assert_eq!(snapshot["tasks"][0]["message"], "完成");
                break;
            }
        }
    }

    #[test]
    fn shutdown_cancels_running_tasks_and_waits_briefly() {
        let (_dir, _projects, tasks) = workspace();
        let polite = tasks
            .start(task(None), |task| async move {
                task.cancelled().await;
                tokio::time::sleep(Duration::from_millis(50)).await;
                Err("已停止".into())
            })
            .unwrap();
        let (_hold, stuck) = std::sync::mpsc::channel::<()>();
        let stubborn = tasks
            .start(task(None), move |_| async move {
                let _ = tokio::task::spawn_blocking(move || stuck.recv()).await;
                Ok(Text::from(""))
            })
            .unwrap();
        let started = std::time::Instant::now();
        tasks.shutdown(Duration::from_millis(500));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(info(&tasks, polite).status, TaskStatus::Cancelled);
        let stubborn = info(&tasks, stubborn);
        assert_eq!(stubborn.status, TaskStatus::Running);
        assert!(stubborn.cancel_requested);
    }
}
