# 声明式模板 v1 的能力边界

模块：providers

## 来龙去脉

模板 v1 只支持固定 HTTP 方法、JSON Pointer 映射、GET 轮询、无凭据/Bearer/固定请求头认证，以及同源或显式 `assetOrigins` 的产物来源；不支持脚本、动态目的地、取消请求、模型列表拉取或幂等重放。模块规格已把版本 1 冻结，并列出能力边界表；复杂供应商走内置 Rust 或 Wasm。

## 当前缺口

没有测试证明边界被执行：超出边界的模板字段（multipart、表达式、POST 轮询、远程模型清单）是否被拒绝而不是被静默忽略，没有用例断言。旧版 `modelsUrl` 的媒体模型手动拉取在模板里没有对应能力，是否增加远程模型清单是模块规格中的待定问题，需要所有者结合实际供应商盘点决定。

## 影响

需要 POST 轮询、签名算法、查询参数认证、动态模型列表或远端取消的供应商无法只靠模板迁移；若边界不被执行，用户写出的模板会被悄悄降级而不是明确报错。

## 建议下一步

1. 在 [PRV-4](../../docs/migration/tasks/remediation.md#prv-4) 为边界表的每一行增加拒绝用例，错误为 `InvalidConfig`。
2. 所有者按实际供应商盘点决定是否需要模板新版本；需要时再追加设计，不在版本 1 内扩展。
3. 收口条件：`cargo test -p providers --locked --test template_adapter` 通过，每个边界项都有一个对应的拒绝用例。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-4](../../docs/migration/tasks/remediation.md#prv-4)
