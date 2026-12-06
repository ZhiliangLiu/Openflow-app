# 连接器边界与 app、plugins、workspace 的装配描述不一致

模块：app

## 来龙去脉

`app.md` 的端口表把 `ApprovalPrompt` 标为由 `connectors` 定义，但 `connectors` 没有这个类型；当前设计在派发前由 `app` 完成任务中心和授权，`connectors` 只返回类型化错误。`plugins.md` 说 HostServices 的 HTTP“经 connectors”，`workspace.md` 说项目包下载“通过 connectors 或自带 HTTP 客户端”，但 `connectors` 的边界明确不提供通用 HTTP，只有受限的 `WebClient::fetch`（仅公网、只读文本）。当前决策是通用 HTTP 和审批留在 `app`。

## 当前缺口

- `ApprovalPrompt` 的所有权和形状没有落点。
- 插件 HTTP 和项目包下载没有 `app` 侧端口或实现。
- 三份模块文档对同一能力给出不同归属，T7 装配无法依据现有契约落地。

## 影响

插件需要 HTTP 或项目包下载时没有可用能力；审批流程可能出现等待一个不存在的类型；影响 `app`、`plugins` 和 `workspace` 的装配，不影响 `connectors` 内部实现。

## 建议下一步

1. 在 `app` 定义通用的受限 HTTP 端口（方法、头、请求体、流式读取、取消、SSRF/代理策略），供 `plugins` 和 `workspace` 使用；或者明确移除这些 HTTP 能力。
2. 决定审批由 `app` 任务中心全权负责，删除 `app.md` 中 `ApprovalPrompt（connectors）` 的归属，或在 `connectors` 增加真实端口并接入 T7。
3. 同步修改 `app.md`、`plugins.md`、`workspace.md` 和 `connectors.md` 的边界描述。
4. 收口条件：四份文档对 HTTP 和审批的归属一致，`cargo test -p app --locked` 与相关插件/工作区测试通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#边界不做什么)
- [connectors 模块规格](../docs/migration/modules/connectors.md#宿主装配契约)
- [app 模块规格](../docs/migration/modules/app.md)
- [plugins 模块规格](../docs/migration/modules/plugins.md)
- [workspace 模块规格](../docs/migration/modules/workspace.md)
