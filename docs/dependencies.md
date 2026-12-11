# 依赖与版本

实际版本以清单和锁文件为准，本文只写固定策略、选型理由和升级流程，不再重复版本号：

| 内容 | 版本来源 |
| --- | --- |
| Node.js | [.node-version](../.node-version) |
| pnpm | [package.json](../package.json) 的 `packageManager`，工作流安装的版本须与之一致 |
| Rust（Windows MSVC） | [rust-toolchain.toml](../rust-toolchain.toml) |
| 前端直接依赖 | [package.json](../package.json)，解析结果见 [pnpm-lock.yaml](../pnpm-lock.yaml) |
| Rust 直接依赖 | [Cargo.toml](../src-tauri/Cargo.toml)，解析结果见 [Cargo.lock](../src-tauri/Cargo.lock) |

Windows 原生构建还需要 MSVC C++ 生成工具和 Windows SDK，桌面运行使用 WebView2 Runtime。

## 版本固定策略

- **npm**：`dependencies` 与 `devDependencies` 一律写精确版本（含 `npm:` 别名），不写 `^`、`~`。qing-steel 固定为 GitHub Release 的发布包地址。
- **Cargo**：直接依赖多数写 `=x.y.z`；`tokio-util`、`rustls`、`base64`、`zeroize`、`getrandom` 与开发依赖写兼容范围，由 Cargo.lock 锁定。Git 依赖必须写 `rev`。
- **锁文件**：CI 与发版只用 `pnpm install --frozen-lockfile` 和 `cargo … --locked`，清单与锁文件不一致时直接失败。
- **Tauri 前后端**：npm 的 `@tauri-apps/api` 与 Cargo.lock 中的 `tauri` 主次版本必须相同；`@tauri-apps/plugin-*` 与对应的 `tauri-plugin-*` 同理。`@tauri-apps/cli`、`tauri-build` 与 `tauri-plugin-*` 跟随同一批发布一起升级。

`pnpm check:deps` 校验上述可机读的约定：npm 精确版本、Tauri 成对依赖的主次版本、工作流安装的 pnpm 版本，以及下文审计忽略清单的格式。它在 CI 的审计 job 中运行。

## 自动更新

采用 [Renovate](https://docs.renovatebot.com/)，配置在 [.github/renovate.json5](../.github/renovate.json5)。没有选 Dependabot 的原因：

- Renovate 按 `packageManager` 安装对应版本的 pnpm 重新生成锁文件，pnpm 12 的锁文件格式不依赖 Dependabot 内置的 pnpm 版本。
- 分组规则可以跨生态：Tauri 的 npm 包与 crate 放在同一个 PR 中升级，避免前后端版本错开。
- npm 精确版本按 `pin` 原样替换；Cargo 的 `=x.y.z` 换成新的 `=x.y.z`，兼容范围只更新 Cargo.lock（`update-lockfile`）。
- 内置识别 rust-toolchain.toml、`.node-version` 与 `taiki-e/install-action` 安装的工具版本，工作流里的 `pnpm@x.y.z` 用一条自定义规则与 `packageManager` 一起升级；另有依赖总览 issue、按月锁文件维护、发布满几天再升级等能力。

| 规则 | 设置 |
| --- | --- |
| 频率 | 每周一 02:00–09:00（北京时间）创建或更新 PR；新版本发布满 3 天才升级，Tauri 满 5 天 |
| 数量 | 同时最多 6 个 PR，每小时最多新建 3 个；冲突时才 rebase，避免反复占用 Windows CI |
| 安全更新 | GitHub 漏洞告警与 OSV 公告触发的修复 PR 不受时间窗口与发布天数限制，优先创建，带 `security` 标签 |
| 分组 | Tauri（npm 与 Cargo）；npm 次要与补丁；Cargo 补丁；Cargo 次要（仅 1.0 以上，0.x 的次版本按不兼容处理，单独成 PR）；TypeScript 与 ESLint 的大版本；GitHub Actions；工具链（pnpm、Node.js、Rust、cargo-deny）。其他大版本各自单独成 PR |
| 锁文件维护 | 每月 1 日刷新两个锁文件，让间接依赖拿到范围内的修复 |
| 不自动更新 | qing-steel 发布包、grantmint-offline Git 修订、Node.js 大版本、`engines` 字段 |

Renovate PR 走与普通 PR 相同的 CI：Windows 构建、全部测试、打包与冒烟测试，以及依赖审计。

### 处理流程

1. **谁审**：模板维护者每周处理一次依赖总览 issue 与 PR，派生产品由产品负责人处理。不开启自动合并。
2. **看变更**：读 PR 中的 release notes，大版本和 0.x 次版本必须读破坏性变更说明。分组 PR 中某个包有问题时，在依赖总览中勾掉或在 `packageRules` 中暂时排除它，不要手工改 Renovate 分支后继续让它 rebase。
3. **必须联动**：Tauri 一组（`@tauri-apps/*`、`tauri`、`tauri-build`、`tauri-plugin-*`）一起合并，`pnpm check:deps` 会拦下主次版本不一致的情况；`react` 与 `react-dom`、`@types/react` 与 `@types/react-dom` 一起升级；pnpm 升级时 `packageManager` 与工作流中的版本一起改。
4. **跑冒烟**：CI 已包含冒烟测试。Tauri、WebView2 相关、`rfd`、`windows-sys`、更新插件、Playwright 升级后，还要在本机运行 `pnpm smoke`，并手工打开一次窗口：主题切换、项目创建与导入、关窗询问保存、“关于”中的日志与诊断导出。更新插件升级后按[在线更新](updating.md)验证一次检查与安装。
5. **合并后**：本文的固定策略、选型理由有变化时一并修改；版本号不写进文档。

### 手工升级的依赖

升级青钢时，在 `package.json` 中更新 `qing-steel` 的发布包 URL，运行 `pnpm install` 同步锁文件，再运行 `pnpm test`、`pnpm build` 与冒烟测试。兼容版本的视觉更新随构建生效。

升级 grantmint-offline 时，把 Cargo.toml 中的 `rev` 改为已验收的提交，运行 `cargo update -p grantmint-offline --manifest-path src-tauri/Cargo.toml`，再按[软件授权](licensing.md)验证激活与续期。

Node.js 只跟随 LTS 大版本，人工改 `.node-version`、`engines` 与发版说明。

## 安全审计

| 命令 | 内容 |
| --- | --- |
| `pnpm audit:npm` | 运行 `pnpm audit --json`，`moderate` 及以上的公告视为失败，`low` 只提示；应用 [pnpm-audit-ignore.json](../pnpm-audit-ignore.json) 的忽略清单 |
| `pnpm audit:rust` | 运行 [cargo-deny](https://embarkstudios.github.io/cargo-deny/)，配置在 [deny.toml](../deny.toml)：RustSec 安全公告与撤回版本、直接依赖的停止维护公告、许可证白名单、依赖来源（只允许 crates.io 与 grantmint 仓库，Git 依赖必须固定 `rev`） |

本机运行 `pnpm audit:rust` 需要安装 cargo-deny，版本与 CI 一致（见[审计工作流](../.github/workflows/dependency-audit.yml)）：`cargo install cargo-deny --version <版本> --locked`，或下载其 GitHub Release 的预编译程序放入 `PATH`。

CI 中的位置：

- [windows.yml](../.github/workflows/windows.yml) 的 `audit` job 调用[审计工作流](../.github/workflows/dependency-audit.yml)，在 Ubuntu 上与 Windows 主 job 并行，分成 `npm` 与 `rust` 两个 job，不拖慢主 job。
- [每周审计](../.github/workflows/dependency-audit-weekly.yml)每周一在 `main` 上运行同一工作流，发现新公告时创建或追加 issue “依赖安全审计失败”。也可在 Actions 页面手动运行。

### 审计失败时

1. 看失败日志中的公告编号、受影响的包和依赖路径。
2. 有修复版本的，优先小幅升级：直接依赖改清单中的版本；间接依赖用 `cargo update -p <crate> --precise <版本> --manifest-path src-tauri/Cargo.toml` 或 `pnpm update <包>`，必要时在 `pnpm-workspace.yaml` 中加 `overrides`。升级后跑 README 中的全部验证与冒烟测试。Renovate 的安全 PR 通常已经做了这一步，先看有没有。
3. 无修复版本或升级需要较大改造的，评估是否真的受影响（受影响的功能、平台、编译选项），然后加入忽略清单，同时建 issue 跟踪真正的修复。
4. 许可证失败：先确认新依赖的许可证义务。可以接受时把许可证加入 `deny.toml` 的 `allow`，不能接受时换掉该依赖。
5. 来源失败：新增的 Git 依赖须固定 `rev`，评估后把仓库加入 `allow-git`。

### 忽略清单

| 生态 | 位置 | 条目格式 |
| --- | --- | --- |
| Rust | `deny.toml` 的 `[advisories] ignore` | 单行 `{ id = "RUSTSEC-…", expiry = "YYYY-MM-DD", reason = "…" }` |
| npm | `pnpm-audit-ignore.json` 的 `ignore` | `{ "id": "GHSA-…", "expiry": "YYYY-MM-DD", "reason": "…" }` |

- 每条必须写原因与复查日期（`expiry`）。原因写清为什么不受影响或为什么暂时无法修复、由谁引入、什么时候可以移除。
- `expiry` 距今不得超过 92 天。到期后该条目失效，审计随之失败：复查后要么续期并更新原因，要么修复后删除条目。
- 公告不再出现时审计会提示该条目已无用，在下一次改动时删除。
- 忽略只针对单个公告编号，不按包或按严重程度整体放行。

当前忽略的两条 Rust 公告（chrono 停止维护、curve25519-dalek AVX-512 后端）及其原因见 `deny.toml`。

## 派生产品

Renovate 配置、审计工作流、`deny.toml`、`pnpm-audit-ignore.json` 与 `scripts/check-deps.mjs` 随 `pnpm sync-template` 进入派生产品，其中没有写死本仓库的名称或地址，除了：

- `deny.toml` 的 `allow-git` 允许 grantmint 仓库；产品新增 Git 依赖时追加自己的仓库。
- 产品新增依赖后，`deny.toml` 的许可证白名单可能需要补充；产品自己的忽略条目与模板条目并列，同步冲突时保留双方条目。
- Renovate 需要在产品仓库单独安装 GitHub App（见下文）。产品仓库启用 Renovate 后，自身的依赖可能比模板更新，同步模板时清单冲突取较新的版本，锁文件按[跟进模板更新](template-sync.md)重新生成。不启用时，依赖随模板同步一起更新。
- 时区与时间窗口在 `.github/renovate.json5` 顶部，按团队习惯修改。

## 仓库设置

以下设置不在代码中，新仓库（包括派生产品）由管理员配置一次：

1. 为仓库安装 [Renovate GitHub App](https://github.com/apps/renovate)。仓库已有配置文件，不会再发起引导 PR。
2. 在 Settings → Code security 中开启 Dependency graph 与 Dependabot alerts，Renovate 据此生成安全修复 PR；Dependabot security updates 与 version updates 保持关闭，避免与 Renovate 重复。
3. 分支保护中把 `audit / npm`、`audit / rust` 与 `desktop` 设为必需检查。
4. 公开仓库 60 天没有提交时 GitHub 会暂停定时工作流，需要在 Actions 页面重新启用每周审计。

## 前端、构建与测试

| 用途 | 包 |
| --- | --- |
| 界面 | `react`、`react-dom`、qing-steel 发布包 |
| 导航、图标 | `react-router-dom`、`lucide-react` |
| 桌面调用、检查与安装更新 | `@tauri-apps/api`（更新操作通过 Rust 命令调用插件） |
| 开发与构建 | `@tauri-apps/cli`、`@typescript/native`（`tsc`）、`vite`、`@vitejs/plugin-react` |
| 类型声明 | `@types/node`、`@types/react`、`@types/react-dom` |
| 静态检查 | `eslint`、`@eslint/js`、`typescript-eslint`、`eslint-plugin-react-hooks`、`globals`、`typescript`（别名到 `@typescript/typescript6`）、`prettier` |
| 前端回归 | `vitest`、`jsdom` |
| 用户交互测试 | `@testing-library/dom`、`@testing-library/react`、`@testing-library/user-event`、`@testing-library/jest-dom` |
| 桌面冒烟测试 | `@playwright/test`（经 CDP 连接 WebView2，不下载浏览器） |

`typescript-eslint` 暂不支持 TypeScript 7，需要读取 TypeScript 6 的编程接口。因此 `typescript` 包名别名到官方兼容包 `@typescript/typescript6`，仅供 ESLint 使用；`tsc` 类型检查与构建使用别名安装的 `@typescript/native`（TypeScript 7）。`typescript-eslint` 支持 TypeScript 7.1 的接口后，可改回直接依赖 `typescript`。pnpm 会提示 `@typescript/native` 与 typescript-estree 的可选对等依赖版本不匹配，当前无影响。

ESLint 采用各插件的推荐规则集（`pnpm lint`，警告同样视为失败）。Prettier 使用默认风格，行尾沿用工作区设置，不格式化 Markdown、`src-tauri/` 与手写排版的 `scripts/init-product.mjs`（`pnpm format`、`pnpm format:check`）。

冒烟测试未采用 tauri-driver 与 msedgedriver：后者须与本机 WebView2 Runtime 的版本匹配，而 Runtime 随系统自动更新，各机器版本不同。Playwright 通过 WebView2 自带的远程调试端口连接，没有版本配对问题，理由与用法见[测试](testing.md)。

## Rust 桌面端

Tauri 核心、构建工具和插件分别发布，各自取同一批发布中的稳定版本。

| 用途 | crate |
| --- | --- |
| 桌面运行与构建 | `tauri`（启用 `tray-icon`，供产品可选的系统托盘使用）、`tauri-build`（构建依赖） |
| 在线更新、打开当前日志 | `tauri-plugin-updater`、`tauri-plugin-opener` |
| 配置与项目清单 | `serde`、`serde_json`、`uuid` |
| 项目包与诊断包、完整性校验、文件选择与原生对话框 | `zip`、`sha2`、`rfd`（启用 `common-controls-v6`，对话框可用自定义按钮文字） |
| 运行日志、文本格式、按日期或大小分卷 | `tracing`、`tracing-subscriber`、`flexi_logger`（`trc` 集成）、`chrono` |
| MCP、异步运行时、本机 HTTP、重复启动的命名管道通知 | `rmcp`、`tokio`、`tokio-util`、`axum` |
| 授权服务请求、Windows 设备身份与 DPAPI、重复启动时切换窗口、窗口最大化与最小化判定、结束无响应的渲染进程、开机自启动的注册表项 | `reqwest`、`rustls`、`windows-sys` |
| WebView2 进程故障事件与进程列表 | `webview2-com`、`windows-core` |

## 授权 SDK

`grantmint-offline` 暂无稳定发布，沿用 GlueSight 授权客户端已验收的 Git 修订（见 Cargo.toml 的 `rev`）。源码清单中的 `0.1.0` 是包内版本。该 SDK 自身的密码学依赖遵循其 Cargo 清单，其中 `ed25519-dalek` 2 引入的 `curve25519-dalek` 4 有一条已忽略的公告，原因见 `deny.toml`。

## WebView2 接口

订阅 `ProcessFailed`、读取故障详情和 WebView2 进程列表需要直接调用 WebView2 的 COM 接口，Tauri 通过 `with_webview` 交出的控制器类型来自 `webview2-com`。`webview2-com` 与 `windows-core` 固定为 Tauri 2.13.0（wry 0.58.2）实际解析的版本，锁文件中不出现第二份。升级 Tauri 时一并核对这两个版本：Tauri 的文档说明它们可能在 Tauri 的次版本中升级，版本不一致时 `with_webview` 交出的类型与这里使用的类型不再相同，编译会失败。

## 单实例

未采用 `tauri-plugin-single-instance`。截至 2.4.4，它在 Windows 上以应用标识（可选附加版本号）命名互斥量和消息窗口，与数据目录无关，会让共用应用标识的调试版与正式版互相挡住。它用 `SendMessageW` 转交以 `|` 拼接的参数（参数本身含 `|` 时会被拆开），已运行实例的主线程卡死时第二个进程会一直阻塞，无法回落到数据目录被占用的提示。模板改用 tokio 命名管道，管道名由应用标识、Windows 会话号和数据目录路径的摘要组成，`.instance.lock` 仍是数据目录独占的依据。

## 开机自启动

未采用 `tauri-plugin-autostart`。截至 2.5.1，它以产品名作为 `Run` 下的值名，调试版与正式版共用同一项，开发时打开开关会把正式版的启动项改成指向调试版程序；它还向前端暴露一组命令与权限。模板用已有的 `windows-sys` 注册表接口在 [autostart.rs](../src-tauri/src/autostart.rs) 中直接读写，按构建区分值名，并识别任务管理器中的禁用状态，见[托盘与开机自启动](tray-autostart.md#实现)。`tray-icon` 特性引入的 `tray-icon` crate 与 Tauri 同批发布，锁文件中原已解析。

## 窗口状态

未采用 `tauri-plugin-window-state`。截至 2.5.1，它把状态固定存到按应用标识确定的配置目录（`app_config_dir()`，可改的只有文件名），调试版与正式版会共用同一份；写入不是原子的，文件损坏时静默回到默认。它在窗口创建后再调用 `set_position`、`set_size`，启动即显示的窗口会先出现在默认位置再跳走。保存位置只要有一个角落在任一显示器内就照用，不按工作区收回，也不按缩放换算尺寸。模板在 [window_state.rs](../src-tauri/src/window_state.rs) 自行实现，状态保存在数据目录内。

## 加密与界面库

Windows 原生授权适配还用到与 Grantmint v2 协议兼容的编码、随机数、内存清理和 TLS 库。TLS 使用 rustls 的 aws-lc-rs 后端并优先协商后量子密钥交换，应用启动时安装为进程默认加密提供者，授权请求、在线更新和本机 MCP 测试客户端共用该提供者。测试签名器只在测试构建中引入。

模板的应用壳与默认页面共用 `qing-steel` 的主题和组件。派生页面沿用库组件，页面布局需要的颜色、圆角、排版和间距引用库的公开设计变量。青钢缺少的通用组件或样式可在上游补齐，再通过发布包接入。
