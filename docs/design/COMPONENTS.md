# Openflow 共享组件接口

本文规定 `crates/ui` 共享组件的统一接口约定、每个共享组件的用途与 API、它读取的主题令牌和它替代的现有辅助函数，以及需要新增的主题令牌与它们向 gpui-kit 的投影。何时使用哪个组件见 [交互规范](UX_GUIDELINES.md)，视觉与动效令牌的取值见 [设计语言](DESIGN_LANGUAGE.md)，布局、媒体、通用模式、图标与文案的规则分别见 [页面布局](LAYOUT.md)、[媒体呈现](MEDIA.md)、[通用模式](PATTERNS.md)、[图标与插画](ICONOGRAPHY.md)、[文案与格式](WRITING.md)。

## 接口约定

共享组件遵循 gpui-kit 组件家族的形状：`#[derive(IntoElement)]` 结构体 + `new(...)` + `Sizable` / `Disableable` / `Selectable` 扩展 trait（`gpui-component-0.12.0/src/button/button.rs:259,573,611`）。规则如下，没有例外地适用于 `crate::design` 导出的每个组件。

| 方面 | 规则 |
| --- | --- |
| 位置 | `crates/ui/src/design.rs` 声明模块并重新导出；一个组件或一组紧密相关的组件一个文件，放在 `crates/ui/src/design/`（沿用 `design/toast.rs` 的布局） |
| 形态 | `#[derive(IntoElement)]` 结构体，字段私有，实现 `RenderOnce`。不返回 `Div`、`Stateful<Div>` 或 `AnyElement` 给调用方继续改样式 |
| 构造 | `new(id, 必需内容…)`。交互组件、带动效的组件第一个参数是 `id: impl Into<ElementId>`，由领域 ID 派生（`crates/ui/AGENTS.md` "Stable `ElementId`"）；纯展示组件可省略 id。构造函数不接收 `cx`、`window`、`enabled` |
| 可选内容 | 名词方法：`.label()`、`.title()`、`.description()`、`.icon()`、`.child()` / `.children()`（实现 `ParentElement`） |
| 变体 | 每个组件至多一个变体枚举，命名 `<组件>Variant`，带 `#[default]`；只通过 `.variant(…)` 设置 |
| 尺寸 | 实现 Kit `Sizable`；字段为 `Option<Size>`，未设置时在 `render` 中取 `style.default_size` |
| 禁用 / 选中 | 实现 Kit `Disableable::disabled(bool)`、`Selectable::selected(bool)`。不使用正向 `enabled` 参数 |
| 回调 | 命令：`on_click(impl Fn(&ClickEvent, &mut Window, &mut App) + 'static)`；值：`on_change(impl Fn(&T, &mut Window, &mut App) + 'static)`；其他只允许 `on_confirm`、`on_cancel`。回调以 `Rc<dyn Fn…>` 保存 |
| 主题 | 只在 `render` 内读取 `cx.global::<AppTheme>()`。颜色、圆角、间距、字体、投影、动效全部来自 `AppTheme` 令牌，不写字面量，不在组件外合成状态色 |
| 状态覆层 | `hover` / `active` 只由共享组件设置。GPUI 同一元素只能设置一次 `hover`（`gpui-pre-0.3.15/src/elements/div.rs:866-871`），调用方不得在共享组件外再叠加 |
| 样式透传 | 只有布局容器（`Surface`、`PageScaffold`、`FormSection`）实现 `Styled`，且只用于尺寸、外边距、flex；不得用来覆盖颜色 |
| 动效 | 通过 `crate::motion`（见下）读取 `style.motion`，按通道声明减弱动效行为；不直接构造 `Duration` |
| 文案 | 组件接收 `SharedString`，自身不生成可见文案；组件内置文案（如 DialogActions 的"取消"）走 `t!` |
| 可访问性 | 图标按钮、图标型分段项在构造时必须提供可访问名称 |
| 测试 | 状态机、布局计算等逻辑在同一文件 `#[cfg(test)] mod tests` 中单测；视觉用 `ui_snapshot` 验收 |

主题读取的边界（[设计语言 · 已决定](DESIGN_LANGUAGE.md#已决定) #11）：应用代码只从 `AppTheme` 读取语义令牌。`crates/AGENTS.md` 组件设计第 4 条目前写作"经 `cx.theme()` 读取"，在实施阶段修订为本约定。`cx.theme()`（gpui-kit 的 `Theme`）是 `apply_to_kit` 从 `AppTheme` 投影出来的结果，只由 Kit 组件自己读取；应用代码不读 `cx.theme().info`、`cx.theme().muted_foreground` 等 Kit 颜色。

Kit 浮层对象（`Dialog`、`AlertDialog`、`PopupMenu`）由 Root 在每帧通过闭包构建，不能是 `RenderOnce`。它们的共享入口是同样形状的构建器结构体（`AppDialog`、`AppMenuItem`），在 `build` 时转换为 Kit 类型。

### 示例

```rust
#[derive(IntoElement)]
pub struct SegmentedControl<T: Clone + PartialEq + 'static> {
    id: ElementId,
    items: Vec<SegmentedItem<T>>,
    selected: T,
    size: Option<Size>,
    disabled: bool,
    on_change: Option<Rc<dyn Fn(&T, &mut Window, &mut App)>>,
}

impl<T: Clone + PartialEq + 'static> SegmentedControl<T> {
    pub fn new(id: impl Into<ElementId>, selected: T) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected,
            size: None,
            disabled: false,
            on_change: None,
        }
    }

    pub fn item(mut self, item: SegmentedItem<T>) -> Self {
        self.items.push(item);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Sizable for SegmentedControl<T> {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl<T: Clone + PartialEq + 'static> Disableable for SegmentedControl<T> {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let index = self
            .items
            .iter()
            .position(|item| item.value == self.selected)
            .unwrap_or_default() as f32;
        let indicator = motion::spring(
            (self.id.clone(), "indicator"),
            index,
            MotionSpring::Move,
            window,
            cx,
        );
        segmented_track(&theme, size, self.disabled)
            .id(self.id)
            .child(segmented_indicator(&theme, size, indicator, self.items.len()))
            .children(self.items.into_iter().map(|item| {
                segmented_segment(&theme, size, item, &self.selected, self.on_change.clone())
            }))
    }
}
```

调用面：

```rust
SegmentedControl::new("projects-view", self.view)
    .item(SegmentedItem::icon(ProjectView::Grid, IconName::LayoutGrid, t!("projects.view.grid")))
    .item(SegmentedItem::icon(ProjectView::List, IconName::List, t!("projects.view.list")))
    .small()
    .on_change(cx.listener(|this, view, _, cx| this.set_view(*view, cx)))
```

### `crate::motion`

`crates/ui/src/motion.rs` 是共享组件访问动效令牌的唯一入口，取代现有 `MotionPolicy` / `MotionDuration`（`crates/ui/src/motion.rs:3-40`）。

| API | 行为 |
| --- | --- |
| `enum MotionDuration { Instant, Fast, Normal, Emphasis, Slow }` | 映射 `style.motion.*` |
| `enum MotionEasing { Enter, Exit, Move, Linear }` | 映射 `style.motion.easing_*` |
| `enum MotionChannel { Spatial, Opacity }` | `Spatial` → `ReducedMotion::Finish`；`Opacity` → `ReducedMotion::Continue` 且时长封顶 `motion.fast`（`gpui-base-0.12.0/src/motion.rs:108-114`） |
| `fn transition_policy(duration, easing, channel, cx) -> Transition` | 构造 `gpui_kit::base::motion::Transition` |
| `fn transition<T: Interpolate + PartialEq + 'static>(id, target: T, duration, easing, channel, window, cx) -> T` | 包装 `gpui_kit::base::motion::transition` |
| `enum MotionSpring { Control, Move }`、`fn spring(id, target: f32, spring, window, cx) -> f32` | 包装 `gpui_kit::base::motion::spring` |
| `fn stagger_delay(index: usize, cx) -> Duration` | `min(index, stagger_max_items − 1) × stagger_step` |
| `fn allows_ambient(cx) -> bool` | `!cx.reduce_motion()` 且窗口处于活动状态 |
| `fn mix(theme, from: Hsla, to: Hsla, factor: f32) -> Hsla` | 状态色过渡：按 0–1 系数在 sRGB 合成，避免直接插值带色相差的 `Hsla` |

## 共享组件

每个组件列出读取的令牌、状态与动效、以及收敛的现有代码。被替代的函数在迁移完成后删除。

### 表面与布局

#### Surface

| 项 | 内容 |
| --- | --- |
| 用途 | 一切卡片、内嵌区、浮动工具条、浮层外框 |
| API | `Surface::new().variant(SurfaceVariant::{Card, Inset, Raised, Floating, Overlay})` + `.interactive(id)`（返回 `InteractiveSurface`，支持 `on_click`、`Selectable`、`Disableable`）+ `ParentElement` + `Styled`（仅布局） |
| 令牌 | `surface.panel/sunken/raised`、`border.default`、`border.strong()`、`radius.card` / `radius.md` / `radius.overlay`、`shadow(Elevation::{Node, Popover, Overlay})`、`floating_shadow()`、`style.space.panel_padding` |
| 状态 | Interactive：悬停 `border.strong` + Node 投影；按下 `state.pressed`；选中 2 px `accent.default` 描边；焦点外扩焦点环 |
| 替代 | `design.rs:438` `settings_card`、`design.rs:544` `raised_surface`、`agent/cards.rs:137` `status_card`、`home/projects.rs:734` 卡体与 `:691` `project_card_button`、`home/assets.rs:1102` 卡体、`shell/command_palette.rs:890-905` 面板外框、`canvas/panel.rs:829` 工具条与 `:928` 缩放条外框、`canvas/panel.rs:1535` 添加节点面板外框、`home/home.rs:1040-1056` 提示卡 |

#### PageScaffold

| 项 | 内容 |
| --- | --- |
| 用途 | 首页之外所有路由页的骨架：页头、可选工具行、内容列、可选页脚 |
| API | `PageScaffold::new(id).title(…).count(…).description(…).back(label, on_click).actions(…).toolbar(…).width(PageWidth::{Reading, Wide, Browse, Full}).child(…)`；E3 页面用 `.hero(HeroHeader)` 取代标准页头 |
| 令牌 | `style.layout.page_padding_*`、`reading_width`、`wide_width`、`section_gap`；`TypographyRole::PageTitle`、`Body` |
| 规则 | 页头按钮与标题垂直居中；页头动作的右缘与内容列右缘对齐；内容区纵向滚动，页头不随滚动；页脚提示贴内容区底部 |
| 替代 | `settings.rs:24` `page_header`、`settings.rs:22` `SETTINGS_COLUMN_MAX_WIDTH`、`home/home.rs:1490`、`home/projects.rs:1191`、`home/plugins.rs:36`、`home/assets.rs:1612`、`settings/shell_and_general.rs:1699` 的页面内距与宽度 |

#### SectionHeader

| 项 | 内容 |
| --- | --- |
| 用途 | 卡片头、页面区块标题（"快速开始""继续创作"）、表单分组标题 |
| API | `SectionHeader::new(title).description(…).trailing(…)` |
| 令牌 | `TypographyRole::SectionTitle`、`Body`；`text.primary/secondary` |
| 替代 | `settings.rs:54` `card_header`；首页、AI 面板、文档头部各自手写的区块标题 |

#### FloatingToolbar

| 项 | 内容 |
| --- | --- |
| 用途 | 画布工具条、缩放条、RunBar、素材查看器工具条 |
| API | `FloatingToolbar::new(id).child(…)`；分组用 `ToolbarSeparator` |
| 令牌 | `Surface` Floating 变体；`size_metrics(size).button_height`；`style.space.control_gap` |
| 替代 | `canvas/panel.rs:829`、`:928`；`canvas/panel.rs:1695` `tool_button` 改用 `IconButton`；`home/asset_viewer.rs` 的 `toolbar_button` |

#### HeroHeader

| 项 | 内容 |
| --- | --- |
| 用途 | E3 页面的英雄区：首页问候、欢迎页首步、空项目 |
| API | `HeroHeader::new(id, title).subtitle(…).art(Option<GenerativeArt>).wash(bool).child(…)`（`child` 放输入框或主操作） |
| 令牌 | `TypographyRole::Display` 或 `Hero`；`hero_wash()`；Short 高度下标题降为 `PageTitle`（[页面布局 · 高度分级](LAYOUT.md#高度分级)） |
| 规则 | 每屏一个；计入表现元素预算（[设计语言 · 表现力分级](DESIGN_LANGUAGE.md#表现力分级)）；首次揭示动效只在本次会话第一次出现时播放 |
| 替代 | `home/home.rs` 问候区、`home/welcome.rs` 标题区 |

#### FilterBar 与 SelectionBar

| 项 | 内容 |
| --- | --- |
| 用途 | 浏览页页头下的搜索、筛选、排序、视图切换；多选时替换为批量操作条 |
| API | `FilterBar::new(id).search(SearchField).filters(…).sort(…).view(SegmentedControl).active_tags(Vec<Tag>, on_clear)`；`SelectionBar::new(id, count).on_clear(…).actions(…).danger(…)` |
| 令牌 | 高 40 / 48；`style.space.control_gap`；Tag 行间距 8 |
| 规则 | [页面布局 · 工具栏](LAYOUT.md#工具栏)、[通用模式 · 多选与批量操作](PATTERNS.md#多选与批量操作) |
| 替代 | `home/assets.rs:968` `render_toolbar`、`home/projects.rs` 工具行 |

#### AppSplit

| 项 | 内容 |
| --- | --- |
| 用途 | 可调宽分栏：工作区三栏、素材详情栏、画布 / 文档分屏 |
| API | `AppSplit::horizontal(id, state: &Entity<ResizableState>).panel(SplitPanel::new(key).default(px).range(min..max).collapsed(bool).priority(u8))` |
| 行为 | 包装 Kit `h_resizable` / `resizable_panel`（`gpui-base-0.12.0/src/resizable/panel.rs:277-303`）；双击分隔线恢复默认；松手后去抖 500 ms 持久化；空间不足时按 `priority` 让位，主区保底宽度 |
| 逻辑与测试 | 让位计算沿用并泛化 `workspace/workspace.rs:1079` `fit_side_panels`，保留其单测 |
| 替代 | `workspace/workspace.rs:1009-1060` 的列组装 |

#### OverlayPanel

| 项 | 内容 |
| --- | --- |
| 用途 | Compact 下手动打开被让位收起的侧面板、素材详情栏 |
| API | `OverlayPanel::new(id, side: Side).width(px).on_dismiss(…).child(…)` |
| 令牌 | `surface.panel`、`Elevation::Popover`、`floating_shadow()`；进出 `motion.normal` 沿侧边位移 `distance_medium` |
| 规则 | 不推挤主区；Esc 或点击主区收回；焦点进入面板，收回后回到触发处 |

#### ScrollRegion

| 项 | 内容 |
| --- | --- |
| 用途 | 页面与面板的主滚动容器：滚动后在固定页头下显示发丝线，在固定页脚上显示分隔线，保存与恢复滚动位置 |
| API | `ScrollRegion::new(id).restore_key(…).header_edge(bool).footer_edge(bool).child(…)` |
| 令牌 | `border.hairline`、`border.subtle` |

#### FeatureRow 与 HorizontalScroller

| 项 | 内容 |
| --- | --- |
| 用途 | 打破默认网格的特色行（一大四小）与横向滚动行 |
| API | `FeatureRow::new(id).feature(…).items(Vec<…>)`；`HorizontalScroller::new(id).item_width(px).children(…)` |
| 实现 | `grid_cols(4)` + `col_span(2)` / `row_span(2)`（`gpui-pre-0.3.15/src/styled.rs:752`、`:836`、`:878`）；横向行左右 24 宽渐隐遮罩（线性渐变到 `surface.canvas`） |
| 规则 | 出现条件见 [页面布局 · 打破默认网格](LAYOUT.md#打破默认网格)；Compact 下 FeatureRow 退化为规则网格 |

### 按钮与控件

按钮直接使用 Kit `Button`（`Button::new(id).primary()` / `.outline()` / `.ghost()` / `.danger()` / `.danger().outline()` / `.link()`），外观由 `apply_to_kit` 决定，不再有包装函数。禁用使用 `Disableable::disabled`，不再叠加 `opacity(disabled_opacity)`。

#### IconButton

| 项 | 内容 |
| --- | --- |
| 用途 | 纯图标按钮：工具栏、行尾操作、关闭 |
| API | `IconButton::new(id, icon: IconName, label: SharedString)`，`.variant(IconButtonVariant::{Ghost, Outline})`、`.selected()`、`.shortcut(&dyn Action)`、`.confirming(IconName)`（图标确认模式）、`on_click` |
| 令牌 | `size_metrics(size).button_height` / `icon`；状态覆层见交互规范 |
| 动效 | 图标确认：`Icon::transform` 缩放 + 不透明度，`motion.fast`，`motion.confirm_hold` 后复位 |
| 替代 | `design.rs:59` `icon_button`、`design.rs:296` `clickable`（删除，光标改为默认箭头）、`canvas/panel.rs:1695` `tool_button` |

#### MultiStateButton

| 项 | 内容 |
| --- | --- |
| 用途 | 一个按钮承载 空闲 → 进行中 → 完成 / 失败 |
| API | `MultiStateButton::new(id, state: ActionState)`；`ActionState::{Idle, Running { progress: Option<f32> }, Done, Failed}`；`.label(ActionState, SharedString)`、`.variant(ButtonVariant)`、`on_click`（空闲时触发动作，进行中触发取消） |
| 令牌 | Kit 按钮令牌；`motion.emphasis`、`motion.fast`、`motion.confirm_hold` |
| 逻辑与测试 | 状态迁移表与"完成后复位"计时纯函数化并单测：重复点击不叠加计时；失败回到空闲宽度并保留失败文案 |
| 替代 | RunBar 运行按钮、AI Composer 发送按钮、导出诊断包按钮、"获取模型"按钮中各自的 loading 处理；`design.rs:38` `button_state` |

#### HoldToConfirmButton

| 项 | 内容 |
| --- | --- |
| 用途 | 可撤销的批量破坏性操作 |
| API | `HoldToConfirmButton::new(id, label)`，`on_confirm`、`on_cancel` |
| 令牌 | `status.danger`、`danger_surface()`、`motion.hold`、`spring_control`、`motion.confirm_hold` |
| 逻辑与测试 | `HoldProgress` 状态机（按下时间、松手、Esc、失焦）单测：满 `motion.hold` 才触发且只触发一次；提前松手不触发；减弱动效下同样需要按满时长 |

#### SegmentedControl

| 项 | 内容 |
| --- | --- |
| 用途 | 2–4 个互斥选项；视图切换 |
| API | 见上文示例；`SegmentedItem::text(value, label)`、`SegmentedItem::icon(value, icon, label)` |
| 令牌 | 轨道 `surface.sunken` + 1 px `border.hairline()`；选中项 `surface.raised` + `Elevation::Control` + `text.primary` 500；未选中 `text.secondary`；`radius.md` / `radius.sm`；`size_metrics(size).tab_height` |
| 动效 | 项等宽时选中块位置 `spring_move`；非等宽时即时 |
| 替代 | `settings.rs:115` `segmented`、`home/home.rs:1240` 活动分段、`workspace/workspace.rs:924` 模式分段、`home/projects.rs:648` 视图切换 |

#### SearchField

| 项 | 内容 |
| --- | --- |
| 用途 | 页面工具行、面板过滤、菜单内搜索 |
| API | `SearchField::new(&Entity<InputState>)`，`.placeholder()`、`Sizable` |
| 令牌 | Kit Input + 前置 `IconName::Search`；高度与同排控件同档 |
| 替代 | `home/projects.rs` 筛选行搜索、`home/assets.rs:968` 搜索、`workspace/file_tree.rs` 过滤框、`canvas/panel.rs` 添加节点搜索 |

#### Field、FieldRow、FormSection、SettingRow

| 组件 | API | 规则 |
| --- | --- | --- |
| `Field` | `Field::new(label).description(…).error(Option<SharedString>).required().child(control)` | 上置标签 `FieldLabel`，间距 6；说明与错误在下方 4；错误时文字 `status.danger` |
| `FieldRow` | `FieldRow::new().child(Field…)` | 成对短字段等分并排，间距 12 |
| `FormSection` | `FormSection::new(id).title(…).description(…).collapsible(bool).child(…)` | 组间 20；可折叠时为"高级"分组，用展开收起模式 |
| `SettingRow` | `SettingRow::new(title).description(…).control(…)` | 左标签 + 说明，右控件；行间 `border.hairline()`；窄宽时控件换到下方 |
| `FormActions` | `FormActions::new().secondary(…).primary(…).leading(…)` | 卡片底部右对齐，`leading` 放危险动作 |

令牌：`TypographyRole::FieldLabel`、`Caption`、`Body`；`style.space.section_gap`；`border.hairline()`。替代：`settings.rs:125` `field_label`、`:138` `field`、`:144` `caption`、`:156` `two_column_field`（84 px 左标签列删除）、`:177` `form_actions`、`:253/257` `detail_rows`/`detail_row`、`design.rs:452` `settings_row`、`design.rs:464` `settings_field`、`settings/shell_and_general.rs:128` `setting_row`、`home/assets.rs:1433` 与 `agent/cards.rs:464` 的标签-值行（只读值行用 `Field` + `Body` 文字）。`settings.rs:288` `input_field`、`:306` `textarea_field`、`design.rs:175` `input_style`、`:196` `textarea_style`、`:225` `select_style` 合并为 Kit 控件 + `apply_to_kit` 投影，错误态由 `Field::error` 驱动。

#### ChoiceCard 与 ColorSwatch

| 组件 | 用途 | API | 令牌 |
| --- | --- | --- | --- |
| `ChoiceCard` | 视觉选项：风格（Precision / Tactile）、配色（Graphite / Paper / Tide）、明暗 | `ChoiceCard::new(id, label).preview(impl IntoElement).selected(bool).on_click(…)` | `Surface` Interactive；选中 2 px `accent.default` 描边 + 右上勾选 |
| `ThemePreview` | ChoiceCard 内的微缩界面：侧栏条、卡片、主按钮色块，用目标主题的令牌绘制 | `ThemePreview::new(&AppTheme)`，120 × 80 | 目标主题的 `surface.*`、`accent.default`、`radius.*` |
| `ColorSwatch` | 强调色选择 | `ColorSwatch::new(id, color: Hsla, label).selected(bool).on_click(…)` | 20 px 圆；选中外环 2 px `text.primary` + 2 px 间隙 |

替代：`settings/shell_and_general.rs:642` `render_appearance` 中的文字分段与强调色文字按钮。

### 集合

#### Row

| 项 | 内容 |
| --- | --- |
| 用途 | 所有可交互的列表行：导航项内部、文件树、搜索结果、最近项目、表格行、菜单型列表 |
| API | `Row::new(id).leading(…).child(…).trailing(…).depth(usize).selected(bool).disabled(bool).on_click(…)` |
| 令牌 | `size_metrics(size).list_row_height`；`state.hover/pressed/selected` 经 `state_layer()`；`accent.text`；焦点环内嵌；`radius.sm` |
| 规则 | 行组件是唯一设置 `hover` / `active` 的地方；尾部操作在悬停或焦点时出现，且另有入口 |
| 替代 | `design.rs:262` `list_row`、`design.rs:284` `focusable_row`、`settings.rs:233` `table_row`、`workspace/file_tree.rs:819` `file_row`、`workspace/search.rs:345` `result_row`、`shell/root.rs` 两处手写悬停（`:235-236`、`:330-331`）、`agent/panel.rs:544-545`、`home/home.rs:834-835` 等全部 `.blend(state.*)` 覆层 |

#### NavItem 与 AppSidebar

| 项 | 内容 |
| --- | --- |
| 用途 | 全局侧栏、设置侧栏、工作区文件面板顶部切换 |
| API | `AppSidebar::new(id).collapsed(bool).header(…).footer(…).section(NavSection)`；`NavItem::new(id, icon, label).count(usize).status(StatusTone).selected(bool).on_click(…)` |
| 实现 | 基于 Kit `Sidebar`（`collapsible`、`collapsed`，`gpui-component-0.12.0/src/sidebar/mod.rs:276,282`），宽度令牌 `layout.sidebar_width` / `rail_width` |
| 替代 | `shell/root.rs:1087` 侧栏组装、`settings/shell_and_general.rs:1770-1802` 手写设置侧栏 |

#### SimpleTable

| 项 | 内容 |
| --- | --- |
| 用途 | 设置页中行数有限的表格（供应商与模型、媒体模型、MCP 服务器） |
| API | `SimpleTable::new(id).column(TableColumn::new(key, title).width(ColumnWidth::{Fixed(Pixels), Flex(f32)}).align(…).mono())`，`.row(TableRow::new(row_id).cell(…).selected(bool).on_click(…).expanded(Option<AnyElement>))`，`.empty(EmptyState)` |
| 令牌 | 表头 `surface.sunken` + `Caption` `text.secondary`；行线 `border.hairline()`；`size_metrics(size).table_row_height`；空值 `—` 为 `text.muted` |
| 规则 | 行使用 `Row`；可展开行的 chevron 在行首，展开区按交互规范；超过 200 行改用 Kit `DataTable` |
| 替代 | `settings.rs:204` `table_surface`、`:213` `table_head`、`:225` `table_head_cell`、`:233` `table_row`；`settings/models.rs:1339/2094` 与 `settings/connectors.rs:850` 的列宽常量（`settings/models.rs:26-32`）。日志页继续用 Kit `DataTable`（`settings/logs.rs:932`），行样式经投影统一 |

#### Disclosure

| 项 | 内容 |
| --- | --- |
| 用途 | 可展开的行或卡：日志详情、Agent 工具调用、高级分组、文件夹 |
| API | `Disclosure::new(id).expanded(bool).summary(…).child(…).on_change(…)` |
| 动效 | 展开收起模式：chevron `Icon::rotate` + 内容不透明度 `motion.normal` + 高度 `motion.emphasis` |

#### AppMenuItem

| 项 | 内容 |
| --- | --- |
| 用途 | 所有 DropdownMenu / ContextMenu 的条目 |
| API | `AppMenuItem::new(label).icon(IconName).action(Box<dyn Action>).shortcut_from(FocusHandle).checked(bool).danger().disabled(bool).on_select(…)`；`AppMenu::new().item(…).separator().build(menu: PopupMenu) -> PopupMenu` |
| 规则 | `AppMenu` 在构建时统计是否有任一项带图标，决定整组是否预留图标列；快捷键用 `Shortcut` 角色右对齐；危险项 `status.danger` |
| 替代 | `design.rs:78` `menu_item`、`:82` `danger_menu_item`、`:86` `check_menu_item`、`:98` `menu_action_item`、`:116` `menu_row`、`canvas/panel.rs:1705` `canvas_menu_item`、`workspace/file_tree.rs:903` `file_row_menu` 的条目、`workspace/tabs.rs` 标签菜单条目 |

### 反馈

#### EmptyState

| 项 | 内容 |
| --- | --- |
| 用途 | 首次为空、区域为空、无结果 |
| API | `EmptyState::new(id, icon, title).variant(EmptyStateVariant::{Page, Inline, Compact}).description(…).action(…).art(Option<GenerativeArt>).drop_target(Option<DropZone>)` |
| 令牌 | Page：有 `art` 时以 160 × 120 生成图形代替图标圈，否则图标 32 在 64 px `accent.subtle` 圆中；`SectionTitle` + `Body`，`radius.card`；Inline：图标 16 + `Body`；Compact：单行 `Caption`。高度由父级决定 |
| 规则 | `art` 只允许 E1 以上的页面级空状态（[图标与插画 · 出现位置](ICONOGRAPHY.md#出现位置与尺寸)）；区域内与 E0 页面只用图标 |
| 替代 | `home/projects.rs:578` `render_empty`、`home/plugins.rs:40-75`（含 402 高容器）、`home/assets.rs:1465-1500`、`settings/logs.rs:863`、`workspace/workspace.rs:955,967`、`home/home.rs:1098/1137` 活动栏空文字、`settings/connectors.rs:846/936` 空卡、`settings/models.rs:2200` 详情空状态、`agent/panel.rs` 空会话 |

#### InlineAlert

| 项 | 内容 |
| --- | --- |
| 用途 | 区域级持续情况 |
| API | `InlineAlert::new(id, message).tone(StatusTone::{Info, Success, Warning, Danger}).title(…).detail(external_message).action(Button).dismissible(bool)` |
| 实现 | 基于 Kit `Alert::new(id, message)`（`gpui-component-0.12.0/src/alert.rs:75`） |
| 令牌 | `surface.panel` 底、左侧 3 px `status.*` 色条、`status.*` 图标；`radius.md`；`Body` |
| 替代 | `state/errors.rs` 自绘错误条；`home/plugins.rs` 与 `settings/shell_and_general.rs:1682` 的"暂不可用"文字 |

#### Toast

保留 `crates/ui/src/design/toast.rs` 的 `Toast::{info, success, error}` API（`toast.rs:21-113`）。变化：卡片改为 `Surface` Floating + 左侧 3 px 语气色条；`ToastMotion` 由 `style.motion` 构造（入场 `motion.normal`、退场 `motion.fast`、位移 `distance_short`），不再用 `ToastMotion::sonner()`（`toast.rs:369`，其 400 / 200 ms 见 `gpui-base-0.12.0/src/toast.rs:46-55`）；`AUTO_DISMISS_TIMEOUT` 规则按交互规范分语气。

#### StatusBadge 与 StatusDot

| 项 | 内容 |
| --- | --- |
| 用途 | 运行、保存、连接、日志级别、模型配置状态 |
| API | `StatusDot::new(StatusTone)`；`StatusBadge::new(StatusTone, label).variant(StatusBadgeVariant::{Dot, Soft})`；`StatusTone::{Neutral, Info, Success, Warning, Danger, Running}` |
| 令牌 | 点 6 px；`status.*`；Soft 变体底为语气色 12%；`Tag` 角色；Running 为 `accent.default` 并在 `allows_ambient` 时做 `motion.slow` × 4 周期的不透明度脉冲，空闲窗口停止 |
| 替代 | `home/home.rs:1067`、`shell/root.rs:241`、`settings/connectors.rs:948`、`workspace/workspace.rs:806,1322` 的状态点；`canvas/node_card.rs:470/479` `status_dot`/`status_dot_with`；`home/projects.rs:900` `subtle_tag`；`workspace/workspace.rs:633` 保存徽标；`settings/logs.rs:439` `level_color` |

#### CountBadge

| 项 | 内容 |
| --- | --- |
| 用途 | 需要处理的数量：待核对、失败、运行中任务数 |
| API | `CountBadge::new(count: usize).attention(bool)` |
| 令牌 | 高 16、最小宽 16、左右 4；`Metadata` 10/14；中性底 `state.pressed`，`attention` 时 `accent.default` 底；> 99 显示"99+" |
| 规则 | [通用模式 · 徽标](PATTERNS.md#徽标计数与状态点)；与 StatusDot 不同时出现在同一对象上 |

#### TaskCenter

| 项 | 内容 |
| --- | --- |
| 用途 | 后台任务入口与任务列表；不做通知中心（[已决定 #18](DESIGN_LANGUAGE.md#已决定)） |
| API | `TaskCenterButton::new(id)`（状态栏与侧栏底部）；`TaskCenterPopover`（宽 360）读取 `AppState` 中的任务列表 |
| 行 | 类型图标、名称、来源链接、StageProgress 或已用时、取消 / 重试 / 打开结果 |
| 规则 | [通用模式 · 长任务与队列](PATTERNS.md#长任务与队列) |
| 替代 | `workspace/workspace.rs:1328` 的"N 个任务运行中"文字 |

#### DropZone

| 项 | 内容 |
| --- | --- |
| 用途 | 外部文件与应用内拖放的目标高亮 |
| API | `DropZone::new(id).accepts(Vec<AssetType>).label(…).on_drop_paths(…).on_drop_assets(…).child(…)` |
| 实现 | `drag_over::<ExternalPaths>` + `on_drop`（`home/home.rs:688-691` 现有写法）；外框 `border_dashed`（`gpui-pre-0.3.15/src/styled.rs:500`） |
| 令牌 | 2 px `accent.default` 虚线、`accent.subtle` 底、居中 `Caption` |
| 规则 | [媒体呈现 · 拖放](MEDIA.md#拖放)、[通用模式 · 拖放](PATTERNS.md#拖放) |

#### StageProgress

| 项 | 内容 |
| --- | --- |
| 用途 | 多阶段任务进度 |
| API | `StageProgress::new(id).stages(Vec<SharedString>).current(usize, Option<f32>).failed(Option<usize>)` |
| 逻辑与测试 | 各段填充比例由 `(current, progress, failed)` 计算的纯函数单测 |
| 令牌 | 段高 4、间距 2、`radius.xs`；`accent.default`、`state.pressed`、`status.danger`；`spring_move` |

### 浮层

#### AppDialog 与 DialogActions

| 项 | 内容 |
| --- | --- |
| 用途 | 全部 Dialog 与 AlertDialog |
| API | `AppDialog::new(id).variant(DialogVariant::{Form, Confirm, Destructive}).size(DialogSize::{Small, Medium, Large}).title(…).subtitle(…).child(…).actions(DialogActions::new().cancel(…).primary(…).leading(…)).dirty(bool)`；`window.open_app_dialog(move \|window, cx\| AppDialog::new(…))` |
| 实现 | `Form` 构建 Kit `Dialog`，`Confirm` / `Destructive` 构建 Kit `AlertDialog`；统一设置 `.width(min(档位, 视口 − 2 × overlay_edge_margin))`、`.margin_top(max(48, 视口高 × 0.15))`、`.entrance(DialogEntrance::FadeSlide)`（`gpui-component-0.12.0/src/dialog/dialog.rs:535,560,596`、`alert_dialog.rs:293`）；`dirty` 时 `.overlay_closable(false)` 并在 Esc 时先确认 |
| 令牌 | `surface.raised`、`radius.overlay`、`shadow(Elevation::Overlay)` + `floating_shadow`、`surface.scrim`、`ModalTitle`、`Body`、`layout.dialog_*`；Destructive 的 32 px 图标容器 `danger_surface()` |
| 替代 | `design.rs:359` `dialog_style`、`:365` `dialog_close_button`、`:376` `closable_dialog`、`:387` `alert_dialog_style`、`:393` `dialog_width`、`:399` `dialog_footer`、`:414` `confirm_footer`、`settings.rs:317` `styled_dialog`、`:321` `styled_alert`、`:330` `modal_title`；各处首选宽度字面量 360 / 392 / 420 / 440 / 456 |

### 媒体

全部组件位于 **NEW** `crates/ui/src/design/media/`。规则见 [媒体呈现](MEDIA.md)。

#### MediaFrame

| 项 | 内容 |
| --- | --- |
| 用途 | 一切媒体框：比例、填充方式、中性底、透明棋盘格、加载 / 异常状态、角标 |
| API | `MediaFrame::new(id, source: MediaSource).fit(MediaFit::{Cover, Contain}).aspect(Option<f32>).focal(Option<Point<f32>>).badge(…).state(MediaState)`；`MediaState::{Loading, Ready, Broken, Missing, Unsupported(ext), TooLarge, NoPermission}` |
| 令牌 | `media_backdrop()`、`media_checker()`、`radius.sm`；加载淡入 `motion.fast` |
| 逻辑与测试 | 解码尺寸阶梯、Cover / Contain 目标像素计算、EXIF 方向为纯函数单测 |
| 替代 | `canvas/node_card.rs:433` `thumbnail`、`home/assets.rs:1160-1176` 图区、`home/projects.rs:800-820` 封面图 |

#### MediaCard 与 MediaGrid

| 项 | 内容 |
| --- | --- |
| 用途 | 素材网格、选择器、生成画廊 |
| API | `MediaCard::new(id, entry).density(Density).selected(bool).selection_mode(bool).on_open(…)`；`MediaGrid::new(id, state).view(MediaView::{Grid, Rows, List}).density(Density::{Compact, Standard, Comfortable}).items(…)` |
| 实现 | Grid 与 List 用 `uniform_list`；Rows（等高行）用 `list` + `ListState`（`gpui-pre-0.3.15/src/elements/list.rs:24`、`:313`）；选中、焦点按 ID 保存 |
| 逻辑与测试 | 列数、等高行的分行算法为纯函数单测 |
| 替代 | `home/assets.rs:1052-1188` 网格行与单元格 |

#### MediaViewer 与 CompareView

| 项 | 内容 |
| --- | --- |
| 用途 | 全屏媒体查看与前后对比 |
| API | `MediaViewer::open(items: Vec<MediaItem>, index, origin: Option<Bounds<Pixels>>, window, cx)`；`CompareView::new(id, before, after).mode(CompareMode::{SideBySide, Slider})` |
| 行为 | 打开 / 关闭过渡由查看器自绘移动图像（`origin` → Contain 目标框，`motion.slow`）；缩放、平移、键盘见 [媒体呈现 · 预览与查看器](MEDIA.md#预览与查看器) |
| 逻辑与测试 | 缩放与平移约束、到首尾停止、滑块裁切宽度为纯函数单测 |
| 替代 | `home/asset_viewer.rs` 的 `ImageViewer`、`open_image_viewer`、`open_video_viewer` |

#### GenerationFrame

| 项 | 内容 |
| --- | --- |
| 用途 | AI 生成结果的占位与七种状态 |
| API | `GenerationFrame::new(id, aspect).status(GenerationStatus).elapsed(Duration).progress(Option<f32>).on_cancel(…).on_retry(…)`；`GenerationStatus` 与 `crates/app/src/media_generation.rs:40-48` 一一对应 |
| 令牌 | Kit `Shimmer`；`accent_gradient()` 进度填充；`status.danger_surface`；生成揭示与辉光级庆祝 |

#### VideoPlayer、Waveform、AudioPlayer、MiniPlayer

| 项 | 内容 |
| --- | --- |
| 用途 | 视频与音频的显示、控制和跨页播放（[已决定 #13、#14、#19](DESIGN_LANGUAGE.md#已决定)） |
| API | `VideoPlayer::new(id, source).autoplay_muted(bool).loop_(bool)`；`Waveform::new(id, peaks: Arc<[f32]>).progress(f32).on_seek(…)`；`AudioPlayer::new(id, source)`；`MiniPlayer`（读取全局 `PlaybackState`） |
| 实现 | 只依赖 Openflow 播放接口，不直接调用平台媒体 API（[媒体呈现 · 播放后端](MEDIA.md#播放后端)）；macOS 视频帧用 `surface()`（`gpui-pre-0.3.15/src/elements/surface.rs:36`），Linux 与 Windows 用逐帧 `RenderImage` 并以 `window.drop_image`（`window.rs:5697`）释放旧帧；波形用 `canvas()` + `paint_quad` |
| 位置 | `crates/ui/src/design/media/{video,waveform,audio}.rs`；`PlaybackState` 的归属由播放接口设计任务确定 |

#### AttachmentChip 与 MediaInfo

| 项 | 内容 |
| --- | --- |
| 用途 | 输入框与消息中的附件；详情栏与信息栏的元数据 |
| API | `AttachmentChip::new(id, attachment).on_remove(…)`（图片 56 × 56 缩略图，其他类型图标 + 名称）；`MediaInfo::new(entry).provenance(Option<Provenance>)` |
| 实现 | MediaInfo 基于 Kit `DescriptionList` |
| 替代 | `home/home.rs:718-760` 附件标签；`home/assets.rs:1236` `render_detail_body` 与 `:1433` `detail_row` |

### 表现

#### GenerativeArt

| 项 | 内容 |
| --- | --- |
| 用途 | 项目封面占位、页面级空状态、欢迎页、生成排队占位、全页错误 |
| API | `GenerativeArt::new(seed: u64).tone(ArtTone::{Vivid, Soft, Muted})` + `Styled`（仅尺寸） |
| 渲染 | `canvas()`（`gpui-pre-0.3.15/src/elements/canvas.rs:10`）中用 `PathBuilder`（`path_builder.rs:185`、`:196`）构造 3–5 个形状，`paint_path` 填充线性渐变（`window.rs:5252`）；颜色全部来自 `cover_gradient(seed)`、`category()` 与 `text.muted`；静态 |
| 逻辑与测试 | 种子 → 构图参数为纯函数：同一种子结果稳定、不同种子形状与色相分散、所有坐标在 0–1 内 |
| 规则 | [设计语言 · 生成图形](DESIGN_LANGUAGE.md#生成图形)、[图标与插画 · 插画](ICONOGRAPHY.md#插画) |

#### Celebration

| 项 | 内容 |
| --- | --- |
| 用途 | 创作里程碑的辉光级与粒子级庆祝 |
| API | `Celebration::glow(id)` 包裹目标元素；`Celebration::burst(id, origin)` 在目标上方绘制一次粒子；全局 `CelebrationGate` 负责"每对象一次、10 s 内至多一次" |
| 实现 | 辉光为 `accent_glow()` 外阴影的不透明度动画；粒子为 `canvas()` 内 8 个 `paint_quad`，用 `with_animation`（`gpui-pre-0.3.15/src/elements/animation.rs:98`）驱动一次；减弱动效时只保留辉光不透明度（`ReducedMotion::Continue`） |
| 逻辑与测试 | `CelebrationGate` 的节流与去重单测 |
| 规则 | [设计语言 · 庆祝](DESIGN_LANGUAGE.md#庆祝) |

### 品牌

#### CoverArt

| 项 | 内容 |
| --- | --- |
| 用途 | 项目卡封面：有封面图时显示图片；无封面时显示生成封面 |
| API | `CoverArt::new(project_id: &str, name: SharedString).image(Option<ImageSource>).status(Option<StatusBadge>)` |
| 渲染 | `GenerativeArt::new(hash(project_id)).tone(Soft)` 铺满封面区；左下角项目名首字 28 / 32 600，`text.primary` 70%；右上状态徽标；`radius.card` 上两角。同一项目在项目卡、首页"继续创作"、最近打开中种子相同 |
| 逻辑与测试 | 种子到色相对的映射为纯函数，单测同一 ID 结果稳定、不同 ID 分布到不同色相 |
| 替代 | `home/projects.rs:800-820` 封面区（`:817` 文件夹图标占位） |

#### BrandBackdrop

| 项 | 内容 |
| --- | --- |
| 用途 | 每屏至多一处的品牌氛围：欢迎页、关于页品牌卡、AI 助手空状态 |
| API | `BrandBackdrop::new().child(…)` |
| 渲染 | `hero_wash()` 两层线性渐变 + `canvas.grid` 点阵，点阵不透明度自中心向外线性减弱（自定义 `Element` 绘制，静态，不跟随指针） |

### 基础模块

#### `crate::format`

| 项 | 内容 |
| --- | --- |
| 用途 | 全部数据格式化：数字、百分比、文件大小、尺寸、媒体时长、任务耗时、相对时间、日期、费用、令牌数 |
| API | `format::size(bytes)`、`format::dimensions(w, h)`、`format::media_duration(d)`、`format::elapsed(d)`、`format::relative_time(then, now)`、`format::date(ts, now)`、`format::cost(amount, currency, estimate)`、`format::tokens(n)` |
| 逻辑与测试 | 纯函数；中英两种语言的边界值单测（0、1、999、1000、59 s、60 s、23 h、7 d、跨年） |
| 规则 | [文案与格式 · 数据格式](WRITING.md#数据格式) |
| 替代 | `home/assets.rs:182` `format_size`、`:199` `format_modified`、`home/projects.rs:939` `relative_time` |

#### ConceptIcon

| 项 | 内容 |
| --- | --- |
| 用途 | 概念到图标的唯一映射 |
| API | `crate::design::icons::concept(Concept) -> IconName`；`asset_type(AssetType) -> (IconName, Option<Category>)`；`node_kind(NodeKind) -> (IconName, Category)`；`status(StatusTone) -> IconName` |
| 规则 | [图标与插画 · 概念与图标](ICONOGRAPHY.md#概念与图标) |
| 替代 | `home/assets.rs:165` `asset_type_icon`、`canvas/nodes.rs:25` `NodeKind::icon`、`shell/root.rs:82` `SettingsSection::icon` |

#### `crate::layout`

| 项 | 内容 |
| --- | --- |
| 用途 | 窗口宽度与高度分级 |
| API | `WindowClass::from_width(Pixels) -> {Compact, Regular, Wide, Ultra}`；`HeightClass::from_height(Pixels) -> {Short, Regular}` |
| 规则 | [页面布局 · 窗口尺寸](LAYOUT.md#窗口尺寸)；区域内布局用 `container_query`，不用窗口宽推算 |
| 替代 | `shell/root.rs:130` `NARROW_WINDOW_WIDTH`、`home/assets.rs:39` 与 `home/projects.rs:30` `PAGE_SIDE_INSET` |

## 新增主题令牌

新增令牌全部位于 `library/theme/src/`，不改变配色文件格式（`library/theme/src/registry.rs:192-195` 要求恰好 30 个颜色令牌）。颜色类新增为 `AppTheme` 方法，由现有令牌派生；几何、布局、动效类新增为 `StyleTokens` 字段，Precision 与 Tactile 各一组静态值。

| 位置 | 新增 | 取值 |
| --- | --- | --- |
| `style.rs` `StyleTokens` | `motion: MotionTokens` | [设计语言 · 动效令牌](DESIGN_LANGUAGE.md#动效令牌) |
| `style.rs` | `MotionTokens { instant, fast, normal, emphasis, slow, hold, confirm_hold: Duration; stagger_step: Duration; stagger_max_items: usize; distance_short, distance_medium: Pixels; easing_enter, easing_exit, easing_move: CubicBezier; spring_control, spring_move: SpringTokens }` | `CubicBezier { x1, y1, x2, y2: f32 }` 与 `SpringTokens { response: Duration, damping: f32 }` 为可在 `static` 中构造的普通结构体 |
| `style.rs` `StyleTokens` | `layout: LayoutTokens` | [设计语言 · 间距节奏](DESIGN_LANGUAGE.md#间距节奏) |
| `style.rs` `RadiusTokens` | `overlay`、`card` | Precision 10 / 8，Tactile 16 / 14 |
| `style.rs` `ElevationTokens` | `overlay_blur`、`overlay_y`、`overlay_spread` | Precision 32 / 12 / −8，Tactile 56 / 24 / −12 |
| `style.rs` `TypographyRole` | `Display`、`Body`、`Hero` | 32/40 600；13/20 400；40/48 600 |
| `style.rs` `LayoutTokens` 补充 | `page_padding_x_compact`、`page_padding_top_compact`、`browse_max_width`、`grid_columns`、`grid_gutter`、`grid_gutter_compact`、`canvas_edge_margin` | 32、24、1440、12、24、16、12 / 16（[页面布局](LAYOUT.md)） |
| `app_theme.rs` | `accent_gradient() -> Background` | [设计语言 · 表现工具](DESIGN_LANGUAGE.md#表现工具) |
| `app_theme.rs` | `media_backdrop(MediaBackdrop) -> Background`、`enum MediaBackdrop { Dark, Light, Gray, Checker }`；`media_checker(size: f32) -> Background` | 固定中性值，不随配色变化（[媒体呈现 · 背景](MEDIA.md#背景透明与色彩)）；棋盘格用 `checkerboard`（`gpui-pre-0.3.15/src/color.rs:841`） |

| `app_theme.rs` `Elevation` | `Overlay` | 读 `overlay_*` |
| `app_theme.rs` `AppTheme` | `border_strong()`、`border_hairline()`、`accent_glow()`、`scrim_soft()`、`danger_surface()` | [设计语言 · 派生颜色](DESIGN_LANGUAGE.md#派生颜色) |
| `app_theme.rs` | `category(Category) -> Hsla`、`enum Category { Text, Language, Image, Video, Audio, Tool }` | 同上 |
| `app_theme.rs` | `state_layer(base: Hsla, state: Interaction) -> Hsla`、`enum Interaction { Rest, Hover, Pressed, Selected, SelectedHover }` | 用 `composite_over`（`color.rs:4`）把 `state.*` 合成到基底 |
| `app_theme.rs` | `focus_ring(placement: FocusRingPlacement, gap: Hsla) -> Vec<BoxShadow>`、`enum FocusRingPlacement { Outset, Inset }` | Outset：先一圈 2 px `gap` 色、再一圈 2 px `border.focus`；Inset：一圈 2 px 内阴影 |
| `app_theme.rs` | `floating_shadow(Elevation) -> Vec<BoxShadow>` | `shadow(elevation)`，Dark 模式下无论风格都追加 1 px `effect.highlight` 内高光 |
| `app_theme.rs` | `cover_gradient(seed: u64) -> Background`、`hero_wash() -> [Background; 2]` | [设计语言 · 渐变](DESIGN_LANGUAGE.md#渐变) |

`StyleTokens` 与 `AppTheme` 的新增字段和方法遵循 `crates/AGENTS.md` 的公开类型规则；`MotionTokens`、`LayoutTokens` 标记 `#[non_exhaustive]`。

### 向 gpui-kit 投影

`apply_to_kit`（`library/theme/src/kit.rs:63`）已投影颜色、圆角、字体、`shadow`、`focus_ring`，但没有写 `kit.motion`，Kit 组件因此一直使用 `MotionTokens::default()`（`gpui-component-0.12.0/src/theme/motion.rs:23-44`、`theme/mod.rs:825`）。新增：

| Kit 字段 | 来源 |
| --- | --- |
| `kit.motion.duration_instant` | `motion.instant` |
| `kit.motion.duration_fast` | `motion.fast` |
| `kit.motion.duration_normal` | `motion.normal`（Kit Dialog 入场读它，`dialog.rs:613`） |
| `kit.motion.duration_slow` | `motion.emphasis` |
| `kit.motion.easing_enter` / `easing_exit` / `easing_move` | `Easing::cubic_bezier(…)` 由对应 `CubicBezier` 构造；构造失败时保留 Kit 默认值并记录一次 `warn` |
| `kit.motion.spring_control` / `spring_move` | `Spring::new(response).with_damping(damping)` |
| `kit.motion.distance_short` / `distance_medium` | `distance_* / 16` rems |

`MotionTokens` 是 `#[non_exhaustive]`（`gpui-component-0.12.0/src/theme/motion.rs:7-8`），投影只能逐字段赋值，不能用结构体字面量构造。Kit 的 Switch、Checkbox 读 `motion_tokens().spring_*`（`switch.rs:235`、`checkbox.rs:226`），Dialog、Resizable、GridLayout、InputGroup 读时长与曲线，投影后它们随风格变化。Kit `Sidebar` 的 200 ms 折叠过渡是常量（`sidebar/mod.rs:30`），不受投影影响。

其余颜色投影保持现状（`kit.rs:63-208` 已覆盖 list、table、sidebar、tab、switch、skeleton、ring、selection 等）；派生颜色不需要进入 Kit。
