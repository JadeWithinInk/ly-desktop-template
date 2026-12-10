# Ly Desktop

适用于 Windows 的 Tauri + React 桌面模板。首次启动进入项目列表，创建或导入项目后可在同一窗口切换。应用提供浅色、深色和系统主题，设置与项目使用 JSON 持久化。MCP、授权服务和更新源均可在接入具体产品时配置。

## 本地启动

准备 Windows x64、MSVC C++ 生成工具、Windows SDK、WebView2 Runtime、Node.js 26.13.1、pnpm 12.21.0 和 rustup。Rust 版本由仓库工具链文件指定。在仓库根目录运行：

```powershell
pnpm install --frozen-lockfile
pnpm dev
```

`pnpm dev:web` 仅运行浏览器预览。调试与正式版分别在当前用户、当前应用标识对应的本地数据目录中使用 development 或 production 子目录，实际路径见“关于”，二者可以同时运行。

同一数据目录只运行一个桌面实例。再次启动时，已打开的窗口恢复并切到前台，新进程把启动参数交给它后安静退出。参数由 [instance.rs](src-tauri/src/instance.rs) 的 `launched` 接收，目前只写入日志，文件关联等功能在此处理。已运行的实例 10 秒内没有响应时（例如它在另一个 Windows 会话中运行或已卡死），仍提示数据目录被占用。

## 验证与打包

```powershell
pnpm lint
pnpm format:check
pnpm check:commands
pnpm test
pnpm build
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets --features custom-protocol -- -D warnings
cargo test --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol
pnpm package
```

Windows 安装包输出到 `src-tauri/target/release/bundle/nsis/`。构建 Rust 测试的内嵌前端资源前，先运行 `pnpm build`。

## 派生新产品

- [初始化名称、应用标识与图标](docs/initialization.md)。初始化后在 [modules.tsx](src/app/modules.tsx) 注册产品页面。
- [前后端命令](docs/commands.md)。新增 Rust 命令后在命令表登记，前端调用的命令名、参数与返回类型由 `pnpm typecheck` 和 `pnpm check:commands` 校验。
- [应用设置与迁移](docs/settings.md)。业务模块在设置文件中注册自己的类型化设置，旧版本文件逐级迁移。
- [项目管理与迁移](docs/projects.md)。导入、复制均创建新 ID，业务模块通过项目上下文读写随项目迁移的资源和仅限本机的数据，写法见 [example_note.rs](src-tauri/src/example_note.rs)。
- [后台任务](docs/tasks.md)。长任务绑定启动时的项目，报告进度并支持取消，标题栏统一显示，写法见 [example_note.rs](src-tauri/src/example_note.rs) 的示例报告。
- [软件授权](docs/licensing.md)。配置外部 Grantmint 服务后可激活和续期，授权状态通过非阻塞提示呈现。
- [本机 MCP](docs/mcp.md)。默认关闭，设置页可启停和设置端口。空模板的工具清单为空。
- [在线更新](docs/updating.md)。更新由产品配置，后台检查，用户决定何时安装。
- [崩溃记录与诊断包](docs/diagnostics.md)。Rust panic 与前端错误写入日志，现场可导出诊断包，业务模块可注册追加自己的诊断内容。
- [发版](docs/releasing.md)。推送 `v*` tag 后构建签名安装包、`latest.json` 并创建草稿 Release；`pnpm set-version` 统一修改版本号。

文本日志按本地日期或 10 MiB 分卷，Rust panic 和前端未处理的错误也写入其中。在“关于”中可用系统默认编辑器打开当前文件，或导出包含日志、应用信息和设置的诊断包（不含授权凭据和项目内容）。[runtime.json](src-tauri/runtime.json) 控制归档保留天数，默认 180，范围 1–365。

[框架契约](docs/framework-proposal.md) · [依赖版本](docs/dependencies.md)
