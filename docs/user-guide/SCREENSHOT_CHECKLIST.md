# Openflow 产品使用说明截图清单

本清单覆盖 `docs/user-guide/` 中英文双语产品使用说明的全部 **40 组截图**（英文版 `en/` 40 张 + 简体中文版 `zh-CN/` 40 张，共 **80 张 PNG**）。

- **全部 40 组均可由 `ui_snapshot` 无头生成**。原先需要实机交互的 7 组（Assistant、Templates、Creative Studio、Pose Studio）现在都有对应的 opt-in 路由，必须显式写进 `--routes`。
- **统一规范**：宽度 `1280`，默认浅色模式（`--modes light`）；默认高度 `800`。三组例外由路由自身覆盖高度：
  - `settings-appearance-full` → `1280x1400`
  - `creative-studio-lightbox` → `1280x1600`
  - `pose-studio-inspector` → `1280x1600`
- `--out` 为必填参数；输出目录结构为 `<out>/<locale>/<mode>/<slug>.png`，浮层为 `<out>/<locale>/<mode>/overlay-<slug>.png`。
- 画面中不得出现真实 API Key、个人隐私路径或敏感凭据。
- 截图必须在最终统一 build/test 通过、所有 UI 单元合入后再生成，避免截到旧控件。

## 一、40 组截图与 `ui_snapshot` 参数

单张路由截图使用：

```bash
cargo run -p ui --example ui_snapshot -- \
  --out target/user-guide-snapshots \
  --routes <route-slug> \
  --overlays none \
  --locale en \
  --modes light \
  --size 1280x800
```

单张浮层截图使用：

```bash
cargo run -p ui --example ui_snapshot -- \
  --out target/user-guide-snapshots \
  --routes none \
  --overlays <overlay-slug> \
  --locale en \
  --modes light \
  --size 1280x800
```

| # | 截图 ID | 章节 | 类型 / 参数 | 画面内容 |
| :--- | :--- | :--- | :--- | :--- |
| 1 | `welcome-wizard` | `01-getting-started.md` | route `welcome` | 全窗口首次运行向导（Welcome 路由不再显示侧栏）：Welcome to Openflow 标题、语言选择、文本模型设置提示、创建/打开项目动作。 |
| 2 | `home-overview` | `01-getting-started.md` | route `home` | Home 页：左侧栏（搜索触发框、页脚分隔线）、中央 composer（项目/文本模型选择器）、四张 Quick start 卡片、Continue creating、Get started checklist、任务队列、Assistant activity。 |
| 3 | `projects-directory` | `02-projects-and-workspace.md` | route `projects` | Projects 目录：搜索、All / Current project 过滤、Last opened / Name 排序、Grid/List 切换、统一响应式项目网格、header 计数 pill、只拼接可用字段的元数据、锚定的卡片操作。 |
| 4 | `new-project-dialog` | `02-projects-and-workspace.md` | overlay `new-project` | New project 对话框：Project name、Description、Choose folder、Creative defaults（Aspect ratio / Resolution / Frame rate / Content language，使用默认尺寸的整宽 SegmentedControl）、Default models。 |
| 5 | `legacy-migration-dialog` | `02-projects-and-workspace.md` | overlay `legacy-migration` | Legacy project migration 对话框：旧画布数量、源目录只读保留说明、Migrate with AI。 |
| 6 | `workspace-overview` | `02-projects-and-workspace.md` | route `workspace` | Workspace 主视图：Titlebar（搜索、无边框保存徽章、Share、Run、`More` 菜单；Version history / Trash / Creative Studio 收在 `More` 内，不再有单独 History 按钮）、Canvas/Document/Split 分段控件、Tab bar、左面板、中央画布/文档、右面板（Inspector/Assistant）、状态栏。 |
| 7 | `workspace-version-history` | `02-projects-and-workspace.md` | overlay `workspace-version-history` | Version history 抽屉：overlay 只显示一层 `Version history` 标题；检查点输入 + 带标签的 Create checkpoint 按钮；双行检查点条目（标题 + HEAD 徽章 + 作者/时间/短哈希）；变更摘要 pills、受影响文件容器、diff 与底部的 Restore project。 |
| 8 | `workspace-trash` | `02-projects-and-workspace.md` | overlay `workspace-trash` | Trash 抽屉：overlay 只显示一层 `Trash` 标题；条目计数/总大小摘要位于 purge 动作上方；按资源类型显示的图标；双行条目（路径/原因/大小/剩余天数）；Restore 与紧凑 purge 子工具栏。 |
| 9 | `semantic-library` | `03-semantic-library-and-entities.md` | route `semantic-library` | Library 左面板：按实测宽度 2–3 列的虚拟化网格、搜索框、单行换行的筛选 chips、New entity / Import image、固定高度卡片与奇数行 spacer（不拉伸）。 |
| 10 | `semantic-inspector` | `03-semantic-library-and-entities.md` | route `semantic-inspector` | Workspace 右面板 Inspector：surface.panel、项目 ID 折叠 Disclosure、分区/类目 Tag、provider/model 子标签、按类型的参数控件、提示词 focus ring、仅生成节点显示的 Locate on canvas。 |
| 11 | `semantic-canvas` | `04-canvas-and-generation.md` | route `semantic-canvas` | Semantic Canvas：无全宽画布 header；左上浮动 Add node 工具条；实体引用卡与生成节点（类目色条、单一边框）；Input/Prompt Bezier 边；左/下角唯一实时缩放；圆角浮动 MiniMap；底部紧凑单行 Run Bar。 |
| 12 | `canvas-add-node-menu` | `04-canvas-and-generation.md` | overlay `canvas-add-node-menu` | Add node 菜单：内容自适应宽度；实体/Reference/Media/Note/Group/Previz 卡与 Text/Image/Video/Audio 生成节点；安全动作在前。 |
| 13 | `semantic-generation` | `04-canvas-and-generation.md` | route `semantic-generation` | 选中生成节点的画布：Inspector 中的 generation recipe（typed 参数）、Run Bar 的 plan/gate/outcome 区域限高滚动、Automatic cascade / Step with gate、Candidate takes 条。 |
| 14 | `canvas-context-menu` | `04-canvas-and-generation.md` | overlay `canvas-context-menu` | 画布右键菜单：内容自适应；Copy address / Arrange / Group 等安全动作在前，Remove 使用 danger 并在最后；无悬挂分隔线。 |
| 15 | `document-editor` | `05-documents-and-scripts.md` | route `document` | 文档编辑器 Rich text 模式：紧凑工具栏（模式在左、动作在右，不再重复文件名；Save 仅 dirty 时出现）、写作面上下 `editor_padding_y`、600 标题、行内引用 pills、storyboard 表格、左侧 Outline。 |
| 16 | `document-reference-picker` | `05-documents-and-scripts.md` | route `document-reference-picker` | 文档编辑器 + caret 处的 `@` 浮层：标题/快捷键提示分层、预览区 hairline 分隔、分类参考、键盘提示栏；浮层在窗口内翻转/夹取。 |
| 17 | `task-center` | `06-ai-assistant-skills-and-templates.md` | overlay `task-center` | Background tasks 浮层：固定 header + 活动数徽章、`Clear completed`、关闭 `×`/Esc；active/recent 分组；紧凑行按钮；亚秒完成显示 `<1s`；内部滚动、浮起阴影。 |
| 18 | `previz-view` | `08-pose-studio-and-previz.md` | route `previz` | Previz 路由：InlineAlert 提示、默认尺寸的 Aspect ratio / Duration 分段控件、场景描述、禁用状态的 Generate 与不可用说明、空预览画布。 |
| 19 | `assets-library` | `09-assets-and-media-viewer.md` | route `assets` | Assets：全高网格/行卡片、无永久虚线画廊边框、frameless drop target、去重且零计数淡化的类型筛选、单一计数、紧凑工具栏与分组、统一缩略图状态、右侧详情面板（A1 Close header）。 |
| 20 | `media-viewer` | `09-assets-and-media-viewer.md` | overlay `media-viewer` | Media viewer：transport 安全留白、等宽时间码、浮层胶囊边框/阴影、统一按钮；顶栏 compare 仅图片、队列上下项；stage 对称留白与柔和阴影；File info 面板。 |
| 21 | `media-viewer-compare` | `09-assets-and-media-viewer.md` | overlay `media-viewer-compare` | Compare images：两侧文件名徽章位于图内、近分隔线淡出；分隔线/手柄方向图标、深色描边、`cursor_col_resize`、宽命中区；对称 stage 留白；顶栏显示双方文件名、队列导航与标准 Exit。 |
| 22 | `settings-text-models` | `10-models-connectors-and-plugins.md` | route `settings-text-models` | Settings > Text models：provider 条、flush 表格（header/内边距/等宽列）、详情卡、三个 footer 动作；没有重复的 header Configure。 |
| 23 | `settings-media-models` | `10-models-connectors-and-plugins.md` | route `settings-media-models` | Settings > Media models：provider/类型筛选（All/Image/Video/Audio）使用 L3 边框 + 2px 轨道，内置 Volcengine 模型、Ready/Setup needed、Balance/Cost reminder、详情面板与唯一 footer Configure。 |
| 24 | `settings-connectors` | `10-models-connectors-and-plugins.md` | route `settings-connectors` | Settings > Connectors：条件化 search credentials、MCP servers 状态、A2A teams、Browser 路径、Web search/fetch、卡片 chrome、dirty 保存、inset 只读摘要；空态使用 Inline EmptyState。 |
| 25 | `settings-add-connector` | `10-models-connectors-and-plugins.md` | overlay `settings-add-connector` | Add connector 对话框：header/body hairline、可折叠 FormSection、Name/Transport、命令或 URL、Arguments/Environment/Headers、Import JSON（textarea 高度 88、等宽字体）。 |
| 26 | `plugins-view` | `10-models-connectors-and-plugins.md` | route `plugins` | Plugins 路由：不可用提示与 Open Connectors 跳转。 |
| 27 | `settings-general` | `11-settings-and-customization.md` | route `settings-general` | Settings > General：Preferences 卡（Language、Appearance mode、Assistant notifications、Expand asset folders）与 Canvas 卡（Connection animation、Connection highlight）；两张卡都有顶部 hairline，末行不重复分隔线。 |
| 28 | `settings-appearance` | `11-settings-and-customization.md` | route `settings-appearance-full`（1280x1400） | Settings > Appearance：三组 ChoiceCard 整宽铺满（风格/配色/外观模式），System 使用左亮右暗双拼预览；强调色包含 Theme default 色点、预设色点、垂直分隔与 100% 真实色的自定义预览；Display and motion 卡完整露出。 |
| 29 | `settings-personalization` | `11-settings-and-customization.md` | route `settings-personalization` | Settings > Personalization：AGENTS.md 指令编辑器与字符计数、Local memory 开关/编辑器、Save memory、Danger zone 删除本地记忆。 |
| 30 | `settings-logs` | `11-settings-and-customization.md` | route `settings-logs-seeded` | Settings > Logs & diagnostics：时间范围、级别筛选、搜索、Export diagnostics、Time/Level/Source/Event 日志表（seeded fixture）。 |
| 31 | `settings-about` | `11-settings-and-customization.md` | route `settings-about` | Settings > About：Openflow Desktop、版本、Apache-2.0、GitHub 链接、数据目录与 Show in Finder；App updates 区域保留 Updates 行分隔线再显示 GitHub/release notes。 |
| 32 | `command-palette` | `12-shortcuts-and-troubleshooting.md` | overlay `command-palette` | Command Palette：圆角 overlay 正确裁切（依赖 Surface inner-clip）；右侧 token Kbd 键帽；footer 分组 `↑↓ / ↵ / Esc`；占位符 `Search projects and commands…` / `搜索项目和命令…`（U+2026）；default-size 行、组间距与底部缓冲。 |
| 33 | `quick-open` | `12-shortcuts-and-troubleshooting.md` | overlay `quick-open` | Quick Open 的 `@` 项目文件模式：画布、Markdown 脚本、项目内资源；Kbd 提示与内容自适应宽度。 |
| 34 | `assistant-panel` | `06-ai-assistant-skills-and-templates.md` | route `assistant-panel` | Workspace 右面板 Assistant：真实对话轮次；`@{}` 引用显示为可读名称（代码跨度保留原文）；默认上下文提及在 pending 托盘、不占用输入缓冲；Outline/Primary 发送态；复制按钮 hover/focus 显现；header 菜单。 |
| 35 | `templates-tab-preview` | `06-ai-assistant-skills-and-templates.md` | route `templates-tab-preview` | 左面板 Templates：筛选条、All/Drafting/Fragment、分组与 scope 徽章；Template preview 抽屉只有一层 overlay 标题，内置模板隐藏刷新与 `builtin://` URI，标题本地化。 |
| 36 | `creative-studio-rough-cut` | `07-creative-studio-workflows.md` | route `creative-studio-rough-cut` | Creative Studio 底部抽屉 Rough-Cut & Animatic Strip：单一 shell/close/border、分组 8 图标工具栏与 tooltip、Video/Animatic/Placeholder 片段、Cut-Point Inspector、镜头数/时长/视频覆盖率、MP4 预览与 NLE 导出；画布按抽屉 inset 让出空间。 |
| 37 | `creative-studio-lightbox` | `07-creative-studio-workflows.md` | route `creative-studio-lightbox`（1280x1600） | Synced Take Triage lightbox：同一抽屉 shell；多候选 take 的 Adopted/Shortlisted/Rejected/Pending；Pin-to-Fix 3×3 网格与选区块；Check Continuity；快捷键 footer。 |
| 38 | `creative-studio-matrix-shoot` | `07-creative-studio-workflows.md` | route `creative-studio-matrix-shoot` | Matrix Shoot 抽屉：sweep 轴、组合网格（可勾选行、等宽金额）、Estimated total / Projected spend 与 budget cap、A3 Warning InlineAlert、sticky footer 的 Dispatch Matrix Shoot（按选中行派发）。 |
| 39 | `creative-studio-audio-first` | `07-creative-studio-workflows.md` | route `creative-studio-audio-first` | Audio-First Timing & SRT：按镜头分组的对白行、Measured/Estimated 徽章、Entity Voice Binding、Generate Scratch WAVs、Export SRT、SRT 预览。 |
| 40 | `pose-studio-inspector` | `08-pose-studio-and-previz.md` | route `pose-studio-inspector`（1280x1600） | 画布选中生成节点 + Inspector 的 3D Pose Studio：带身份徽章的物理人偶、Pose Preset、Mannequin/Depth/OpenPose 切换、Character-to-Mannequin Mapping、XPBD 摘要、Adopt to Image Node。 |

## 二、一键生成 40 组（80 张）

```bash
OUT_DIR=target/user-guide-snapshots
ROUTES='welcome,home,projects,workspace,semantic-library,semantic-inspector,semantic-canvas,semantic-generation,document,document-reference-picker,previz,assets,plugins,settings-text-models,settings-media-models,settings-connectors,settings-general,settings-appearance-full,settings-personalization,settings-logs-seeded,settings-about,assistant-panel,templates-tab-preview,creative-studio-rough-cut,creative-studio-lightbox,creative-studio-matrix-shoot,creative-studio-audio-first,pose-studio-inspector'
OVERLAYS='new-project,legacy-migration,workspace-version-history,workspace-trash,canvas-add-node-menu,canvas-context-menu,task-center,media-viewer,media-viewer-compare,settings-add-connector,command-palette,quick-open'

for LOCALE in en zh-CN; do
  cargo run -p ui --example ui_snapshot -- \
    --out "$OUT_DIR" \
    --routes "$ROUTES" \
    --overlays "$OVERLAYS" \
    --modes light \
    --locale "$LOCALE" \
    --size 1280x800
done
```

`settings-appearance-full`、`creative-studio-lightbox` 与 `pose-studio-inspector` 的更高窗口由路由自带的 `window_height` 覆盖，不需要额外的 `--size`。

## 三、复制到用户指南

```bash
python3 - <<'PY'
import shutil
from pathlib import Path

mapping = {
    "welcome.png": "welcome-wizard.png",
    "home.png": "home-overview.png",
    "projects.png": "projects-directory.png",
    "workspace.png": "workspace-overview.png",
    "semantic-library.png": "semantic-library.png",
    "semantic-inspector.png": "semantic-inspector.png",
    "semantic-canvas.png": "semantic-canvas.png",
    "semantic-generation.png": "semantic-generation.png",
    "document.png": "document-editor.png",
    "document-reference-picker.png": "document-reference-picker.png",
    "previz.png": "previz-view.png",
    "assets.png": "assets-library.png",
    "plugins.png": "plugins-view.png",
    "settings-text-models.png": "settings-text-models.png",
    "settings-media-models.png": "settings-media-models.png",
    "settings-connectors.png": "settings-connectors.png",
    "settings-general.png": "settings-general.png",
    "settings-appearance-full.png": "settings-appearance.png",
    "settings-personalization.png": "settings-personalization.png",
    "settings-logs-seeded.png": "settings-logs.png",
    "settings-about.png": "settings-about.png",
    "assistant-panel.png": "assistant-panel.png",
    "templates-tab-preview.png": "templates-tab-preview.png",
    "creative-studio-rough-cut.png": "creative-studio-rough-cut.png",
    "creative-studio-lightbox.png": "creative-studio-lightbox.png",
    "creative-studio-matrix-shoot.png": "creative-studio-matrix-shoot.png",
    "creative-studio-audio-first.png": "creative-studio-audio-first.png",
    "pose-studio-inspector.png": "pose-studio-inspector.png",
    "overlay-new-project.png": "new-project-dialog.png",
    "overlay-legacy-migration.png": "legacy-migration-dialog.png",
    "overlay-workspace-version-history.png": "workspace-version-history.png",
    "overlay-workspace-trash.png": "workspace-trash.png",
    "overlay-canvas-add-node-menu.png": "canvas-add-node-menu.png",
    "overlay-canvas-context-menu.png": "canvas-context-menu.png",
    "overlay-task-center.png": "task-center.png",
    "overlay-media-viewer.png": "media-viewer.png",
    "overlay-media-viewer-compare.png": "media-viewer-compare.png",
    "overlay-settings-add-connector.png": "settings-add-connector.png",
    "overlay-command-palette.png": "command-palette.png",
    "overlay-quick-open.png": "quick-open.png",
}

for locale in ("en", "zh-CN"):
    src_dir = Path("target/user-guide-snapshots") / locale / "light"
    dst_dir = Path("docs/user-guide/assets/screenshots") / locale
    dst_dir.mkdir(parents=True, exist_ok=True)
    assert len(mapping) == 40, "mapping must cover all 40 screenshot groups"
    for src_name, dst_name in mapping.items():
        src = src_dir / src_name
        assert src.exists(), f"Missing snapshot: {src}"
        shutil.copy2(src, dst_dir / dst_name)
print("Copied all 80 screenshots successfully.")
PY
```

## 四、生成后核对

1. `docs/user-guide/assets/screenshots/en/` 与 `zh-CN/` 各 40 张 PNG，文件名 1:1 对应。
2. 每张截图均为浅色模式；宽度 1280；三组例外分别为 1400/1600/1600。
3. 逐项核对本轮 UI 修复：Welcome 无侧栏；Workspace `More` 菜单；无边框保存徽章；overlay 只有一层标题；History/Trash 双行与底部 Restore；Library 不拉伸；Assets 全高网格；MediaViewer compare 徽章/手柄；Appearance 整宽卡片与 System 双拼；Command Palette 圆角裁切与 Kbd 键帽；TaskCenter 分组；Document caret 浮层；Assistant 可读引用与发送态。
4. 运行链接检查，确认所有 `../assets/screenshots/<locale>/<id>.png` 路径存在、没有死链。
5. 确认没有 API Key、真实用户目录、个人路径或凭据。

## 五、占位符替换规则

如果某章暂时没有 PNG，继续使用 `AGENTS.md` 规定的标准占位块；PNG 就位后，把整个占位 blockquote 替换为：

```markdown
![<alt text>](../assets/screenshots/<locale>/<id>.png)
```

不得留下指向不存在文件的 Markdown 图片链接。
