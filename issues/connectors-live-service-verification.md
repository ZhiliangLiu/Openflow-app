# 真实 MCP、A2A 和搜索服务未做脱敏联调

模块：connectors

## 来龙去脉

当前 MCP、A2A 和网页能力只用本地假服务、回环 HTTP 和固定夹具验收。真实远端 MCP 服务、A2A 团队、DuckDuckGo HTML 页面、DeepSeek Search 和 Tavily 没有录制或手工联调；DeepSeek 搜索端点的路径、主机名与字段仍是[待核实的外部事实](../docs/migration/modules/connectors.md#待定问题)。

## 当前缺口

- 没有真实服务的脱敏请求/响应录像和回放夹具。
- 没有验证 DeepSeek/Tavily 的鉴权、额度、429 和空结果映射。
- 没有验证 DuckDuckGo 当前 HTML 结构和挑战页变化。
- 没有真实 A2A Card、JSON-RPC/REST 流和远端取消样本。

## 影响

真实服务协议或页面结构变化时，功能可能直接失败；影响限于对应的外部能力。真实服务失败不会自动重试或切换服务，因此没有重复付费路径。

## 建议下一步

1. 在有授权的隔离环境按 [remediation `CN-9`](../docs/migration/tasks/remediation.md#cn-9) 的步骤录制并脱敏，转成 `crates/connectors/tests/fixtures/live/` 下的回放夹具。
2. 收口条件：`cargo test -p connectors --locked --test mcp_replay --test a2a_replay --test web_replay` 使用脱敏录像通过，手工联调记录附在变更说明中，DeepSeek 待定问题已更新为已核实或已回退。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#联网搜索与网页读取)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t2-实现-mcp-连接目录与调用)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t4-实现-a2a-远端团队客户端)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t6-联网搜索与网页读取)
- [remediation CN-9](../docs/migration/tasks/remediation.md#cn-9)
