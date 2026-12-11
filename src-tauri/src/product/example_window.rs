//! 示例：“在新窗口中打开备注”的辅助窗口，以及打开项目、页面和备注窗口的协议链接。
//! 窗口页面见 src/product/windows.tsx，写法见 docs/windows-and-links.md。

use crate::i18n::text;
use crate::links::{self, LinkAction, Links, Rule};
use crate::windowing::{PROJECT, Params, WindowKind, Windows};
use tauri::{AppHandle, Manager};

const NOTE_WINDOW: &str = "note";

pub fn register(app: &AppHandle) -> Result<(), String> {
    let windows = app.state::<Windows>();
    windows
        .register(
            WindowKind::new(NOTE_WINDOW, "/windows/note", text!("example.window.note"))
                .size(560.0, 480.0)
                .min_size(420.0, 320.0)
                .singleton(true)
                .project_bound()
                .commands(&["example_note_load", "example_note_write"]),
        )
        .map_err(|e| e.localized())?;
    let links = app.state::<Links>();
    links
        .register(links::open_project())
        .and_then(|_| links.register(links::open_page()))
        .and_then(|_| {
            links.register(
                LinkAction::handle("open-note", |app, link| {
                    let params = Params::from([(PROJECT.to_owned(), link.params[PROJECT].clone())]);
                    app.state::<Windows>()
                        .open(app, NOTE_WINDOW, params)
                        .map(|_| ())
                })
                .param(PROJECT, Rule::Id),
            )
        })
        .map_err(|e| e.localized())
}
