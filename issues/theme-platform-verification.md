# theme 只在 macOS 人工查看过，Windows 与 Linux 的窗口和系统外观未验收

模块：theme

## 来龙去脉

`theme` 的视觉结果依赖 GPUI Kit 在实际窗口中的字体、系统外观与 GPU 渲染。自动化测试只验证令牌数值、对比度、serde 与 `AppTheme` 到 Kit `Theme` 的字段映射；`examples/gallery.rs` 的人工检查清单覆盖两种风格、三套调色板、明暗模式与跟随系统。当前只在 macOS 上运行过示例，Windows 与 Linux 的窗口外观、字体回退和系统外观通知没有记录。旧版 `master:apps/web/src/main.ts` 与 `apps/web/src/lib/appearance.ts` 使用浏览器 `prefers-color-scheme`，不能代表 GPUI 在 Windows/Linux 上的行为。

## 当前缺口

- Windows 与 Linux 没有运行 `cargo run -p theme --example gallery`，未检查 2 风格 × 3 调色板 × Light/Dark 共 12 组的窗口效果。
- Linux 桌面环境是否通过门户报告窗口外观、`System` 是否随系统设置切换，没有实测。
- Kit 组件的字体、圆角、焦点环与自绘区域在 Windows/Linux 上的一致性没有截图或记录。

## 影响

Windows/Linux 用户可能看到与 macOS 不同的间距、字体或 Kit 组件配色；`System` 模式可能不跟随系统外观。问题不会破坏用户数据，但属于可见的界面缺陷。

## 建议下一步

1. 在 Windows 11 与 Linux（X11；有 Wayland 会话时各一次）运行 `cargo build -p theme --locked --example gallery` 和 `cargo run -p theme --example gallery`。
2. 按 [theme 施工单 T10](../docs/migration/tasks/theme.md#t10-示例窗口) 的人工检查表逐项记录，包含平台、桌面环境、显示缩放和截图。
3. 收口条件：三平台记录表齐全，12 组组合、Precision/Tactile 差异、`System` 切换与强调色覆盖均通过；失败项修复后重跑 `cargo test -p theme --locked` 与示例。

## 相关

- [theme 模块规格](../docs/migration/modules/theme.md)
- [theme 施工单](../docs/migration/tasks/theme.md#t10-示例窗口)
- [示例](../library/theme/examples/gallery.rs)
