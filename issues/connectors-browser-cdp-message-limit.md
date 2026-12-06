# 浏览器缺少 CDP 消息解析前大小限制

模块：connectors

## 来龙去脉

模块规格要求单条 CDP 消息在 JSON 解析前限制 8 MiB，超限关闭受影响的调试连接。实现选用 `chromiumoxide 0.9.1`，它的 `Connection::connect` 固定 `max_message_size(None)` 和 `max_frame_size(None)`，没有注入点；`BrowserClient` 只能看到解析后的 CDP 事件，无法读取原始消息大小。`crates/connectors/src/browser.rs` 目前只对快照、正文、截图和标签页施加输出上限。

## 当前缺口

- 没有解析前的 8 MiB 限制；超大的 `Accessibility.getFullAXTree`、页面文本或截图响应会先由 `chromiumoxide` 分配。
- 没有“超限关闭调试连接”的路径；`BrowserEvents::Error` 只在输出超限时产生。
- 没有覆盖超大 CDP 消息的伪 CDP 或真实浏览器用例。

## 影响

恶意或异常页面可以让浏览器进程返回超大 CDP 消息，造成 `connectors` 进程内存压力，最坏情况是 OOM；影响限于浏览器功能，不影响其他连接器和本地编辑。没有数据丢失或重复付费风险。

## 建议下一步

1. 评估用 `chromiumoxide_cdp` 的类型加自写 `tokio-tungstenite` 连接替换驱动层，设置 `max_message_size(Some(8 * 1024 * 1024))`，超限关闭连接并返回 `connectors.too_large`。
2. 或者给 `chromiumoxide` 提交可配置消息上限的补丁；在依赖锁定前完成三平台验证。
3. 在 `crates/connectors/src/browser.rs` 的私有后端增加超限消息测试；真实浏览器测试用本地超大 AX 树页面。
4. 收口条件：`cargo test -p connectors --locked --test browser` 覆盖超限消息，且 `cargo test -p connectors --locked --test browser -- --ignored` 在 macOS 通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#浏览器与实时画面)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t5-浏览器工具与实时画面)
- `crates/connectors/src/browser.rs`
