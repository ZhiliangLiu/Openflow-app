# node-graph 的 2k/5k 帧耗时与端口查询没有和旧版基线对照

模块：node-graph

## 来龙去脉

模块规格要求在同一设备上记录 2k、5k 节点画布的平移与缩放帧耗时及端口查询耗时，并与阶段 0 的旧版基线比较。`examples/large_graph.rs --bench` 与 `spatial::tests::port_query_timing_report` 已提供测量入口，但迁移计划的阶段 0 基线在当前仓库中没有记录，旧版 Electrobun 环境也未在同一台机器上运行。

## 当前缺口

- 没有 macOS、Windows、Linux 上 2k/5k 节点的平移与缩放 p50/p95/最大值记录。
- 没有 5000 节点 × 4 端口、10000 次查询的平均与 p95 微秒数。
- 没有同机旧版 2k/5k 画布的拖动与缩放帧耗时；无法判断是否达到迁移计划的性能目标。

## 影响

大画布可能在新版中明显慢于旧版，或低缩放下点阵与连线绘制拖慢帧率；没有基线也无法决定是否需要合并路径、降低采样或调整 `OVERSCAN_PX`。不影响数据正确性。

## 建议下一步

1. 在 macOS、Windows、Linux 分别运行 `cargo run -p node-graph --example large_graph --release --locked -- --nodes 2000 --bench` 与 `--nodes 5000 --edges 20000 --bench`，各 3 次。
2. 运行 `cargo test -p node-graph --lib --release --locked spatial::tests::port_query_timing_report -- --ignored --nocapture`。
3. 在同一设备上按 [迁移计划 §1.2](../docs/migration/MIGRATION_PLAN.md#12-指标先测基线再定目标) 测量旧版同场景；旧版基线缺失时在记录中写明。
4. 收口条件：三平台数据填入 [node-graph 施工单 §7.3](../docs/migration/tasks/node-graph.md#73-人工验收记录)，超过目标时在同一变更中优化并重测。

## 相关

- [node-graph 模块规格 › 性能预算](../docs/migration/modules/node-graph.md#性能预算)
- [node-graph 施工单 T9](../docs/migration/tasks/node-graph.md#t9-大图示例与人工验收)
- [迁移计划 §1.2](../docs/migration/MIGRATION_PLAN.md#12-指标先测基线再定目标)
