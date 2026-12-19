# CaseRadar · CS2 饰品行情面板

在自己的 NAS 或 Linux 主机上比较 BUFF、悠悠有品、C5 的含费买价与 Steam 净到手价，跟踪折扣变化，复盘库存和实际到账。支持 CSV 导入，可选接入 SteamDT。默认仅站内提醒，不执行自动交易。

[GitHub 源码](https://github.com/hurttttr/CaseRadar) · [版本说明与离线包](https://github.com/hurttttr/CaseRadar/releases) · [部署与回滚](https://github.com/hurttttr/CaseRadar/blob/main/docs/deployment.md) · [反馈问题](https://github.com/hurttttr/CaseRadar/issues)

![CaseRadar 折扣总览和趋势图（模拟数据）](https://raw.githubusercontent.com/hurttttr/CaseRadar/main/docs/dashboard.png)

## 选择镜像

当前提供 **Linux amd64（x86_64）** 镜像。应用使用 Rust 和 SQLite，前端已内嵌，无需单独部署数据库。

| 标签 | 适用场景 |
| --- | --- |
| `hurttttr/caseradar:latest` | 跟随最新正式版 |
| `hurttttr/caseradar:v0.3.0` | 固定到指定版本，适合长期运行 |
| `vX.Y.Z-rc.N` | 候选版本，发布时可用，建议单独测试 |

```sh
docker pull hurttttr/caseradar:latest
```

## 用 Docker Compose 首次部署

在安装了 Docker Compose v2 的 Linux 主机上执行。最新 Release 附带的 Compose 文件默认使用 `latest`。

```sh
mkdir caseradar && cd caseradar
curl -fLO https://github.com/hurttttr/CaseRadar/releases/latest/download/compose.yaml
mkdir data secrets
sudo chown 10001:10001 data
sudo chmod 700 data
docker compose pull
docker compose up -d
docker compose ps
```

在宿主机打开 **http://localhost:18760**，按引导创建管理员、设置 SteamDT 采集并按需添加通知渠道。首次设置完成前请限制访问。登录后可用[示例 CSV](https://raw.githubusercontent.com/hurttttr/CaseRadar/main/tests/fixtures/sample.csv) 体验导入和历史回放，无需 API 密钥。

## 数据与访问

- **数据** · `./data` 挂载到 `/data`，保存 SQLite 数据库。容器以 `10001:10001` 运行。
- **行情** · 可选密钥文件为 `./secrets/steamdt_key.txt`，默认每 15 分钟采集一次。详见[采样规则](https://github.com/hurttttr/CaseRadar/blob/main/docs/M2.md)。
- **提醒** · 可按需配置 Bark、Telegram、邮件、QQ 或 Webhook。参阅[通知渠道配置](https://github.com/hurttttr/CaseRadar/blob/main/docs/M4.md)。
- **远程访问** · Compose 默认仅绑定宿主机回环地址。可信局域网可按[部署说明](https://github.com/hurttttr/CaseRadar/blob/main/docs/deployment.md)开启内网 HTTP。公网访问请使用 HTTPS 反向代理。网页凭据以明文保存在数据库和备份中。

## 升级与恢复

先阅读[版本说明](https://github.com/hurttttr/CaseRadar/releases)，停机备份整个 `data/` 和原配置。将 `.env` 中的 `MONITOR_IMAGE` 设置为目标镜像，或合并新版 Compose 配置，再执行以下命令。

```sh
docker compose pull monitor
docker compose up -d monitor
docker compose ps
```

如需回滚，请同时恢复原镜像、配置和升级前的数据副本。详见[离线安装与恢复步骤](https://github.com/hurttttr/CaseRadar/blob/main/docs/deployment.md)。
