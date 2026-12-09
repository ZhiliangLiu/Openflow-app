# 尚不存在叶子的别名拼写不共享结构许可

模块：workspace

## 来龙去脉

`workspace` 用结构许可让重命名、复制和删除对相交路径互斥。`lock_structure` 通过父目录枚举把已有路径段换成磁盘真实名称，但目标叶子尚不存在时保留调用方拼写。[并发](../../docs/migration/modules/workspace.md#concurrency)一节规定：不存在的路径段按“最深的已存在祖先目录身份”登记，同一祖先下任意两个含不存在路径段的结构操作互斥。

## 当前缺口

`crates/workspace/src/files.rs` 的 `resolve_lock_path` 与 `access.rs` 的结构许可仍以规范化字符串为键，`Assets/New.txt` 与 `assets/new.txt`（`New.txt` 尚不存在）得到两张不同许可。没有并发测试覆盖这个窗口。

## 影响

同一目录项上的复制、改名或删除可能并发执行，绕过 `Busy` 语义；在大小写不敏感文件系统上可能出现覆盖、丢失目标或部分发布。发布阶段的独占仲裁只能挡住一部分冲突。

## 建议下一步

1. 按规格在 `access.rs` 的结构许可中加入“祖先目录身份 + 未创建段”键，`files.rs` 的 `resolve_lock_path` 返回最深已存在祖先身份（[WS-3](../../docs/migration/tasks/remediation.md#ws-3)）。
2. 增加并发测试：两个任务分别对 `Assets/New.txt` 与 `assets/new.txt` 执行冲突结构操作，第二个返回 `Busy`；在大小写敏感卷上，不同名称的两个新叶子在不同父目录下不互斥。
3. 收口条件：`cargo test -p workspace --locked --test operations --lib` 在大小写不敏感卷通过，大小写敏感卷的验证由 [WS-9](../../docs/migration/tasks/remediation.md#ws-9) 执行。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#concurrency)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-3](../../docs/migration/tasks/remediation.md#ws-3)
- [结构许可实现](../../crates/workspace/src/access.rs)
- [路径解析与许可](../../crates/workspace/src/files.rs)
- [结构操作测试](../../crates/workspace/tests/operations.rs)
