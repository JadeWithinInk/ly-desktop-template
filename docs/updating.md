# 在线更新

派生产品在 `src-tauri/updater.json` 配置在线更新，默认关闭。配置属于构建输入，每个派生产品管理自己的更新源和签名密钥。

```json
{
  "enabled": true,
  "publicKey": "<更新签名公钥 .pub 文件的完整内容>",
  "endpoints": {
    "stable": "https://github.com/<owner>/<repo>/releases/latest/download/latest.json",
    "beta": "https://github.com/<owner>/<repo>/releases/download/updater-beta/beta.json"
  }
}
```

| 字段 | 说明 |
| --- | --- |
| `enabled` | 是否启用在线更新。 |
| `publicKey` | Tauri 更新签名公钥，应用用它验证更新包。 |
| `endpoints.stable` | 正式通道的 HTTPS 清单地址，启用时必填。 |
| `endpoints.beta` | 测试通道的 HTTPS 清单地址，可留空；留空时界面不显示通道切换。 |

旧格式 `{ "enabled", "endpoint", "publicKey" }` 仍然有效，`endpoint` 视为正式通道。两种写法同时出现时以 `endpoints.stable` 为准，发版流水线会拒绝两者不一致的配置。

应用启动后在后台检查一次。“关于”页支持手动检查，发现新版本时显示版本和发布说明。重新检查失败会撤下旧的安装入口，检查成功后可再次安装。发现新版的提示出现和关闭时都不下载，只有用户在“关于”页确认后才开始下载。未配置、服务不可达及校验失败均可继续使用当前版本。

## 更新通道

| 通道 | 清单 | 收到的版本 |
| --- | --- | --- |
| 正式版（默认） | `endpoints.stable` | 最新正式版 |
| 测试版 | `endpoints.beta` | 测试版与正式版中较新的一个 |

配置了测试通道时，“关于”页的更新卡片显示“正式版 / 测试版”切换。选择保存在应用设置 `settings.json` 的 `updateChannel` 字段（`stable` / `beta`，缺省为 `stable`），切换后立即按新通道重新检查。这是带默认值的新字段，旧设置文件无需迁移。

- 测试通道的清单由发版流水线维护：正式版发布后也会写入测试通道，测试版用户因此能收到比当前测试版更新的正式版。
- 从测试版切回正式版不会降级。当前装的测试版（如 `1.4.0-beta.1`）高于最新正式版（`1.3.0`）时显示“已是最新版本”，等正式版超过当前版本（`1.4.0`）后再更新；要立即回到正式版只能手动安装。
- 设置为测试版而产品未配置 `endpoints.beta` 时，按正式通道检查，并提示“此应用未提供测试通道”。

后端命令 `set_update_channel` 保存通道并返回设置；`update_check` 的结果带 `channel`（本次实际使用的通道）和 `channels`（已配置的通道），类型见 [desktop.ts](../src/desktop.ts)。

## 版本比较与回退

应用默认只安装比当前版本高的版本（按语义化版本比较，`1.3.0-beta.2` < `1.3.0`）。清单可以额外声明 `rollback_from`，列出被撤回的版本：

```json
{
  "version": "1.2.0",
  "notes": "……",
  "pub_date": "2026-12-11T08:00:00Z",
  "platforms": { "windows-x86_64": { "signature": "……", "url": "……" } },
  "rollback_from": ["1.3.0", "1.3.1"]
}
```

当前版本恰好在 `rollback_from` 中且清单版本更低时，应用把清单版本作为“回退”提供：“关于”页显示“当前版本已被发布方撤回，建议回退到 1.2.0”，按钮为“回退到此版本”，确认框说明回退后的数据风险。回退包仍须通过同一公钥的签名校验，安装流程与升级相同。不在列表中的版本、相同版本和更高版本都不受影响。比较规则在 [updates.rs](../src-tauri/src/updates.rs) 的 `offer` 中，实现方式是把 updater 插件的 `version_comparator` 放宽为“版本不同”，再按清单原文中的 `rollback_from` 判定。

回退清单的生成与发布步骤、回退前的数据兼容检查见[发版 › 坏版本回退](releasing.md#坏版本回退)。

## 下载与安装过程

确认后，“关于”页依次显示：

| 阶段 | 界面 | 说明 |
| --- | --- | --- |
| 下载中 | 进度条、百分比和已下载量 | 服务端未返回 `Content-Length` 时显示不定进度条和已下载量。下载期间可以继续使用应用，离开再回到“关于”页仍能看到当前进度。 |
| 正在安装 | 不定进度条与“正在校验签名、即将关闭”的说明 | 下载完成后校验更新包签名并启动安装程序。 |
| 失败 | 原因与“重试” | 网络中断、签名不符或安装程序无法启动时保留当前版本。“重试”重新下载同一版本，“检查更新”清除失败状态并重新检查。 |

Windows 上的实际行为（tauri-plugin-updater 2.14.1、Tauri CLI 2.13.0 的 NSIS 模板）：签名校验通过后，插件以 `/P /UPDATE /R` 参数启动 NSIS 安装程序，随即调用 `std::process::exit(0)` 结束当前进程，不经过 Tauri 的正常退出流程。安装程序以被动模式显示进度窗口，无需操作，完成后自动关闭，并按 `/R` 以原启动参数重新打开应用。安装程序未能完成时应用不会自动重启，再次打开仍是当前版本。回退安装依赖 `bundle.windows.allowDowngrades`（默认 `true`），产品不要关闭它。

检查请求整体限时 15 秒。下载不限总时长，连接超过 15 秒或连续 30 秒没有收到数据时判为失败。

## 进度通知

后端在 `update_install` 执行期间通过 Tauri 事件 `updates:progress` 推送状态，载荷为 `UpdateProgress`（事件名与类型定义在 [desktop.ts](../src/desktop.ts)）。`revision` 单调递增，前端只接受更新的状态。下载进度至多每 200 毫秒推送一次，其余数据块只累计字节数。

选用事件而非 Channel：Channel 只投递给发起 `update_install` 的那次调用，页面卸载后无法重新接上；事件可被重新挂载的页面再次订阅。页面挂载时先订阅事件，再用 `update_progress` 读取当前状态，补上订阅之前的进度。

同一时间只允许一个安装任务。下载或安装进行中再次调用 `update_install` 会被拒绝；`update_check` 不会联网，也不会清除待安装的更新，直接返回正在安装的版本。界面在此期间禁用“检查更新”“安装更新”和通道切换。

## 发版

发布时保持产品的 Tauri identifier，递增应用版本。维护者使用 Tauri CLI 的 signer 生成并保存独立更新密钥，公钥与签名须来自同一对更新密钥。仓库自带的发版流水线由 tag 触发，生成签名安装包、`latest.json` 与更新日志并上传到草稿 Release；发布后再维护测试通道的 `beta.json`。密钥、secrets、演练、通道与回退见[发版](releasing.md)。清单格式见 [Tauri 更新插件说明](https://v2.tauri.app/plugin/updater/)。
