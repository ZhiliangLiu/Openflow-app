# 首批内置供应商的模型范围

模块：providers

## 来龙去脉

旧版把火山模型写在用户可改的 TS 供应商里，用户可以自行增删型号。首批只实现一个 `volcengine` 内置适配器，默认模型为 Seedance 2.5 和 Seedream 5.5，允许通过设置覆盖模型 ID 或 Endpoint ID（`crates/providers/src/builtin.rs`）。模块规格把"是否补充其他型号"列为待定问题，因为它取决于所有者实际开通的清单。

## 当前缺口

内置清单没有 Seedance 2.0、Seedream 5.0/4.0，也没有报价、余额或更新检查；所有者尚未给出需要覆盖的型号与 Endpoint 清单，所以无法判断缺哪些条目。

## 影响

旧项目如果使用其他模型 ID，需要用户手动覆盖；没有对应模型能力字段时，界面可能只显示默认型号。报价和余额对火山不可用。

## 建议下一步

1. 由项目所有者确认实际开通的模型和 Endpoint 清单，把结论写入模块规格的待定问题（转为设计）。
2. 按清单在 `builtin.rs` 补模型条目及能力字段，保持清单可被设置覆盖，不把某个账号的 Endpoint ID 写死。
3. 收口条件：`cargo test -p providers --locked --test builtin_adapter` 通过，其中覆盖每个新增型号的描述符字段与覆盖设置；所有者在模块规格中确认清单。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-5](../docs/migration/tasks/remediation.md#prv-5)
