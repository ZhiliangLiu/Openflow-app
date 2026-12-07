# 画布的 GPUI、剪贴板令牌和 app 级联调尚未验收

模块：canvas

## 来龙去脉

`canvas` 的模块测试覆盖文档、结构、历史、剪贴板和查询，但 GPUI 操作与测量、真实剪贴板令牌、跨项目粘贴、素材删除授权、节点类型/工具权限和复制钩子属于 `app`/`ui` 联调。复制钩子的数据补丁和引用键契约由 [CV-4](../docs/migration/tasks/remediation.md#cv-4) 落地；本 issue 只记录剩余的界面联调验收。

## 当前缺口

没有使用真实 `CanvasSession`、真实剪贴板令牌和 GPUI 视图的集成测试。磁盘冲突后的重载、取消等待、跨项目剪贴板、活动节点素材保护和节点类型权限只在模块级假实现或代码审阅中检查；`DuplicateNodes` 与 `FinishGroupDrag` 同批的拖动复制路径依赖 `app` 与 `ui` 接线（[CV-5](../docs/migration/tasks/remediation.md#cv-5) 之后）。

## 影响

界面层可能暴露模块测试看不到的悬空引用、跨项目粘贴越权、删除仍被节点引用的素材或在测量/取消时状态不一致；这些问题不会在 `cargo test -p canvas` 中出现。

## 建议下一步

1. 在 [ui 施工单 › UI-11b](../docs/migration/tasks/ui.md#ui-11b-画布面板交互连线表现添加节点b2与-1000-节点基准) 与 [UI-27](../docs/migration/tasks/ui.md#ui-27-最终验收静态扫描与全平台核对) 中用真实 `canvas` 与 `workspace` 跑完集成测试，覆盖剪贴板令牌过期、跨项目和撤销，以及拖动复制同批撤销。
2. 在 [UI-11b](../docs/migration/tasks/ui.md#ui-11b-画布面板交互连线表现添加节点b2与-1000-节点基准)、[UI-13](../docs/migration/tasks/ui.md#ui-13-画布保存状态冲突弹窗与外部变更) 与 [UI-10](../docs/migration/tasks/ui.md#ui-10-左栏文件树大纲与项目文件操作) 中覆盖测量完成前布局、取消测量、磁盘冲突重载和最后画布保护。
3. 在 [UI-P](../docs/migration/tasks/ui.md#ui-p-性能夹具工作量计数器与双基准骨架) 与 [UI-11b](../docs/migration/tasks/ui.md#ui-11b-画布面板交互连线表现添加节点b2与-1000-节点基准) 用真实 GPUI 视图基准测拖放、框选、分组拖动和缩放平移的输入到绘制延迟。
4. 收口条件：[UI-27](../docs/migration/tasks/ui.md#ui-27-最终验收静态扫描与全平台核对) 的集成测试通过，并在验收记录中列出仍由人工完成的 GPUI 交互项。

## 相关

- [canvas 模块规格](../docs/migration/modules/canvas.md#验收与测试)
- [canvas 施工单](../docs/migration/tasks/canvas.md)
- [修复施工单 CV-4](../docs/migration/tasks/remediation.md#cv-4)
- [app 模块规格](../docs/migration/modules/app.md)
- [app 施工单 §9](../docs/migration/tasks/app.md#9-界面支撑接口)
- [ui 模块规格](../docs/migration/modules/ui.md)
- [ui 施工单](../docs/migration/tasks/ui.md)
- [canvas 剪贴板实现](../crates/canvas/src/clipboard.rs)
- [app 保存链路测试](../crates/app/tests/save_chain.rs)
