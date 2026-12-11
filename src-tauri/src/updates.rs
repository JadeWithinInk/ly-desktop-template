use crate::i18n::{Text, text};
use crate::instance::{Instance, Launch};
use crate::projects::atomic_file;
use crate::settings::{Preferences, UpdateChannel};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
    pending: Mutex<Option<(Update, Status)>>,
    install: Tracker,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Endpoints {
    stable: String,
    beta: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    enabled: bool,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    endpoints: Endpoints,
    #[serde(default)]
    public_key: String,
}
impl Config {
    fn parse(source: &str) -> Result<Self, Text> {
        serde_json::from_str(source).map_err(|_| text!("updates.configInvalid"))
    }

    fn address(&self, channel: UpdateChannel) -> Option<&str> {
        match channel {
            UpdateChannel::Stable => {
                filled(&self.endpoints.stable).or_else(|| filled(&self.endpoint))
            }
            UpdateChannel::Beta => filled(&self.endpoints.beta),
        }
    }

    fn channels(&self) -> Vec<UpdateChannel> {
        if !self.enabled {
            return Vec::new();
        }
        [UpdateChannel::Stable, UpdateChannel::Beta]
            .into_iter()
            .filter(|c| self.address(*c).is_some())
            .collect()
    }

    fn route(&self, wanted: UpdateChannel) -> Option<(UpdateChannel, &str)> {
        [wanted, UpdateChannel::Stable]
            .into_iter()
            .find_map(|c| self.address(c).map(|address| (c, address)))
    }
}

fn filled(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    Upgrade,
    Rollback,
}

fn rollback_from(manifest: &Value) -> Vec<Version> {
    manifest
        .get("rollback_from")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|v| Version::parse(v.trim()).ok())
        .collect()
}

fn offer(current: &Version, remote: &Version, rollback_from: &[Version]) -> Option<Offer> {
    if remote > current {
        Some(Offer::Upgrade)
    } else if remote < current && rollback_from.contains(current) {
        Some(Offer::Rollback)
    } else {
        None
    }
}

fn judge(update: &Update) -> Result<Option<Offer>, Text> {
    let parse = |v: &str| {
        Version::parse(v)
            .map_err(|e| text!("updates.versionInvalid", version = v, error = e.to_string()))
    };
    Ok(offer(
        &parse(&update.current_version)?,
        &parse(&update.version)?,
        &rollback_from(&update.raw_json),
    ))
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    rollback: bool,
    channel: UpdateChannel,
    channels: Vec<UpdateChannel>,
}
impl Status {
    fn new(status: &'static str, channel: UpdateChannel, channels: Vec<UpdateChannel>) -> Self {
        Self {
            status,
            version: None,
            notes: None,
            rollback: false,
            channel,
            channels,
        }
    }

    fn available(mut self, update: &Update, offer: Offer) -> Self {
        self.status = "available";
        self.version = Some(update.version.clone());
        self.notes = update.body.clone();
        self.rollback = offer == Offer::Rollback;
        self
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
        error: Text,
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
    fn begin(&self, version: &str) -> Result<Progress, Text> {
        let mut state = self.state();
        if state.progress.phase.busy() {
            return Err(text!("updates.busy"));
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
    fn fail(&self, error: Text) -> Progress {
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
pub async fn update_check(app: AppHandle, state: State<'_, Updates>) -> Result<Status, Text> {
    let mut pending = state.pending.lock().await;
    if state.install.busy()
        && let Some((_, status)) = pending.as_ref()
    {
        return Ok(status.clone());
    }
    if let Some(progress) = state.install.clear_failure() {
        publish(&app, progress);
    }
    *pending = None;
    let config = Config::parse(include_str!("../updater.json"))?;
    let wanted = app.state::<Preferences>().get().update_channel;
    let channels = config.channels();
    let Some((channel, address)) = config.route(wanted).filter(|_| config.enabled) else {
        return Ok(Status::new("unconfigured", wanted, channels));
    };
    let endpoint = Url::parse(address).map_err(|_| text!("updates.endpointInvalid"))?;
    if endpoint.scheme() != "https" || config.public_key.trim().is_empty() {
        return Err(text!("updates.httpsRequired"));
    }
    let exiting = app.clone();
    let updater = app
        .updater_builder()
        .on_before_exit(move || {
            crate::tray::conceal(&exiting, true);
            crate::diagnostics::end_session(&exiting);
        })
        .endpoints(vec![endpoint])
        .map_err(|e| Text::Raw(e.to_string()))?
        .pubkey(config.public_key)
        .version_comparator(|current, release| release.version != current)
        .timeout(CHECK_TIMEOUT)
        .configure_client(|client| {
            client
                .connect_timeout(CHECK_TIMEOUT)
                .read_timeout(STALL_TIMEOUT)
        })
        .build()
        .map_err(|e| Text::Raw(e.to_string()))?;
    let found = updater
        .check()
        .await
        .map_err(|e| text!("updates.checkFailed", error = e.to_string()))?;
    let status = Status::new("current", channel, channels);
    let Some(update) = found else {
        return Ok(status);
    };
    let Some(offer) = judge(&update)? else {
        return Ok(status);
    };
    if update.download_url.scheme() != "https" {
        return Err(text!("updates.downloadHttpsRequired"));
    }
    if offer == Offer::Rollback {
        tracing::warn!(from = %update.current_version, to = %update.version, "更新源声明当前版本已撤回，提供回退");
    }
    let status = status.available(&update, offer);
    *pending = Some((update, status.clone()));
    Ok(status)
}

#[tauri::command]
pub async fn update_install(
    app: AppHandle,
    expected_version: String,
    state: State<'_, Updates>,
) -> Result<(), Text> {
    let ready = |pending: &Option<(Update, Status)>| -> Result<Update, Text> {
        let (update, _) = pending
            .as_ref()
            .ok_or_else(|| text!("updates.checkFirst"))?;
        if update.version != expected_version {
            return Err(text!("updates.versionChanged"));
        }
        Ok(update.clone())
    };
    ready(&*state.pending.lock().await)?;
    // 发起安装的主窗口已由界面询问过；其他窗口有未保存修改时先各自询问，任一取消则不安装
    let unsaved = app.state::<crate::unsaved::Unsaved>().inner().clone();
    if !unsaved.confirm_auxiliaries(&app).await {
        return Err(text!("updates.unsavedCancelled"));
    }
    let mut update = {
        let update = ready(&*state.pending.lock().await)?;
        publish(&app, state.install.begin(&update.version)?);
        update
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
        crate::tray::conceal(&app, false);
        let error = text!("updates.installFailed", error = e.to_string());
        tracing::warn!(version = %update.version, reason = %e, "更新未安装");
        publish(&app, state.install.fail(error.clone()));
        error
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn only_higher_versions_are_offered_unless_the_manifest_withdraws_the_current_one() {
        let none: &[Version] = &[];
        assert_eq!(offer(&v("1.2.0"), &v("1.3.0"), none), Some(Offer::Upgrade));
        assert_eq!(
            offer(&v("1.3.0-beta.2"), &v("1.3.0"), none),
            Some(Offer::Upgrade)
        );
        assert_eq!(
            offer(&v("1.3.0-beta.1"), &v("1.3.0-beta.2"), none),
            Some(Offer::Upgrade)
        );
        assert_eq!(offer(&v("1.3.0"), &v("1.3.0"), none), None);
        assert_eq!(offer(&v("1.4.0-beta.1"), &v("1.3.0"), none), None);
        assert_eq!(offer(&v("1.3.0"), &v("1.2.0"), none), None);

        let withdrawn = [v("1.3.0"), v("1.3.1")];
        assert_eq!(
            offer(&v("1.3.0"), &v("1.2.0"), &withdrawn),
            Some(Offer::Rollback)
        );
        assert_eq!(
            offer(&v("1.3.1"), &v("1.2.0"), &withdrawn),
            Some(Offer::Rollback)
        );
        assert_eq!(offer(&v("1.3.2"), &v("1.2.0"), &withdrawn), None);
        assert_eq!(offer(&v("1.2.0"), &v("1.2.0"), &withdrawn), None);
        assert_eq!(
            offer(&v("1.1.0"), &v("1.2.0"), &withdrawn),
            Some(Offer::Upgrade)
        );
    }

    #[test]
    fn withdrawn_versions_are_read_from_the_manifest_and_invalid_entries_are_ignored() {
        let manifest = serde_json::json!({
            "version": "1.2.0",
            "rollback_from": ["1.3.0", " 1.3.1 ", "v1.3.2", 7, "坏版本"]
        });
        assert_eq!(rollback_from(&manifest), vec![v("1.3.0"), v("1.3.1")]);
        assert!(rollback_from(&serde_json::json!({ "version": "1.2.0" })).is_empty());
        assert!(rollback_from(&serde_json::json!({ "rollback_from": "1.3.0" })).is_empty());
    }

    #[test]
    fn channels_follow_the_configured_endpoints_and_keep_the_legacy_format() {
        let legacy = Config::parse(
            r#"{ "enabled": true, "endpoint": "https://a/latest.json", "publicKey": "k" }"#,
        )
        .unwrap();
        assert_eq!(legacy.channels(), vec![UpdateChannel::Stable]);
        assert_eq!(
            legacy.route(UpdateChannel::Beta),
            Some((UpdateChannel::Stable, "https://a/latest.json"))
        );

        let both = Config::parse(
            r#"{ "enabled": true, "publicKey": "k",
                 "endpoints": { "stable": "https://a/latest.json", "beta": "https://a/beta.json" } }"#,
        )
        .unwrap();
        assert_eq!(
            both.channels(),
            vec![UpdateChannel::Stable, UpdateChannel::Beta]
        );
        assert_eq!(
            both.route(UpdateChannel::Stable),
            Some((UpdateChannel::Stable, "https://a/latest.json"))
        );
        assert_eq!(
            both.route(UpdateChannel::Beta),
            Some((UpdateChannel::Beta, "https://a/beta.json"))
        );

        let preferred = Config::parse(
            r#"{ "enabled": true, "endpoint": "https://old/latest.json",
                 "endpoints": { "stable": "https://new/latest.json" } }"#,
        )
        .unwrap();
        assert_eq!(
            preferred.route(UpdateChannel::Stable),
            Some((UpdateChannel::Stable, "https://new/latest.json"))
        );

        let disabled = Config::parse(
            r#"{ "enabled": false, "endpoints": { "stable": "https://a/latest.json" } }"#,
        )
        .unwrap();
        assert!(disabled.channels().is_empty());

        Config::parse(include_str!("../updater.json")).unwrap();
    }

    #[test]
    fn status_reports_the_channel_and_marks_only_rollbacks() {
        let status = Status::new(
            "current",
            UpdateChannel::Beta,
            vec![UpdateChannel::Stable, UpdateChannel::Beta],
        );
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::json!({
                "status": "current",
                "channel": "beta",
                "channels": ["stable", "beta"]
            })
        );
    }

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
