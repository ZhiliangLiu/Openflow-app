# rich-text 的表格导航与选区没有用真实屏幕阅读器验证

模块：rich-text

## 来龙去脉

规格要求键盘可访问表格单元格，屏幕阅读器能读出焦点、内容和选区。代码为编辑器根设置 `Role::MultilineTextInput`，表格设置 `Role::Table`、行列数与单元格角色，并用 `state.selected` 绘制选区；自动化测试只断言角色与可见行为，无法证明 VoiceOver、Narrator/NVDA 或 Orca 的实际朗读。旧版 Tiptap 的 ProseMirror 可访问性实现不能作为新版基线。

## 当前缺口

- macOS VoiceOver、Windows Narrator 与 NVDA、Linux Orca 没有读取编辑器焦点、当前段落和复杂表格单元格。
- 表格单元格的行列位置、跨行跨列、选区朗读和任务复选框状态没有人工记录。
- CSS 网格布局没有“行”元素，读屏软件可能读不出行列；这一点未验证。

## 影响

依赖屏幕阅读器的用户可能无法定位表格单元格、确认选区或切换任务状态。问题不影响数据，但违反无障碍验收。

## 建议下一步

1. 按 [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收) 的 M6 在 macOS/Windows/Linux 运行示例。
2. 记录：进入编辑器后的焦点与段落朗读、表格 Tab/方向键导航、行列位置、选区朗读、任务复选框状态。
3. 收尾条件：三平台记录齐全；读不出行列时按 [issues 规则](AGENTS.md) 在本次修复中调整表格语义或补充可访问元素，并重跑 `cargo test -p rich-text --test editor` 与 `--test table`。

## 相关

- [rich-text 模块规格 › IME、布局与可访问性](../docs/migration/modules/rich-text.md#ime布局与可访问性)
- [rich-text 施工单任务 11](../docs/migration/tasks/rich-text.md#任务-11复杂表格)
- [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收)
