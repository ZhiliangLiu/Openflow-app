# 会话列表逐文件读取完整 JSONL

模块：agent

## 来龙去脉

`SessionStore::list` 只返回 `SessionFile` 列表；`AgentRuntime::list_sessions` 对每个文件调用 `SessionStore::load`，解析完整 JSONL 后再构建 `SessionSummary`。旧版 `master:apps/server/src/agent/runtime/sessions.ts` 的 `listAgentSessions` 使用目录扫描和会话元数据，不需要为列表读取每条消息。

模块规格要求列表只显示合法会话、隐藏子 Agent，并记录大历史打开耗时；当前实现没有列表元数据端口。

## 当前缺口

- 每次打开历史面板都会读取所有会话的完整字节，文件越多、历史越长成本越高。
- `SessionSummary` 的显示名、消息数和修改时间只能靠完整解析得到。
- 没有索引或 header-only 读取路径，也没有针对 10 万条目录/大会话的性能记录。

## 影响

大型工作区的历史面板会出现明显延迟和内存峰值；随后打开单个会话时又会重复读取同一文件。列表失败会放大为整个面板失败。

## 建议下一步

1. 扩展 `SessionStore`，增加返回 header、文件大小/修改时间和消息计数的列表项，或提供 `load_header`/`load_summary`；`agent` 仍负责名称和只读判定。
2. `list_sessions` 先读摘要，再按需加载完整文档；打开会话时复用已读的 header/revision。
3. 保留 `SessionFile` 验证和子 Agent 过滤；对损坏文件返回只读摘要。
4. 用包含大历史、损坏文件和子会话的临时目录测量列表耗时与内存；收口条件为 `cargo test -p agent --locked list` 通过，并记录与旧版同规模样本的对照。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/contracts.rs`
