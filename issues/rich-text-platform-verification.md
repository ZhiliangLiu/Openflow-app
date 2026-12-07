# rich-text 的 Windows 与 Linux 真实窗口、输入法和高 DPI 未验收

模块：rich-text

## 来龙去脉

`rich-text` 的输入法协议、编辑会话、表格与事件由 GPUI 测试窗口验证，但真实平台的输入法框架、候选窗、键位与显示缩放只能在桌面会话中检查。旧版 Tiptap 编辑器运行在 WebView 中，`master:packages/ext/md/src/index.vue` 与 `master:packages/nodes/textNode/src/markdownEditor.vue` 的行为不能直接代表 GPUI。当前只在 macOS 上运行示例，Windows 与 Linux 未记录。

## 当前缺口

- Windows 11 与 Linux（X11 + IBus/Fcitx5）没有运行 `cargo run -p rich-text --example editor`，未验证微软拼音、IBus `libpinyin`、Fcitx5 `pinyin` 的组合、提交、取消与撤销。
- 显示缩放 200%（Windows 150%/200%、Linux `GDK_SCALE=2`）下光标、选区矩形与候选窗是否对齐没有记录。
- 三平台快捷键（`Mod` 在 macOS 为 Cmd、其他平台为 Ctrl）与剪贴板行为没有实测。

## 影响

Windows/Linux 用户可能无法输入中文、候选窗错位、撤销步数不符或高 DPI 下光标偏移。问题不破坏文档，但会阻塞中文编辑。

## 建议下一步

1. 按 [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收) 的 M2、M3、M4 在 Windows 与 Linux 运行示例并记录。
2. 每个平台记录输入法、显示缩放、候选窗与组合文本的偏移、撤销次数和取消后的标题状态。
3. 收口条件：M2–M4 记录齐全；发现问题时在同一修复中补齐并重跑 `cargo test -p rich-text` 与 `cargo clippy -p rich-text --all-targets -- --deny warnings`。

## 相关

- [rich-text 模块规格](../docs/migration/modules/rich-text.md)
- [rich-text 施工单任务 12](../docs/migration/tasks/rich-text.md#任务-12示例人工验收与最终验收)
- [编辑器示例](../library/rich-text/examples/editor.rs)
