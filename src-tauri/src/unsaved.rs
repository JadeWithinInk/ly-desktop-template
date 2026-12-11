use crate::i18n::{Text, text};
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::{Emitter, Manager, Runtime, State, WebviewWindow, WindowEvent};

pub const CLOSE_REQUESTED: &str = "window:close-requested";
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

/// 界面汇报的“有未保存修改”状态与主窗口关闭确认流程。
#[derive(Clone, Default)]
pub struct Unsaved(Arc<Inner>);

#[derive(Default)]
struct Inner {
    guard: Mutex<Guard>,
    title: Mutex<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CloseRequest {
    request: u64,
}

impl Unsaved {
    fn guard(&self) -> MutexGuard<'_, Guard> {
        self.0.guard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn dirty(&self) -> bool {
        self.guard().dirty
    }

    /// Rust 侧发起会替换当前项目或丢弃界面状态的操作前调用，界面有未保存修改时拒绝。
    #[allow(dead_code)]
    pub fn ensure_saved(&self) -> Result<(), Text> {
        if self.dirty() {
            Err(text!("unsaved.pending"))
        } else {
            Ok(())
        }
    }

    fn set_dirty(&self, dirty: bool) -> bool {
        let mut guard = self.guard();
        let changed = guard.dirty != dirty;
        guard.dirty = dirty;
        changed
    }

    /// 界面进程崩溃或被重新加载时调用：之前的页面已不存在，它登记的未保存状态与关闭确认一并作废。
    /// 返回崩溃前是否有未保存的修改。
    pub fn forget<R: Runtime>(&self, window: &WebviewWindow<R>) -> bool {
        let dirty = self.guard().forget();
        if dirty {
            self.retitle(window, false);
        }
        dirty
    }

    pub fn attach<R: Runtime>(&self, window: &WebviewWindow<R>) {
        *self.0.title.lock().unwrap_or_else(PoisonError::into_inner) =
            window.title().unwrap_or_default();
        let (state, handle) = (self.clone(), window.clone());
        window.on_window_event(move |event| {
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let decision = state.guard().request();
            match decision {
                Decision::Allow => {}
                Decision::Ask(id) => {
                    if let Err(e) = handle.emit(CLOSE_REQUESTED, CloseRequest { request: id }) {
                        tracing::warn!(reason = %e, "无法通知界面关闭请求，直接关闭");
                        state.guard().expire(id);
                        return;
                    }
                    api.prevent_close();
                    tracing::info!(request = id, "有未保存的修改，关闭窗口前询问界面");
                    let (state, handle) = (state.clone(), handle.clone());
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(ACK_TIMEOUT).await;
                        if state.guard().expire(id) {
                            tracing::warn!(request = id, "界面未应答关闭请求，直接关闭窗口");
                            close(&handle);
                        }
                    });
                }
                Decision::Remind(id) => {
                    api.prevent_close();
                    let _ = handle.set_focus();
                    let _ = handle.emit(CLOSE_REQUESTED, CloseRequest { request: id });
                }
            }
        });
    }

    fn retitle<R: Runtime>(&self, window: &WebviewWindow<R>, dirty: bool) {
        let base = self
            .0
            .title
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Err(e) = window.set_title(&titled(&base, dirty)) {
            tracing::warn!(reason = %e, "无法更新窗口标题");
        }
    }
}

fn close<R: Runtime>(window: &WebviewWindow<R>) {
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
    if state.set_dirty(dirty) {
        tracing::debug!(dirty, "界面未保存状态变化");
        state.retitle(&window, dirty);
    }
}

#[tauri::command]
pub fn window_close_ack(state: State<'_, Unsaved>, request: u64) -> bool {
    state.guard().ack(request)
}

#[tauri::command]
pub async fn window_close_resolve(
    window: WebviewWindow,
    state: State<'_, Unsaved>,
    request: u64,
    proceed: bool,
) -> Result<(), Text> {
    if state.guard().resolve(request, proceed) {
        tracing::info!(request, "已确认关闭窗口");
        close(&window);
    }
    Ok(())
}

pub fn attach_main<R: Runtime>(app: &tauri::AppHandle<R>, state: &Unsaved) {
    match app.get_webview_window("main") {
        Some(window) => state.attach(&window),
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

    #[test]
    fn rust_side_operations_are_refused_while_dirty() {
        let state = Unsaved::default();
        assert!(state.ensure_saved().is_ok());
        assert!(state.set_dirty(true));
        assert!(!state.set_dirty(true));
        assert!(state.ensure_saved().is_err());
        state.set_dirty(false);
        assert!(state.ensure_saved().is_ok());
    }

    #[test]
    fn window_title_carries_a_mark_while_dirty() {
        assert_eq!(titled("Ly Desktop", true), "*Ly Desktop");
        assert_eq!(titled("Ly Desktop", false), "Ly Desktop");
    }
}
