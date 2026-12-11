use crate::i18n::{Text, text};
use crate::tray::{Close, Closing, Tray};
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
    Hide { hint: bool },
}

/// 关闭主窗口的完整决策：开启“关闭时最小化到托盘”时隐藏且不询问保存（界面与未保存的修改都留在内存中）；
/// 否则（含托盘“退出”）按未保存修改的确认流程关闭。
fn decide(closing: Option<&mut Closing>, guard: &mut Guard) -> Decision {
    match closing.map(Closing::request) {
        Some(Close::Hide { hint }) => Decision::Hide { hint },
        _ => guard.request(),
    }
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
            let tray = handle.try_state::<Tray>();
            let decision = decide(
                tray.as_ref().map(|t| t.closing()).as_deref_mut(),
                &mut state.guard(),
            );
            match decision {
                Decision::Allow => {}
                Decision::Hide { hint } => {
                    api.prevent_close();
                    crate::tray::hide(&handle, hint);
                }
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
    } else if !proceed && let Some(tray) = window.try_state::<Tray>() {
        tray.closing().stay();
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

    fn tray(hinted: bool) -> Closing {
        let mut closing = Closing::default();
        closing.set_hide(true);
        if hinted {
            closing.request();
        }
        closing
    }

    #[test]
    fn closing_to_the_tray_hides_without_asking_even_with_unsaved_changes() {
        let mut guard = dirty();
        let mut closing = tray(false);
        assert_eq!(
            decide(Some(&mut closing), &mut guard),
            Decision::Hide { hint: true }
        );
        assert_eq!(
            decide(Some(&mut closing), &mut guard),
            Decision::Hide { hint: false }
        );
        assert!(guard.dirty, "隐藏不丢弃未保存的修改");
        assert_eq!(guard.pending, None);
    }

    #[test]
    fn without_the_tray_option_closing_asks_or_exits_as_before() {
        let mut closing = Closing::default();
        assert_eq!(
            decide(Some(&mut closing), &mut Guard::default()),
            Decision::Allow
        );
        assert!(matches!(
            decide(Some(&mut closing), &mut dirty()),
            Decision::Ask(_)
        ));
        assert!(matches!(decide(None, &mut dirty()), Decision::Ask(_)));
    }

    #[test]
    fn quitting_from_the_tray_asks_and_a_cancel_returns_to_hiding() {
        let mut guard = dirty();
        let mut closing = tray(true);
        closing.quit();
        let Decision::Ask(id) = decide(Some(&mut closing), &mut guard) else {
            panic!("托盘退出应询问保存");
        };
        guard.ack(id);
        assert_eq!(
            decide(Some(&mut closing), &mut guard),
            Decision::Remind(id),
            "确认期间再次关闭只提醒"
        );
        assert!(!guard.resolve(id, false));
        closing.stay();
        assert_eq!(
            decide(Some(&mut closing), &mut guard),
            Decision::Hide { hint: false }
        );

        closing.quit();
        let Decision::Ask(id) = decide(Some(&mut closing), &mut guard) else {
            panic!("托盘退出应询问保存");
        };
        guard.ack(id);
        assert!(guard.resolve(id, true));
        assert_eq!(decide(Some(&mut closing), &mut guard), Decision::Allow);
    }

    #[test]
    fn quitting_from_the_tray_without_changes_exits_directly() {
        let mut closing = tray(true);
        closing.quit();
        assert_eq!(
            decide(Some(&mut closing), &mut Guard::default()),
            Decision::Allow
        );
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
