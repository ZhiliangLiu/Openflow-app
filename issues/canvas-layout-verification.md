# 全图排版只验证了单行小图，多行和高组件布局未覆盖

模块：canvas

## 来龙去脉

`canvas` 使用 `rust-sugiyama` 生成层级结构。规格要求按层级、间距下限和无重叠验收，不比逐点坐标；`rust-sugiyama` 只提供统一的 `vertex_spacing`，不能分别表达旧版的 `nodesep`、`ranksep` 和 `edgesep`。当前测试集中在单行小图。

## 当前缺口

`crates/canvas/tests/layout.rs` 只验证同一 rank 的两个高节点，`layout_fixture_is_usable` 只断言节点有位置，没有断言多行换行、组件之间、行与行之间以及高组件顶部对齐后的无重叠。三个平台上的 `rust-sugiyama` 几何和真实 Dagre 输出的差异也没有对照。

## 影响

多行画布或高组件可能出现重叠、行距过大或顶部对齐偏差；这类问题在小的合成夹具里不会出现。如果 `rust-sugiyama` 无法满足旧图约束，后续还需要换 Dagre 移植或补适配。

## 建议下一步

1. 按 [CV-7](../docs/migration/tasks/remediation.md#cv-7) 增加包含多个分量、多行换行和高低差明显节点的布局夹具，断言所有节点两两不重叠、同 rank 间距不小于下限、组件不交叉。
2. 用同一份夹具运行旧 Dagre（`master` 工作树，`node` 脚本）并比较层级和顶部对齐；记录 `rust-sugiyama` 无法表达的间距差异。
3. 在 macOS、Windows、Linux 各跑一次布局测试，记录依赖版本和几何差异。
4. 收口条件：新增布局测试在三个平台通过；若无法满足旧图约束，在同一变更中完成 Dagre 方案评估并更新模块规格。

## 相关

- [canvas 模块规格](../docs/migration/modules/canvas.md#待定问题)
- [canvas 施工单](../docs/migration/tasks/canvas.md)
- [修复施工单 CV-7](../docs/migration/tasks/remediation.md#cv-7)
- [布局实现](../crates/canvas/src/layout.rs)
- [布局测试](../crates/canvas/tests/layout.rs)
