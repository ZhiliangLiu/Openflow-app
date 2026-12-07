# 会话状态锁中毒时 agent 运行时直接 panic

模块：agent

## 来龙去脉

[Rust 约定](../crates/AGENTS.md#rust-coding-guidelines)禁止在 Openflow 编写的代码中使用会 panic 的写法，[agent 施工单](../docs/migration/tasks/agent.md#2-实施者规则)也要求测试之外不用 `unwrap`、`panic!`。`crates/agent/src/runtime.rs` 的 `SessionState` 用多把 `std::sync::Mutex` 保存会话文档、活动运行、队列、终态和流式块。同一文件中 `has_steering`、`wait_for_idle`、`close_session` 等处已经用 `unwrap_or_else(|poisoned| poisoned.into_inner())` 容忍中毒，`temporary.rs`、`session_list.rs`、`automation.rs` 和 `builtin_tools.rs` 也是同样写法；但拆分 `runtime.rs` 时迁出的其余调用仍保留 `.lock().expect("agent ... lock")`，没有统一。

## 当前缺口

- `crates/agent/src/runtime.rs` 有 42 处、`crates/agent/src/context.rs` 有 4 处、`crates/agent/src/turn.rs` 有 3 处（第 194、509、585 行附近的 `streaming` 锁）在生产代码中对锁调用 `expect`。涉及 `document`、`active`、`queue`、`terminal`、`streaming` 五把锁，覆盖 `clear_active`、`active_run_id`、`is_running`、`RunControl::finish`、`send`、`queue`、`edit_queued`、`apply`、`commit_checked`、`run_loop` 和 `drain_queue`。
- 没有用例断言锁中毒后会话仍可读取快照、停止运行或关闭。

## 影响

任何持有这些锁的代码一旦 panic（包括复制进来的上游代码或工具实现中的缺陷），锁即中毒；之后同一会话的每次 `send`、`queue`、`subscribe`、`stop` 以及运行收尾里的 `RunControl::finish` 都会再次 panic。运行可能永远得不到终态，`close_session` 等待空闲时可能卡住或再次 panic，界面上的会话无法恢复，只能重启应用。已提交的会话文件不会因此损坏。

## 建议下一步

1. 归属 `agent`。在 [AGX-9](../docs/migration/tasks/agent.md#agx-9-回合循环与运行时) 改写 `runtime.rs`、`turn.rs`、`context.rs` 时，把这 49 处统一改成文件内已有的 `unwrap_or_else(|poisoned| poisoned.into_inner())` 写法，或提取一个共用的加锁辅助函数；不得改用其他会 panic 的写法。
2. 对 `document` 锁中毒后的数据一致性单独判断：中毒时文档可能处于 `mutate` 半途，`commit_checked` 应返回 `AgentError::SessionInvalid` 等稳定错误而不是继续写盘，其余锁可直接取回内部值。
3. 收口条件：`rg 'expect\("agent [a-z ]*lock"\)' crates/agent/src` 无输出；`cargo test -p agent --locked --lib` 新增 `poisoned_session_locks_do_not_panic`（在 `#[cfg(test)]` 中让一个线程持锁 panic，随后调用快照、`send`、`stop` 与 `close_session`，断言返回结果或稳定错误而不 panic），`cargo test -p agent --locked --test runtime --test lifecycle` 通过。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md#并发约束)
- [agent 施工单 AGX-9](../docs/migration/tasks/agent.md#agx-9-回合循环与运行时)
- [Rust 约定](../crates/AGENTS.md#rust-coding-guidelines)
- `crates/agent/src/runtime.rs`
- `crates/agent/src/turn.rs`
- `crates/agent/src/context.rs`
