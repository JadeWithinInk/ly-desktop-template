use crate::i18n::{Text, text};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};
use tauri::{Manager, State, Url, WebviewWindow, WindowEvent, webview::PlatformWebview};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler, take_pwstr};
use windows_core::{Interface, PWSTR};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
    UI::WindowsAndMessaging::{IsIconic, IsWindowVisible},
};

pub const RELOAD_WINDOW: Duration = Duration::from_secs(60);
pub const RELOADS_PER_WINDOW: usize = 3;
pub const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(30);
const WAIT_GRACE: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_secs(1);
const SUSPEND_GAP: Duration = Duration::from_secs(5);
// 调试版可能停在开发者工具的断点上，心跳超时只记日志，不弹窗
const HEARTBEAT_PROMPTS: bool = !cfg!(debug_assertions);
const RECENT: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    BrowserExited,
    RenderExited,
    RenderUnresponsive,
    FrameRenderExited,
    Utility,
    SandboxHelper,
    Gpu,
    Plugin,
    PluginBroker,
    Unknown,
    Heartbeat,
}

impl Failure {
    fn from_kind(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> Self {
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => Self::BrowserExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => Self::RenderExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                Self::RenderUnresponsive
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => Self::FrameRenderExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED => Self::Utility,
            COREWEBVIEW2_PROCESS_FAILED_KIND_SANDBOX_HELPER_PROCESS_EXITED => Self::SandboxHelper,
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => Self::Gpu,
            COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_PLUGIN_PROCESS_EXITED => Self::Plugin,
            COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_BROKER_PROCESS_EXITED => Self::PluginBroker,
            _ => Self::Unknown,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::BrowserExited => "browserProcessExited",
            Self::RenderExited => "renderProcessExited",
            Self::RenderUnresponsive => "renderProcessUnresponsive",
            Self::FrameRenderExited => "frameRenderProcessExited",
            Self::Utility => "utilityProcessExited",
            Self::SandboxHelper => "sandboxHelperProcessExited",
            Self::Gpu => "gpuProcessExited",
            Self::Plugin => "pluginProcessExited",
            Self::PluginBroker => "pluginBrokerProcessExited",
            Self::Unknown => "unknownProcessExited",
            Self::Heartbeat => "heartbeatTimeout",
        }
    }

    // i18n-exempt 故障说明只写入日志与诊断包，面向技术支持
    fn label(self) -> &'static str {
        match self {
            Self::BrowserExited => "浏览器进程退出",
            Self::RenderExited => "渲染进程退出",
            Self::RenderUnresponsive => "渲染进程无响应",
            Self::FrameRenderExited => "子框架渲染进程退出",
            Self::Utility => "工具进程退出",
            Self::SandboxHelper => "沙箱辅助进程退出",
            Self::Gpu => "GPU 进程退出",
            Self::Plugin => "插件进程退出",
            Self::PluginBroker => "插件代理进程退出",
            Self::Unknown => "未知进程退出",
            Self::Heartbeat => "页面心跳超时",
        }
    }

    fn severe(self) -> bool {
        matches!(self, Self::BrowserExited | Self::RenderExited)
    }
}

// i18n-exempt 故障原因只写入日志与诊断包，面向技术支持
fn reason_label(reason: COREWEBVIEW2_PROCESS_FAILED_REASON) -> &'static str {
    match reason {
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED => "意外退出",
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE => "无响应",
        COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => "被终止",
        COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => "崩溃",
        COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => "启动失败",
        COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => "内存不足",
        COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED => "用户数据目录被删除",
        _ => "未知原因",
    }
}

/// 主窗口的故障处理沿用退出应用的选项；辅助窗口只影响自己，选项是关闭该窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Main,
    Auxiliary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    Crashed,
    Unresponsive,
    BrowserGone,
}

impl Prompt {
    fn title(self) -> Text {
        match self {
            Self::Crashed => text!("webview.crashed.title"),
            Self::Unresponsive => text!("webview.unresponsive.title"),
            Self::BrowserGone => text!("webview.browserGone.title"),
        }
    }

    fn text(self, role: Role) -> Text {
        match (self, role) {
            (Self::Crashed, Role::Main) => text!(
                "webview.crashed.body",
                seconds = RELOAD_WINDOW.as_secs(),
                times = RELOADS_PER_WINDOW,
            ),
            (Self::Crashed, Role::Auxiliary) => text!(
                "webview.crashed.auxiliaryBody",
                seconds = RELOAD_WINDOW.as_secs(),
                times = RELOADS_PER_WINDOW,
            ),
            (Self::Unresponsive, Role::Main) => text!("webview.unresponsive.body"),
            (Self::Unresponsive, Role::Auxiliary) => text!("webview.unresponsive.auxiliaryBody"),
            (Self::BrowserGone, _) => text!("webview.browserGone.body"),
        }
    }

    fn choices(self, role: Role) -> &'static [Choice] {
        match (self, role) {
            (Self::Crashed, Role::Main) => &[Choice::Reload, Choice::Exit],
            (Self::Crashed, Role::Auxiliary) => &[Choice::Reload, Choice::Close],
            (Self::Unresponsive, Role::Main) => &[Choice::Wait, Choice::Reload, Choice::Exit],
            (Self::Unresponsive, Role::Auxiliary) => &[Choice::Wait, Choice::Reload, Choice::Close],
            (Self::BrowserGone, _) => &[Choice::Restart, Choice::Exit],
        }
    }

    /// 用户直接关闭对话框（Esc 或标题栏按钮）时采用的选择。
    fn dismissed(self) -> Choice {
        match self {
            Self::Crashed => Choice::Reload,
            Self::Unresponsive => Choice::Wait,
            Self::BrowserGone => Choice::Exit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Reload,
    Wait,
    Restart,
    Exit,
    Close,
}

impl Choice {
    fn label(self) -> Text {
        match self {
            Self::Reload => text!("webview.choice.reload"),
            Self::Wait => text!("webview.choice.wait"),
            Self::Restart => text!("webview.choice.restart"),
            Self::Exit => text!("webview.choice.exit"),
            Self::Close => text!("webview.choice.close"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Ignore,
    /// 重新加载页面。数字是时间窗内的第几次自动重新加载，0 表示结束无响应进程后的重新加载，不计入限额。
    Reload(usize),
    Ask(Prompt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Response {
    Nothing,
    Reload,
    Terminate,
    Restart,
    Exit,
    Close,
}

/// 恢复策略：渲染进程退出时限频自动重新加载，超限、无响应和运行环境退出时询问用户。
#[derive(Debug, Default)]
struct Recovery {
    reloads: VecDeque<Instant>,
    asking: Option<Prompt>,
    quiet_until: Option<Instant>,
    terminating: bool,
    browser_gone: bool,
    closing: bool,
}

impl Recovery {
    fn failed(&mut self, failure: Failure, now: Instant) -> Action {
        if self.closing {
            return Action::Ignore;
        }
        match failure {
            Failure::BrowserExited if self.browser_gone => Action::Ignore,
            Failure::BrowserExited => {
                self.browser_gone = true;
                self.asking = Some(Prompt::BrowserGone);
                Action::Ask(Prompt::BrowserGone)
            }
            _ if self.browser_gone => Action::Ignore,
            Failure::RenderExited => self.render_exited(now),
            Failure::RenderUnresponsive | Failure::Heartbeat => self.unresponsive(now),
            _ => Action::Ignore,
        }
    }

    fn render_exited(&mut self, now: Instant) -> Action {
        self.quiet_until = None;
        if std::mem::take(&mut self.terminating) {
            return Action::Reload(0);
        }
        if self.asking == Some(Prompt::Crashed) {
            return Action::Ignore;
        }
        while self
            .reloads
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= RELOAD_WINDOW)
        {
            self.reloads.pop_front();
        }
        if self.reloads.len() < RELOADS_PER_WINDOW {
            self.reloads.push_back(now);
            Action::Reload(self.reloads.len())
        } else {
            self.asking = Some(Prompt::Crashed);
            Action::Ask(Prompt::Crashed)
        }
    }

    fn unresponsive(&mut self, now: Instant) -> Action {
        if self.asking.is_some() || self.quiet_until.is_some_and(|until| now < until) {
            return Action::Ignore;
        }
        self.asking = Some(Prompt::Unresponsive);
        Action::Ask(Prompt::Unresponsive)
    }

    fn answered(&mut self, prompt: Prompt, choice: Choice, now: Instant) -> Response {
        if self.asking == Some(prompt) {
            self.asking = None;
        }
        if self.closing {
            return Response::Nothing;
        }
        match choice {
            Choice::Exit => Response::Exit,
            Choice::Restart => Response::Restart,
            Choice::Close => Response::Close,
            _ if self.browser_gone => Response::Nothing,
            Choice::Wait => {
                self.quiet_until = Some(now + WAIT_GRACE);
                Response::Nothing
            }
            Choice::Reload if prompt == Prompt::Unresponsive => {
                self.terminating = true;
                Response::Terminate
            }
            Choice::Reload => Response::Reload,
        }
    }
}

/// 前端心跳的超时判定。页面不可见或窗口隐藏、最小化时浏览器会节流定时器，此时不判定。
#[derive(Debug, Default)]
struct Watchdog {
    beat: Option<Instant>,
    visible: bool,
    tick: Option<Instant>,
    reported: bool,
    hidden: bool,
}

impl Watchdog {
    fn beat(&mut self, visible: bool, now: Instant) {
        self.beat = Some(now);
        self.visible = visible;
        self.reported = false;
    }

    /// 页面重新加载：等新页面的第一次心跳后再开始计时。
    fn reset(&mut self) {
        self.beat = None;
        self.reported = false;
    }

    /// 窗口隐藏到托盘或最小化时页面可能来不及报告自己不可见；重新显示后重新计时。
    fn window(&mut self, shown: bool, now: Instant) {
        if shown && self.hidden {
            self.rearm(now);
        }
        self.hidden = !shown;
    }

    fn rearm(&mut self, now: Instant) {
        if self.beat.is_some() {
            self.beat = Some(now);
        }
        self.reported = false;
    }

    /// 定期调用。两次调用间隔远超预期时视为进程或系统曾被挂起（休眠、调试器暂停），重新计时。
    fn tick(&mut self, now: Instant) -> Option<Duration> {
        let previous = self.tick.replace(now);
        if previous.is_some_and(|p| now.saturating_duration_since(p) > SUSPEND_GAP) {
            self.rearm(now);
            return None;
        }
        let silent = now.saturating_duration_since(self.beat?);
        if self.visible && !self.hidden && !self.reported && silent >= HEARTBEAT_TIMEOUT {
            self.reported = true;
            Some(silent)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    Crashed,
    Unresponsive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    reason: Cause,
    lost_unsaved: bool,
}

fn merge(existing: Option<Notice>, reason: Cause, lost_unsaved: bool) -> Notice {
    match existing {
        Some(notice) => Notice {
            lost_unsaved: notice.lost_unsaved || lost_unsaved,
            ..notice
        },
        None => Notice {
            reason,
            lost_unsaved,
        },
    }
}

#[derive(Debug, Clone)]
struct Fault {
    failure: Failure,
    reason: Option<COREWEBVIEW2_PROCESS_FAILED_REASON>,
    exit_code: Option<i32>,
    process: Option<String>,
    module: Option<String>,
}

impl Fault {
    fn new(failure: Failure) -> Self {
        Self {
            failure,
            reason: None,
            exit_code: None,
            process: None,
            module: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    at: String,
    window: String,
    kind: &'static str,
    reason: Option<&'static str>,
    exit_code: Option<i32>,
    process: Option<String>,
    module: Option<String>,
    handling: String,
    lost_unsaved: bool,
}

static RECENT_FAULTS: Mutex<VecDeque<Record>> = Mutex::new(VecDeque::new());

// i18n-exempt 处理说明只写入日志与诊断包，面向技术支持
fn handling(failure: Failure, action: Action, role: Role) -> String {
    match action {
        Action::Reload(0) => "重新加载（已按用户选择结束无响应的渲染进程）".into(),
        Action::Reload(count) => format!(
            "自动重新加载（{} 秒内第 {count} 次，上限 {RELOADS_PER_WINDOW} 次）",
            RELOAD_WINDOW.as_secs()
        ),
        Action::Ask(Prompt::Crashed) => format!(
            "{} 秒内自动重新加载已达 {RELOADS_PER_WINDOW} 次，停止自动重新加载并询问用户",
            RELOAD_WINDOW.as_secs()
        ),
        Action::Ask(Prompt::Unresponsive) => match role {
            Role::Main => "询问用户等待、重新加载或退出".into(),
            Role::Auxiliary => "询问用户等待、重新加载或关闭窗口".into(),
        },
        Action::Ask(Prompt::BrowserGone) => "无法在当前窗口恢复，询问用户重启或退出".into(),
        Action::Ignore if failure.severe() => "已在处理同类故障，不重复处理".into(),
        Action::Ignore => "主页面不受影响，由 WebView2 自行恢复".into(),
    }
}

// i18n-exempt 退出码说明只写入日志与诊断包
fn exit_code_text(code: i32) -> String {
    format!("{code}（0x{:08X}）", code as u32)
}

// i18n-exempt 故障记录只写入日志与诊断包，面向技术支持
fn record(window: &str, fault: &Fault, handling: String, lost_unsaved: bool) {
    let dash = || "—".to_string();
    let reason = fault.reason.map(reason_label);
    let text = format!(
        "WebView 进程故障：{}{}\n窗口：{window}\n退出码：{}\n进程：{}\n模块：{}\n处理：{handling}{}",
        fault.failure.label(),
        reason.map(|r| format!("（{r}）")).unwrap_or_default(),
        fault.exit_code.map(exit_code_text).unwrap_or_else(dash),
        fault.process.clone().unwrap_or_else(dash),
        fault.module.clone().unwrap_or_else(dash),
        if lost_unsaved {
            "\n界面中未保存的修改已随页面丢失"
        } else {
            ""
        },
    );
    if fault.failure.severe() || fault.failure == Failure::RenderUnresponsive {
        tracing::error!(target: "webview", kind = fault.failure.code(), "{text}");
    } else {
        tracing::warn!(target: "webview", kind = fault.failure.code(), "{text}");
    }
    crate::logging::flush();
    let mut recent = RECENT_FAULTS.lock().unwrap_or_else(PoisonError::into_inner);
    if recent.len() == RECENT {
        recent.pop_front();
    }
    recent.push_back(Record {
        at: chrono::Local::now().to_rfc3339(),
        window: window.to_owned(),
        kind: fault.failure.code(),
        reason,
        exit_code: fault.exit_code,
        process: fault.process.clone(),
        module: fault.module.clone(),
        handling,
        lost_unsaved,
    });
}

/// 诊断包中的 `modules/webview/faults.json`：本次运行最近的 WebView 故障与 WebView2 运行时版本。
pub struct RecentFaults;

impl crate::diagnostics::DiagnosticsModule for RecentFaults {
    const NAME: &'static str = "webview";

    fn collect(&self, files: &mut crate::diagnostics::ModuleFiles) -> Result<(), String> {
        let faults: Vec<Record> = RECENT_FAULTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect();
        files.add_json(
            "faults.json",
            &serde_json::json!({
                "runtimeVersion": tauri::webview_version().ok(),
                "faults": faults,
            }),
        )
    }
}

#[derive(Default)]
struct Status {
    recovery: Recovery,
    watchdog: Watchdog,
    notice: Option<Notice>,
}

/// 一个窗口 WebView 的进程故障处理与心跳监视。
#[derive(Clone)]
pub struct Health(Arc<Inner>);

struct Inner {
    window: WebviewWindow,
    role: Role,
    hwnd: Option<isize>,
    status: Mutex<Status>,
}

/// 各窗口的故障处理，按窗口标签登记，窗口销毁时移除。
#[derive(Default)]
pub struct Healths(Mutex<HashMap<String, Health>>);

impl Healths {
    fn get(&self, label: &str) -> Option<Health> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(label)
            .cloned()
    }

    fn set(&self, label: &str, health: Option<Health>) {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match health {
            Some(health) => map.insert(label.to_owned(), health),
            None => map.remove(label),
        };
    }
}

pub fn attach(window: &WebviewWindow, role: Role) {
    let health = Health(Arc::new(Inner {
        window: window.clone(),
        role,
        hwnd: window.hwnd().ok().map(|hwnd| hwnd.0 as isize),
        status: Mutex::default(),
    }));
    if window.try_state::<Healths>().is_none() {
        window.manage(Healths::default());
    }
    window
        .state::<Healths>()
        .set(window.label(), Some(health.clone()));
    let subscriber = health.clone();
    let subscribed = window.with_webview(move |webview| {
        if let Err(e) = subscriber.subscribe(&webview) {
            tracing::warn!(target: "webview", reason = %e, "无法订阅 WebView 进程故障事件");
        }
    });
    if let Err(e) = subscribed {
        tracing::warn!(target: "webview", reason = %e, "无法订阅 WebView 进程故障事件");
    }
    let closing = health.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            closing.status().recovery.closing = true;
            let window = closing.window();
            window.state::<Healths>().set(window.label(), None);
        }
    });
    let watchdog = health.clone();
    if let Err(e) = std::thread::Builder::new()
        .name("webview-watchdog".into())
        .spawn(move || watchdog.watch())
    {
        tracing::warn!(target: "webview", reason = %e, "无法启动界面心跳监视");
    }
}

impl Health {
    fn status(&self) -> MutexGuard<'_, Status> {
        self.0.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn window(&self) -> &WebviewWindow {
        &self.0.window
    }

    fn subscribe(&self, webview: &PlatformWebview) -> windows_core::Result<()> {
        let health = self.clone();
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                health.failed(read(&args));
            }
            Ok(())
        }));
        let mut token = 0;
        unsafe {
            webview
                .controller()
                .CoreWebView2()?
                .add_ProcessFailed(&handler, &mut token)
        }
    }

    fn label(&self) -> &str {
        self.window().label()
    }

    fn failed(&self, fault: Fault) {
        if self.0.role == Role::Auxiliary
            && fault.failure == Failure::BrowserExited
            && self
                .window()
                .get_webview_window(crate::window_state::MAIN)
                .is_some()
        {
            let lost = self.forget_unsaved();
            self.status().recovery.closing = true;
            record(
                self.label(),
                &fault,
                // i18n-exempt 只写入日志与诊断包
                "运行环境退出，由主窗口询问重启或退出，关闭本窗口".into(),
                lost,
            );
            self.close();
            return;
        }
        let action = self.status().recovery.failed(fault.failure, Instant::now());
        if action == Action::Ignore
            && matches!(
                fault.failure,
                Failure::RenderUnresponsive | Failure::Heartbeat
            )
        {
            tracing::debug!(target: "webview", kind = fault.failure.code(), "界面仍无响应，已在询问用户");
            return;
        }
        let lost = fault.failure.severe() && self.forget_unsaved();
        record(
            self.label(),
            &fault,
            handling(fault.failure, action, self.0.role),
            lost,
        );
        match action {
            Action::Ignore => {}
            Action::Reload(_) => {
                self.prepare_reload(Cause::Crashed, lost);
                if let Err(e) = self.window().reload() {
                    tracing::warn!(target: "webview", reason = %e, "无法重新加载界面");
                }
            }
            Action::Ask(prompt) => self.ask(prompt),
        }
    }

    fn forget_unsaved(&self) -> bool {
        self.window()
            .try_state::<crate::unsaved::Unsaved>()
            .is_some_and(|unsaved| unsaved.forget(self.window()))
    }

    fn prepare_reload(&self, cause: Cause, lost_unsaved: bool) {
        let mut status = self.status();
        status.notice = Some(merge(status.notice, cause, lost_unsaved));
        status.watchdog.reset();
    }

    fn ask(&self, prompt: Prompt) {
        let health = self.clone();
        let spawned = std::thread::Builder::new()
            .name("webview-prompt".into())
            .spawn(move || {
                let choice = health.show(prompt);
                health.answer(prompt, choice);
            });
        if let Err(e) = spawned {
            tracing::warn!(target: "webview", reason = %e, "无法显示界面故障对话框");
        }
    }

    fn show(&self, prompt: Prompt) -> Choice {
        let role = self.0.role;
        let choices: Vec<(Choice, String)> = prompt
            .choices(role)
            .iter()
            .map(|c| (*c, c.label().localized()))
            .collect();
        let labels: Vec<String> = choices.iter().map(|(_, label)| label.clone()).collect();
        let buttons = match labels.as_slice() {
            [a, b] => rfd::MessageButtons::OkCancelCustom(a.clone(), b.clone()),
            [a, b, c] => rfd::MessageButtons::YesNoCancelCustom(a.clone(), b.clone(), c.clone()),
            _ => unreachable!("对话框只有两到三个选项"),
        };
        let result = rfd::MessageDialog::new()
            .set_title(prompt.title().localized())
            .set_description(prompt.text(role).localized())
            .set_level(rfd::MessageLevel::Warning)
            .set_buttons(buttons)
            .set_parent(self.window())
            .show();
        match result {
            rfd::MessageDialogResult::Custom(label) => choices
                .iter()
                .find(|(_, text)| *text == label)
                .map_or(prompt.dismissed(), |(choice, _)| *choice),
            _ => prompt.dismissed(),
        }
    }

    fn answer(&self, prompt: Prompt, choice: Choice) {
        let response = {
            let mut status = self.status();
            let now = Instant::now();
            if choice == Choice::Wait {
                status.watchdog.rearm(now);
            }
            status.recovery.answered(prompt, choice, now)
        };
        tracing::info!(target: "webview", "{}：用户选择{}", prompt.title(), choice.label());
        match response {
            Response::Nothing => {}
            Response::Reload => {
                let lost = self.forget_unsaved();
                self.prepare_reload(Cause::Crashed, lost);
                let navigated = self.entry().and_then(|url| self.window().navigate(url));
                if let Err(e) = navigated {
                    tracing::warn!(target: "webview", reason = %e, "无法重新加载界面");
                }
            }
            Response::Terminate => {
                let lost = self.forget_unsaved();
                self.prepare_reload(Cause::Unresponsive, lost);
                match self.terminate_renderers() {
                    Ok(count) if count > 0 => {
                        tracing::info!(target: "webview", count, "已结束无响应的渲染进程，随后重新加载界面");
                    }
                    outcome => {
                        if let Err(e) = outcome {
                            tracing::warn!(target: "webview", reason = %e, "无法结束渲染进程");
                        }
                        self.status().recovery.terminating = false;
                        if let Err(e) = self.window().reload() {
                            tracing::warn!(target: "webview", reason = %e, "无法重新加载界面");
                        }
                    }
                }
            }
            Response::Restart => {
                crate::logging::flush();
                self.window().app_handle().request_restart();
            }
            Response::Exit => {
                crate::logging::flush();
                self.window().app_handle().exit(0);
            }
            Response::Close => {
                self.forget_unsaved();
                self.close();
            }
        }
    }

    fn close(&self) {
        if let Err(e) = self.window().destroy() {
            tracing::warn!(target: "webview", reason = %e, "无法关闭故障窗口");
        }
    }

    /// 主窗口回到应用入口；辅助窗口的路由与参数在地址的片段中，原样保留。
    fn entry(&self) -> tauri::Result<Url> {
        let mut url = self.window().url()?;
        if self.0.role == Role::Main {
            url.set_fragment(None);
            url.set_query(None);
            url.set_path("/");
        }
        Ok(url)
    }

    fn terminate_renderers(&self) -> Result<usize, String> {
        let (sender, receiver) = mpsc::channel();
        self.window()
            .with_webview(move |webview| {
                let _ =
                    sender.send(renderer_ids(&webview.environment()).map_err(|e| e.to_string()));
            })
            .map_err(|e| e.to_string())?;
        let ids = receiver
            .recv_timeout(Duration::from_secs(5))
            // i18n-exempt 只写入日志
            .map_err(|_| "读取 WebView2 进程列表超时".to_string())??;
        Ok(ids.into_iter().filter(|id| terminate(*id)).count())
    }

    /// 直接查询窗口句柄，不经事件循环：主线程卡住时仍能判定。
    fn shown(&self) -> bool {
        self.0.hwnd.is_none_or(|hwnd| unsafe {
            IsWindowVisible(hwnd as _) != 0 && IsIconic(hwnd as _) == 0
        })
    }

    fn watch(&self) {
        loop {
            std::thread::sleep(TICK);
            let shown = self.shown();
            let silent = {
                let mut status = self.status();
                if status.recovery.closing {
                    return;
                }
                let now = Instant::now();
                status.watchdog.window(shown, now);
                status.watchdog.tick(now)
            };
            let Some(silent) = silent else {
                continue;
            };
            if HEARTBEAT_PROMPTS {
                self.failed(Fault::new(Failure::Heartbeat));
            } else {
                record(
                    self.label(),
                    &Fault::new(Failure::Heartbeat),
                    format!(
                        // i18n-exempt 只写入日志与诊断包
                        "页面已 {} 秒没有心跳。调试版可能停在断点上，只记录不询问",
                        silent.as_secs()
                    ),
                    false,
                );
            }
        }
    }
}

fn read(args: &ICoreWebView2ProcessFailedEventArgs) -> Fault {
    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
    if let Err(e) = unsafe { args.ProcessFailedKind(&mut kind) } {
        tracing::warn!(target: "webview", reason = %e, "无法读取进程故障类型");
        kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
    }
    let mut fault = Fault::new(Failure::from_kind(kind));
    let text = |read: &dyn Fn(&mut PWSTR) -> windows_core::Result<()>| {
        let mut value = PWSTR::null();
        read(&mut value).ok()?;
        Some(take_pwstr(value)).filter(|s| !s.is_empty())
    };
    if let Ok(args) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
        let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
        fault.reason = unsafe { args.Reason(&mut reason) }.ok().map(|_| reason);
        let mut code = 0;
        fault.exit_code = unsafe { args.ExitCode(&mut code) }.ok().map(|_| code);
        fault.process = text(&|value| unsafe { args.ProcessDescription(value) });
    }
    if let Ok(args) = args.cast::<ICoreWebView2ProcessFailedEventArgs3>() {
        fault.module = text(&|value| unsafe { args.FailureSourceModulePath(value) });
    }
    fault
}

fn renderer_ids(environment: &ICoreWebView2Environment) -> windows_core::Result<Vec<u32>> {
    let infos = unsafe {
        environment
            .cast::<ICoreWebView2Environment8>()?
            .GetProcessInfos()?
    };
    let mut count = 0;
    unsafe { infos.Count(&mut count)? };
    let mut ids = Vec::new();
    for index in 0..count {
        let info = unsafe { infos.GetValueAtIndex(index)? };
        let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
        unsafe { info.Kind(&mut kind)? };
        if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER {
            let mut id = 0;
            unsafe { info.ProcessId(&mut id)? };
            ids.push(id as u32);
        }
    }
    Ok(ids)
}

fn terminate(id: u32) -> bool {
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, id);
        if process.is_null() {
            return false;
        }
        let terminated = TerminateProcess(process, 1) != 0;
        CloseHandle(process);
        terminated
    }
}

#[tauri::command]
pub fn webview_heartbeat(window: WebviewWindow, healths: State<'_, Healths>, visible: bool) {
    if let Some(health) = healths.get(window.label()) {
        health.status().watchdog.beat(visible, Instant::now());
    }
}

#[tauri::command]
pub fn webview_recovery_take(window: WebviewWindow, healths: State<'_, Healths>) -> Option<Notice> {
    healths
        .get(window.label())
        .and_then(|health| health.status().notice.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn maps_every_webview2_failure_kind() {
        let cases = [
            (
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
                Failure::BrowserExited,
            ),
            (
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
                Failure::RenderExited,
            ),
            (
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
                Failure::RenderUnresponsive,
            ),
            (
                COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
                Failure::FrameRenderExited,
            ),
            (
                COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
                Failure::Gpu,
            ),
            (
                COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED,
                Failure::Utility,
            ),
            (COREWEBVIEW2_PROCESS_FAILED_KIND(42), Failure::Unknown),
        ];
        for (kind, failure) in cases {
            assert_eq!(Failure::from_kind(kind), failure);
        }
        assert_eq!(
            reason_label(COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED),
            "崩溃"
        );
        assert_eq!(
            reason_label(COREWEBVIEW2_PROCESS_FAILED_REASON(99)),
            "未知原因"
        );
        assert_eq!(exit_code_text(-1073741819), "-1073741819（0xC0000005）");
    }

    #[test]
    fn render_crashes_reload_automatically_until_the_limit() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        for n in 1..=RELOADS_PER_WINDOW {
            assert_eq!(
                recovery.failed(Failure::RenderExited, at(start, n as u64)),
                Action::Reload(n)
            );
        }
        assert_eq!(
            recovery.failed(Failure::RenderExited, at(start, 10)),
            Action::Ask(Prompt::Crashed)
        );
        assert_eq!(
            recovery.failed(Failure::RenderExited, at(start, 11)),
            Action::Ignore,
            "询问期间不再重复处理"
        );
        assert_eq!(
            recovery.answered(Prompt::Crashed, Choice::Reload, at(start, 12)),
            Response::Reload
        );
        assert_eq!(
            recovery.failed(Failure::RenderExited, at(start, 13)),
            Action::Ask(Prompt::Crashed),
            "手动重新加载后立即再崩溃，仍在限额内，再次询问"
        );
    }

    #[test]
    fn old_crashes_leave_the_window() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        for n in 0..RELOADS_PER_WINDOW as u64 {
            recovery.failed(Failure::RenderExited, at(start, n * 10));
        }
        let later = at(start, RELOAD_WINDOW.as_secs());
        assert_eq!(
            recovery.failed(Failure::RenderExited, later),
            Action::Reload(RELOADS_PER_WINDOW),
            "最早的一次已滑出时间窗"
        );
    }

    #[test]
    fn unresponsive_asks_once_and_waiting_silences_for_a_while() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        assert_eq!(
            recovery.failed(Failure::RenderUnresponsive, start),
            Action::Ask(Prompt::Unresponsive)
        );
        assert_eq!(
            recovery.failed(Failure::Heartbeat, at(start, 2)),
            Action::Ignore
        );
        assert_eq!(
            recovery.answered(Prompt::Unresponsive, Choice::Wait, at(start, 5)),
            Response::Nothing
        );
        assert_eq!(
            recovery.failed(Failure::RenderUnresponsive, at(start, 10)),
            Action::Ignore
        );
        let after = at(start, 5 + WAIT_GRACE.as_secs());
        assert_eq!(
            recovery.failed(Failure::Heartbeat, after),
            Action::Ask(Prompt::Unresponsive)
        );
    }

    #[test]
    fn reloading_an_unresponsive_page_terminates_the_renderer_without_using_the_quota() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        for n in 0..RELOADS_PER_WINDOW as u64 {
            recovery.failed(Failure::RenderExited, at(start, n));
        }
        recovery.failed(Failure::RenderUnresponsive, at(start, 5));
        assert_eq!(
            recovery.answered(Prompt::Unresponsive, Choice::Reload, at(start, 6)),
            Response::Terminate
        );
        assert_eq!(
            recovery.failed(Failure::RenderExited, at(start, 7)),
            Action::Reload(0)
        );
        assert_eq!(
            recovery.failed(Failure::RenderExited, at(start, 8)),
            Action::Ask(Prompt::Crashed)
        );
    }

    #[test]
    fn browser_exit_takes_over_and_only_restart_or_exit_remain() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        recovery.failed(Failure::RenderUnresponsive, start);
        assert_eq!(
            recovery.failed(Failure::BrowserExited, at(start, 1)),
            Action::Ask(Prompt::BrowserGone)
        );
        assert_eq!(
            recovery.failed(Failure::BrowserExited, at(start, 1)),
            Action::Ignore
        );
        assert_eq!(
            recovery.failed(Failure::RenderExited, at(start, 2)),
            Action::Ignore
        );
        assert_eq!(
            recovery.answered(Prompt::Unresponsive, Choice::Reload, at(start, 3)),
            Response::Nothing,
            "运行环境退出后，之前对话框的重新加载不再生效"
        );
        assert_eq!(
            recovery.answered(Prompt::BrowserGone, Choice::Restart, at(start, 4)),
            Response::Restart
        );
        assert_eq!(
            recovery.answered(Prompt::BrowserGone, Choice::Exit, at(start, 4)),
            Response::Exit
        );
    }

    #[test]
    fn other_processes_and_closing_windows_need_no_handling() {
        let now = Instant::now();
        let mut recovery = Recovery::default();
        for failure in [
            Failure::Gpu,
            Failure::Utility,
            Failure::FrameRenderExited,
            Failure::Unknown,
        ] {
            assert_eq!(recovery.failed(failure, now), Action::Ignore);
        }
        recovery.closing = true;
        assert_eq!(recovery.failed(Failure::BrowserExited, now), Action::Ignore);
        assert_eq!(recovery.failed(Failure::RenderExited, now), Action::Ignore);
        assert_eq!(
            recovery.answered(Prompt::Crashed, Choice::Exit, now),
            Response::Nothing
        );
    }

    #[test]
    fn dialog_dismissal_picks_the_least_destructive_choice() {
        assert_eq!(Prompt::Crashed.dismissed(), Choice::Reload);
        assert_eq!(Prompt::Unresponsive.dismissed(), Choice::Wait);
        assert_eq!(Prompt::BrowserGone.dismissed(), Choice::Exit);
        for role in [Role::Main, Role::Auxiliary] {
            for prompt in [Prompt::Crashed, Prompt::Unresponsive, Prompt::BrowserGone] {
                assert!(prompt.choices(role).contains(&prompt.dismissed()));
                assert!((2..=3).contains(&prompt.choices(role).len()));
            }
        }
    }

    #[test]
    fn auxiliary_windows_offer_closing_the_window_instead_of_exiting() {
        for prompt in [Prompt::Crashed, Prompt::Unresponsive] {
            let choices = prompt.choices(Role::Auxiliary);
            assert!(choices.contains(&Choice::Close));
            assert!(!choices.contains(&Choice::Exit));
            assert!(
                prompt
                    .text(Role::Auxiliary)
                    .to_string()
                    .contains("关闭此窗口")
            );
            assert!(!prompt.text(Role::Main).to_string().contains("关闭此窗口"));
            assert!(
                prompt
                    .text(Role::Auxiliary)
                    .render("en-US")
                    .contains("close this window")
            );
        }
        let now = Instant::now();
        let mut recovery = Recovery::default();
        for n in 0..=RELOADS_PER_WINDOW as u64 {
            recovery.failed(Failure::RenderExited, at(now, n));
        }
        assert_eq!(
            recovery.answered(Prompt::Crashed, Choice::Close, at(now, 9)),
            Response::Close
        );
        assert_eq!(
            handling(
                Failure::RenderUnresponsive,
                Action::Ask(Prompt::Unresponsive),
                Role::Auxiliary
            ),
            "询问用户等待、重新加载或关闭窗口"
        );
    }

    fn ticking(watchdog: &mut Watchdog, from: Instant, to_seconds: u64) -> Option<Duration> {
        (1..=to_seconds).find_map(|s| watchdog.tick(at(from, s)))
    }

    #[test]
    fn heartbeat_timeout_is_reported_once_while_visible() {
        let start = Instant::now();
        let mut watchdog = Watchdog::default();
        assert_eq!(
            ticking(&mut watchdog, start, 120),
            None,
            "第一次心跳前不判定"
        );
        let start = at(start, 120);
        watchdog.beat(true, start);
        assert_eq!(
            ticking(&mut watchdog, start, HEARTBEAT_TIMEOUT.as_secs() - 1),
            None
        );
        assert_eq!(
            watchdog.tick(at(start, HEARTBEAT_TIMEOUT.as_secs())),
            Some(HEARTBEAT_TIMEOUT)
        );
        assert_eq!(
            watchdog.tick(at(start, HEARTBEAT_TIMEOUT.as_secs() + 1)),
            None,
            "同一次失联只报告一次"
        );
        let resumed = at(start, 100);
        watchdog.tick(resumed);
        watchdog.beat(true, resumed);
        assert!(ticking(&mut watchdog, resumed, 40).is_some());
    }

    #[test]
    fn hidden_pages_are_not_judged() {
        let start = Instant::now();
        let mut watchdog = Watchdog::default();
        watchdog.beat(false, start);
        assert_eq!(ticking(&mut watchdog, start, 300), None);
    }

    #[test]
    fn a_window_hidden_to_the_tray_is_not_judged_and_rearms_when_shown() {
        let start = Instant::now();
        let mut watchdog = Watchdog::default();
        watchdog.beat(true, start);
        watchdog.window(false, start);
        assert_eq!(
            ticking(&mut watchdog, start, 600),
            None,
            "最后一次心跳仍报告可见"
        );
        let shown = at(start, 600);
        watchdog.window(true, shown);
        assert_eq!(
            ticking(&mut watchdog, shown, HEARTBEAT_TIMEOUT.as_secs() - 1),
            None,
            "重新显示后重新计时"
        );
        assert!(
            watchdog
                .tick(at(shown, HEARTBEAT_TIMEOUT.as_secs()))
                .is_some()
        );
    }

    #[test]
    fn suspension_restarts_the_clock() {
        let start = Instant::now();
        let mut watchdog = Watchdog::default();
        watchdog.beat(true, start);
        assert_eq!(ticking(&mut watchdog, start, 20), None);
        let woke = at(start, 20 + 3600);
        assert_eq!(watchdog.tick(woke), None, "休眠或调试器暂停后重新计时");
        assert_eq!(
            ticking(&mut watchdog, woke, HEARTBEAT_TIMEOUT.as_secs() - 1),
            None
        );
        assert!(
            watchdog
                .tick(at(woke, HEARTBEAT_TIMEOUT.as_secs()))
                .is_some()
        );
    }

    #[test]
    fn reload_waits_for_the_new_page_and_wait_rearms() {
        let start = Instant::now();
        let mut watchdog = Watchdog::default();
        watchdog.beat(true, start);
        watchdog.reset();
        assert_eq!(ticking(&mut watchdog, start, 120), None);
        let start = at(start, 120);
        watchdog.beat(true, start);
        assert!(ticking(&mut watchdog, start, 30).is_some());
        let waited = at(start, 30);
        watchdog.rearm(waited);
        assert_eq!(
            ticking(&mut watchdog, waited, HEARTBEAT_TIMEOUT.as_secs() - 1),
            None
        );
        assert!(
            watchdog
                .tick(at(waited, HEARTBEAT_TIMEOUT.as_secs()))
                .is_some()
        );
    }

    #[test]
    fn notices_keep_the_first_reason_and_any_loss() {
        let first = merge(None, Cause::Unresponsive, true);
        assert_eq!(
            merge(Some(first), Cause::Crashed, false),
            Notice {
                reason: Cause::Unresponsive,
                lost_unsaved: true
            }
        );
        assert_eq!(
            serde_json::to_value(merge(None, Cause::Crashed, false)).unwrap(),
            serde_json::json!({ "reason": "crashed", "lostUnsaved": false })
        );
    }

    #[test]
    fn handling_text_names_the_quota() {
        let main = Role::Main;
        assert!(handling(Failure::RenderExited, Action::Reload(2), main).contains("第 2 次"));
        assert!(handling(Failure::Gpu, Action::Ignore, main).contains("自行恢复"));
        assert!(
            handling(Failure::RenderExited, Action::Ask(Prompt::Crashed), main)
                .contains("停止自动重新加载")
        );
    }
}
