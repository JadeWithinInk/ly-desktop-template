use crate::instance::{Instance, Launch};
use crate::projects::atomic_file;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State, Url};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::Mutex;

pub const UPDATE_PROGRESS: &str = "updates:progress";
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const RELAUNCH_FILE: &str = "update-relaunch.json";
const RELAUNCH_WINDOW: Duration = Duration::from_secs(30 * 60);

#[derive(Serialize, Deserialize)]
struct Relaunch {
    args: Vec<String>,
    at: u64,
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn expect_relaunch(root: &Path, args: &[String], now: SystemTime) {
    if args.is_empty() {
        return;
    }
    let record = Relaunch {
        args: args.to_vec(),
        at: unix_seconds(now),
    };
    let written = atomic_file(&root.join(RELAUNCH_FILE), |file| {
        file.write_all(&serde_json::to_vec(&record)?)
    });
    if let Err(e) = written {
        tracing::warn!(reason = %e, "无法记录更新前的启动参数");
    }
}

fn forget_relaunch(root: &Path) {
    let _ = std::fs::remove_file(root.join(RELAUNCH_FILE));
}

pub fn relaunched_after_update(root: &Path, args: &[String], now: SystemTime) -> bool {
    let path = root.join(RELAUNCH_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let _ = std::fs::remove_file(&path);
    serde_json::from_slice::<Relaunch>(&bytes).is_ok_and(|record| {
        record.args == args && unix_seconds(now).abs_diff(record.at) <= RELAUNCH_WINDOW.as_secs()
    })
}

#[derive(Default)]
pub struct Updates {
    pending: Mutex<Option<Update>>,
    install: Tracker,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    enabled: bool,
    endpoint: String,
    public_key: String,
}
#[derive(Serialize)]
pub struct Status {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}
impl Status {
    fn available(update: &Update) -> Self {
        Self {
            status: "available",
            version: Some(update.version.clone()),
            notes: update.body.clone(),
        }
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(
    tag = "phase",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Phase {
    #[default]
    Idle,
    Downloading {
        version: String,
        downloaded: u64,
        total: Option<u64>,
    },
    Installing {
        version: String,
    },
    Failed {
        version: String,
        error: String,
    },
}
impl Phase {
    fn busy(&self) -> bool {
        matches!(self, Self::Downloading { .. } | Self::Installing { .. })
    }
    fn version(&self) -> &str {
        match self {
            Self::Idle => "",
            Self::Downloading { version, .. }
            | Self::Installing { version }
            | Self::Failed { version, .. } => version,
        }
    }
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Progress {
    revision: u64,
    #[serde(flatten)]
    phase: Phase,
}

#[derive(Default)]
struct Tracker(std::sync::Mutex<TrackerState>);
#[derive(Default)]
struct TrackerState {
    progress: Progress,
    published: Option<Instant>,
}
impl TrackerState {
    fn enter(&mut self, phase: Phase) -> Progress {
        self.progress.revision += 1;
        self.progress.phase = phase;
        self.progress.clone()
    }
}
impl Tracker {
    fn state(&self) -> std::sync::MutexGuard<'_, TrackerState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn snapshot(&self) -> Progress {
        self.state().progress.clone()
    }
    fn busy(&self) -> bool {
        self.state().progress.phase.busy()
    }
    fn begin(&self, version: &str) -> Result<Progress, String> {
        let mut state = self.state();
        if state.progress.phase.busy() {
            return Err("更新正在下载或安装，请等待完成".into());
        }
        state.published = None;
        Ok(state.enter(Phase::Downloading {
            version: version.into(),
            downloaded: 0,
            total: None,
        }))
    }
    fn chunk(&self, length: usize, content_length: Option<u64>, now: Instant) -> Option<Progress> {
        let mut state = self.state();
        let Phase::Downloading {
            downloaded, total, ..
        } = &mut state.progress.phase
        else {
            return None;
        };
        *downloaded += length as u64;
        *total = content_length;
        state.progress.revision += 1;
        if state
            .published
            .is_some_and(|last| now.duration_since(last) < PROGRESS_INTERVAL)
        {
            return None;
        }
        state.published = Some(now);
        Some(state.progress.clone())
    }
    fn installing(&self) -> Progress {
        let mut state = self.state();
        let version = state.progress.phase.version().to_owned();
        state.enter(Phase::Installing { version })
    }
    fn fail(&self, error: String) -> Progress {
        let mut state = self.state();
        let version = state.progress.phase.version().to_owned();
        state.enter(Phase::Failed { version, error })
    }
    fn clear_failure(&self) -> Option<Progress> {
        let mut state = self.state();
        matches!(state.progress.phase, Phase::Failed { .. }).then(|| state.enter(Phase::Idle))
    }
}

fn publish(app: &AppHandle, progress: Progress) {
    if let Err(e) = app.emit(UPDATE_PROGRESS, progress) {
        tracing::warn!(reason=%e, "无法通知更新进度");
    }
}

#[tauri::command]
pub fn update_progress(state: State<'_, Updates>) -> Progress {
    state.install.snapshot()
}

#[tauri::command]
pub async fn update_check(app: AppHandle, state: State<'_, Updates>) -> Result<Status, String> {
    let mut pending = state.pending.lock().await;
    if state.install.busy()
        && let Some(update) = pending.as_ref()
    {
        return Ok(Status::available(update));
    }
    if let Some(progress) = state.install.clear_failure() {
        publish(&app, progress);
    }
    *pending = None;
    let config: Config =
        serde_json::from_str(include_str!("../updater.json")).map_err(|_| "更新配置格式无效")?;
    let mut status = Status {
        status: "unconfigured",
        version: None,
        notes: None,
    };
    if !config.enabled {
        return Ok(status);
    }
    let endpoint = Url::parse(&config.endpoint).map_err(|_| "更新源地址无效")?;
    if endpoint.scheme() != "https" || config.public_key.trim().is_empty() {
        return Err("更新服务需要 HTTPS 地址和验签公钥".into());
    }
    let exiting = app.clone();
    let updater = app
        .updater_builder()
        .on_before_exit(move || crate::diagnostics::end_session(&exiting))
        .endpoints(vec![endpoint])
        .map_err(|e| e.to_string())?
        .pubkey(config.public_key)
        .timeout(CHECK_TIMEOUT)
        .configure_client(|client| {
            client
                .connect_timeout(CHECK_TIMEOUT)
                .read_timeout(STALL_TIMEOUT)
        })
        .build()
        .map_err(|e| e.to_string())?;
    *pending = updater
        .check()
        .await
        .map_err(|e| format!("检查更新失败：{e}"))?;
    if let Some(update) = pending.as_ref() {
        if update.download_url.scheme() != "https" {
            *pending = None;
            return Err("更新包下载地址必须使用 HTTPS".into());
        }
        status = Status::available(update);
    } else {
        status.status = "current";
    }
    Ok(status)
}

#[tauri::command]
pub async fn update_install(
    app: AppHandle,
    expected_version: String,
    state: State<'_, Updates>,
) -> Result<(), String> {
    let mut update = {
        let pending = state.pending.lock().await;
        let update = pending.as_ref().ok_or("请先检查可用更新")?;
        if update.version != expected_version {
            return Err("可用版本已变更，请重新检查并确认安装".into());
        }
        publish(&app, state.install.begin(&update.version)?);
        update.clone()
    };
    update.timeout = None;
    let root = app.state::<Instance>().root().to_path_buf();
    expect_relaunch(&root, &Launch::current().args, SystemTime::now());
    tracing::info!(version = %update.version, "开始下载更新");
    let result = update
        .download_and_install(
            |length, total| {
                if let Some(progress) = state.install.chunk(length, total, Instant::now()) {
                    publish(&app, progress);
                }
            },
            || {
                tracing::info!("更新包下载完成，校验签名后启动安装程序并退出应用");
                publish(&app, state.install.installing());
            },
        )
        .await;
    result.map_err(|e| {
        forget_relaunch(&root);
        crate::diagnostics::resume_session(&app);
        let error = format!("安装更新失败：{e}");
        tracing::warn!(version = %update.version, reason = %e, "更新未安装");
        publish(&app, state.install.fail(error.clone()));
        error
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaunch_with_recorded_arguments_is_recognized_once_within_the_window() {
        let data = tempfile::tempdir().unwrap();
        let root = data.path();
        let args = vec!["D:\\交付\\产线 A.lyproj".to_string()];
        let start = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let later = |seconds| start + Duration::from_secs(seconds);

        assert!(!relaunched_after_update(root, &args, start));

        expect_relaunch(root, &args, start);
        assert!(relaunched_after_update(root, &args, later(120)));
        assert!(!relaunched_after_update(root, &args, later(121)));

        expect_relaunch(root, &args, start);
        assert!(!relaunched_after_update(
            root,
            &["other.lyproj".into()],
            later(5)
        ));
        assert!(!relaunched_after_update(root, &args, later(6)));

        expect_relaunch(root, &args, start);
        assert!(!relaunched_after_update(root, &args, later(30 * 60 + 1)));

        expect_relaunch(root, &args, start);
        forget_relaunch(root);
        assert!(!relaunched_after_update(root, &args, later(1)));

        expect_relaunch(root, &[], start);
        assert!(!root.join(RELAUNCH_FILE).exists());

        std::fs::write(root.join(RELAUNCH_FILE), "{").unwrap();
        assert!(!relaunched_after_update(root, &args, start));
        assert!(!root.join(RELAUNCH_FILE).exists());
    }

    fn downloading(progress: &Progress) -> (u64, Option<u64>) {
        match progress.phase {
            Phase::Downloading {
                downloaded, total, ..
            } => (downloaded, total),
            ref other => panic!("不是下载状态：{other:?}"),
        }
    }

    #[test]
    fn progress_is_published_at_most_once_per_interval_while_counting_every_chunk() {
        let tracker = Tracker::default();
        let start = Instant::now();
        tracker.begin("2.0.0").unwrap();
        let first = tracker.chunk(100, Some(1000), start).unwrap();
        assert_eq!(downloading(&first), (100, Some(1000)));
        for i in 1..10 {
            assert!(
                tracker
                    .chunk(100, Some(1000), start + Duration::from_millis(i * 10))
                    .is_none()
            );
        }
        let next = tracker
            .chunk(50, Some(1000), start + PROGRESS_INTERVAL)
            .unwrap();
        assert_eq!(downloading(&next), (1050, Some(1000)));
        assert!(next.revision > first.revision);
        assert_eq!(downloading(&tracker.snapshot()), (1050, Some(1000)));
    }

    #[test]
    fn unknown_total_is_reported_as_null() {
        let tracker = Tracker::default();
        tracker.begin("2.0.0").unwrap();
        let progress = tracker.chunk(4096, None, Instant::now()).unwrap();
        let json = serde_json::to_value(progress).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "revision": 2,
                "phase": "downloading",
                "version": "2.0.0",
                "downloaded": 4096,
                "total": null
            })
        );
    }

    #[test]
    fn a_second_install_is_rejected_until_the_first_one_fails() {
        let tracker = Tracker::default();
        tracker.begin("2.0.0").unwrap();
        assert!(tracker.begin("2.0.0").is_err());
        tracker.installing();
        assert!(tracker.busy());
        assert!(tracker.begin("2.0.0").is_err());
        let failed = tracker.fail("签名无效".into());
        assert_eq!(
            failed.phase,
            Phase::Failed {
                version: "2.0.0".into(),
                error: "签名无效".into()
            }
        );
        assert!(!tracker.busy());
        let retry = tracker.begin("2.0.0").unwrap();
        assert_eq!(downloading(&retry), (0, None));
        assert!(
            tracker.chunk(1, Some(2), Instant::now()).is_some(),
            "重试后的首个进度应立即发送"
        );
    }

    #[test]
    fn chunks_outside_a_download_are_ignored() {
        let tracker = Tracker::default();
        assert!(tracker.chunk(10, None, Instant::now()).is_none());
        tracker.begin("2.0.0").unwrap();
        tracker.installing();
        assert!(tracker.chunk(10, None, Instant::now()).is_none());
        assert_eq!(
            tracker.snapshot().phase,
            Phase::Installing {
                version: "2.0.0".into()
            }
        );
    }

    #[test]
    fn a_new_check_clears_only_a_failure() {
        let tracker = Tracker::default();
        assert!(tracker.clear_failure().is_none());
        tracker.begin("2.0.0").unwrap();
        assert!(tracker.clear_failure().is_none());
        tracker.fail("网络中断".into());
        let cleared = tracker.clear_failure().unwrap();
        assert_eq!(cleared.phase, Phase::Idle);
        assert_eq!(
            serde_json::to_value(&cleared).unwrap(),
            serde_json::json!({ "revision": 3, "phase": "idle" })
        );
    }
}
