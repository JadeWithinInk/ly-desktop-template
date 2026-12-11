# 崩溃记录与诊断包

现场出问题时，Rust panic 和前端错误都会写进[运行日志](framework-proposal.md#运行日志)。现场人员在“关于”页导出诊断包，把 zip 交给技术支持即可，不需要远程登录或逐个查找文件。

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

- [ErrorBoundary](../src/layout/ErrorBoundary.tsx) 捕获的页面渲染错误，附带 React 组件栈；
- `window` 上未捕获的异常（`error` 事件）；
- 未处理的 Promise 拒绝（`unhandledrejection` 事件）。

上报逻辑在 [errors.ts](../src/app/errors.ts)，在 [main.tsx](../src/main.tsx) 中注册全局监听。浏览器预览（`pnpm dev:web`）中没有桌面后端，不上报。为避免渲染死循环刷爆日志，两端都有限制：

| 限制 | 前端 | Rust |
| --- | --- | --- |
| 频率 | 每 10 秒最多发送 10 条，超出的直接丢弃 | 每 60 秒最多记录 20 条。超出时记一条“前端错误过于频繁”，下一时段开始时记录上一时段丢弃的条数 |
| 长度 | 信息 4 KiB、堆栈 16 KiB（按字符截断） | 信息 4 KiB、堆栈 16 KiB、路由 512 字节，截断处注明原长度 |

业务代码自己捕获并处理的错误不会自动上报。需要留下记录时，在页面中调用 `reportError("error", error)`，或在 Rust 侧用 `tracing` 记录。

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
| `services.json` | 本机 MCP 的运行状态与端口，在线更新的启用状态、更新源地址和是否配置了验签公钥 |
| `logs/` | 保留期内的日志，见下文 |
| `modules/<模块名>/` | 业务模块追加的内容 |

日志按“当前写入的文件优先，其余按修改时间从新到旧”的顺序放入，未压缩总量上限为 64 MiB。放到某个文件时剩余额度不足，只保留该文件末尾的完整行，文件开头加一行说明，清单中该文件的 `truncatedFrom` 记录原始字节数。更早的文件不再放入，列在清单的 `omittedLogs` 中。日志按原样放入，不做内容过滤。

### 不进入诊断包的内容

诊断包按白名单收集，只读取上表列出的来源，数据目录中的其他文件一律不读取：

- 授权模块的本机存储 `licensing/`：设备私钥、证书、校验状态与进程锁。`license.json` 只含上表的非秘密字段。
- 激活凭据。它只在激活请求中使用，不写入磁盘和日志。签发私钥只在授权服务端。
- 项目的 `portable/` 与 `local/` 内容。项目名称和描述也不放入：它们常带客户、产品或产线名称，而排查问题用项目编号即可对照日志。`projects.json` 只从 `project.json` 取格式版本并核对编号。
- 设置备份 `settings.backup-*.json`、`settings.broken-*.json`、项目包、临时文件和日志目录中的非日志文件。

`settings.json` 由各业务模块自由存放内容，模板无法逐项判断哪些是秘密，因此按字段名兜底：名称（忽略大小写、下划线和连字符）以 `key` 结尾、等于 `pin`，或含有 `password`、`passwd`、`secret`、`token`、`credential`、`privatekey`、`apikey`、`accesskey`、`authorization`、`cookie` 的字段，值替换为 `<已隐去>`，清单的 `notes` 记录隐去的个数。这只是兜底：密码、令牌等凭据不应放进设置文件，应保存在 Windows 凭据管理器或用 DPAPI 保护的本机文件中。日志同样按原样导出，业务模块不得在日志中记录凭据。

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

[diagnostics/tests.rs](../src-tauri/src/diagnostics/tests.rs) 在临时数据目录中放入带标记的授权存储、项目 `portable/` 与 `local/` 文件、项目名称和描述、设置中的凭据字段，导出后检查 zip 中没有任何标记，并覆盖日志上限与截断标注、模块追加与失败隔离、保存位置校验。[crash.rs](../src-tauri/src/crash.rs) 的测试检查 panic 写入日志文件、启动失败对话框文字、前端错误的限长与限频。前端测试见 [diagnostics.test.tsx](../tests/diagnostics.test.tsx)。
