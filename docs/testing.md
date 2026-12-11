# 测试

模板的测试分四层，越往下越接近用户实际看到的应用，也越慢。改动时优先在能发现问题的最快一层补测试，冒烟测试只守住真实进程里才会出错的那一段。

| 层 | 命令 | 覆盖 | 发现不了 |
| --- | --- | --- | --- |
| Rust 单元测试 | `cargo test --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol` | 各模块的逻辑与文件格式：项目、设置迁移、授权、诊断包、后台任务、关窗拦截、WebView 故障的恢复策略与心跳判定、单实例命名管道、数据目录解析；用 `tauri::test` 的模拟运行时检查事件载荷 | 真实窗口、WebView2、`tauri.conf.json` 经代码生成后的运行时配置 |
| 命令表校验 | `pnpm typecheck`、`pnpm check:commands` | 前端调用的命令名、参数名与类型，见[前后端命令](commands.md) | Rust 返回结构体的字段改动 |
| 前端流程测试 | `pnpm test` | `tests/*.test.tsx` 在 jsdom 中渲染整个应用，`invoke` 与事件全部打桩，覆盖页面状态、按钮禁用、错误提示、事件与命令结果的先后顺序；`tests/template-sync.test.ts` 在临时 Git 仓库中运行初始化与模板同步脚本；`tests/english.test.tsx` 把界面语言设为英文，检查项目、工作台、设置、授权、关于页的文本与 `aria-label`、`title` 等属性中没有中日韩字符，并覆盖设置页切换语言 | 打桩与真实后端不一致的地方 |
| 冒烟测试 | `pnpm smoke` | 构建调试版，启动真实进程和 WebView2 窗口，经真实 IPC 和事件走一遍主路径，检查磁盘上的结果、进程退出码与实例数量 | 正式版特有的行为、外部服务、系统对话框，见文末 |

CI 在每个 PR 上依次运行上面全部检查，冒烟测试放在最后，失败时上传截图与日志（artifact `smoke-results`）。

前端测试按中文可见文本定位元素，[tests/setup.ts](../tests/setup.ts) 把 jsdom 的系统语言固定为简体中文，需要英文界面的测试显式指定。

## 构建体积预算

`pnpm check:bundle` 读取 `pnpm build` 输出的 `dist/`：`index.html` 的入口脚本及其 `modulepreload` 是启动时加载的首屏脚本，其余 `assets/*.js` 是按需加载的 chunk。列出每个 chunk 的大小（压缩后、未 gzip，1 kB = 1000 字节）后，按 `package.json` 的 `bundleBudget` 检查：

| 字段 | 含义 | 模板取值 | 当前（参考） |
| --- | --- | --- | --- |
| `entryKB` | 入口脚本 `index-*.js`：应用壳、框架状态、文案、项目页 | 100 | 约 35 |
| `initialKB` | 首屏脚本合计：入口加上 `react`、`vendor` 等静态依赖 | 700 | 约 650 |
| `chunkKB` | 任意单个 chunk，与 Vite 的体积警告阈值一致 | 500 | 最大约 312（`react`） |

超出任一预算时命令失败。CI 在 `pnpm build` 之后运行它。

分块规则在 [vite.config.ts](../vite.config.ts) 的 `build.rolldownOptions.output.codeSplitting`：

- `react`：react、react-dom、react-router 与 scheduler。
- `vendor`：其余首屏用到的第三方依赖（青钢及其 Radix、日期选择器依赖，`@tauri-apps/api`，侧栏图标），带 `$initial` 标签，只收首屏静态导入链上的模块。只被某个按需页面用到的依赖留在该页面的 chunk 中，不会被拉进首屏。
- 各页面：框架的设置、关于、授权页与产品页面经 `load` 按需加载，见[页面注册](product.md#页面注册)。
- 语言包：简体中文以外的消息表（如 `en-US`）按需加载，见[添加一种语言](i18n.md#添加一种语言)。

超出预算时先看 `pnpm check:bundle` 的列表：新依赖若只在某个页面使用，确认它没有被首屏文件静态导入；确需放进首屏的，在同一 PR 中调高 `bundleBudget` 并写明原因。不要只调高 Vite 的 `chunkSizeWarningLimit`。

已知：青钢发布包中组件的 `forwardRef`、`memo` 调用没有 `/* @__PURE__ */` 标注，打包器无法删除未使用的组件。模板未使用的日期选择器等组件连同 `react-day-picker`、`date-fns` 合计约 95 kB 仍在 `vendor` 中，需在青钢构建中补上标注后才能去掉。

## 冒烟测试

### 本地运行

```powershell
pnpm smoke                    # 构建前端与调试版，然后运行全部用例
pnpm smoke:run                # 已构建过时直接运行
pnpm smoke:run -g "设置页"     # 只运行标题匹配的用例
```

需要 WebView2 Runtime，不需要下载浏览器或 WebDriver。`pnpm smoke:run` 使用 `src-tauri/target/debug/<Cargo 包名>.exe`，这必须是带 `--features custom-protocol` 构建、内嵌了最新 `dist` 的调试版；运行过 `pnpm dev` 之后，那里是连接开发服务器的版本，需要先用 `pnpm smoke` 重新构建。

运行期间桌面上会依次出现应用窗口和原生对话框，全部用例约 30 秒。用例通过页面内的事件操作界面，不移动系统鼠标，但请不要点击或关闭这些窗口。失败时，截图、应用日志、进程输出和页面结构快照保存在 `output/smoke/<用例名>/`。

每个用例结束后，夹具结束仍在运行的应用进程树和属于该用例的 WebView2 进程，再删除临时目录。

### 工作原理

[desktop.ts](../smoke/desktop.ts) 为每个工作区新建临时目录，启动应用时设置：

| 环境变量 | 值 | 作用 |
| --- | --- | --- |
| `LY_DESKTOP_DATA_DIR` | `<临时目录>\data` | 应用的数据目录，见下文 |
| `WEBVIEW2_USER_DATA_FOLDER` | `<临时目录>\webview` | WebView2 的缓存与浏览器进程隔离，不碰默认的 `<本地数据目录>\<应用标识>\EBWebView`，也不与正在运行的开发版共用浏览器进程 |
| `LY_DESKTOP_BROWSER_ARGS` | `--remote-debugging-port=0` | 调试构建把它追加到主窗口的浏览器参数，WebView2 自选空闲端口开放 CDP，端口写入 `EBWebView\DevToolsActivePort` |
| `LY_DESKTOP_TRAY_AUTOSTART` | 用例按需设置（`Workspace.variables`），如 `tray` | 调试构建临时开启[托盘与开机自启动](tray-autostart.md#调试与测试)，产品配置保持默认关闭 |

调试端口不经 WebView2 自己的 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 传入：在 GitHub 的 Windows 运行器上，WebView2 没有采用这个环境变量追加的参数（同一做法在开发机上生效），应用正常启动却始终不开放端口。`LY_DESKTOP_BROWSER_ARGS` 只在调试构建（`debug_assertions`）中生效，值为空时视同未设置，正式版忽略它。设置后主窗口的浏览器参数为配置值（未配置时为 wry 的默认值）加上该变量的内容。

夹具在启动超时的错误信息里附带可见窗口标题、WebView2 数据目录内容、WebView2 主进程命令行、进程输出和应用日志，用于定位只在 CI 上出现的启动问题。

夹具读到端口后用 Playwright 的 `connectOverCDP` 连接页面，再经真实 IPC 调用 `app_info`，确认应用报告的数据目录就是临时目录，否则立即结束进程并让用例失败。重启、再次启动、关窗退出都由夹具直接控制进程完成，因此可以检查退出码和退出耗时。

没有采用 tauri-driver 与 Edge WebDriver：msedgedriver 必须与本机 WebView2 Runtime 的版本匹配，而后者随系统自动更新，CI 镜像与开发机的版本也各不相同；tauri-driver 在 Windows 上只是转发给 msedgedriver，还需另行 `cargo install`。WebView2 自带的 CDP 没有版本配对问题，Microsoft 与 Playwright 都把它作为 WebView2 应用的自动化方式。代价是输入事件由 CDP 注入页面，不经过系统鼠标，标题栏拖动这类依赖系统消息的操作无法覆盖。

### 当前用例

| 用例 | 验证的真实行为 |
| --- | --- |
| 首次启动、新建项目、保存备注、重启 | 窗口可见；首屏为项目页；项目与备注写入数据目录；关窗后进程以 0 退出；重启后窗口仍正常出现，回到同一项目与备注 |
| 设置页 | 主题切换立即生效（页面的 `color-scheme`）并写入 `settings.json`；示例模块设置保存；重启后保留；MCP 默认关闭、端口 8765 |
| 示例报告 | `tasks:changed` 事件驱动进度条、当前步骤和标题栏任务入口；完成提示与报告写入启动时的项目；取消；生成中关窗时取消任务并在限时内以 0 退出，日志记录取消、没有超时，报告文件保持原样、没有临时文件残留 |
| 关于页 | 版本与 `tauri.conf.json` 一致；构建时间、源码修订已填写；数据目录与日志目录是重定向后的路径；授权未配置时没有提示 |
| 未保存修改时关窗 | 窗口标题带 `*`；标题栏按钮和系统关闭消息（WM_CLOSE）都被拦下并弹出确认，取消后进程仍在；选择保存后备注落盘并以 0 退出；界面卡住无法应答时，限时后仍关闭并以 0 退出 |
| WebView 进程故障 | CDP `Page.crash` 使渲染进程崩溃：日志有记录，页面自动重新加载并提示“界面意外重启，已恢复”与草稿丢失，窗口标题的 `*` 复位，随后关窗立即以 0 退出；连续结束渲染进程超过限额后弹出“界面多次意外退出”，关闭对话框后重新加载；结束 WebView2 浏览器进程后弹出“界面运行环境已退出”，关闭对话框以 0 退出，选择“重启应用”时旧进程以 0 退出、新进程接管数据目录并打开窗口 |
| 再次启动 | 第二个进程以 0 退出；已打开的窗口从最小化恢复且可见；仍只有这一个进程和一个页面 |
| 不同数据目录 | 两个实例同时运行、各自退出，数据互不可见 |
| 界面语言 | 设置页切换到 English 立即生效；重启后项目、工作台（含后台任务进度）、设置、授权、关于页都是英文，`<html lang>` 为 `en-US`，页面文字中没有中日韩字符（[language.spec.ts](../smoke/language.spec.ts)） |
| 启动失败 | 设置文件版本过高时原因写入日志与标准错误；只剩“无法启动应用”对话框，主窗口被隐藏；关闭对话框后进程以 1 退出 |
| 在新窗口中打开备注 | 备注窗口打开且绑定当前项目，再次打开复用同一窗口；未保存时关闭只在该窗口询问，保存后关闭，主窗口不受影响；`window-state.json` 为第 2 版并含 `note`；重开后位置保留，关闭主窗口以 0 退出 |
| 关闭主窗口时的汇总询问 | 备注窗口有未保存修改时先在备注窗口询问：取消则两个窗口都保留；选择“不保存”则一并关闭、以 0 退出且备注没有写入 |
| 托盘与辅助窗口 | 经环境变量开启托盘与“关闭时最小化到托盘”，备注窗口有未保存修改时关闭主窗口：主窗口隐藏、备注窗口保留且不询问，修改仍在；再次启动恢复主窗口；关闭托盘选项后关主窗口先在备注窗口询问，选择“不保存”后以 0 退出（[tray.spec.ts](../smoke/tray.spec.ts)） |
| 以协议链接启动 | 应用未运行时，启动参数中的 `open-note` 链接打开备注窗口；未登记的动作和不合规的参数写入日志后忽略 |
| 运行时收到协议链接 | 第二个进程转交链接后以 0 退出；已运行的应用按 `open-project` 切换项目，按 `open-note` 打开对应项目的备注窗口 |

命令返回值与前端类型是否一致，通过界面是否正确显示返回的数据间接覆盖：项目列表、当前项目、备注、设置、MCP 状态、任务快照、应用信息和授权状态都在用例中显示并被断言。

### 为派生产品添加用例

在 `smoke/` 下新建 `*.spec.ts`，从 `./desktop` 引入 `test` 与 `expect`：

```ts
import { expect, test } from "./desktop";

test("导入配方 → 列表显示新配方，重启后仍在", async ({ workspace }) => {
  const ws = workspace();
  let app = await ws.launch();
  await app.page.getByRole("link", { name: "配方", exact: true }).click();
  // …
  expect(await app.close()).toBe(0);
  app = await ws.launch();
  await expect(app.page.getByText("配方 A", { exact: true })).toBeVisible();
  expect(await app.close()).toBe(0);
});
```

- `workspace()` 新建一个隔离的工作区，可多次调用得到互不相干的数据目录。工作区默认在 `settings.json` 中写入 `language: "zh-CN"`，界面不随运行机器的 Windows 语言变化，用例可以按中文文本定位；需要其他语言时先调用 `ws.useLanguage("en-US")`，或像 [language.spec.ts](../smoke/language.spec.ts) 那样在界面上切换。`ws.launch()` 启动并连接应用，同一工作区可反复启动以验证重启；`ws.start()` 只启动进程（不连接页面），`ws.launchAgain()` 再次启动并等待其退出；三者都可传入额外的启动参数，例如协议链接；`app.page` 始终是主窗口，`app.pages()` 列出全部窗口，`app.auxiliary(路由)` 等待并返回该路由的辅助窗口；`ws.dataDir` 用于检查磁盘结果，`ws.logs()` 读取应用日志。
- 渲染进程崩溃后，Playwright 的页面对象不再可用，界面重新加载后调用 `app.reconnect()` 重新连接，返回新的页面（`app.page` 同步更新）。
- 原生对话框用 `visibleWindowTitles(pid)` 按标题检查是否出现，用 `closeWindowTitled(pid, 标题)` 关闭（相当于按 Esc），用 `clickDialogButton(pid, 标题, 按钮编号)` 点击 rfd 对话框的自定义按钮。应用自行重启出的新进程用 `childProcesses(pid)` 找到后交给 `ws.adopt(pid)`，用例结束时一并结束。
- 模拟系统关闭用 `closeWindowTitled(pid, 标题)` 只向主窗口发送 WM_CLOSE。`closeWindows(pid)` 会把进程所有可见顶层窗口一起关掉，包括事件循环的透明目标窗口，此后应用内跨线程的窗口操作全部失败，只适合用来直接结束应用。
- 新增界面文案后，`tests/` 与冒烟测试按中文可见文本定位元素；英文界面下有没有遗漏，由 `english.test.tsx` 与 `language.spec.ts` 在主要页面上查找中日韩字符兜底，新增页面时把它加入这两处的页面列表。
- 按角色与可访问名称定位元素（`getByRole`、`getByText`），不要依赖类名和 DOM 层级，这样页面重排或组件库升级后仍然稳定。
- 等待用 `expect(…).toBeVisible()`、`expect.poll` 这类会重试的断言，不要写固定的 `waitForTimeout`。
- 只放“真实进程里才会出错”的检查：事件、文件落盘、进程生命周期、Rust 与前端的数据衔接。纯界面逻辑放在 `tests/` 的 jsdom 测试里。
- 不测需要外部服务的功能（授权激活、在线更新下载）和系统对话框（导入导出、诊断包的保存位置）。业务模块的长任务把步骤时长做成参数，冒烟测试使用较短的时长或在中途取消。
- 每个用例控制在十几秒内，宁可少而稳。

## 数据目录重定向

调试构建读取环境变量 `LY_DESKTOP_DATA_DIR`，用它代替默认的 `<本地数据目录>\<应用标识>\development`。冒烟测试靠它把应用指到临时目录；开发时也可以用它临时换一份干净或特定的数据，而不动日常使用的开发数据：

```powershell
$env:LY_DESKTOP_DATA_DIR = "D:\scratch\ly-desktop"; pnpm dev
```

- 只在调试构建（`debug_assertions`）中生效，正式版忽略该变量，始终使用 production 目录。
- 值为空时视同未设置。值必须是绝对路径，不能含 `..`，也不能落在应用自己的本地数据目录（`<本地数据目录>\<应用标识>`）之内，否则启动失败并提示原因。
- 数据目录决定一切本地状态：设置、项目、日志、授权存储、窗口位置和实例锁。“关于”页与日志首行“应用启动 data_dir=…”显示实际使用的目录。
- 单实例按数据目录区分，指向不同目录的实例可以同时运行；指向同一目录时，再次启动照常转交给已运行的实例。
- WebView2 的缓存不在数据目录中，需要一并隔离时另设 `WEBVIEW2_USER_DATA_FOLDER`。

不让正式版生效的理由：

- 正式版的数据就是用户的真实数据。环境变量会被子进程继承，也可能被设成系统级后遗忘，一旦生效，应用会悄悄打开另一份数据，用户看到的是项目和设置“丢失”。
- 正式版可能被指到开发版目录或其他产品的目录，较新的版本会迁移并改写旧版本无法读取的文件。
- 冒烟测试运行的调试版与正式版来自同一份源码，差别只在 `debug_assertions` 分支（数据子目录名、控制台窗口），以及正式版的编译优化。需要验证正式版时，用安装包在干净的 Windows 实例上手动验收。

变量名带有模板的名称。派生产品可以改成自己的名称，改动 [instance.rs](../src-tauri/src/instance.rs) 的 `DATA_DIR_VARIABLE` 和 [desktop.ts](../smoke/desktop.ts) 中同名常量即可；不改也只影响开发者本机的调试版。不要把该变量设为用户或系统级环境变量。

## 冒烟测试未覆盖的部分

- 正式版：production 目录、无控制台窗口、编译优化、安装与卸载、在线更新的下载与安装。
- 系统对话框：项目导入导出、诊断包保存位置的文件选择框。
- 界面无响应：WebView2 上报的无响应依赖其内部的挂起检测，心跳超时要 30 秒且调试版只写日志，两者由 `webview_health.rs` 的单元测试覆盖判定逻辑。
- 需要外部服务的功能：授权激活与续期。
- 依赖系统窗口消息的操作：标题栏拖动、双击最大化、窗口切到前台（CI 与后台运行时系统可能拒绝前台切换，用例只检查窗口从最小化恢复且可见）。
- 调试版与正式版默认目录的隔离：冒烟测试不访问真实数据目录，这一点由 `instance.rs` 中管道名与数据目录解析的单元测试保证。
