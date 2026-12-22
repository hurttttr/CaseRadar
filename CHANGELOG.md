# 版本记录

[发布指南](docs/releasing.md) · [全部版本](https://github.com/hurttttr/CaseRadar/releases)

## [v0.6.0](https://github.com/hurttttr/CaseRadar/releases/tag/v0.6.0) · 2026-12-22

- **新增挂刀网（`hangknife.com`）辅助数据源**：新增 `src/hangknife.rs` 对接公开接口 `POST https://www.hangknife.com/api/steam/queryItemList/v2`（零配置、无需密钥、人民币计价），启动即同步一次、每 10 分钟分批刷新全部启用商品（实测 60/60 全覆盖），并支持环境变量 `HANGKNIFE_ENABLED=0` 关闭及 `POST /api/sources/hangknife/sync` 手动一键同步。
- **补齐大批量缺失 Steam 求购与过期数据**：展示层按优先级自动回退（Steam 直连实时 → 挂刀网 `steamBuyerPrice` → Steam 直连 1 小时缓存 → SteamDT 原始求购 → 数据库最近有效 `lastValid` 只读参考），国内平台缺失或过期时同步用挂刀网补齐，均明确标注来源与真实更新时间且不触发误报；「行情源管理」与「48h 行情验证」同步展示 SteamDT + Steam 直连实盘双侧覆盖与挂刀网辅助源状态。
- **核价改为自动请求一次**：新增 `POST /api/items/{id}/check` 并发请求一次 Steam 直连订单簿与挂刀网单品接口（15 秒单品防抖冷却、缺汇率时自动拉取），打开商品「核价」弹窗即自动发起并展示三源对照结果；「原始观察」与「48h 行情验证」主入口改为「自动核价 / 一键自动核价」，保留「手工录入」作为兜底。
- **修复核价链接不直达商品**：将写死的挂刀网首页链接 `https://www.hangknife.com/#/` 全部替换为直达商品页 `https://www.hangknife.com/#/ItemPage?marketHashName=<name>`；始终挂载 `STEAM` 市场直达链接，并在 SteamDT 缺平台 ID 时从挂刀网补齐 `BUFF`、`UU`、`C5` 商品直达链接。

[安装、升级与限制](docs/releases/v0.6.0.md)

## [v0.5.1](https://github.com/hurttttr/CaseRadar/releases/tag/v0.5.1) · 2026-12-22

- 修复 `live::tests::strict_crossings_links_and_trend` 单测夹具中边界值 `70/100` 计入 `<= target` 导致的断言偏差（改用 `71` 作为未达标起点）；功能与 `v0.5.0` 一致（`v0.5.0` 因该测试未通过未发布镜像）。

[安装、升级与限制](docs/releases/v0.5.1.md)

## [v0.5.0](https://github.com/hurttttr/CaseRadar/releases/tag/v0.5.0) · 2026-12-22

- **监控扩容与深度留存**：启动自动以 `auto` 模式（每日低频打底、按周晋升高频）补齐 24 件高流动候选（2 密封终端、2 纪念包、3 武器箱、9 胶囊、8 枪皮）；新增 `market_depth` 表持久化 SteamDT `sellCount` / `bidCount`；新增 `POST /api/watchlist/bulk` 批量导入接口；归档自动精简 3 天前的旧 `poll_runs.samples` JSON，抑制库体积增长。
- **7 天保守预测售价**：基于近 30 天 `market_samples` 按小时中位数去噪计算 Steam 净得 `P10/P25/P50/P75` 与 IQR 波动率，以保守净得 `min(P25, P50)` 推算 7 日预测折，有效过滤瞬时求购毛刺。
- **目标额度与流动性筛选**：新增可配置策略（`GET/PUT /api/strategy`，默认目标钱包 ¥100、最低单价 ¥2.00、凑额上限 60 件、最低在售 50 件、最低 24h 成交 300 件），行情列表与核价弹窗同步展示预测折、凑额件数、平台在售量及过滤原因。
- **提醒降噪与已读管理**：修复 `steam-direct` 与 `notify::valid()` 硬编码 `< 7 折`，改为读取单品 `target`；新增 6 小时冷却（显著降折 ≥0.15 折才提前重报）、连续 2 次确认防毛刺、5 分钟合并窗口及 `POST /api/alerts/read` 已读/全部已读；顶部提醒栏默认仅显示未读有效提醒。
- **汇率兜底增强**：`exchange()` 在 Coinbase 与 Frankfurter 不可达时增加新浪财经直连兜底，并允许 1 天内的日期时区顺延。

[安装、升级与限制](docs/releases/v0.5.0.md)

## [v0.4.1](https://github.com/hurttttr/CaseRadar/releases/tag/v0.4.1) · 2026-12-19

- **Steam 无 SNI 直连加速与 DoH 故障转移**：内置 `rustls` 无 SNI 握手（`enable_sni = false`，环境变量 `STEAM_NO_SNI`，默认开启），保留 Mozilla WebPKI CA 链与 `steamcommunity.com` 证书 SAN 严格校验，无需安装根证书；默认节点池首位加入 `23.15.140.216`，支持通过 `doh.pub` 动态刷新节点并在 TLS 握手被 RST / 连接失败时自动故障转移。
- **连接与加速设置增强**：「行情源管理 → 连接与加速」新增「省略 TLS SNI」勾选框；开启无 SNI 时自动跳过 ClientHello 分片，关闭时保留分片作为备用。
- **总览页与趋势卡片布局修复**：修复「折扣趋势」物品下拉框 `#pick` 失去边框的问题，将物品、显示粒度与时间范围统一收入 `.trend-controls` 工具栏；去除重复商品名，移动采集说明至标题右侧；将 `┄` 替换为 CSS 绿色虚线 `.legend-dash`，优化选中点读数条 `.readout`、「今天待处理」卡片底部对齐及「当前机会」说明区间距。

[安装、升级与限制](docs/releases/v0.4.1.md)

## [v0.4.0](https://github.com/hurttttr/CaseRadar/releases/tag/v0.4.0) · 2026-12-19

- **行情源与弹窗系统全面重构**：升级为固定顶栏 / 独立滚动体 / 底部操作栏弹窗，支持三档尺寸、遮罩关闭、返回导航及自定义确认弹窗（替换原生 `confirm` / `prompt`）；「行情源」重写为 5 标签页（概览、原始观察、采集记录、站内提醒、连接与加速），观察池商品与原始采样默认折叠、支持检索。
- **机会列表视觉优化**：「当前机会」高亮 `最低` 平台卡片与徽章，折扣与过期状态徽章化；按武器箱、胶囊、礼包、密封终端、枪皮提供浅/深色双主题分类配色（同步应用至观察池）。
- **Steam Watt 模式加速**：内置仅限 `steamcommunity.com:443` 的回环隧道与 Akamai 节点池，支持 TLS `ClientHello` 记录分片（无需根证书、保留端到端 TLS 校验）、节点并发测速及 `priceoverview` 国区人民币参考价诊断。同时支持日元（JPY）求购汇率换算与历史记录。
- **QQ 官方机器人 Webhook 渠道**：开放网页端添加 `qq_official` 渠道（基于 `ring` Ed25519 实现 `op: 13` 回调验证与事件验签），支持自动捕获并一键绑定 `openid`、内嵌教程与官方文档链接；新增通知渠道即时「测试」按钮（支持测试已保存渠道与未保存草稿）。
- **30 天免登录持久化会话**：管理员会话以 SHA-256 哈希持久化保存至 SQLite `sessions` 表，支持勾选保持登录 30 天，重启容器后无需重新登录。
- **移除 CSV 功能**：下线 CSV 导入/导出接口、CLI 命令及界面入口（保留底层 `quotes` 表结构兼容已有数据库）。

[安装、升级与限制](docs/releases/v0.4.0.md)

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
