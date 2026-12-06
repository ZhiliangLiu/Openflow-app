# 声明式模板 v1 的能力边界

模块：providers

## 来龙去脉

模板 v1 只支持固定 HTTP 方法、JSON Pointer 映射、GET 轮询、无凭据/Bearer/固定请求头认证，以及同源或显式 `assetOrigins` 的产物来源；不支持脚本、动态目的地、取消请求、模型列表拉取或幂等重放。它的目标是覆盖请求形状简单的供应商，复杂供应商走内置 Rust 或 Wasm。

## 影响

需要 POST 轮询、签名算法、查询参数认证、动态模型列表或远端取消的供应商无法只靠模板迁移。旧版 `modelsUrl` 的媒体模型手动拉取也没有对应实现。

## 建议下一步

结合实际供应商盘点确认模板是否够用。只有确有多个供应商需要时才扩展模板 v2；否则为这些供应商写内置适配器或 Wasm 组件，并在模板文档中明确不支持项。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
