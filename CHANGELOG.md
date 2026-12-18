# 版本记录

[发布指南](docs/releasing.md) · [全部版本](https://github.com/hurttttr/CaseRadar/releases)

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
