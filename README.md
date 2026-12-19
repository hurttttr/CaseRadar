<div align="center">

# CaseRadar

**CS2 武器箱、胶囊、礼包、密封终端与枪皮的自托管行情面板**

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
| 核价 | 配置 SteamDT 与 Steam 直连加速，比较 BUFF、悠悠有品、C5 的含费价和 Steam 净到手价 |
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

没有 SteamDT 密钥时，可在首次设置中选择「暂不接入，稍后设置」，并在「行情源 → 连接与加速」中配置内置 DoH DNS 直连 Steam。

> [!IMPORTANT]
> 服务默认只监听宿主机回环地址。可信内网可以[开启 HTTP 访问](docs/deployment.md#内网-http-模式)，公网访问请使用 HTTPS 反向代理。升级前先备份 `data/`，保管好 `secrets/`。已有实例请按[升级步骤](docs/deployment.md#升级与回滚)操作。

## 网页设置

登录后打开「更多」。在「采集设置」中录入 SteamDT 密钥、开关自动采集、调整周期和单件手续费。在「管理通知渠道」中添加 **QQ 官方机器人（Webhook）**、Bark、Webhook、Telegram、邮件或 OneBot，再到「通知与渠道」测试收件并订阅。网页设置保存后生效，无需重启。网页凭据会以明文写入数据库和备份，请限制访问权限。

### QQ 官方机器人 Webhook 配置

1. 登录 [QQ 开放平台](https://q.qq.com/) 创建机器人，在「开发设置」获取 `AppID` 与 `AppSecret`，并将服务器出口 IP 加入白名单。
2. 在面板「更多 → 管理通知渠道 → 添加渠道」选择 **QQ 官方机器人（Webhook）**，填写 `AppID` 与 `AppSecret`（`openid` 可先留空）并保存。
3. 通过公网 HTTPS 反向代理暴露回调地址 `https://你的域名/api/webhooks/qq/{渠道编号}`（QQ 官方仅支持 `80` / `443` / `8080` / `8443` 端口），填入开放平台「回调配置」。保存时服务会自动完成 `op: 13` Ed25519 验证。
4. 订阅 `C2C_MESSAGE_CREATE`（单聊）或 `GROUP_AT_MESSAGE_CREATE`（群 @）事件，给机器人发一条消息。
5. 回到面板点击「刷新捕获」→ 对相应 `openid` 点「一键绑定」，再到「通知与渠道」发送测试并确认收件。

参考文档：[机器人开发文档](https://bot.q.qq.com/wiki/) · [AccessToken 获取](https://bot.q.qq.com/wiki/develop/api-v2/dev-prepare/access-token.html) · [Webhook 回调与验签](https://bot.q.qq.com/wiki/develop/api-v2/dev-prepare/interface-framework/event-emit.html) · [消息发送 API](https://bot.q.qq.com/wiki/develop/api-v2/server-inter/message/send-receive/send.html)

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

## Steam 求购、库存和上架

默认观察 26 款武器箱和 10 款胶囊。升级前请备份数据库。首次启动会迁移商品表并检查外键，保留商品 ID、历史、暂停设置和账本。

在「更多 → 观察池 → 添加商品」输入完整的 Steam 英文市场名称，枪皮需包含磨损。新增默认每日采样。可在商品设置里改为高频采集、按周自动调整或仅本地，也可暂停。仅本地商品不参与网络采集，历史仍保留。CSV 导入支持 case、capsule、package、terminal 和 skin，单独导入的新商品默认仅本地。

- 按周自动调整仅对主动选择该选项的商品生效。每周按北京时间复核前一完整周。至少 5 天同时有成交量和有效双边折扣，且成交量中位数达到 750 件时升频。连续两个完整周各有至少 5 天成交量且中位数都低于 300 件才降频。自动升频按成交量排序，已启用的高频商品达到 50 件后不再自动增加，手动固定不受限制。
- SteamDT 按到期时间分批，每批最多 36 件，批次之间遵守最短请求间隔和限流退避。手动采集执行一批。每件商品独立关联最近成功批次，按原始报价时间核验时效。每日采样商品不触发实时折扣提醒。

- Steam 求购对高频商品约每 5 分钟轮询一次，每日商品按北京时间日期采样，关闭页面后仍会运行。遇到限流暂停 5 分钟。此功能独立于 SteamDT 采集开关。总览和行情页每 15 秒更新一次，编辑表单时暂停刷新。
- [Steam 社区订单簿](https://github-wiki-see.page/m/Revadike/InternalSteamWebAPI/wiki/Get-Market-Order-Book) 优先请求人民币，按实际返回的币种处理。美元和日元报价按 [Coinbase 汇率](https://api.coinbase.com/v2/exchange-rates?currency=USD) 换算，无法获取时尝试 [Frankfurter 日参考价](https://frankfurter.dev/)，并显示参考日期。日元换算使用同一来源的美元兑人民币与美元兑日元汇率，缺失时不计算日元折扣。汇率和 Steam 求购缓存超过 15 分钟后停止使用。Steam 钱包实际兑换可能有差异。
- 买入价来自 SteamDT 的 BUFF、UU 和 C5 在售报价。「更多 → 采集设置」可修改单件附加费用。普通买入默认 0 分，未计充值、提现或额外支付费用。依据包括 [UU 收费标准](https://h5.youpin898.com/pc/chargeStandard.html)、[C5 卖家收费规则](https://www.c5game.com/wiki/541578202.html) 和 [BUFF 第三方费率整理](https://steamdb.com/zh-CN/markets/buff163)。平台规则和支付方式可能改变实际费用。
- 按 [Steam 市场 FAQ](https://help.steampowered.com/en/faqs/view/61f0-72b7-9a18-c70b) 的费率，从人民币买方出价反推卖家净到。以分为单位，Steam 5% 和 CS2 10% 分别向下取整，每项至少 1 分，取含费后不超过出价的最高净额。折扣等于含费买价除以净额再乘 10。
- 报价超过 30 分钟或买卖两侧时间差超过 15 分钟时不计算对应折扣。自动估算记录与手动核价分开存储。SteamDT 原始采样统计仍会显示上游未提供的求购。
- 在「库存」点「登录 Steam」，在 Steam 官网确认后回到面板。[Steam OpenID](https://partner.steamgames.com/doc/features/auth) 仅用于验证 Steam ID。面板不收集 Steam 密码、令牌或登录 Cookie。关联随面板会话结束而失效，也可主动解除。浏览器和容器都需要能访问 Steam 社区。
- 同步只读取公开的 CS2 库存，最多 10000 件。可在 [Steam 隐私设置](https://steamcommunity.com/my/edit/settings) 检查可见性。库存不会自动写进账本。点「去上架」跳到 Steam 批量出售页，非同质物品打开 Steam 库存定位到可售物品。请核对当前 Steam 账户、价格、数量和限制，最终在 Steam 确认。
- 「分析」默认显示手动账本的花费、到账、待到账和未售数量。展开下方明细可查看历史趋势和七折记录。

### 历史、提醒与流动性

- 趋势图可切换分时折扣、每日成交中位价（美元）、每日成交量和每日折扣。日线按北京时间分日，记录首次完整的 Steam 24 小时成交快照。成交量不累加，零成交与缺失分开显示。每日折扣取当天最后一次有效自动折扣，缺失日期断开。旧数据可复用已有折扣和最近成交量，无法推算过去的成交中位价。

- 在「行情」选择「24h 成交量优先」，按 Steam 近 24 小时实际成交件数排序。约每 6 小时更新一次，悬停可查看采集时间。参见[首轮观察清单与购买链接](docs/steam-volume-2026-12-19.md)。
- Steam 直查或 SteamDT 采集成功后，服务端记录汇率、原币求购、人民币求购、预计净到、各平台同步含费成本和最优折扣。记录保留约 366 天。趋势图按所选区间显示最多 720 个时间点，长区间取每段最后一次有效报价。有自动折扣记录时优先展示自动历史，否则使用原来的核价历史。没有有效报价时不补造折扣。
- 每件商品首次出现含费成本严格低于预计净到的 70% 时产生站内提醒，比较使用整数分。持续低于阈值时合并重复提醒。回到 7 折或以上后再次跌破，或有效报价中断至少 30 分钟后重新达标，会再次提醒。行情筛选的自定义目标不改变这条规则。
- 总览顶部展示最近的七折提醒，点击平台链接可前往对应商品核价。没有配置外部渠道时，关闭页面后提醒仍会保留在站内。不会自动下单。

### 容器网络

默认启用 **Watt 模式内置加速**（在容器内启动仅限 `steamcommunity.com:443` 的回环代理隧道，直连 Akamai 节点并将 TLS `ClientHello` 在 SNI 处分片发送以规避干扰；**无需安装根证书**，完整保留端到端 TLS 校验）。可在网页「行情源 → 连接与加速」切换模式、自定义节点 IP 池、开关 TLS 分片并一键测速查看各节点延迟与返回币种。若仍需使用外部代理（如桌面版 Watt Toolkit、Clash 或国区出口代理），在 `.env` 设置 `STEAM_PROXY`（如 `http://host.docker.internal:7890` 或 `socks5h://192.168.1.10:1080`）。登录支持勾选「保持登录 30 天（免登录）」，会话经 SHA-256 哈希后持久化保存在 SQLite，重启容器后无需重新登录。

若本地 DNS 解析异常，可选用 [Cloudflare 免费公共 DNS](https://developers.cloudflare.com/1.1.1.1/ip-addresses/)。在原有 Compose 文件列表末尾追加 `-f compose.dns.yaml`，例如 `docker compose -f compose.yaml -f compose.dns.yaml up -d`。此选项影响整个容器的域名解析，可能影响内网域名。它不能保证降低延迟，也无法代替网络代理。移除该覆盖文件后重新创建容器可恢复默认解析。

以上功能需要包含本次改动的镜像。使用源码时可先运行 `docker build -t case-monitor:history-local .`，在 `.env` 设置 `MONITOR_IMAGE=case-monitor:history-local`，再沿用现有 Compose 文件组合执行 `up -d`。
