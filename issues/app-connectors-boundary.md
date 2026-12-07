# 插件 HTTP、项目包下载与聊天图片下载没有 app 侧实现

模块：app

## 来龙去脉

四份模块文档现在一致：`connectors` 不定义端口，审批由 `app` 登记；HTTP 出站只有 `connectors::WebClient` 的搜索、`fetch`、`download` 和 `request` 四类；插件 HTTP 限定在清单声明的主机内，项目包与聊天图片经 `WebClient::download`。代码尚未跟上：`WebClient` 没有 `download`、`request`（见 [`connectors-web-egress`](../archive/issues/connectors-web-egress.md)），`app` 没有项目克隆、聊天图片导入和插件 `HostServices` 的 HTTP 适配。

## 当前缺口

- `app` 没有 `clone_project`、`import_chat_image` 的实现。
- `app` 没有 `plugin_http` 适配器，插件 HTTP 无出口。
- 没有 `ApprovalRequest` 登记路径。

## 影响

插件需要 HTTP 或项目包下载时没有可用能力；影响 `app`、`plugins` 和 `workspace` 的装配，不影响 `connectors` 内部实现。

## 建议下一步

1. 先完成 [`CN-5`](../docs/migration/tasks/remediation.md#cn-5)，再由 [`APP-6`](../docs/migration/tasks/remediation.md#app-6)（下载与导入）和 [`APP-8`](../docs/migration/tasks/remediation.md#app-8)（插件 HTTP）施工。
2. 收口条件：`cargo test -p app --locked --test route_entrypoints` 的克隆与聊天图片用例、`cargo test -p app --locked --test connectors_integration` 的插件 HTTP 用例通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#边界不做什么)
- [connectors 模块规格](../docs/migration/modules/connectors.md#宿主装配契约)
- [app 模块规格](../docs/migration/modules/app.md#旧路由入口)
- [plugins 模块规格](../docs/migration/modules/plugins.md)
- [workspace 模块规格](../docs/migration/modules/workspace.md)
- [remediation CN-5](../docs/migration/tasks/remediation.md#cn-5)
- [remediation APP-6](../docs/migration/tasks/remediation.md#app-6)
- [remediation APP-8](../docs/migration/tasks/remediation.md#app-8)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t7-应用装配与无界面验收)
