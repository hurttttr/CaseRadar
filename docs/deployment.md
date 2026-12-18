# 部署与恢复

[首次安装](../README.md#快速部署) · [版本列表](https://github.com/hurttttr/CaseRadar/releases) · [发布流程](releasing.md)

## 镜像与附件

当前只发布 Linux amd64。用 `uname -m` 确认架构为 `x86_64`。从 v0.2.0 起，`compose.yaml` 默认拉取 `latest`，默认以 UID/GID 10001 运行，限制为 1 CPU、128 MiB 内存。

| Docker Hub 标签 | 用途 |
| --- | --- |
| `hurttttr/caseradar:v0.2.0` | 固定正式版，推荐长期部署 |
| `hurttttr/caseradar:latest` | 跟随 GitHub 最新正式版，需主动拉取并重建容器 |
| 如 `v0.2.0-rc.1` | 候选版，只建议在独立目录和测试数据库中试用 |

镜像的 `org.opencontainers.image.revision` 标签记录完整 Git 提交编号。需要精确固定镜像时可使用 Docker Hub 提供的 `hurttttr/caseradar@sha256:…` 摘要。

## 离线安装

从同一 Release 下载 `compose.yaml`、`caseradar-v0.2.0-linux-amd64.tar.gz` 和 `SHA256SUMS`。复制到 NAS 空目录，以 v0.2.0 为例执行以下命令。

```sh
sha256sum -c SHA256SUMS
docker load -i caseradar-v0.2.0-linux-amd64.tar.gz
mkdir data secrets
sudo chown 10001:10001 data
sudo chmod 700 data
echo "MONITOR_IMAGE=hurttttr/caseradar:v0.2.0" >> .env
docker compose up -d --pull never
docker compose ps
```

## 配置

| 路径或变量 | 说明 |
| --- | --- |
| `data/` | 挂载到 `/data`，保存 SQLite 数据库和临时文件。首次迁移前预留磁盘空间 |
| `secrets/steamdt_key.txt` | 可选的 SteamDT 密钥，纯文本单行。确保容器用户可读 |
| `secrets/notify.json` | 参考[通知示例](../deploy/notify.example.json)，凭据另存，详见[渠道配置](M4.md) |
| `.env` 中的 `MONITOR_IMAGE` | 覆盖 Compose 默认镜像，例如 `MONITOR_IMAGE=hurttttr/caseradar:v0.2.0` |
| `POLL_MINUTES` / `STEAMDT_MIN_SECONDS` | 默认轮询间隔 15 分钟，两次请求至少间隔 60 秒。按授权额度调整 |

更改部署环境变量或端口后执行 `docker compose up -d --force-recreate monitor`。避免多个实例共用采集密钥。远程访问时将 HTTPS 反向代理指向宿主机 `127.0.0.1:18760`，不要直接把容器端口暴露到公网。

### 网页设置

支持网页引导的版本可直接打开面板。首次设置前仅允许管理员访问，先完成密码设置再开放局域网或反向代理。首位成功提交密码的人将成为管理员。

1. **创建管理员密码**。输入两次相同的密码，至少 12 个字符。保存后自动登录。仍可使用控制台 `admin setup` 提前创建管理员。
2. **设置 SteamDT 行情采集**。填写 API 密钥，选择是否开启自动采集并设置周期。使用文件密钥时留空即可沿用。没有密钥可选「暂不接入，先用 CSV」，此时自动采集关闭。
3. **通知渠道（可选）**。可以添加一个或多个渠道，也可直接跳过。站内提醒默认开启。外部渠道需要在进入面板后测试收件并启用订阅。

引导进度随数据库保存，中途退出后重新登录可继续。已有管理员的旧实例升级时直接进入登录页，不会重置密码或覆盖配置。完成后可在「更多」修改以下设置，保存后无需重启。

- **采集设置** 支持 SteamDT 密钥、自动采集开关、轮询周期、最小请求间隔和 BUFF、悠悠有品单件手续费。关闭自动采集后仍可手动采集。留空密钥会保留原值，选择「恢复文件和环境变量设置」可清除网页覆盖。授权失败后更换密钥，请在「查看行情源」手动重试。修改周期仍会遵守限流等待时间。
- 手续费以分为单位。留空代表未核实，确认无手续费时填 0。请先核对报价币种和买价口径。Steam 净到金额仍在「补录 Steam 净额」核实。
- **管理通知渠道** 支持添加、替换、删除 Bark、Webhook、Telegram、邮件和 OneBot。进入「通知与渠道」发送测试、确认收到并设置订阅。更换目标后需重新验证。文件渠道和 QQ 官方机器人继续使用原配置文件，网页渠道请使用独立编号。

网页密钥和通知凭据不会在网页中回显，但以明文存入 SQLite，快照和备份也含有这些凭据。请保护数据目录和备份。希望将凭据与数据库分开保存时，可继续使用只读密钥文件。

### 内网 HTTP 模式

默认仅映射宿主机回环地址，使用安全 Cookie。需要从可信局域网直接访问时，在 Compose 同目录的 `.env` 中添加以下两行。把示例 IP 换成 NAS 的固定内网地址。

```dotenv
MONITOR_HOST=192.168.1.20
LAN_HTTP=1
```

使用含本功能的镜像和新版 Compose 文件，执行 `docker compose up -d --force-recreate monitor`，然后打开 `http://192.168.1.20:18760`，重新登录。直接运行二进制时设置 `LAN_HTTP=1` 和 `BIND_ADDR=192.168.1.20:8080`，使用对应端口。

HTTP 会明文传输密码、会话和录入的密钥。内网模式只接受来自回环、私有或链路本地地址的直接连接。容器网络或代理可能隐藏真实来源，请在防火墙限制访问网段，勿通过公网代理或端口转发暴露此实例。此模式不会放宽 SteamDT 或外部通知地址的传输要求。

恢复默认时删除这两项并重新创建容器。通过 HTTPS 反向代理提供服务时保持 `LAN_HTTP=0`。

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
5. 若需回滚，先停止服务，另存升级后的数据目录。恢复备份中的 `data/`、Compose 和原有环境配置，确保权限与旧镜像版本正确，在 `.env` 中将 `MONITOR_IMAGE` 指向升级前的具体版本，再执行 `docker compose up -d --pull never`。恢复快照会丢失备份后的新增记录，请保留升级后的副本以便核对。
