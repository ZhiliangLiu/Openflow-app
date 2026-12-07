# node-graph 的 Windows 与 Linux 真实窗口输入和渲染未验收

模块：node-graph

## 来龙去脉

`node-graph` 的自动化测试在 GPUI 测试窗口里验证视口、索引、绘制、交互与虚拟化，但真实平台的指针、滚轮、触控板捏合、文件拖放和 DPI 行为仍依赖窗口系统。旧版 Vue Flow 的行为在 `master:apps/web/src/pages/workspace/panels/canvas/index.vue` 与 `master:apps/web/src/lib/canvasShortcuts.ts`；当前实现只在 macOS 上运行过 `examples/large_graph.rs`，Windows 与 Linux 没有记录。

## 当前缺口

- Windows 与 Linux（X11；有 Wayland 时另测）没有运行 2k/5k 节点示例，未检查拖动、框选、单击/双击、右键、中键平移、滚轮平移、`Ctrl` + 滚轮缩放、捏合、连线吸附、缩放手柄与文件拖放。
- 在 1× 与 2× 缩放显示器之间移动窗口后，点阵与连线是否清晰没有记录。
- 指针捕获、滚轮方向与捏合事件在三平台是否一致，只由 macOS 推断。

## 影响

Windows/Linux 用户可能遇到滚轮方向相反、捏合不生效、拖放位置偏移或高 DPI 下点阵模糊。问题不影响数据持久化，但画布交互不可用会阻塞编辑。

## 建议下一步

1. 按 [node-graph 施工单 T9](../docs/migration/tasks/node-graph.md#t9-大图示例与人工验收) 在 Windows 与 Linux 运行 `cargo run -p node-graph --example large_graph --locked -- --nodes 2000`。
2. 逐项执行 T9 步骤 1 的输入清单，记录平台、窗口系统、显示器缩放与结果。
3. 收口条件：三平台清单全部通过或列出失败项并修复；修复后重跑 `cargo test -p node-graph --locked` 与 `cargo clippy -p node-graph --all-targets --locked -- --deny warnings`。

## 相关

- [node-graph 模块规格](../docs/migration/modules/node-graph.md)
- [node-graph 施工单](../docs/migration/tasks/node-graph.md#t9-大图示例与人工验收)
- [大图示例](../library/node-graph/examples/large_graph.rs)
