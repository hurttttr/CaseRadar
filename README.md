<div align="center">

# CaseRadar

**CS2 武器箱与贴纸胶囊的自托管行情面板**

比较含费买价与 Steam 净到手价，跟踪折扣变化，复盘每一批库存。

[![Release](https://img.shields.io/github/v/release/hurttttr/CaseRadar?color=1858ce&label=Release)](https://github.com/hurttttr/CaseRadar/releases/latest)
[![Build](https://github.com/hurttttr/CaseRadar/actions/workflows/docker.yml/badge.svg?event=release)](https://github.com/hurttttr/CaseRadar/actions/workflows/docker.yml)
[![Docker Hub](https://img.shields.io/docker/pulls/hurttttr/caseradar?logo=docker&label=Docker%20Hub)](https://hub.docker.com/r/hurttttr/caseradar)
![Platform](https://img.shields.io/badge/Linux-amd64-344765)

[快速部署](#快速部署) · [升级与恢复](docs/deployment.md) · [版本记录](CHANGELOG.md) · [发布指南](docs/releasing.md)

</div>

![折扣总览、趋势图与当前机会列表，使用模拟数据](docs/dashboard.png)

<sub>演示数据 · 面板只提供观察、提醒与记账功能，所有交易均需自行确认。</sub>

## 从报价到复盘

| 场景 | 可以做什么 |
| --- | --- |
| 核价 | 导入 CSV 或配置 SteamDT，比较 BUFF、悠悠有品的含费价和 Steam 净到手价 |
| 观察 | 查看 7 至 365 天趋势、平台占比和达标日历，追踪七折信号的后续表现 |
| 记账 | 按批次管理库存，记录到账金额，区分模拟折扣和实际结算 |
| 提醒 | 默认站内提醒，按需接入 Bark、Telegram、邮件、QQ 或 Webhook |

**折扣怎么算？** 样例中，含费买价为 1.08 元，Steam 净到手价为 1.60 元，折扣为 `1.08 ÷ 1.60 × 10 = 6.75 折`。如果净到手价下降 5%，折扣变成 7.11 折。缺少有效报价或净额时请先核价，历史模拟不代表实际成交。

## 快速部署

适用于安装了 Docker Engine 和 Compose v2 的 Linux x86_64 主机。在新目录中执行，首次启动无需 API 密钥。Compose 默认使用 `hurttttr/caseradar:latest`。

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

在宿主机打开 [localhost:18760](http://localhost:18760)，按首次设置引导创建管理员密码、设置 SteamDT 采集、按需添加通知渠道。首次设置前请限制访问，首位成功提交密码的访问者会成为管理员。使用旧版镜像时，如页面提示需要控制台初始化，请执行 `docker compose exec monitor /app/case-monitor admin setup`。

没有 SteamDT 密钥时，选择「暂不接入，先用 CSV」。可下载 [示例 CSV](tests/fixtures/sample.csv)，在「总览 → 导入 CSV」中预览后确认。样例使用固定日期，过期报价只适合历史回放。

> [!IMPORTANT]
> 服务默认只监听宿主机回环地址。可信内网可以[开启 HTTP 访问](docs/deployment.md#内网-http-模式)，公网访问请使用 HTTPS 反向代理。升级前先备份 `data/`，保管好 `secrets/`。已有实例请按[升级步骤](docs/deployment.md#升级与回滚)操作。

## 网页设置

登录后打开「更多」。在「采集设置」中录入 SteamDT 密钥、开关自动采集、调整周期和单件手续费。在「管理通知渠道」中添加 Bark、Webhook、Telegram、邮件或 OneBot，再到「通知与渠道」测试收件并订阅。网页设置保存后生效，无需重启。网页凭据会以明文写入数据库和备份，请限制访问权限。

## 部署与使用

- [镜像选择、离线安装、配置和回滚](docs/deployment.md) · [Docker Hub](https://hub.docker.com/r/hurttttr/caseradar/tags)
- [行情字段](docs/M0.md) · [账户与恢复](docs/M1.md) · [SteamDT 采样规则](docs/M2.md)
- [七折复盘与模拟](docs/M3.md) · [通知渠道配置](docs/M4.md) · [图表与性能记录](docs/M5.md)

M0 至 M5 为阶段性记录，其中的镜像名和离线包对应当时的本地构建。当前安装文件见 [Releases](https://github.com/hurttttr/CaseRadar/releases)。

## 本地开发

Rust 单进程内嵌静态资源，使用 SQLite 持久化。安装 Rust stable 和 C 编译工具链后执行以下命令，默认数据库为当前目录的 `monitor.sqlite3`，监听 `127.0.0.1:8080`。

```sh
cargo test --locked
cargo build --release --locked
./target/release/case-monitor serve
```

<details>
<summary>验证 CSV 导入、去重与历史回放</summary>

PowerShell 7.4+ 配合 Docker Desktop Linux 容器可运行 `./verify.ps1`。手动验证时，将下面的批次编号替换为预览返回的 SHA-256。

```sh
cargo run --locked -- preview demo.sqlite3 tests/fixtures/sample.csv
cargo run --locked -- confirm demo.sqlite3 tests/fixtures/sample.csv 批次编号
cargo run --locked -- list demo.sqlite3 2026-12-18T14:35:00+08:00
```

</details>

镜像仅在发布 GitHub Release 时构建。维护者请参阅[版本发布流程](docs/releasing.md)和[开发规格](CaseMonitor-NAS.md)。
