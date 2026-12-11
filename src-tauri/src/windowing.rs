//! 辅助窗口：产品登记窗口类型，前端或协议链接按类型和参数打开。默认没有任何类型，不能打开辅助窗口。

use crate::i18n::{Text, text};
use crate::projects::Projects;
use crate::unsaved::Unsaved;
use crate::webview_health::{self, Role};
use crate::window_state::{self, MAIN};
use std::collections::BTreeMap;
use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager, Runtime, State, WebviewUrl, WebviewWindow, WindowEvent};

pub const LABEL_PREFIX: &str = "aux-";
/// 绑定项目的窗口用这个参数传项目编号。
pub const PROJECT: &str = "project";
const MAX_PARAMS: usize = 8;
const MAX_VALUE: usize = 256;
const MAX_WINDOWS: usize = 32;

/// 辅助窗口可以调用的框架命令。其余框架命令（切换和删除项目、改设置、安装更新等）只允许主窗口调用；
/// 产品命令由窗口类型的 `commands` 逐个声明。
pub const AUXILIARY_COMMANDS: &[&str] = &[
    "app_info",
    "get_settings",
    "module_settings_get",
    "project_settings_get",
    "log_frontend_error",
    "tasks_list",
    "unsaved_report",
    "window_close_ack",
    "window_close_resolve",
    "webview_heartbeat",
    "webview_recovery_take",
    "projects_list",
    "window_open",
];

pub type Params = BTreeMap<String, String>;

/// 一类辅助窗口的声明。
#[derive(Clone, Debug, PartialEq)]
pub struct WindowKind {
    name: String,
    route: String,
    title: Text,
    width: f64,
    height: f64,
    min: Option<(f64, f64)>,
    singleton: bool,
    close_with_main: bool,
    project_bound: bool,
    commands: Vec<String>,
}

// 产品不登记辅助窗口时不会用到以下接口
#[allow(dead_code)]
impl WindowKind {
    /// `name` 是窗口类型名，也是窗口标签（`aux-<类型>-<序号>`）和位置记忆的键；
    /// `route` 是前端路由，在 `src/product/windows.tsx` 中登记同一路径的页面；`title` 是系统窗口标题。
    pub fn new(name: &str, route: &str, title: impl Into<Text>) -> Self {
        Self {
            name: name.into(),
            route: route.into(),
            title: title.into(),
            width: 800.0,
            height: 600.0,
            min: None,
            singleton: false,
            close_with_main: true,
            project_bound: false,
            commands: Vec::new(),
        }
    }

    pub fn size(mut self, width: f64, height: f64) -> Self {
        (self.width, self.height) = (width, height);
        self
    }

    pub fn min_size(mut self, width: f64, height: f64) -> Self {
        self.min = Some((width, height));
        self
    }

    /// 单例：同一类型、同一组参数只打开一个窗口，再次打开时切到已有窗口。
    pub fn singleton(mut self, singleton: bool) -> Self {
        self.singleton = singleton;
        self
    }

    /// 默认随主窗口关闭。设为 `false` 时主窗口关闭后该窗口保留，应用继续运行到最后一个窗口关闭。
    pub fn close_with_main(mut self, close: bool) -> Self {
        self.close_with_main = close;
        self
    }

    /// 绑定项目：打开时必须带 `project` 参数且项目存在，项目删除后窗口随之关闭。
    pub fn project_bound(mut self) -> Self {
        self.project_bound = true;
        self
    }

    /// 该窗口可以调用的产品命令。
    pub fn commands(mut self, names: &[&str]) -> Self {
        self.commands = names.iter().map(|n| n.to_string()).collect();
        self
    }

    fn validate(&self) -> Result<(), Text> {
        let name_ok =
            self.name != MAIN && self.name.len() <= 24 && window_state::valid_key(&self.name);
        if !name_ok {
            return Err(text!("windowing.kindInvalid", name = &self.name));
        }
        let route_ok = self.route.len() > 1
            && self.route.len() <= 64
            && self.route.starts_with('/')
            && !self.route.contains("//")
            && self.route.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '/' | '-' | '_')
            });
        if !route_ok {
            return Err(text!(
                "windowing.routeInvalid",
                name = &self.name,
                route = &self.route
            ));
        }
        let title = self.title.to_string();
        if title.trim().is_empty() || title.chars().count() > 100 {
            return Err(text!("windowing.titleInvalid", name = &self.name));
        }
        let length = |v: f64| v.is_finite() && v > 0.0 && v <= 10_000.0;
        let sized = length(self.width)
            && length(self.height)
            && self
                .min
                .is_none_or(|(w, h)| length(w) && length(h) && w <= self.width && h <= self.height);
        if !sized {
            return Err(text!("windowing.sizeInvalid", name = &self.name));
        }
        if let Some(command) = self
            .commands
            .iter()
            .find(|c| c.is_empty() || !c.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        {
            return Err(text!(
                "windowing.commandInvalid",
                name = &self.name,
                command = command
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Opened {
    label: String,
    kind: String,
    params: Params,
}

#[derive(Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
enum Plan {
    Focus(String),
    Create {
        label: String,
        kind: WindowKind,
        title: String,
        url: String,
        cascade: u32,
    },
}

#[derive(Default)]
struct Registry {
    kinds: Vec<WindowKind>,
    opened: Vec<Opened>,
    next: u64,
}

/// 已登记的窗口类型与已打开的辅助窗口。
#[derive(Clone, Default)]
pub struct Windows(Arc<Mutex<Registry>>);

fn valid_params(params: &Params) -> Result<(), Text> {
    if params.len() > MAX_PARAMS {
        return Err(text!("windowing.tooManyParams", max = MAX_PARAMS));
    }
    for (key, value) in params {
        let mut chars = key.chars();
        let key_ok = key.len() <= 32
            && chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && chars.all(|c| c.is_ascii_alphanumeric());
        if !key_ok {
            return Err(text!(
                "windowing.paramNameInvalid",
                name = format!("{key:?}")
            ));
        }
        if value.is_empty()
            || value.chars().count() > MAX_VALUE
            || value.chars().any(char::is_control)
        {
            return Err(text!("windowing.paramValueInvalid", name = key));
        }
    }
    Ok(())
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 辅助窗口加载的地址：路由与参数放在片段中，交给前端的 hash 路由。
fn entry(route: &str, params: &Params) -> String {
    let query: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect();
    if query.is_empty() {
        format!("index.html#{route}")
    } else {
        format!("index.html#{route}?{}", query.join("&"))
    }
}

impl Windows {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 登记窗口类型。类型名或路由无效、重复时返回错误。
    #[allow(dead_code)]
    pub fn register(&self, kind: WindowKind) -> Result<(), Text> {
        kind.validate()?;
        let mut registry = self.registry();
        if registry
            .kinds
            .iter()
            .any(|k| k.name == kind.name || k.route == kind.route)
        {
            return Err(text!("windowing.kindDuplicated", name = &kind.name));
        }
        registry.kinds.push(kind);
        Ok(())
    }

    fn plan(
        &self,
        kind: &str,
        params: Params,
        project_name: impl Fn(&str) -> Option<String>,
    ) -> Result<Plan, Text> {
        valid_params(&params)?;
        let mut registry = self.registry();
        let kind = registry
            .kinds
            .iter()
            .find(|k| k.name == kind)
            .cloned()
            .ok_or_else(|| text!("windowing.kindUnknown", kind = kind))?;
        let mut title = kind.title.localized();
        if kind.project_bound {
            let id = params
                .get(PROJECT)
                .ok_or_else(|| text!("windowing.projectRequired", name = &kind.name))?;
            let name = project_name(id).ok_or_else(|| text!("windowing.projectMissing"))?;
            title = text!(
                "windowing.titleWithProject",
                title = kind.title.clone(),
                project = name
            )
            .localized();
        }
        if kind.singleton
            && let Some(open) = registry
                .opened
                .iter()
                .find(|o| o.kind == kind.name && o.params == params)
        {
            return Ok(Plan::Focus(open.label.clone()));
        }
        if registry.opened.len() >= MAX_WINDOWS {
            return Err(text!("windowing.tooMany", max = MAX_WINDOWS));
        }
        let cascade = registry
            .opened
            .iter()
            .filter(|o| o.kind == kind.name)
            .count() as u32;
        registry.next += 1;
        let label = format!("{LABEL_PREFIX}{}-{}", kind.name, registry.next);
        registry.opened.push(Opened {
            label: label.clone(),
            kind: kind.name.clone(),
            params: params.clone(),
        });
        let url = entry(&kind.route, &params);
        Ok(Plan::Create {
            label,
            kind,
            title,
            url,
            cascade,
        })
    }

    fn forget(&self, label: &str) {
        self.registry().opened.retain(|o| o.label != label);
    }

    fn kind_of(&self, label: &str) -> Option<WindowKind> {
        let registry = self.registry();
        let open = registry.opened.iter().find(|o| o.label == label)?;
        registry.kinds.iter().find(|k| k.name == open.kind).cloned()
    }

    /// 主窗口关闭时一并关闭的窗口。
    fn followers(&self) -> Vec<String> {
        let registry = self.registry();
        registry
            .opened
            .iter()
            .filter(|o| {
                registry
                    .kinds
                    .iter()
                    .any(|k| k.name == o.kind && k.close_with_main)
            })
            .map(|o| o.label.clone())
            .collect()
    }

    /// 绑定到该项目的窗口。
    pub fn bound_to(&self, project: &str) -> Vec<String> {
        let registry = self.registry();
        registry
            .opened
            .iter()
            .filter(|o| {
                o.params.get(PROJECT).is_some_and(|p| p == project)
                    && registry
                        .kinds
                        .iter()
                        .any(|k| k.name == o.kind && k.project_bound)
            })
            .map(|o| o.label.clone())
            .collect()
    }

    fn bound(&self) -> Vec<(String, String)> {
        let registry = self.registry();
        registry
            .opened
            .iter()
            .filter_map(|o| {
                let bound = registry
                    .kinds
                    .iter()
                    .any(|k| k.name == o.kind && k.project_bound);
                let project = o.params.get(PROJECT).filter(|_| bound)?;
                Some((o.label.clone(), project.clone()))
            })
            .collect()
    }

    /// 窗口是否可以调用该命令：主窗口不限，辅助窗口只能调用框架白名单与所属类型声明的产品命令。
    pub fn allows(&self, label: &str, command: &str) -> bool {
        if label == MAIN {
            return true;
        }
        AUXILIARY_COMMANDS.contains(&command)
            || self
                .kind_of(label)
                .is_some_and(|kind| kind.commands.iter().any(|c| c == command))
    }

    /// 打开（或切到已打开的单例）辅助窗口，返回窗口标签。
    pub fn open(&self, app: &AppHandle, kind: &str, params: Params) -> Result<String, Text> {
        let projects = app.state::<Projects>().inner().clone();
        match self.plan(kind, params, |id| projects.name_of(id))? {
            Plan::Focus(label) => {
                if let Some(window) = app.get_webview_window(&label) {
                    focus(&window);
                }
                Ok(label)
            }
            Plan::Create {
                label,
                kind,
                title,
                url,
                cascade,
            } => match self.create(app, &label, &kind, title, url, cascade) {
                Ok(()) => {
                    tracing::info!(window = label, kind = kind.name, "已打开辅助窗口");
                    Ok(label)
                }
                Err(e) => {
                    self.forget(&label);
                    tracing::warn!(kind = kind.name, reason = %e, "无法打开辅助窗口");
                    Err(text!("windowing.createFailed", error = e.to_string()))
                }
            },
        }
    }

    fn create(
        &self,
        app: &AppHandle,
        label: &str,
        kind: &WindowKind,
        title: String,
        url: String,
        cascade: u32,
    ) -> Result<(), Box<dyn Error>> {
        let mut config = window_state::main_config(app)?;
        config.label = label.into();
        config.url = WebviewUrl::App(url.into());
        config.title = title;
        (config.width, config.height) = (kind.width, kind.height);
        config.min_width = kind.min.map(|(w, _)| w);
        config.min_height = kind.min.map(|(_, h)| h);
        (config.x, config.y) = (None, None);
        config.center = true;
        config.maximized = false;
        config.visible = true;
        config.focus = true;
        let window = window_state::build(app, config, &kind.name, cascade)?;
        webview_health::attach(&window, Role::Auxiliary);
        app.state::<Unsaved>().attach(&window, kind.close_with_main);
        let (windows, label) = (self.clone(), label.to_owned());
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                windows.forget(&label);
            }
        });
        Ok(())
    }
}

fn focus<R: Runtime>(window: &WebviewWindow<R>) {
    let result = window
        .unminimize()
        .and_then(|_| window.show())
        .and_then(|_| window.set_focus());
    if let Err(e) = result {
        tracing::warn!(window = window.label(), reason = %e, "无法切换到窗口");
    }
}

/// 在主窗口创建之后调用：登记窗口表，主窗口关闭时关闭随之关闭的辅助窗口，项目删除后关闭绑定它的窗口。
pub fn install(app: &AppHandle) {
    let windows = Windows::default();
    app.manage(windows.clone());
    if let Some(main) = app.get_webview_window(MAIN) {
        follow_main(&main, &windows);
    }
    let (app, mut revisions) = (app.clone(), app.state::<Projects>().revisions());
    tauri::async_runtime::spawn(async move {
        while revisions.changed().await.is_ok() {
            let projects = app.state::<Projects>();
            for (label, project) in windows.bound() {
                if projects.name_of(&project).is_some() {
                    continue;
                }
                tracing::info!(window = label, project, "窗口绑定的项目已删除，关闭窗口");
                if let Some(window) = app.get_webview_window(&label) {
                    app.state::<Unsaved>().forget(&window);
                    if let Err(e) = window.destroy() {
                        tracing::warn!(window = label, reason = %e, "无法关闭窗口");
                    }
                }
            }
        }
    });
}

fn follow_main(main: &WebviewWindow, windows: &Windows) {
    let (windows, app) = (windows.clone(), main.app_handle().clone());
    main.on_window_event(move |event| {
        if !matches!(event, WindowEvent::Destroyed) {
            return;
        }
        for label in windows.followers() {
            if let Some(window) = app.get_webview_window(&label)
                && let Err(e) = window.close()
            {
                tracing::warn!(window = label, reason = %e, "无法随主窗口关闭");
            }
        }
    });
}

/// 主窗口已关闭（仍有不随主窗口关闭的辅助窗口）时重新创建主窗口。须在主线程以外调用。
pub fn reopen_main(app: &AppHandle) -> Result<(), Text> {
    if app.get_webview_window(MAIN).is_some() {
        return Ok(());
    }
    let window = window_state::build(app, window_state::main_config(app)?, MAIN, 0)
        .map_err(|e| Text::Raw(e.to_string()))?;
    webview_health::attach(&window, Role::Main);
    app.state::<Unsaved>().attach(&window, false);
    follow_main(&window, &app.state::<Windows>());
    tracing::info!("已重新打开主窗口");
    Ok(())
}

/// 删除项目前调用：绑定该项目的其他窗口有未保存修改时拒绝，并切到该窗口。
pub fn ensure_project_saved(app: &AppHandle, project: &str, caller: &str) -> Result<(), Text> {
    let (Some(windows), Some(unsaved)) = (app.try_state::<Windows>(), app.try_state::<Unsaved>())
    else {
        return Ok(());
    };
    let dirty = unsaved.dirty_windows();
    let blocking = windows
        .bound_to(project)
        .into_iter()
        .find(|label| label != caller && dirty.contains(label));
    match blocking {
        Some(label) => {
            if let Some(window) = app.get_webview_window(&label) {
                focus(&window);
            }
            Err(text!("windowing.projectUnsaved"))
        }
        None => Ok(()),
    }
}

/// 发起调用的窗口能否执行该命令，在命令分发前检查。
pub fn permits<R: Runtime>(webview: &tauri::Webview<R>, command: &str) -> bool {
    let label = webview.label();
    label == MAIN
        || webview
            .try_state::<Windows>()
            .is_some_and(|windows| windows.allows(label, command))
}

#[tauri::command]
pub async fn window_open(
    app: AppHandle,
    windows: State<'_, Windows>,
    kind: String,
    params: Params,
) -> Result<String, Text> {
    windows.open(&app, &kind, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note() -> WindowKind {
        WindowKind::new("note", "/windows/note", "项目备注")
            .size(560.0, 480.0)
            .min_size(420.0, 320.0)
            .singleton(true)
            .project_bound()
            .commands(&["example_note_load"])
    }

    fn params(pairs: &[(&str, &str)]) -> Params {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn known(id: &str) -> Option<String> {
        (id == "a" || id == "b").then(|| format!("项目 {id}"))
    }

    fn created(plan: Plan) -> (String, String, String, u32) {
        match plan {
            Plan::Create {
                label,
                title,
                url,
                cascade,
                ..
            } => (label, title, url, cascade),
            Plan::Focus(label) => panic!("应新建窗口，而不是切到 {label}"),
        }
    }

    #[test]
    fn kinds_are_validated_and_unique() {
        let windows = Windows::default();
        windows.register(note()).unwrap();
        assert!(windows.register(note()).is_err(), "类型名重复");
        assert!(
            windows
                .register(WindowKind::new("other", "/windows/note", "x"))
                .is_err(),
            "路由重复"
        );
        for kind in [
            WindowKind::new("main", "/windows/main", "主"),
            WindowKind::new("Note", "/windows/a", "备注"),
            WindowKind::new("a", "windows/a", "备注"),
            WindowKind::new("a", "/", "备注"),
            WindowKind::new("a", "/windows//a", "备注"),
            WindowKind::new("a", "/windows/a?x=1", "备注"),
            WindowKind::new("a", "/windows/a", " "),
            WindowKind::new("a", "/windows/a", "备注").size(0.0, 100.0),
            WindowKind::new("a", "/windows/a", "备注")
                .size(400.0, 300.0)
                .min_size(500.0, 100.0),
            WindowKind::new("a", "/windows/a", "备注").commands(&["bad name"]),
        ] {
            assert!(kind.validate().is_err(), "{kind:?}");
        }
    }

    #[test]
    fn singleton_windows_are_reused_per_parameters() {
        let windows = Windows::default();
        windows.register(note()).unwrap();
        let (first, title, url, cascade) = created(
            windows
                .plan("note", params(&[("project", "a")]), known)
                .unwrap(),
        );
        assert_eq!(first, "aux-note-1");
        assert_eq!(title, "项目备注 - 项目 a");
        assert_eq!(url, "index.html#/windows/note?project=a");
        assert_eq!(cascade, 0);
        assert_eq!(
            windows.plan("note", params(&[("project", "a")]), known),
            Ok(Plan::Focus(first.clone()))
        );
        let (second, _, _, cascade) = created(
            windows
                .plan("note", params(&[("project", "b")]), known)
                .unwrap(),
        );
        assert_eq!(second, "aux-note-2");
        assert_eq!(cascade, 1, "同类窗口已打开一个，新窗口错开一级");
        windows.forget(&first);
        let (third, ..) = created(
            windows
                .plan("note", params(&[("project", "a")]), known)
                .unwrap(),
        );
        assert_eq!(third, "aux-note-3", "标签不复用");
    }

    #[test]
    fn non_singleton_windows_open_every_time() {
        let windows = Windows::default();
        windows
            .register(WindowKind::new("viewer", "/windows/viewer", "查看器"))
            .unwrap();
        for n in 1..=3 {
            let (label, title, url, _) =
                created(windows.plan("viewer", Params::new(), known).unwrap());
            assert_eq!(label, format!("aux-viewer-{n}"));
            assert_eq!(title, "查看器");
            assert_eq!(url, "index.html#/windows/viewer");
        }
    }

    #[test]
    fn invalid_requests_are_refused() {
        let windows = Windows::default();
        windows.register(note()).unwrap();
        let refused = |kind: &str, p: Params| windows.plan(kind, p, known).unwrap_err().to_string();
        assert!(refused("missing", Params::new()).contains("没有登记"));
        assert!(refused("note", Params::new()).contains("项目参数"));
        assert!(refused("note", params(&[("project", "gone")])).contains("不存在"));
        assert!(refused("note", params(&[("Project", "a")])).contains("参数名"));
        assert!(refused("note", params(&[("project", "")])).contains("值无效"));
        assert!(refused("note", params(&[("project", "a\nb")])).contains("值无效"));
        assert!(refused("note", params(&[("project", &"x".repeat(257))])).contains("值无效"));
        let many: Params = (0..9).map(|n| (format!("k{n}"), "v".into())).collect();
        assert!(refused("note", many).contains("最多"));
        assert!(windows.registry().opened.is_empty(), "拒绝的请求不占用窗口");
    }

    #[test]
    fn the_number_of_windows_is_limited() {
        let windows = Windows::default();
        windows
            .register(WindowKind::new("viewer", "/windows/viewer", "查看器"))
            .unwrap();
        for _ in 0..MAX_WINDOWS {
            windows.plan("viewer", Params::new(), known).unwrap();
        }
        assert!(windows.plan("viewer", Params::new(), known).is_err());
    }

    #[test]
    fn parameters_are_percent_encoded_into_the_fragment() {
        assert_eq!(
            entry("/windows/x", &params(&[("q", "a b&c=#/中"), ("id", "x-1")])),
            "index.html#/windows/x?id=x-1&q=a%20b%26c%3D%23%2F%E4%B8%AD"
        );
    }

    #[test]
    fn auxiliary_windows_only_call_allowed_commands() {
        let windows = Windows::default();
        windows.register(note()).unwrap();
        windows
            .register(WindowKind::new("viewer", "/windows/viewer", "查看器"))
            .unwrap();
        let (label, ..) = created(
            windows
                .plan("note", params(&[("project", "a")]), known)
                .unwrap(),
        );
        let (viewer, ..) = created(windows.plan("viewer", Params::new(), known).unwrap());
        assert!(windows.allows(MAIN, "projects_delete"));
        assert!(windows.allows(&label, "projects_list"));
        assert!(windows.allows(&label, "example_note_load"));
        assert!(
            !windows.allows(&viewer, "example_note_load"),
            "只放行本类型声明的命令"
        );
        for command in [
            "projects_delete",
            "projects_switch",
            "set_theme",
            "update_install",
            "links_take",
        ] {
            assert!(!windows.allows(&label, command), "{command}");
        }
        assert!(!windows.allows("aux-unknown-9", "example_note_load"));
        assert!(windows.allows("aux-unknown-9", "projects_list"));
    }

    #[test]
    fn followers_and_project_bindings_follow_the_kind() {
        let windows = Windows::default();
        windows.register(note()).unwrap();
        windows
            .register(WindowKind::new("viewer", "/windows/viewer", "查看器").close_with_main(false))
            .unwrap();
        let (a, ..) = created(
            windows
                .plan("note", params(&[("project", "a")]), known)
                .unwrap(),
        );
        let (b, ..) = created(
            windows
                .plan("note", params(&[("project", "b")]), known)
                .unwrap(),
        );
        let (viewer, ..) = created(
            windows
                .plan("viewer", params(&[("project", "a")]), known)
                .unwrap(),
        );
        assert_eq!(windows.followers(), [a.clone(), b.clone()]);
        assert_eq!(
            windows.bound_to("a"),
            vec![a.clone()],
            "未声明绑定项目的窗口不算"
        );
        assert_eq!(windows.bound(), [(a, "a".into()), (b, "b".into())]);
        assert!(!windows.followers().contains(&viewer));
    }
}
