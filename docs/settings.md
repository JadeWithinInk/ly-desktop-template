# 应用设置与迁移

应用资料目录下的 `settings.json` 保存用户级设置：框架自己的主题、界面语言、MCP 启停与端口、[更新通道](updating.md#更新通道)、[异常退出后自动发送诊断包](diagnostics.md#用户同意)，以及各业务模块在 `modules.<模块名>` 下的设置。所有读写经过同一把锁，写入先落到同目录的临时文件再替换原文件。随项目复制和导出的选项写成[项目级设置](#项目级设置)，保存在项目的 `portable/settings.json`；项目自己的资源文件放在 `portable/<模块名>/`，见[项目文件与迁移](projects.md)。

```json
{
  "schema": 2,
  "theme": "system",
  "language": "system",
  "mcpEnabled": false,
  "mcpPort": 8765,
  "diagnosticsAutoSend": false,
  "updateChannel": "stable",
  "modules": {
    "example": { "version": 1, "data": { "pageSize": 50 } }
  }
}
```

`language` 是界面语言：`"system"`（跟随系统）、`"zh-CN"` 或 `"en-US"`，由设置页“外观”中的“界面语言”经 `set_language` 命令保存，见[界面文案与多语言](i18n.md#语言选择)。

`schema` 是框架字段的版本，每个模块的 `version` 是该模块自己的版本，两者各自递增。

## 添加模块设置

模板自带的 [example_settings.rs](../src-tauri/src/product/example_settings.rs) 和设置页的“示例模块”卡片（[ExampleSettings.tsx](../src/product/ExampleSettings.tsx)）是一份可照抄的完整写法，派生产品替换为自己的模块后删除即可。以下注册都在产品区（`src-tauri/src/product/`、`src/product/`），框架文件不用改。

1. 定义设置类型。`NAME` 是命名空间，使用小写字母、数字和连字符。`#[serde(default)]` 让缺失字段取默认值，以后增加字段不需要迁移。`validate` 返回 [`Text`](../src-tauri/src/i18n/mod.rs)，设置页按当前语言显示，消息写进 `product/messages/` 下的 `zh-CN.json` 与 `en-US.json`。

   ```rust
   #[derive(Debug, Clone, Serialize, Deserialize)]
   #[serde(default, rename_all = "camelCase")]
   pub struct ExampleSettings {
       pub page_size: u32,
   }
   impl Default for ExampleSettings {
       fn default() -> Self {
           Self { page_size: 50 }
       }
   }

   impl ModuleSettings for ExampleSettings {
       const NAME: &'static str = "example";

       fn validate(&self) -> Result<(), Text> {
           if (10..=200).contains(&self.page_size) {
               Ok(())
           } else {
               Err(text!("example.settings.pageSizeRange", min = 10, max = 200))
           }
       }
   }
   ```

   `example.settings.pageSizeRange` 在两份消息表中分别写 `每页条数范围为 {min}–{max}` 与 `Items per page must be between {min} and {max}`。

2. 在 [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `settings` 中注册，框架打开设置时调用它。模块名无效或重复会阻止启动并提示。

   ```rust
   pub fn settings(registry: settings::Registry) -> settings::Registry {
       registry.module::<example_settings::ExampleSettings>()
   }
   ```

3. 前端在 [product/types.ts](../src/product/types.ts) 的 `ProductModuleSettings` 登记模块名与设置类型（[desktop.ts](../src/desktop.ts) 的 `ModuleSettingsTable` 由它组成），再按模块名读写。设置卡片登记在 [product/settings.tsx](../src/product/settings.tsx) 的 `settingsCards`，设置页按顺序显示在 MCP 卡片之后，写法见 [ExampleSettings.tsx](../src/product/ExampleSettings.tsx)。两个命令都返回 `{ value, problem }`：`value` 是补齐默认值后的完整设置，`problem` 在设置被恢复为默认值时说明原因。写入的内容先经过模块类型和 `validate` 检查，未通过时返回错误，已保存的设置保持原状。

   ```ts
   const saved = await moduleSettings("example");
   await saveModuleSettings("example", { ...saved.value, pageSize: 80 });
   ```

4. Rust 业务代码通过 `Preferences` 直接使用类型：

   ```rust
   let current = preferences.module::<ExampleSettings>();
   preferences.update_module::<ExampleSettings>(|s| s.page_size = 80)?;
   ```

## 损坏与版本不符

| 启动时读到的内容 | 处理 |
| --- | --- |
| 没有文件 | 使用默认值，首次保存时创建文件。 |
| 文件无法解析、框架字段无效或框架迁移失败 | 原文件改名为 `settings.broken-<uuid>.json`，全部设置恢复默认，设置页显示原因和备份文件名。 |
| `schema` 高于本应用 | 启动失败并提示版本，文件保持原样。 |
| 某个模块的数据无法解析、校验不通过或模块迁移失败 | 原文件复制为 `settings.broken-<uuid>.json`，只有该模块恢复默认，设置页在该模块处显示原因。框架设置和其他模块照常读取。 |
| 某个模块的 `version` 高于本应用 | 数据原样留在文件中，读取得到默认值，写入被拒绝并显示原因。 |
| 未注册模块的数据 | 原样保留，读写其他设置时不受影响。重新注册该模块后可继续使用。 |

备份文件与 `settings.json` 位于同一目录，路径见“关于”。框架不会自动清理它们。

## 迁移

迁移在启动时执行。读到旧版本后，从文件记录的版本开始逐级运行迁移函数，全部成功后先把原文件复制为 `settings.backup-<uuid>.json`，再写回当前版本。每个迁移函数接收上一版本的 JSON，返回下一版本的 JSON：

```rust
pub type Migration = fn(Value) -> Result<Value, String>;
```

迁移函数的错误类型仍是 `String`，失败原因作为原文嵌入“迁移失败”的提示中；需要说明时用 `text!(...).localized()` 生成。当前版本等于迁移函数的数量加一，因此加一级只需要写一个函数并追加到数组末尾。已发布的迁移函数保持原样，顺序即版本顺序。

框架字段的迁移链是 [settings.rs](../src-tauri/src/settings.rs) 中的 `MIGRATIONS`。第一级 `add_module_area` 把版本 1 的文件升级为带模块设置区的版本 2。下面的例子再加一级，得到版本 3：

```rust
const MIGRATIONS: &[Migration] = &[add_module_area, rename_mcp_port];

fn rename_mcp_port(mut document: Value) -> Result<Value, String> {
    let fields = document
        .as_object_mut()
        .ok_or_else(|| text!("settings.notObject").localized())?;
    if let Some(port) = fields.remove("mcpPort") {
        fields.insert("mcpListenPort".into(), port);
    }
    Ok(document)
}
```

模块在自己的类型上声明迁移链，函数处理的是该模块 `data` 的内容：

```rust
impl ModuleSettings for ExampleSettings {
    const NAME: &'static str = "example";
    const MIGRATIONS: &'static [Migration] = &[rows_to_page_size];
}

fn rows_to_page_size(mut data: Value) -> Result<Value, String> {
    let fields = data
        .as_object_mut()
        .ok_or_else(|| text!("settings.notObject").localized())?;
    if let Some(rows) = fields.remove("rows") {
        fields.insert("pageSize".into(), rows);
    }
    Ok(data)
}
```

只增加带默认值的字段时不需要迁移。改名、拆分字段或改变取值含义时才提升版本。提升 `schema` 后，旧版应用读到新文件会拒绝启动；提升模块版本后，旧版应用对该模块只显示默认值且不可修改。需要降级时使用迁移前生成的备份。

## 项目级设置

项目级设置保存在当前项目的 `portable/settings.json`，随项目复制、导出和导入，切换项目后读写的是新项目的文件。格式与应用级的模块区相同，`schema` 是项目设置文件自己的版本，目前为 1：

```json
{
  "schema": 1,
  "modules": {
    "example-report": { "version": 1, "data": { "reportTitle": "示例报告" } }
  }
}
```

| | 应用级 | 项目级 |
| --- | --- | --- |
| 文件 | 资料目录的 `settings.json` | 项目的 `portable/settings.json` |
| 适用于 | 与项目无关的个人偏好：主题、列表每页条数、默认导出目录 | 描述项目本身、换一台电脑打开项目也应保持的选项：报告标题、检测阈值、单位制 |
| 复制、导出、导入 | 不随项目 | 随项目 |
| 没有打开项目时 | 照常读写 | 读写返回“当前没有打开的项目” |
| 读取时机 | 启动时读入内存 | 每次读写都读文件，迁移和损坏在首次读到时处理 |

拿不准时先问：把项目包发给同事，对方打开后这个选项应不应该和我一样？应该就放项目级。本机路径、凭据和缓存两边都不适合，放项目的 `local/<模块名>/`。

### 写法

1. 设置类型与应用级完全相同，实现同一个 `ModuleSettings`（`NAME`、`MIGRATIONS`、`validate`、`Default`），见 [example_settings.rs](../src-tauri/src/product/example_settings.rs) 的 `ExampleProjectSettings`，示例报告（[example_note.rs](../src-tauri/src/product/example_note.rs) 的 `write_report`）用它作为报告标题。派生产品删除示例时，一并删除 `product/mod.rs` 中的 `project_module` 注册、`write_report` 中的读取、`product/types.ts` 中 `ProductProjectSettings` 的条目和 `product/settings.tsx` 中的 `ExampleProjectSettingsForm`。

2. 在 [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `settings` 中用 `project_module` 注册，模块名规则和重复检查与 `module` 相同，两个级别各自检查：

   ```rust
   pub fn settings(registry: settings::Registry) -> settings::Registry {
       registry
           .module::<example_settings::ExampleSettings>()
           .project_module::<example_settings::ExampleProjectSettings>()
   }
   ```

3. Rust 业务代码通过 [项目上下文](projects.md#业务模块读写项目数据) 读写。上下文绑定取得时的项目编号，后台任务用 `task.project()?` 取得启动时的项目，切换项目后仍读写原项目：

   ```rust
   let project = task.project()?;
   let title = project.settings::<ExampleProjectSettings>()?.report_title;
   project.update_settings::<ExampleProjectSettings>(|s| s.report_title = "首件报告".into())?;
   ```

   | `ProjectContext` 方法 | 作用 |
   | --- | --- |
   | `settings::<T>()` | 读取，未保存过时返回默认值 |
   | `update_settings::<T>(修改)` | 在当前值上修改、校验并保存，返回保存后的值 |
   | `clear_settings::<T>()` | 删除该模块在项目中的值，之后读取得到默认值 |
   | `effective::<T>(&preferences)` | 项目中保存过可用的值时取项目值，否则取应用级的值，见下文 |

   项目已被删除时这些方法返回错误，不会重建目录。

4. 前端在 [product/types.ts](../src/product/types.ts) 的 `ProductProjectSettings` 登记模块名与类型（组成 [desktop.ts](../src/desktop.ts) 的 `ProjectSettingsTable`）。`projectSettings` 读取当前项目的设置，返回 `{ projectId, value, problem }`；保存时把读到的 `projectId` 原样传回，保存途中切换项目也不会写错项目：

   ```ts
   const saved = await projectSettings("example-report");
   await saveProjectSettings(saved.projectId, "example-report", {
     ...saved.value,
     reportTitle: "首件报告",
   });
   ```

   表单登记在 [product/settings.tsx](../src/product/settings.tsx) 的 `projectSettingsForms`，接收 `projectId` 属性，显示在设置页的“项目设置”卡片中，写法见 [ExampleSettings.tsx](../src/product/ExampleSettings.tsx) 的 `ExampleProjectSettingsForm`。卡片以当前项目编号为表单的 `key`，切换项目时整体重新加载；没有打开项目时提示前往项目管理；没有登记任何表单时不显示该卡片。

### 并发

读写在 `Projects` 的状态锁内进行，与新建、切换、重命名、删除串行，不会在删除项目途中写入，也不会在项目删除后重建目录。临时文件和备份都写在项目的 `local/`，再原子替换 `portable/settings.json`，因此同时进行的复制和导出只会读到完整的旧文件或新文件，项目包里不会出现临时文件或备份。

`settings.json` 是 `portable/` 根下的保留文件名，`portable_dir("settings.json")` 会返回错误。业务模块不要直接读写这个文件。

### 损坏与版本不符

| 读到的内容 | 处理 |
| --- | --- |
| 没有文件 | 使用默认值，首次保存时创建文件。 |
| 文件无法解析或 `schema` 无效 | 原文件移到项目的 `local/settings.broken-<uuid>.json`，全部模块恢复默认，每个模块都显示原因，直到该模块保存一次。 |
| `schema` 高于本应用 | 文件保持原样，全部模块读到默认值，写入被拒绝。不会阻止应用启动或打开项目。 |
| 某个模块的数据无法解析、校验不通过或模块迁移失败 | 原文件复制为 `local/settings.broken-<uuid>.json`，只有该模块从文件中移除并恢复默认，原因保留到该模块保存一次或应用重启。 |
| 某个模块的 `version` 高于本应用 | 数据原样留在文件中，读取得到默认值，写入和 `clear_settings` 被拒绝。 |
| 未注册模块的数据 | 原样保留。 |
| 模块需要迁移 | 先把原文件复制为 `local/settings.backup-<uuid>.json`，再写回当前版本。 |

模块的迁移和损坏处理在第一次读写该模块时进行，没有读到的模块保持原样。备份放在 `local/` 而不是 `portable/`：备份只对本机恢复有用，放进 `portable/` 会随每次复制和导出扩散到其他项目和电脑，且可能带上已损坏或旧版本的数据。备份不会自动清理，删除项目时随 `local/` 一起删除。

### 项目级覆盖应用级

同一个类型同时用 `module` 和 `project_module` 注册后，`effective::<T>(&preferences)` 按整个模块取值：项目中保存过该模块且可用时取项目值，否则取应用级的值（应用级也没有保存时为默认值）。项目中的值被判定损坏、或版本高于本应用时，同样退回应用级的值。`clear_settings` 删除项目值，即恢复跟随应用设置。

覆盖以模块为单位，不按字段合并：`#[serde(default)]` 会把缺失字段补成默认值，按字段合并就分不清“项目里设成默认值”和“项目里没设”。需要部分字段可覆盖时，把这些字段拆成单独的模块，或在项目级类型中用 `Option<T>` 表示“未设置”，在业务代码中自行合并。模板界面只演示独立的项目级设置；需要“跟随应用设置”开关的产品，在页面上调用自己的命令执行 `clear_settings`。
