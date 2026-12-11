//! Rust 侧产出的界面文案。
//!
//! 命令返回值、状态说明等显示给用户的文案写成 [`Text`]：消息键与参数，由前端按当前语言取词；
//! 原生对话框等 Rust 直接显示的文案用 [`Text::render`] 在同一份消息表中按当前语言取词。
//! 消息表是本目录与 `product/messages/` 下按语言命名的 JSON 文件，前端在 `src/i18n/backend.ts` 导入同一批文件。
//! 日志保持简体中文：`Display` 按源语言渲染，便于技术支持检索。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt, io,
    sync::{LazyLock, RwLock},
};

#[cfg(test)]
mod tests;

/// 源语言。缺少译文时回退到它，日志也按它渲染。
pub const SOURCE: &str = "zh-CN";

/// 已注册的语言：框架与产品的消息表，与前端 `src/i18n/locales.ts` 的 `locales` 一致。
const CATALOGS: &[(&str, &str, &str)] = &[
    (
        "zh-CN",
        include_str!("zh-CN.json"),
        include_str!("../product/messages/zh-CN.json"),
    ),
    (
        "en-US",
        include_str!("en-US.json"),
        include_str!("../product/messages/en-US.json"),
    ),
];

/// 界面语言设置中表示跟随系统的取值。
pub const SYSTEM: &str = "system";

/// 显示给用户的文案。
///
/// 序列化后，`Message` 为 `{ "key": "...", "params": { ... } }`，`Raw` 为字符串。
/// `Raw` 只用于无法翻译的原文，例如操作系统、第三方库或远端服务返回的说明，不要放模板自己写的文案。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Text {
    Raw(String),
    Message {
        key: Cow<'static, str>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<Cow<'static, str>, Arg>,
    },
}

/// 文案参数：数字由显示方按当前语言格式化，文案参数按当前语言取词。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Arg {
    Number(Number),
    Text(Text),
}

/// 构造 [`Text::Message`]：`text!("projects.notFound")`、`text!("projects.exported", path = path)`。
///
/// 键必须是字面量，`pnpm check:i18n` 据此核对键与参数名在消息表中存在。
macro_rules! text {
    ($key:literal $(,)?) => {
        $crate::i18n::Text::key($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::Text::key($key)$(.with(stringify!($name), $value))+
    };
}
pub(crate) use text;

impl Text {
    pub fn key(key: &'static str) -> Self {
        Self::Message {
            key: Cow::Borrowed(key),
            params: BTreeMap::new(),
        }
    }

    pub fn with(mut self, name: &'static str, value: impl Into<Arg>) -> Self {
        if let Self::Message { params, .. } = &mut self {
            params.insert(Cow::Borrowed(name), value.into());
        }
        self
    }

    /// 按指定语言渲染为字符串，缺少译文时依次回退到源语言和消息键。
    pub fn render(&self, locale: &str) -> String {
        match self {
            Self::Raw(text) => text.clone(),
            Self::Message { key, params } => {
                let count = params.get("count").and_then(|arg| match arg {
                    Arg::Number(n) => n.as_f64(),
                    Arg::Text(_) => None,
                });
                let Some(message) = lookup(locale, key, count) else {
                    return key.to_string();
                };
                interpolate(&message, |name| {
                    params.get(name).map(|arg| arg.render(locale))
                })
            }
        }
    }

    /// 按当前界面语言渲染，用于原生对话框等 Rust 直接显示的文案。
    pub fn localized(&self) -> String {
        self.render(&current())
    }
}

impl Arg {
    fn render(&self, locale: &str) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(text) => text.render(locale),
        }
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(SOURCE))
    }
}

impl std::error::Error for Text {}

impl From<String> for Text {
    fn from(value: String) -> Self {
        Self::Raw(value)
    }
}

impl From<&str> for Text {
    fn from(value: &str) -> Self {
        Self::Raw(value.into())
    }
}

impl<T: Into<Text>> From<T> for Arg {
    fn from(value: T) -> Self {
        Self::Text(value.into())
    }
}

/// `io::Error` 内含 [`Text`]（`io::Error::other(text!(...))`）时保留键与参数，否则为操作系统返回的原文。
impl From<&io::Error> for Text {
    fn from(error: &io::Error) -> Self {
        error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<Text>())
            .cloned()
            .unwrap_or_else(|| Self::Raw(error.to_string()))
    }
}

impl From<io::Error> for Text {
    fn from(error: io::Error) -> Self {
        Self::from(&error)
    }
}

impl From<&String> for Text {
    fn from(value: &String) -> Self {
        Self::Raw(value.clone())
    }
}

macro_rules! number_args {
    ($($ty:ty),*) => {$(
        impl From<$ty> for Text {
            fn from(value: $ty) -> Self {
                Self::Raw(value.to_string())
            }
        }
    )*};
}
number_args!(u8, u16, u32, u64, usize, i32, i64);

/// 数字参数：按当前语言格式化（英文下 `1234` 显示为 `1,234`）。编号、端口、状态码等不需要分组的数字直接传入，按原文显示。
pub fn number(value: f64) -> Arg {
    let integer = value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0;
    let number = if integer {
        Some(Number::from(value as i64))
    } else {
        Number::from_f64(value)
    };
    number.map_or_else(|| Arg::Text(Text::Raw(String::new())), Arg::Number)
}

fn interpolate(message: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end)
                if !after[..end].is_empty()
                    && after[..end]
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
            {
                match value(&after[..end]) {
                    Some(text) => out.push_str(&text),
                    None => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn merge(framework: &str, product: &str) -> Map<String, Value> {
    let parse = |text: &str| match serde_json::from_str(text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    let mut messages = parse(framework);
    messages.extend(parse(product));
    messages
}

static MESSAGES: LazyLock<Vec<(&'static str, Map<String, Value>)>> = LazyLock::new(|| {
    CATALOGS
        .iter()
        .map(|(locale, framework, product)| (*locale, merge(framework, product)))
        .collect()
});

fn messages(locale: &str) -> Option<&'static Map<String, Value>> {
    MESSAGES
        .iter()
        .find(|(id, _)| *id == locale)
        .map(|(_, map)| map)
}

fn plural_category(locale: &str, count: Option<f64>) -> &'static str {
    match count {
        Some(n) if n == 1.0 && !locale.starts_with("zh") => "one",
        _ => "other",
    }
}

fn find(locale: &str, key: &str, count: Option<f64>) -> Option<String> {
    let mut node = messages(locale)?.get(key.split('.').next()?)?;
    for part in key.split('.').skip(1) {
        node = node.as_object()?.get(part)?;
    }
    match node {
        Value::String(text) => Some(text.clone()),
        Value::Object(forms) if forms.contains_key("other") => forms
            .get(plural_category(locale, count))
            .or_else(|| forms.get("other"))
            .and_then(Value::as_str)
            .map(Into::into),
        _ => None,
    }
}

fn lookup(locale: &str, key: &str, count: Option<f64>) -> Option<String> {
    find(locale, key, count).or_else(|| find(SOURCE, key, count))
}

/// 已注册的语言标识。
pub fn locales() -> impl Iterator<Item = &'static str> {
    CATALOGS.iter().map(|(locale, ..)| *locale)
}

/// 界面语言设置的取值是否有效：跟随系统或已注册的语言。
pub fn valid_preference(language: &str) -> bool {
    language == SYSTEM || locales().any(|id| id == language)
}

/// 在已注册语言中选择：先精确匹配，再按语言部分匹配（`en-GB` 选中 `en-US`），都不匹配时用源语言。
/// 规则与前端 `src/i18n/core.ts` 的 `resolveLocale` 相同。
pub fn resolve<'a>(preferred: impl IntoIterator<Item = &'a str>) -> &'static str {
    let available: Vec<_> = locales().collect();
    for wanted in preferred {
        let wanted = wanted.to_ascii_lowercase();
        if let Some(id) = available
            .iter()
            .find(|id| id.to_ascii_lowercase() == wanted)
        {
            return id;
        }
        let language = wanted.split('-').next().unwrap_or_default();
        if let Some(id) = available.iter().find(|id| {
            id.split('-')
                .next()
                .is_some_and(|l| l.eq_ignore_ascii_case(language))
        }) {
            return id;
        }
    }
    SOURCE
}

static PREFERENCE: RwLock<String> = RwLock::new(String::new());

/// 记录界面语言设置（`system` 或语言标识），Rust 直接显示的文案随之切换。
pub fn set_preference(language: &str) {
    *PREFERENCE.write().unwrap_or_else(|e| e.into_inner()) = language.into();
}

/// 当前界面语言：设置指定的语言，跟随系统时按 Windows 显示语言选择。
pub fn current() -> String {
    let preference = PREFERENCE.read().unwrap_or_else(|e| e.into_inner()).clone();
    if preference != SYSTEM && locales().any(|id| id == preference) {
        return preference;
    }
    let system = system_languages();
    resolve(system.iter().map(String::as_str)).into()
}

/// Windows 用户的显示语言，按优先级排列。测试中视为空，Rust 渲染的文案固定为源语言。
#[cfg(all(windows, not(test)))]
pub fn system_languages() -> Vec<String> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut size = 0u32;
    unsafe {
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut size,
        ) == 0
        {
            return Vec::new();
        }
        let mut buffer = vec![0u16; size as usize];
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            buffer.as_mut_ptr(),
            &mut size,
        ) == 0
        {
            return Vec::new();
        }
        buffer
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

#[cfg(any(not(windows), test))]
pub fn system_languages() -> Vec<String> {
    Vec::new()
}
