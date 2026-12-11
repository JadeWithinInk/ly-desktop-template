use crate::i18n::text;
use crate::projects::atomic_file;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{
    AppHandle, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};

const LABEL: &str = "main";
const FILE: &str = "window-state.json";
const VERSION: u32 = 1;
const SPAN: u32 = 100_000;
const SLACK: f64 = 16.0;
pub const BROWSER_ARGS_VARIABLE: &str = "LY_DESKTOP_BROWSER_ARGS";
// 与 wry 在未指定浏览器参数时使用的默认值保持一致
const DEFAULT_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

fn browser_args(configured: Option<&str>, debug: bool, extra: Option<String>) -> Option<String> {
    let extra = extra.filter(|_| debug)?;
    let extra = extra.trim();
    if extra.is_empty() {
        return None;
    }
    Some(format!(
        "{} {extra}",
        configured.unwrap_or(DEFAULT_BROWSER_ARGS)
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        self.x as i64 + self.width as i64
    }

    fn bottom(&self) -> i64 {
        self.y as i64 + self.height as i64
    }

    fn area(&self) -> i64 {
        self.width as i64 * self.height as i64
    }

    fn overlap(&self, other: &Rect) -> i64 {
        let width = self.right().min(other.right()) - (self.x as i64).max(other.x as i64);
        let height = self.bottom().min(other.bottom()) - (self.y as i64).max(other.y as i64);
        width.max(0) * height.max(0)
    }

    fn shrink(&self, by: u32) -> Rect {
        let by = by.min(self.width / 2).min(self.height / 2);
        Rect {
            x: self.x + by as i32,
            y: self.y + by as i32,
            width: self.width - 2 * by,
            height: self.height - 2 * by,
        }
    }

    fn clamp_into(&self, area: &Rect) -> Rect {
        let x = (self.x as i64)
            .min(area.right() - self.width as i64)
            .max(area.x as i64);
        let y = (self.y as i64)
            .min(area.bottom() - self.height as i64)
            .max(area.y as i64);
        Rect {
            x: x as i32,
            y: y as i32,
            ..*self
        }
    }

    fn center_in(&self, area: &Rect) -> Rect {
        Rect {
            x: (area.x as i64 + (area.width as i64 - self.width as i64) / 2) as i32,
            y: (area.y as i64 + (area.height as i64 - self.height as i64) / 2) as i32,
            ..*self
        }
        .clamp_into(area)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub bounds: Rect,
    pub work: Rect,
    pub scale: f64,
    pub primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub version: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub maximized: bool,
}

impl Saved {
    fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    pub scale: f64,
    pub maximized: bool,
}

pub fn parse(bytes: &[u8]) -> Result<Saved, String> {
    // i18n-exempt 只写入日志，不显示给用户
    let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("内容无效：{e}"))?;
    match value.get("version").and_then(Value::as_u64) {
        Some(version) if version == VERSION as u64 => {}
        Some(version) => return Err(format!("不认识的版本 {version}")), // i18n-exempt 只写入日志
        None => return Err("缺少版本字段".into()),                      // i18n-exempt 只写入日志
    }
    // i18n-exempt 只写入日志，不显示给用户
    let saved: Saved = serde_json::from_value(value).map_err(|e| format!("内容无效：{e}"))?;
    let plausible = saved.scale.is_finite()
        && (0.25..=16.0).contains(&saved.scale)
        && (1..=SPAN).contains(&saved.width)
        && (1..=SPAN).contains(&saved.height)
        && saved.x.unsigned_abs() <= SPAN
        && saved.y.unsigned_abs() <= SPAN;
    if plausible {
        Ok(saved)
    } else {
        Err("位置、尺寸或缩放超出范围".into()) // i18n-exempt 只写入日志
    }
}

/// 给定当前显示器布局，计算保存状态应恢复到的物理像素矩形（外框位置 + 内容区尺寸）。
pub fn place(saved: &Saved, displays: &[Display], min: MinSize) -> Option<Placement> {
    let primary = displays.iter().find(|d| d.primary).or(displays.first())?;
    let previous = saved.rect();
    let target = displays
        .iter()
        .map(|d| (d, d.bounds.overlap(&previous)))
        .filter(|(_, area)| *area > 0)
        .max_by_key(|(_, area)| *area)
        .map(|(d, _)| d);
    let display = target.unwrap_or(primary);
    let ratio = display.scale / saved.scale;
    let fit = |length: u32, min: f64, room: u32| {
        let length = (length as f64 * ratio).round() as u32;
        length
            .min(room)
            .max((min * display.scale).ceil() as u32)
            .max(1)
    };
    let sized = Rect {
        width: fit(saved.width, min.width, display.work.width),
        height: fit(saved.height, min.height, display.work.height),
        ..previous
    };
    let rect = match target {
        None => sized.center_in(&display.work),
        Some(_) if visible(&sized, displays, display.scale) => sized,
        Some(_) => sized.clamp_into(&display.work),
    };
    Some(Placement {
        rect,
        scale: display.scale,
        maximized: saved.maximized,
    })
}

fn visible(rect: &Rect, displays: &[Display], scale: f64) -> bool {
    let core = rect.shrink((SLACK * scale).round() as u32);
    let covered: i64 = displays.iter().map(|d| d.work.overlap(&core)).sum();
    covered >= core.area()
}

/// `hidden` 为真时只创建不显示（开机自启动且选择了启动时最小化到托盘）。
pub fn open(app: &AppHandle, root: &Path, hidden: bool) -> Result<(), Box<dyn Error>> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == LABEL)
        .cloned()
        .ok_or_else(|| text!("window.mainMissing"))?;
    let path = root.join(FILE);
    let min = MinSize {
        width: config.min_width.unwrap_or(0.0),
        height: config.min_height.unwrap_or(0.0),
    };
    let placement = load(&path).and_then(|saved| place(&saved, &displays(app), min));
    let show = config.visible && !hidden;
    config.visible = show;
    if placement.is_some() {
        config.visible = false;
        config.center = false;
    }
    if let Some(args) = browser_args(
        config.additional_browser_args.as_deref(),
        cfg!(debug_assertions),
        std::env::var(BROWSER_ARGS_VARIABLE).ok(),
    ) {
        config.additional_browser_args = Some(args);
    }
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    crate::webview_health::attach(&window);
    let initial = match placement {
        Some(placement) => {
            apply(&window, placement);
            if show {
                window.show()?;
            }
            Some(Saved {
                version: VERSION,
                x: placement.rect.x,
                y: placement.rect.y,
                width: placement.rect.width,
                height: placement.rect.height,
                scale: placement.scale,
                maximized: placement.maximized,
            })
        }
        None => observe(&window, None),
    };
    track(window, path, initial);
    Ok(())
}

fn apply(window: &WebviewWindow, placement: Placement) {
    let Rect {
        x,
        y,
        width,
        height,
    } = placement.rect;
    let position = PhysicalPosition::new(x, y);
    let applied = window
        .set_position(position)
        .and_then(|_| window.set_size(PhysicalSize::new(width, height)))
        .and_then(|_| window.set_position(position))
        .and_then(|_| {
            if placement.maximized {
                window.maximize()
            } else {
                Ok(())
            }
        });
    if let Err(e) = applied {
        tracing::warn!(reason = %e, "无法恢复窗口位置");
    }
}

fn track(window: WebviewWindow, path: PathBuf, initial: Option<Saved>) {
    let state = Arc::new(Mutex::new(initial));
    let handle = window.clone();
    window.on_window_event(move |event| {
        if !matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::CloseRequested { .. }
        ) {
            return;
        }
        let mut last = state.lock().unwrap_or_else(|e| e.into_inner());
        *last = observe(&handle, *last);
        if let (WindowEvent::CloseRequested { .. }, Some(saved)) = (event, *last)
            && let Err(e) = write(&path, &saved)
        {
            tracing::warn!(file = %path.display(), reason = %e, "无法保存窗口状态");
        }
    });
}

fn observe(window: &WebviewWindow, last: Option<Saved>) -> Option<Saved> {
    let Ok(hwnd) = window.hwnd() else {
        return last;
    };
    if unsafe { IsIconic(hwnd.0) } != 0 {
        return last;
    }
    let maximized = unsafe { IsZoomed(hwnd.0) } != 0;
    let current = (!maximized)
        .then(|| {
            let position = window.outer_position().ok()?;
            let size = window.inner_size().ok()?;
            let scale = window.scale_factor().ok()?;
            Some(Saved {
                version: VERSION,
                x: position.x,
                y: position.y,
                width: size.width,
                height: size.height,
                scale,
                maximized,
            })
        })
        .flatten();
    current.or(last.map(|saved| Saved { maximized, ..saved }))
}

fn displays(app: &AppHandle) -> Vec<Display> {
    let primary = app.primary_monitor().ok().flatten();
    match app.available_monitors() {
        Ok(monitors) => monitors
            .iter()
            .map(|m| display(m, primary.as_ref()))
            .collect(),
        Err(e) => {
            tracing::warn!(reason = %e, "无法获取显示器信息，窗口使用默认位置");
            Vec::new()
        }
    }
}

fn display(monitor: &Monitor, primary: Option<&Monitor>) -> Display {
    let rect = |position: &PhysicalPosition<i32>, size: &PhysicalSize<u32>| Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let bounds = rect(monitor.position(), monitor.size());
    let work = monitor.work_area();
    Display {
        bounds,
        work: rect(&work.position, &work.size),
        scale: monitor.scale_factor(),
        primary: primary.is_some_and(|p| rect(p.position(), p.size()) == bounds),
    }
}

fn load(path: &Path) -> Option<Saved> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(file = %path.display(), reason = %e, "无法读取窗口状态，使用默认位置");
            return None;
        }
    };
    parse(&bytes)
        .inspect_err(|reason| {
            tracing::warn!(file = %path.display(), %reason, "窗口状态无效，使用默认位置");
        })
        .ok()
}

fn write(path: &Path, saved: &Saved) -> io::Result<()> {
    atomic_file(path, |file| {
        serde_json::to_writer_pretty(&mut *file, saved)?;
        file.write_all(b"\n")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: MinSize = MinSize {
        width: 780.0,
        height: 560.0,
    };

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn screen(x: i32, y: i32, width: u32, height: u32, scale: f64, primary: bool) -> Display {
        Display {
            bounds: rect(x, y, width, height),
            work: rect(x, y, width, height - (48.0 * scale) as u32),
            scale,
            primary,
        }
    }

    fn saved(x: i32, y: i32, width: u32, height: u32, scale: f64, maximized: bool) -> Saved {
        Saved {
            version: VERSION,
            x,
            y,
            width,
            height,
            scale,
            maximized,
        }
    }

    fn placed(saved: &Saved, displays: &[Display]) -> Placement {
        place(saved, displays, MIN).expect("应有恢复位置")
    }

    #[test]
    fn extra_browser_arguments_apply_to_debug_builds_only() {
        let extra = || Some(" --remote-debugging-port=0 ".to_string());
        assert_eq!(
            browser_args(None, true, extra()).as_deref(),
            Some(format!("{DEFAULT_BROWSER_ARGS} --remote-debugging-port=0").as_str())
        );
        assert_eq!(
            browser_args(Some("--lang=en"), true, extra()).as_deref(),
            Some("--lang=en --remote-debugging-port=0")
        );
        assert_eq!(browser_args(None, false, extra()), None);
        assert_eq!(browser_args(None, true, Some("  ".into())), None);
        assert_eq!(browser_args(None, true, None), None);
    }

    #[test]
    fn restores_unchanged_when_still_visible() {
        let displays = [screen(0, 0, 1920, 1080, 1.0, true)];
        let state = saved(100, 80, 1216, 800, 1.0, false);
        assert_eq!(
            placed(&state, &displays),
            Placement {
                rect: rect(100, 80, 1216, 800),
                scale: 1.0,
                maximized: false,
            }
        );
    }

    #[test]
    fn keeps_restored_rect_and_flag_for_maximized_windows() {
        let displays = [
            screen(0, 0, 1920, 1080, 1.0, true),
            screen(1920, 0, 2560, 1440, 1.0, false),
        ];
        let state = saved(2100, 200, 1300, 900, 1.0, true);
        let placement = placed(&state, &displays);
        assert_eq!(placement.rect, rect(2100, 200, 1300, 900));
        assert!(placement.maximized);
    }

    #[test]
    fn restores_on_a_secondary_monitor_left_of_the_primary() {
        let displays = [
            screen(0, 0, 1920, 1080, 1.0, true),
            screen(-2560, -200, 2560, 1440, 1.0, false),
        ];
        let state = saved(-2400, -100, 1216, 800, 1.0, false);
        assert_eq!(placed(&state, &displays).rect, rect(-2400, -100, 1216, 800));
    }

    #[test]
    fn centers_on_primary_when_the_saved_monitor_is_gone() {
        let displays = [screen(0, 0, 2560, 1440, 1.5, true)];
        let state = saved(3000, 100, 1216, 800, 1.0, true);
        let placement = placed(&state, &displays);
        let work = displays[0].work;
        assert_eq!(placement.rect.width, 1824);
        assert_eq!(placement.rect.height, 1200);
        assert_eq!(placement.rect.x, (2560 - 1824) / 2);
        assert_eq!(placement.rect.y, (work.height as i32 - 1200) / 2);
        assert_eq!(placement.scale, 1.5);
        assert!(placement.maximized);
    }

    #[test]
    fn scales_size_with_the_monitor_scale_factor() {
        let displays = [screen(0, 0, 3840, 2160, 2.0, true)];
        let state = saved(200, 100, 1216, 800, 1.0, false);
        let placement = placed(&state, &displays);
        assert_eq!(placement.rect, rect(200, 100, 2432, 1600));
        assert_eq!(placement.scale, 2.0);
    }

    #[test]
    fn shrinks_and_pulls_back_into_a_smaller_screen() {
        let displays = [screen(0, 0, 1366, 768, 1.0, true)];
        let state = saved(600, 300, 1800, 1000, 1.0, false);
        let placement = placed(&state, &displays);
        let work = displays[0].work;
        assert_eq!(placement.rect, rect(0, 0, 1366, work.height));
    }

    #[test]
    fn pulls_a_window_dragged_mostly_off_screen_back_into_view() {
        let displays = [screen(0, 0, 1920, 1080, 1.0, true)];
        let state = saved(1500, 600, 1216, 800, 1.0, false);
        let work = displays[0].work;
        assert_eq!(
            placed(&state, &displays).rect,
            rect(1920 - 1216, work.height as i32 - 800, 1216, 800)
        );
    }

    #[test]
    fn tolerates_invisible_borders_of_snapped_windows() {
        let displays = [screen(0, 0, 1920, 1080, 1.0, true)];
        let work = displays[0].work;
        let state = saved(-7, -4, 974, work.height, 1.0, false);
        assert_eq!(
            placed(&state, &displays).rect,
            rect(-7, -4, 974, work.height)
        );
    }

    #[test]
    fn keeps_a_window_spanning_two_aligned_monitors() {
        let displays = [
            screen(0, 0, 1920, 1080, 1.0, true),
            screen(1920, 0, 1920, 1080, 1.0, false),
        ];
        let state = saved(1500, 100, 1216, 800, 1.0, false);
        assert_eq!(placed(&state, &displays).rect, rect(1500, 100, 1216, 800));
    }

    #[test]
    fn moves_into_the_monitor_with_the_largest_overlap_when_spanning_a_gap() {
        let displays = [
            screen(0, 0, 1920, 1080, 1.0, true),
            screen(1920, 0, 1280, 720, 1.0, false),
        ];
        let state = saved(1000, 200, 1216, 800, 1.0, false);
        assert_eq!(
            placed(&state, &displays).rect,
            rect(1920 - 1216, 200, 1216, 800)
        );
    }

    #[test]
    fn respects_the_minimum_size() {
        let displays = [screen(0, 0, 2560, 1440, 1.25, true)];
        let state = saved(100, 100, 400, 300, 1.25, false);
        let placement = placed(&state, &displays);
        assert_eq!(placement.rect.width, 975);
        assert_eq!(placement.rect.height, 700);
    }

    #[test]
    fn minimum_size_wins_over_a_tiny_work_area() {
        let displays = [screen(0, 0, 800, 600, 1.0, true)];
        let state = saved(0, 0, 1216, 800, 1.0, false);
        let placement = placed(&state, &displays);
        assert_eq!(placement.rect, rect(0, 0, 800, 560));
    }

    #[test]
    fn falls_back_to_the_first_monitor_without_a_primary() {
        let displays = [screen(100, 0, 1920, 1080, 1.0, false)];
        let state = saved(-5000, -5000, 1216, 800, 1.0, false);
        let placement = placed(&state, &displays);
        assert_eq!(placement.rect.x, 100 + (1920 - 1216) / 2);
    }

    #[test]
    fn no_monitors_means_default_placement() {
        let state = saved(0, 0, 1216, 800, 1.0, false);
        assert_eq!(place(&state, &[], MIN), None);
    }

    #[test]
    fn parses_a_saved_state() {
        let bytes = br#"{"version":1,"x":-10,"y":20,"width":1216,"height":800,"scale":1.5,"maximized":true}"#;
        assert_eq!(parse(bytes), Ok(saved(-10, 20, 1216, 800, 1.5, true)));
    }

    #[test]
    fn rejects_unknown_versions_and_broken_content() {
        let cases: [&[u8]; 6] = [
            br#"{"version":2,"x":0,"y":0,"width":1,"height":1,"scale":1,"maximized":false}"#,
            br#"{"x":0,"y":0,"width":1,"height":1,"scale":1,"maximized":false}"#,
            br#"{"version":1,"x":0,"y":0,"width":0,"height":1,"scale":1,"maximized":false}"#,
            br#"{"version":1,"x":0,"y":0,"width":1,"height":1,"scale":0,"maximized":false}"#,
            br#"{"version":1,"x":0,"y":"a","width":1,"height":1,"scale":1,"maximized":false}"#,
            b"\xff\xfe not json",
        ];
        for bytes in cases {
            assert!(parse(bytes).is_err(), "{}", String::from_utf8_lossy(bytes));
        }
    }

    #[test]
    fn writes_atomically_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert_eq!(load(&path), None);
        let state = saved(-1920, 40, 1300, 900, 1.25, true);
        write(&path, &state).unwrap();
        assert_eq!(load(&path), Some(state));
        let leftovers = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 1);
    }

    #[test]
    fn a_corrupt_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, b"{\"version\":1,").unwrap();
        assert_eq!(load(&path), None);
        fs::write(&path, br#"{"version":99}"#).unwrap();
        assert_eq!(load(&path), None);
    }
}
