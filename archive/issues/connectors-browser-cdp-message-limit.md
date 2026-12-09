# 浏览器共用一个进程，单个所有者的异常 CDP 流量影响所有所有者

模块：connectors

## 来龙去脉

`chromiumoxide 0.9.1` 的 `Connection::connect` 固定 `max_message_size(None)` 和 `max_frame_size(None)`，没有注入点，单条 CDP 消息没有解析前上限。模块规格把这一点作为明确接受的风险，并规定缓解措施：每个所有者独立的浏览器进程与 CDP 连接，以及固定 1280×800 视口。当前 `crates/connectors/src/browser.rs` 的 `RealBackend` 只有一个 `BrowserSlot`，所有所有者共用一个浏览器进程和一条 CDP 连接，只在进程内按会话分上下文。

## 当前缺口

- 没有按所有者启动独立浏览器进程；一个所有者页面造成的断连、卡死或进程回收会影响所有所有者的会话。
- 没有同时进程数上限 4 和超限返回 `connectors.browser_busy` 的路径。
- 没有验证“终止一个所有者的进程不影响另一个”的用例。

## 影响

异常页面造成的 CDP 故障面向所有会话；影响限于浏览器功能，不影响其他连接器和本地编辑。内存耗尽的残余风险已在规格中接受。

## 建议下一步

1. 按[浏览器与实时画面](../../docs/migration/modules/connectors.md#browser-and-live-view)把 `RealBackend` 改为每个所有者一个进程，由 [remediation `CN-7`](../../docs/migration/tasks/remediation.md#cn-7) 施工。
2. 收口条件：`cargo test -p connectors --locked --test browser owners_use_separate_processes` 通过；`cargo test -p connectors --locked --test browser -- --ignored` 在 macOS 通过。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#browser-and-live-view)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t5-browser-tools-and-live-view)
- [remediation CN-7](../../docs/migration/tasks/remediation.md#cn-7)
- `crates/connectors/src/browser.rs`
