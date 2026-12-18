# CaseRadar · 箱子与胶囊

按 [开发规格 v1.5](CaseMonitor-NAS.md) 分段实现。M5 已交付响应式面板和六类图表，完成本机短时压测。目标 NAS 与真实手机验收待完成。提供 Rust 单进程本地面板，SQLite 持久化，静态资源内嵌。支持 CSV，真实净额仍待验证。默认仅站内提醒，未启用真实外部投递，不执行交易。授权数据实测记录见 [M0 对照表](docs/M0.md)。

- [M5 仪表盘与性能记录](docs/M5.md)
- [M4 渠道配置、分析与归档](docs/M4.md)
- [M3 复盘、模拟口径与历史验证](docs/M3.md)
- [M2 部署、观察规则与验收](docs/M2.md)
- [M1 部署、验证与恢复](docs/M1.md)
- [Docker Compose](compose.yaml) · [Docker Hub 镜像](https://hub.docker.com/r/hurttttr/caseradar)
- [原始验算 CSV](tests/fixtures/sample.csv) · [生成近期演示 CSV](tests/demo.ps1)

## Docker Hub

推送到 `main` 或在 [GitHub Actions](https://github.com/hurttttr/CaseRadar/actions/workflows/docker.yml) 手动运行工作流时，会构建 Linux amd64 镜像，发布 `latest` 和完整 Git 提交 SHA 两个标签。维护者需将 Docker Hub 写入令牌保存到仓库的 Actions Secret `DOCKERHUB_TOKEN`。

在 Compose 目录的 `.env` 中设置 `MONITOR_IMAGE=hurttttr/caseradar:latest` 后执行 `docker compose pull monitor`。如需固定版本，将 `latest` 替换为对应的提交 SHA。首次部署请按 [M1 部署说明](docs/M1.md) 准备数据目录并初始化管理员，使用线上镜像时跳过离线导入。

## 开发与测试

PowerShell 7.4+ 和 Docker Desktop Linux 容器可运行 `./verify.ps1`。脚本复制源码到临时容器，使用 caseradar-cargo-registry 依赖缓存，执行 Rust 测试、构建和 CLI 导入回放。无需共享项目目录。也可在装有 Rust stable 与 C 工具链的开发机运行以下命令。

```sh
cargo test --locked
cargo build --release --locked
./target/release/case-monitor admin setup
./target/release/case-monitor serve
```

默认监听 127.0.0.1:8080，数据库为当前目录的 monitor.sqlite3。访问 http://localhost:8080 。通过 DB_PATH 可指定其他位置。命令行导入、预览和回放仍兼容 M0。

```sh
cargo run --locked -- preview monitor.sqlite3 tests/fixtures/sample.csv
cargo run --locked -- confirm monitor.sqlite3 tests/fixtures/sample.csv 批次编号
cargo run --locked -- list monitor.sqlite3 2026-12-18T14:35:00+08:00
```

CLI 确认使用预览返回的文件 SHA-256。CLI 回放按 CSV 自带净额、默认七折阈值验算。自定义阈值和补录净额在网页使用。录入时间晚于报价时间的核费记录不会回填历史折线。




