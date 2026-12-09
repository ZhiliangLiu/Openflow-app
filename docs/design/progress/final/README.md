# 桌面端改版走查图集

本目录收录 Openflow 桌面端每个路由和每个可截取浮层的一张截图，用于对照 [设计规范](../../DESIGN_SPEC.md) 和 `docs/design/figma/` 中的 Figma 画板走查当前界面。截图由 `crates/ui/examples/ui_snapshot.rs` 在隔离的示例项目中生成，用法见 [`crates/ui/README.md`](../../../../crates/ui/README.md)。图片为 2 倍像素密度，主题为 Precision · Graphite。

## 生成方式

路由截图取 1280×800、`zh-CN`，浮层截图取 960×700、`en`，按文件名排序交替使用 light 与 dark。完整矩阵（两种尺寸 × 两种语言 × 两种外观）用下列命令生成：

```sh
for size in 1280x800 960x700; do
  for locale in en zh-CN; do
    cargo run -p ui --example ui_snapshot -- \
      --out target/ui-snapshots/final/$size --locale $locale --size $size
  done
done
```

## 路由

| 路由 | 窗口 | 语言 | 外观 | 图片 |
| --- | --- | --- | --- | --- |
| `assets` | 1280×800 | zh-CN | light | [assets-1280-zh-CN-light.png](assets-1280-zh-CN-light.png) |
| `home` | 1280×800 | zh-CN | dark | [home-1280-zh-CN-dark.png](home-1280-zh-CN-dark.png) |
| `plugins` | 1280×800 | zh-CN | light | [plugins-1280-zh-CN-light.png](plugins-1280-zh-CN-light.png) |
| `projects` | 1280×800 | zh-CN | dark | [projects-1280-zh-CN-dark.png](projects-1280-zh-CN-dark.png) |
| `settings-about` | 1280×800 | zh-CN | light | [settings-about-1280-zh-CN-light.png](settings-about-1280-zh-CN-light.png) |
| `settings-appearance` | 1280×800 | zh-CN | dark | [settings-appearance-1280-zh-CN-dark.png](settings-appearance-1280-zh-CN-dark.png) |
| `settings-connectors` | 1280×800 | zh-CN | light | [settings-connectors-1280-zh-CN-light.png](settings-connectors-1280-zh-CN-light.png) |
| `settings-developer` | 1280×800 | zh-CN | dark | [settings-developer-1280-zh-CN-dark.png](settings-developer-1280-zh-CN-dark.png) |
| `settings-developer-unlocked` | 1280×800 | zh-CN | dark | [settings-developer-unlocked-1280-zh-CN-dark.png](settings-developer-unlocked-1280-zh-CN-dark.png) |
| `settings-general` | 1280×800 | zh-CN | light | [settings-general-1280-zh-CN-light.png](settings-general-1280-zh-CN-light.png) |
| `settings-logs` | 1280×800 | zh-CN | dark | [settings-logs-1280-zh-CN-dark.png](settings-logs-1280-zh-CN-dark.png) |
| `settings-logs-seeded` | 1280×800 | zh-CN | dark | [settings-logs-seeded-1280-zh-CN-dark.png](settings-logs-seeded-1280-zh-CN-dark.png) |
| `settings-media-models` | 1280×800 | zh-CN | light | [settings-media-models-1280-zh-CN-light.png](settings-media-models-1280-zh-CN-light.png) |
| `settings-personalization` | 1280×800 | zh-CN | dark | [settings-personalization-1280-zh-CN-dark.png](settings-personalization-1280-zh-CN-dark.png) |
| `settings-plugins` | 1280×800 | zh-CN | light | [settings-plugins-1280-zh-CN-light.png](settings-plugins-1280-zh-CN-light.png) |
| `settings-text-models` | 1280×800 | zh-CN | dark | [settings-text-models-1280-zh-CN-dark.png](settings-text-models-1280-zh-CN-dark.png) |
| `truman-map` | 1280×800 | zh-CN | light | [truman-map-1280-zh-CN-light.png](truman-map-1280-zh-CN-light.png) |
| `welcome` | 1280×800 | zh-CN | dark | [welcome-1280-zh-CN-dark.png](welcome-1280-zh-CN-dark.png) |
| `workspace` | 1280×800 | zh-CN | light | [workspace-1280-zh-CN-light.png](workspace-1280-zh-CN-light.png) |

`settings-developer` 打开时先弹出进入开发者选项的确认框，截图保留该状态；`settings-developer-unlocked` 以已解锁偏好打开开发者页。`settings-logs` 展示工具预置的日志记录（全部折叠），`settings-logs-seeded` 展开最新一条。

## 浮层

| 浮层 | 窗口 | 语言 | 外观 | 图片 |
| --- | --- | --- | --- | --- |
| `overlay-canvas-add-node-menu` | 960×700 | en | light | [overlay-canvas-add-node-menu-960-en-light.png](overlay-canvas-add-node-menu-960-en-light.png) |
| `overlay-canvas-context-menu` | 960×700 | en | dark | [overlay-canvas-context-menu-960-en-dark.png](overlay-canvas-context-menu-960-en-dark.png) |
| `overlay-canvas-node-context-menu` | 960×700 | en | light | [overlay-canvas-node-context-menu-960-en-light.png](overlay-canvas-node-context-menu-960-en-light.png) |
| `overlay-command-palette` | 960×700 | en | dark | [overlay-command-palette-960-en-dark.png](overlay-command-palette-960-en-dark.png) |
| `overlay-hover-primary-button` | 960×700 | en | light | [overlay-hover-primary-button-960-en-light.png](overlay-hover-primary-button-960-en-light.png) |
| `overlay-new-project` | 960×700 | en | dark | [overlay-new-project-960-en-dark.png](overlay-new-project-960-en-dark.png) |
| `overlay-projects-rename` | 960×700 | en | light | [overlay-projects-rename-960-en-light.png](overlay-projects-rename-960-en-light.png) |
| `overlay-quick-open` | 960×700 | en | dark | [overlay-quick-open-960-en-dark.png](overlay-quick-open-960-en-dark.png) |
| `overlay-settings-add-connector` | 960×700 | en | light | [overlay-settings-add-connector-960-en-light.png](overlay-settings-add-connector-960-en-light.png) |
| `overlay-settings-logs-export` | 960×700 | en | dark | [overlay-settings-logs-export-960-en-dark.png](overlay-settings-logs-export-960-en-dark.png) |
| `overlay-settings-media-configure` | 960×700 | en | light | [overlay-settings-media-configure-960-en-light.png](overlay-settings-media-configure-960-en-light.png) |
| `overlay-settings-media-cost-reminder` | 960×700 | en | light | [overlay-settings-media-cost-reminder-960-en-light.png](overlay-settings-media-cost-reminder-960-en-light.png) |
| `overlay-settings-text-model-editor` | 960×700 | en | light | [overlay-settings-text-model-editor-960-en-light.png](overlay-settings-text-model-editor-960-en-light.png) |
| `overlay-settings-text-provider-editor` | 960×700 | en | dark | [overlay-settings-text-provider-editor-960-en-dark.png](overlay-settings-text-provider-editor-960-en-dark.png) |
| `overlay-workspace-file-delete-confirm` | 960×700 | en | light | [overlay-workspace-file-delete-confirm-960-en-light.png](overlay-workspace-file-delete-confirm-960-en-light.png) |
| `overlay-workspace-file-rename` | 960×700 | en | dark | [overlay-workspace-file-rename-960-en-dark.png](overlay-workspace-file-rename-960-en-dark.png) |
| `overlay-workspace-file-tree-context-menu` | 960×700 | en | light | [overlay-workspace-file-tree-context-menu-960-en-light.png](overlay-workspace-file-tree-context-menu-960-en-light.png) |
| `overlay-workspace-tab-context-menu` | 960×700 | en | dark | [overlay-workspace-tab-context-menu-960-en-dark.png](overlay-workspace-tab-context-menu-960-en-dark.png) |

`overlay-hover-primary-button` 截图时 GPUI 报告的窗口光标为 `PointingHand`。媒体浮层使用截图工具注册的 `Snapshot Media` 夹具供应商，包含 `Snapshot Image` 与 `Snapshot Video` 两个模型。

## 已知差距

| 差距 | 原因 |
| --- | --- |
| `overlay-quick-open` 显示无结果 | 命令面板的文件模式（`@` 前缀）目前不提供任何条目，见 `crates/ui/src/shell/command_palette.rs` 中 `visible_sections`。 |
| 英文计数文案不分单复数，例如 `1 models`、`1 canvases` | `models.count`、`projects.card.canvases`、`assets.count.items` 只有一个英文形式，调用方不区分数量。 |
| 960×700 下首页输入框占位文字被截断而非换行 | Kit `Textarea` 的占位文字单行绘制。 |
| 960×700 下工作区画布只剩约 270 px | AI 侧栏保持固定宽度，窄窗沿用现有折叠和拖拽分栏行为。 |
| 日志记录的事件文案显示为 `log event` | 日志层按隐私白名单保留事件名，未注册的 `message` 字段不落盘；截图使用工具预置记录，时间和类型稳定。 |
| 没有 Agent 历史记录的浮层截图 | `AgentPanel::open_history_sheet` 仍是空实现，工具栏按钮没有对应浮层。 |
| 保存冲突、覆盖、文档冲突、素材查看器、错误通知和关闭确认等浮层没有截图 | 需要注入失败或用户数据，截图工具不覆盖；参见 `crates/ui/README.md` 的 Overlays 一节。 |
