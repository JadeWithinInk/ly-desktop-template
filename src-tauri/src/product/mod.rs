//! 产品入口：产品的模块声明与全部注册集中在此目录，框架文件不含产品条目。
//! 模板的示例模块也在这里登记，派生产品删除示例时只改本目录。

mod example_note;
mod example_settings;
mod example_window;

use crate::invoke::{Commands, commands};
use crate::mcp::AppTools;
use crate::{diagnostics, projects, settings};
use rmcp::handler::server::router::tool::ToolRouter;
use tauri::{AppHandle, Manager};

/// 应用级与项目级设置模块。
pub fn settings(registry: settings::Registry) -> settings::Registry {
    registry
        .module::<example_settings::ExampleSettings>()
        .project_module::<example_settings::ExampleProjectSettings>()
}

/// 项目数据模块。
pub fn projects(registry: projects::Registry) -> projects::Registry {
    registry.module::<example_note::NoteData>()
}

/// 诊断包模块。调用时项目、后台任务等框架状态已由 `app.manage` 登记。
pub fn diagnostics(registry: diagnostics::Registry, app: &AppHandle) -> diagnostics::Registry {
    let projects = app.state::<projects::Projects>().inner().clone();
    registry.module(example_note::NoteDiagnostics(projects))
}

/// 前端可调用的命令，同时在 src/product/commands.ts 登记类型。
pub fn commands() -> Commands {
    commands![
        example_note::example_note_read,
        example_note::example_note_load,
        example_note::example_note_write,
        example_note::example_report_start,
    ]
}

/// 本机 MCP 工具，写法见 docs/mcp.md。
pub fn mcp_tools() -> ToolRouter<AppTools> {
    ToolRouter::new()
}

/// 框架初始化完成后调用，用于登记产品自己的状态、辅助窗口类型和协议链接动作等。
pub fn setup(app: &AppHandle) -> Result<(), String> {
    example_window::register(app)
}
