# 后台任务

需要较长时间的操作（生成报告、批量导入、导出、计算）作为后台任务运行。业务模块通过 [tasks.rs](../src-tauri/src/tasks.rs) 的 `Tasks` 启动任务；框架记录任务状态，在标题栏显示进度和取消入口，并在任务结束时提示。

这是一套约定和参考实现，不是通用调度器：任务启动后立即并行运行，没有队列、优先级、重试和持久化。任务只存在于本次进程，重启后不恢复，已结束的记录也不保留。需要这些能力的产品在业务模块里自行实现。

## 约定

- **归属。** 每个任务记录所属模块和启动时的项目编号（可为空）。任务体只通过 `TaskHandle::project()` 读写项目数据，它每次按启动时的编号调用 `Projects::context(id)`。
- **切换项目。** 切换项目不会取消或暂停任务，任务结果仍写回启动时的项目，与[进程内切换规则](framework-proposal.md#进程内切换规则)一致。
- **删除项目。** 项目删除后，`project()` 和已取得的上下文都返回错误，任务以“任务所属的项目已不可用”失败结束，不会重建目录。
- **取消。** 取消由任务配合完成：框架只发出取消请求，任务体在步骤之间用 `sleep`、`check` 或 `cancelled` 响应。收到取消请求后，任务体返回错误时记为“已取消”；任务体已经返回成功的，仍记为“已完成”。
- **写入。** 结果文件用 `projects::atomic_file` 写入，任务在任意一步被取消或随应用退出时，都不会留下写了一半的文件。
- **阻塞操作。** 大量计算或同步读写大文件放进 `tauri::async_runtime::spawn_blocking`，不要长时间占用异步线程。
- **故障。** 任务体 panic 时记为失败，原因写入运行日志，不影响其他任务和应用。

| 状态 | 含义 | 结束信息 |
| --- | --- | --- |
| `running` | 进行中，可取消 | — |
| `succeeded` | 任务体返回 `Ok` | 返回的文案，例如“已写入项目「A」” |
| `failed` | 任务体返回 `Err`，或 panic | 错误原因 |
| `cancelled` | 取消请求后任务体返回 `Err` | “已取消” |

任务的标题、当前步骤和结束信息都是 [`Text`](../src-tauri/src/i18n/mod.rs)，序列化为 `{ key, params }`，界面按当前语言取词，切换语言后已显示的任务随之切换。文案用 `text!("区域.键", 参数 = 值)` 构造，写进 `src-tauri/src/product/messages/` 下的 `zh-CN.json` 与 `en-US.json`，见[界面文案与多语言](i18n.md#rust产出可翻译的文案)。

已结束的任务留在列表中，直到用户点击“清除已结束”。超过 50 条时自动丢弃最早结束的记录。

## 启动任务

业务命令从 `State<Tasks>` 启动任务，立即返回任务编号。项目编号由页面传入，与[项目备注](projects.md#业务模块读写项目数据)的保存命令一样，避免发起后、执行前切换项目导致写错项目。不属于项目的任务传 `None`。

```rust
use crate::i18n::{Text, text};
use crate::tasks::{NewTask, TaskHandle, Tasks};

async fn import_batch(task: TaskHandle, files: Vec<PathBuf>) -> Result<Text, Text> {
    let total = files.len();
    for (index, file) in files.iter().enumerate() {
        task.check()?;
        task.progress(
            Some(index as f64 / total as f64),
            text!("recipes.import.step", index = index + 1),
        );
        let project = task.project()?;
        let target = project.portable_dir(MODULE).map_err(Text::from)?;
        // 读取 file，写入 target
    }
    Ok(text!("recipes.import.done", total = total))
}

#[tauri::command]
pub fn recipe_import(
    tasks: State<'_, Tasks>,
    project_id: String,
    files: Vec<PathBuf>,
) -> Result<u64, Text> {
    tasks.start(
        NewTask {
            module: MODULE,
            title: text!("recipes.import.title"),
            project_id: Some(project_id),
        },
        move |task| import_batch(task, files),
    )
}
```

项目编号无效时 `start` 返回错误，不会登记任务。`recipes.import.title`、`recipes.import.step`、`recipes.import.done` 要同时写进两份消息表。任务体返回 `Result<Text, Text>`；内部的 `io::Error` 等用 `Text::from` 转换，`?` 可以把 `String` 转为不翻译的原文，只用于第三方库或系统返回的说明。

| `TaskHandle` 方法 | 用途 |
| --- | --- |
| `progress(Some(比例), 步骤)` | 报告 0–1 的进度和当前步骤（`impl Into<Text>`，通常是 `text!(...)`）；`None` 表示进度不确定 |
| `check()` | 已请求取消时返回 `Err(Text)`（“已取消”），配合 `?` 使用 |
| `sleep(时长).await` | 可被取消打断的等待，被取消时返回同样的 `Err(Text)` |
| `cancelled().await` | 等待取消请求，可与其他 future 一起 `select!` |
| `project()` | 按启动时的编号取得 `ProjectContext`，失败返回 `Err(Text)` |

`progress` 可以频繁调用，推送给界面时会合并。

## 界面

框架把任务列表的快照作为 Tauri 事件 `tasks:changed` 推送给界面，内容是 `{ tasks, revision }`，与 `tasks_list` 的返回值相同。每次变化 `revision` 加一，界面只接受不比已显示状态更旧的快照，晚到的命令结果不会覆盖较新的事件。推送经过节流：首个变化立即发出，之后 200 毫秒内的变化合并为一次，最后的状态一定会送达。

| 命令 | 作用 |
| --- | --- |
| `tasks_list` | 读取当前快照 |
| `tasks_cancel` | 请求取消指定任务；任务已结束时不做任何事 |
| `tasks_clear` | 清除所有已结束的任务 |

事件名与载荷类型定义在 [desktop.ts](../src/desktop.ts)。[tasks.tsx](../src/app/tasks.tsx) 统一监听事件，页面用 `useTasks()` 读取任务列表、取消或清除，无需自行监听。标题栏的[任务入口](../src/layout/TaskCenter.tsx)在有任务时出现，展开后显示每个任务的标题、所属项目、进度、当前步骤、取消按钮和结束状态。任务成功或失败时显示非阻塞提示；用户主动取消的任务不提示。

## 应用退出

关闭窗口后，框架向所有进行中的任务发出取消请求，最多等待 3 秒，然后退出。到时仍未结束的任务随进程终止，任务标题写入运行日志。

退出时不弹确认框。理由如下：

- 任务不跨重启恢复，用户关闭窗口时停止任务符合预期；
- 结果文件按约定原子写入，中途终止不会损坏项目数据；
- 等待发生在窗口关闭之后，不阻挡用户操作；3 秒足够配合取消的任务停在下一个检查点。

确有不可中断操作的产品，可在业务模块中拦截窗口的 `CloseRequested` 事件，自行确认。

## MCP 工具

MCP 工具通过 `self.tasks()` 启动任务，用法与业务命令相同。耗时的工具应在开始时取得项目编号并交给任务，然后立即返回任务编号：

```rust
#[rmcp::tool(description = "在当前项目中生成报告")]
fn generate_report(&self) -> String {
    let task = NewTask {
        module: MODULE,
        title: text!("recipes.report.title"),
        project_id: self.current_project().map(|p| p.id),
    };
    self.tasks()
        .start(task, |task| async move { /* … */ Ok(text!("recipes.report.done")) })
        .map_or_else(|error| error.to_string(), |id| format!("已开始，任务编号 {id}"))
}
```

工具的返回值是写给 MCP 客户端的字符串，`Text` 的 `to_string()` 固定按简体中文渲染。由 MCP 启动的任务同样显示在标题栏中，标题与步骤按界面语言显示。需要让客户端查询进度时，产品可以再注册一个读取 `self.tasks().snapshot()` 的工具。

## 示例

[example_note.rs](../src-tauri/src/product/example_note.rs) 中的 `generate_report` 分 5 步、每步等待 1.5 秒，最后把报告写入启动时所属项目的 `portable/example-note/report.txt`。在工作台的“示例报告”卡片点击“生成报告”即可启动：

1. 进度显示在卡片和标题栏中，可在任一处取消。
2. 生成过程中切换到另一个项目，完成提示仍会写明原项目，切换回原项目后能看到报告；另一个项目中没有报告。
3. 生成过程中在项目页删除原项目，任务以失败结束并给出原因。

每步的等待时长是 `generate_report` 的参数，测试传入几十毫秒或较长的时长，再通过取消结束任务，不必真的等待。

## 删除示例

派生产品去掉示例报告时，任务框架保持不动，只删除产品区中的：

- `example_note.rs` 中的 `generate_report`、`write_report`、`start_report`、`example_report_start`、`REPORT_*` 常量、`Note` 的 `report` 字段及相应测试；
- [product/mod.rs](../src-tauri/src/product/mod.rs) 中的 `example_note::example_report_start`；
- [product/commands.ts](../src/product/commands.ts) 中的 `example_report_start`，以及 [product/types.ts](../src/product/types.ts) 中 `ExampleNote` 的 `report` 字段；
- [ExamplePage.tsx](../src/product/ExamplePage.tsx) 中的 `ExampleReport` 卡片。

如果连同项目备注一起删除，按[项目文件与迁移](projects.md#业务模块读写项目数据)的说明移除整个示例模块。
