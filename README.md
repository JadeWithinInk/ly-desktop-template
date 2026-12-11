# Ly Desktop

适用于 Windows 的 Tauri + React 桌面模板。首次启动进入项目列表，创建或导入项目后可在同一窗口切换。应用提供浅色、深色和系统主题，设置与项目使用 JSON 持久化。MCP、授权服务和更新源均可在接入具体产品时配置。

## 本地启动

准备 Windows x64、MSVC C++ 生成工具、Windows SDK、WebView2 Runtime、Node.js、pnpm 和 rustup，版本分别见 `.node-version`、`package.json` 的 `packageManager` 和 `rust-toolchain.toml`（rustup 按后者自动安装）。在仓库根目录运行：

```powershell
pnpm install --frozen-lockfile
pnpm dev
```

`pnpm dev:web` 仅运行浏览器预览。调试与正式版分别在当前用户、当前应用标识对应的本地数据目录中使用 development 或 production 子目录，实际路径见“关于”，二者可以同时运行。

同一数据目录只运行一个桌面实例。再次启动时，已打开的窗口恢复并切到前台，新进程把启动参数交给它后安静退出。参数由 [instance.rs](src-tauri/src/instance.rs) 的 `launched` 接收，其中的项目包按[文件关联规则](docs/projects.md#项目包文件关联)导入，其他参数写入日志后忽略。已运行的实例 10 秒内没有响应时（例如它在另一个 Windows 会话中运行或已卡死），仍提示数据目录被占用。

主窗口关闭时，位置、大小和最大化状态写入数据目录的 `window-state.json`（启用[辅助窗口](docs/windows-and-links.md#窗口状态)后每种窗口各记一份，旧格式在下次保存时自动迁移），调试版与正式版各自记忆。下次启动时，Rust 端先以隐藏状态创建窗口，放到保存的位置并设好尺寸和最大化后立即显示，不会先出现在默认位置，也不等待前端加载。保存时所在的显示器已断开时，窗口回到主显示器居中；分辨率或缩放变化使窗口超出屏幕时，尺寸按缩放换算后收回可见区域，且不小于配置的最小尺寸。最小化不会被记住；文件损坏或版本无法识别时使用默认位置并写入日志。实现见 [window_state.rs](src-tauri/src/window_state.rs)，因此 `tauri.conf.json` 中主窗口设为 `create: false`，由它创建。

## 验证与打包

```powershell
pnpm lint
pnpm format:check
pnpm check:commands
pnpm check:i18n
pnpm check:deps
pnpm test
pnpm build
pnpm check:bundle
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets --features custom-protocol -- -D warnings
cargo test --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol
pnpm smoke
pnpm package
```

依赖安全审计在 CI 中与主 job 并行运行，本机运行方式见[依赖与版本](docs/dependencies.md#安全审计)：

```powershell
pnpm audit:npm
pnpm audit:rust
```

`pnpm check:bundle` 读取 `pnpm build` 的产物，检查入口脚本、首屏脚本合计与单个 chunk 是否超出 `package.json` 中 `bundleBudget` 的预算，见[测试](docs/testing.md#构建体积预算)。

Windows 安装包输出到 `src-tauri/target/release/bundle/nsis/`。构建 Rust 测试的内嵌前端资源前，先运行 `pnpm build`。

`pnpm smoke` 构建调试版并在真实窗口中运行冒烟测试，数据目录经 `LY_DESKTOP_DATA_DIR` 指向临时目录，不碰本机已有的数据。各层测试的范围、冒烟测试的运行方式与扩展方法见[测试](docs/testing.md)。

## 派生新产品

- [初始化名称、应用标识与图标](docs/initialization.md)，并替换许可证与更新日志。
- [产品入口](docs/product.md)。产品代码与全部注册集中在 `src-tauri/src/product/` 与 `src/product/`：Rust 的设置、项目数据、诊断模块、命令和 MCP 工具在 [product/mod.rs](src-tauri/src/product/mod.rs) 登记，前端的页面、设置卡片、命令表和文案在 `src/product/` 登记，框架文件不用改。
- [跟进模板更新](docs/template-sync.md)。`pnpm sync-template` 在独立分支上合并模板新版本，首次接入自动识别派生基点，产品身份文件自动回正、已删除的示例保持删除、产品改过的产品区文件保留产品版本。
- [界面文案与多语言](docs/i18n.md)。前端文案集中在消息表，按类型化的键取词，日期与数字按当前语言格式化；业务模块登记自己的文案，`pnpm check:i18n` 拦截消息表之外新出现的中文字面量。模板注册简体中文和英文，设置页可切换（跟随系统、简体中文、English）；Rust 产出的错误与任务文案同样写在消息表中，前端按当前语言显示。
- [前后端命令](docs/commands.md)。新增 Rust 命令后在产品入口和产品命令表登记，前端调用的命令名、参数与返回类型由 `pnpm typecheck` 和 `pnpm check:commands` 校验。
- [应用设置与迁移](docs/settings.md)。业务模块注册自己的类型化设置：应用级设置保存在本机，项目级设置保存在项目内并随项目复制、导出和导入；旧版本逐级迁移，损坏时只恢复受影响的模块并保留备份。
- [项目管理与迁移](docs/projects.md)。导入、复制均创建新 ID，业务模块通过项目上下文读写随项目迁移的资源和仅限本机的数据，写法见 [example_note.rs](src-tauri/src/product/example_note.rs)。
- [未保存修改、撤销重做与快捷键](docs/editing.md)。编辑类模块登记未保存的修改，关窗、切换或删除当前项目、安装更新、离开页面前统一询问保存；提供按项目隔离的撤销栈和集中注册的快捷键，写法见 [ExamplePage.tsx](src/product/ExamplePage.tsx) 的项目备注。
- [多窗口与协议链接](docs/windows-and-links.md)。默认关闭。产品可登记辅助窗口类型（单例、绑定项目、随主窗口关闭、各自记忆位置），未保存修改按窗口询问、关闭主窗口时汇总；也可配置自己的 URL 协议，安装包为当前用户注册，链接经严格校验后分派到 Rust 或界面处理，示例为“在新窗口中打开备注”和 `open-note` 链接。
- [托盘与开机自启动](docs/tray-autostart.md)。产品在 [tray-autostart.json](src-tauri/tray-autostart.json) 中开启后，用户可选择关闭窗口时最小化到托盘、登录 Windows 时自动启动并隐藏到托盘；默认关闭。隐藏到托盘不询问保存也不丢修改，托盘“退出”照常询问；自启动状态以注册表实际状态为准。
- [后台任务](docs/tasks.md)。长任务绑定启动时的项目，报告进度并支持取消，标题栏统一显示，写法见 [example_note.rs](src-tauri/src/product/example_note.rs) 的示例报告。
- [软件授权](docs/licensing.md)。配置外部 Grantmint 服务后可激活和续期，授权状态通过非阻塞提示呈现。
- [本机 MCP](docs/mcp.md)。默认关闭，设置页可启停和设置端口。空模板的工具清单为空。
- [在线更新](docs/updating.md)。更新由产品配置，后台检查，用户决定何时安装；“关于”页可在正式版与测试版通道之间切换，发布方撤回坏版本时提示回退。
- [崩溃记录与诊断包](docs/diagnostics.md)。Rust panic、前端错误与 WebView 进程故障写入日志，界面进程崩溃时自动恢复或询问用户，现场可导出诊断包，业务模块可注册追加自己的诊断内容。派生产品在 [diagnostics.json](src-tauri/diagnostics.json) 配置接收服务后，用户确认内容即可把诊断包直接发给技术支持，并可选择异常退出后自动发送；默认关闭。
- [发版](docs/releasing.md)。推送 `v*` tag 后构建签名安装包、`latest.json` 与更新日志并创建草稿 Release，发布后维护测试通道清单；发版相关文件变化的 PR 自动用一次性密钥演练整条流水线。`pnpm set-version` 统一修改版本号，`pnpm changelog` 按合入的 PR 生成 [CHANGELOG.md](CHANGELOG.md)，`scripts/release.mjs rollback` 生成坏版本的回退清单。

文本日志按本地日期或 10 MiB 分卷，Rust panic 和前端未处理的错误也写入其中。在“关于”中可用系统默认编辑器打开当前文件，或导出包含日志、应用信息和设置的诊断包（不含授权凭据和项目内容），配置了回传时也可经确认后直接发送。[runtime.json](src-tauri/runtime.json) 控制归档保留天数，默认 180，范围 1–365。

[框架契约](docs/framework-proposal.md) · [依赖与版本](docs/dependencies.md) · [贡献说明](CONTRIBUTING.md) · [安全策略](SECURITY.md) · [更新日志](CHANGELOG.md) · [许可证](LICENSE)
