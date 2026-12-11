# 跟进模板更新

派生产品把模板仓库添加为名为 `template` 的 remote，用 Git 合并跟进模板此后的修复和新能力。`pnpm sync-template` 把这件事做成固定流程：在独立分支上合并，自动处理产品身份文件和产品已删除的示例文件，其余冲突留给人工处理，不提交含冲突的结果。

## 血缘记录

[初始化脚本](initialization.md)在仓库根目录写入 `template.json`，随产品仓库提交：

| 字段 | 含义 |
| --- | --- |
| `repository` | 模板仓库地址，同步脚本据此添加 `template` remote |
| `derivedFrom.commit` | 派生时对应的模板提交，首次接入后填写 |
| `derivedFrom.tree` | 初始化时 `HEAD` 的文件树哈希，首次接入时据此自动找到派生所对应的模板提交 |
| `syncedTo` | 最近一次同步到的模板提交 |
| `identity` | 产品名、包名、应用标识、项目包扩展名、协议链接 scheme，以及图标是否已自定义（`custom` / `template`） |

模板仓库本身没有这个文件，同步时不会与模板产生冲突。改产品身份时重新运行初始化脚本，记录随之更新；不要手工改 `identity` 而不改对应文件。早期的 `template.json` 没有 `urlScheme` 时，同步脚本按应用标识补齐，并在本次同步中写回。

## 首次接入

“Use this template” 创建的仓库与模板没有共同历史，第一次同步时脚本先用 `git merge -s ours --allow-unrelated-histories <基点>` 建立祖先关系：这次合并只把派生时的模板提交记为父提交，不改动产品的任何文件。此后普通的 `git merge` 以它为合并基点，只带入模板在那之后的改动。

基点按以下顺序确定：

1. 命令行 `--base <提交>`。
2. `template.json` 的 `derivedFrom.commit`。
3. 在模板历史中找文件树与 `derivedFrom.tree` 或产品首个提交完全一致的提交。“Use this template” 生成的首个提交与当时的模板文件完全相同，通常能自动找到。
4. 都找不到时，列出与产品首个提交差异最小的几个候选并退出，需要用 `--base` 指定。

基点要尽量准确：选得比实际派生时新，两者之间的模板改动会被当作产品已有而丢失；选得更旧，已有的改动会再合并一遍，冲突变多。派生后手工挑合过的模板改动不影响基点的选择，合并时双方相同的改动不会冲突。

本功能之前派生的产品仓库里还没有同步脚本，也没有 `template.json`。脚本作用于当前目录所在的仓库，可以直接运行模板克隆中的脚本完成首次接入，之后脚本就随合并进入产品仓库：

```powershell
git clone https://github.com/JadeWithinInk/ly-desktop-template.git ..\ly-desktop-template
node ..\ly-desktop-template\scripts\sync-template.mjs --suggest-base
node ..\ly-desktop-template\scripts\sync-template.mjs --dry-run --base <提交>
node ..\ly-desktop-template\scripts\sync-template.mjs --base <提交>
```

没有 `template.json` 时，产品身份从当前的 `package.json` 与 `tauri.conf.json` 读出（协议链接 scheme 取 `plugins.deep-link.desktop.schemes` 的第一项，没有则取应用标识），图标与基点的模板图标不同即视为已自定义；合并时写入 `template.json`。

## 日常同步

```powershell
pnpm sync-template --dry-run
pnpm sync-template
pnpm sync-template --ref v0.3.0
```

| 选项 | 作用 |
| --- | --- |
| `--ref <分支或 tag>` | 要合并的模板版本，默认 `main` |
| `--remote-url <地址>` | `template` remote 的地址，覆盖并更新现有设置 |
| `--base <提交>` | 首次接入的基点 |
| `--suggest-base` | 只列出首次接入的候选基点 |
| `--branch <名称>` | 同步分支名，默认 `sync/template-<目标短提交>` |
| `--dry-run` | 只报告当前基点、目标提交、模板此后的提交和改动文件、产品也改过的文件及其预计处理方式 |

脚本在以下情况拒绝运行：detached HEAD、合并 / rebase / cherry-pick / revert 进行中、工作区有未提交的改动（`--dry-run` 只提示）、留有初始化备份 `.ly-product-init/`。`--dry-run` 也会添加 `template` remote 并 fetch，但不切换分支、不改工作区。

正式同步时脚本：

1. fetch 模板的 `--ref`，目标提交已包含在当前分支中时直接退出。
2. 从当前分支新建同步分支，首次接入时先建立共同历史。
3. `git merge --no-ff --no-commit` 合并目标提交，然后按下一节处理冲突与产品区文件。
4. 用 `template.json` 的身份重新应用初始化脚本的改名逻辑，把合并后被模板带回的身份字段改回产品的值。
5. 更新 `template.json` 的 `syncedTo`。没有剩余冲突时提交合并，否则保留合并状态并列出待办。

提交后运行 `pnpm install --frozen-lockfile` 和 README 中的验证命令，推送同步分支、发起 PR 合入产品主分支。

## 冲突处理

| 情形 | 处理 |
| --- | --- |
| 身份文件（`package.json`、`Cargo.toml`、`Cargo.lock`、`tauri.conf.json`、`index.html`） | 把合并基点、产品、模板三个版本都套上产品身份后再做三方合并。产品只在身份字段上与模板不同时，冲突自动消失；产品还有其他改动并与模板相冲突时，留下的冲突标记只包含真正的分歧。协议链接 scheme 同样随身份回正，模板带回的模板 scheme 会改回产品 scheme；产品删除了 `plugins.deep-link` 时保持删除，不会重新添加 |
| 产品已删除、模板仍有修改（modify/delete） | 保留删除并列出这些文件。示例模块删除后的常见情形；若模板对示例的修改反映了框架用法的变化，对照着改自己的模块 |
| 产品区（`src/product/`、`src-tauri/src/product/`）中产品改过的文件 | 无论是否冲突、文本能否自动合并，都保留产品版本并列出这些文件，附查看模板改动的 `git diff` 命令。模板在产品区的改动是示例的变化，按需移植 |
| 产品区中产品没改过的文件 | 正常合并，即取模板的新版本 |
| 模板在产品区新增的文件 | 照常加入并单独列出，按需保留或删除。新增的示例需要在产品入口登记才会生效 |
| 图标（`identity.icon` 为 `custom`） | 保留产品图标 |
| 锁文件 `pnpm-lock.yaml`、`src-tauri/Cargo.lock` | 暂取模板版本，不做文本合并。解决 `package.json`、`Cargo.toml` 的冲突后运行 `pnpm install` 与 `cargo update -w --manifest-path src-tauri/Cargo.toml` 补齐产品自己的依赖，再 `git add` |
| 产品自有文件 `LICENSE`、`CHANGELOG.md` | 保留产品版本，模板的改动不带入，见[框架区与产品区](#框架区与产品区) |
| 其他双方修改、模板删除而产品修改、双方新增 | 留冲突标记，人工处理 |

人工处理完全部冲突后 `git add` 相应文件，`git commit --no-edit` 完成合并，`template.json` 已在暂存区。没有冲突、文本合并干净的锁文件也可能与合并后的清单不一致，提交前用 `pnpm install --frozen-lockfile` 和 `cargo check --locked --manifest-path src-tauri/Cargo.toml` 验证。

## 回退

同步总在独立分支上进行，产品主分支在合入 PR 之前不受影响：

- 合并进行中想放弃：`git merge --abort`，切回原分支，`git branch -D sync/template-<短提交>`。
- 同步分支已提交但不满意：切回原分支后直接删除同步分支，再次运行脚本会重新开始。
- 已合入产品主分支：`git revert -m 1 <合并提交>`。之后再同步时，Git 认为这些模板改动已经合并过，不会重新带入；需要时先 revert 这次 revert。

## 框架区与产品区

冲突来自双方改了同一处。派生产品尽量只在产品区工作，框架区的缺陷和改进回馈到模板，再同步回来。

| 区域 | 路径 | 约定 |
| --- | --- | --- |
| 框架区 | `src-tauri/src/` 下除 `product/` 外的全部文件，包括 `main.rs`、`invoke.rs`、`mcp.rs`；`src/` 下除 `product/` 外的全部文件，包括 `commands.ts`、`desktop.ts`、`src/i18n/locales.ts`、`src/pages/SettingsPage.tsx`；`scripts/`、`smoke/desktop.ts`、`.github/workflows/`；`docs/` 中的框架文档 | 不改。确需改动时同步提给模板 |
| 产品身份 | 见上表的身份文件与图标 | 由初始化脚本维护，同步时自动回正 |
| 产品区 | `src-tauri/src/product/`、`src/product/`：产品模块、页面、设置卡片、命令表与类型、文案，以及产品入口 [product/mod.rs](../src-tauri/src/product/mod.rs) 中的全部注册，见[产品入口](product.md) | 自由修改。同步时产品改过的文件保留产品版本 |
| 其他产品文件 | `src-tauri/updater.json`、`src-tauri/diagnostics.json`、`src-tauri/runtime.json`、`src-tauri/tray-autostart.json`、产品自己的测试与文档 | 自由修改，同步冲突时人工处理 |
| 产品自有文件 | `LICENSE`、`CHANGELOG.md` | 模板的版权声明与更新日志不属于产品，产品通常改成自己的许可证并写自己的更新日志。同步时始终保留产品版本，不带入模板对它们的改动；产品已删除的保持删除，模板新增而产品没有的也不加入 |
| 示例模块 | `src-tauri/src/product/example_note.rs`、`example_settings.rs`；`src/product/` 下的 `ExamplePage.tsx`、`ExampleSettings.tsx`、`example.messages.ts`、`example.en-US.messages.ts`、`types.ts` 中的示例类型；`src-tauri/src/product/messages/` 下各 JSON 的 `example` 区域 | 产品删除，并从产品入口移除登记；之后模板对它们的修改按 modify/delete 保留删除 |

框架文件中没有产品的注册点，产品新增命令、设置、项目数据、诊断、MCP 工具、页面与文案都只改产品区；模板新增框架条目只改框架文件，两边不会在同一文件上冲突。模板维护者新增条目时放在哪一侧，见[产品入口](product.md#模板维护者框架条目放哪里)。

`README.md` 由产品改写时，同步冲突取产品版本即可（`git checkout --ours README.md`），模板说明的变化看模板仓库。

## 模板维护者的约定

- `main` 始终可合并：每个 PR 合入前通过 CI，下游可以随时 `--ref main`。需要固定版本的下游用 `--ref <提交或 tag>`。
- 破坏性变更在 PR 标题前加 `[破坏性]`，并在描述中写下游的迁移步骤。破坏性变更包括：框架 API 或命令签名变化、设置与项目数据格式变化、身份文件结构变化、产品注册方式变化、文件移动或改名。
- 文件移动或改名单独成一个提交，不同时改内容，便于 Git 识别改名。
- 身份文件结构（主窗口标签、`bundle.fileAssociations` 等）变化时，在同一 PR 中更新 [product-identity.mjs](../scripts/lib/product-identity.mjs)，否则下游同步时无法自动回正。
- 新的示例写在产品区的独立文件里，在产品入口登记；框架条目不写进产品区。
- 模板仓库不提交 `template.json`。
- 模板的 `LICENSE` 是专有版权声明，只对模板仓库有效，不授权派生产品。
