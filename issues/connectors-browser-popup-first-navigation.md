# 弹出页首个顶层请求可能绕过导航策略

模块：connectors

## 来龙去脉

模块规格要求用 CDP 请求阶段检查重定向和弹出页的顶层文档请求，并在页面开始执行前安装检查。直接导航和重定向已在 `crates/connectors/src/browser.rs` 的 `Fetch` 拦截中处理；弹出页由 `chromiumoxide 0.9.1` 的 target handler 在创建后附加，当前只能在 `Runtime::sync_tabs` 发现目标后读取 URL、校验并关闭非法页面。`chromiumoxide` 在恢复新目标前没有安装 `Fetch` 的公开钩子。

## 当前缺口

- 弹出页如果直接打开一个非法 URL，首个顶层文档请求可能在 `install_page` 启用 `Fetch` 之前发出。
- 当前只对发现后的 URL 做校验；`about:blank` 和 Chromium 错误页作为内部状态保留，直接导航和重定向仍被拦截。
- 没有测试断言非法弹出页没有到达本地服务器。

## 影响

页面可以让弹出页发起一次策略外的顶层请求，例如带内嵌凭据的 HTTP(S) 地址；影响限于浏览器功能，不涉及本地文件写入或其他连接器。没有数据丢失风险。

## 建议下一步

1. 在浏览器级 target 管理中使用 `Target.setAutoAttach` 和 `waitForDebuggerOnStart`，在 `Runtime.runIfWaitingForDebugger` 前安装 `Fetch`；这需要替换或补丁 `chromiumoxide` 的 target handler。
2. 在 `crates/connectors/src/browser.rs` 的伪后端和真实浏览器测试中增加“非法弹出页不发起请求”用例。
3. 收口条件：本地服务器记录不到非法弹出页的首个顶层请求，且 `cargo test -p connectors --locked --test browser -- --ignored` 在 macOS 通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#浏览器与实时画面)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t5-浏览器工具与实时画面)
- `crates/connectors/src/browser.rs`
