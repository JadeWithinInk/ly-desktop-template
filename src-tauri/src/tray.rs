use crate::autostart::{self, Autostart, Notice};
use crate::i18n::{Text, text};
use crate::settings::{Preferences, Settings};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{
    AppHandle, Manager, Runtime, State, WebviewWindow,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

const TRAY: &str = "main";
const MAIN: &str = crate::window_state::MAIN;
const SHOW: &str = "tray:show";
const QUIT: &str = "tray:quit";
/// 调试版可用此环境变量临时开启能力（如 `tray,autostart`），冒烟测试据此在不改产品配置的情况下覆盖托盘。
pub const FEATURES_VARIABLE: &str = "LY_DESKTOP_TRAY_AUTOSTART";

/// 产品在 `src-tauri/tray-autostart.json` 中开启的能力，构建时内嵌。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Features {
    pub tray: bool,
    pub autostart: bool,
}

impl Features {
    pub fn current() -> Result<Self, Text> {
        Self::resolve(
            include_str!("../tray-autostart.json"),
            cfg!(debug_assertions),
            std::env::var(FEATURES_VARIABLE).ok(),
        )
    }

    fn resolve(bundled: &str, debug: bool, extra: Option<String>) -> Result<Self, Text> {
        let mut features: Self = serde_json::from_str(bundled)
            .map_err(|e| text!("tray.configInvalid", error = e.to_string()))?;
        for name in extra.iter().filter(|_| debug).flat_map(|e| e.split(',')) {
            match name.trim() {
                "tray" => features.tray = true,
                "autostart" => features.autostart = true,
                _ => {}
            }
        }
        Ok(features)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// 隐藏到托盘；`hint` 为真时提示用户应用仍在运行。
    Hide { hint: bool },
    /// 按原流程关闭：有未保存的修改时先询问，随后关闭主窗口。
    Proceed,
    /// 托盘“退出”：所有窗口（含辅助窗口）有未保存的修改时先询问，全部确认后退出应用。
    Quit,
}

/// 主窗口关闭按钮的去向。托盘“退出”经同一关闭流程，因此会询问未保存的修改。
#[derive(Debug, Default)]
pub struct Closing {
    hide: bool,
    quitting: bool,
    hinted: bool,
}

impl Closing {
    pub fn request(&mut self) -> Close {
        if self.quitting {
            Close::Quit
        } else if self.hide {
            Close::Hide {
                hint: !std::mem::replace(&mut self.hinted, true),
            }
        } else {
            Close::Proceed
        }
    }

    pub fn quitting(&self) -> bool {
        self.quitting
    }

    pub fn set_hide(&mut self, hide: bool) {
        self.hide = hide;
    }

    pub fn quit(&mut self) {
        self.quitting = true;
    }

    /// 退出时询问保存，用户选择取消：之后再点关闭仍隐藏到托盘。
    pub fn stay(&mut self) {
        self.quitting = false;
    }
}

type Action = Arc<dyn Fn(&AppHandle) + Send + Sync>;

struct Item {
    id: String,
    text: Text,
    action: Action,
}

pub struct Tray {
    features: Features,
    closing: Mutex<Closing>,
    items: Mutex<Vec<Item>>,
    notice: Mutex<Option<Notice>>,
    autostart: Option<Autostart<autostart::Registry>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tray {
    pub fn closing(&self) -> MutexGuard<'_, Closing> {
        locked(&self.closing)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    tray: bool,
    autostart: bool,
    close_to_tray: bool,
    launch_at_login: bool,
    start_hidden: bool,
    notice: Option<Notice>,
}

/// 自启动拉起且用户选择了“启动时最小化到托盘”时，主窗口以隐藏状态创建。
pub fn starts_hidden(features: Features, settings: &Settings, args: &[String]) -> bool {
    features.tray && features.autostart && settings.start_hidden && autostart::launched(args)
}

fn product_name<R: Runtime>(app: &AppHandle<R>) -> String {
    app.config()
        .product_name
        .clone()
        .unwrap_or_else(|| app.package_info().name.clone())
}

pub fn setup(app: &AppHandle, features: Features) -> Result<(), Text> {
    let settings = app.state::<Preferences>().get();
    let autostart = match features.autostart {
        true => {
            let exe = std::env::current_exe()?;
            let name = autostart::entry_name(&product_name(app), cfg!(debug_assertions));
            Some(Autostart::new(autostart::Registry::user(), name, &exe))
        }
        false => None,
    };
    app.manage(Tray {
        features,
        closing: Mutex::new(Closing {
            hide: features.tray && settings.close_to_tray,
            quitting: false,
            hinted: settings.tray_hint_shown,
        }),
        items: Mutex::default(),
        notice: Mutex::default(),
        autostart,
    });
    if features.autostart
        && let Err(e) = reconcile(app)
    {
        tracing::warn!(reason = %e, "无法读取开机自启动状态");
    }
    if features.tray {
        create(app).map_err(|e| text!("tray.createFailed", error = e.to_string()))?;
    }
    Ok(())
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(
        app,
        SHOW,
        text!("tray.show").localized(),
        true,
        None::<&str>,
    )?)?;
    let tray = app.state::<Tray>();
    let items = locked(&tray.items);
    if !items.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    for item in items.iter() {
        menu.append(&MenuItem::with_id(
            app,
            &item.id,
            item.text.localized(),
            true,
            None::<&str>,
        )?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        QUIT,
        text!("tray.quit").localized(),
        true,
        None::<&str>,
    )?)?;
    Ok(menu)
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(TRAY)
        .tooltip(product_name(app))
        .menu(&menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(chosen)
        .on_tray_icon_event(|icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(icon.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn chosen(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        SHOW => show_main(app),
        QUIT => quit(app),
        id => {
            let action = app.try_state::<Tray>().and_then(|tray| {
                locked(&tray.items)
                    .iter()
                    .find(|item| item.id == id)
                    .map(|item| item.action.clone())
            });
            if let Some(action) = action {
                action(app);
            }
        }
    }
}

/// 在托盘菜单的“显示主窗口”与“退出”之间追加一项，在 `product::setup` 中调用。
/// 文字写成 `text!(...)`，按当前界面语言显示，切换语言后随之更新。
/// 产品未开启托盘时不做任何事。菜单项编号不能重复，也不能以 `tray:` 开头。
#[allow(dead_code)]
pub fn add_menu_item(
    app: &AppHandle,
    id: &str,
    text: Text,
    action: impl Fn(&AppHandle) + Send + Sync + 'static,
) -> Result<(), Text> {
    let Some(tray) = app.try_state::<Tray>() else {
        return Err(text!("tray.notReady"));
    };
    if !tray.features.tray {
        return Ok(());
    }
    {
        let mut items = locked(&tray.items);
        if id.is_empty() || id.starts_with("tray:") || items.iter().any(|item| item.id == id) {
            return Err(text!("tray.itemInvalid", id = id));
        }
        items.push(Item {
            id: id.into(),
            text,
            action: Arc::new(action),
        });
    }
    rebuild(app)
}

fn rebuild(app: &AppHandle) -> Result<(), Text> {
    let icon = app
        .tray_by_id(TRAY)
        .ok_or_else(|| text!("tray.iconMissing"))?;
    menu(app)
        .and_then(|menu| icon.set_menu(Some(menu)))
        .map_err(|e| Text::Raw(e.to_string()))
}

/// 界面语言切换后按新语言重建托盘菜单。
pub fn localize(app: &AppHandle) {
    if app
        .try_state::<Tray>()
        .is_none_or(|tray| !tray.features.tray)
    {
        return;
    }
    if let Err(e) = rebuild(app) {
        tracing::warn!(reason = %e, "无法按新语言更新托盘菜单");
    }
}

pub fn reveal(window: &WebviewWindow) {
    let result = window
        .unminimize()
        .and_then(|_| window.show())
        .and_then(|_| window.set_focus());
    if let Err(e) = result {
        tracing::warn!(reason = %e, "无法显示主窗口");
    }
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        reveal(&window);
        return;
    }
    // 主窗口已关闭、仍有不随主窗口关闭的辅助窗口时重新打开；创建窗口不能在托盘事件的主线程回调中同步进行
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::windowing::reopen_main(&app) {
            tracing::warn!(reason = %e, "无法重新打开主窗口");
        }
    });
}

/// 托盘“退出”：主窗口经关闭流程，先让所有有未保存修改的辅助窗口询问，再询问主窗口，全部确认后退出；
/// 任一窗口取消则应用继续运行。主窗口已关闭时只询问辅助窗口。
fn quit(app: &AppHandle) {
    tracing::info!("从托盘菜单退出");
    let Some(unsaved) = app.try_state::<crate::unsaved::Unsaved>() else {
        app.exit(0);
        return;
    };
    if let Some(tray) = app.try_state::<Tray>() {
        tray.closing().quit();
    }
    let Some(window) = app.get_webview_window(MAIN) else {
        let (app, unsaved) = (app.clone(), unsaved.inner().clone());
        tauri::async_runtime::spawn(async move {
            if unsaved.confirm_auxiliaries(&app).await {
                app.exit(0);
            } else if let Some(tray) = app.try_state::<Tray>() {
                tray.closing().stay();
            }
        });
        return;
    };
    if unsaved.dirty_window(MAIN) {
        reveal(&window);
    }
    if let Err(e) = window.close() {
        tracing::warn!(reason = %e, "无法关闭主窗口，直接退出");
        app.exit(0);
    }
}

/// 关闭按钮把主窗口隐藏到托盘。第一次隐藏时提示应用仍在运行，此后不再提示。
pub fn hide<R: Runtime>(window: &WebviewWindow<R>, hint: bool) {
    if let Err(e) = window.hide() {
        tracing::warn!(reason = %e, "无法隐藏主窗口");
        return;
    }
    tracing::info!("主窗口已隐藏到托盘");
    if !hint {
        return;
    }
    let app = window.app_handle();
    if let Err(e) = app
        .state::<Preferences>()
        .update(|s| s.tray_hint_shown = true)
    {
        tracing::warn!(reason = %e, "无法记录托盘提示已显示");
    }
    let name = product_name(app);
    let shown = std::thread::Builder::new()
        .name("tray-hint".into())
        .spawn(move || {
            rfd::MessageDialog::new()
                .set_title(&name)
                .set_description(text!("tray.hint", name = name.clone()).localized())
                .set_level(rfd::MessageLevel::Info)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
        });
    if let Err(e) = shown {
        tracing::warn!(reason = %e, "无法显示托盘提示");
    }
}

/// 更新程序结束进程前调用：先隐藏托盘图标，避免通知区域残留失效的图标。
pub fn conceal(app: &AppHandle, concealed: bool) {
    if let Some(icon) = app.tray_by_id(TRAY)
        && let Err(e) = icon.set_visible(!concealed)
    {
        tracing::warn!(reason = %e, "无法切换托盘图标");
    }
}

fn reconcile(app: &AppHandle) -> Result<(), Text> {
    let tray = app.state::<Tray>();
    let Some(autostart) = &tray.autostart else {
        return Ok(());
    };
    let preferences = app.state::<Preferences>();
    let wanted = preferences.get().launch_at_login;
    let (actual, notice) = autostart.reconcile(wanted)?;
    if let Some(notice) = notice {
        tracing::info!(
            ?notice,
            actual,
            "开机自启动的实际状态与设置不一致，以实际状态为准"
        );
        preferences.update(|s| s.launch_at_login = actual)?;
        *locked(&tray.notice) = Some(notice);
    }
    Ok(())
}

fn status(tray: &Tray, settings: &Settings) -> Status {
    let features = tray.features;
    Status {
        tray: features.tray,
        autostart: features.autostart,
        close_to_tray: features.tray && settings.close_to_tray,
        launch_at_login: features.autostart && settings.launch_at_login,
        start_hidden: features.tray && features.autostart && settings.start_hidden,
        notice: *locked(&tray.notice),
    }
}

#[tauri::command]
pub fn tray_autostart_status(
    app: AppHandle,
    tray: State<'_, Tray>,
    preferences: State<'_, Preferences>,
) -> Result<Status, Text> {
    reconcile(&app).map_err(|e| text!("tray.readFailed", error = e))?;
    Ok(status(&tray, &preferences.get()))
}

#[tauri::command]
pub fn tray_autostart_set(
    tray: State<'_, Tray>,
    preferences: State<'_, Preferences>,
    close_to_tray: bool,
    launch_at_login: bool,
    start_hidden: bool,
) -> Result<Status, Text> {
    let features = tray.features;
    let launch_at_login = features.autostart && launch_at_login;
    if let Some(autostart) = &tray.autostart {
        autostart
            .set(launch_at_login)
            .map_err(|e| text!("tray.setFailed", error = e))?;
        *locked(&tray.notice) = None;
    }
    let settings = preferences.update(|s| {
        s.close_to_tray = features.tray && close_to_tray;
        s.launch_at_login = launch_at_login;
        s.start_hidden = features.tray && features.autostart && start_hidden;
    })?;
    tray.closing().set_hide(settings.close_to_tray);
    tracing::info!(
        close_to_tray = settings.close_to_tray,
        launch_at_login = settings.launch_at_login,
        start_hidden = settings.start_hidden,
        "托盘与开机自启动设置已更新"
    );
    Ok(status(&tray, &settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_come_from_the_bundled_file_and_debug_builds_may_add_more() {
        let off = r#"{ "tray": false, "autostart": false }"#;
        let none = Features::default();
        assert_eq!(Features::resolve(off, false, None).unwrap(), none);
        assert_eq!(
            Features::resolve(off, false, Some("tray,autostart".into())).unwrap(),
            none,
            "正式版忽略环境变量"
        );
        assert_eq!(
            Features::resolve(off, true, Some(" tray ".into())).unwrap(),
            Features {
                tray: true,
                autostart: false
            }
        );
        assert_eq!(
            Features::resolve(r#"{ "tray": true, "autostart": true }"#, false, None).unwrap(),
            Features {
                tray: true,
                autostart: true
            }
        );
        assert!(Features::resolve(r#"{ "tray": 1 }"#, false, None).is_err());
        assert!(Features::resolve(r#"{ "trays": true }"#, false, None).is_err());
        assert_eq!(
            Features::resolve(include_str!("../tray-autostart.json"), false, None).unwrap(),
            none,
            "模板默认不开启"
        );
    }

    #[test]
    fn closing_hides_once_with_a_hint_and_quit_goes_through_the_normal_close() {
        let mut closing = Closing::default();
        assert_eq!(closing.request(), Close::Proceed, "默认关闭即退出");
        closing.hide = true;
        assert_eq!(closing.request(), Close::Hide { hint: true });
        assert_eq!(closing.request(), Close::Hide { hint: false });
        closing.quit();
        assert_eq!(closing.request(), Close::Quit);
        assert_eq!(closing.request(), Close::Quit, "退出确认期间再次关闭不隐藏");
        closing.stay();
        assert_eq!(closing.request(), Close::Hide { hint: false });
    }

    #[test]
    fn a_hint_already_shown_in_an_earlier_run_is_not_repeated() {
        let mut closing = Closing {
            hide: true,
            hinted: true,
            ..Closing::default()
        };
        assert_eq!(closing.request(), Close::Hide { hint: false });
    }

    #[test]
    fn only_an_autostart_launch_with_the_option_starts_hidden() {
        let both = Features {
            tray: true,
            autostart: true,
        };
        let settings = Settings {
            start_hidden: true,
            ..Settings::default()
        };
        let flag = vec![autostart::FLAG.to_string()];
        assert!(starts_hidden(both, &settings, &flag));
        assert!(
            !starts_hidden(both, &settings, &[]),
            "用户手动启动时显示窗口"
        );
        assert!(!starts_hidden(both, &Settings::default(), &flag));
        assert!(
            !starts_hidden(
                Features {
                    tray: false,
                    autostart: true
                },
                &settings,
                &flag
            ),
            "没有托盘时不能隐藏，否则无法找回窗口"
        );
    }
}
