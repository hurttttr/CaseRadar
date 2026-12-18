# 部署与恢复

[首次安装](../README.md#快速部署) · [版本列表](https://github.com/hurttttr/CaseRadar/releases) · [发布流程](releasing.md)

## 镜像与附件

当前只发布 Linux amd64。用 `uname -m` 确认架构为 `x86_64`。每个 Release 自带固定版本的 `compose.yaml`，默认以 UID/GID 10001 运行，限制为 1 CPU、128 MiB 内存。

| Docker Hub 标签 | 用途 |
| --- | --- |
| `hurttttr/caseradar:v0.1.0` | 固定正式版，推荐长期部署 |
| `hurttttr/caseradar:latest` | 跟随 GitHub 最新正式版，需主动拉取并重建容器 |
| 如 `v0.2.0-rc.1` | 候选版，只建议在独立目录和测试数据库中试用 |

镜像的 `org.opencontainers.image.revision` 标签记录完整 Git 提交编号。需要精确固定镜像时可使用 Docker Hub 提供的 `hurttttr/caseradar@sha256:…` 摘要。

## 离线安装

从同一 Release 下载 `compose.yaml`、`caseradar-v0.1.0-linux-amd64.tar.gz` 和 `SHA256SUMS`。复制到 NAS 空目录，以 v0.1.0 为例执行以下命令。

```sh
sha256sum -c SHA256SUMS
docker load -i caseradar-v0.1.0-linux-amd64.tar.gz
mkdir data secrets
sudo chown 10001:10001 data
sudo chmod 700 data
docker compose up -d --pull never
docker compose exec monitor /app/case-monitor admin setup
docker compose ps
```

## 配置

| 路径或变量 | 说明 |
| --- | --- |
| `data/` | 挂载到 `/data`，保存 SQLite 数据库和临时文件。首次迁移前预留磁盘空间 |
| `secrets/steamdt_key.txt` | 可选的 SteamDT 密钥，纯文本单行。确保容器用户可读 |
| `secrets/notify.json` | 参考[通知示例](../deploy/notify.example.json)，凭据另存，详见[渠道配置](M4.md) |
| `.env` 中的 `MONITOR_IMAGE` | 覆盖 Compose 默认镜像，例如 `MONITOR_IMAGE=hurttttr/caseradar:v0.1.0` |
| `POLL_MINUTES` / `STEAMDT_MIN_SECONDS` | 默认轮询间隔 15 分钟，两次请求至少间隔 60 秒。按授权额度调整 |

更新配置后执行 `docker compose up -d --force-recreate monitor`。避免多个实例共用采集密钥。远程访问时将 HTTPS 反向代理指向宿主机 `127.0.0.1:18760`，不要直接把容器端口暴露到公网。

## 升级与回滚

1. 阅读目标版本说明，核对迁移要求。在当前目录记录 `docker compose config --images`，如果使用浮动标签，同时记录运行镜像 ID。保留旧镜像和密钥。
2. 先停服务，再备份整个数据目录及配置。备份包含私人数据，请另存到安全位置。

```sh
docker compose stop monitor
backup="backup-$(date +%Y%m%d-%H%M%S)"
mkdir -m 700 "$backup"
sudo cp -a data "$backup/"
cp compose.yaml "$backup/"
if [ -f .env ]; then cp .env "$backup/"; fi
```

3. 下载目标 Release 的 Compose 文件，对照合并本地改动，检查 `.env` 是否覆盖版本。执行 `docker compose pull monitor` 和 `docker compose up -d monitor`。离线部署改用上面的校验与导入步骤。
4. 通过 `docker compose ps`、`docker compose logs --tail 50 monitor` 检查健康状态，登录核对库存和历史记录。已有数据库无需重新设置管理员。
5. 若需回滚，先停止服务，另存升级后的数据目录。恢复备份中的 `data/`、Compose 和原有环境配置，确保权限与旧镜像版本正确，再执行 `docker compose up -d --pull never`。恢复快照会丢失备份后的新增记录，请保留升级后的副本以便核对。
