# 编辑旧画布后数字字面量与旧版 JavaScript 读到的值可能不同

模块：canvas

## 来龙去脉

`canvas` 原地往返旧画布文件。为不改变全工作区 `serde_json` 的 `to_value` 数字形状，`crates/canvas/Cargo.toml` 只启用 `preserve_order`，没有启用 `arbitrary_precision`。[canvas 模块规格](../../docs/migration/modules/canvas.md#number-representation)规定兼容基线是 JavaScript 读到的值：启用 `float_roundtrip` 使小数按 IEEE 754 正确舍入，超出 `u64` 的整数舍入为 `f64`，`-0` 写为 `-0.0`，`1e400` 这类溢出字面量使整份文件返回 `Json` 错误，`1e-400` 为 `0.0`。

## 当前缺口

- `Cargo.toml` 未启用 `float_roundtrip`，长小数在编辑后可能与 JavaScript 读到的值差一位。
- 没有覆盖大整数、`u64` 边界、超出 `u64` 的整数、17 位小数、指数形式、`-0`、`1e-400` 与 `1e400` 的夹具和“编辑无关字段后数字字段符合规格表”的测试。
- 未验证未编辑时 `to_bytes` 对这些字面量返回原字节。

## 影响

旧画布中的坐标、尺寸或自定义节点数据在一次编辑后改变精度或表示，导致布局漂移；溢出字面量未按规格拒绝时可能被静默改写。

## 建议下一步

1. 在 `crates/canvas/Cargo.toml` 为 `serde_json` 增加 `float_roundtrip`，并回归全工作区 `cargo test --workspace --locked`（特性在同一构建中统一生效），实施见 [CV-2](../../docs/migration/tasks/remediation.md#cv-2)。
2. 增加数字夹具与测试，断言规格表的每一行，包括 `1e400` 返回 `Json`。
3. 收口条件：`cargo test -p canvas --locked --test number_forms` 通过；`cargo test --workspace --locked` 无回归；断言值用 Node 对同一字面量的 `JSON.parse` 结果交叉核对并记入测试注释之外的 PR 说明。

## 相关

- [canvas 模块规格](../../docs/migration/modules/canvas.md#number-representation)
- [canvas 施工单](../../docs/migration/tasks/canvas.md)
- [修复施工单 CV-2](../../docs/migration/tasks/remediation.md#cv-2)
- [canvas 清单](../../crates/canvas/Cargo.toml)
- [document.rs](../../crates/canvas/src/document.rs)
