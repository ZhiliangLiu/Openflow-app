# 画布 2k/5k 节点的解析、编辑和保存耗时未测

模块：canvas

## 来龙去脉

模块规格要求记录同一设备上 2k/5k 节点的解析、移动和撤销耗时与内存，并对照旧版基线。当前测试只使用小夹具验证行为，没有性能测量。`app` 的画布命令仍在应用状态锁内同步执行；共享快照的设计（[共享快照](../docs/migration/modules/canvas.md#共享快照)）由 [CV-6](../docs/migration/tasks/remediation.md#cv-6) 落地，测量需要在其前后各做一次。

## 当前缺口

没有 2k/5k 画布的解析、移动、批量编辑、撤销/重做、序列化和保存耗时记录，也没有峰值内存数据。`plan_batch`、`finish_group_drag` 和保存路径会克隆或序列化整份文档，成本未量化。

## 影响

超大画布可能在编辑、保存或切换时卡住界面；无法判断是否达到迁移计划的性能门槛，也无法决定是否需要延迟渲染、增量保存或把画布工作移出应用状态锁。

## 建议下一步

1. 按 [CV-9](../docs/migration/tasks/remediation.md#cv-9) 生成 2k 和 5k 节点的合成画布，在 macOS 同一设备上测解析、单节点移动、批量移动、撤销/重做、`to_bytes`、`shared_document` 与保存链路的耗时和峰值内存。
2. 用同一设备运行旧版对照，记录输入、版本、文件大小和测量方法。
3. 把测量写成被 `#[ignore]` 标记的测试 `crates/canvas/tests/performance.rs`，避免只留一次性数字。
4. 收口条件：`cargo test -p canvas --release --test performance -- --ignored --nocapture` 输出各项指标并写入验收记录；超过迁移计划门槛时在同一次修复中优化并重测。

## 相关

- [canvas 模块规格 › 验收与测试](../docs/migration/modules/canvas.md#验收与测试)
- [canvas 施工单](../docs/migration/tasks/canvas.md)
- [修复施工单 CV-9](../docs/migration/tasks/remediation.md#cv-9)
- [app 状态锁问题](../archive/issues/app-canvas-lock-latency.md)
