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
| 开发与构建 | `@tauri-apps/cli` 2.13.0、`typescript` 7.0.2、`vite` 8.4.2、`@vitejs/plugin-react` 6.3.1 |
| 类型声明 | `@types/node` 26.6.11、`@types/react` 19.3.3、`@types/react-dom` 19.3.0 |
| 前端回归 | `vitest` 5.1.2、`jsdom` 31.0.1 |
| 用户交互测试 | `@testing-library/dom` 10.4.2、`@testing-library/react` 16.3.3、`@testing-library/user-event` 14.6.14、`@testing-library/jest-dom` 8.0.0 |

## Rust 桌面端

版本取 [crates.io 官方索引](https://index.crates.io/config.json) 中未撤回的最高稳定版本。Tauri 核心、构建工具和插件分别发布，各自使用其稳定版本。

| 用途 | crate 与版本 |
| --- | --- |
| 桌面运行与构建 | `tauri` 2.13.0、`tauri-build` 2.8.0（构建依赖） |
| 在线更新、打开当前日志 | `tauri-plugin-updater` 2.14.1、`tauri-plugin-opener` 2.7.3 |
| 配置与项目清单 | `serde` 1.0.230、`serde_json` 1.0.157、`uuid` 1.29.3 |
| 项目包、完整性校验、文件选择 | `zip` 9.9.0、`sha2` 0.11.3、`rfd` 0.18.0 |
| 运行日志、文本格式、按日期或大小分卷 | `tracing` 0.1.44、`tracing-subscriber` 0.3.23、`flexi_logger` 0.32.1（`trc` 集成） |
| MCP、异步运行时、本机 HTTP | `rmcp` 3.13.0、`tokio` 1.54.1、`axum` 0.8.9 |
| 授权服务请求、Windows 设备身份与 DPAPI | `reqwest` 0.13.5、`windows-sys` 0.101.0 |

## 授权 SDK

`grantmint-offline` 暂无稳定发布。沿用 GlueSight 授权客户端已验收的 Git 修订 `7183c40960853a32cb176be2ccb46c7aa75b50fc`。源码清单中的 `0.1.0` 是包内版本。该 SDK 自身的密码学依赖遵循其 Cargo 清单。[SDK 源码清单](https://github.com/JadeWithinInk/grantmint/blob/7183c40960853a32cb176be2ccb46c7aa75b50fc/verifiers/rust/Cargo.toml)

## 版本与构建

[package.json](../package.json) 与 [Cargo.toml](../src-tauri/Cargo.toml) 记录实际的直接依赖。Windows 原生授权适配还用到与 Grantmint v2 协议兼容的编码、随机数、内存清理和 TLS 库。TLS 使用 rustls 的 aws-lc-rs 后端并优先协商后量子密钥交换，应用启动时安装为进程默认加密提供者，授权请求、在线更新和本机 MCP 测试客户端共用该提供者。测试签名器只在测试构建中引入。开发命令和验证入口见[仓库首页](../README.md)。

模板的应用壳与默认页面共用 `qing-steel` 的主题和组件。派生页面沿用库组件，页面布局需要的颜色、圆角、排版和间距引用库的公开设计变量。青钢缺少的通用组件或样式可在上游补齐，再通过发布包接入。

升级青钢时，在 `package.json` 中更新 `qing-steel` 的发布包 URL，运行 `pnpm install` 同步锁文件，再运行 `pnpm test` 和 `pnpm build`。兼容版本的视觉更新随构建生效。
