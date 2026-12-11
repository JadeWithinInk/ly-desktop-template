# 崩溃记录与诊断包

现场出问题时，Rust panic、前端错误和 WebView 进程故障都会写进[运行日志](framework-proposal.md#运行日志)。现场人员在“关于”页导出诊断包，把 zip 交给技术支持即可，不需要远程登录或逐个查找文件。派生产品配置了接收服务时，也可以经用户确认后[直接回传给技术支持](#回传给技术支持)。

## 写入日志的错误

### Rust panic

日志初始化完成后，[crash.rs](../src-tauri/src/crash.rs) 安装 panic hook。每次 panic 写一条 `ERROR panic:` 记录，包含 panic 信息、线程名称与编号、源码位置和完整回溯。日志文件不做缓冲，写完立即刷新，随后交给 Rust 默认的 panic 处理。正式版不带调试符号，回溯中的函数名可能只显示地址。

panic 之后的表现取决于它发生的位置：

| 发生位置 | 之后的表现 |
| --- | --- |
| `setup` 中的错误或 panic（Tauri 把 `setup` 返回的错误也转为 panic） | 事件循环捕获后重新抛出，`main` 捕获后先隐藏本进程已创建的窗口，再弹出“无法启动应用”对话框显示原因，进程以退出码 1 结束 |
| 主线程事件循环中的其他 panic | 同上，对话框标题为“应用异常退出”，并给出日志目录 |
| 未标 `async` 的同步命令（在 WebView2 回调中执行） | panic 不能越过 Windows 回调展开，进程直接终止，日志中保留记录 |
| `async` 命令、`#[tauri::command(async)]` 命令和 `tauri::async_runtime::spawn` 的任务 | 运行时只结束该任务，应用继续运行。异步命令对应的前端调用不会得到结果 |
| `spawn_blocking` | 调用方收到 `JoinError`，模板的项目、授权等命令将其转为错误文本 |

日志初始化之前发生的启动失败（例如数据目录被另一个实例占用、日志目录不可写）没有日志可写，仍由 `main` 弹出“无法启动应用”对话框说明原因。

业务模块的命令和后台任务应当返回错误而不是 panic。需要长期运行的后台任务意外结束后，模块应自行发现并恢复或提示用户。

### 前端错误

以下三类错误通过 `log_frontend_error` 命令写入同一份日志，记录类型、当前路由、错误信息和堆栈：

- [ErrorBoundary](../src/layout/ErrorBoundary.tsx) 捕获的页面渲染错误，附带 React 组件栈；按需加载的页面文件载入失败也归入此类，堆栈以 `PageLoadError` 开头（见[页面注册](product.md#页面注册)）；
- `window` 上未捕获的异常（`error` 事件）；
- 未处理的 Promise 拒绝（`unhandledrejection` 事件）。

上报逻辑在 [errors.ts](../src/app/errors.ts)，在 [main.tsx](../src/main.tsx) 中注册全局监听。浏览器预览（`pnpm dev:web`）中没有桌面后端，不上报。为避免渲染死循环刷爆日志，两端都有限制：

| 限制 | 前端 | Rust |
| --- | --- | --- |
| 频率 | 每 10 秒最多发送 10 条，超出的直接丢弃 | 每 60 秒最多记录 20 条。超出时记一条“前端错误过于频繁”，下一时段开始时记录上一时段丢弃的条数 |
| 长度 | 信息 4 KiB、堆栈 16 KiB（按字符截断） | 信息 4 KiB、堆栈 16 KiB、路由 512 字节，截断处注明原长度 |

业务代码自己捕获并处理的错误不会自动上报。需要留下记录时，在页面中调用 `reportError("error", error)`，或在 Rust 侧用 `tracing` 记录。

## WebView 进程故障

界面运行在 WebView2 的子进程中，这些进程崩溃或卡死时 Rust 进程本身完好，但窗口会白屏或失去响应。[webview_health.rs](../src-tauri/src/webview_health.rs) 在每个窗口创建后（主窗口见 [window_state.rs](../src-tauri/src/window_state.rs)，辅助窗口见 [windowing.rs](../src-tauri/src/windowing.rs)）订阅该窗口 WebView2 的 `ProcessFailed` 事件，并用前端心跳兜底检测卡死。每个窗口的恢复状态、频率限额、心跳和恢复提示各自独立，下文以主窗口为例，辅助窗口的差别见[辅助窗口](#辅助窗口)。

每次故障写一条目标为 `webview` 的日志，第一行以“WebView 进程故障：”开头写故障类型与原因，其后每项一行：窗口标签（`窗口：main`、`窗口：aux-note-1`）、退出码（十进制和十六进制）、进程描述和出错模块路径（WebView2 提供时）、采取的处理，以及是否丢失了未保存的修改，写完立即刷新。用户在对话框中的选择另记一条，例如“界面多次意外退出：用户选择重新加载”。

| 故障 | 表现 | 处理 |
| --- | --- | --- |
| 渲染进程退出（崩溃、被结束、内存不足等） | 窗口白屏，页面状态全部丢失 | 自动重新加载当前页面，路由保留。60 秒内最多 3 次，第 4 次起停止自动重新加载，弹出“界面多次意外退出”：重新加载 / 退出应用 |
| 渲染进程无响应（WebView2 上报） | 界面卡住，操作没有反应 | 弹出“界面无响应”：等待 / 重新加载 / 退出应用 |
| 页面心跳超时 | 同上。用户没有操作时 WebView2 不会上报，由心跳发现 | 正式版同上；调试版只写日志，见下文 |
| 浏览器进程退出 | 整个 WebView2 运行环境退出，无法在原窗口中恢复 | 弹出“界面运行环境已退出”：重启应用 / 退出应用 |
| 子框架渲染进程、GPU、工具、沙箱辅助、插件等进程退出 | 主页面不受影响，WebView2 按需重新启动这些进程 | 只写日志 |

对话框是原生的（rfd 的任务对话框），属于主窗口，打开期间主窗口不能操作也不能关闭。用 Esc 或标题栏按钮直接关闭对话框时，取破坏最小的选择：“界面多次意外退出”视为重新加载（页面已经没了），“界面无响应”视为等待，“界面运行环境已退出”视为退出应用（没有可用的界面）。

- **频率限制。** 按自动重新加载的时间做 60 秒滑动窗口。从对话框手动重新加载后，若仍在窗口内再次崩溃，直接再次询问，不会形成无休止的重载循环。对话框里的“重新加载”回到应用首页而不是原路由，避免同一页面反复触发崩溃。
- **无响应时重新加载。** 卡住的渲染进程无法执行重新加载，应用结束本 WebView2 环境中的渲染进程（`ICoreWebView2Environment8::GetProcessInfos` 中类型为渲染进程的项），随后按渲染进程退出重新加载当前页面，这一次不计入频率限额。选择“等待”后 30 秒内不再询问，心跳重新计时。
- **重启应用。** 调用 Tauri 的 `request_restart`：先正常退出（`on_exit` 照常取消后台任务），再以原启动参数启动新进程。新进程获取单实例锁时旧进程已经退出，冒烟测试覆盖了这一点。

### 辅助窗口

[多窗口](windows-and-links.md)的辅助窗口按同样的规则处理自己的故障，差别在于只影响该窗口：

- 对话框属于该窗口；“界面多次意外退出”与“界面无响应”中的“退出应用”换成“关闭窗口”（关闭时未保存的修改已丢失）。
- 自动重新加载和对话框里的“重新加载”都回到该窗口自己的地址（路由与参数），不回应用首页。
- 浏览器进程由所有窗口共用。它退出时主窗口询问重启或退出，辅助窗口写入日志后关闭自己；主窗口已关闭时由辅助窗口询问。

### 心跳

[recovery.tsx](../src/app/recovery.tsx) 的 `installHeartbeat` 在 [main.tsx](../src/main.tsx) 中启动，每个窗口各自运行：每 5 秒调用 `webview_heartbeat { visible }`（Rust 按调用的窗口归属），页面可见性变化时立即调用一次。Rust 的后台线程每秒检查一次，页面可见且 30 秒没有心跳时判定无响应。为了不误判：

- **页面不可见**（窗口最小化等）时浏览器会节流定时器，最长每分钟才执行一次，此时不判定。重新可见时页面立即发送心跳。
- **窗口隐藏或最小化**（例如主窗口隐藏到[托盘](tray-autostart.md)）时页面可能来不及报告自己不可见，Rust 直接查询该窗口的句柄，期间不判定，重新显示后重新计时。主窗口与辅助窗口各自按自己的句柄判断。
- **页面加载中**不判定：第一次心跳之前不计时，重新加载后同样等新页面的第一次心跳。
- **系统休眠、进程被挂起**：检查线程两次运行相隔超过 5 秒，说明系统睡眠、休眠或 Rust 进程被调试器暂停过，重新计时。
- **前端调试器断点**：调试版可以用开发者工具在断点处暂停页面脚本，这与卡死无法区分。因此调试版的心跳超时只写日志并注明“可能停在断点上”，不弹对话框；正式版未启用 Tauri 的 `devtools` 特性，没有开发者工具，不存在这种情况。WebView2 自己上报的无响应基于用户操作得不到响应，两种构建都会询问，调试时在断点处操作页面可能触发，选择“等待”即可。

取舍：30 秒远长于 WebView2 自身的检测，心跳只用来发现“没人操作时卡住”的情况（例如页面定时任务陷入死循环），不追求及时。正常页面不应有长达数秒的同步计算，确实需要的放到 Rust 后台任务或 Web Worker 中。

### 与未保存修改的关系

渲染进程或浏览器进程退出时，原页面连同其中尚未保存的草稿已经不存在，无法再保存。Rust 在故障发生时复位[未保存修改](editing.md)的状态：清除未保存标记（窗口标题去掉 `*`），作废正在进行的关闭确认，并在日志中注明“界面中未保存的修改已随页面丢失”。因此：

- 崩溃后（包括对话框弹出前、自动重新加载完成前）关闭窗口立即放行，不必等 3 秒兜底。已应答（`window_close_ack`）后才崩溃的关闭请求原本会一直提醒一个已不存在的页面，现在也会放行。
- 无响应时页面还在，可能恢复，不复位；用户选择重新加载时才复位。卡住期间关闭窗口仍按 3 秒兜底处理。
- 重新加载后的页面调用一次 `webview_recovery_take` 取恢复提示（取后即清除），用 snackbar 显示“界面意外重启，已恢复。”或“界面无响应，已重新加载。”。崩溃前有未保存修改时追加“未保存的修改已丢失”，并保持显示直到用户关闭。文案在消息表 `recovery.*`。
- 重启应用后的新进程不显示提示，重启前的对话框已经说明。

### 诊断包中的故障记录

完整的故障历史在日志中，搜索“WebView 进程故障”或目标 `webview` 即可。诊断包另有 `modules/webview/faults.json`，列出本次运行最近 20 条故障记录（时间、窗口标签、类型、原因、退出码、进程描述、出错模块、处理、是否丢失未保存修改）和 WebView2 运行时版本，重启前的记录只在日志中。记录不含页面地址、页面内容和项目数据，诊断包的收集范围不变。

### 已知限制

- 无响应时“重新加载”按 WebView2 环境结束渲染进程，同一环境中其他窗口的渲染进程也会被结束：它们按渲染进程退出自动重新加载（计入各自的限额），其中未保存的修改丢失。
- 子框架（iframe）的渲染进程退出只写日志，不重新加载。
- 自动重新加载保留路由，但页面状态（表单、草稿、滚动位置）全部丢失；崩溃前已经写盘的数据不受影响。
- 浏览器进程退出后只能重启整个应用。WebView2 运行时本身损坏或被卸载时，重启后仍会启动失败。
- 心跳要 30 秒才判定，此前界面看起来只是卡住。
- 原生对话框的文字在 Rust 中，写在 Rust 消息表里，用 `Text::localized()` 按界面语言渲染（与启动失败对话框一致），不走前端消息表；设置读取之前的启动失败对话框按系统语言显示。

## 诊断包

“关于”页的“诊断信息”卡片提供“导出诊断包”。点击后用系统保存对话框选择位置，默认文件名为 `diagnostics-<本地时间>.zip`。生成在后台线程进行，期间可以继续使用应用；失败时卡片显示原因，日志中也会记录。诊断包不能保存在应用数据目录内。生成过程先写同目录的临时文件，成功后才替换目标文件，失败不会留下半个 zip。

### 包内文件

| 文件 | 内容 |
| --- | --- |
| `manifest.json` | 清单：格式与版本、生成时间、每个文件的路径、字节数和说明、日志上限、被截断和被略去的日志、各业务模块的收集结果、生成时的提示，以及排除项说明 |
| `app.json` | 应用名称、版本、源码提交、构建时间、数据目录与日志目录、导出时间、操作系统（产品名、版本号、内部版本与修订号、架构） |
| `settings.json` | 用户设置文件，含框架设置和全部模块设置（含未注册模块的数据）。疑似凭据的字段值替换为 `<已隐去>`，见下文 |
| `license.json` | 授权状态摘要：状态、提示文字、是否已配置、授权编号、到期时间与提醒时间 |
| `projects.json` | 项目概况：项目目录数量、当前项目编号，以及每个项目的编号、格式版本或无法读取的原因，残留的暂存或待删除目录数量 |
| `services.json` | 本机 MCP 的运行状态与端口，在线更新的启用状态、更新源地址和是否配置了验签公钥，诊断回传的启用状态、接收地址和配置是否有效（不含请求头） |
| `logs/` | 保留期内的日志，见下文 |
| `modules/webview/faults.json` | 本次运行最近的 WebView 进程故障与 WebView2 运行时版本，见上文 |
| `modules/<模块名>/` | 业务模块追加的内容 |

日志按“当前写入的文件优先，其余按修改时间从新到旧”的顺序放入，未压缩总量上限为 64 MiB。放到某个文件时剩余额度不足，只保留该文件末尾的完整行，文件开头加一行说明，清单中该文件的 `truncatedFrom` 记录原始字节数。更早的文件不再放入，列在清单的 `omittedLogs` 中。日志按原样放入，不做内容过滤。

### 不进入诊断包的内容

诊断包按白名单收集，只读取上表列出的来源，数据目录中的其他文件一律不读取：

- 授权模块的本机存储 `licensing/`：设备私钥、证书、校验状态与进程锁。`license.json` 只含上表的非秘密字段。
- 激活凭据。它只在激活请求中使用，不写入磁盘和日志。签发私钥只在授权服务端。
- 项目的 `portable/` 与 `local/` 内容。项目名称和描述也不放入：它们常带客户、产品或产线名称，而排查问题用项目编号即可对照日志。`projects.json` 只从 `project.json` 取格式版本并核对编号。
- 设置备份 `settings.backup-*.json`、`settings.broken-*.json`、项目包、临时文件和日志目录中的非日志文件。

`settings.json` 由各业务模块自由存放内容，模板无法逐项判断哪些是秘密，因此按字段名兜底：名称（忽略大小写、下划线和连字符）以 `key` 结尾、等于 `pin`，或含有 `password`、`passwd`、`secret`、`token`、`credential`、`privatekey`、`apikey`、`accesskey`、`authorization`、`cookie` 的字段，值替换为 `<已隐去>`，清单的 `notes` 记录隐去的个数。这只是兜底：密码、令牌等凭据不应放进设置文件，应保存在 Windows 凭据管理器或用 DPAPI 保护的本机文件中。日志同样按原样导出，业务模块不得在日志中记录凭据。

## 回传给技术支持

派生产品配置了接收服务后，“诊断信息”卡片多出“发送给技术支持”，现场人员确认内容后直接上传诊断包，不必再手工发送 zip。模板没有自己的服务端，默认关闭；未配置时界面上不出现任何回传入口，只能导出。

### 配置

回传目标由 [diagnostics.json](../src-tauri/diagnostics.json) 决定，与 [updater.json](../src-tauri/updater.json) 一样在构建时内嵌，属于产品区文件：

```json
{
  "enabled": true,
  "endpoint": "https://support.example.com/v1/diagnostics",
  "product": "qa-inspector",
  "headers": { "X-Product-Key": "qa-inspector-2026" },
  "maxBytes": 33554432
}
```

| 字段 | 说明 |
| --- | --- |
| `enabled` | 是否启用。`false` 时其余字段不生效 |
| `endpoint` | 接收地址，必须是 HTTPS，不能带用户名或密码。开发构建另外允许 `http://127.0.0.1`、`http://localhost` 等本机地址，便于[本地联调](#本地联调) |
| `product` | 可选的产品标识，原样放进元数据，便于一个服务端区分多个产品。只能含字母、数字、`.`、`-`、`_`，最长 64 个字符 |
| `headers` | 可选的附加请求头，例如产品级的接入键。`Host`、`Content-Type`、`Content-Length`、`Transfer-Encoding`、`Connection`、`Expect`、`User-Agent`、`Idempotency-Key` 由应用设置，不能在这里指定 |
| `maxBytes` | 单个诊断包的上限，1 MiB–512 MiB，默认 32 MiB，应与服务端的限制一致 |

配置有误时卡片显示原因，不提供发送；`node scripts/release.mjs preflight` 也按同样的规则检查，启用且有误时发版失败。随安装包分发的请求头任何人都能从程序中取出，只能用来区分产品或限流，不能当作访问凭据，见[鉴权建议](#鉴权建议)。

### 用户同意

回传只在用户明确选择后进行：

- **手动发送。** 点击“发送给技术支持”后先弹出确认框，列出将发送的内容（与导出的诊断包相同，见[包内文件](#包内文件)，包括已注册业务模块的 `modules/<模块名>/`）、额外附带的元数据和[不进入诊断包的内容](#不进入诊断包的内容)，以及接收服务的主机名。用户可以填写问题描述（最多 4000 字）和联系方式（最多 200 字），两者都可留空。点击“同意并发送”才开始上传，取消则什么也不发送。
- **上次异常退出的提示。** 应用启动时发现上次运行没有正常结束，弹出“上次运行异常退出”，用户可选择“查看并发送”（进入同一个确认框，元数据带上上次运行的信息）或“不发送”。无论选哪个，本次运行内不再询问。
- **异常退出后自动发送。** 卡片中的“异常退出后自动发送诊断包”默认关闭，保存在应用设置 `settings.json` 的 `diagnosticsAutoSend` 字段。开启后，启动时发现上次异常退出就直接在后台发送一份诊断包（没有问题描述和联系方式），不再弹出提示。

上传作为不属于项目的[后台任务](tasks.md)运行，标题栏的任务中心显示进度并可取消，结束时弹出提示；卡片中显示最近一次发送的进度、回执编号或失败原因。同一时间只发送一份。应用退出时，进行中的上传按后台任务的约定被取消。

### 判断上次异常退出

运行标记 `diagnostics/session.json` 位于数据目录，记录进程号、启动时间和版本：

| 时机 | 标记 |
| --- | --- |
| 启动完成（`setup` 末尾） | 读出旧标记判断上次运行，再写入本次的标记 |
| 正常退出（`RunEvent::Exit`，包括关闭窗口、未保存确认后退出） | 删除。本次运行中发生过 panic（例如异步任务中的 panic，应用仍继续运行）时改为写入“已结束、发生过 panic” |
| 在线更新启动安装程序后退出（`on_before_exit`，此时进程直接调用 `std::process::exit`，不会触发 `RunEvent::Exit`） | 同正常退出。安装程序未能启动、应用继续运行时重新写入 |
| 进程崩溃、被结束、`main` 弹出“应用异常退出”后退出 | 保留，下次启动判为“异常退出” |

标记写在数据目录内，只有取得[单实例](dependencies.md#单实例)租约的首个进程会运行 `setup`；把启动参数转交给已运行实例的第二个进程不读写标记，因此重复启动不会误报。更新后按原参数重启（`relaunched_after_update`）只影响是否重复导入项目包，与标记无关：安装前已按正常退出清除标记。启动失败（例如设置文件来自更高版本）发生在写入标记之前，不会留下标记。Windows 关机或注销时如果应用来不及处理退出事件，下次启动会被判为异常退出。

### 发送的内容

一次上传包含诊断包本身和一份元数据：

| 元数据字段 | 内容 |
| --- | --- |
| `format`、`version` | 固定为 `ly-desktop-diagnostics-upload` 和 `1` |
| `uploadId` | 本次上传的随机编号，重试时不变，同时作为 `Idempotency-Key` 请求头 |
| `installId` | 匿名安装编号：首次发送时随机生成（UUID v4），保存在数据目录的 `diagnostics/install-id`。不取任何机器指纹，删除数据目录即重新生成。用于技术支持把同一台设备的多次上传关联起来 |
| `product` | 配置中的产品标识 |
| `trigger` | `manual`（用户确认发送，包括从异常退出提示进入）或 `automatic`（按设置自动发送） |
| `app` | 应用名称 `name`、版本 `version`、源码提交 `commit`、构建时间 `builtAt` |
| `description`、`contact` | 用户填写的问题描述和联系方式，未填为空字符串 |
| `previousRun` | 异常退出后发送时为 `{ ending, startedAt, version }`，`ending` 为 `abnormal`（未正常结束）或 `panicked`（正常退出但运行中发生过 panic）；否则为 `null` |
| `bundle` | 诊断包文件名 `fileName`、字节数 `bytes` 与 SHA-256 `sha256` |
| `createdAt` | 发送时间 |

隐私边界与导出完全相同：诊断包按同一份白名单生成，不含授权凭据、设备密钥、项目内容、项目名称和描述，设置中疑似凭据的字段值已隐去。额外发送的只有上表的元数据，安装编号是随机值，不能反推出设备或用户。

诊断包先生成到数据目录的 `diagnostics/outbox/`。压缩后超过 `maxBytes` 时按比例减少日志重新生成一次（清单中的 `logBudgetBytes` 和 `truncatedFrom` 会反映出来），仍然超过则不发送。发送成功后删除本地文件；失败时保留并在结果中给出完整路径，现场人员可以稍后重试，或把这个文件通过其他方式交给技术支持（也可以重新“导出诊断包”）。`outbox/` 最多保留最近 3 个未发送的包。用户取消时删除。

### 服务端接口约定

客户端发送一个 `POST` 到 `endpoint`：

```http
POST /v1/diagnostics HTTP/1.1
Content-Type: multipart/form-data; boundary=ly-diagnostics-…
Content-Length: 1834921
Idempotency-Key: 6f1c…（与 metadata.uploadId 相同）
User-Agent: ly-desktop-diagnostics/1
X-Product-Key: …（diagnostics.json 的 headers）

--ly-diagnostics-…
Content-Disposition: form-data; name="metadata"
Content-Type: application/json; charset=utf-8

{"format":"ly-desktop-diagnostics-upload","version":1,"uploadId":"…","installId":"…",…}
--ly-diagnostics-…
Content-Disposition: form-data; name="bundle"; filename="diagnostics-20261211-101500-6f1c2a3b.zip"
Content-Type: application/zip

<zip 内容>
--ly-diagnostics-…--
```

`metadata` 部分总在 `bundle` 之前，服务端可以先读元数据再流式保存 zip。请求不跟随重定向。

服务端应答：

| 状态码 | 含义 | 客户端行为 |
| --- | --- | --- |
| `2xx` | 已接收。响应体可以是 `{"receipt": "R-20261211-0042"}`，回执编号最长 128 个字符，界面显示给用户，便于电话沟通时对照 | 删除本地包，显示回执编号（没有则只显示已发送） |
| `408`、`429`、`5xx` | 暂时无法处理 | 重试，见下文。`Retry-After`（秒）给出时按它等待，最多 60 秒 |
| 其他 `4xx`（`400` 格式错误、`401`/`403` 拒绝接入、`413` 过大、`422` 内容与元数据不符等） | 不会因重试而成功 | 不重试，保留本地包，显示状态码和响应体 `message` 字段（最多 200 字） |
| `3xx` | 不支持重定向 | 按其他 `4xx` 处理 |

非 2xx 应答可以带 `{"message": "…"}` 说明原因，客户端只取前 200 个字符显示。

客户端的超时与重试：连接超时 15 秒；单次请求总时限为 60 秒加上按 64 KiB/s 计算的传输时间（32 MiB 约 9 分钟）。网络错误、超时和上表可重试的状态码最多共尝试 4 次，间隔 2、4、8 秒。每次重试重新发送完整请求，`Idempotency-Key` 不变：服务端收到已处理过的编号时，应直接返回第一次的回执而不是再存一份。

服务端的最低要求：校验 `bundle` 的字节数和 SHA-256 与元数据一致；限制请求大小不小于客户端的 `maxBytes` 再加少量余量；把诊断包当作不可信的用户上传，解压时防范路径穿越和压缩炸弹。

### 鉴权建议

桌面应用里没有能保密的东西：`headers` 中的值随安装包分发，只能用来区分产品、做粗粒度限流或拦截无关流量。需要更强的控制时，在服务端做：

- 按 `installId` 和来源 IP 限流，限制单个安装每天的上传次数；
- 需要只接受已授权设备时，由产品在请求中附带授权模块签发的、可在服务端验证的凭据（模板未实现，属于产品自己的协议）；
- 诊断包可能含现场设备名、路径等信息，服务端按客户数据保管，设定保存期限并限制访问。

### 本地联调

[scripts/diagnostics-receiver.mjs](../scripts/diagnostics-receiver.mjs) 是只用 Node 标准库写的最小接收端，按上述约定校验请求、按 `Idempotency-Key` 去重并返回回执，把收到的包存到 `<目录>/<回执编号>/bundle.zip` 和 `metadata.json`：

```powershell
node scripts/diagnostics-receiver.mjs --port 8787 --dir D:\diag-received
# 可选：--token <值> 要求 Authorization: Bearer <值>；--fail 2 让前两次请求返回 503，用于观察重试；--max-bytes 限制大小
```

把 `diagnostics.json` 临时改为 `"enabled": true, "endpoint": "http://127.0.0.1:8787/diagnostics"`（需要令牌时在 `headers` 中加 `"Authorization": "Bearer <值>"`），用 `pnpm dev` 启动开发构建，在“关于”页发送即可。正式构建只接受 HTTPS，联调结束后改回产品的正式配置。验证异常退出提示时，可在开发构建运行中用任务管理器结束进程，再次启动。

## 业务模块追加诊断内容

业务模块实现 `diagnostics::DiagnosticsModule`，在产品入口 [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `diagnostics` 中注册，不需要修改诊断包的实现。框架调用它时项目、后台任务等状态已经 `app.manage`，模块需要的句柄从 `app.state::<T>()` 取。模板自带的 [example_note.rs](../src-tauri/src/product/example_note.rs) 是可照抄的写法，派生产品删除示例时一并移除注册。模板自身的框架诊断模块在 [main.rs](../src-tauri/src/main.rs) 中先登记到 `diagnostics::Registry`，再交给产品入口追加。

```rust
pub struct NoteDiagnostics(pub Projects);

impl crate::diagnostics::DiagnosticsModule for NoteDiagnostics {
    const NAME: &'static str = "example-note";

    fn collect(&self, files: &mut crate::diagnostics::ModuleFiles) -> Result<(), String> {
        let note = load_current(&self.0).map_err(|err| err.to_string())?;
        files.add_json(
            "summary.json",
            &serde_json::json!({
                "currentProjectId": note.as_ref().map(|n| &n.project_id),
                "noteChars": note.as_ref().map(|n| n.text.chars().count()),
            }),
        )
    }
}
```

```rust
pub fn diagnostics(registry: diagnostics::Registry, app: &AppHandle) -> diagnostics::Registry {
    let projects = app.state::<projects::Projects>().inner().clone();
    registry.module(example_note::NoteDiagnostics(projects))
}
```

- `NAME` 使用小写字母、数字和连字符，与设置模块名的规则相同。名称无效或重复时启动失败并提示。内容放在包内的 `modules/<NAME>/`。
- `ModuleFiles::add(文件名, 字节)` 与 `add_json(文件名, 值)` 追加文件。文件名只能含字母、数字、`.`、`-`、`_`，不能以 `.` 开头，最长 64 字节，同一模块内不能重复。每个模块合计最多 16 MiB。
- `collect` 在后台线程执行，可以读文件或查询自己的状态，但应尽快返回，不要发起网络请求或等待设备。
- `collect` 返回错误或 panic 时，该模块不写入任何文件，清单的 `modules` 记录原因，其他内容照常导出。
- 模块自己负责不放入凭据、`local/` 中的本机秘密以及客户的业务数据。优先导出计数、状态、版本和配置摘要这类元数据。

## 验证

[diagnostics/tests.rs](../src-tauri/src/diagnostics/tests.rs) 在临时数据目录中放入带标记的授权存储、项目 `portable/` 与 `local/` 文件、项目名称和描述、设置中的凭据字段，导出后检查 zip 中没有任何标记，并覆盖日志上限与截断标注、模块追加与失败隔离、保存位置校验。[crash.rs](../src-tauri/src/crash.rs) 的测试检查 panic 写入日志文件、启动失败对话框文字、前端错误的限长与限频。[webview_health.rs](../src-tauri/src/webview_health.rs) 的测试覆盖故障类型映射、重新加载的频率限制、询问与选择的状态变化、心跳超时判定（不可见、窗口隐藏、加载中、挂起后重新计时）与辅助窗口的选项和文案。前端测试见 [diagnostics.test.tsx](../tests/diagnostics.test.tsx) 与 [recovery.test.tsx](../tests/recovery.test.tsx)。真实窗口中的崩溃、限额、运行环境退出与重启由[冒烟测试](testing.md#当前用例)覆盖。

回传部分：[upload_tests.rs](../src-tauri/src/diagnostics/upload_tests.rs) 用本机 HTTP 测试服务器检查请求格式与元数据（含 SHA-256 与 zip 内容）、回执解析、`5xx` 重试与不变的 `Idempotency-Key`、`4xx` 不重试、超时与有限次数、失败保留本地包和只保留最近几个、取消时删除、超限时缩减日志、未配置与配置有误时拒绝、安装编号的生成与修复；[session.rs](../src-tauri/src/diagnostics/session.rs) 的测试覆盖运行标记的正常退出、异常退出、运行中 panic 与标记损坏。前端测试 [diagnostics-upload.test.tsx](../tests/diagnostics-upload.test.tsx) 覆盖未配置时不显示入口、确认框列出内容后才发送、进度与回执、失败原因、取消、自动发送开关与异常退出提示。
