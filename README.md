# Clash Club

<img width="72" height="72" src="./resources/icon.png" alt="Clash Club 应用图标">

基于 [Concord](https://github.com/concord-net/concord)（Rust 代理内核）的桌面客户端，由 [Clash Party](https://github.com/mihomo-party-org/clash-party) 重写而来。

![Clash Club 界面展示](./images/preview.jpg)

## 特性概览

- **纯 Rust 架构与内置 Concord 内核**：窗口、托盘、订阅管理、配置编译与内核控制均由原生 Rust 程序完成；仅内置 **Concord** 内核，通过 Concord 官方嵌入模式（HMAC-SHA256 会话认证 + JSON-RPC 2.0）与本地控制接口通信，无需 Node.js 或网页管理面板。
- **低内存占用与完整特性**：兼容 Clash 配置与 `smart` 分组，支持系统代理、内置虚拟网卡（macOS `.pkg` 安装后自动授予 `setuid` 权限，日常开关无需重复授权）、DNS 与嗅探覆写。
- **订阅与聚合**：支持 HTTP(S) 订阅、本地 YAML、age 加密订阅、规则/节点可视化编辑、JavaScript `main(config)` 覆写（QuickJS），以及多来源订阅聚合、筛选、改名与定时刷新。
- **主题与仪表盘**：内置「日落橘猫」等原生主题与主题商店，支持实时流量曲线、连接管理、服务状态与出口检测，并支持导入自定义 QuickJS 整窗主题插件。

## 快速开始（开发与构建）

本仓库默认入口为原生 Rust 桌面版（[native/README.md](./native/README.md)）：

```sh
# 1. 准备 Concord 内核与地理数据资源
nub run prepare:native

# 2. 启动开发环境
nub run dev

# 3. 运行原生测试套件
nub run test:native

# 4. 编译并打包 Release 安装包
nub run build
```

首次运行请先在「订阅管理」中添加订阅或导入备份，核对端口与规则后再启动内核。原生版数据目录独立（macOS 默认位于 `~/Library/Application Support/clash-club`），Bundle ID 为 `org.clash.club`。

## 文档与迁移

- 详细功能、macOS PKG 权限与数据目录说明见 [native/README.md](./native/README.md)。
- 主题插件开发见 [native/themes/README.md](./native/themes/README.md)。

## 致谢

- 代理内核：[concord-net/concord](https://github.com/concord-net/concord)
- 上游项目：[mihomo-party-org/clash-party](https://github.com/mihomo-party-org/clash-party)
