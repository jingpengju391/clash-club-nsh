# MCP

在「应用设置 → MCP」启用服务。默认地址为 `http://127.0.0.1:28765/mcp`，端口和 Token 在该页面配置。客户端通过 HTTP POST 发送 JSON-RPC 请求，并在请求中添加 `Authorization: Bearer <Token>`。

服务默认只读。「允许 MCP 编辑和操作」开启后，默认每次写入或运行操作还需要本机确认；取消或无法显示确认窗口均不执行。确认窗口默认选择取消。

「MCP 操作免确认」（`mcpAutoApprove`）默认关闭，需在应用设置中开启 MCP 和写权限后才能操作该开关。开启后，已获写权限的客户端可直接执行编辑、重载、重启等 MCP 操作。鉴权、参数校验、编辑版本检查、并发限制和执行前的权限/取消复查仍然生效；只开启免确认不能获得写权限。关闭免确认后，后续操作恢复本机确认；尚未执行的免确认操作在执行前检测到此变化会返回 `APPROVAL_REQUIRED`。已经显示的确认窗口仍以本次用户选择为准。

客户端参数、工具 annotations 或 `confirm=true` 都不能开启写权限或免确认。`get_state.permissions.localConfirmationRequired` 返回当前是否需要本机确认，写工具描述也会说明此策略。

此接口面向原生 MCP 客户端，只监听 IPv4 loopback，检查 Host，并拒绝含 Origin 的浏览器请求。Token 不能代替应用内的写权限和确认策略；拥有 Token 的客户端可以读取下述公开状态，也可以使用应用中已经保存的测速地址进行测速。

## 客户端配置

启用服务后，在「应用设置 → MCP」点击 Codex、Claude Code、Cursor 或 VS Code，复制配置片段并合并到同一台电脑上的客户端配置中。Codex 使用 TOML，其他三种使用 JSON。应用不会自动修改第三方配置文件。

片段包含本机地址和 Bearer 令牌，只应交给可信客户端。更换端口或令牌后需重新复制。写权限和免确认选项由应用单独控制。

## 工具

工具通过标准 `tools/list` 自描述。参数是具名字段，额外字段会被拒绝。

| 工具                                      | 用途                                       |
| ----------------------------------------- | ------------------------------------------ |
| `get_state`                               | 应用/内核状态、当前配置摘要及写权限        |
| `list_profiles`                           | 配置元数据及编辑所需的 `revision`          |
| `get_core_version`                        | 正在运行的 Concord 版本                    |
| `list_proxy_groups`、`list_group_members` | 策略组、成员和当前选择                     |
| `list_rules`、`list_providers`            | 运行时规则及集合摘要                       |
| `test_proxy_delay`                        | 已有组成员测速，仅使用应用保存的测试地址   |
| `select_profile`、`update_profile`        | 切换已有配置、刷新已有远程订阅             |
| `select_proxy`、`reset_proxy_selection`   | 选择组内成员、取消固定选择                 |
| `set_proxy_mode`、`set_rule_enabled`      | 设置有限枚举的代理模式、启停已有运行时规则 |
| `update_provider`、`close_connections`    | 更新已有集合、关闭全部或指定组连接         |
| `reload_config`、`restart_core`           | 重载保存的配置、重启内核                   |
| `edit_profile`                            | 编辑配置名称及有限的订阅更新选项           |
| `import_wireguard_override`               | 从 WireGuard 或 Loon 配置创建本地覆写      |
| `get_local_node`、`edit_local_node`       | 读取节点摘要，编辑已有本地节点             |
| `get_local_group`、`edit_local_group`     | 读取并编辑已有本地策略组                   |
| `list_local_rules`、`edit_local_rule`     | 读取本地规则，增删改单条结构化规则         |

列表工具使用 `offset` 和 `limit`，默认每页 50 条，最多 200 条。返回 `items`、`total` 和 `nextOffset`；本地规则列表还包含编辑版本和可用出站。

## 编辑

1. 读取目标，取得 `revision`。
2. 用同一个目标和 `revision` 调用编辑工具。
3. 在应用窗口核对操作、目标和变更并确认。
4. 如返回 `CONFLICT`，重新读取并核对新内容，使用新版本重试。不能自动覆盖冲突。

运行时 `set_rule_enabled` 同样要求 `list_rules` 返回的 `revision`。版本包含当前配置 ID 和规则内容，不包含实时命中计数；确认窗口显示具体规则，规则或配置变化会阻止执行。

本地工具要求明确的 `profileId`，且该配置必须为当前本地配置。版本与配置 ID 绑定；切换配置后不能把旧版本用于另一个配置。实际文件写入也绑定该 ID，避免校验期间的界面切换把数据写到另一份配置。

订阅元数据的版本核对与写入位于同一个应用写队列。节点、组和规则还使用已有编辑服务的乐观锁，经过编译和 Concord 配置校验后提交；校验失败不发布。已有应用逻辑负责应用失败后的恢复，恢复失败会单独报告。

`revision` 是进程内随机密钥生成的 HMAC，包含完整目标快照；不会返回凭据的直接哈希。应用重启后需重新读取版本。

| 编辑工具           | 允许的变更                                                                                                             |
| ------------------ | ---------------------------------------------------------------------------------------------------------------------- |
| `edit_profile`     | `name`、`autoUpdate`、整数分钟 `interval`（1–35791）、`useProxy`、秒数 `updateTimeout`（1–300）；本地/插件配置只可改名 |
| `edit_local_node`  | `name`、`server`、`port`、`udp`、`password`、`uuid` 中该协议支持的字段；读取结果的 `editableFields` 提示支持范围       |
| `edit_local_group` | `name`、`hidden`、已有出站组成的 `proxies`；禁止重复成员、自引用，编译器继续检查间接循环                               |
| `edit_local_rule`  | `action` 为 `add`/`edit`/`remove`，加上 `index`；添加/修改使用结构化的 `rule.type`、`payload`、`target`、`noResolve`   |

示例参数：

```json
{
  "profileId": "remote-profile-id",
  "revision": "<list_profiles 返回的 revision>",
  "patch": { "name": "我的订阅", "autoUpdate": true, "interval": 120 }
}
```

节点的 `password` 和 `uuid` 字段允许写入但不回显，确认详情隐藏凭据。原有其他节点字段保留。组/节点改名沿用应用的引用更新逻辑。

### 导入 WireGuard 覆写

调用 `import_wireguard_override` 时，`config` 和 `fields` 二选一。`config` 接受标准 `[Interface]` / `[Peer]` 文本或 Loon 的 `名称 = WireGuard,...` 单节点配置。`fields` 至少包含 `privateKey`、`addresses` 和 `peers`，每个对端填写 `endpoint`、`publicKey` 和 `allowedIPs`。

`name` 可覆盖 Loon 节点名。提供 `profileId` 会把覆写关联到指定配置，设置 `global: true` 会全局启用。两项都留空时，覆写保存在列表中。工具返回覆写 ID、名称和关联范围，确认窗口和返回值均省略密钥。

导入完成后可调用 `reload_config` 应用到当前内核。流量仍按已有策略组和规则匹配。

本接口不提供通用函数调用、任意配置 patch、原始 YAML/JS、文件路径读写、覆写脚本修改、任意 URL 抓取、应用提权或安装功能。需要这些能力时在应用内操作。旧版 `call(method, args)`、`list_capabilities` 和 capabilities resource 已移除，旧客户端需刷新工具列表。

## 结果与错误

成功结果同时提供文本和 `structuredContent.result`。无返回值的操作返回 `{ "success": true }`。整个结果限制为 1 MiB；超过时返回错误，不单独截断文本而保留完整的结构化敏感数据。

工具错误使用 `isError: true`，文本包含错误码，并返回：

```json
{
  "error": {
    "code": "CONFLICT",
    "message": "The target changed. Read it again and retry."
  }
}
```

| 错误码                                            | 处理方式                                 |
| ------------------------------------------------- | ---------------------------------------- |
| `READ_ONLY`                                       | 在应用设置中开启写权限                   |
| `USER_DENIED`、`APPROVAL_UNAVAILABLE`             | 用户拒绝或无法显示本机确认；不执行       |
| `APPROVAL_REQUIRED`                               | 执行前免确认已被关闭，重试并在应用内确认 |
| `UNAUTHORIZED`                                    | 服务关闭或 Token 已变化，重新连接        |
| `BUSY`                                            | 另一个 MCP 操作正在确认/执行，等待完成   |
| `CONFLICT`                                        | 状态变化，重新读取目标版本               |
| `NOT_FOUND`、`INVALID_ARGUMENT`、`DUPLICATE_NAME` | 重新检查目标、参数或名称                 |
| `VALIDATION_FAILED`                               | 配置编译或内核校验失败，不发布           |
| `TIMEOUT`、`NETWORK_ERROR`、`CORE_UNAVAILABLE`    | 检查网络或内核运行状态                   |
| `RESULT_TOO_LARGE`                                | 减少列表分页大小                         |
| `BACKEND_ERROR`                                   | 应用端未分类失败，检查应用状态后再试     |

参数校验在本机确认前完成。未知工具返回 JSON-RPC 错误 `-32602`，已知工具收到无效参数时返回 `INVALID_ARGUMENT`。HTTP 层用 401 或 403 拒绝无效凭据或来源，404 或 405 表示路径或方法错误，400、408、413、415 分别表示请求格式错误、读取超时、请求体过大和媒体类型错误。

## 验证

[服务测试](../native/tests/service.rs)通过回环 HTTP 验证读取权限、确认与拒绝、断开连接和编辑冲突。[协议测试](../native/src/engine/mcp/protocol.rs)检查 Host、Origin 和 Bearer 令牌。[界面测试](../native/src/ui/mcp.rs)验证生成的客户端配置片段。

准备好内核后，在仓库根目录运行以下命令，使用临时工作区和本地合成配置验证 Concord 版本、成员分页、代理组选择、集合摘要、规则开关和版本冲突。

```sh
cargo test --locked --manifest-path native/Cargo.toml --test service -- --ignored loopback_mcp_runtime_tools
```

以上测试不启动第三方客户端，也不操作桌面确认窗口。
