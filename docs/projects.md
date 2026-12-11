# 项目文件与迁移

应用资料根目录下的 `projects/<uuid>/project.json` 保存项目编号、名称、描述与格式版本。业务模块将需要随项目复制和导出的资源放入同级 `portable/<模块名>/`，类型化的选项写成[项目级设置](settings.md#项目级设置)，由框架保存在 `portable/settings.json`（`portable/` 根下的保留文件名，不能用作模块名）；把本机凭据、绝对路径、运行记录和缓存放入同级 `local/<模块名>/`。复制、导出和导入只处理 `portable/`；`local/` 留在本机，删除项目时一并清理。包内复制文件内容，不保存空目录；需要的目录由模块打开时创建。

`projects/current.json` 保存上次选择的项目编号。启动时按目录读取项目清单，仅重新打开仍然可读的项目。切换时先打开目标项目，再更新本机选择。后台操作应在启动时通过 `Projects::current()` 取得自己的项目编号，后续读写使用该编号；[后台任务](tasks.md)按此约定登记项目编号。

`projects/recent.json` 记录每个项目最近一次成为当前项目的时间（Unix 毫秒），格式为 `{"version":1,"openedAt":{"<编号>":时间}}`。切换成功、列表从空变为非空时自动打开首个项目、启动时重新打开上次的项目，都会更新对应项目的时间。记录只属于本机：不进入项目包，复制和导入得到的新项目没有记录，删除项目时一并移除。文件无法解析或版本不符时改名为 `.damaged-recent-<随机编号>` 保留，按无记录启动并写入日志；记录写入失败只写日志，不影响切换。项目快照的 `openedAt` 字段携带这些时间，项目页可按“最近打开”排序并显示上次打开时间，侧栏的当前项目选择框把最近打开的 5 个项目列在“最近打开”分组，其余项目在“其他项目”分组。

导出的项目包是 ZIP，扩展名见下文“项目包文件关联”，模板为 `.lyproj`。版本 1 的 `manifest.json` 记录格式标识、版本、项目名称和描述、UTC 导出时间（Unix 秒），以及每个 `portable/` 文件的字节数和 SHA-256。校验值用于发现损坏，不提供发行者身份认证。导入先在独立暂存目录校验内容和路径，再分配独立的项目身份并加入列表。重复导入同一包可得到同名但编号不同的两个项目。模板支持最多 16,384 个资源文件和 8 GiB 解压资源，每个清单最多 8 MiB。

创建、复制、导入均保留当前项目，只有列表从空变为非空时会自动打开首个项目。删除当前项目后进入未选择状态。

## 项目包文件关联

项目包的扩展名和资源管理器中显示的类型名只在 [tauri.conf.json](../src-tauri/tauri.conf.json) 的 `bundle.fileAssociations` 第一项配置：`ext` 的第一个扩展名、`name`（注册表中的 ProgID）与 `description`。应用启动时从编译时内嵌的 `tauri.conf.json` 读取这一项（Tauri 生成的运行时配置不含 `fileAssociations`，平台专用的配置文件也不参与合并），导入和导出对话框的筛选器、导出时的默认文件名、启动参数的筛选都使用它；缺少这一项时应用无法启动。派生产品由[初始化脚本](initialization.md)的 `--project-extension` 改成自己的扩展名，ProgID 随之改为 `<应用标识>.project`，类型名改为“<产品名> 项目包”。包内格式标识 `ly-desktop-project` 与扩展名无关，保持不变。

安装包（Tauri CLI 2.13.0 的 NSIS 模板）在当前用户的 `Software\Classes` 下注册该扩展名：`.<扩展名>` 指向 ProgID，ProgID 的打开命令为 `"<安装目录>\<程序>.exe" "%1"`，图标取程序图标，原有关联保存在 `<ProgID>_backup` 值中。卸载时删除 ProgID 键并把扩展名的默认值恢复为安装前的值，`.<扩展名>` 键与备份值会保留，不影响其他程序。安装程序不通知资源管理器刷新关联，已打开的资源管理器窗口可能要刷新后才显示新图标。

在资源管理器中双击项目包时：

- 应用未运行：启动参数中的项目包在应用启动、项目资料打开后导入。
- 应用已运行：新进程把启动参数和工作目录转交给已运行的实例后退出，已打开的窗口切到前台并导入。

启动参数是不可信输入。相对路径按发起启动的进程的工作目录解析，工作目录未知时只接受绝对路径；只接受扩展名匹配（不区分大小写）且存在的普通文件，其他参数忽略并写入日志。一次启动可带多个项目包，按参数顺序逐个导入，同一路径只导入一次，超过 16 个时其余忽略并写入日志。每个项目包各自走与“导入项目”相同的校验和安装流程：总是创建新项目、分配新编号，不切换当前项目（列表为空时自动打开首个项目），失败的包不改动已有项目，也不影响同一批的其他包。与界面发起的项目操作并发时沿用 `Projects` 的互斥：解包在各自的暂存目录进行，加入列表时与其他变更串行。

导入结果先放入应用内的待取队列，再发出 `projects:imported` 事件。界面在注册监听后和每次收到事件时调用 `projects_take_imported` 取走全部结果，因此界面加载完成前到达的结果也不会丢失。界面以一条非阻塞提示汇总这一批结果：成功时显示项目名称并提供“查看项目”入口，失败时显示文件名和具体原因，提示保留到用户关闭。项目列表的更新见下文的 `projects:changed`。

在线更新安装完成后，安装程序按原启动参数重启应用（见[在线更新](updating.md)）。应用在开始安装前记下本次的启动参数，重启后 30 分钟内遇到相同的参数时不再导入，因此通过双击项目包启动的应用更新后不会多出一个同名项目。

## 业务模块读写项目数据

业务模块从 `tauri::State<Projects>` 取得项目上下文，不需要改动 [projects](../src-tauri/src/projects/) 目录内的实现。

| 接口 | 用途 |
| --- | --- |
| `Projects::current()` | 当前项目的编号和名称；未选择项目时为 `None` |
| `Projects::context(id)` | 按编号取得 `ProjectContext`；项目不在列表中或目录不可读时返回错误 |
| `ProjectContext::id()` | 上下文所属的项目编号 |
| `ProjectContext::name()` | 取得上下文时的项目名称 |
| `ProjectContext::portable_dir(模块名)` | 返回 `portable/<模块名>/`，目录不存在时创建 |
| `ProjectContext::local_dir(模块名)` | 返回 `local/<模块名>/`，目录不存在时创建 |
| `ProjectContext::settings::<T>()` 等 | 读写该项目的[项目级设置](settings.md#项目级设置) |
| `projects::atomic_file(路径, 写入函数)` | 先写同目录临时文件，落盘后替换目标文件 |

模块名是单个目录名，最长 64 字符，须符合 Windows 文件名规则，不能包含路径分隔符。模块目录被替换为链接或重解析点时返回错误。`portable/` 内只放普通文件和目录，名称同样须符合 Windows 文件名规则，相对路径不超过 32 级、1024 字节，否则复制和导出会报错。

上下文绑定取得时的项目编号，切换项目后仍指向原项目。跟随界面的读取使用 `current()`；保存、导出和后台任务记下开始时的编号，之后一直用 `context(id)`。项目删除后，已取得的上下文返回错误，不会重建目录。

[example_note.rs](../src-tauri/src/example_note.rs) 是可照抄的最小模块：备注正文写入 `portable/example-note/note.txt`，本机保存时间写入 `local/example-note/saved-at.txt`。

```rust
const MODULE: &str = "example-note";

fn save(project: &ProjectContext, text: &str) -> io::Result<Note> {
    atomic_file(&project.portable_dir(MODULE)?.join("note.txt"), |file| {
        file.write_all(text.as_bytes())
    })?;
    load(project)
}

#[tauri::command(async)]
pub fn example_note_write(
    projects: State<'_, Projects>,
    project_id: String,
    text: String,
) -> Result<Note, String> {
    projects
        .context(&project_id)
        .and_then(|project| save(&project, &text))
        .map_err(|err| err.to_string())
}
```

命令在 [main.rs](../src-tauri/src/main.rs) 的 `generate_handler!` 中显式注册。读取命令 `example_note_read` 跟随当前项目并返回所属的 `projectId`，页面 [ExamplePage.tsx](../src/pages/ExamplePage.tsx) 保存时把该编号原样传回，因此保存途中切换项目也不会写错项目。模块测试用 `Projects::create_for_test` 在临时目录建立项目。同一文件中的示例报告演示后台任务，见[后台任务](tasks.md#示例)。派生产品删除示例时，移除该文件、`main.rs` 中的三条 `example_` 命令、命令表中对应的条目，以及示例页中的备注和报告卡片。

## 当前项目与变化通知

Rust 模块从 `Projects` 得知当前项目。桌面入口在 [main.rs](../src-tauri/src/main.rs) 的 `setup` 中打开项目资料，命令和其他模块可用 `app.state::<Projects>()` 取得同一份句柄。

- `current()` 返回当前项目的编号和名称，未选择项目时为空。
- `subscribe()` 返回变化通知的接收端。每条通知包含变化前后的项目编号和名称，任一侧可为空。

订阅时若已有当前项目，接收端先收到一条从“未选择”到该项目的通知，启动时恢复的上次项目也按这种方式送达，模块只需处理通知即可覆盖初始状态。此后以下情况各发出一条通知：

| 情况 | 变化前 → 变化后 |
| --- | --- |
| 切换到另一个项目 | 原项目 → 目标项目 |
| 列表从空变为非空，自动打开首个项目 | 空 → 首个项目 |
| 删除当前项目 | 原项目 → 空 |
| 重命名当前项目 | 编号相同，名称不同 |

只修改描述、操作其他项目、再次选择当前项目，以及目标项目打不开而保持原项目时，都不发通知。

```rust
let projects = app.state::<Projects>().inner().clone();
let mut changes = projects.subscribe();
tauri::async_runtime::spawn(async move {
    loop {
        match changes.recv().await {
            Ok(change) => reload(change.previous, change.current),
            Err(RecvError::Lagged(_)) => reload(None, projects.current()),
            Err(RecvError::Closed) => break,
        }
    }
});
```

通知在变化完成后发出，只用于告知。接收方处理缓慢、出错或 panic 都不影响切换结果，也不能否决切换。通知按发生顺序送达，通道保留最近 16 条；接收方落后更多时 `recv` 返回 `Lagged`，此时以 `current()` 为准。

项目列表的每次变更（包括只改列表、当前项目不变的新建、复制、导入、重命名和删除）都会向界面发出 Tauri 事件 `projects:changed`，内容是与项目命令返回值相同的项目快照。快照带有每次变更递增的 `revision`，界面只接受不比已显示状态更旧的快照，因此由 MCP 工具、后台或启动参数发起的变化也会反映到侧栏和项目页，且不会被较早发出、较晚返回的命令结果覆盖。短时间内的多次变更可能合并为一次事件，内容总是最新快照。页面继续通过 `useApp().active` 读取当前项目，无需自行监听该事件。
