# 产品入口

派生产品的代码和注册全部放在两个产品区目录中，框架文件里没有产品条目。模板更新框架时不改这两个目录里产品改过的文件，[跟进模板更新](template-sync.md)时也以产品版本为准。

| 目录 | 内容 |
| --- | --- |
| `src-tauri/src/product/` | Rust 产品模块；[mod.rs](../src-tauri/src/product/mod.rs) 是产品入口；[messages/](../src-tauri/src/product/messages/) 是 Rust 产出的文案，每种语言一个 JSON 文件 |
| `src/product/` | 前端页面、设置卡片、命令表与类型、各语言的文案 |

模板的示例模块（项目备注、示例报告、示例设置）也在这两个目录里，演示每一种注册的写法。派生产品删除示例时只改这两个目录。

## Rust：product/mod.rs

[main.rs](../src-tauri/src/main.rs) 只包含框架，在启动的固定时机调用产品入口的函数：

| 函数 | 调用时机 | 用途 | 详见 |
| --- | --- | --- | --- |
| `settings(registry)` | 打开应用设置前 | 用 `.module::<T>()`、`.project_module::<T>()` 注册应用级与项目级设置 | [应用设置](settings.md) |
| `projects(registry)` | 打开项目资料前 | 用 `.module::<T>()` 注册项目数据模块及其迁移 | [项目管理](projects.md#格式版本与迁移) |
| `diagnostics(registry, app)` | 项目、后台任务、设置等状态登记之后 | 用 `.module(...)` 注册诊断包模块 | [诊断包](diagnostics.md#业务模块追加诊断内容) |
| `commands()` | 构建应用时 | 用 `commands![...]` 登记前端可调用的命令 | [前后端命令](commands.md) |
| `mcp_tools()` | 创建 MCP 服务时 | 返回产品的 MCP 工具路由 | [本机 MCP](mcp.md) |
| `setup(app)` | 框架初始化完成后、处理启动参数中的协议链接之前 | 用 `app.manage` 登记产品自己的状态、启动后台工作；按需登记辅助窗口类型与协议链接动作，用 `crate::tray::add_menu_item` 追加托盘菜单项 | [多窗口与协议链接](windows-and-links.md)、[托盘与开机自启动](tray-autostart.md#追加托盘菜单项) |

产品模块在 `product/mod.rs` 中用 `mod` 声明，例如 `mod recipes;` 对应 `src-tauri/src/product/recipes.rs`。显示给用户的错误、任务标题等文案用 `text!("模块名.键")` 构造，同时写进 `product/messages/zh-CN.json` 与 `en-US.json`，见[界面文案](i18n.md#rust产出可翻译的文案)。框架类型从 `crate::` 引用（`crate::projects::Projects`、`crate::tasks::Tasks` 等）。函数签名属于框架与产品之间的约定，模板改动它们时按破坏性变更处理。

## 前端：src/product/

| 文件 | 登记内容 | 详见 |
| --- | --- | --- |
| [pages.tsx](../src/product/pages.tsx) | 侧栏页面：路径、标题键、图标、按需加载的组件 | [页面注册](#页面注册)、[界面文案](i18n.md#业务模块登记文案) |
| [commands.ts](../src/product/commands.ts) | `ProductCommands`：产品命令的参数与返回类型 | [前后端命令](commands.md) |
| [types.ts](../src/product/types.ts) | 命令与设置用到的类型；`ProductModuleSettings`、`ProductProjectSettings` 设置类型表 | [应用设置](settings.md) |
| [settings.tsx](../src/product/settings.tsx) | 设置页的卡片 `settingsCards` 与项目设置表单 `projectSettingsForms` | [应用设置](settings.md) |
| [messages.ts](../src/product/messages.ts)、[messages.en-US.ts](../src/product/messages.en-US.ts) | `productMessages` 与 `productMessagesEnUS`：以模块名分别登记各模块的简体中文与英文消息表；英文随语言包按需加载 | [界面文案](i18n.md#业务模块登记文案) |
| [example.messages.ts](../src/product/example.messages.ts)、[example.en-US.messages.ts](../src/product/example.en-US.messages.ts) | 示例模块的简体中文与英文消息表；新模块按同样方式成对新增 `<模块>.messages.ts` 与 `<模块>.en-US.messages.ts` | [界面文案](i18n.md#业务模块登记文案) |
| [windows.tsx](../src/product/windows.tsx)（可选） | `windowPages`：辅助窗口的页面，与 `pages.tsx` 一样用 `load` 按需加载；没有这个文件时只有主窗口 | [多窗口](windows-and-links.md#辅助窗口) |

框架文件通过导入组合它们：[commands.ts](../src/commands.ts) 的 `Commands` 由 `FrameworkCommands` 与 `ProductCommands` 合成，[desktop.ts](../src/desktop.ts) 的设置类型表来自 `types.ts`，[locales.ts](../src/i18n/locales.ts) 用 `combineMessages` 合并文案，[SettingsPage.tsx](../src/pages/SettingsPage.tsx) 与侧栏读取登记的卡片和页面。框架与产品出现同名的命令或文案区域时，`pnpm typecheck` 在组合处报错。页面和设置卡片用到的框架组件与类型定义在 [registry.ts](../src/app/registry.ts)。

### 页面注册

页面在 `modules` 中登记，组件用 `load` 按需加载，打包时每个页面单独成为一个 chunk，启动时只加载标题栏、侧栏与项目页：

```tsx
export const modules: PageModule[] = [
  {
    path: "/workspace",
    title: "example.title",
    icon: LayoutDashboard,
    load: () => import("./ExamplePage").then((m) => m.ExamplePage),
  },
];
```

- `load` 返回组件或带默认导出的模块，页面文件用 `export default` 时可直接写 `load: () => import("./RecipePage")`。
- 页面文件及只有它用到的依赖（例如图表库）只能经 `load` 引用：`pages.tsx`、设置卡片或其他首屏文件静态导入它时，它会回到首屏的 chunk。
- 启动后，框架在空闲时按登记顺序预取产品页面，再预取设置、关于、授权页，切换页面时通常已加载完毕。未加载完时，200 毫秒后在内容区显示“正在加载页面…”，标题栏与侧栏保持可用。
- 加载失败（页面文件缺失、开发服务器重启等）时，内容区显示“页面加载失败”与重试按钮，错误经[前端错误上报](diagnostics.md#前端错误)写入运行日志；渲染出错仍显示“页面出错了”。
- 仍可写 `page: RecipePage` 直接登记组件，该页面随首屏一起加载。

## 模板维护者：框架条目放哪里

| 新增内容 | 框架 | 产品（含示例） |
| --- | --- | --- |
| Rust 模块 | `main.rs` 的 `mod` | `product/mod.rs` 的 `mod` |
| 命令 | `main.rs` 的 `commands()` 与 `src/commands.ts` 的 `FrameworkCommands` | `product/mod.rs` 的 `commands()` 与 `src/product/commands.ts` |
| 设置模块 | `main.rs` 中传给 `product::settings` 之前的 `settings::Registry` | `product::settings` |
| 项目数据模块 | `main.rs` 中传给 `product::projects` 之前的 `projects::Registry` | `product::projects` |
| 诊断模块 | `main.rs` 中传给 `product::diagnostics` 之前的 `diagnostics::Registry` | `product::diagnostics` |
| 状态与初始化 | `main.rs` 的 `setup` | `product::setup` |
| 文案 | `src/i18n/zh-CN/*.messages.ts` 与 `src/i18n/en-US/*.messages.ts`，在 `locales.ts` 的框架部分汇总；Rust 文案在 `src-tauri/src/i18n/*.json` | `src/product/messages.ts`（`productMessages`）、`messages.en-US.ts`（`productMessagesEnUS`）与各模块的两份消息表；Rust 文案在 `src-tauri/src/product/messages/*.json` |
| 页面、设置卡片 | `src/app/App.tsx`、`src/pages/` | `src/product/pages.tsx`、`settings.tsx` |

框架条目不写进产品区，否则派生产品改过产品区文件后，同步时会保留产品版本而丢掉这些条目。框架需要产品提供新的注册点时，在 `product/mod.rs` 增加函数并在 PR 中按破坏性变更写明迁移步骤。
