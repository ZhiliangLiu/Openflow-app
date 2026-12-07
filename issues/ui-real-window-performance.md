# 画布和 AI 对话尚缺真实窗口性能数据

模块：ui

## 来龙去脉

旧画布在 `master:apps/web/src/pages/workspace/panels/canvas/index.vue` 处理视口交互，桌面 UI 的帧预算由模块规格定义。确定性的工作量计数可以在 CI 验证，帧耗时与冷启动数据需要真实窗口和 GPU。

## 当前缺口

缺少 1000 节点、3000 连线和 100 万字会话的真实窗口基准结果。

## 影响

用户可能在大画布交互、打开长会话、滚动和流式输入时观察到延迟。仅凭工作量计数无法确认帧预算。

## 建议下一步

按 UI 施工单 §7 运行 `canvas_bench` 与 `chat_bench`，记录 release 构建、机器、GPU、显示刷新率和各项耗时。收口条件为两个基准与冷启动测量均有实测记录，且达到对应预算。

## 相关

- [UI 模块规格](../docs/migration/modules/ui.md#验收与测试)
- [UI 施工单](../docs/migration/tasks/ui.md#7-最终验收)
