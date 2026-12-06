# 会话与运行状态没有释放路径

模块：agent

## 来龙去脉

`AgentRuntime` 在 `RuntimeInner::open_session` 中把 `SessionState` 放入 `sessions: Mutex<HashMap<SessionKey, Arc<SessionState>>>`，在 `prepare` 中把 `RunControl` 放入 `runs: Mutex<HashMap<RunId, Arc<RunControl>>>`。两个映射当前都没有删除路径，也没有 `close_session` 或 `release_run` API。

旧版 `master:apps/server/src/agent/runtime/sessions.ts` 在项目关闭时注销活动会话、释放文件锁并停止访问；Automation 的终态运行记录也会被后续认领替换。模块规格要求工作区关闭时由宿主撤销访问，运行结束后保留可查询终态，但没有说明状态驻留期限。

## 当前缺口

- 关闭项目后，`SessionState` 和已加载的会话文档仍被 runtime 持有。
- 所有已完成运行的 `RunControl` 永久留在 `runs`，包含取消令牌和完成观察者。
- `stop` 对已知终态运行仍返回 `Ok`，但没有区分“保留供重取”和“释放”的边界。

## 影响

长时间运行的应用会随项目切换和自动化次数持续增长内存；关闭工作区后仍保留旧会话句柄和事件发送器。大量自动化和重跑会使运行映射无界增长。

## 建议下一步

1. 在 `AgentRuntime` 增加 `close_session(&SessionHandle)`，由 `app` 在项目关闭时调用；释放会话状态并停止接受新运行。
2. 为 `RunControl` 设置终态保留策略（例如按数量或时间清理），或在会话关闭时清理该会话的运行；`stop` 对已释放运行返回 `agent.run_not_found`。
3. 明确已启动运行句柄、订阅和 `RunCompletion` 在会话关闭时的行为，保留已提交内容和终态观察者。
4. 用打开/关闭/重开、终态重取、关闭后发送、运行中关闭和大量运行清理覆盖；收口条件为 `cargo test -p agent --locked lifecycle` 通过，并断言关闭后可重新打开同一会话。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `crates/agent/src/runtime.rs`
