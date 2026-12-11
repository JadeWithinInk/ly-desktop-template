# MCP 接入

在设置页启用后，客户端通过 Streamable HTTP 连接显示的地址，例如 http://127.0.0.1:8765/mcp。首次启动默认关闭。框架绑定 IPv4 回环，端口成功启用后才保存设置。重新启动应用会恢复上次选择。关闭服务释放监听端口，换用被占用的端口会保留原有服务与设置。

## 注册业务工具

在产品区为 `AppTools` 声明 rmcp 工具路由，再从产品入口 [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `mcp_tools` 返回该路由，框架文件 [mcp.rs](../src-tauri/src/mcp.rs) 不用改。模板的 `mcp_tools` 返回空路由。以下示例为业务注册提供入口：

```rust
#[rmcp::tool_router(router = application_routes)]
impl AppTools {
    #[rmcp::tool(description = "Read the product version")]
    fn product_version(&self) -> String {
        env!("CARGO_PKG_VERSION").into()
    }
}

pub fn mcp_tools() -> ToolRouter<AppTools> {
    AppTools::application_routes()
}
```

工具通过 `self.current_project()` 读取当前项目的编号和名称，未选择项目时为空：

```rust
#[rmcp::tool(description = "Read the current project name")]
fn current_project_name(&self) -> String {
    self.current_project()
        .map_or("No project is open".into(), |project| project.name)
}
```

工具描述与返回值给 MCP 客户端读取，不显示在界面上，不走消息表；建议写英文。若用中文，`pnpm check:i18n` 会要求在该行或上一行标注 `// i18n-exempt 理由`。

每次调用得到的是调用时刻的当前项目。耗时的工具应在开始时取得项目编号并在后续读写中沿用，用户中途切换项目不改变该次操作的数据归属。变化通知的订阅方式见[项目文件与迁移](projects.md)。

耗时的操作通过 `self.tasks()` 作为后台任务启动，工具立即返回任务编号，进度和取消入口显示在应用标题栏中，写法见[后台任务](tasks.md#mcp-工具)。

业务模块决定工具的参数、操作权限与副作用。显式注册的工具可被同一台设备上的本地客户端发现和调用，应用应在公开写操作前自行核对权限。桌面服务只接受对应本机地址的 Host；原生客户端可省略 Origin，携带 Origin 的浏览器请求须来自该 MCP 服务自己的本机来源。
