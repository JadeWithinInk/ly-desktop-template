# 派生产品初始化

用 GitHub 的 **Use this template** 创建产品仓库，克隆后在仓库根目录运行初始化脚本。每个产品使用独立的反向域名标识，例如 `com.example.inspector`。Tauri 按此标识选择本机应用数据根目录，开发版和正式版分别使用自己的子目录。

```powershell
pnpm install --frozen-lockfile
node scripts/init-product.mjs --name "质量检查" --package qa-inspector --identifier com.example.inspector --project-extension qaproj --url-scheme qa-inspector --icon brand.png --dry-run
node scripts/init-product.mjs --name "质量检查" --package qa-inspector --identifier com.example.inspector --project-extension qaproj --url-scheme qa-inspector --icon brand.png
```

`--dry-run` 列出即将改动的文件。必填参数分别是用户看到的产品名、npm/Cargo 包名、应用标识和项目包扩展名。扩展名不带点，以小写字母开头，由 2–16 个小写字母或数字组成，不能沿用模板的 `lyproj` 或常见系统扩展名，避免两个产品争用同一文件关联。`--url-scheme` 可选，是应用注册的协议链接 scheme，用户点击 `<scheme>://…` 链接时由系统唤起应用，省略时取应用标识（反向域名本身就是合法的 scheme）。它以小写字母开头，由小写字母、数字、`+`、`-`、`.` 组成，长度 2–150，不能沿用模板的 `com.liangyur.lydesktoptemplate`，也不能是 `http`、`https`、`file`、`mailto` 等常见保留 scheme，或以 `ms-`、`microsoft` 开头，避免劫持系统与其他应用的协议。`--icon` 接受方形 PNG 并通过 Tauri CLI 生成 Windows 嵌入图标和应用标题栏图标，省略时沿用模板图标。脚本同时写入血缘记录 `template.json`，保存模板仓库地址、派生时的文件树和上述身份参数，供日后[跟进模板更新](template-sync.md)时识别合并基点、自动回正身份文件。审核 `git diff` 后连同 `template.json` 一起提交。

脚本仅更新根包名、Cargo 包名和对应锁文件记录、Tauri 产品名/主窗口标题/应用标识、项目包文件关联（扩展名、`<应用标识>.project` 与“<产品名> 项目包”）、协议链接 scheme（`tauri.conf.json` 的 `plugins.deep-link.desktop.schemes`）、HTML 标题与选中的图标。应用代码从文件关联读取扩展名，无需另行修改，见[项目包文件关联](projects.md#项目包文件关联)。不需要协议链接的产品，删除 `tauri.conf.json` 中的 `plugins.deep-link`：初始化不会重新添加，之后同步模板时也保持删除。窗口与协议链接的用法见[窗口与协议链接](windows-and-links.md)。源码中的业务模块、配置和其他依赖保持原状。改名逻辑在 [product-identity.mjs](../scripts/lib/product-identity.mjs)，模板同步复用同一份实现。初始化会在完成预检后暂存修改和原文，写入异常时回滚本次改动。若进程被强制终止并留下 `.ly-product-init/`，先将 `original/` 中的文件与工作区比较，恢复或保留所需改动，再删除这个临时目录并重试。

已投用产品应保留其应用标识。更换标识后应用会从新的数据目录启动；业务项目可通过导出与导入迁移。项目包扩展名同样应保持不变，否则用户手中的旧项目包不再关联到应用，导入对话框也不再列出它们。协议链接 scheme 也应保持不变，否则已发出的旧链接无法再唤起应用。授权产品 UUID、在线更新源及公钥由产品维护者分别配置，见[授权接入](licensing.md)、[在线更新](updating.md)与[发版](releasing.md)。初始化脚本不改动 `updater.json`，更新源地址取决于产品仓库，在首次发版前配置。

初始化脚本不改写 `LICENSE`，也不清理模板的 `CHANGELOG.md`，完成后会打印提示。模板的 `LICENSE` 是 JadeWithinInk 的专有版权声明，只对模板仓库有效；产品初始化后应：

- 把 `LICENSE` 替换为产品自己的许可证，版权人改为产品的所有者，并同步修改 `package.json` 的 `license` 与 `src-tauri/Cargo.toml` 的 `license`（`package.json` 无许可证时写 `UNLICENSED`）。依赖审计对 `publish = false` 的包不检查许可证，见 [deny.toml](../deny.toml)。
- 删除模板的 `CHANGELOG.md`，或只保留文件头；产品第一次发版时运行 `pnpm changelog <版本号>`，见[发版](releasing.md#更新日志)。模板的更新日志记录的是模板自己的版本，不是产品的。

这两个文件属于[产品自有文件](template-sync.md#框架区与产品区)，之后同步模板时不会被模板覆盖。

初始化后在产品区开发：产品模块、页面、设置、命令和文案都在 `src-tauri/src/product/` 与 `src/product/` 中登记，入口是 [product/mod.rs](../src-tauri/src/product/mod.rs) 与 [pages.tsx](../src/product/pages.tsx)，见[产品入口](product.md)。不需要的示例模块在这两个目录内删除。

派生后模板仍会修复缺陷、增加能力。按[跟进模板更新](template-sync.md)用 `pnpm sync-template` 合并，日常开发不改其中列出的框架区文件，以减少同步冲突。
