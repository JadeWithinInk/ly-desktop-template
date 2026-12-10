# 项目文件与迁移

应用资料根目录下的 `projects/<uuid>/project.json` 保存项目编号、名称、描述与格式版本。业务模块将需要随项目复制和导出的配置、资源放入同级 `portable/<模块名>/`，把本机凭据、绝对路径、运行记录和缓存放入同级 `local/<模块名>/`。复制、导出和导入只处理 `portable/`；`local/` 留在本机，删除项目时一并清理。包内复制文件内容，不保存空目录；需要的目录由模块打开时创建。

`projects/current.json` 保存上次选择的项目编号。启动时按目录读取项目清单，仅重新打开仍然可读的项目。切换时先打开目标项目，再更新本机选择。后台操作应在启动时取得自己的项目编号，后续读写使用该编号。

导出的 `.lyproj` 是 ZIP。版本 1 的 `manifest.json` 记录格式标识、版本、项目名称和描述、UTC 导出时间（Unix 秒），以及每个 `portable/` 文件的字节数和 SHA-256。校验值用于发现损坏，不提供发行者身份认证。导入先在独立暂存目录校验内容和路径，再分配独立的项目身份并加入列表。重复导入同一包可得到同名但编号不同的两个项目。模板支持最多 16,384 个资源文件和 8 GiB 解压资源，每个清单最多 8 MiB。

创建、复制、导入均保留当前项目，只有列表从空变为非空时会自动打开首个项目。删除当前项目后进入未选择状态。

## 业务模块读写项目数据

业务模块从 `tauri::State<Projects>` 取得项目上下文，不需要改动 [projects](../src-tauri/src/projects/) 目录内的实现。

| 接口 | 用途 |
| --- | --- |
| `Projects::current()` | 当前项目的编号、名称和描述；未选择项目时为 `None` |
| `Projects::context(id)` | 按编号取得 `ProjectContext`；项目不在列表中或目录不可读时返回错误 |
| `ProjectContext::id()` | 上下文所属的项目编号 |
| `ProjectContext::portable_dir(模块名)` | 返回 `portable/<模块名>/`，目录不存在时创建 |
| `ProjectContext::local_dir(模块名)` | 返回 `local/<模块名>/`，目录不存在时创建 |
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

命令在 [main.rs](../src-tauri/src/main.rs) 的 `generate_handler!` 中显式注册。读取命令 `example_note_read` 跟随当前项目并返回所属的 `projectId`，页面 [ExamplePage.tsx](../src/pages/ExamplePage.tsx) 保存时把该编号原样传回，因此保存途中切换项目也不会写错项目。模块测试用 `Projects::create_for_test` 在临时目录建立项目。派生产品删除示例时，移除该文件、`main.rs` 中的两条命令和示例页中的备注卡片。
