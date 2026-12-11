# 未保存修改、撤销重做与快捷键

编辑类产品必须保证用户的修改不会被静默丢弃。框架提供三件配套的东西：

| 能力 | 入口 | 作用 |
| --- | --- | --- |
| 未保存登记 | [unsaved.tsx](../src/app/unsaved.tsx) 的 `useUnsavedChanges` | 业务模块声明“我有未保存的修改”，框架汇总后在关窗、切换项目、删除当前项目、安装更新、离开页面前询问 |
| 撤销栈 | [history.ts](../src/app/history.ts)、[editing.tsx](../src/app/editing.tsx) 的 `useUndoHistory` | 快照式撤销重做，合并连续输入，有上限和保存点，按项目隔离 |
| 快捷键 | [shortcuts.tsx](../src/app/shortcuts.tsx) 的 `useShortcut` | 集中注册，分全局 / 页面作用域，输入框内默认让给原生行为，开发期报告冲突 |

只做查看的模块可以都不接。示例见 [ExamplePage.tsx](../src/product/ExamplePage.tsx) 的项目备注：编辑后标题栏出现“未保存”，`Ctrl+S` 保存，`Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` 撤销重做，关窗、切项目、离开页面都会先询问。

## 登记未保存修改

```tsx
const draft = useUndoHistory("");
useUnsavedChanges(`recipe:${projectId}`, draft.dirty, {
  label: t("recipe.title"),
  save: async () => {
    const { value, version } = draft;
    await call("recipe_save", { projectId, value });
    draft.markSaved(version);
  },
  discard: () => draft.reset(saved),
});
```

- **键**在全局唯一，建议带上模块名和项目编号。`dirty` 为 `true` 时登记，变为 `false` 或组件卸载时撤销登记。
- **`label`** 显示在确认对话框和标题栏提示中，传已经取词的文案。
- **`save`** 可选。返回的 Promise 失败（抛错）时，确认对话框保持打开并显示原因，操作不会继续。全部条目都提供 `save` 时对话框才显示“保存”按钮，否则只能“不保存”或“取消”。
- **`discard`** 可选，用户选择“不保存”时调用，用来把界面还原到已保存的内容。
- **`persistent`** 表示数据存放在页面之外（例如模块级 store），离开页面不会丢失，因此离开页面时不询问；其他拦截点照常询问。默认 `false`：修改保存在页面组件的状态里，随页面卸载而丢失。

`useUnsaved()` 返回：

| 成员 | 用途 |
| --- | --- |
| `dirty`、`entries` | 是否有未保存修改、当前登记的条目 |
| `confirm(reason)` | 有相关条目时弹出“保存 / 不保存 / 取消”，返回是否继续；没有时立即返回 `true` |
| `guard(reason, action)` | 先 `confirm`，同意后执行 `action`。执行期间的路由跳转不再触发离开页面的询问 |
| `saveAll()` | 依次保存所有提供了 `save` 的条目，失败时提示并返回 `false`。全局 `Ctrl+S` 调用它 |

页面中新的“会丢弃当前界面状态”的操作，同样用 `guard` 包起来。

有未保存修改时，标题栏应用名旁显示“未保存”标记（悬停列出条目），Windows 窗口标题前加 `*`，任务栏和 Alt+Tab 中可见。

## 拦截点

| 操作 | 位置 | 询问时机 |
| --- | --- | --- |
| 关闭窗口（标题栏按钮、Alt+F4、任务栏） | [unsaved.rs](../src-tauri/src/unsaved.rs)、`UnsavedProvider` | Rust 收到 `CloseRequested` 时，见下文；多个窗口见[多个窗口](#多个窗口) |
| 侧栏选择项目 | [Sidebar.tsx](../src/layout/Sidebar.tsx) | 调用 `projects_switch` 之前 |
| 项目页“切换” | [ProjectsPage.tsx](../src/pages/ProjectsPage.tsx) | 调用 `projects_switch` 之前 |
| 删除当前项目 | [ProjectsPage.tsx](../src/pages/ProjectsPage.tsx) | 删除对话框点“确认删除”之后、调用 `projects_delete` 之前；删除其他项目不询问 |
| 安装更新并重启 | [UpdateCard.tsx](../src/pages/UpdateCard.tsx) | 更新确认对话框之后、调用 `update_install` 之前；失败重试同样询问。其他窗口有未保存修改时由 Rust 让这些窗口各自询问，见[多个窗口](#多个窗口) |
| 离开页面 | `LeavePageGuard`（[App.tsx](../src/app/App.tsx)） | 路由路径变化前，只针对非 `persistent` 条目 |

不需要拦截的路径：

- **新建、复制、导入项目。** Rust 侧只在项目列表为空时自动打开新项目，此时没有打开的项目，也就没有未保存的修改；其余情况下当前项目不变。从文件关联导入（启动参数、第二实例转交）同理。
- **MCP。** 模板的 MCP 工具只读取当前项目，不切换项目。

### 关闭主窗口

1. 界面在汇总状态变化时调用 `unsaved_report` 把是否有未保存修改告诉 Rust，Rust 据此更新窗口标题。
2. 没有未保存修改时，Rust 直接放行关闭，不经过前端，前端是否正常都不影响关窗。
3. 有未保存修改时，Rust 阻止关闭，向界面发送 `window:close-requested`（载荷 `{ request }`）。界面收到后立即调用 `window_close_ack` 应答，再弹出确认；用户选择后调用 `window_close_resolve { request, proceed }`。继续关闭时 Rust 放行下一次关闭请求并重新关闭窗口，[window_state.rs](../src-tauri/src/window_state.rs) 照常保存窗口位置，[tasks.rs](../src-tauri/src/tasks.rs) 的 `on_exit` 照常取消后台任务。
4. 确认对话框打开期间再次关闭，窗口回到前台并保持对话框，不重复询问。
5. 产品开启托盘、用户开启“关闭窗口时最小化到托盘”时，关闭只隐藏主窗口，不询问也不丢弃未保存的修改，辅助窗口保持打开；托盘“退出”按上述流程询问，并且先询问所有辅助窗口，见[多个窗口](#多个窗口)与[托盘与开机自启动](tray-autostart.md#关闭窗口时最小化到托盘)。

**兜底。** 前端卡死、白屏或脚本已崩溃时窗口必须仍能关闭：

- 界面 3 秒内没有调用 `window_close_ack`，Rust 写日志后直接关闭窗口；
- 应答前用户再次关闭，同样直接放行；
- `UnsavedProvider` 卸载（根组件崩溃）时先报告“无未保存修改”。
- WebView2 的渲染进程或浏览器进程退出时，Rust 立即作废未保存标记和正在进行的关闭确认，窗口标题去掉 `*`，之后关窗直接放行，见[WebView 进程故障](diagnostics.md#与未保存修改的关系)。

取舍：限时只约束“应答”，不约束用户考虑多久，弹出对话框后用户可以一直不选。代价是界面在应答前卡住超过 3 秒时，未保存的修改会丢失；这种情况下界面本来也无法完成保存，与其让窗口关不掉、只能结束进程，不如按用户的关闭意图退出。应答之后才卡死的界面不在这一兜底范围内：正式版在 30 秒没有心跳后弹出“界面无响应”，可以选择重新加载或退出应用（未保存的修改丢失）；调试版只能通过任务管理器结束。

### 多个窗口

产品启用[辅助窗口](windows-and-links.md)后，每个窗口有自己的 `UnsavedProvider`、自己的登记和确认对话框，Rust 按窗口标签分别记录未保存状态和关闭确认，窗口标题的 `*` 也各自标记。`window:close-requested` 只发给要关闭的窗口，界面用 `getCurrentWebviewWindow().listen` 监听，不会收到其他窗口的请求。

| 操作 | 询问 |
| --- | --- |
| 关闭辅助窗口 | 只询问该窗口，流程与兜底同上 |
| 关闭主窗口 | 随主窗口关闭的辅助窗口中有未保存修改的，先在各自窗口弹出确认（同时弹出）。任一窗口选择“取消”，主窗口保持打开；全部保存或放弃并关闭后，主窗口再按自己的状态询问。没有未保存修改的辅助窗口在主窗口关闭后随之关闭 |
| 关闭主窗口到托盘 | 不询问。主窗口只隐藏，辅助窗口保持打开、照常编辑 |
| 托盘“退出” | 与关闭主窗口相同，但所有有未保存修改的辅助窗口（包括不随主窗口关闭的）都先在各自窗口询问；任一窗口取消则应用继续运行，之后关闭主窗口仍隐藏到托盘。全部确认后主窗口按自己的状态询问，主窗口关闭后应用退出。主窗口已关闭时只询问辅助窗口 |
| 安装更新 | 发起安装的主窗口照常询问；其他窗口有未保存修改时 `update_install` 先让它们各自询问并关闭，任一窗口取消则不安装并返回“已取消安装更新” |
| 删除项目 | 当前窗口照常询问；绑定该项目的其他窗口有未保存修改时 `projects_delete` 返回错误并切到那个窗口 |
| 切换项目、离开页面 | 只影响发起的窗口。绑定项目的辅助窗口不跟随主窗口切换项目 |

Rust 侧的 `Unsaved::ensure_saved()` 在任一窗口有未保存修改时拒绝；要退出应用的操作用 `Unsaved::confirm_auxiliaries(app).await` 让有未保存修改的辅助窗口各自询问，全部确认返回 `true`（这些窗口已关闭），任一取消返回 `false`。决策集中在 [unsaved.rs](../src-tauri/src/unsaved.rs) 的 `decide`，单元测试覆盖隐藏、汇总询问、托盘退出、取消与安装更新的等待。

### 离开页面

页面组件把草稿放在自己的状态里时，跳转到别的模块会卸载组件、丢失草稿，所以默认在路由路径变化前询问。这依赖数据路由的 `useBlocker`，因此应用使用 `createHashRouter` + `RouterProvider`，页面路由仍写在 `Shell` 的 `<Routes>` 中。

把草稿放在页面之外、离开页面不会丢失的模块，登记时传 `persistent: true` 即可不受此拦截。

### Rust 侧发起的操作

Rust 无法同步等待界面的确认。今后若在 MCP 工具、命令行参数、[协议链接](windows-and-links.md#协议链接)或其他 Rust 代码中加入会替换当前项目或丢弃界面状态的操作，先调用 `Unsaved::ensure_saved()`：界面有未保存修改时返回错误，操作拒绝执行并把原因返回给调用方，由用户在应用中保存或放弃后再试。

```rust
fn switch_project(&self, id: String) -> Result<Text, Text> {
    self.unsaved.ensure_saved()?;
    self.projects.switch(&id).map_err(Text::from)?;
    Ok(text!("recipes.switched"))
}
```

不经过上述约束、由 Rust 直接改变当前项目的情况下，按当前项目编号挂载的页面会被重新加载，草稿丢失。

## 撤销与重做

[history.ts](../src/app/history.ts) 是不依赖 React 的纯函数实现，每一步保存完整快照：

- `record(history, value, { merge })`：记录新值并清空重做。带相同 `merge` 键、与上一次间隔不超过合并窗口（默认 1 秒）的修改合并为一步，连续输入因此按“一段”撤销。
- `limit`（默认 100）限制可撤销的步数，超过时丢弃最早的步骤。
- `markSaved(history, version?)`：把某个版本记为保存点。撤销或重做回到保存点时 `isDirty` 为 `false`。异步保存时传发起保存时的 `version`，保存期间继续输入的内容仍算未保存。保存点所在的那一步不会被后续的连续输入合并，始终可以撤销回去。

快照适合文本、表单、几百 KB 以内的结构化数据。大文档或二进制数据应改用命令模式（保存“正向 / 反向操作”而不是整份快照），接口可以保持一致。

`useUndoHistory(initial, options)` 封装了上述函数，返回 `value`、`version`、`dirty`、`canUndo`、`canRedo`、`set(value, merge?)`、`undo`、`redo`、`markSaved(version?)`、`reset(value)`。它按当前项目隔离：当前项目变化时撤销栈清空并回到 `initial`，不会把上一个项目的步骤撤销到新项目里。从后端加载数据后用 `reset` 设置初始内容。

`useUndoShortcuts(history, { inInput, enabled })` 为页面注册 `Ctrl+Z`、`Ctrl+Y`、`Ctrl+Shift+Z`。

## 快捷键

```tsx
useShortcut("Ctrl+Enter", submit);
useShortcut("Ctrl+Z", history.undo, { inInput: editorRef });
useShortcut("F5", refresh, { scope: "global" });
```

- **写法。** 修饰键与按键用 `+` 连接，大小写和顺序不限。字母和数字按物理键位（`KeyboardEvent.code`）匹配，与输入法和大小写状态无关。
- **作用域。** `page`（默认）随组件挂载生效；`global` 在整个应用生效。同一组合同时存在时页面作用域优先，因此页面可以覆盖全局的 `Ctrl+S`。
- **输入框内。** 焦点在输入框、文本域、下拉框或可编辑区域时，默认不触发，交给 WebView 原生处理（文字撤销、全选等）。`inInput: true` 在所有输入框内接管；传 ref 时只接管该元素内部的输入框，示例的备注编辑区就是这样接管 `Ctrl+Z`，页面上其他输入框仍用原生撤销。
- **对话框。** 模态对话框打开时不触发应用快捷键，由对话框自己处理按键。
- **冲突。** 同一作用域重复注册同一组合时，开发构建在控制台报错，后注册的生效。`findConflicts` 可在测试中检查一组绑定。
- **显示。** 界面上显示快捷键时用 `formatShortcut(keys, t)`，修饰键名称与连接符在消息表 `shortcuts.*` 中；与动作组合时用 `t("shortcuts.hint", { action, keys })`，得到“撤销（Ctrl+Z）”。

框架内置的绑定：

| 组合 | 作用域 | 输入框内 | 行为 |
| --- | --- | --- | --- |
| `Ctrl+S` | 全局 | 生效 | `saveAll()` |

`Ctrl+Z` 等撤销组合没有全局绑定，没有接入撤销栈的页面保持 WebView 原生行为。

## 命令与事件

| 名称 | 方向 | 说明 |
| --- | --- | --- |
| `unsaved_report { dirty }` | 界面 → Rust | 汇总状态变化时调用 |
| `window:close-requested { request }` | Rust → 要关闭的窗口 | 有未保存修改时的关闭请求 |
| `window_close_ack { request }` | 界面 → Rust | 应答，返回 `false` 表示请求已超时放行，界面不再询问 |
| `window_close_resolve { request, proceed }` | 界面 → Rust | 用户的选择，`proceed` 为 `true` 时关闭窗口 |

窗口关闭和改标题都由 Rust 完成，不需要新增窗口权限。

## 已知限制

- 安装更新时在下载开始前询问。下载期间新产生的修改不受保护：安装程序启动时应用直接退出。
- 确认对话框打开期间又发生另一个拦截操作时，两者共用同一次选择。
- 刷新页面（开发版 `F5`）不询问，草稿随页面重新加载丢失。
- 界面进程崩溃后自动重新加载，草稿同样丢失，重新加载后的页面会提示这一点，见[WebView 进程故障](diagnostics.md#webview-进程故障)。
- WebView 右键菜单的“撤销”走原生撤销，不经过撤销栈；接管了撤销的文本域里两者可能交错。
