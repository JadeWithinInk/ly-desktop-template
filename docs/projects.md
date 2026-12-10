# 项目文件与迁移

应用资料根目录下的 `projects/<uuid>/project.json` 保存项目编号、名称、描述与格式版本。业务模块将需要随项目复制和导出的配置、资源放入同级 `portable/<模块名>/`，把本机凭据、绝对路径、运行记录和缓存放在其他位置。包内复制文件内容，不保存空目录；需要的目录由模块打开时创建。

`projects/current.json` 保存上次选择的项目编号。启动时按目录读取项目清单，仅重新打开仍然可读的项目。切换时先打开目标项目，再更新本机选择。后台操作应在启动时通过 `Projects::current()` 取得自己的项目编号，后续读写使用该编号。

导出的 `.lyproj` 是 ZIP。版本 1 的 `manifest.json` 记录格式标识、版本、项目名称和描述、UTC 导出时间（Unix 秒），以及每个 `portable/` 文件的字节数和 SHA-256。校验值用于发现损坏，不提供发行者身份认证。导入先在独立暂存目录校验内容和路径，再分配独立的项目身份并加入列表。重复导入同一包可得到同名但编号不同的两个项目。模板支持最多 16,384 个资源文件和 8 GiB 解压资源，每个清单最多 8 MiB。

创建、复制、导入均保留当前项目，只有列表从空变为非空时会自动打开首个项目。删除当前项目后进入未选择状态。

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

框架把同一通知转发为 Tauri 事件 `projects:current-changed`，内容是与项目命令返回值相同的项目快照。快照带有每次变更递增的 `revision`，界面只接受不比已显示状态更旧的快照，因此由 MCP 工具或后台发起的变化也会反映到侧栏和项目页，且不会被较早发出、较晚返回的命令结果覆盖。页面继续通过 `useApp().active` 读取当前项目，无需自行监听该事件。
