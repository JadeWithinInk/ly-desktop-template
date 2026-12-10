# 应用设置与迁移

应用资料目录下的 `settings.json` 保存用户级设置：框架自己的主题、MCP 启停与端口，以及各业务模块在 `modules.<模块名>` 下的设置。所有读写经过同一把锁，写入先落到同目录的临时文件再替换原文件。随项目复制和导出的配置属于项目，放在项目的 `portable/<模块名>/`，见[项目文件与迁移](projects.md)。

```json
{
  "schema": 2,
  "theme": "system",
  "mcpEnabled": false,
  "mcpPort": 8765,
  "modules": {
    "example": { "version": 1, "data": { "pageSize": 50 } }
  }
}
```

`schema` 是框架字段的版本，每个模块的 `version` 是该模块自己的版本，两者各自递增。

## 添加模块设置

模板自带的 [example_settings.rs](../src-tauri/src/example_settings.rs) 和设置页的“示例模块”卡片是一份可照抄的完整写法，派生产品替换为自己的模块后删除即可。

1. 定义设置类型。`NAME` 是命名空间，使用小写字母、数字和连字符。`#[serde(default)]` 让缺失字段取默认值，以后增加字段不需要迁移。`validate` 返回的文字会原样显示给用户。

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

       fn validate(&self) -> Result<(), String> {
           if (10..=200).contains(&self.page_size) {
               Ok(())
           } else {
               Err("每页条数范围为 10–200".into())
           }
       }
   }
   ```

2. 在 [main.rs](../src-tauri/src/main.rs) 打开设置时注册。模块名无效或重复会阻止启动并提示。

   ```rust
   let preferences = settings::Registry::default()
       .module::<example_settings::ExampleSettings>()
       .open(&root)?;
   ```

3. 前端按模块名读写，写法见 [SettingsPage.tsx](../src/pages/SettingsPage.tsx)。两个命令都返回 `{ value, problem }`：`value` 是补齐默认值后的完整设置，`problem` 在设置被恢复为默认值时说明原因。写入的内容先经过模块类型和 `validate` 检查，未通过时返回错误，已保存的设置保持原状。

   ```ts
   const saved = await call<ModuleSettings<ExampleSettings>>("module_settings_get", {
     module: "example",
   });
   await call<ModuleSettings<ExampleSettings>>("module_settings_set", {
     module: "example",
     value: { ...saved.value, pageSize: 80 },
   });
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

当前版本等于迁移函数的数量加一，因此加一级只需要写一个函数并追加到数组末尾。已发布的迁移函数保持原样，顺序即版本顺序。

框架字段的迁移链是 [settings.rs](../src-tauri/src/settings.rs) 中的 `MIGRATIONS`。第一级 `add_module_area` 把版本 1 的文件升级为带模块设置区的版本 2。下面的例子再加一级，得到版本 3：

```rust
const MIGRATIONS: &[Migration] = &[add_module_area, rename_mcp_port];

fn rename_mcp_port(mut document: Value) -> Result<Value, String> {
    let fields = document.as_object_mut().ok_or("设置内容应为对象")?;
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
    let fields = data.as_object_mut().ok_or("设置内容应为对象")?;
    if let Some(rows) = fields.remove("rows") {
        fields.insert("pageSize".into(), rows);
    }
    Ok(data)
}
```

只增加带默认值的字段时不需要迁移。改名、拆分字段或改变取值含义时才提升版本。提升 `schema` 后，旧版应用读到新文件会拒绝启动；提升模块版本后，旧版应用对该模块只显示默认值且不可修改。需要降级时使用迁移前生成的备份。
