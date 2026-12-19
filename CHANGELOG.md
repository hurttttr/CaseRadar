# 版本记录

[发布指南](docs/releasing.md) · [全部版本](https://github.com/hurttttr/CaseRadar/releases)

## [v0.3.0](https://github.com/hurttttr/CaseRadar/releases/tag/v0.3.0) · 2026-12-19

- 观察池支持在线添加武器箱、胶囊、礼包、密封终端和枪皮。新增商品默认每日采样，支持手动固定频率或按周自动升降频。原有观察设置保留。
- SteamDT 按到期时间分批采集，每批最多 36 件，独立记录每件商品的报价来源。支持 Steam 求购直查、BUFF / UU / C5 含费成本比较、七折提醒及可选代理。
- 新增每日成交中位价、成交量和折扣趋势。缺失日期断开显示。Steam 成交中位价以美元显示，折扣使用人民币成本和预计净到计算。
- 支持通过 Steam OpenID 关联当前会话并读取公开库存。面板不会自动下单或出售物品。

[安装、升级与限制](docs/releases/v0.3.0.md)

## [v0.2.0](https://github.com/hurttttr/CaseRadar/releases/tag/v0.2.0) · 2026-12-18

- 首次访问即可创建管理员、配置 SteamDT 采集并按需添加通知渠道。支持中途继续，已有管理员的实例升级后跳过引导。
- 「更多」新增采集和通知渠道设置，保存后无需重启。网页凭据随 SQLite 数据库和备份保存。
- 可信内网可选 HTTP 登录，修复普通 HTTP 页面记账和复制商品名的兼容问题。
- Compose 默认使用 `latest`。离线安装或固定版本时，请用 `MONITOR_IMAGE` 指定版本标签。

[安装、升级与限制](docs/releases/v0.2.0.md)

## [v0.1.0](https://github.com/hurttttr/CaseRadar/releases/tag/v0.1.0) · 2026-12-18

首个公开版本，支持 Linux amd64 和 Docker Compose 部署。

- 支持 CSV 预览、去重导入、历史回放，以及可选的 SteamDT 采样和行情验证。
- 提供折扣趋势、平台对比、达标日历、七折观察、库存与实际到账复盘。
- 提供站内提醒和可选外部通知，数据保存在本地 SQLite。
- 镜像发布从 main 推送切换到 GitHub Release，附带离线镜像、版本固定的 Compose 文件和 SHA-256 校验清单。

[安装、迁移与已知限制](docs/releases/v0.1.0.md)
