# rich-text 没有在真实中文输入法候选窗下验证

模块：rich-text

## 来龙去脉

`EntityInputHandler` 的协议测试用 GPUI `TestInput` 驱动组合、提交与取消，能证明 UTF-16 范围、组合态只改显示和一步撤销，但不能证明平台候选窗的位置与生命周期。规格要求在 macOS 系统简体拼音、Windows 微软拼音和 Linux IBus/Fcitx5 的真实窗口中输入中文并观察候选窗。当前没有这些记录；旧版 `master:packages/ext/md/src/index.vue` 的 Tiptap 运行在 WebView 中，候选窗由浏览器处理，不能作为新版基线。

## 当前缺口

- 候选窗是否紧贴组合文本下方、组合过程中是否随光标移动，没有三平台记录。
- `replace_and_mark_text_in_range` 与 `bounds_for_range` 在真实输入法下的调用顺序和返回范围没有观察。
- 按 Esc 取消、选第一个候选、提交后一次撤销的完整链路没有人工验证。

## 影响

中文用户可能看到候选窗漂移或在错误位置弹出，组合文本被误提交或无法取消。问题不损坏文档，但直接影响中文输入体验。

## 建议下一步

1. 按 [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收) 的 M1–M3 在 macOS、Windows、Linux 运行 `cargo run -p rich-text --example editor`。
2. 输入 `zhongwen`，记录候选窗与组合文本的垂直/水平偏移、选择候选后的文本、Mod+Z 次数、Esc 取消后的标题状态。
3. 收口条件：三平台记录齐全；偏移超过一行或取消/撤销失败时，修复 `bounds_for_range`、`marked_text_range` 或组合提交路径并重跑 `cargo test -p rich-text --test ime`。

## 相关

- [rich-text 模块规格 › IME、布局与可访问性](../docs/migration/modules/rich-text.md#ime布局与可访问性)
- [rich-text 施工单任务 8](../docs/migration/tasks/rich-text.md#任务-8输入法)
- [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收)
