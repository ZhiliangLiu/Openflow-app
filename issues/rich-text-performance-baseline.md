# rich-text 的 10 万字文档与长表格性能没有和旧版基线对照

模块：rich-text

## 来龙去脉

规格要求真实窗口测 10 万字文档与长表格的首次布局、滚动帧耗时和输入到绘制延迟，并与旧版基线比较。`examples/large_document.rs` 已生成 10 万字文档、1000 行 GFM 表格和 200 行复杂 HTML 表格并显示测量值，但阶段 0 的旧版基线在当前仓库中没有记录，三平台数据也未采集。

## 当前缺口

- 没有 `open_ms`、`first_frame_ms`、滚动帧间隔 p95、文末输入延迟 p95 的三平台记录。
- 没有两张长表格内编辑的耗时记录。
- 没有同机旧版 Tiptap 文档编辑器的同场景基线；无法判断迁移计划的性能目标是否达到。

## 影响

长文档可能首次打开卡顿、滚动掉帧或输入延迟明显高于旧版；没有基线也无法决定是否需要虚拟化之外的分页、增量布局或解析缓存。不影响数据正确性。

## 建议下一步

1. 按 [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收) 的 M5 在 macOS、Windows、Linux 运行 `cargo run -p rich-text --example large_document --release`。
2. 记录设备、系统、`open_ms`、`first_frame_ms`、滚动 p95、输入 p95，以及两张长表格内编辑一次的耗时。
3. 在同一设备上按 [迁移计划 §1.2](../docs/migration/MIGRATION_PLAN.md#12-指标先测基线再定目标) 测量旧版同场景；基线缺失时写明。
4. 收尾条件：三平台数据写入验收记录；超过目标时在同一变更中优化并重测。

## 相关

- [rich-text 模块规格 › 验收与测试](../docs/migration/modules/rich-text.md#验收与测试)
- [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收)
- [迁移计划 §1.2](../docs/migration/MIGRATION_PLAN.md#12-指标先测基线再定目标)
