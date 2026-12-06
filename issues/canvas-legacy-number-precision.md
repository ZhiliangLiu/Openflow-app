# 编辑旧画布后异常数字字面量会被归一化

模块：canvas

## 来龙去脉

`canvas` 需要原地往返旧画布文件。为不改变全工作区 `serde_json` 的 `to_value` 数字形状，`crates/canvas/Cargo.toml` 只启用 `preserve_order`，没有启用 `arbitrary_precision`。旧文件中的异常大数或特殊数字字面量因此按默认表示解析。

## 当前缺口

未编辑时 `to_bytes` 返回原始字节，但一旦编辑，包含超出常规精度或特殊表示的数字可能被序列化成不同的字面量。现有测试没有覆盖这类数字，也没有说明旧版 JavaScript 在同样输入下的行为。

## 影响

旧画布中用于坐标、尺寸或自定义节点数据的异常数字可能在一次编辑后改变精度或表示，导致布局漂移或未知字段不再逐字节兼容。

## 建议下一步

1. 构造包含大整数、长小数、指数形式和 `-0` 等数字的旧画布夹具，记录 `master` 的解析与再次序列化结果。
2. 确认 `serde_json` 默认表示与旧版 JSON 行为的差异；若差异会影响坐标或未知字段，改用画布局部的高精度数字表示，避免影响全工作区。
3. 增加“编辑一个无关字段后，数字字段与旧版一致”的测试。
4. 收口条件：测试覆盖上述数字形状并通过；若决定接受归一化，在模块规格中写明范围与理由。

## 相关

- [canvas 清单](../crates/canvas/Cargo.toml)
- [canvas 模块规格](../docs/migration/modules/canvas.md)
- [canvas 施工单](../docs/migration/tasks/canvas.md)
- [document.rs](../crates/canvas/src/document.rs)
