# ExternalMessage 和错误参数文本保留双向控制与不可见格式字符

模块：types

## 来龙去脉

`ExternalMessage` 和 `AppError::params` 的文本值来自外部系统，显示在本地化句子旁。模块规格要求删除 `Cc`、行段分隔符、双向控制、零宽与不可见格式、标签字符，见 [文本清洗](../../docs/migration/modules/types.md#text-sanitization)。旧版没有这层清洗（`master:apps/server/src/lib/responseFormat.ts` 直接把消息交给界面）。

## 当前缺口

- `crates/types/src/error.rs` 的 `ExternalMessage::new` 只用 `char::is_control()` 过滤，U+202E、U+200B、U+FEFF、U+2028 等字符保留。
- 参数 `Text` 值（`insert_param`）只截断，不清洗，换行与控制字符也保留。
- 反序列化旧检查点走同一路径，因此同样不清洗。

## 影响

外部供应商或脚本返回的文本可以在错误提示里反转显示顺序、隐藏内容或伪装成另一段文字。

## 建议下一步

1. TYP-2：在 `error.rs` 增加清洗函数，供 `ExternalMessage::new` 与 `insert_param` 共用，先清洗再截断。
2. 更新单元测试并在 `crates/types/tests/types.rs` 增加反序列化清洗测试。
3. 收口条件：`cargo test -p types --locked` 通过，新增测试覆盖规格表中的每一类字符。

## 相关

- [types 模块规格 › 文本清洗](../../docs/migration/modules/types.md#text-sanitization)
- [types 施工单](../../docs/migration/tasks/types.md)
- 修复任务：[TYP-2](../../docs/migration/tasks/remediation.md#typ-2)
- [错误实现](../../crates/types/src/error.rs)
