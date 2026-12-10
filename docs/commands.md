# 前后端命令

前端只通过 [desktop.ts](../src/desktop.ts) 的 `call` 调用应用自己的 Rust 命令。[commands.ts](../src/commands.ts) 的 `Commands` 是唯一的命令表，记录每个命令的参数与返回类型。`call` 只接受表内的命令名，并据此推断参数和返回值，拼错命令名、漏传或错传参数、误用返回字段都会让 `pnpm typecheck` 失败。

`pnpm check:commands` 读取 `src-tauri/src` 下的 `generate_handler!` 注册列表和各 `#[tauri::command]` 函数签名，与命令表逐项比对命令名和参数名。Rust 侧新增、删除、改名命令或调整参数后，命令表没有同步时该检查失败，CI 在每个 PR 上运行它。

## 新增一个业务命令

1. 在业务模块中编写命令。属性使用完整路径 `#[tauri::command]`，错误沿用 `Result<T, String>`。
2. 在 [main.rs](../src-tauri/src/main.rs) 的 `generate_handler!` 中注册。
3. 在命令表中登记同名条目。
4. 在页面中用 `call("命令名", 参数)` 调用，然后运行 `pnpm check:commands` 和 `pnpm typecheck`。

```rust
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
) -> Result<Recipe, String> {
    state.save(&project_id, name).await
}
```

```ts
export type Recipe = { id: string; updatedAt: string };

export type Commands = {
  // …
  recipe_save: { args: { projectId: string; name: string }; result: Recipe };
};

const recipe = await call("recipe_save", { projectId, name });
```

登记规则：

- 条目名与 Rust 函数名一致。
- `args` 直接写成对象类型，键是 Rust 参数名的 camelCase 形式（`project_id` 对应 `projectId`）。命令声明 `rename_all = "snake_case"` 时保持原名。`State`、`AppHandle`、`Window`、`WebviewWindow` 等由 Tauri 注入的参数不登记。没有参数时省略 `args`。
- `result` 写成功值序列化后的类型：`()` 写 `null`，`Option<T>` 写 `T | null`，结构体按 serde 输出的字段名书写（留意 `rename_all`、`rename` 与 `skip_serializing_if`）。返回值的类型定义与现有类型一样放在 [desktop.ts](../src/desktop.ts)。
- 命令失败时 `call` 抛出 Rust 返回的错误文本，用 `errorText` 取出显示。

`pnpm dev:web` 的浏览器预览中没有桌面后端，调用前沿用 `desktop` 判断。

## 校验范围

| 变更 | 发现方式 |
| --- | --- |
| 前端调用了不存在的命令、参数名或参数类型有误、读取了返回类型没有的字段 | `pnpm typecheck`（`pnpm build` 包含） |
| Rust 新增、删除、改名命令，或增删、改名参数 | `pnpm check:commands` |
| Rust 改了返回结构体的字段，或改了参数的值类型 | 需人工同步命令表中的类型，之后由 `pnpm typecheck` 找出受影响的调用点 |

修改 Rust 侧的序列化结构时，在同一次提交中更新 `desktop.ts` 里对应的类型。

测试中 [desktop-flow.test.tsx](../tests/desktop-flow.test.tsx) 的 `backend` 按命令名替换后端应答，替换表的键同样受命令表约束。

## 迁移旧写法

早期代码使用 `call<T>("命令名", 参数)`。合并这类分支后 `pnpm typecheck` 会逐一指出调用点，`pnpm check:commands` 会列出尚未登记的命令及其 Rust 参数。对每个命令按上面的规则在命令表登记，再删掉调用处的 `<T>` 即可，`T` 就是条目的 `result`。测试里为新命令提供的应答无需改动。

## 后续

事件（`listen` 与 Rust 侧 `emit`）的名称和载荷尚无类型约束。事件增多后可按同样方式维护一张“事件名 → 载荷类型”的表，并封装只接受表内事件名的监听函数。

命令表为手工维护。tauri-specta 可以从 Rust 签名生成完整绑定，截至 2026-12-10 只有预发布版本，最新的 2.0.0-rc.30 要求 tauri 2.13 及以上。出现与本仓库 tauri 版本兼容的稳定版后，可用生成的类型替换命令表，调用点保持不变。
