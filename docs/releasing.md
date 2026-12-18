# 版本发布流程

推送分支、单独推送标签、保存草稿和编辑说明均不会发布镜像。**发布 GitHub Release** 后，[工作流](../.github/workflows/docker.yml) 使用该版本对应的提交构建。仓库需配置具备目标镜像写权限的 Actions Secret `DOCKERHUB_TOKEN`。

## 1. 准备版本

- 正式版使用 `v主版本.次版本.修订号`。不兼容改动升主版本，兼容新功能升次版本，修复升修订号。预发布使用 `-alpha.1`、`-beta.1` 或 `-rc.1` 等后缀。
- 同步修改 `Cargo.toml` 中的版本（去掉 v）、运行 `cargo check` 更新 `Cargo.lock`，并确认 `compose.yaml` 默认使用 `hurttttr/caseradar:latest`。离线安装和候选版通过 `MONITOR_IMAGE` 指定对应版本。
- 更新 [CHANGELOG](../CHANGELOG.md)，复制[发布说明模板](release-template.md)到独立文件，写清用户影响、升级、备份、回滚和未验证范围。参考 [v0.1.0](releases/v0.1.0.md)。
- 执行 `cargo test --locked` 或 `./verify.ps1`，检查 `docker compose config --images`。合并到 main 后确认目标提交，避免重复使用已发布的标签。

## 2. 发布

在 [新建 Release](https://github.com/hurttttr/CaseRadar/releases/new) 页面选择目标提交和新标签，填写标题、说明后发布。候选版勾选 **Set as a pre-release**，新正式版设为 **latest**，补发旧版本时取消 latest。候选版转正式时更新版本文件并使用新的正式标签。

也可以在同步好的 main 上使用 GitHub CLI。以下以未来的 v0.1.1 为例，先准备对应说明文件。

```sh
gh release create v0.1.1 --target "$(git rev-parse HEAD)" --title "CaseRadar v0.1.1" --notes-file docs/releases/v0.1.1.md --latest
```

## 3. 验收

1. 在 [Actions](https://github.com/hurttttr/CaseRadar/actions/workflows/docker.yml) 检查版本校验、Rust 测试、镜像编译及容器健康检查。Release 页面会先出现，附件需等待构建完成。
2. 核对 Docker Hub 版本标签和构建日志中的镜像摘要。仅当该版本为 GitHub 最新正式版时更新 `latest`，此时两个标签的摘要应一致。提交编号只写入镜像元数据。更新安装说明时请同步维护 [Docker Hub 简介](dockerhub.md)和仓库 Overview。
3. 下载同一版本的三个附件，运行 `sha256sum -c SHA256SUMS`。按[离线部署说明](deployment.md#离线安装)检查启动。
4. 临时网络或凭据问题修复后，使用原运行的 **Re-run jobs** 重试。重跑会重新生成同名镜像与附件。源码错误请用新版本修复，保留原发布记录并注明问题。
