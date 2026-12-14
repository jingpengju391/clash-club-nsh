# 3.1.0

[下载 Windows x64 安装程序](https://github.com/kalicyh/clash-party-nsh/releases/download/v3.1.0/clash-party-native-3.1.0-windows-x86_64-setup.exe)

## 更新内容

- 重新设计 NSH 桌面界面。侧栏按用途分组，底部显示实时速率和内核运行状态。网络概览、代理组、订阅管理和连接列表支持浅色与深色外观。
- 按 `Ctrl+K` 打开命令面板，搜索页面或执行当前可用的操作。按 `Ctrl+F` 筛选当前页面，在代理组页可以跨组查找节点。
- 删除订阅或覆写后，可在下次修改配置或退出前点击「撤销」或按 `Ctrl+Z` 恢复。清空日志后也可在离开日志页或隐藏窗口前撤销。
- 修复 Windows 下部分含 `GEOIP` 规则的订阅因路径格式导致配置检查失败的问题。检查失败时会尽可能指出出错的规则、节点或行号。
- 在「应用设置 → 软件更新」中检查 GitHub 正式版。下载后自动核对文件大小和 SHA-256，确认后再安装并重启。

## 升级说明

本次提供 **Windows x64** 安装程序，内置 Mihomo Smart。**从 v3.0.0 升级需手动下载一次。** 请先从托盘退出旧版，再双击安装程序。默认数据目录中的设置和订阅会保留。

ZIP 供应用内更新和免安装使用。便携版请将 `PORTABLE` 和 `data-native` 一并迁到新程序旁。安装程序和 ZIP 均附同名 `.sha256` 校验文件。[安装与迁移说明](https://github.com/kalicyh/clash-party-nsh/blob/v3.1.0/native/README.md)
