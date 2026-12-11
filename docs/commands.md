# 前后端命令

前端只通过 [desktop.ts](../src/desktop.ts) 的 `call` 调用应用自己的 Rust 命令。命令表记录每个命令的参数与返回类型，分为两半：框架命令在 [commands.ts](../src/commands.ts) 的 `FrameworkCommands`，产品命令在 [product/commands.ts](../src/product/commands.ts) 的 `ProductCommands`，二者合成 `Commands`。`call` 只接受表内的命令名，并据此推断参数和返回值，拼错命令名、漏传或错传参数、误用返回字段都会让 `pnpm typecheck` 失败；两半出现同名条目时，`pnpm typecheck` 在 `commands.ts` 报 “does not satisfy the constraint”。

Rust 侧同样分两处登记，都用 [invoke.rs](../src-tauri/src/invoke.rs) 的 `commands!`，写法与 `tauri::generate_handler!` 相同：

| 登记处 | 内容 |
| --- | --- |
| [main.rs](../src-tauri/src/main.rs) 的 `commands()` | 框架命令 |
| [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `commands()` | 产品命令，包括模板的示例命令 |

两组命令各自生成处理函数，启动时按命令名分派：命令名属于产品的交给产品，其余交给框架，都不认识时前端收到 `Command <名称> not found`。框架与产品的命令名重复时应用拒绝启动并提示重复的名称，`cargo test` 中的 `framework_and_product_command_names_are_distinct` 也会失败。分派按函数名进行，因此不支持 `#[tauri::command(rename = "...")]`，需要改名时直接改函数名。

`pnpm check:commands` 读取两处 `commands!` 登记列表和各 `#[tauri::command]` 函数签名，与命令表逐项比对命令名和参数名，并要求框架命令登记在 `FrameworkCommands`、产品命令登记在 `ProductCommands`。Rust 侧新增、删除、改名命令或调整参数后命令表没有同步，同一命令登记两次，或绕过 `commands!` 直接使用 `generate_handler!` 时，该检查失败，CI 在每个 PR 上运行它。

## 新增一个业务命令

1. 在产品模块中编写命令（例如 `src-tauri/src/product/recipes.rs`，在 [product/mod.rs](../src-tauri/src/product/mod.rs) 中声明 `mod recipes;`）。属性使用完整路径 `#[tauri::command]`，错误类型用 [`Text`](../src-tauri/src/i18n/mod.rs)（`Result<T, Text>`），用 `text!("区域.键", 参数 = 值)` 构造，消息写进 `src-tauri/src/product/messages/` 下的 `zh-CN.json` 与 `en-US.json`，见[界面文案与多语言](i18n.md#rust产出可翻译的文案)。
2. 在 [product/mod.rs](../src-tauri/src/product/mod.rs) 的 `commands![...]` 中登记。
3. 在 [product/commands.ts](../src/product/commands.ts) 的 `ProductCommands` 中登记同名条目。
4. 在页面中用 `call("命令名", 参数)` 调用，然后运行 `pnpm check:commands` 和 `pnpm typecheck`。

模板自身新增框架命令时改为登记在 `main.rs` 的 `commands()` 与 `commands.ts` 的 `FrameworkCommands`，派生产品不改这两处。

```rust
use crate::i18n::{Text, text};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    id: String,
    updated_at: String,
}

#[tauri::command]
pub async fn recipe_save(
    state: tauri::State<'_, Recipes>,
    project_id: String,
    name: String,
) -> Result<Recipe, Text> {
    if name.trim().is_empty() {
        return Err(text!("recipes.nameRequired"));
    }
    state.save(&project_id, name).await.map_err(Text::from)
}
```

`recipes.nameRequired` 要同时写进两份消息表。内部错误是 `io::Error` 等类型时用 `Text::from` 转换，需要带参数的错误用 `map_err(|e| text!("recipes.saveFailed", error = e))`。

```rust
pub fn commands() -> Commands {
    commands![
        // …
        recipes::recipe_save,
    ]
}
```

```ts
export type Recipe = { id: string; updatedAt: string };

export type ProductCommands = {
  // …
  recipe_save: { args: { projectId: string; name: string }; result: Recipe };
};

const recipe = await call("recipe_save", { projectId, name });
```

登记规则：

- 条目名与 Rust 函数名一致。
- `args` 直接写成对象类型，键是 Rust 参数名的 camelCase 形式（`project_id` 对应 `projectId`）。命令声明 `rename_all = "snake_case"` 时保持原名。`State`、`AppHandle`、`Window`、`WebviewWindow` 等由 Tauri 注入的参数不登记。没有参数时省略 `args`。
- `result` 写成功值序列化后的类型：`()` 写 `null`，`Option<T>` 写 `T | null`，结构体按 serde 输出的字段名书写（留意 `rename_all`、`rename` 与 `skip_serializing_if`）。产品命令返回值的类型定义放在产品区，例如 [product/types.ts](../src/product/types.ts)；框架命令的放在 [desktop.ts](../src/desktop.ts)。
- 命令失败时 `call` 抛出 Rust 返回的 `Text`（序列化为 `{ key, params }`，来自第三方库或系统的原文为字符串），用 `errorText` 按当前语言取出显示。返回给前端的结构体中用户可见的字段同样声明为 `Text`，前端类型写 `Text`，渲染时用 `useI18n().text(value)`。

`pnpm dev:web` 的浏览器预览中没有桌面后端，调用前沿用 `desktop` 判断。

## 校验范围

| 变更 | 发现方式 |
| --- | --- |
| 前端调用了不存在的命令、参数名或参数类型有误、读取了返回类型没有的字段 | `pnpm typecheck`（`pnpm build` 包含） |
| Rust 新增、删除、改名命令，或增删、改名参数；命令登记在了另一侧的命令表 | `pnpm check:commands` |
| 框架与产品的命令名重复 | `pnpm check:commands`、`pnpm typecheck`，以及启动时的检查 |
| Rust 改了返回结构体的字段，或改了参数的值类型 | 需人工同步命令表中的类型，之后由 `pnpm typecheck` 找出受影响的调用点 |

修改 Rust 侧的序列化结构时，在同一次提交中更新前端对应的类型。

测试中 [desktop-flow.test.tsx](../tests/desktop-flow.test.tsx) 的 `backend` 按命令名替换后端应答，替换表的键同样受命令表约束。

## 迁移旧写法

早期代码使用 `call<T>("命令名", 参数)`。合并这类分支后 `pnpm typecheck` 会逐一指出调用点，`pnpm check:commands` 会列出尚未登记的命令及其 Rust 参数。对每个命令按上面的规则在命令表登记，再删掉调用处的 `<T>` 即可，`T` 就是条目的 `result`。测试里为新命令提供的应答无需改动。

## 后续

事件（`listen` 与 Rust 侧 `emit`）的名称和载荷尚无类型约束。事件增多后可按同样方式维护一张“事件名 → 载荷类型”的表，并封装只接受表内事件名的监听函数。

命令表为手工维护。tauri-specta 可以从 Rust 签名生成完整绑定，截至 2026-12-10 只有预发布版本，最新的 2.0.0-rc.30 要求 tauri 2.13 及以上。出现与本仓库 tauri 版本兼容的稳定版后，可用生成的类型替换命令表，调用点保持不变。
