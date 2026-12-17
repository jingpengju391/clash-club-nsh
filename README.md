# Clash Club

<img width="72" height="72" src="./resources/icon.png" alt="Clash Club 应用图标">

基于 [Mihomo](https://github.com/MetaCubeX/mihomo) 的 Rust 桌面客户端。

本分支默认使用 [NSH Rust 桌面版](./native/README.md)。首次构建用 `nub run prepare:native` 准备资源，之后用 `nub run dev` 开发、`nub run build` 打包。首次运行请先到「订阅管理」添加订阅或从旧版导入，核对配置后再启动内核。两版数据目录独立。

原生版只内置 Smart。需要稳定版或 Alpha 时，在「内核设置」中下载或导入文件，再点「使用」。双列侧栏可直接切换模式、查看订阅和流量。打开「代理组」，可同时展开多组，右上角可设置排序、筛选和节点详情。[内核切换与代理组操作](./native/README.md#内核与代理组)

普通 Mihomo 订阅由 Rust 管理。需要合并多个来源时，打开「订阅管理 → 新建聚合」，选择已有订阅或添加远程地址，在各来源中设置筛选和改名。[聚合与刷新说明](./native/README.md#订阅与聚合)

原生版从 Git 正式标签和累计提交数生成版本号与 Build。[推送 `vX.Y.Z` 标签](./native/README.md#标签发布)后，CI 会将 Windows x64 安装程序、更新 ZIP 和 SHA-256 校验文件上传到 [Clash Club Releases](https://github.com/kalicyh/clash-party-nsh/releases)。macOS 和 Linux 可在对应平台本地构建。

原 Electron 版的开发入口为 `nub run dev:electron`。迁移步骤见[从 Clash Party NSH 迁移](./native/README.md#从-clash-party-nsh-迁移)和[从旧版 Electron 迁移](./native/README.md#从旧版-electron-迁移)。

上游项目为 [Clash Party](https://github.com/mihomo-party-org/clash-party)。
