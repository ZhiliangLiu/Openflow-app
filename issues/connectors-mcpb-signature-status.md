# MCPB 预览不报告包签名状态

模块：connectors

## 来龙去脉

模块规格要求包签名未验证时显示其状态，签名数据不自动获得信任。官方 MCPB 0.3/0.4 清单没有签名字段，当前 `McpBundlePreview`、`McpBundleInstallPlan` 和 `McpBundleRecord` 也没有签名状态；`crates/connectors/src/mcp_bundle.rs` 的 `inspect` 只解析清单和归档摘要。

## 当前缺口

- 没有定义签名元数据的位置和格式，也没有 `McpBundleSignatureStatus` 一类的公开值。
- 预览和安装计划不能告诉宿主“包未签名”或“签名未验证”。
- 没有签名相关测试或夹具。

## 影响

界面无法展示签名状态；当前实现不会把签名当作信任依据，因此没有安全回退，但规格要求的可观察状态缺失。

## 建议下一步

1. 决定签名元数据的位置（清单扩展或包内独立条目）和允许的算法。
2. 在 `crates/connectors/src/mcp_bundle.rs` 增加签名状态类型和预览字段；不验证时明确返回未验证，不自动信任。
3. 补合成签名夹具和预览/计划测试，更新模块规格。
4. 收口条件：`cargo test -p connectors --locked --test mcp_bundle` 覆盖无签名、未验证和签名数据变化三种情况。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#mcpb-本地服务器包)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t3-实现-mcpb-包预检配置与发布交接)
- `crates/connectors/src/mcp_bundle.rs`
