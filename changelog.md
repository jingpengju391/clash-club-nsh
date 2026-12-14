# 3.0.0

## Clash Party NSH

- 桌面端迁移到 NSH 和 Rust，原生包无需 Electron 或 Node.js。
- 双列侧栏集中显示代理模式、当前订阅和实时流量。代理组可以同时展开，支持搜索、定位当前节点、按延迟排序和批量测速。
- 普通 Mihomo 订阅由 Rust 管理。通过「订阅管理 → 新建聚合」组合多个来源，使用 Mihomo Providers 分别筛选和重命名节点。
- 安装包只内置 Mihomo Smart。需要稳定版或 Alpha 时，可在「内核设置」中下载或导入。全新配置默认保留订阅原有的代理组。
- 支持通过表单、粘贴配置或二维码导入 WireGuard 覆写，也可通过 MCP 管理。

## 从 2.x 迁移

1. 在旧版导出配置备份。原生版使用独立数据目录，首次启动时内核保持停止。
2. 在「订阅管理」选择「从旧版导入」或「导入备份」，再到「网络概览」检查配置。
3. 关闭旧版的系统代理和 TUN 并停止旧内核，再启动原生版内核。

原生版不再内置 Sub-Store。导入时会保留已下载的 Mihomo YAML，依赖内置 Sub-Store 相对地址的订阅会转为本地快照。详见[迁移说明](https://github.com/kalicyh/clash-party-nsh/blob/v3.0.0/native/README.md#从旧版迁移)。
