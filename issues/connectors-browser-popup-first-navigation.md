# 弹出页策略在标签页轮询时才安装，首个顶层请求窗口过大

模块：connectors

## 来龙去脉

模块规格要求在浏览器级 `EventTargetCreated` 事件到达时立即给弹出页安装 `Fetch` 检查，并明确接受目标创建与 `Fetch` 启用之间的残余窗口。`chromiumoxide` 的 `Browser::event_listener::<EventTargetCreated>()` 是公开的。当前 `crates/connectors/src/browser.rs` 的 `sync_tabs` 调用 `context_pages` 轮询目标，到发现时才经 `install_page` 启用 `Fetch`，弹出页可能在轮询前已完成多个请求。

## 当前缺口

- 没有订阅 `EventTargetCreated` 并在事件处理中立即安装策略。
- 没有断言非法弹出页首个请求最多只有规格接受的窗口的用例。

## 影响

页面可以让弹出页发起策略外的顶层请求，窗口取决于轮询时机；影响限于浏览器功能，不涉及本地文件写入或其他连接器。

## 建议下一步

1. 在 `browser.rs` 订阅 `EventTargetCreated` 并立即安装检查，由 [remediation `CN-7`](../docs/migration/tasks/remediation.md#cn-7) 施工；残余窗口作为明确决策保留在规格中。
2. 收口条件：`cargo test -p connectors --locked --test browser` 的伪后端用例断言事件到达即安装；`cargo test -p connectors --locked --test browser -- --ignored` 在 macOS 通过，本地服务器日志里非法弹出页的请求数符合规格。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#浏览器与实时画面)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t5-浏览器工具与实时画面)
- [remediation CN-7](../docs/migration/tasks/remediation.md#cn-7)
- `crates/connectors/src/browser.rs`
