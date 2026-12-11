use crate::i18n::{Text, text};
use std::{
    any::Any,
    backtrace::Backtrace,
    borrow::Cow,
    error::Error,
    panic::{self, PanicHookInfo, UnwindSafe},
    sync::{Mutex, Once},
    time::{Duration, Instant},
};

const SETUP_FAILED: &str = "Failed to setup app: ";
const SETUP_HOOK: &str = "error encountered during setup hook: ";

pub fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            record_panic(info);
            previous(info);
        }));
    });
}

fn payload_text(payload: &(dyn Any + Send)) -> Option<String> {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
}

static SETUP_ERROR: Mutex<Option<Text>> = Mutex::new(None);

/// 记下初始化失败的原因。Tauri 把它转成字符串后 panic，记下的 Text 让启动失败对话框能按当前语言显示。
pub fn remember_setup_error(error: Box<dyn Error>) -> Box<dyn Error> {
    let text = error
        .downcast_ref::<Text>()
        .cloned()
        .unwrap_or_else(|| Text::Raw(error.to_string()));
    *SETUP_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
    error
}

/// 启动过程中的错误：Rust 侧的 Text 保留键与参数，其他错误显示原文。
pub fn error_text(error: Box<dyn Error>) -> Text {
    match error.downcast::<Text>() {
        Ok(text) => *text,
        Err(error) => Text::Raw(error.to_string()),
    }
}

fn record_panic(info: &PanicHookInfo) {
    let thread = std::thread::current();
    let location = info.location().map(ToString::to_string);
    tracing::error!(
        target: "panic",
        "程序崩溃（panic）：{}\n线程：{}（{:?}）\n位置：{}\n回溯：\n{}",
        payload_text(info.payload()).unwrap_or_else(|| "（非文本的 panic 信息）".into()),
        thread.name().unwrap_or("未命名"),
        thread.id(),
        location.as_deref().unwrap_or("未知位置"),
        Backtrace::force_capture(),
    );
    crate::logging::flush();
}

pub struct Failure {
    pub title: Text,
    pub message: Text,
}

pub fn hide_windows() {
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM},
            UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, SW_HIDE, ShowWindow},
        },
        core::BOOL,
    };
    unsafe extern "system" fn hide(window: HWND, _: LPARAM) -> BOOL {
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut owner);
            if owner == std::process::id() {
                ShowWindow(window, SW_HIDE);
            }
        }
        1
    }
    unsafe { EnumWindows(Some(hide), 0) };
}

pub fn guard(run: impl FnOnce() -> Result<(), Text> + UnwindSafe) -> Result<(), Failure> {
    match panic::catch_unwind(run) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(message)) => Err(Failure {
            title: text!("crash.startFailed"),
            message,
        }),
        Err(payload) => {
            let detail = payload_text(payload.as_ref());
            let setup = detail.as_deref().and_then(|t| t.strip_prefix(SETUP_FAILED));
            Err(match setup {
                Some(reason) => Failure {
                    title: text!("crash.startFailed"),
                    message: SETUP_ERROR
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                        .unwrap_or_else(|| {
                            reason.strip_prefix(SETUP_HOOK).unwrap_or(reason).into()
                        }),
                },
                None => {
                    let detail = detail.map_or_else(|| text!("crash.nonTextPanic"), Text::Raw);
                    Failure {
                        title: text!("crash.exited"),
                        message: match crate::logging::active_dir() {
                            Some(dir) => text!(
                                "crash.exitedWithLog",
                                detail = detail,
                                dir = dir.display().to_string(),
                            ),
                            None => detail,
                        },
                    }
                }
            })
        }
    }
}

const WINDOW: Duration = Duration::from_secs(60);
const PER_WINDOW: u32 = 20;
const MAX_MESSAGE: usize = 4 * 1024;
const MAX_STACK: usize = 16 * 1024;
const MAX_ROUTE: usize = 512;

#[derive(Default)]
struct Limiter {
    started: Option<Instant>,
    admitted: u32,
    dropped: u32,
}

#[derive(Debug, PartialEq)]
enum Admission {
    Record { dropped: u32 },
    FirstDropped,
    Dropped,
}

impl Limiter {
    fn admit(&mut self, now: Instant) -> Admission {
        if self
            .started
            .is_none_or(|started| now.duration_since(started) >= WINDOW)
        {
            self.started = Some(now);
            self.admitted = 1;
            return Admission::Record {
                dropped: std::mem::take(&mut self.dropped),
            };
        }
        if self.admitted < PER_WINDOW {
            self.admitted += 1;
            return Admission::Record { dropped: 0 };
        }
        self.dropped += 1;
        if self.dropped == 1 {
            Admission::FirstDropped
        } else {
            Admission::Dropped
        }
    }
}

// i18n-exempt 截断说明只写入日志
fn clip(text: &str, max: usize) -> Cow<'_, str> {
    if text.len() <= max {
        return Cow::Borrowed(text);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Cow::Owned(format!(
        "{}…（已截断，原长 {} 字节）",
        &text[..end],
        text.len()
    ))
}

// i18n-exempt 前端错误类型只写入日志
fn kind_label(kind: &str) -> &'static str {
    match kind {
        "render" => "渲染错误",
        "error" => "未捕获异常",
        "rejection" => "未处理的 Promise 拒绝",
        _ => "错误",
    }
}

fn report(
    limiter: &Mutex<Limiter>,
    now: Instant,
    kind: &str,
    message: &str,
    stack: Option<&str>,
    route: Option<&str>,
) {
    let admission = limiter.lock().unwrap_or_else(|e| e.into_inner()).admit(now);
    match admission {
        Admission::Dropped => {}
        Admission::FirstDropped => tracing::warn!(
            target: "frontend",
            "前端错误过于频繁，{} 秒内的后续错误不再记录",
            WINDOW.as_secs()
        ),
        Admission::Record { dropped } => {
            if dropped > 0 {
                tracing::warn!(target: "frontend", dropped, "上一时段有前端错误因频率限制未记录");
            }
            tracing::error!(
                target: "frontend",
                "前端{}：{}\n路由：{}\n堆栈：\n{}",
                kind_label(kind),
                clip(message, MAX_MESSAGE),
                clip(route.unwrap_or("—"), MAX_ROUTE),
                clip(stack.unwrap_or("—"), MAX_STACK),
            );
        }
    }
}

static LIMITER: Mutex<Limiter> = Mutex::new(Limiter {
    started: None,
    admitted: 0,
    dropped: 0,
});

#[tauri::command]
pub fn log_frontend_error(
    kind: String,
    message: String,
    stack: Option<String>,
    route: Option<String>,
) {
    report(
        &LIMITER,
        Instant::now(),
        &kind,
        &message,
        stack.as_deref(),
        route.as_deref(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io,
        sync::{Arc, Mutex},
    };
    use tracing_subscriber::prelude::*;

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    fn capture(run: impl FnOnce()) -> String {
        let out = Captured::default();
        let writer = out.clone();
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(move || writer.clone()),
        );
        tracing::subscriber::with_default(subscriber, run);
        out.text()
    }

    #[test]
    fn panic_on_current_thread_is_written_to_log_file() {
        use flexi_logger::{Age, Cleanup, Criterion, FileSpec, Naming, writers::FileLogWriter};
        let dir = tempfile::tempdir().unwrap();
        let spec = FileSpec::default()
            .directory(dir.path())
            .basename("desktop")
            .suffix("txt")
            .suppress_timestamp();
        let (writer, handle) = FileLogWriter::builder(spec)
            .append()
            .rotate(
                Criterion::AgeOrSize(Age::Day, 10 * 1024 * 1024),
                Naming::Timestamps,
                Cleanup::Never,
            )
            .try_build_with_handle()
            .unwrap();
        install_panic_hook();
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(move || writer.clone()),
        );
        let caught = tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            panic::catch_unwind(|| panic!("测试中的故意崩溃 42"))
        });
        assert!(caught.is_err());
        drop(handle);
        let text = std::fs::read_to_string(dir.path().join(crate::logging::CURRENT)).unwrap();
        let thread = std::thread::current();
        assert!(text.contains("ERROR panic: 程序崩溃（panic）：测试中的故意崩溃 42"));
        assert!(text.contains(&format!("线程：{}", thread.name().unwrap())));
        assert!(text.contains("位置：src") && text.contains("crash.rs:"));
        assert!(text.contains("回溯："));
    }

    #[test]
    fn panic_in_spawned_task_is_reported_through_the_hook() {
        install_panic_hook();
        let text = capture(|| {
            let dispatch = tracing::dispatcher::get_default(|d| d.clone());
            let joined = std::thread::Builder::new()
                .name("后台任务".into())
                .spawn(move || {
                    tracing::dispatcher::with_default(&dispatch, || {
                        tracing::callsite::rebuild_interest_cache();
                        panic!("后台线程崩溃");
                    })
                })
                .unwrap()
                .join();
            assert!(joined.is_err());
        });
        assert!(text.contains("后台线程崩溃"));
        assert!(text.contains("线程：后台任务"));
    }

    #[test]
    fn setup_failure_panic_becomes_startup_dialog_text() {
        let setup =
            tauri::Error::Setup(Box::<dyn std::error::Error>::from("无法独占数据目录").into());
        let text = format!("{SETUP_FAILED}{setup}");
        let failure = guard(move || panic!("{text}")).err().unwrap();
        assert_eq!(failure.title, text!("crash.startFailed"));
        assert_eq!(failure.message.to_string(), "无法独占数据目录");
        let failure = guard(|| panic!("{SETUP_FAILED}其他原因")).err().unwrap();
        assert_eq!(failure.message.to_string(), "其他原因");
        let failure = guard(|| Err("配置无效".into())).err().unwrap();
        assert_eq!(
            (failure.title, failure.message.to_string()),
            (text!("crash.startFailed"), "配置无效".into())
        );
        let failure = guard(|| panic!("运行中出错")).err().unwrap();
        assert_eq!(failure.title, text!("crash.exited"));
        assert!(failure.message.to_string().starts_with("运行中出错"));
        assert!(failure.message.render("en-US").starts_with("运行中出错"));
        assert!(guard(|| Ok(())).is_ok());
    }

    #[test]
    fn frontend_errors_are_limited_per_window_and_report_dropped_count() {
        let mut limiter = Limiter::default();
        let start = Instant::now();
        for _ in 0..PER_WINDOW {
            assert_eq!(limiter.admit(start), Admission::Record { dropped: 0 });
        }
        assert_eq!(limiter.admit(start), Admission::FirstDropped);
        for _ in 0..4 {
            assert_eq!(limiter.admit(start + WINDOW / 2), Admission::Dropped);
        }
        assert_eq!(
            limiter.admit(start + WINDOW),
            Admission::Record { dropped: 5 }
        );
        assert_eq!(
            limiter.admit(start + WINDOW),
            Admission::Record { dropped: 0 }
        );
    }

    #[test]
    fn frontend_error_fields_are_clipped_and_flood_is_summarised() {
        let limiter = Mutex::new(Limiter::default());
        let now = Instant::now();
        let message = "错".repeat(MAX_MESSAGE);
        let stack = "at render (App.tsx:1:1)\n".repeat(MAX_STACK);
        let text = capture(|| {
            report(
                &limiter,
                now,
                "render",
                &message,
                Some(&stack),
                Some("/about"),
            );
            for _ in 0..100 {
                report(&limiter, now, "error", "循环中的错误", None, None);
            }
        });
        assert!(text.contains("前端渲染错误："));
        assert!(text.contains("路由：/about"));
        assert!(text.contains(&format!("已截断，原长 {} 字节", message.len())));
        assert!(text.contains(&format!("已截断，原长 {} 字节", stack.len())));
        assert!(text.len() < MAX_MESSAGE + MAX_STACK + 20 * 1024);
        assert_eq!(
            text.matches("前端未捕获异常：循环中的错误").count(),
            PER_WINDOW as usize - 1
        );
        assert_eq!(text.matches("前端错误过于频繁").count(), 1);
    }

    #[test]
    fn clip_keeps_char_boundaries() {
        assert_eq!(clip("短文本", 64), "短文本");
        let clipped = clip("一二三", 4);
        assert!(clipped.starts_with("一…"));
    }
}
