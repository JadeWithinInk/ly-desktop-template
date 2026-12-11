//! 协议链接：`<scheme>://<动作>?<参数>`。链接来自启动参数，是不可信输入：
//! 严格解析，只接受登记过的动作与参数，其余忽略并写入日志。默认没有登记任何动作。

use crate::i18n::{Text, text};
use crate::window_state::MAIN;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, Url, WebviewWindow};

pub const RECEIVED: &str = "links:received";
pub const MAX_LENGTH: usize = 2048;
pub const MAX_PER_LAUNCH: usize = 4;
const MAX_PARAMS: usize = 8;
const MAX_PENDING: usize = 16;
const PREVIEW: usize = 120;

pub type Params = BTreeMap<String, String>;

/// 参数取值规则。
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// 编号：1–64 个字母、数字或连字符，例如项目编号。
    Id,
    /// 应用内路由：`/` 开头，小写字母、数字、`/`、`-`，最长 64 字符。界面另按已知页面核对。
    Route,
    /// 文本：1 到给定字符数，不含控制字符。
    Text(usize),
}

impl Rule {
    fn accepts(self, value: &str) -> bool {
        match self {
            Self::Id => {
                (1..=64).contains(&value.len())
                    && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            }
            Self::Route => {
                value.starts_with('/')
                    && value.len() <= 64
                    && !value.contains("//")
                    && value.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '/' | '-')
                    })
            }
            Self::Text(max) => {
                !value.is_empty()
                    && value.chars().count() <= max
                    && !value.chars().any(char::is_control)
            }
        }
    }
}

/// 解析并校验通过的链接。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub action: String,
    pub params: Params,
}

type Handler = Arc<dyn Fn(&AppHandle, &Link) -> Result<(), Text> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Param {
    name: String,
    rule: Rule,
    required: bool,
}

/// 一个允许的动作：名称、参数白名单与处理方式。
#[derive(Clone)]
pub struct LinkAction {
    name: String,
    params: Vec<Param>,
    handler: Option<Handler>,
}

#[allow(dead_code)]
impl LinkAction {
    /// 交给主窗口界面处理的动作，界面在 `src/app/links.tsx` 中实现。
    pub fn interface(name: &str) -> Self {
        Self {
            name: name.into(),
            params: Vec::new(),
            handler: None,
        }
    }

    /// 由 Rust 处理的动作。处理函数在启动或收到转交时调用，返回的错误写入日志。
    pub fn handle(
        name: &str,
        handler: impl Fn(&AppHandle, &Link) -> Result<(), Text> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            params: Vec::new(),
            handler: Some(Arc::new(handler)),
        }
    }

    /// 必填参数。
    pub fn param(mut self, name: &str, rule: Rule) -> Self {
        self.params.push(Param {
            name: name.into(),
            rule,
            required: true,
        });
        self
    }

    /// 可选参数。
    pub fn optional(mut self, name: &str, rule: Rule) -> Self {
        self.params.push(Param {
            name: name.into(),
            rule,
            required: false,
        });
        self
    }

    // i18n-exempt 链接被拒绝的原因只写入日志
    fn check(&self, params: &Params) -> Result<(), String> {
        for (key, value) in params {
            let param = self
                .params
                .iter()
                .find(|p| &p.name == key)
                .ok_or_else(|| format!("动作 {} 不接受参数 {key}", self.name))?;
            if !param.rule.accepts(value) {
                return Err(format!("参数 {key} 的值不符合要求"));
            }
        }
        match self
            .params
            .iter()
            .find(|p| p.required && !params.contains_key(&p.name))
        {
            Some(missing) => Err(format!("缺少参数 {}", missing.name)),
            None => Ok(()),
        }
    }
}

#[allow(dead_code)]
/// 框架内置动作：切换到指定项目。由界面执行，有未保存的修改时先询问。
pub fn open_project() -> LinkAction {
    LinkAction::interface("open-project").param("project", Rule::Id)
}

#[allow(dead_code)]
/// 框架内置动作：在主窗口打开应用内页面，只接受界面已知的页面。
pub fn open_page() -> LinkAction {
    LinkAction::interface("open-page").param("path", Rule::Route)
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    (2..=150).contains(&scheme.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
}

/// 只截取前一段并转义控制字符，避免把超长或伪造换行的输入原样写入日志。
fn preview(raw: &str) -> String {
    let short: String = raw.chars().take(PREVIEW).collect();
    let suffix = if raw.chars().count() > PREVIEW {
        "…"
    } else {
        ""
    };
    format!("{short:?}{suffix}")
}

/// 按语法解析链接，不检查动作是否登记。不是本应用 scheme 的参数返回 `Ok(None)`。
// i18n-exempt 链接被拒绝的原因只写入日志
pub fn parse(scheme: &str, raw: &str) -> Result<Option<Link>, String> {
    let prefix = format!("{scheme}:");
    let ours = raw
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(&prefix));
    if !ours {
        return Ok(None);
    }
    if raw.len() > MAX_LENGTH {
        return Err(format!("链接超过 {MAX_LENGTH} 字节"));
    }
    if !raw.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("链接含有空白、控制字符或未编码的非 ASCII 字符".into());
    }
    let url = Url::parse(raw).map_err(|e| format!("无法解析：{e}"))?;
    if !raw[prefix.len()..].starts_with("//") {
        return Err("链接须为 scheme://动作 形式".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err("链接不能带用户名、密码或端口".into());
    }
    if url.fragment().is_some() {
        return Err("链接不能带片段".into());
    }
    if !matches!(url.path(), "" | "/") {
        return Err("链接不能带路径".into());
    }
    let action = url.host_str().unwrap_or_default().to_owned();
    if !valid_name(&action) {
        return Err("动作名须为小写字母开头的字母、数字或连字符".into());
    }
    let mut params = Params::new();
    for (key, value) in url.query_pairs() {
        if params.len() == MAX_PARAMS {
            return Err(format!("参数最多 {MAX_PARAMS} 个"));
        }
        if params.insert(key.to_string(), value.to_string()).is_some() {
            return Err(format!("参数 {key} 重复"));
        }
    }
    Ok(Some(Link { action, params }))
}

enum Accepted {
    Interface(Link),
    Rust(Link, Handler),
}

#[derive(Default)]
struct Inner {
    scheme: Option<String>,
    actions: Mutex<Vec<LinkAction>>,
    pending: Mutex<Vec<Link>>,
}

/// 本应用的 scheme、允许的动作与等待界面取走的链接。
#[derive(Clone, Default)]
pub struct Links(Arc<Inner>);

impl Links {
    /// 从编译时内嵌的 `tauri.conf.json` 读取 `plugins.deep-link.desktop` 的第一个 scheme。
    /// 未配置时协议链接关闭，启动参数中的链接全部忽略。
    pub fn from_config(config: &tauri::Config) -> Result<Self, Text> {
        let desktop = config
            .plugins
            .0
            .get("deep-link")
            .and_then(|plugin| plugin.get("desktop"));
        let first = |value: &serde_json::Value| {
            value
                .get("schemes")
                .and_then(|s| s.get(0))
                .and_then(|s| s.as_str())
                .map(str::to_owned)
        };
        let scheme = match desktop {
            None => None,
            Some(value) if value.is_array() => value.get(0).and_then(first),
            Some(value) => first(value),
        };
        if let Some(scheme) = &scheme
            && !valid_scheme(scheme)
        {
            return Err(text!("links.schemeInvalid", scheme = scheme));
        }
        Ok(Self(Arc::new(Inner {
            scheme,
            ..Inner::default()
        })))
    }

    #[cfg(test)]
    fn with_scheme(scheme: &str) -> Self {
        Self(Arc::new(Inner {
            scheme: Some(scheme.into()),
            ..Inner::default()
        }))
    }

    pub fn scheme(&self) -> Option<&str> {
        self.0.scheme.as_deref()
    }

    fn actions(&self) -> MutexGuard<'_, Vec<LinkAction>> {
        self.0
            .actions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn pending(&self) -> MutexGuard<'_, Vec<Link>> {
        self.0
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 登记允许的动作。名称无效或重复时返回错误。
    #[allow(dead_code)]
    pub fn register(&self, action: LinkAction) -> Result<(), Text> {
        if !valid_name(&action.name) {
            return Err(text!("links.actionInvalid", name = &action.name));
        }
        if let Some(param) = action.params.iter().find(|p| !valid_param(&p.name)) {
            return Err(text!(
                "links.paramInvalid",
                action = &action.name,
                name = &param.name
            ));
        }
        let mut actions = self.actions();
        if actions.iter().any(|a| a.name == action.name) {
            return Err(text!("links.actionDuplicated", name = &action.name));
        }
        actions.push(action);
        Ok(())
    }

    // i18n-exempt 链接被拒绝的原因只写入日志
    fn accept(&self, raw: &str) -> Result<Option<Accepted>, String> {
        let Some(scheme) = self.scheme() else {
            return Ok(None);
        };
        let Some(link) = parse(scheme, raw)? else {
            return Ok(None);
        };
        let actions = self.actions();
        let action = actions
            .iter()
            .find(|a| a.name == link.action)
            .ok_or_else(|| format!("未登记的动作 {}", link.action))?;
        action.check(&link.params)?;
        Ok(Some(match &action.handler {
            Some(handler) => Accepted::Rust(link, handler.clone()),
            None => Accepted::Interface(link),
        }))
    }

    fn queue(&self, link: Link) {
        let mut pending = self.pending();
        pending.push(link);
        let excess = pending.len().saturating_sub(MAX_PENDING);
        if excess > 0 {
            tracing::warn!(excess, "界面长时间未取走协议链接，已丢弃最早的链接");
            pending.drain(..excess);
        }
    }

    fn take(&self) -> Vec<Link> {
        std::mem::take(&mut *self.pending())
    }
}

#[allow(dead_code)]
fn valid_param(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// 处理启动参数（首次启动或第二个进程转交的）中的协议链接。
pub fn receive(app: &AppHandle, args: &[String]) {
    let Some(links) = app.try_state::<Links>() else {
        return;
    };
    let mut handled = 0;
    let mut notify = false;
    for arg in args {
        let accepted = match links.accept(arg) {
            Ok(Some(accepted)) => accepted,
            Ok(None) => continue,
            Err(reason) => {
                tracing::warn!(link = %preview(arg), %reason, "忽略无效的协议链接");
                continue;
            }
        };
        if handled == MAX_PER_LAUNCH {
            tracing::warn!(link = %preview(arg), "一次启动最多处理 {MAX_PER_LAUNCH} 个协议链接，已忽略其余链接");
            continue;
        }
        handled += 1;
        match accepted {
            Accepted::Rust(link, handler) => {
                tracing::info!(action = link.action, params = ?link.params, "处理协议链接");
                if let Err(reason) = handler(app, &link) {
                    tracing::warn!(action = link.action, %reason, "协议链接动作执行失败");
                }
            }
            Accepted::Interface(link) => {
                tracing::info!(action = link.action, params = ?link.params, "协议链接交给界面处理");
                links.queue(link);
                notify = true;
            }
        }
    }
    if notify && let Err(e) = app.emit_to(EventTarget::webview_window(MAIN), RECEIVED, ()) {
        tracing::warn!(reason = %e, "无法通知界面处理协议链接");
    }
}

/// 主窗口界面取走等待处理的链接。界面加载完成前到达的链接也在这里取到。
#[tauri::command]
pub fn links_take(window: WebviewWindow, links: State<'_, Links>) -> Vec<Link> {
    if window.label() == MAIN {
        links.take()
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEME: &str = "com.example.app";

    fn link(action: &str, pairs: &[(&str, &str)]) -> Link {
        Link {
            action: action.into(),
            params: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn links() -> Links {
        let links = Links::with_scheme(SCHEME);
        links.register(open_project()).unwrap();
        links.register(open_page()).unwrap();
        links
            .register(
                LinkAction::handle("open-note", |_, _| Ok(()))
                    .param("project", Rule::Id)
                    .optional("title", Rule::Text(20)),
            )
            .unwrap();
        links
    }

    fn accepted(links: &Links, raw: &str) -> Result<Option<(bool, Link)>, String> {
        links.accept(raw).map(|a| {
            a.map(|a| match a {
                Accepted::Interface(link) => (false, link),
                Accepted::Rust(link, _) => (true, link),
            })
        })
    }

    #[test]
    fn parses_well_formed_links() {
        let cases = [
            (
                "com.example.app://open-project?project=1f2e-3d",
                link("open-project", &[("project", "1f2e-3d")]),
            ),
            (
                "COM.Example.App://open-page/?path=%2Fsettings",
                link("open-page", &[("path", "/settings")]),
            ),
            ("com.example.app://ping", link("ping", &[])),
            (
                "com.example.app://open-note?project=a&title=%E5%A4%87%E6%B3%A8+1",
                link("open-note", &[("project", "a"), ("title", "备注 1")]),
            ),
        ];
        for (raw, expected) in cases {
            assert_eq!(parse(SCHEME, raw), Ok(Some(expected)), "{raw}");
        }
    }

    #[test]
    fn other_arguments_are_not_links() {
        for raw in [
            r"D:\项目\a.lyproj",
            "--flag",
            "com.example.application://x",
            "com.example.ap",
            "",
            "https://example.com",
        ] {
            assert_eq!(parse(SCHEME, raw), Ok(None), "{raw}");
        }
    }

    #[test]
    fn malformed_links_are_rejected() {
        let long = format!("com.example.app://ping?t={}", "a".repeat(MAX_LENGTH));
        let many = format!(
            "com.example.app://ping?{}",
            (0..9)
                .map(|n| format!("k{n}=v"))
                .collect::<Vec<_>>()
                .join("&")
        );
        for raw in [
            long.as_str(),
            many.as_str(),
            "com.example.app:open-project?project=a",
            "com.example.app://open-project?project=a b",
            "com.example.app://open-project?project=中",
            "com.example.app://open-project\n?project=a",
            "com.example.app://user:pw@open-project",
            "com.example.app://open-project:8080",
            "com.example.app://open-project#x",
            "com.example.app://open-project/x",
            "com.example.app://Open-Project",
            "com.example.app://1open",
            "com.example.app://open_project",
            "com.example.app://",
            "com.example.app://a?k=1&k=2",
        ] {
            assert!(parse(SCHEME, raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn only_registered_actions_and_parameters_pass() {
        let links = links();
        assert_eq!(
            accepted(&links, "com.example.app://open-project?project=abc"),
            Ok(Some((false, link("open-project", &[("project", "abc")]))))
        );
        assert_eq!(
            accepted(&links, "com.example.app://open-note?project=abc"),
            Ok(Some((true, link("open-note", &[("project", "abc")]))))
        );
        for (raw, reason) in [
            ("com.example.app://delete-project?project=abc", "未登记"),
            ("com.example.app://open-project", "缺少参数"),
            (
                "com.example.app://open-project?project=abc&x=1",
                "不接受参数",
            ),
            ("com.example.app://open-project?project=..%2F..", "不符合"),
            (
                "com.example.app://open-page?path=https%3A%2F%2Fevil",
                "不符合",
            ),
            ("com.example.app://open-page?path=%2F%2Fevil", "不符合"),
            ("com.example.app://open-note?project=a&title=%0Ax", "不符合"),
            (
                "com.example.app://open-note?project=a&title=123456789012345678901",
                "不符合",
            ),
        ] {
            let error = accepted(&links, raw).err().unwrap_or_default();
            assert!(error.contains(reason), "{raw}: {error}");
        }
        assert_eq!(accepted(&links, "--other"), Ok(None));
    }

    #[test]
    fn without_a_scheme_or_actions_nothing_is_accepted() {
        let disabled = Links::default();
        disabled.register(open_project()).unwrap();
        assert_eq!(
            accepted(&disabled, "com.example.app://open-project?project=a"),
            Ok(None)
        );
        let empty = Links::with_scheme(SCHEME);
        assert!(accepted(&empty, "com.example.app://open-project?project=a").is_err());
    }

    #[test]
    fn registration_rejects_bad_or_duplicate_actions() {
        let links = links();
        assert!(links.register(open_project()).is_err());
        assert!(links.register(LinkAction::interface("Bad")).is_err());
        assert!(
            links
                .register(LinkAction::interface("ok").param("bad-name", Rule::Id))
                .is_err()
        );
    }

    #[test]
    fn the_queue_keeps_the_latest_links() {
        let links = links();
        for n in 0..MAX_PENDING + 3 {
            links.queue(link("open-page", &[("path", &format!("/p{n}"))]));
        }
        let taken = links.take();
        assert_eq!(taken.len(), MAX_PENDING);
        assert_eq!(taken[0].params["path"], "/p3");
        assert!(links.take().is_empty());
    }

    #[test]
    fn scheme_comes_from_the_bundled_configuration() {
        let config = |plugins: serde_json::Value| -> tauri::Config {
            serde_json::from_value(serde_json::json!({
                "identifier": "com.example.app",
                "plugins": plugins,
            }))
            .unwrap()
        };
        let links = Links::from_config(&config(serde_json::json!({
            "deep-link": { "desktop": { "schemes": ["com.example.app"] } }
        })))
        .unwrap();
        assert_eq!(links.scheme(), Some("com.example.app"));
        let listed = Links::from_config(&config(serde_json::json!({
            "deep-link": { "desktop": [{ "schemes": ["x-app"] }] }
        })))
        .unwrap();
        assert_eq!(listed.scheme(), Some("x-app"));
        let off = Links::from_config(&config(serde_json::json!({}))).unwrap();
        assert_eq!(off.scheme(), None);
        assert!(
            Links::from_config(&config(serde_json::json!({
                "deep-link": { "desktop": { "schemes": ["Bad Scheme"] } }
            })))
            .is_err()
        );
        let template: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let scheme = Links::from_config(&template).unwrap();
        assert!(scheme.scheme().is_some_and(valid_scheme));
    }

    #[test]
    fn rules_and_previews() {
        assert!(Rule::Id.accepts("3f0c2a1e-0000-4000-8000-000000000000"));
        assert!(!Rule::Id.accepts(""));
        assert!(!Rule::Id.accepts(&"a".repeat(65)));
        assert!(Rule::Route.accepts("/settings"));
        assert!(!Rule::Route.accepts("settings"));
        assert!(!Rule::Route.accepts("/Settings"));
        assert!(Rule::Text(3).accepts("备注甲"));
        assert!(!Rule::Text(3).accepts("备注甲乙"));
        assert_eq!(preview("a\nb"), "\"a\\nb\"");
        assert!(preview(&"x".repeat(500)).ends_with('…'));
    }
}
