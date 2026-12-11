use crate::i18n::{Text, text};
use std::collections::HashSet;
use tauri::{Runtime, Wry, ipc::Invoke};

type Handler<R> = Box<dyn Fn(Invoke<R>) -> bool + Send + Sync>;

/// 一组已登记的 Tauri 命令：命令名与 `generate_handler!` 生成的处理函数。
pub struct Commands<R: Runtime = Wry> {
    names: Vec<&'static str>,
    handler: Handler<R>,
}

impl<R: Runtime> Commands<R> {
    #[doc(hidden)]
    pub fn new(
        paths: &[&'static str],
        handler: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            names: paths
                .iter()
                .map(|path| path.rsplit("::").next().unwrap_or(path).trim())
                .collect(),
            handler: Box::new(handler),
        }
    }
}

/// 登记命令，写法同 `tauri::generate_handler!`：`commands![模块::命令, 命令]`。
macro_rules! commands {
    ($($($segment:ident)::+),* $(,)?) => {
        $crate::invoke::Commands::new(
            &[$(stringify!($($segment)::+)),*],
            ::tauri::generate_handler![$($($segment)::+),*],
        )
    };
}
pub(crate) use commands;

/// 合并框架与产品的命令。命令名重复时返回错误，阻止启动。
///
/// `generate_handler!` 生成的处理函数按值接收 `Invoke`，命令不匹配时返回 `false`，
/// 因此不能依次尝试两个处理函数，而是先按命令名选定一方再调用。
/// 辅助窗口只能调用允许的命令，见 [`crate::windowing::permits`]。
pub fn handler<R: Runtime>(
    framework: Commands<R>,
    product: Commands<R>,
) -> Result<impl Fn(Invoke<R>) -> bool + Send + Sync + 'static, Text> {
    let mut seen = HashSet::new();
    let mut duplicated: Vec<_> = framework
        .names
        .iter()
        .chain(&product.names)
        .filter(|name| !seen.insert(**name))
        .copied()
        .collect();
    if !duplicated.is_empty() {
        duplicated.dedup();
        return Err(text!("commands.duplicated", names = duplicated.join(", ")));
    }
    let routed: HashSet<&'static str> = product.names.into_iter().collect();
    let (framework, product) = (framework.handler, product.handler);
    Ok(move |invoke: Invoke<R>| {
        let command = invoke.message.command();
        if !crate::windowing::permits(invoke.message.webview_ref(), command) {
            tracing::warn!(
                window = invoke.message.webview_ref().label(),
                command,
                "辅助窗口调用了未允许的命令"
            );
            invoke.resolver.reject(text!(
                "commands.denied",
                window = invoke.message.webview_ref().label(),
                command = command
            ));
            return true;
        }
        if routed.contains(invoke.message.command()) {
            product(invoke)
        } else {
            framework(invoke)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::{
        INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
    };

    #[tauri::command]
    fn alpha() -> &'static str {
        "framework"
    }

    #[tauri::command]
    fn beta(value: u32) -> u32 {
        value * 2
    }

    mod nested {
        #[tauri::command]
        pub fn alpha() -> &'static str {
            "product"
        }
    }

    fn call(
        handler: impl Fn(Invoke<MockRuntime>) -> bool + Send + Sync + 'static,
        cmd: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, serde_json::Value> {
        let app = mock_builder()
            .invoke_handler(handler)
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        get_ipc_response(
            &webview,
            tauri::webview::InvokeRequest {
                cmd: cmd.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: "http://tauri.localhost".parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .map(|response| response.deserialize().unwrap())
    }

    #[test]
    fn names_are_the_last_path_segment() {
        let commands: Commands<MockRuntime> = commands![beta, self::nested::alpha];
        assert_eq!(commands.names, ["beta", "alpha"]);
    }

    #[test]
    fn routes_each_command_to_the_side_that_registered_it() {
        for (cmd, body, expected) in [
            (
                "alpha",
                serde_json::json!({}),
                serde_json::json!("framework"),
            ),
            (
                "beta",
                serde_json::json!({ "value": 21 }),
                serde_json::json!(42),
            ),
        ] {
            let combined = handler::<MockRuntime>(commands![alpha], commands![beta]).unwrap();
            assert_eq!(call(combined, cmd, body), Ok(expected));
        }
        let combined = handler::<MockRuntime>(commands![beta], commands![nested::alpha]).unwrap();
        assert_eq!(
            call(combined, "alpha", serde_json::json!({})),
            Ok(serde_json::json!("product"))
        );
    }

    #[test]
    fn auxiliary_windows_without_a_window_table_are_refused() {
        let combined = handler::<MockRuntime>(commands![alpha], commands![beta]).unwrap();
        let app = mock_builder()
            .invoke_handler(combined)
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "aux-note-1", Default::default())
            .build()
            .unwrap();
        let error = get_ipc_response(
            &webview,
            tauri::webview::InvokeRequest {
                cmd: "alpha".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: "http://tauri.localhost".parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({})),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .unwrap_err();
        let error: Text = serde_json::from_value(error).unwrap();
        assert_eq!(
            error,
            text!("commands.denied", window = "aux-note-1", command = "alpha")
        );
    }

    #[test]
    fn unknown_command_is_rejected_as_not_found() {
        let combined = handler::<MockRuntime>(commands![alpha], commands![beta]).unwrap();
        let error = call(combined, "gamma", serde_json::json!({})).unwrap_err();
        assert!(error.to_string().contains("gamma not found"), "{error}");
    }

    #[test]
    fn duplicated_names_are_rejected() {
        let error = handler::<MockRuntime>(commands![alpha, beta], commands![nested::alpha])
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "命令重复注册：alpha");
        let repeated = Commands::new(
            &["alpha", "nested :: alpha"],
            tauri::generate_handler![alpha],
        );
        let error = handler::<MockRuntime>(repeated, commands![beta])
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "命令重复注册：alpha");
    }
}
