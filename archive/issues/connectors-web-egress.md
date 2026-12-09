# 网页能力没有代理模式、受限下载和插件 HTTP 出口

模块：connectors

## 来龙去脉

规格规定 `web_fetch.network = direct | system_proxy`（默认 `direct`，代理模式只做字面 IP 与主机名检查），并由 `WebClient::download` 承担项目包与聊天图片下载、`WebClient::request` 承担限定在插件声明主机内的插件 HTTP。master 的抓取交给运行时处理代理与 DNS，项目包下载在 `198.18.0.0/15` 解析时改用固定 DoH。当前 `crates/connectors/src/web.rs` 只有 `search` 和 `fetch`，抓取客户端固定禁用系统代理。

## 当前缺口

- 没有 `WebNetwork`、`FetchOptions::with_network` 和 `web_fetch.network` 设置。
- 没有 `WebClient::download`、`DownloadLimits`，`app` 没有可用的项目包与聊天图片下载。
- 没有 `WebClient::request`、`HttpPolicy`，插件 HTTP 宿主能力没有实现路径。

## 影响

使用 Fake-IP 或必须经代理的用户无法抓取网页；项目克隆、聊天图片导入和插件 HTTP 没有受限出口，调用方可能各自带 HTTP 客户端而绕过公网校验。

## 建议下一步

1. 按[网页读取](../../docs/migration/modules/connectors.md#page-reading)与[搜索与读取契约](../../docs/migration/modules/connectors.md#search-and-read-contract)实现，由 [remediation `CN-5`](../../docs/migration/tasks/remediation.md#cn-5) 施工。
2. 收口条件：`cargo test -p connectors --locked --test web` 覆盖 `direct` 与 `system_proxy`、`download` 限额与 `https_only`、`request` 的主机列表与重定向出列表。

## 相关

- [connectors 模块规格](../../docs/migration/modules/connectors.md#page-reading)
- [connectors 施工单](../../docs/migration/tasks/connectors.md#t6-web-search-and-page-reading)
- [remediation CN-5](../../docs/migration/tasks/remediation.md#cn-5)
- [app-connectors-boundary](../../issues/app-connectors-boundary.md)
- `crates/connectors/src/web.rs`
