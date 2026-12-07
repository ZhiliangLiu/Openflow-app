# 会话列表逐文件读取完整 JSONL

模块：agent

## 来龙去脉

`SessionStore::list` 只返回 `SessionFile` 列表；`AgentRuntime::list_sessions` 对每个文件调用 `SessionStore::load`，解析完整 JSONL 后再构建 `SessionSummary`。旧版 `master:apps/server/src/agent/runtime/sessions.ts` 的 `listAgentSessions` 同样逐个读取并解析完整文件，无名会话还会再取一次完整会话来推导名称。因此旧版没有 header-only 的快速路径，本缺口是新实现的改进目标而不是回归。

模块规格要求列表隐藏子 Agent，把 `master` 写入或格式不受支持的会话以 `readonly` 摘要列出，并按（文件，修订）缓存摘要，见[会话文件](../docs/migration/modules/agent.md#会话文件)；当前 `SessionStore::list` 只返回文件名，没有修订、修改时间与大小，也没有缓存。

## 当前缺口

- 每次打开历史面板都会读取所有会话的完整字节，文件越多、历史越长成本越高。
- `SessionSummary` 的显示名、消息数和修改时间只能靠完整解析得到。
- 没有索引或 header-only 读取路径，也没有针对 10 万条目录/大会话的性能记录。

## 影响

大型工作区的历史面板会出现明显延迟和内存峰值；随后打开单个会话时又会重复读取同一文件。列表失败会放大为整个面板失败。

## 建议下一步

1. [AG-1](../docs/migration/tasks/remediation.md#ag-1) 让 `SessionStore::list` 返回 `SessionListing`（文件、修订、修改时间、大小）；[AG-4](../docs/migration/tasks/remediation.md#ag-4) 让 `list_sessions` 按（文件，修订）缓存已解析的摘要，只有未缓存或修订变化的文件才 `load`，打开会话时复用已读的修订。
2. 保留 `SessionFile` 验证和子 Agent 过滤；损坏文件的处理见 [agent-corrupted-session-projection](../archive/issues/agent-corrupted-session-projection.md)。
3. 在含大历史、损坏文件和子会话的临时目录测量首次与缓存命中的列表耗时与内存，记录与旧版同规模样本的对照；旧版只做同样的全文件解析，目标是不劣于它；`readonly` 摘要同样走缓存。
4. 收口条件：`cargo test -p agent --locked --test session_files` 通过，断言第二次列表不再调用 `load`，修订变化后只重读该文件。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../docs/migration/tasks/remediation.md#ag-1)
- [修复施工单 AG-4](../docs/migration/tasks/remediation.md#ag-4)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/contracts.rs`
