# 上游同步与 Windows 发布

`.github/workflows/daily-windows-release.yml` 每天 UTC 02:00（北京时间 10:00）运行，也可以手动触发。

## 运行模式

- `normal`：把 `crosswk/SayIt` 的 `main` 合并进本仓库，检查基线之后的新稳定版并发布。日常定时任务使用这个模式。
- `dry-run`：完成同步、选版、测试和 Windows 构建，但不创建标签、Release 或更新清单。填写 `version` 可以预演指定上游版本；不填时优先预演待发布版本，否则预演当前最新稳定版。
- `rebuild`：必须填写上游 `version`，例如 `0.2.8`。它把下一个 `v0.2.8-windows.N` 标签指向当前 `main` 并重新发布。相同版本号不会触发已安装客户端升级。

合并冲突或版本不一致会阻止本次发布。同步冲突会创建或更新一个 Issue，`main` 不会被重置或强推。

## 发布与更新

- 自动发布只处理 `crosswk/SayIt` 的正式 Release，跳过草稿和预发布。`.github/fork-release.json` 是首次启用时的基线，早于或等于该基线的版本不会补发。
- 自有标签格式为 `v<版本>-windows.<序号>`，安装包和 `update.json` 都来自该标签指向的提交，不复制上游产物。
- Release 标题和正文在发布时从上游同名版本原样读取；公开前会再次核对草稿里只有 Windows 安装包和 `update.json`。
- `release-channel` 分支只保存一个 `update.json`。Windows 构建固定从这里检查更新，不跟随服务器设置，也不会回落到上游官网。
- 清单损坏、缺失或下载哈希不匹配时不会安装。首个 fork 安装包必须手动安装一次，之后才能使用自有应用内更新。

仓库需要启用 Actions，并允许工作流使用写入权限。工作流只需要仓库自带的 `GITHUB_TOKEN`，不需要额外的发布密钥。
