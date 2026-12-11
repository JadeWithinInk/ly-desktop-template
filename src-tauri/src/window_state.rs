use crate::i18n::{Text, text};
use crate::projects::atomic_file;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, utils::config::WindowConfig,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};

pub const MAIN: &str = "main";
const FILE: &str = "window-state.json";
const VERSION: u32 = 2;
const LEGACY_VERSION: u32 = 1;
const MAX_ENTRIES: usize = 64;
const SPAN: u32 = 100_000;
const SLACK: f64 = 16.0;
const CASCADE: f64 = 32.0;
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

    fn plausible(&self) -> bool {
        self.scale.is_finite()
            && (0.25..=16.0).contains(&self.scale)
            && (1..=SPAN).contains(&self.width)
            && (1..=SPAN).contains(&self.height)
            && self.x.unsigned_abs() <= SPAN
            && self.y.unsigned_abs() <= SPAN
    }

    /// 同类窗口已打开时，新窗口按序号错开，避免完全重叠。
    fn cascaded(self, step: u32) -> Self {
        let offset = (CASCADE * self.scale * step as f64).round() as i32;
        Self {
            x: self.x.saturating_add(offset),
            y: self.y.saturating_add(offset),
            ..self
        }
    }
}

/// 窗口状态的键：主窗口为 `main`，辅助窗口为窗口类型名。
pub fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && key.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[derive(Serialize)]
struct Document<'a> {
    version: u32,
    windows: &'a BTreeMap<String, Saved>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    pub scale: f64,
    pub maximized: bool,
}

/// 读取 `window-state.json`。版本 1 只记录主窗口，读入后视为 `main` 一项；
/// 版本 2 按键记录各类窗口，无效的单项丢弃并写入日志，其余照常恢复。
// i18n-exempt 解析失败的原因只写入日志，不显示给用户
pub fn parse(bytes: &[u8]) -> Result<BTreeMap<String, Saved>, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("内容无效：{e}"))?;
    let entry = |value: Value| -> Result<Saved, String> {
        let saved: Saved = serde_json::from_value(value).map_err(|e| format!("内容无效：{e}"))?;
        if saved.plausible() {
            Ok(saved)
        } else {
            Err("位置、尺寸或缩放超出范围".into())
        }
    };
    match value.get("version").and_then(Value::as_u64) {
        Some(version) if version == LEGACY_VERSION as u64 => {
            Ok(BTreeMap::from([(MAIN.to_owned(), entry(value)?)]))
        }
        Some(version) if version == VERSION as u64 => {
            let Some(Value::Object(windows)) = value.get("windows").cloned() else {
                return Err("缺少 windows 字段".into());
            };
            let mut entries = BTreeMap::new();
            for (key, value) in windows {
                if entries.len() == MAX_ENTRIES {
                    tracing::warn!("窗口状态超过 {MAX_ENTRIES} 项，其余忽略");
                    break;
                }
                if !valid_key(&key) {
                    tracing::warn!(key = ?key, "窗口状态的键无效，已忽略");
                    continue;
                }
                match entry(value) {
                    Ok(saved) => {
                        entries.insert(key, saved);
                    }
                    Err(reason) => tracing::warn!(key, %reason, "窗口状态无效，该窗口使用默认位置"),
                }
            }
            Ok(entries)
        }
        Some(version) => Err(format!("不认识的版本 {version}")),
        None => Err("缺少版本字段".into()),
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

/// 各窗口的位置记忆，启动时从 `window-state.json` 读入，窗口关闭时整体写回。
#[derive(Clone)]
pub struct WindowStates(Arc<States>);

struct States {
    path: PathBuf,
    entries: Mutex<BTreeMap<String, Saved>>,
}

impl WindowStates {
    pub fn load(root: &Path) -> Self {
        let path = root.join(FILE);
        let entries = load(&path).unwrap_or_default();
        Self(Arc::new(States {
            path,
            entries: Mutex::new(entries),
        }))
    }

    fn entries(&self) -> MutexGuard<'_, BTreeMap<String, Saved>> {
        self.0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, key: &str) -> Option<Saved> {
        self.entries().get(key).copied()
    }

    fn record(&self, key: &str, saved: Saved) {
        self.entries().insert(key.to_owned(), saved);
    }

    fn persist(&self) {
        let entries = self.entries().clone();
        if let Err(e) = write(&self.0.path, &entries) {
            tracing::warn!(file = %self.0.path.display(), reason = %e, "无法保存窗口状态");
        }
    }
}

pub fn main_config(app: &AppHandle) -> Result<WindowConfig, Text> {
    app.config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
        .ok_or_else(|| text!("window.mainMissing"))
}

/// 登记窗口状态并以隐藏状态创建主窗口，放到记忆的位置后再显示。
/// `hidden` 为真时只创建不显示（开机自启动且选择了启动时最小化到托盘），只影响主窗口。
pub fn open(app: &AppHandle, root: &Path, hidden: bool) -> Result<(), Box<dyn Error>> {
    app.manage(WindowStates::load(root));
    let mut config = main_config(app)?;
    config.visible &= !hidden;
    let window = build(app, config, MAIN, 0)?;
    crate::webview_health::attach(&window, crate::webview_health::Role::Main);
    Ok(())
}

/// 按配置创建窗口并恢复 `key` 记忆的位置与尺寸；`cascade` 为同类窗口已打开的数量。
/// 所有窗口共用主窗口的浏览器参数，WebView2 要求同一数据目录内的环境参数一致。
pub fn build(
    app: &AppHandle,
    mut config: WindowConfig,
    key: &str,
    cascade: u32,
) -> Result<WebviewWindow, Box<dyn Error>> {
    let states = app.state::<WindowStates>().inner().clone();
    let min = MinSize {
        width: config.min_width.unwrap_or(0.0),
        height: config.min_height.unwrap_or(0.0),
    };
    let placement = states
        .get(key)
        .map(|saved| saved.cascaded(cascade))
        .and_then(|saved| place(&saved, &displays(app), min));
    let show = config.visible;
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
    let initial = match placement {
        Some(placement) => {
            apply(&window, placement);
            if show {
                window.show()?;
            }
            Some(Saved {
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
    track(window.clone(), states, key.to_owned(), initial);
    Ok(window)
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

fn track(window: WebviewWindow, states: WindowStates, key: String, initial: Option<Saved>) {
    let last = Arc::new(Mutex::new(initial));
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
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        *last = observe(&handle, *last);
        if let Some(saved) = *last {
            states.record(&key, saved);
        }
        if matches!(event, WindowEvent::CloseRequested { .. }) && last.is_some() {
            states.persist();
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

fn load(path: &Path) -> Option<BTreeMap<String, Saved>> {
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

fn write(path: &Path, windows: &BTreeMap<String, Saved>) -> io::Result<()> {
    atomic_file(path, |file| {
        serde_json::to_writer_pretty(
            &mut *file,
            &Document {
                version: VERSION,
                windows,
            },
        )?;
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

    fn main_only(saved: Saved) -> BTreeMap<String, Saved> {
        BTreeMap::from([(MAIN.to_owned(), saved)])
    }

    #[test]
    fn version_one_is_read_as_the_main_window() {
        let bytes = br#"{"version":1,"x":-10,"y":20,"width":1216,"height":800,"scale":1.5,"maximized":true}"#;
        assert_eq!(
            parse(bytes),
            Ok(main_only(saved(-10, 20, 1216, 800, 1.5, true)))
        );
    }

    #[test]
    fn version_two_keeps_each_window_kind_and_drops_invalid_entries() {
        let bytes = br#"{"version":2,"windows":{
            "main":{"x":0,"y":0,"width":1216,"height":800,"scale":1,"maximized":false},
            "note":{"x":40,"y":60,"width":560,"height":480,"scale":1.25,"maximized":false},
            "broken":{"x":0,"y":0,"width":0,"height":1,"scale":1,"maximized":false},
            "Bad Key":{"x":0,"y":0,"width":1,"height":1,"scale":1,"maximized":false}
        }}"#;
        let windows = parse(bytes).unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows["main"], saved(0, 0, 1216, 800, 1.0, false));
        assert_eq!(windows["note"], saved(40, 60, 560, 480, 1.25, false));
    }

    #[test]
    fn rejects_unknown_versions_and_broken_content() {
        let cases: [&[u8]; 8] = [
            br#"{"version":3,"windows":{}}"#,
            br#"{"version":2,"x":0,"y":0,"width":1,"height":1,"scale":1,"maximized":false}"#,
            br#"{"x":0,"y":0,"width":1,"height":1,"scale":1,"maximized":false}"#,
            br#"{"version":1,"x":0,"y":0,"width":0,"height":1,"scale":1,"maximized":false}"#,
            br#"{"version":1,"x":0,"y":0,"width":1,"height":1,"scale":0,"maximized":false}"#,
            br#"{"version":1,"x":0,"y":"a","width":1,"height":1,"scale":1,"maximized":false}"#,
            br#"{"version":2,"windows":[]}"#,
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
        let mut windows = main_only(saved(-1920, 40, 1300, 900, 1.25, true));
        windows.insert("note".into(), saved(10, 20, 560, 480, 1.0, false));
        write(&path, &windows).unwrap();
        assert_eq!(load(&path), Some(windows));
        let leftovers = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 1);
    }

    #[test]
    fn a_legacy_file_is_migrated_on_the_next_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(
            &path,
            br#"{"version":1,"x":5,"y":6,"width":1216,"height":800,"scale":1,"maximized":false}"#,
        )
        .unwrap();
        let states = WindowStates::load(dir.path());
        assert_eq!(states.get(MAIN), Some(saved(5, 6, 1216, 800, 1.0, false)));
        states.record("note", saved(1, 2, 560, 480, 1.0, false));
        states.persist();
        let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["version"], 2);
        assert_eq!(written["windows"]["main"]["x"], 5);
        assert_eq!(written["windows"]["note"]["width"], 560);
    }

    #[test]
    fn later_windows_of_the_same_kind_are_cascaded() {
        let first = saved(100, 100, 560, 480, 1.5, false);
        assert_eq!(first.cascaded(0), first);
        assert_eq!(first.cascaded(2), saved(196, 196, 560, 480, 1.5, false));
        let displays = [screen(0, 0, 1920, 1080, 1.5, true)];
        let far = saved(1500, 700, 560, 480, 1.5, false).cascaded(3);
        assert!(visible(&placed(&far, &displays).rect, &displays, 1.5));
    }

    #[test]
    fn keys_are_lowercase_names() {
        for key in ["main", "note", "note-2", "a"] {
            assert!(valid_key(key), "{key}");
        }
        for key in ["", "Note", "2note", "note window", "../x", &"a".repeat(33)] {
            assert!(!valid_key(key), "{key}");
        }
    }

    #[test]
    fn a_corrupt_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, b"{\"version\":1,").unwrap();
        assert_eq!(load(&path), None);
        fs::write(&path, br#"{"version":99}"#).unwrap();
        assert_eq!(load(&path), None);
        assert_eq!(WindowStates::load(dir.path()).get(MAIN), None);
    }
}
