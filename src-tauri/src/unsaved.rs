use crate::i18n::{Text, text};
use serde::Serialize;
use std::collections::HashMap;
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

/// 关闭请求的处理结果。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Close {
    /// 主窗口关闭前，先让这些随主窗口关闭、仍有未保存修改的辅助窗口各自询问。
    Followers(Vec<String>),
    Decide(Decision),
}

#[derive(Debug, Default)]
struct Windows {
    slots: HashMap<String, Slot>,
    /// 主窗口的关闭正在等待辅助窗口逐个确认。
    exiting: bool,
}

impl Windows {
    fn dirty_followers(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .slots
            .iter()
            .filter(|(label, slot)| *label != MAIN && slot.follows_main && slot.guard.dirty)
            .map(|(label, _)| label.clone())
            .collect();
        labels.sort();
        labels
    }

    fn request(&mut self, label: &str) -> Close {
        if label == MAIN {
            let followers = self.dirty_followers();
            if !followers.is_empty() {
                self.exiting = true;
                return Close::Followers(followers);
            }
        }
        match self.slots.get_mut(label) {
            Some(slot) => Close::Decide(slot.guard.request()),
            None => Close::Decide(Decision::Allow),
        }
    }

    fn resolve(&mut self, label: &str, id: u64, proceed: bool) -> bool {
        let Some(slot) = self.slots.get_mut(label) else {
            return false;
        };
        let current = slot.guard.pending == Some(id);
        let close = slot.guard.resolve(id, proceed);
        if current && !proceed && label != MAIN {
            self.exiting = false;
        }
        close
    }

    /// 窗口销毁后移除登记。返回主窗口是否可以继续关闭：辅助窗口都已确认或关闭。
    fn destroyed(&mut self, label: &str) -> bool {
        self.slots.remove(label);
        if label == MAIN {
            self.exiting = false;
            return false;
        }
        if self.exiting && self.dirty_followers().is_empty() {
            self.exiting = false;
            return true;
        }
        false
    }
}

/// 各窗口汇报的“有未保存修改”状态与关闭确认流程。
///
/// 每个窗口各自登记、各自询问。关闭辅助窗口只询问该窗口；关闭主窗口时，
/// 随主窗口关闭的辅助窗口中有未保存修改的先逐个询问，全部确认后主窗口再按自己的状态询问。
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

    /// 发起操作的窗口已自行询问过，只检查其他窗口。
    pub fn ensure_others_saved(&self, label: &str) -> Result<(), Text> {
        let others: Vec<String> = self
            .dirty_windows()
            .into_iter()
            .filter(|other| other != label)
            .collect();
        if others.is_empty() {
            Ok(())
        } else {
            Err(text!("unsaved.othersPending"))
        }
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
                let close = state.windows().request(&label);
                match close {
                    Close::Followers(labels) => {
                        api.prevent_close();
                        tracing::info!(windows = ?labels, "关闭主窗口前，先询问有未保存修改的辅助窗口");
                        for label in labels {
                            if let Some(window) = handle.get_webview_window(&label) {
                                close_window(&window);
                            }
                        }
                    }
                    Close::Decide(decision) => state.decide(&handle, api, decision),
                }
            }
            WindowEvent::Destroyed => {
                if state.windows().destroyed(handle.label())
                    && let Some(main) = handle.get_webview_window(MAIN)
                {
                    tracing::info!("辅助窗口均已确认，继续关闭主窗口");
                    close_window(&main);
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
    if state.windows().resolve(window.label(), request, proceed) {
        tracing::info!(window = window.label(), request, "已确认关闭窗口");
        close_window(&window);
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
        assert!(state.ensure_others_saved("aux-note-1").is_ok());
        assert!(state.ensure_others_saved(MAIN).is_err());
        assert_eq!(state.dirty_windows(), ["aux-note-1"]);
        assert!(!state.set_dirty("unknown", true), "未登记的窗口不记录");
    }

    #[test]
    fn closing_an_auxiliary_window_only_asks_that_window() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty(MAIN, true);
        assert_eq!(
            state.windows().request("aux-note-1"),
            Close::Decide(Decision::Allow)
        );
        state.set_dirty("aux-note-1", true);
        assert!(matches!(
            state.windows().request("aux-note-1"),
            Close::Decide(Decision::Ask(_))
        ));
        assert!(!state.windows().exiting);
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
            state.windows().request(MAIN),
            Close::Followers(vec!["aux-note-2".into()]),
            "不随主窗口关闭的窗口不参与"
        );
        let Close::Decide(Decision::Ask(id)) = state.windows().request("aux-note-2") else {
            panic!("辅助窗口应询问自己的界面");
        };
        state.with("aux-note-2", |guard| guard.ack(id));
        assert!(state.windows().resolve("aux-note-2", id, true));
        assert!(!state.windows().destroyed("aux-note-1"), "仍有待确认的窗口");
        state.set_dirty("aux-note-2", false);
        assert!(
            state.windows().destroyed("aux-note-2"),
            "全部确认后继续关闭主窗口"
        );
        assert!(matches!(
            state.windows().request(MAIN),
            Close::Decide(Decision::Ask(_))
        ));
    }

    #[test]
    fn cancelling_in_a_follower_keeps_the_main_window_open() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty("aux-note-1", true);
        assert!(matches!(state.windows().request(MAIN), Close::Followers(_)));
        let Close::Decide(Decision::Ask(id)) = state.windows().request("aux-note-1") else {
            panic!("辅助窗口应询问自己的界面");
        };
        state.with("aux-note-1", |guard| guard.ack(id));
        assert!(!state.windows().resolve("aux-note-1", id, false));
        assert!(!state.windows().exiting);
        assert!(!state.windows().destroyed("aux-other"));
    }

    #[test]
    fn a_destroyed_window_no_longer_counts() {
        let state = registered(&[(MAIN, false), ("aux-note-1", true)]);
        state.set_dirty("aux-note-1", true);
        state.windows().destroyed("aux-note-1");
        assert!(state.ensure_saved().is_ok());
        assert_eq!(
            state.windows().request(MAIN),
            Close::Decide(Decision::Allow)
        );
    }

    #[test]
    fn window_title_carries_a_mark_while_dirty() {
        assert_eq!(titled("Ly Desktop", true), "*Ly Desktop");
        assert_eq!(titled("Ly Desktop", false), "Ly Desktop");
    }
}
