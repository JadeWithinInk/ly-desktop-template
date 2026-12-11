# 多窗口与协议链接

两项都是产品可选能力，框架默认关闭：没有登记窗口类型时只有主窗口，`window_open` 一律报错；没有登记链接动作时启动参数中的链接全部忽略。产品在 [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `setup` 中登记，不需要新增产品入口函数。模板的示例在 [example_window.rs](../src-tauri/src/product/example_window.rs)：工作台的项目备注可以“在新窗口中打开”，并登记了三个链接动作。

## 辅助窗口

### 登记窗口类型

Rust 侧在 `setup` 中登记：

```rust
use crate::i18n::text;
use crate::windowing::{WindowKind, Windows};

pub fn setup(app: &AppHandle) -> Result<(), String> {
    app.state::<Windows>()
        .register(
            WindowKind::new("note", "/windows/note", text!("example.window.note"))
                .size(560.0, 480.0)
                .min_size(420.0, 320.0)
                .singleton(true)
                .project_bound()
                .commands(&["example_note_load", "example_note_write"]),
        )
        .map_err(|e| e.localized())
}
```

| 声明 | 默认 | 含义 |
| --- | --- | --- |
| 类型名 | 必填 | 小写字母开头的字母、数字或连字符，最长 24 字符，不能是 `main`。窗口标签为 `aux-<类型名>-<序号>`，位置记忆按类型名保存 |
| 路由 | 必填 | 前端 hash 路由，`/` 开头的小写字母、数字、`/`、`-`、`_`，建议 `/windows/<类型名>` |
| 标题 | 必填 | 系统窗口标题（任务栏、Alt+Tab），写成 `text!(...)`，键与各语言译文放在 [product/messages](../src-tauri/src/product/messages/) 中，见[界面文案](i18n.md#业务模块登记文案)。打开窗口时按当前界面语言渲染，之后切换语言不改已打开窗口的标题。绑定项目时显示为“标题 - 项目名” |
| `size`、`min_size` | 800×600，无最小值 | 逻辑像素。首次打开时居中 |
| `singleton` | `false` | 同一类型、同一组参数只开一个窗口，再次打开时切到已有窗口（从最小化恢复并获得焦点）。不同参数仍各开一个 |
| `close_with_main` | `true` | 主窗口关闭时一并关闭。设为 `false` 时窗口保留，应用运行到最后一个窗口关闭；此时再次启动应用（或收到协议链接）会重新打开主窗口 |
| `project_bound` | 否 | 绑定项目：打开时必须带 `project` 参数且项目在列表中；项目删除后窗口随之关闭 |
| `commands` | 空 | 该窗口可以调用的产品命令，见下文[权限](#权限) |

类型名或路由无效、重复登记时 `register` 返回错误（`Text`），`setup` 失败会阻止启动并在“无法启动应用”对话框中显示原因。

前端在 `src/product/windows.tsx` 导出同一路由的页面。与 [pages.tsx](../src/product/pages.tsx) 的页面一样用 `load` 按需加载，不计入首屏脚本（`pnpm check:bundle` 检查预算）；确需随首屏打包的小页面可以改用 `page: 组件`：

```tsx
export const windowPages: WindowPage[] = [
  {
    kind: "note",
    path: "/windows/note",
    load: () => import("./ExampleNoteWindow").then((m) => m.ExampleNoteWindow),
  },
];
```

这个文件是可选的：框架用 `import.meta.glob` 读取它，产品删除后应用只有主窗口，不会编译失败。页面与主窗口的页面一样是普通组件，可以使用 `useApp`、`useUnsavedChanges`、`useUndoHistory`、`useShortcut` 等框架钩子；`useWindowParams()` 返回打开时的参数。辅助窗口只渲染所属页面和带最小化、最大化、关闭按钮的标题栏，没有侧栏、授权和更新提示，也不检查授权和更新。

### 打开窗口

```ts
import { openWindow, projectParam } from "../app/windows";

await openWindow("note", { [projectParam]: projectId });
```

`openWindow(kind, params)` 调用命令 `window_open`，返回窗口标签，失败时抛出原因（类型未登记、参数无效、项目不存在、窗口过多），原因是按当前界面语言取词的 `Text`。Rust 代码用 `app.state::<Windows>().open(app, kind, params)`，协议链接的处理函数就是这样打开备注窗口的。

参数是字符串键值对：最多 8 个；参数名小写字母开头、只含字母和数字，最长 32 字符；值 1–256 个字符，不含控制字符。参数经百分号编码放进窗口地址的片段（`index.html#/windows/note?project=…`），由前端的 hash 路由读取。同时最多 32 个辅助窗口。

### 绑定项目

绑定项目的窗口中，`useApp().active` 是绑定的项目，不随主窗口切换项目，因此按当前项目隔离的撤销栈、项目设置等在窗口内照常工作。示例的备注窗口用 `example_note_load { projectId }` 按编号读取，保存仍用 `example_note_write`，与主窗口同一个项目时，回到另一个窗口（获得焦点）且没有未保存修改时重新读取。

项目被删除时：

- 绑定该项目的其他窗口有未保存修改，`projects_delete` 拒绝删除并切到那个窗口，提示先保存或关闭。
- 删除后，绑定该项目的窗口由 Rust 关闭并写入日志。窗口关闭前的短暂间隙里页面显示“绑定的项目已删除”。

重命名项目不改已打开窗口的系统标题。

### 窗口状态

位置、大小与最大化状态按窗口类型记忆在 `window-state.json`，格式版本 2：

```json
{
  "version": 2,
  "windows": {
    "main": { "x": 0, "y": 0, "width": 1216, "height": 800, "scale": 1.0, "maximized": false },
    "note": { "x": 40, "y": 60, "width": 560, "height": 480, "scale": 1.25, "maximized": false }
  }
}
```

- 读到版本 1（只记录主窗口）时视为 `main` 一项，下次关闭窗口时写成版本 2。降级到旧版应用时，旧版不认识版本 2，主窗口回到默认位置并写入日志。
- 每个窗口关闭时把全部记忆写回一次。同一类型的多个窗口共用一项，最后移动或关闭的为准；已有同类窗口打开时，新窗口按已打开的数量错开 32 像素（按缩放换算），恢复规则（显示器断开、分辨率变化、最小尺寸）与主窗口相同。
- 单项无效（尺寸、缩放超出范围，键名不合规）时只丢弃该项，其他窗口照常恢复。

所有窗口共用主窗口的 WebView2 浏览器参数（包括调试版的 `LY_DESKTOP_BROWSER_ARGS`），WebView2 要求同一数据目录中的窗口环境参数一致，冒烟测试也因此能经同一个调试端口连接辅助窗口。

### 未保存修改

每个窗口各自登记、各自询问，规则与主窗口相同，见[未保存修改](editing.md#多个窗口)：

- 关闭辅助窗口只询问该窗口。
- 关闭主窗口时，随主窗口关闭的辅助窗口中有未保存修改的先在各自窗口中询问。任一窗口选择“取消”，主窗口也保留；全部保存或放弃并关闭后，主窗口再按自己的状态询问并关闭，其余没有未保存修改的辅助窗口随之关闭。
- 安装更新前，界面询问发起安装的主窗口；其他窗口有未保存修改时 `update_install` 先让它们各自询问并关闭，任一窗口取消则不安装。
- 从[托盘](tray-autostart.md)“退出”时，所有有未保存修改的辅助窗口（包括不随主窗口关闭的）都先询问，再询问主窗口；任一取消则应用继续运行。
- `Unsaved::ensure_saved()` 在任一窗口有未保存修改时拒绝；`Unsaved::confirm_auxiliaries(app).await` 让有未保存修改的辅助窗口各自询问，用于退出应用前。

### WebView 故障

每个窗口有自己的故障处理和心跳监视，见[WebView 进程故障](diagnostics.md#webview-进程故障)。辅助窗口的渲染进程退出时同样限频自动重新加载（回到窗口自己的地址和参数）；超限或无响应时的对话框把“退出应用”换成“关闭窗口”。WebView2 浏览器进程由所有窗口共用，它退出时由主窗口询问重启或退出，辅助窗口写入日志后关闭；主窗口不存在时由辅助窗口询问。诊断包的 `faults.json` 中每条记录带有窗口标签。

### 窗口间同步

| 变化 | 机制 | 辅助窗口 |
| --- | --- | --- |
| 项目列表、当前项目 | `projects:changed` 广播 | 列表照常更新；绑定项目的窗口不跟随当前项目 |
| 主题、界面语言、更新通道等应用设置 | `settings:changed` 广播（`set_theme`、`set_language`、`set_update_channel` 之后） | 立即跟随 |
| 模块设置、项目设置 | 不广播 | 页面打开时读取；需要实时同步的模块自行发事件 |
| 后台任务 | `tasks:changed` 广播 | 照常 |
| 关窗确认 | `window:close-requested` 只发给对应窗口 | 界面用 `getCurrentWebviewWindow().listen` 监听 |

Tauri 的全局 `listen` 会收到发给任何窗口的事件。面向单个窗口的事件，Rust 用 `emit_to(EventTarget::webview_window(label), …)` 发送，前端用当前窗口的 `listen` 接收。

### 权限

- 系统插件权限：[capabilities/auxiliary.json](../src-tauri/capabilities/auxiliary.json) 对 `aux-*` 窗口只开放事件、窗口状态读取和标题栏按钮（最小化、最大化、关闭、拖动），不含 `core:default` 的其余部分。
- 应用命令：Tauri 不按窗口限制应用自己的命令，框架在命令分发前检查（[invoke.rs](../src-tauri/src/invoke.rs) 调用 `windowing::permits`）。辅助窗口只能调用 `windowing::AUXILIARY_COMMANDS` 中的框架命令（读取应用信息、设置、项目列表和任务，未保存与关窗确认，心跳，打开窗口）以及所属类型 `commands` 声明的产品命令；切换和删除项目、修改设置、安装更新、导入导出等只能由主窗口调用，被拒绝的调用返回错误并写入日志。

### 托盘与主窗口隐藏

产品开启[托盘](tray-autostart.md)、用户选择“关闭窗口时最小化到托盘”时，关闭主窗口只隐藏它，不销毁、不询问；辅助窗口保持打开，照常编辑和关闭（关闭只询问该窗口），`close_with_main` 的窗口也不随之关闭，因为主窗口并没有关闭。从托盘恢复主窗口后一切照旧。

- 托盘“退出”经主窗口的关闭流程：先让所有有未保存修改的辅助窗口各自询问，再询问主窗口，主窗口关闭后应用退出，不随主窗口关闭的窗口也一并结束。任一窗口取消则不退出。
- 主窗口已关闭（只剩不随主窗口关闭的窗口）时，托盘“显示主窗口”和单击图标重新打开主窗口，“退出”只询问辅助窗口。
- 开机自启动的隐藏启动只隐藏主窗口；辅助窗口不在启动时创建，不受影响。
- 隐藏或最小化的窗口不做心跳超时判定，对辅助窗口同样成立，见[心跳](diagnostics.md#心跳)。

## 协议链接

### 格式

```
<scheme>://<动作>?<参数>=<值>&…
```

- scheme 是产品身份的一部分，默认等于应用标识（例如 `com.example.inspector`），由[初始化脚本](initialization.md)的 `--url-scheme` 指定，保存在 [tauri.conf.json](../src-tauri/tauri.conf.json) 的 `plugins.deep-link.desktop.schemes`。模板为 `com.liangyur.lydesktoptemplate`。
- 动作名：小写字母开头的字母、数字或连字符，最长 32 字符。
- 参数按 URL 查询串解码；最多 8 个，不能重复。
- 整条链接最长 2048 字节，只能包含可见 ASCII 字符（非 ASCII 字符须百分号编码）；不能带用户名、密码、端口、路径或片段；scheme 不区分大小写，必须写成 `scheme://动作`。

### 安装包注册

Tauri CLI 2.13.0 的 NSIS 模板读取 `plugins.deep-link.desktop`，在当前用户的 `Software\Classes\<scheme>` 下注册：`URL Protocol` 值、图标和打开命令 `"<安装目录>\<程序>.exe" "%1"`。卸载时，打开命令仍指向本次安装的程序才删除该键，不会删掉其他程序后来注册的同名 scheme。不需要协议链接的产品删除 `tauri.conf.json` 中的 `plugins.deep-link`：安装包不再注册，应用也不再解析链接，初始化和模板同步都保持删除。

没有引入 `tauri-plugin-deep-link`：Windows 上链接本来就以启动参数送达，单实例与参数转交已由 [instance.rs](../src-tauri/src/instance.rs) 完成，插件在 Windows 上提供的是运行时写注册表和它自己的单实例集成，两者都不需要；注册交给安装包，卸载时一并清理，不增加依赖。代价是开发版（`pnpm dev`）不注册 scheme，开发时用启动参数测试：

```powershell
& src-tauri\target\debug\ly-desktop-template.exe "com.liangyur.lydesktoptemplate://open-page?path=%2Fsettings"
```

### 送达

- 应用未运行：启动参数在产品入口 `setup` 完成后处理，界面加载完成前到达的动作排队等界面取走。
- 应用已运行：新进程把启动参数交给已运行的实例后退出（见[项目包文件关联](projects.md#项目包文件关联)的转交流程）。已运行的实例先把主窗口切到前台（主窗口已关闭时重新打开），再处理链接，因此链接打开的辅助窗口在最前面。
- 一次启动最多处理 4 个链接，其余写入日志后忽略。在线更新安装后按原启动参数重启时不再处理链接。
- 同一启动参数也会被项目包导入检查一遍，并以“不是项目包文件”写入日志，这不影响链接的处理。

### 校验与白名单

链接是不可信输入，任何人都可以在网页或文档里放一个链接诱导用户点击。框架只接受登记过的动作，每个动作声明允许的参数和取值规则：

| 规则 | 取值 |
| --- | --- |
| `Rule::Id` | 1–64 个字母、数字或连字符，例如项目编号 |
| `Rule::Route` | `/` 开头，小写字母、数字、`/`、`-`，最长 64 字符，不能含 `//`；界面再按已知页面核对 |
| `Rule::Text(n)` | 1 到 n 个字符，不含控制字符 |

语法错误、未登记的动作、多余或缺少的参数、取值不合规则，都忽略整条链接并写入日志（只记录前 120 个字符，控制字符转义）。不是本应用 scheme 的参数不当作链接，留给其他处理（项目包）。

动作不应做不可撤销的事。删除、导出、改设置、发送数据这类操作不要做成链接动作；确需时由动作只打开对应页面，让用户在界面中确认。

### 登记动作

```rust
use crate::links::{self, LinkAction, Links, Rule};

let links = app.state::<Links>();
let register = |action: LinkAction| links.register(action).map_err(|e| e.localized());
register(links::open_project())?;
register(links::open_page())?;
register(
    LinkAction::handle("open-note", |app, link| {
        let params = Params::from([(PROJECT.to_owned(), link.params[PROJECT].clone())]);
        app.state::<Windows>().open(app, "note", params).map(|_| ())
    })
    .param(PROJECT, Rule::Id),
)?;
```

| 处理方式 | 写法 | 执行 |
| --- | --- | --- |
| Rust | `LinkAction::handle(名称, 函数)` | 在 Rust 中直接执行，函数返回 `Result<(), Text>`，错误写入日志。函数可能在启动时的主线程或转交时的异步任务中调用 |
| 界面 | `LinkAction::interface(名称)` | 放入待取队列并向主窗口发 `links:received`，主窗口界面调用 `links_take` 取走，由 [links.tsx](../src/app/links.tsx) 执行 |

`.param(名称, 规则)` 声明必填参数，`.optional(名称, 规则)` 声明可选参数。动作名重复或无效时 `register` 返回错误（`Text`），在 `setup` 中用 `.map_err(|e| e.localized())` 转为启动失败的原因。链接被拒绝的原因只写入日志，不显示给用户，因此保持中文、不进消息表。

框架内置两个界面动作，产品按需登记：

| 动作 | 参数 | 行为 |
| --- | --- | --- |
| `open-project`（`links::open_project()`） | `project` | 切换到该项目并回到首页。有未保存修改时与侧栏切换项目一样先询问，取消则不切换；项目不存在时提示失败原因 |
| `open-page`（`links::open_page()`） | `path` | 主窗口跳转到该页面，只接受项目、设置、授权、关于和产品登记的页面；离开页面时照常询问未保存修改 |

会切换当前项目或丢弃界面状态的动作必须遵守[未保存修改](editing.md#rust-侧发起的操作)的约定：交给界面经 `guard` 询问，或在 Rust 处理函数中先调用 `Unsaved::ensure_saved()`，有未保存修改时拒绝并写入日志。

示例 `open-note?project=<编号>` 打开该项目的备注窗口（单例，已打开时切到前台），不切换当前项目。

## 命令与事件

| 名称 | 方向 | 说明 |
| --- | --- | --- |
| `window_open { kind, params }` | 界面 → Rust | 打开辅助窗口，返回窗口标签 |
| `links_take` | 主窗口界面 → Rust | 取走等待界面处理的链接；其他窗口调用时返回空 |
| `links:received` | Rust → 主窗口 | 有链接等待界面处理 |
| `settings:changed` | Rust → 所有窗口 | 应用设置变化，载荷与 `get_settings` 相同 |

## 测试

- Rust 单元测试：[windowing.rs](../src-tauri/src/windowing.rs)（类型登记与校验、单例、参数、窗口数上限、命令白名单、随主窗口关闭与项目绑定）、[links.rs](../src-tauri/src/links.rs)（解析、拒绝的写法、白名单与参数规则、队列、读取配置）、[window_state.rs](../src-tauri/src/window_state.rs)（版本 1 迁移、按类型读写、无效项、错开）、[unsaved.rs](../src-tauri/src/unsaved.rs)（各窗口各自询问、关闭主窗口时的汇总与取消、隐藏到托盘时辅助窗口不参与、托盘退出与安装更新先询问所有辅助窗口）、[webview_health.rs](../src-tauri/src/webview_health.rs)（辅助窗口的选项）。
- 前端测试：[windows-links.test.tsx](../tests/windows-links.test.tsx)。
- 冒烟测试：[windows.spec.ts](../smoke/windows.spec.ts)，托盘隐藏时的辅助窗口见 [tray.spec.ts](../smoke/tray.spec.ts)，见[测试](testing.md#当前用例)。

## 已知限制

- 开发版不注册 scheme；正式版的注册只在安装时写入，便携运行（不经安装包）没有协议链接。
- 同一类型的多个窗口共用一项位置记忆。
- 两个窗口同时编辑同一项目的同一份数据时，后保存的覆盖先保存的；示例备注只在窗口获得焦点、且没有未保存修改时重新读取。
- 模块设置与项目设置的变化不广播到其他窗口。
- 辅助窗口不显示授权、更新、项目包导入和异常退出后的诊断提示，这些只在主窗口出现。
