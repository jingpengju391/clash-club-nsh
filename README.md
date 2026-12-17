<h3 align="center">
  <img height='48px' src='./images/icon-white.png#gh-dark-mode-only'>
  <img height='48px' src='./images/icon-black.png#gh-light-mode-only'>
</h3>

<h3 align="center">Another <a href="https://github.com/MetaCubeX/mihomo">Mihomo</a> GUI</h3>

### Clash Party NSH · Rust 桌面版

本分支默认使用 [NSH Rust 桌面版](./native/README.md)。首次构建用 `nub run prepare:native` 准备资源，之后用 `nub run dev` 开发、`nub run build` 打包。首次运行请先到「订阅管理」添加订阅或从旧版导入，核对配置后再启动内核。两版数据目录独立。

原生版只内置 Smart。需要稳定版或 Alpha 时，在「内核设置」中下载或导入文件，再点「使用」。双列侧栏可直接切换模式、查看订阅和流量。打开「代理组」，可同时展开多组，右上角可设置排序、筛选和节点详情。[内核切换与代理组操作](./native/README.md#内核与代理组)

普通 Mihomo 订阅由 Rust 管理。需要合并多个来源时，打开「订阅管理 → 新建聚合」，选择已有订阅或添加远程地址，在各来源中设置筛选和改名。[聚合与刷新说明](./native/README.md#订阅与聚合)

原生版从 Git 正式标签和累计提交数生成版本号与 Build。[推送 `vX.Y.Z` 标签](./native/README.md#标签发布)后，CI 会将 Windows x64 安装程序、更新 ZIP 和 SHA-256 校验文件上传到 [Clash Party NSH Releases](https://github.com/kalicyh/clash-party-nsh/releases)。macOS 和 Linux 可在对应平台本地构建。

原 Electron 版保留在本仓库，开发入口为 `nub run dev:electron`。下方的上游发布链接、截图和特性列表对应 Electron 版。原生版的功能范围、验证方法和回退步骤见[迁移说明](./native/README.md)。

<p align="center">
  <a href="https://github.com/mihomo-party-org/clash-party/releases">
    <img src="https://img.shields.io/github/release/mihomo-party-org/clash-party/all.svg">
  </a>
  <a href="https://t.me/mihomo_party_group">
    <img src="https://img.shields.io/badge/Telegram-Group-blue?logo=telegram">
  </a>
</p>
<div align='center'>
<img width='90%' src="./images/preview.jpg">
</div>

### 本项目认证稳定机场推荐：“[狗狗加速](https://party.dginv.click/#/register?code=ARdo0mXx)”

##### [狗狗加速 —— 技术流机场 Doggygo VPN](https://party.dginv.click/#/register?code=ARdo0mXx)

- 高性能海外机场，稳定首选，海外团队，无跑路风险
- Clash Party专属8折优惠码：party，仅有500份
- Party专属链接注册送 3 天，每天 1G 流量 [免费试用](https://party.dginv.click/#/register?code=ARdo0mXx)
- 优惠套餐每月仅需 15.8 元，160G 流量，年付 8 折
- 全球首家支持Hysteria1/2 协议，集群负载均衡设计，高速专线，基于最新UDP quic技术，极低延迟，无视晚高峰，4K 秒开，配合Clash Party食用更省心！
- 解锁流媒体及 ChatGPT
- 官网：[https://狗狗加速.com](https://party.dginv.click/#/register?code=ARdo0mXx)

### 特性

- [x] 一键 Smart Core 规则覆写，基于 AI 模型自动选择最优节点 详细介绍请看 [这里](https://clashparty.org/docs/guide/smart-core)
- [x] 开箱即用，无需服务模式的 Tun
- [x] 多种配色主题可选，UI 焕然一新
- [x] 支持大部分 Mihomo(Clash Meta) 常用配置修改
- [x] 内置 Smart内核 与 Mihomo(Clash Meta) 内核
- [x] 通过 WebDAV 一键备份和恢复配置
- [x] 强大的覆写功能，任意修订配置文件
- [x] 深度集成 Sub-Store，轻松管理订阅

### 安装/使用指南见 [官方文档](https://clashparty.org)
