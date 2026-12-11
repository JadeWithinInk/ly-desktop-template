use crate::i18n::{Text, text};
use crate::tray::{self, Closing, Tray};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::{Emitter, EventTarget, Manager, Runtime, State, WebviewWindow, WindowEvent};

pub const CLOSE_REQUESTED: &str = "window:close-requested";
const MAIN: &str = crate::window_state::MAIN;
const ACK_TIMEOUT: Duration = Duration::from_secs(3);
const MARK: &str = "*";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Ask(u64),
    Remind(u64),
}

#[derive(Debug, Default)]
struct Guard {
    dirty: bool,
    pending: Option<u64>,
    acked: bool,
    allow: bool,
    next: u64,
}

impl Guard {
    fn request(&mut self) -> Decision {
        if self.allow || !self.dirty {
            self.allow = false;
            self.pending = None;
            return Decision::Allow;
        }
        match self.pending {
            Some(id) if self.acked => Decision::Remind(id),
            Some(_) => {
                self.pending = None;
                Decision::Allow
            }
            None => {
                self.next += 1;
                self.pending = Some(self.next);
                self.acked = false;
                Decision::Ask(self.next)
            }
        }
    }

    fn ack(&mut self, id: u64) -> bool {
        let current = self.pending == Some(id);
        if current {
            self.acked = true;
        }
        current
    }

    fn resolve(&mut self, id: u64, proceed: bool) -> bool {
        if self.pending != Some(id) {
            return false;
        }
        self.pending = None;
        self.acked = false;
        self.allow = proceed;
        proceed
    }

    fn forget(&mut self) -> bool {
        let dirty = self.dirty;
        self.dirty = false;
        self.pending = None;
        self.acked = false;
        self.allow = false;
        dirty
    }

    fn expire(&mut self, id: u64) -> bool {
        if self.pending != Some(id) || self.acked {
            return false;
        }
        self.pending = None;
        self.allow = true;
        true
    }
}

/// 一个窗口登记的未保存状态与关闭确认。
#[derive(Debug, Default)]
struct Slot {
    guard: Guard,
    title: String,
    follows_main: bool,
}

/// 主窗口关闭前要等哪些辅助窗口先询问。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// 关闭主窗口：只等随主窗口关闭的窗口，其余窗口保留。
    Followers,
    /// 退出应用（托盘“退出”、安装更新）：所有辅助窗口都要先确认。
    All,
}

/// 关闭请求的处理结果。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// 开启“关闭时最小化到托盘”：主窗口只隐藏，`hint` 为真时提示应用仍在运行。
    Hide {
        hint: bool,
    },
    /// 主窗口关闭前，先让这些有未保存修改的辅助窗口各自询问并关闭。
    Wait(Vec<String>),
    Decide(Decision),
}

/// 等待的辅助窗口都确认（关闭）之后做什么。
#[derive(Debug)]
enum Then {
    CloseMain,
    Report(tokio::sync::oneshot::Sender<bool>),
}

#[derive(Debug)]
struct Pending {
    waiting: BTreeSet<String>,
    then: Then,
}

#[derive(Debug, Default)]
struct Windows {
    slots: HashMap<String, Slot>,
    /// 正在等待辅助窗口逐个确认。
    exiting: Option<Pending>,
}

impl Windows {
    fn dirty_auxiliaries(&self, scope: Scope) -> Vec<String> {
        let mut labels: Vec<String> = self
            .slots
            .iter()
            .filter(|(label, slot)| {
                *label != MAIN && slot.guard.dirty && (scope == Scope::All || slot.follows_main)
            })
            .map(|(label, _)| label.clone())
            .collect();
        labels.sort();
        labels
    }

    fn wait(&mut self, labels: &[String], then: Then) {
        self.exiting = Some(Pending {
            waiting: labels.iter().cloned().collect(),
            then,
        });
    }

    /// 关闭请求。主窗口按 `scope` 先等辅助窗口；辅助窗口只按自己的状态决定。
    fn request(&mut self, label: &str, scope: Scope) -> Outcome {
        if label == MAIN {
            let waiting = self.dirty_auxiliaries(scope);
            if !waiting.is_empty() {
                self.wait(&waiting, Then::CloseMain);
                return Outcome::Wait(waiting);
            }
        }
        match self.slots.get_mut(label) {
            Some(slot) => Outcome::Decide(slot.guard.request()),
            None => Outcome::Decide(Decision::Allow),
        }
    }

    /// 界面对询问的回答。返回 `None` 表示过期的回答；用户取消时中止正在进行的汇总询问。
    fn resolve(&mut self, label: &str, id: u64, proceed: bool) -> Option<bool> {
        let slot = self.slots.get_mut(label)?;
        if slot.guard.pending != Some(id) {
            return None;
        }
        slot.guard.resolve(id, proceed);
        if !proceed
            && let Some(pending) = self.exiting.take_if(|p| p.waiting.contains(label))
            && let Then::Report(done) = pending.then
        {
            let _ = done.send(false);
        }
        Some(proceed)
    }

    /// 窗口销毁后移除登记。返回主窗口是否可以继续关闭：等待的辅助窗口都已确认或关闭。
    fn destroyed(&mut self, label: &str) -> bool {
        self.slots.remove(label);
        if label == MAIN {
            self.exiting.take_if(|p| matches!(p.then, Then::CloseMain));
            return false;
        }
        let Some(pending) = &mut self.exiting else {
            return false;
        };
        pending.waiting.remove(label);
        if !pending.waiting.is_empty() {
            return false;
        }
        match self.exiting.take().map(|p| p.then) {
            Some(Then::CloseMain) => true,
            Some(Then::Report(done)) => {
                let _ = done.send(true);
                false
            }
            None => false,
        }
    }
}

/// 关闭主窗口的完整决策：开启“关闭时最小化到托盘”时只隐藏，不询问保存（界面与未保存的修改都留在内存中，
/// 辅助窗口保持打开）；托盘“退出”先让所有辅助窗口询问；否则只等随主窗口关闭的辅助窗口。
fn decide(closing: Option<&mut Closing>, windows: &mut Windows, label: &str) -> Outcome {
    if label != MAIN {
        return windows.request(label, Scope::Followers);
    }
    match closing.map(Closing::request) {
        Some(tray::Close::Hide { hint }) => Outcome::Hide { hint },
        Some(tray::Close::Quit) => windows.request(MAIN, Scope::All),
        Some(tray::Close::Proceed) | None => windows.request(MAIN, Scope::Followers),
    }
}

/// 各窗口汇报的“有未保存修改”状态与关闭确认流程。
///
/// 每个窗口各自登记、各自询问。关闭辅助窗口只询问该窗口；关闭主窗口时，
/// 随主窗口关闭的辅助窗口中有未保存修改的先各自询问，全部确认后主窗口再按自己的状态询问。
/// 退出应用（托盘“退出”、安装更新）时，所有有未保存修改的辅助窗口都先询问，任一取消则不退出。
#[derive(Clone, Default)]
pub struct Unsaved(Arc<Mutex<Windows>>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CloseRequest {
    request: u64,
}

impl Unsaved {
    fn windows(&self) -> MutexGuard<'_, Windows> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, label: &str, f: impl FnOnce(&mut Guard) -> T) -> Option<T> {
        self.windows()
            .slots
            .get_mut(label)
            .map(|slot| f(&mut slot.guard))
    }

    /// 任一窗口有未保存的修改。
    pub fn dirty(&self) -> bool {
        self.windows().slots.values().any(|slot| slot.guard.dirty)
    }

    /// 有未保存修改的窗口标签，按名称排序。
    pub fn dirty_windows(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .windows()
            .slots
            .iter()
            .filter(|(_, slot)| slot.guard.dirty)
            .map(|(label, _)| label.clone())
            .collect();
        labels.sort();
        labels
    }

    /// Rust 侧发起会替换当前项目或丢弃界面状态的操作前调用，任一窗口有未保存修改时拒绝。
    #[allow(dead_code)]
    pub fn ensure_saved(&self) -> Result<(), Text> {
        if self.dirty() {
            Err(text!("unsaved.pending"))
        } else {
            Ok(())
        }
    }

    /// 该窗口有未保存的修改。
    pub fn dirty_window(&self, label: &str) -> bool {
        self.windows()
            .slots
            .get(label)
            .is_some_and(|slot| slot.guard.dirty)
    }

    /// 退出应用前（安装更新，或主窗口已关闭时从托盘退出）调用：有未保存修改的辅助窗口各自询问并关闭。
    /// 全部确认后返回 `true`；任一窗口选择取消返回 `false`，已确认的窗口已经关闭。
    /// 主窗口不在其中，由调用方自行询问。
    pub async fn confirm_auxiliaries<R: Runtime>(&self, app: &tauri::AppHandle<R>) -> bool {
        let (labels, done) = {
            let mut windows = self.windows();
            let labels = windows.dirty_auxiliaries(Scope::All);
            if labels.is_empty() {
                return true;
            }
            let (report, done) = tokio::sync::oneshot::channel();
            windows.wait(&labels, Then::Report(report));
            (labels, done)
        };
        tracing::info!(windows = ?labels, "退出应用前，先询问有未保存修改的辅助窗口");
        ask(app, &labels);
        done.await.unwrap_or(false)
    }

    fn set_dirty(&self, label: &str, dirty: bool) -> bool {
        self.with(label, |guard| {
            let changed = guard.dirty != dirty;
            guard.dirty = dirty;
            changed
        })
        .unwrap_or(false)
    }

    /// 界面进程崩溃或被重新加载时调用：之前的页面已不存在，它登记的未保存状态与关闭确认一并作废。
    /// 返回崩溃前是否有未保存的修改。
    pub fn forget<R: Runtime>(&self, window: &WebviewWindow<R>) -> bool {
        let dirty = self.with(window.label(), Guard::forget).unwrap_or(false);
        if dirty {
            self.retitle(window, false);
        }
        dirty
    }

    /// 登记窗口。`follows_main` 表示该窗口随主窗口关闭，关闭主窗口时一并询问。
    pub fn attach<R: Runtime>(&self, window: &WebviewWindow<R>, follows_main: bool) {
        self.windows().slots.insert(
            window.label().to_owned(),
            Slot {
                title: window.title().unwrap_or_default(),
                follows_main,
                ..Slot::default()
            },
        );
        let (state, handle) = (self.clone(), window.clone());
        window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let label = handle.label().to_owned();
                let tray = handle.try_state::<Tray>();
                let outcome = decide(
                    tray.as_ref().map(|t| t.closing()).as_deref_mut(),
                    &mut state.windows(),
                    &label,
                );
                match outcome {
                    Outcome::Hide { hint } => {
                        api.prevent_close();
                        tray::hide(&handle, hint);
                    }
                    Outcome::Wait(labels) => {
                        api.prevent_close();
                        tracing::info!(windows = ?labels, "关闭主窗口前，先询问有未保存修改的辅助窗口");
                        ask(handle.app_handle(), &labels);
                    }
                    Outcome::Decide(decision) => state.decide(&handle, api, decision),
                }
            }
            WindowEvent::Destroyed => {
                let label = handle.label();
                let close_main = state.windows().destroyed(label);
                if close_main && let Some(main) = handle.get_webview_window(MAIN) {
                    tracing::info!("辅助窗口均已确认，继续关闭主窗口");
                    close_window(&main);
                }
                if label == MAIN
                    && handle
                        .try_state::<Tray>()
                        .is_some_and(|tray| tray.closing().quitting())
                {
                    tracing::info!("从托盘退出，主窗口已关闭，退出应用");
                    handle.app_handle().exit(0);
                }
            }
            _ => {}
        });
    }

    fn decide<R: Runtime>(
        &self,
        handle: &WebviewWindow<R>,
        api: &tauri::CloseRequestApi,
        decision: Decision,
    ) {
        let label = handle.label().to_owned();
        match decision {
            Decision::Allow => {}
            Decision::Ask(id) => {
                if let Err(e) = request_close(handle, id) {
                    tracing::warn!(window = label, reason = %e, "无法通知界面关闭请求，直接关闭");
                    self.with(&label, |guard| guard.expire(id));
                    return;
                }
                api.prevent_close();
                tracing::info!(
                    window = label,
                    request = id,
                    "有未保存的修改，关闭窗口前询问界面"
                );
                let (state, handle) = (self.clone(), handle.clone());
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(ACK_TIMEOUT).await;
                    if state.with(&label, |guard| guard.expire(id)) == Some(true) {
                        tracing::warn!(
                            window = label,
                            request = id,
                            "界面未应答关闭请求，直接关闭窗口"
                        );
                        close_window(&handle);
                    }
                });
            }
            Decision::Remind(id) => {
                api.prevent_close();
                let _ = handle.set_focus();
                let _ = request_close(handle, id);
            }
        }
    }

    fn retitle<R: Runtime>(&self, window: &WebviewWindow<R>, dirty: bool) {
        let base = self
            .windows()
            .slots
            .get(window.label())
            .map(|slot| slot.title.clone())
            .unwrap_or_default();
        if let Err(e) = window.set_title(&titled(&base, dirty)) {
            tracing::warn!(reason = %e, "无法更新窗口标题");
        }
    }
}

/// 让这些窗口各自询问：切到前台后发出关闭请求，有未保存修改的窗口由界面询问。
fn ask<R: Runtime>(app: &tauri::AppHandle<R>, labels: &[String]) {
    for label in labels {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window
                .unminimize()
                .and_then(|_| window.show())
                .and_then(|_| window.set_focus());
            close_window(&window);
        }
    }
}

/// 关闭请求只发给对应窗口，其他窗口的界面收不到。
fn request_close<R: Runtime>(window: &WebviewWindow<R>, id: u64) -> tauri::Result<()> {
    window.emit_to(
        EventTarget::webview_window(window.label()),
        CLOSE_REQUESTED,
        CloseRequest { request: id },
    )
}

fn close_window<R: Runtime>(window: &WebviewWindow<R>) {
    if let Err(e) = window.close().or_else(|_| window.destroy()) {
        tracing::warn!(reason = %e, "无法关闭窗口");
    }
}

fn titled(base: &str, dirty: bool) -> String {
    if dirty {
        format!("{MARK}{base}")
    } else {
        base.to_owned()
    }
}

#[tauri::command]
pub fn unsaved_report(window: WebviewWindow, state: State<'_, Unsaved>, dirty: bool) {
    if state.set_dirty(window.label(), dirty) {
        tracing::debug!(window = window.label(), dirty, "界面未保存状态变化");
        state.retitle(&window, dirty);
    }
}

#[tauri::command]
pub fn window_close_ack(window: WebviewWindow, state: State<'_, Unsaved>, request: u64) -> bool {
    state
        .with(window.label(), |guard| guard.ack(request))
        .unwrap_or(false)
}

#[tauri::command]
pub async fn window_close_resolve(
    window: WebviewWindow,
    state: State<'_, Unsaved>,
    request: u64,
    proceed: bool,
) -> Result<(), Text> {
    let resolved = state.windows().resolve(window.label(), request, proceed);
    match resolved {
        Some(true) => {
            tracing::info!(window = window.label(), request, "已确认关闭窗口");
            close_window(&window);
        }
        Some(false) => {
            if let Some(tray) = window.try_state::<Tray>() {
                tray.closing().stay();
            }
        }
        None => {}
    }
    Ok(())
}

pub fn attach_main<R: Runtime>(app: &tauri::AppHandle<R>, state: &Unsaved) {
    match app.get_webview_window(MAIN) {
        Some(window) => state.attach(&window, false),
        None => tracing::warn!("找不到主窗口，关闭时不会询问未保存的修改"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirty() -> Guard {
        Guard {
            dirty: true,
            ..Guard::default()
        }
    }

    #[test]
    fn closes_immediately_without_unsaved_changes() {
        let mut guard = Guard::default();
        assert_eq!(guard.request(), Decision::Allow);
        assert_eq!(guard.request(), Decision::Allow);
    }

    #[test]
    fn asks_once_and_reminds_while_the_prompt_is_shown() {
        let mut guard = dirty();
        let Decision::Ask(id) = guard.request() else {
            panic!("应询问界面");
        };
        assert!(guard.ack(id));
        assert_eq!(guard.request(), Decision::Remind(id));
        assert!(!guard.expire(id));
    }

    #[test]
    fn confirmed_close_passes_once() {
        let mut guard = dirty();
        let Decision::Ask(id) = guard.request() else {
            panic!("应询问界面");
        };
        guard.ack(id);
        assert!(guard.resolve(id, true));
        assert_eq!(guard.request(), Decision::Allow);
        assert!(matches!(guard.request(), Decision::Ask(next) if next > id));
    }

    #[test]
    fn cancelled_close_asks_again_next_time() {
        let mut guard = dirty();
        let Decision::Ask(id) = guard.request() else {
            panic!("应询问界面");
        };
        guard.ack(id);
        assert!(!guard.resolve(id, false));
        assert!(matches!(guard.request(), Decision::Ask(next) if next > id));
    }

    #[test]
    fn unresponsive_interface_does_not_keep_the_window_open() {
        let mut guard = dirty();
        let Decision::Ask(id) = guard.request() else {
            panic!("应询问界面");
        };
        assert!(guard.expire(id));
        assert_eq!(guard.request(), Decision::Allow);

        let Decision::Ask(id) = guard.request() else {
            panic!("应询问界面");
        };
        assert_eq!(guard.request(), Decision::Allow);
        assert!(!guard.ack(id), "超时后迟到的应答不再生效");
        assert!(!guard.resolve(id, true));
    }

    #[test]
    fn a_crashed_interface_no_longer_holds_the_window() {
        let mut guard = dirty();
        let Decision::Ask(id) = guard.request() else {
            panic!("应询问界面");
        };
        assert!(guard.ack(id));
        assert_eq!(guard.request(), Decision::Remind(id));
        assert!(guard.forget());
        assert_eq!(guard.request(), Decision::Allow);
        assert!(!guard.resolve(id, true), "崩溃前页面的应答不再生效");
        assert!(!guard.forget());
    }

    #[test]
    fn stale_answers_are_ignored() {
        let mut guard = dirty();
        let Decision::Ask(first) = guard.request() else {
            panic!("应询问界面");
        };
        guard.ack(first);
        guard.resolve(first, false);
        let Decision::Ask(second) = guard.request() else {
            panic!("应询问界面");
        };
        assert!(!guard.ack(first));
        assert!(!guard.resolve(first, true));
        assert!(guard.ack(second));
    }

    fn registered(windows: &[(&str, bool)]) -> Unsaved {
        let state = Unsaved::default();
        for (label, follows_main) in windows {
            state.windows().slots.insert(
                label.to_string(),
                Slot {
                    follows_main: *follows_main,
                    ..Slot::default()
                },
            );
        }
        state
    }

    fn close(state: &Unsaved, closing: Option<&mut Closing>, label: &str) -> Outcome {
        decide(closing, &mut state.windows(), label)
    }

    /// 窗口界面收到询问后的回答：确认时随后窗口销毁。
    fn answer(state: &Unsaved, label: &str, proceed: bool) -> bool {
        let Outcome::Decide(Decision::Ask(id)) = close(state, None, label) else {
            panic!("{label} 应询问自己的界面");
        };
        state.with(label, |guard| guard.ack(id));
        let resolved = state.windows().resolve(label, id, proceed);
        assert_eq!(resolved, Some(proceed));
        proceed && state.windows().destroyed(label)
    }

    fn tray(hide: bool) -> Closing {
        let mut closing = Closing::default();
        closing.set_hide(hide);
        closing
    }

    #[test]
    fn rust_side_operations_are_refused_while_any_window_is_dirty() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        assert!(state.ensure_saved().is_ok());
        assert!(state.set_dirty(MAIN, true));
        assert!(!state.set_dirty(MAIN, true));
        assert!(state.ensure_saved().is_err());
        state.set_dirty(MAIN, false);
        assert!(state.ensure_saved().is_ok());
        state.set_dirty("aux-note-1", true);
        assert!(state.ensure_saved().is_err());
        assert!(state.dirty_window("aux-note-1"));
        assert!(!state.dirty_window(MAIN));
        assert_eq!(state.dirty_windows(), ["aux-note-1"]);
        assert!(!state.set_dirty("unknown", true), "未登记的窗口不记录");
    }

    #[test]
    fn closing_an_auxiliary_window_only_asks_that_window() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty(MAIN, true);
        assert_eq!(
            close(&state, None, "aux-note-1"),
            Outcome::Decide(Decision::Allow)
        );
        state.set_dirty("aux-note-1", true);
        let mut closing = tray(true);
        assert!(
            matches!(
                close(&state, Some(&mut closing), "aux-note-1"),
                Outcome::Decide(Decision::Ask(_))
            ),
            "辅助窗口不隐藏到托盘"
        );
        assert!(state.windows().exiting.is_none());
        assert_eq!(
            closing.request(),
            tray::Close::Hide { hint: true },
            "关闭辅助窗口不消耗主窗口的首次提示"
        );
    }

    #[test]
    fn closing_the_main_window_asks_dirty_followers_first() {
        let state = registered(&[
            (MAIN, false),
            ("aux-note-1", true),
            ("aux-note-2", true),
            ("aux-tool-1", false),
        ]);
        state.set_dirty("aux-note-2", true);
        state.set_dirty("aux-tool-1", true);
        state.set_dirty(MAIN, true);
        assert_eq!(
            close(&state, None, MAIN),
            Outcome::Wait(vec!["aux-note-2".into()]),
            "不随主窗口关闭的窗口不参与"
        );
        assert!(!state.windows().destroyed("aux-note-1"), "仍有待确认的窗口");
        assert!(
            answer(&state, "aux-note-2", true),
            "全部确认后继续关闭主窗口"
        );
        assert!(matches!(
            close(&state, None, MAIN),
            Outcome::Decide(Decision::Ask(_))
        ));
    }

    #[test]
    fn cancelling_in_a_follower_keeps_the_main_window_open() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true), ("aux-note-2", true)]);
        state.set_dirty("aux-note-1", true);
        state.set_dirty("aux-note-2", true);
        assert!(matches!(close(&state, None, MAIN), Outcome::Wait(_)));
        assert!(!answer(&state, "aux-note-1", false));
        assert!(state.windows().exiting.is_none());
        assert!(
            !answer(&state, "aux-note-2", true),
            "取消之后，其他窗口确认关闭不再触发主窗口关闭"
        );
    }

    #[test]
    fn a_destroyed_window_no_longer_counts() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty("aux-note-1", true);
        state.windows().destroyed("aux-note-1");
        assert!(state.ensure_saved().is_ok());
        assert_eq!(close(&state, None, MAIN), Outcome::Decide(Decision::Allow));
    }

    #[test]
    fn closing_to_the_tray_hides_the_main_window_without_asking_and_keeps_auxiliary_windows() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty(MAIN, true);
        state.set_dirty("aux-note-1", true);
        let mut closing = tray(true);
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Hide { hint: true }
        );
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Hide { hint: false }
        );
        assert!(state.windows().exiting.is_none(), "隐藏不询问辅助窗口");
        assert_eq!(
            state.dirty_windows(),
            ["aux-note-1", MAIN],
            "隐藏不丢弃修改"
        );
    }

    #[test]
    fn without_the_tray_option_closing_asks_or_exits_as_before() {
        let state = registered(&[(MAIN, false)]);
        let mut closing = tray(false);
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Decide(Decision::Allow)
        );
        state.set_dirty(MAIN, true);
        assert!(matches!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Decide(Decision::Ask(_))
        ));
    }

    #[test]
    fn quitting_from_the_tray_asks_every_auxiliary_window_then_the_main_window() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true), ("aux-tool-1", false)]);
        state.set_dirty(MAIN, true);
        state.set_dirty("aux-note-1", true);
        state.set_dirty("aux-tool-1", true);
        let mut closing = tray(true);
        closing.quit();
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Wait(vec!["aux-note-1".into(), "aux-tool-1".into()]),
            "退出应用时不随主窗口关闭的窗口也要先确认"
        );
        assert!(!answer(&state, "aux-note-1", true));
        assert!(answer(&state, "aux-tool-1", true));
        let Outcome::Decide(Decision::Ask(id)) = close(&state, Some(&mut closing), MAIN) else {
            panic!("辅助窗口确认后询问主窗口");
        };
        state.with(MAIN, |guard| guard.ack(id));
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Decide(Decision::Remind(id)),
            "确认期间再次关闭只提醒"
        );
        assert_eq!(state.windows().resolve(MAIN, id, true), Some(true));
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Decide(Decision::Allow)
        );
        assert!(closing.quitting(), "主窗口销毁后据此退出应用");
    }

    #[test]
    fn cancelling_a_tray_quit_in_any_window_keeps_running_and_returns_to_hiding() {
        let state = registered(&[(MAIN, false), ("aux-tool-1", false)]);
        state.set_dirty("aux-tool-1", true);
        let mut closing = tray(true);
        closing.request();
        closing.quit();
        assert!(matches!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Wait(_)
        ));
        assert!(!answer(&state, "aux-tool-1", false));
        assert!(state.windows().exiting.is_none());
        closing.stay();
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Hide { hint: false }
        );

        state.set_dirty("aux-tool-1", false);
        state.set_dirty(MAIN, true);
        closing.quit();
        let Outcome::Decide(Decision::Ask(id)) = close(&state, Some(&mut closing), MAIN) else {
            panic!("托盘退出应询问主窗口");
        };
        assert_eq!(state.windows().resolve(MAIN, id, false), Some(false));
        closing.stay();
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Hide { hint: false }
        );
    }

    #[test]
    fn quitting_from_the_tray_without_changes_exits_directly() {
        let state = registered(&[(MAIN, false), ("aux-tool-1", false)]);
        let mut closing = tray(true);
        closing.quit();
        assert_eq!(
            close(&state, Some(&mut closing), MAIN),
            Outcome::Decide(Decision::Allow)
        );
    }

    #[test]
    fn exiting_for_an_update_waits_for_every_dirty_auxiliary_window() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true), ("aux-tool-1", false)]);
        state.set_dirty(MAIN, true);
        state.set_dirty("aux-note-1", true);
        state.set_dirty("aux-tool-1", true);
        let labels = state.windows().dirty_auxiliaries(Scope::All);
        assert_eq!(labels, ["aux-note-1", "aux-tool-1"], "主窗口由界面自己询问");

        let (report, mut done) = tokio::sync::oneshot::channel();
        state.windows().wait(&labels, Then::Report(report));
        assert!(!answer(&state, "aux-note-1", true));
        assert!(done.try_recv().is_err(), "仍有窗口未确认");
        assert!(!answer(&state, "aux-tool-1", true), "不关闭主窗口");
        assert_eq!(done.try_recv(), Ok(true));

        let state = registered(&[(MAIN, false), ("aux-note-1", true), ("aux-tool-1", false)]);
        state.set_dirty("aux-note-1", true);
        state.set_dirty("aux-tool-1", true);
        let (report, mut done) = tokio::sync::oneshot::channel();
        let labels = state.windows().dirty_auxiliaries(Scope::All);
        state.windows().wait(&labels, Then::Report(report));
        assert!(!answer(&state, "aux-tool-1", false));
        assert_eq!(done.try_recv(), Ok(false), "任一窗口取消即不安装");
    }

    #[test]
    fn stale_answers_do_not_cancel_an_exit() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty("aux-note-1", true);
        assert!(matches!(close(&state, None, MAIN), Outcome::Wait(_)));
        assert_eq!(state.windows().resolve("aux-note-1", 99, false), None);
        assert!(state.windows().exiting.is_some());
    }

    #[test]
    fn window_title_carries_a_mark_while_dirty() {
        assert_eq!(titled("Ly Desktop", true), "*Ly Desktop");
        assert_eq!(titled("Ly Desktop", false), "Ly Desktop");
    }
}
