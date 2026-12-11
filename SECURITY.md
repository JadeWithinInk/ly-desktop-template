# 安全策略

## 报告漏洞

请使用 GitHub 的私密漏洞报告（private vulnerability reporting）：打开仓库的 **Security** 页，点击 **Report a vulnerability** 提交。请不要在 issue、PR 或讨论区公开漏洞细节。

报告中请尽量包含：

- 受影响的版本或提交；
- 复现步骤或最小示例；
- 可能的影响范围；
- 你已知的缓解办法。

我们会在收到报告后确认并跟进，修复发布前请不要公开披露。

## 支持范围

安全修复只针对 `main` 的最新状态和最新发布的版本。派生产品需通过[跟进模板更新](docs/template-sync.md)获取模板中的修复。

## 依赖漏洞

第三方依赖的已知公告由 Renovate 与 CI 中的依赖审计持续跟踪，见[依赖与版本](docs/dependencies.md#安全审计)。若发现审计未覆盖的依赖问题，同样按上述方式报告。
