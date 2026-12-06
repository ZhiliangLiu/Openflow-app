# 尚不存在叶子的别名拼写不共享结构许可

模块：workspace

## 来龙去脉

`workspace` 用结构许可让重命名、复制和删除对相交路径互斥。`lock_structure` 会通过父目录枚举把已有路径段换成磁盘真实名称，但目标叶子尚不存在时保留调用方拼写。发布阶段的独占操作仍会仲裁同名目标，但结构许可本身可能给同一目录项的两个别名拼写发放两张许可。

## 当前缺口

两个并发结构操作如果使用 `Assets/New.txt` 和 `assets/new.txt` 这类大小写/Unicode 别名，且 `New.txt` 尚不存在，会得到不同结构许可。当前没有并发测试覆盖这个窗口，也没有把新叶子的等价拼写合并到同一许可的策略。

## 影响

同一目录项上的复制、改名或删除可能并发执行，绕过 `Busy` 语义；在大小写不敏感文件系统上可能出现覆盖、丢失目标或部分发布。发布仲裁能挡住一部分冲突，但不能替代结构互斥。

## 建议下一步

1. 在 `access.rs` 的结构许可键中加入父目录身份和叶子等价形式；对不存在的叶子使用与文件系统一致的比较规则，或在同一父目录上串行化未知叶子。
2. 增加并发测试：两个任务分别对 `Assets/New.txt` 与 `assets/new.txt` 执行冲突结构操作，断言第二个返回 `Busy` 或等待，且最终磁盘状态符合预期。
3. 覆盖大小写敏感卷上的不同语义，避免把真实不同名称错误合并。
4. 收口条件：并发测试在大小写不敏感和敏感卷上通过，模块规格写明许可键规则。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [结构许可实现](../crates/workspace/src/access.rs)
- [路径解析与许可](../crates/workspace/src/files.rs)
- [结构操作测试](../crates/workspace/tests/operations.rs)
