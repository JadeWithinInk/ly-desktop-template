# 发版

[发版流水线](../.github/workflows/release.yml)有三种运行方式，共用同一组步骤：

| 触发 | 模式 | 结果 |
| --- | --- | --- |
| 推送 `v*` tag，或手动运行并填写 tag | 正式 | 构建签名安装包、`.sig`、`latest.json` 与 Release 正文，创建草稿 Release |
| 发版相关文件变化的 PR，或手动运行并勾选“演练” | [演练](#演练) | 用一次性密钥走完同样的步骤，产物只上传为 workflow artifact，不创建 Release |
| 在 GitHub 上发布 Release（含预发布） | 维护通道 | 按需更新[测试通道](#更新通道)的 `beta.json` |

PR 上的 Windows 流水线和本地 `pnpm package` 不生成更新产物，也不需要签名密钥。

## 首次配置

### 生成更新签名密钥

每个产品使用自己的更新密钥对。在仓库之外的位置生成，按提示设置密码：

```powershell
pnpm tauri signer generate -w "$HOME\.tauri\qa-inspector.key"
```

得到私钥 `qa-inspector.key` 和公钥 `qa-inspector.key.pub`。私钥和密码只放进仓库 secrets 与团队的密钥保管处，不要提交到仓库。

### 填写更新源与公钥

修改 `src-tauri/updater.json` 并提交：

```json
{
  "enabled": true,
  "publicKey": "<qa-inspector.key.pub 文件的完整内容>",
  "endpoints": {
    "stable": "https://github.com/<owner>/<repo>/releases/latest/download/latest.json",
    "beta": "https://github.com/<owner>/<repo>/releases/download/updater-beta/beta.json"
  }
}
```

不需要测试通道时把 `beta` 留空。字段与旧格式的兼容见[在线更新](updating.md)。

应用运行时用这里的公钥验证更新包。`tauri.conf.json` 中的 `plugins.updater.pubkey` 保持空字符串；发版时流水线把 `updater.json` 的公钥写入构建配置，供 Tauri CLI 生成签名，因此公钥只需维护这一处。

`releases/latest/download/latest.json` 始终指向最新的已发布正式版，草稿和预发布版本不会被选中。应用匿名下载清单和安装包，所以 Release 所在仓库须公开；私有仓库与自建更新源见[自建更新源](#私有仓库与自建更新源)。`endpoints` 与本仓库地址不一致时，流水线会给出提示。

### 配置 secrets

在仓库 **Settings → Secrets and variables → Actions** 中添加：

| 名称 | 类型 | 必需 | 内容 |
| --- | --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | secret | 是 | 私钥文件的完整内容 |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | secret | 私钥设了密码时 | 生成私钥时的密码 |
| `WINDOWS_CERTIFICATE` | secret | 否 | Authenticode 证书 PFX 的 Base64 |
| `WINDOWS_CERTIFICATE_PASSWORD` | secret | 否 | PFX 密码 |
| `WINDOWS_TIMESTAMP_URL` | variable | 否 | 时间戳服务，默认 `http://timestamp.digicert.com` |

也可以用 GitHub CLI 设置：

```powershell
gh secret set TAURI_SIGNING_PRIVATE_KEY --body (Get-Content "$HOME\.tauri\qa-inspector.key" -Raw)
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD
gh secret set WINDOWS_CERTIFICATE --body ([Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx")))
gh secret set WINDOWS_CERTIFICATE_PASSWORD
```

未配置更新私钥、`updater.json` 未启用或公钥无效时，正式模式在构建前失败，不会产出无法更新的版本。`src-tauri/diagnostics.json` 启用了[诊断回传](diagnostics.md#回传给技术支持)但地址不是 HTTPS、请求头或上限无效时，同样在构建前失败；未启用时只在日志中注明。

## 演练

演练让流水线在没有 secrets、没有 tag 的情况下真正跑一遍，用来验证流水线本身和发版脚本的改动。以下文件变化的 PR 自动运行演练：`release.yml`、`scripts/release.mjs`、`scripts/lib/release.mjs`、`scripts/set-version.mjs`、`src-tauri/tauri.conf.json`、`src-tauri/updater.json`。也可以在 Actions 页面手动运行，勾选“演练”，tag 留空。

演练与正式模式只差下面几步，其余步骤（检查、构建、签名校验、清单与更新日志）完全相同：

| 步骤 | 正式 | 演练 |
| --- | --- | --- |
| 检出 | `refs/tags/<tag>` 与附注 tag 说明 | PR 合并提交或所选分支 |
| 更新密钥与配置 | secrets 与仓库中的 `updater.json` | `tauri signer generate` 生成一次性密钥对；`release.mjs rehearse` 把临时公钥和本仓库的两个清单地址写入工作区的 `updater.json`（不提交） |
| tag | 触发的 tag | `v<当前版本号>` |
| 测试通道与回退清单 | 发布后由“维护通道”生成 | 额外生成 `beta.json` 和假设 `999.0.0` 被撤回的 `rollback-latest.json` |
| 结束 | 创建草稿 Release | 上传名为 `release` 的 workflow artifact |

演练的一次性私钥只存在于本次运行，产物中的安装包内置的是临时公钥，不能作为正式版本分发。即使仓库配置了真实 secrets，演练也不会用它们为更新包签名；配置了 Authenticode 证书时演练同样会做代码签名，用于验证证书流程。

本地演练（需要 Rust 与前端依赖，约 5–10 分钟）：

```powershell
$key = "$env:TEMP\rehearsal.key"; $password = [guid]::NewGuid().ToString("N")
pnpm exec tauri signer generate --ci --force --write-keys $key --password $password
node scripts/release.mjs rehearse --public-key-file "$key.pub"
$env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content $key -Raw).Trim(); $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $password
node scripts/release.mjs preflight --tag v<版本号>
node scripts/release.mjs config --output "$env:TEMP\release.conf.json"
pnpm exec tauri build --ci --bundles nsis --config "$env:TEMP\release.conf.json" '--' --locked
node scripts/release.mjs manifest --tag v<版本号> --output "$env:TEMP\release"
git checkout -- src-tauri/updater.json
```

## 发布一个版本

1. 改版本号并生成更新日志，核对 `CHANGELOG.md` 后随版本号修改一起提交，按常规流程合入主分支：

   ```powershell
   pnpm set-version 1.2.0
   pnpm changelog 1.2.0
   pnpm set-version --check
   ```

2. 在合入后的提交上打 tag 并推送。附注 tag 的说明（或手动运行时填写的说明）是面向用户的摘要，优先于自动生成的内容，见[更新日志](#更新日志)。

   ```powershell
   git tag -a v1.2.0 -m "修复项目导入时的路径问题"
   git push origin v1.2.0
   ```

   版本号需符合语义化版本。带 `-` 的版本（如 `v1.3.0-beta.1`）创建预发布版本，不进入正式通道，发布后进入测试通道。

3. 流水线依次执行：
   - 校验 tag 与各处版本号一致，检查更新配置与私钥是否已配置；
   - 运行与 PR 流水线相同的前端测试、前端构建、Rust 格式检查和 Rust 测试；
   - 配置了证书时导入 Authenticode 证书，否则在日志和运行摘要中标明“未签名”；
   - 以 `bundle.createUpdaterArtifacts` 构建 NSIS 安装包和 `.sig`；
   - 用 `updater.json` 的公钥验证 `.sig`，确认已安装的版本能接受这次更新，再生成 `latest.json` 与 Release 正文；
   - 创建草稿 Release，上传安装包、`.sig` 和 `latest.json`。安装包按 Cargo 包名重命名为 `<包名>_<版本>_x64-setup.exe`，避免 GitHub 改写资源名中的空格等字符。

4. 下载草稿中的安装包，验证全新安装和覆盖安装，确认无误后在 GitHub 上发布草稿。发布之前，已安装的应用看不到新版本。发布后流水线以“维护通道”方式运行，按需更新测试通道；之后可在装有上一版本的机器上从“关于”页检查更新。

修改 Release 正文不会改变 `latest.json` 中的说明；如需修改应用内显示的说明，编辑 `latest.json` 的 `notes` 后重新上传该资源，签名不受影响。某次运行失败时，若已生成草稿，先删除草稿，再在 Actions 中手动运行并输入同一个 tag（不勾选“演练”）。

## 更新日志

更新日志来自 git 历史：上一个 tag 到本次 tag 之间主分支上的第一父提交。

- 范围：正式版从上一个正式版 tag 算起（跨过中间的测试版，汇总整个周期）；测试版从上一个任意版本 tag 算起。没有更早的 tag 时从仓库起点算起，起点之前的历史不想收入时（例如首个版本之前的设计讨论提交），用 `--since <提交或 tag>` 指定起点，只对 `pnpm changelog` 有效，流水线读取的是已提交的 `CHANGELOG.md`。
- 条目：`Merge pull request #N from …` 合并提交取提交说明中的 PR 标题；直接提交取标题，标题末尾的 `(#N)` 识别为 PR 号；其他合并提交（如 `Merge branch …`）忽略。
- 分类：标题以 `[破坏性]` 开头的归入“破坏性变更”（去掉前缀），以“修复”“修正”或 `fix` 开头的归入“修复”，其余归入“变更”。
- GitHub API：流水线带 `--github` 运行，按 PR 号读取当前标题（合并后改过的标题以 API 为准）；API 不可用或离线时给出警告并退回 git 历史。本地运行 `pnpm changelog <版本号> --github` 同样可用，未设 `GH_TOKEN` 时受匿名限额约束。

产出三份内容：

| 产出 | 位置 | 内容 |
| --- | --- | --- |
| `CHANGELOG.md` | 仓库根目录，发版前由 `pnpm changelog <版本号>` 生成并随版本号一起提交 | `## <版本> - <日期>` 下按分类列出条目和 PR 号。同一版本再次生成时整节重写；可手工润色。 |
| Release 正文 | 草稿 Release 的说明 | 摘要（手动说明或附注 tag 说明，有则置顶）+ `## 变更` + 对比链接。`CHANGELOG.md` 已有本版本一节时用其内容，否则按 git 历史生成。 |
| `latest.json` 的 `notes` | 应用“关于”页的更新提示 | 有摘要时只用摘要；否则把变更列表转为纯文本，去掉 PR 号，最多 10 条、约 800 字，超出部分写“另有 N 项，详见发布说明”。 |

选择“发版前生成并提交”而不是由流水线产出 `CHANGELOG.md`：更新日志随版本号修改一起经过评审，可在合入前修改措辞；流水线读取它，Release 正文与仓库记录保持一致；tag 指向的提交里已包含本版本的更新日志。版本号 PR 合入后应尽快打 tag，否则其间合入的 PR 只出现在 Release 正文的生成内容里（`CHANGELOG.md` 已有本版本一节时不会出现），需要重新运行 `pnpm changelog`。

PR 标题会直接出现在更新日志中，面向开发者；希望用户在应用内看到更易懂的说明时，写在附注 tag 说明里。模板仓库提交的 `CHANGELOG.md` 记录模板自己的版本，派生产品不要沿用：初始化后删除它，第一次发版时由 `pnpm changelog` 重新创建。它与 `LICENSE` 同属[产品自有文件](template-sync.md#框架区与产品区)，同步模板时不会被覆盖。

## 更新通道

| 通道 | 清单 | 由谁维护 |
| --- | --- | --- |
| 正式版 | `releases/latest/download/latest.json` | GitHub 自动指向最新的已发布正式版 |
| 测试版 | 固定预发布 Release `updater-beta` 中的 `beta.json` | 流水线在每次发布 `v*` Release 后更新 |

发布任意 `v*` Release（正式或预发布）后，流水线的 `channels` 作业下载该 Release 的 `latest.json`，与测试通道现有的 `beta.json`（从 `updater.json` 的 `endpoints.beta` 读取，不存在视为空）比较，新版本更高时上传为 `updater-beta` 的 `beta.json`。因此：

- 发布 `1.3.0-beta.1` → 测试通道变为 `1.3.0-beta.1`，正式通道不变；
- 发布 `1.3.0` → 正式通道变为 `1.3.0`；它高于 `1.3.0-beta.1`，测试通道也变为 `1.3.0`；
- 测试通道已是 `1.4.0-beta.1` 时发布修补版 `1.3.1` → 正式通道变为 `1.3.1`，测试通道保持 `1.4.0-beta.1`。

`updater-beta` 第一次由流水线创建为预发布版本，避免成为 `latest`。保持它的预发布状态，不要删除。草稿不触发维护通道，因此测试版用户不会拿到尚未发布、下载地址还不可用的版本。`updater.json` 未配置 `endpoints.beta` 时，维护通道作业直接跳过。

手动发布后维护通道作业失败时，在本地按同样的步骤补上：

```powershell
gh release download v1.3.0 --pattern latest.json --dir release
node scripts/release.mjs channel --manifest release/latest.json --output release/beta.json
gh release upload updater-beta release/beta.json --clobber
```

### 私有仓库与自建更新源

应用匿名读取清单与安装包。私有仓库或内网分发时，把下列文件同步到可匿名访问的 HTTPS 地址：

| 文件 | 来源 | 对应 `updater.json` |
| --- | --- | --- |
| `latest.json` | 每个正式版 Release 的资源 | `endpoints.stable` |
| `beta.json` | `release.mjs channel` 的输出 | `endpoints.beta` |
| `<包名>_<版本>_x64-setup.exe` | 每个 Release 的资源 | 清单中的 `url` |

同时修改 [scripts/release.mjs](../scripts/release.mjs) `manifest` 中生成下载地址的代码，使 `url` 指向自建地址。`channel` 命令按 `endpoints.beta` 读取现有清单，也可以用 `--current <文件>` 指定；把工作流 `channels` 作业中的 `gh release upload` 换成上传到自建源。正式通道没有 GitHub 的 `latest` 语义，同步脚本需自己保证只把已发布的正式版写入 `latest.json`。

## 坏版本回退

发布后发现某个版本有严重问题时，按以下顺序处理。示例中坏版本为 `1.3.0`，上一个好版本为 `1.2.0`。

### 两种办法

| | 回退清单（推荐，已实现） | 用旧代码打更高版本号重发 |
| --- | --- | --- |
| 做法 | 为 `1.2.0` 生成带 `rollback_from: ["1.3.0"]` 的清单，替换正式通道的 `latest.json` | 回滚代码后发布 `1.3.1` |
| 速度 | 几分钟，不重新构建，沿用 `1.2.0` 已验证、已签名的安装包 | 一次完整发版（检查 + 构建，约半小时以上） |
| 适用版本 | 坏版本必须已包含回退支持（本模板加入通道功能之后的版本） | 任何版本 |
| 版本号 | 用户版本号会变低 | 单调递增 |
| 数据兼容 | 相同：回到旧代码，坏版本写下的新格式数据都要处理，见下文 | 相同 |

回退清单解决“立刻止损”；随后仍应修复问题并发布 `1.3.1`，坏版本和已回退的用户都会正常升级到它。坏版本不含回退支持时，只能用第二种办法。

### 步骤

1. **撤回坏版本**。把坏版本的 Release 改回草稿，正式通道随即不再指向它，新用户也无法从 Release 页下载：

   ```powershell
   gh release edit v1.3.0 --draft=true
   gh release edit v1.2.0 --latest
   ```

   确认 `https://github.com/<owner>/<repo>/releases/latest/download/latest.json` 已是 `1.2.0`。只做这一步时，已装 `1.3.0` 的用户看到的是更低的 `1.2.0`，应用不会降级，他们停留在坏版本。

2. **检查数据兼容**（见下一节），确认回退到 `1.2.0` 后已升级用户的设置和项目仍能使用。

3. **生成并发布回退清单**。回退清单就是 `1.2.0` 原来的 `latest.json` 加上 `rollback_from`，签名和下载地址不变：

   ```powershell
   gh release download v1.2.0 --pattern latest.json --dir rollback
   node scripts/release.mjs rollback --manifest rollback/latest.json --from 1.3.0 --output rollback/latest.json
   gh release upload v1.2.0 rollback/latest.json --clobber
   ```

   `--from` 可列出多个坏版本（逗号分隔），只能是比回退目标更高的版本；`--notes` 可替换应用内显示的说明。装着 `1.3.0` 的用户下次检查时看到“当前版本已被发布方撤回，建议回退到 1.2.0”，确认后安装 `1.2.0`。低于 `1.2.0` 的用户照常升级，不受 `rollback_from` 影响。

4. **测试通道**。坏版本若已进入测试通道（`beta.json` 的版本是 `1.3.0`，或坏版本本身是测试版），把同一份回退清单上传为 `beta.json`；回退目标是测试版时，以该测试版 Release 的 `latest.json` 为 `--manifest`：

   ```powershell
   Copy-Item rollback/latest.json rollback/beta.json
   gh release upload updater-beta rollback/beta.json --clobber
   ```

5. **修复后发布新版本**。`1.3.1` 发布后成为 `latest`，其清单不带 `rollback_from`；`1.2.0` 的清单保留回退标记不影响任何人。测试通道由维护通道作业自动更新为 `1.3.1`。

演练流水线每次都用实际构建出的 `latest.json` 生成一份 `rollback-latest.json`（假设 `999.0.0` 被撤回），保证回退清单的生成逻辑和清单格式一直可用。

### 撤回后的各类用户

| 用户 | 结果 |
| --- | --- |
| 尚未检查到坏版本 | 只会看到 `1.2.0`，不受影响 |
| 检查到坏版本、尚未点击安装 | 应用内缓存的仍是 `1.3.0` 的下载地址，Release 改为草稿后该地址失效，安装会报下载失败；重新“检查更新”即得到当前清单。应用不在后台预先下载，不存在“已下载未安装”的更新包 |
| 已从 Release 页手动下载坏版本安装包 | 无法收回，仍可安装；安装后按回退清单提示回退 |
| 已装坏版本 | 第 3 步之前停留在坏版本；之后收到回退提示 |
| 删除而非改为草稿 | 效果相同，但安装包与 tag 说明一并丢失，不便于事后排查，推荐改为草稿 |

### 数据兼容

回退把用户带回旧代码，坏版本写下的数据可能是旧代码不认识的格式：

| 数据 | 坏版本提升了版本号时，旧版本的表现 | 处理 |
| --- | --- | --- |
| 应用设置 `schema`（[设置与迁移](settings.md)） | 拒绝启动：“设置版本 N 高于本应用支持的版本” | 坏版本迁移前已把原文件备份为资料目录下的 `settings.backup-<uuid>.json`；用它覆盖 `settings.json` 后启动，迁移后的修改会丢失 |
| 模块设置 `version` | 该模块显示默认值且不可修改，其余正常 | 同上，从备份恢复该模块 |
| 项目清单与模块数据（[项目文件与迁移](projects.md)） | 项目列入“无法打开的项目”，标为“需要更高版本” | 迁移前的原数据在项目的 `backups/` 中；或等待修复版本 |

因此：

- 发布回退清单前，用 `git diff v1.2.0 v1.3.0 -- src-tauri/src/settings.rs src-tauri/src/settings src-tauri/src/projects` 以及产品模块的迁移链，确认坏版本是否提升了设置 `schema`、模块版本或项目格式版本。
- 只增加带默认值字段的版本可以放心回退（旧版本忽略多出的字段）。
- 提升了设置 `schema` 的版本不要用回退清单批量回退：用户回退后应用无法启动。改为尽快发布修复版本；确需回到旧代码时，用“旧代码 + 更高版本号”重发，并在旧代码中保留能读取新格式的迁移或兼容逻辑。
- 回退说明（`--notes`）中写明受影响的数据与恢复方法，供技术支持使用。

### 回退演练

在正式需要之前，用一个测试仓库或测试版本演练一次：

1. 发布 `0.1.0` 和 `0.1.1` 两个版本，在测试机上装 `0.1.1`；
2. 按上面的第 1、3 步撤回 `0.1.1`、为 `0.1.0` 发布回退清单；
3. 在测试机的“关于”页检查更新，确认出现回退提示，安装后版本为 `0.1.0`，设置与项目正常打开；
4. 发布 `0.1.2`，确认测试机收到普通升级。

## Authenticode 代码签名

代码签名可选。未签名的安装包能正常安装和更新，但 Windows SmartScreen 会提示未知发布者。

配置 `WINDOWS_CERTIFICATE` 后，流水线把 PFX 导入运行环境的证书存储，并通过 `bundle.windows.certificateThumbprint` 交给 Tauri。Tauri 在构建过程中用 signtool 依次为应用主程序、NSIS 插件、卸载程序和安装包签名并加盖时间戳，之后才生成更新签名，因此 `.sig` 对应已签名的安装包。流水线随后校验安装包签名有效且签名证书与导入的证书一致。

现行规则要求代码签名证书私钥保存在硬件或云端密钥服务中，新签发的证书往往无法导出为 PFX。这种情况下改用云端签名服务（如 Azure Trusted Signing、Azure Key Vault）：在 `scripts/release.mjs` 的 `config` 中把 `certificateThumbprint` 等字段换成 `bundle.windows.signCommand`，命令中的 `%1` 为待签名文件路径；再删除工作流中的证书导入步骤，并把签名校验改为检查所用证书。配置方式见 [Tauri Windows 代码签名](https://v2.tauri.app/distribute/sign/windows/)。

## 密钥保管

已安装的应用只信任构建时写入的更新公钥。

- **私钥或密码丢失**：无法再签发能被已安装版本接受的更新。用户只能手动下载安装带新公钥的版本，之后才能恢复在线更新。请把私钥和密码备份在团队密钥保管处。
- **私钥泄露或需要轮换**：生成新密钥对，把新公钥写入 `updater.json`；secrets 中暂时保留旧私钥，并添加仓库变量 `UPDATER_PREVIOUS_PUBLIC_KEY`，内容为旧公钥。这样发出的过渡版本由旧私钥签名、内置新公钥，流水线按旧公钥校验签名。过渡版本发布后，把 secrets 换成新私钥并删除该变量。未及时更新到过渡版本的用户需要手动安装。演练不读取该变量。
- **回退跨越密钥轮换**：回退清单沿用回退目标原有的签名。回退目标早于过渡版本时，它由旧私钥签名，已装新公钥的版本会拒绝；这种情况只能用“旧代码 + 更高版本号”重发。
