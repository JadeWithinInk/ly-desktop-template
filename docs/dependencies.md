# 首版依赖与版本

核对日期为 2026-12-10。以下是面向 Windows 桌面应用的直接依赖基线，范围包括 UI、项目文件、授权客户端、文本日志、本机 MCP 和在线更新。实际解析结果见 [pnpm 锁文件](../pnpm-lock.yaml) 和 [Cargo 锁文件](../src-tauri/Cargo.lock)。

## 工具链

| 工具 | 版本 | 发布来源 |
| --- | --- | --- |
| Node.js | 26.15.0 LTS | [正式发行索引](https://nodejs.org/dist/index.json) |
| pnpm | 12.28.0 | [npm](https://www.npmjs.com/package/pnpm) |
| Rust（Windows MSVC） | 1.100.1 | [stable 发布清单](https://static.rust-lang.org/dist/channel-rust-stable.toml) |

Windows 原生构建还需要 MSVC C++ 生成工具和 Windows SDK，桌面运行使用 WebView2 Runtime。

## 前端、构建与测试

版本取各包在 [npm 官方注册表](https://registry.npmjs.org/) 的正式 `latest`。qing-steel 使用项目发布的 tarball。

| 用途 | 包与版本 |
| --- | --- |
| 界面 | `react` 19.3.1、`react-dom` 19.3.1、[qing-steel 0.11.2 发布包](https://github.com/JadeWithinInk/qing-steel/releases/download/v0.11.2/qing-steel-0.11.2.tgz) |
| 导航、图标 | `react-router-dom` 7.18.7、`lucide-react` 1.89.0 |
| 桌面调用、检查与安装更新 | `@tauri-apps/api` 2.13.0（更新操作通过 Rust 命令调用插件） |
| 开发与构建 | `@tauri-apps/cli` 2.13.0、`@typescript/native` 7.0.2（`tsc`）、`vite` 8.4.2、`@vitejs/plugin-react` 6.3.1 |
| 类型声明 | `@types/node` 26.6.11、`@types/react` 19.3.3、`@types/react-dom` 19.3.0 |
| 静态检查 | `eslint` 10.16.0、`@eslint/js` 10.0.1、`typescript-eslint` 8.75.0、`eslint-plugin-react-hooks` 7.1.1、`globals` 17.15.0、`typescript` 别名到 `@typescript/typescript6` 6.0.2、`prettier` 3.10.2 |
| 前端回归 | `vitest` 5.1.2、`jsdom` 31.0.1 |
| 用户交互测试 | `@testing-library/dom` 10.4.2、`@testing-library/react` 16.3.3、`@testing-library/user-event` 14.6.14、`@testing-library/jest-dom` 8.0.0 |
| 桌面冒烟测试 | `@playwright/test` 1.65.2（2026-12-10 核对，经 CDP 连接 WebView2，不下载浏览器） |

`typescript-eslint` 暂不支持 TypeScript 7，需要读取 TypeScript 6 的编程接口。因此 `typescript` 包名别名到官方兼容包 `@typescript/typescript6`，仅供 ESLint 使用；`tsc` 类型检查与构建使用别名安装的 `@typescript/native`（TypeScript 7.0.2）。`typescript-eslint` 支持 TypeScript 7.1 的接口后，可改回直接依赖 `typescript`。pnpm 会提示 `@typescript/native` 与 typescript-estree 的可选对等依赖版本不匹配，当前无影响。

ESLint 采用各插件的推荐规则集（`pnpm lint`，警告同样视为失败）。Prettier 使用默认风格，行尾沿用工作区设置，不格式化 Markdown、`src-tauri/` 与手写排版的 `scripts/init-product.mjs`（`pnpm format`、`pnpm format:check`）。

冒烟测试未采用 tauri-driver 与 msedgedriver：后者须与本机 WebView2 Runtime 的版本匹配，而 Runtime 随系统自动更新，各机器版本不同。Playwright 通过 WebView2 自带的远程调试端口连接，没有版本配对问题，理由与用法见[测试](testing.md)。

## Rust 桌面端

版本取 [crates.io 官方索引](https://index.crates.io/config.json) 中未撤回的最高稳定版本。Tauri 核心、构建工具和插件分别发布，各自使用其稳定版本。

| 用途 | crate 与版本 |
| --- | --- |
| 桌面运行与构建 | `tauri` 2.13.0、`tauri-build` 2.8.0（构建依赖） |
| 在线更新、打开当前日志 | `tauri-plugin-updater` 2.14.1、`tauri-plugin-opener` 2.7.3 |
| 配置与项目清单 | `serde` 1.0.230、`serde_json` 1.0.157、`uuid` 1.29.3 |
| 项目包与诊断包、完整性校验、文件选择与原生对话框 | `zip` 9.9.0、`sha2` 0.11.3、`rfd` 0.18.0（启用 `common-controls-v6`，对话框可用自定义按钮文字） |
| 运行日志、文本格式、按日期或大小分卷 | `tracing` 0.1.44、`tracing-subscriber` 0.3.23、`flexi_logger` 0.32.1（`trc` 集成） |
| MCP、异步运行时、本机 HTTP、重复启动的命名管道通知 | `rmcp` 3.13.0、`tokio` 1.54.1、`axum` 0.8.9 |
| 授权服务请求、Windows 设备身份与 DPAPI、重复启动时切换窗口、窗口最大化与最小化判定、结束无响应的渲染进程 | `reqwest` 0.13.5、`windows-sys` 0.101.0 |
| WebView2 进程故障事件与进程列表 | `webview2-com` 0.39.1、`windows-core` 0.62.2 |

## 授权 SDK

`grantmint-offline` 暂无稳定发布。沿用 GlueSight 授权客户端已验收的 Git 修订 `7183c40960853a32cb176be2ccb46c7aa75b50fc`。源码清单中的 `0.1.0` 是包内版本。该 SDK 自身的密码学依赖遵循其 Cargo 清单。[SDK 源码清单](https://github.com/JadeWithinInk/grantmint/blob/7183c40960853a32cb176be2ccb46c7aa75b50fc/verifiers/rust/Cargo.toml)

## WebView2 接口

订阅 `ProcessFailed`、读取故障详情和 WebView2 进程列表需要直接调用 WebView2 的 COM 接口，Tauri 通过 `with_webview` 交出的控制器类型来自 `webview2-com`。`webview2-com` 与 `windows-core` 固定为 Tauri 2.13.0（wry 0.58.2）实际解析的版本，锁文件中不出现第二份。升级 Tauri 时一并核对这两个版本：Tauri 的文档说明它们可能在 Tauri 的次版本中升级，版本不一致时 `with_webview` 交出的类型与这里使用的类型不再相同，编译会失败。

## 单实例

未采用 `tauri-plugin-single-instance`。截至 2.4.4，它在 Windows 上以应用标识（可选附加版本号）命名互斥量和消息窗口，与数据目录无关，会让共用应用标识的调试版与正式版互相挡住。它用 `SendMessageW` 转交以 `|` 拼接的参数（参数本身含 `|` 时会被拆开），已运行实例的主线程卡死时第二个进程会一直阻塞，无法回落到数据目录被占用的提示。模板改用 tokio 命名管道，管道名由应用标识、Windows 会话号和数据目录路径的摘要组成，`.instance.lock` 仍是数据目录独占的依据。

## 窗口状态

未采用 `tauri-plugin-window-state`。截至 2.5.1，它把状态固定存到按应用标识确定的配置目录（`app_config_dir()`，可改的只有文件名），调试版与正式版会共用同一份；写入不是原子的，文件损坏时静默回到默认。它在窗口创建后再调用 `set_position`、`set_size`，启动即显示的窗口会先出现在默认位置再跳走。保存位置只要有一个角落在任一显示器内就照用，不按工作区收回，也不按缩放换算尺寸。模板在 [window_state.rs](../src-tauri/src/window_state.rs) 自行实现，状态保存在数据目录内。

## 版本与构建

[package.json](../package.json) 与 [Cargo.toml](../src-tauri/Cargo.toml) 记录实际的直接依赖。Windows 原生授权适配还用到与 Grantmint v2 协议兼容的编码、随机数、内存清理和 TLS 库。TLS 使用 rustls 的 aws-lc-rs 后端并优先协商后量子密钥交换，应用启动时安装为进程默认加密提供者，授权请求、在线更新和本机 MCP 测试客户端共用该提供者。测试签名器只在测试构建中引入。开发命令和验证入口见[仓库首页](../README.md)。

模板的应用壳与默认页面共用 `qing-steel` 的主题和组件。派生页面沿用库组件，页面布局需要的颜色、圆角、排版和间距引用库的公开设计变量。青钢缺少的通用组件或样式可在上游补齐，再通过发布包接入。

升级青钢时，在 `package.json` 中更新 `qing-steel` 的发布包 URL，运行 `pnpm install` 同步锁文件，再运行 `pnpm test` 和 `pnpm build`。兼容版本的视觉更新随构建生效。
