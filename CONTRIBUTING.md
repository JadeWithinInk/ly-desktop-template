# 贡献说明

本仓库以专有版权发布，见 [LICENSE](LICENSE)：公开仅供查看，未经书面许可不得复制、修改或分发。本文约定维护者与获得授权的协作者的工作方式，派生产品也可沿用；外部贡献请先联系所有者取得书面许可。

## 开发环境

环境准备、启动方式和各项检查命令见 [README](README.md#本地启动)，测试分层与冒烟测试见[测试](docs/testing.md)。不在这里重复。

## 分支与 PR

- 从最新的 `main` 拉分支，一个 PR 只做一件事。分支名用 `类型/简述`，如 `feat/project-settings`、`fix/window-restore`、`docs/repo-files`。
- PR 标题用中文，简短描述这次合入的能力或修复，它会直接成为[更新日志](docs/releasing.md#更新日志)里的条目：修复类以“修复”开头，会被归入“修复”。
- 破坏性变更在标题前加 `[破坏性]`，并在描述中写下游的迁移步骤。什么算破坏性变更见[模板维护者的约定](docs/template-sync.md#模板维护者的约定)。
- 描述按 [PR 模板](.github/pull_request_template.md)填写：做了什么、如何验证、是否破坏性、是否需要补其他语言文案。
- 合并方式为 **merge commit**，不要 squash 或 rebase 合并：更新日志与模板同步都依赖合并提交和第一父提交。`main` 始终可合并，每个 PR 合入前通过 CI。
- 文件移动或改名单独成一个提交，不同时改内容。

## 提交信息

用中文，第一行概括这次提交做了什么，不加句号；需要时空一行写原因和影响。不加 `feat:`、`fix:` 之类的英文类型前缀。

```text
修复项目导入时的路径问题

导入前先规范化包内路径，拒绝越出项目目录的条目。
```

## 合入前的检查

PR 合入前须通过 CI 中的全部检查，命令清单见 README 的[验证与打包](README.md#验证与打包)。提交前至少在本机运行改动涉及的部分：

| 改动 | 至少运行 |
| --- | --- |
| 前端代码或文案 | `pnpm lint`、`pnpm format:check`、`pnpm check:i18n`、`pnpm test`、`pnpm build` |
| 新增或改动 Rust 命令 | 前端检查，加 `pnpm check:commands`，以及 `cargo fmt`、`cargo clippy`、`cargo test`（命令见 README） |
| 依赖、锁文件 | `pnpm check:deps`、`pnpm audit:npm`、`pnpm audit:rust` |
| 发版相关文件 | `pnpm test` 覆盖发版脚本；`release.yml` 等文件变化的 PR 会自动演练发版流水线，见[发版](docs/releasing.md#演练) |

**冒烟测试何时必须在本机运行**：改动窗口创建与状态、单实例、数据目录、`tauri.conf.json`、命令与事件的真实 IPC、关窗与启动流程，以及升级 Tauri、WebView2 相关依赖、`rfd`、更新插件或 Playwright 时，运行 `pnpm smoke` 并手工打开一次窗口。CI 也会运行，但本机能更快定位。依赖升级的具体检查见[依赖与版本](docs/dependencies.md#处理流程)。

## 框架区与产品区

模板分为框架区、产品身份与产品区。模板仓库的 PR 只在框架区改动框架能力，示例与产品入口的写法放在产品区；框架文件中不放产品的注册点。边界和各类文件的约定见[产品入口](docs/product.md)与[跟进模板更新](docs/template-sync.md#框架区与产品区)。派生产品尽量只在产品区工作，框架区的缺陷与改进提给模板再同步回来。

## 依赖升级

依赖由 Renovate 每周创建 PR，不自动合并。看变更、联动升级、何时跑冒烟和审计忽略项的处理见[依赖与版本](docs/dependencies.md)。手工升级青钢、grantmint-offline 与 Node.js 的步骤也在其中。

## 文案与多语言

界面文案写进消息表，不在组件里写字面量，`pnpm check:i18n` 会拦截。新增或修改文案时同步检查其他已注册语言是否需要补齐，规则见[界面文案与多语言](docs/i18n.md)。后端直接返回给界面的文本见该文档的“已知限制”。

## 发版

版本号、更新日志与 tag 的流程见[发版](docs/releasing.md)。不要在普通 PR 中修改版本号；发版 PR 用 `pnpm set-version` 与 `pnpm changelog` 一起改版本和更新日志。

## 安全问题

不要在 issue 中公开漏洞，按 [SECURITY.md](SECURITY.md) 报告。
