# 发版

[发版流水线](../.github/workflows/release.yml)由 `v*` tag 触发，也可在 GitHub Actions 页面手动运行，输入已有 tag 并可选填写发布说明。流水线构建 NSIS 正式安装包、更新签名 `.sig` 与更新清单 `latest.json`，然后创建草稿 Release。PR 流水线和本地 `pnpm package` 不生成更新产物，也不需要签名密钥。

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
  "endpoint": "https://github.com/<owner>/<repo>/releases/latest/download/latest.json",
  "publicKey": "<qa-inspector.key.pub 文件的完整内容>"
}
```

应用运行时用这里的公钥验证更新包。`tauri.conf.json` 中的 `plugins.updater.pubkey` 保持空字符串；发版时流水线把 `updater.json` 的公钥写入构建配置，供 Tauri CLI 生成签名，因此公钥只需维护这一处。

`releases/latest/download/latest.json` 始终指向最新的已发布正式版，草稿和预发布版本不会被选中。应用匿名下载清单和安装包，所以 Release 所在仓库须公开。私有仓库需要把 `latest.json` 与安装包同步到可匿名访问的 HTTPS 地址，同时修改 `endpoint` 和 [scripts/release.mjs](../scripts/release.mjs) 中生成的下载地址。`endpoint` 与本仓库地址不一致时，流水线会给出提示。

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

未配置更新私钥、`updater.json` 未启用或公钥无效时，流水线在构建前失败，不会产出无法更新的版本。`src-tauri/diagnostics.json` 启用了[诊断回传](diagnostics.md#回传给技术支持)但地址不是 HTTPS、请求头或上限无效时，同样在构建前失败；未启用时只在日志中注明。

## 发布一个版本

1. 用脚本一次改齐 `package.json`、`tauri.conf.json`、`Cargo.toml` 与 `Cargo.lock` 中的版本号，按常规流程合入主分支：

   ```powershell
   pnpm set-version 1.2.0
   pnpm set-version --check
   ```

2. 在合入后的提交上打附注 tag 并推送。tag 说明就是发布说明，会写入 Release 正文和 `latest.json`，在应用的更新提示中显示。手动运行时填写的说明优先；两者都没有时使用“产品名 版本号”。

   ```powershell
   git tag -a v1.2.0 -m "修复项目导入时的路径问题"
   git push origin v1.2.0
   ```

   版本号需符合语义化版本。带 `-` 的版本（如 `v1.3.0-beta.1`）会创建预发布版本，不进入 `latest` 更新通道。

3. 流水线依次执行：
   - 校验 tag 与各处版本号一致，检查更新配置与私钥是否已配置；
   - 运行与 PR 流水线相同的前端测试、前端构建、Rust 格式检查和 Rust 测试；
   - 配置了证书时导入 Authenticode 证书，否则在日志和运行摘要中标明“未签名”；
   - 以 `bundle.createUpdaterArtifacts` 构建 NSIS 安装包和 `.sig`；
   - 用 `updater.json` 的公钥验证 `.sig`，确认已安装的版本能接受这次更新，再生成 `latest.json`；
   - 创建草稿 Release，上传安装包、`.sig` 和 `latest.json`。安装包按 Cargo 包名重命名为 `<包名>_<版本>_x64-setup.exe`，避免 GitHub 改写资源名中的空格等字符。

4. 下载草稿中的安装包，验证全新安装和覆盖安装，确认无误后在 GitHub 上发布草稿。发布之前，已安装的应用看不到新版本；发布后可在装有上一版本的机器上从“关于”页检查更新。

修改 Release 正文不会改变 `latest.json` 中的说明；如需修改应用内显示的说明，编辑 `latest.json` 的 `notes` 后重新上传该资源，签名不受影响。某次运行失败时，若已生成草稿，先删除草稿，再在 Actions 中手动运行并输入同一个 tag。

## Authenticode 代码签名

代码签名可选。未签名的安装包能正常安装和更新，但 Windows SmartScreen 会提示未知发布者。

配置 `WINDOWS_CERTIFICATE` 后，流水线把 PFX 导入运行环境的证书存储，并通过 `bundle.windows.certificateThumbprint` 交给 Tauri。Tauri 在构建过程中用 signtool 依次为应用主程序、NSIS 插件、卸载程序和安装包签名并加盖时间戳，之后才生成更新签名，因此 `.sig` 对应已签名的安装包。流水线随后校验安装包签名有效且签名证书与导入的证书一致。

现行规则要求代码签名证书私钥保存在硬件或云端密钥服务中，新签发的证书往往无法导出为 PFX。这种情况下改用云端签名服务（如 Azure Trusted Signing、Azure Key Vault）：在 `scripts/release.mjs` 的 `config` 中把 `certificateThumbprint` 等字段换成 `bundle.windows.signCommand`，命令中的 `%1` 为待签名文件路径；再删除工作流中的证书导入步骤，并把签名校验改为检查所用证书。配置方式见 [Tauri Windows 代码签名](https://v2.tauri.app/distribute/sign/windows/)。

## 密钥保管

已安装的应用只信任构建时写入的更新公钥。

- **私钥或密码丢失**：无法再签发能被已安装版本接受的更新。用户只能手动下载安装带新公钥的版本，之后才能恢复在线更新。请把私钥和密码备份在团队密钥保管处。
- **私钥泄露或需要轮换**：生成新密钥对，把新公钥写入 `updater.json`；secrets 中暂时保留旧私钥，并添加仓库变量 `UPDATER_PREVIOUS_PUBLIC_KEY`，内容为旧公钥。这样发出的过渡版本由旧私钥签名、内置新公钥，流水线按旧公钥校验签名。过渡版本发布后，把 secrets 换成新私钥并删除该变量。未及时更新到过渡版本的用户需要手动安装。
