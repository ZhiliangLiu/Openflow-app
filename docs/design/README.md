# Openflow Design Documentation

This directory is the design specification for the Openflow desktop app. Start with the "Documentation Map" below to learn what each document owns, and look up specific questions in the [Scenario Index](#scenario-index).

## Documentation Map

| Document | What it owns | When to read it |
| --- | --- | --- |
| [Design Language](DESIGN_LANGUAGE.md) | Principles, expressiveness tiers, color and derived colors, gradients, typography roles, material and elevation, corner radius, spacing, motion tokens and patterns, celebration, GPUI feasibility boundaries, decided and open questions | Before defining anything visual or animated |
| [Design Spec](DESIGN_SPEC.md) | The 30 color token values, the geometry and size tables, measured values for every control, Figma comparison | To implement or check the specific numbers of a control |
| [Interaction Guidelines](UX_GUIDELINES.md) | Component selection, overlay layers, notification channels, forms, navigation and sidebars, lists/tables/cards, interaction state matrix, empty / loading / error, keyboard and accessibility, motion placement | To decide which component to use and what it looks like in a given state |
| [Page Layout](LAYOUT.md) | Window size classes, shell regions, eight page archetypes, widths and grid, region spacing, header, toolbars, splits, scrolling and sticky elements, breaking the grid, multi-panel focus | To build a page or panel |
| [Media Presentation](MEDIA.md) | Thumbnails and aspect ratios, sizes, views and density, loading and error states, AI generation states, viewer, video, audio, metadata, selection, drag and drop, background and color, performance | To display any image, video, or audio |
| [Common Patterns](PATTERNS.md) | Search/filter/sort, long lists, multi-select, drag and drop, undo, shortcuts and command palette, context menus, long tasks, AI conversations, text rendering, first run, error categories, file selection, badges and tags, identity, illustrations, charts, canvas interaction, multiple windows, performance budgets | To implement an interaction that recurs across pages |
| [Icons and Illustrations](ICONOGRAPHY.md) | Icon sources and style, sizes, color and state, concept table, type and status icons, adding icons, brand marks, generative illustrations | To place an icon or build an empty state or placeholder graphic |
| [Copy and Formatting](WRITING.md) | Tone, glossary, button / error / empty state / confirmation copy, punctuation, data formats, Chinese-English differences | To write any visible text or format data |
| [Component Interfaces](COMPONENTS.md) | The unified interface of shared components, each component's API and the legacy code it replaces, new theme tokens and their projection to gpui-kit | To confirm which shared component to use before writing code |
| [Screen Goals](SCREENS.md) | Acceptance goals for every route and overlay, archetype and expressiveness placement | To change a specific screen or run screenshot acceptance |
| [Work Plan](WORK_PLAN.md) | Work packages for landing the design, and their acceptance | To schedule work |
| [Review Checklist](REVIEW_CHECKLIST.md) | The item-by-item checklist for reviewing any interface diff, each item linking to the rule it checks; marks machine-checkable items | Code review after every interface change |

Priority between documents: numbers follow the [Design Spec](DESIGN_SPEC.md); rules follow the document that owns the topic, and other documents only reference them. Screenshot acceptance uses `ui_snapshot` (`crates/ui/README.md`), and screen names match the route and overlay slugs.

## Scenario Index

### Pages and Layout

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Create a page and don't know how to lay it out | [Page Layout · Page Archetypes](LAYOUT.md#页面原型) | PageScaffold, HeroHeader |
| Decide the maximum content width of a page | [Page Layout · Content Width and Grid](LAYOUT.md#内容宽度与栅格) | PageScaffold `.width()` |
| Put a title, count, primary action, and filters in the header | [Page Layout · Header Structure](LAYOUT.md#页头结构) | PageScaffold, FilterBar |
| The page deforms in a small window or on an ultra-wide screen | [Page Layout · Window Sizes](LAYOUT.md#窗口尺寸), [Large Screens and Ultra-Wide](LAYOUT.md#大屏与超宽) | `crate::layout`, `container_query` |
| Add a draggable, resizable side panel | [Page Layout · Splits](LAYOUT.md#分栏) | AppSplit, OverlayPanel |
| Whether the header or table header should stick | [Page Layout · Scrolling and Sticky Elements](LAYOUT.md#滚动与吸顶) | ScrollRegion |
| Make one row larger than the other cards | [Page Layout · Breaking the Default Grid](LAYOUT.md#打破默认网格) | FeatureRow |
| How keyboard focus moves between multiple panels | [Page Layout · Multi-Panel Focus](LAYOUT.md#多面板焦点) | — |
| One shortcut means different things in two regions | [Page Layout · Multi-Panel Focus](LAYOUT.md#多面板焦点) | — |
| Build a wizard or first-run flow | [Page Layout · Wizard and Onboarding](LAYOUT.md#h-向导与引导), [Common Patterns · First Run](PATTERNS.md#首次运行与空项目) | HeroHeader |

### Personality and Visuals

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Can this page use gradients, large type, illustrations | [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#表现力分级) | — |
| The page looks exactly like every other page | [Design Language · Preventing Sameness](DESIGN_LANGUAGE.md#防止千篇一律), [Screen Goals · Page Archetypes and Expressiveness](SCREENS.md#页面原型与表现力) | FeatureRow, HeroHeader |
| Too many elements on the page, it feels noisy | [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#表现力分级) (expressive element caps) | — |
| Celebrate a finished generation or the first project | [Design Language · Celebration](DESIGN_LANGUAGE.md#庆祝) | Celebration |
| The project has no cover | [Design Language · Generative Art](DESIGN_LANGUAGE.md#生成图形) | CoverArt, GenerativeArt |
| Choose colors: accent, status, category | [Design Language · Color](DESIGN_LANGUAGE.md#颜色) | `AppTheme` |
| Choose a font size | [Design Language · Typography](DESIGN_LANGUAGE.md#字体), [Design Spec · Typography](DESIGN_SPEC.md#字体) | `TypographyRole` |
| Should a card have a border or shadow | [Design Language · Material and Elevation](DESIGN_LANGUAGE.md#材质与层级) | Surface |
| Add animation | [Design Language · Motion Patterns](DESIGN_LANGUAGE.md#动效模式), [Interaction Guidelines · Motion Placement](UX_GUIDELINES.md#动效落点) | `crate::motion` |
| GPUI cannot do a certain effect | [Design Language · GPUI Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-可行性边界) | — |
| Respect reduce motion | [Design Language · Reduced Motion](DESIGN_LANGUAGE.md#减弱动效) | `crate::motion` |

### Icons and Illustrations

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Pick an icon for a concept | [Icons and Illustrations · Concepts and Icons](ICONOGRAPHY.md#概念与图标) | ConceptIcon |
| How big an icon is and how far it sits from text | [Icons and Illustrations · Sizes and Spacing](ICONOGRAPHY.md#尺寸与间距) | Kit `Icon` |
| What color an icon is and how it changes when selected | [Icons and Illustrations · Color and State](ICONOGRAPHY.md#颜色与状态) | — |
| Is an icon-only control acceptable | [Icons and Illustrations · Usage](ICONOGRAPHY.md#使用方式) | IconButton |
| The icon I need is not in the default Lucide set | [Icons and Illustrations · Adding Icons](ICONOGRAPHY.md#新增图标) | `ExtraIcons` |
| Which icons to use for file types and status | [Icons and Illustrations · Type, File, and Status Icons](ICONOGRAPHY.md#类型文件与状态图标) | ConceptIcon |
| Place the Openflow mark or a vendor logo | [Icons and Illustrations · Brand Marks](ICONOGRAPHY.md#品牌标记) | `logo_mark` |
| Should an empty state have an illustration | [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#插画) | EmptyState `.art()`, GenerativeArt |

### Components and States

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Choose between Tooltip, Popover, Dialog, Toast | [Interaction Guidelines · Component Selection](UX_GUIDELINES.md#组件选择) | — |
| Choose radio, segmented, dropdown, switch | [Interaction Guidelines · Selection Controls](UX_GUIDELINES.md#选择控件) | SegmentedControl |
| Hover, pressed, selected, disabled states of a control | [Interaction Guidelines · Interaction States](UX_GUIDELINES.md#交互状态) | Surface, Row, IconButton |
| Build a form: label position, validation timing, saving | [Interaction Guidelines · Forms](UX_GUIDELINES.md#表单) | Field, FormSection, FormActions |
| Build a modal | [Interaction Guidelines · Dialog Structure](UX_GUIDELINES.md#弹窗结构) | AppDialog |
| Empty, loading, error, success states | [Interaction Guidelines · Empty, Loading, Error, and Success](UX_GUIDELINES.md#空加载错误与成功) | EmptyState, InlineAlert, Skeleton |
| List, table, or cards | [Interaction Guidelines · Lists, Tables, and Cards](UX_GUIDELINES.md#列表表格与卡片) | Row, SimpleTable, Surface |
| Status dots, counts, badges | [Common Patterns · Badges, Counts, and Status Dots](PATTERNS.md#徽标计数与状态点) | StatusDot, StatusBadge, CountBadge |
| Tags, Chips, @ mentions | [Common Patterns · Tags and Chips](PATTERNS.md#标签与-chip) | Kit `Tag` |
| Identity marks for workspaces, projects, providers | [Common Patterns · Identity Marks](PATTERNS.md#身份标识) | — |
| Add a chart | [Common Patterns · Charts](PATTERNS.md#图表) | Kit `chart` |

### Collections and Operations

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Add search, filtering, sorting | [Common Patterns · Search, Filtering, and Sorting](PATTERNS.md#搜索筛选与排序) | FilterBar, SearchField |
| The list has thousands of items | [Common Patterns · Long Lists and Pagination](PATTERNS.md#长列表与分页) | `uniform_list`, `list`, Kit `DataTable` |
| Support multi-select and bulk delete | [Common Patterns · Multi-Selection and Bulk Actions](PATTERNS.md#多选与批量操作) | SelectionBar, HoldToConfirmButton |
| Support drag to reorder or drop in | [Common Patterns · Drag and Drop](PATTERNS.md#拖放), [Media Presentation · Drag and Drop](MEDIA.md#拖放) | DropZone |
| Delete something: confirm or undo | [Interaction Guidelines · Destructive Actions](UX_GUIDELINES.md#破坏性操作), [Common Patterns · Undo and Redo](PATTERNS.md#撤销与重做) | HoldToConfirmButton, Toast, AppDialog |
| What goes in the context menu, in what order | [Common Patterns · Context Menus](PATTERNS.md#右键菜单) | AppMenuItem |
| Add shortcuts, show shortcuts | [Interaction Guidelines · Keyboard and Accessibility](UX_GUIDELINES.md#键盘与无障碍), [Common Patterns · Keyboard Shortcuts and Command Palette](PATTERNS.md#快捷键与命令面板) | Kit `Kbd` |
| Make a new command findable in the command palette | [Common Patterns · Command Palette Entries](PATTERNS.md#命令面板条目) | — |
| Pick a file or folder | [Common Patterns · File and Folder Selection](PATTERNS.md#文件与文件夹选择) | System dialogs, MediaGrid picker |

### Media

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Should a thumbnail be cropped or shown whole | [Media Presentation · Thumbnails and Aspect Ratios](MEDIA.md#缩略图与比例) | MediaFrame |
| How big a thumbnail is in a given scenario | [Media Presentation · Sizes](MEDIA.md#尺寸) | MediaFrame |
| Thumbnails look blurry | [Media Presentation · Sizes](MEDIA.md#尺寸) (decoded size) | MediaFrame |
| Phone photos display sideways | [Media Presentation · Capability Boundaries](MEDIA.md#gpui-能力) (EXIF orientation) | MediaFrame |
| Grid, equal-height rows, or list; density | [Media Presentation · Views and Density](MEDIA.md#视图与密度) | MediaGrid |
| Image not loaded yet / failed to load / file missing | [Media Presentation · Loading](MEDIA.md#加载), [Error States](MEDIA.md#异常状态) | MediaFrame |
| AI is generating, queued, failed | [Media Presentation · AI Generation States](MEDIA.md#ai-生成状态) | GenerationFrame |
| Large preview, zoom, previous/next | [Media Presentation · Preview and Viewer](MEDIA.md#预览与查看器) | MediaViewer |
| Compare two images | [Media Presentation · Compare](MEDIA.md#对比) | CompareView |
| Play video, hover preview, autoplay | [Media Presentation · Video](MEDIA.md#视频) | VideoPlayer |
| Play audio, waveform, keep playing across pages | [Media Presentation · Audio](MEDIA.md#音频) | Waveform, MiniPlayer |
| Choose a decoder library, integrate the platform media stack, decide when to use FFmpeg | [Media Presentation · Playback Backends](MEDIA.md#播放后端) | VideoPlayer, AudioPlayer |
| Show dimensions, duration, model, prompt | [Media Presentation · Metadata](MEDIA.md#元数据) | MediaInfo |
| Transparent images, background color, color accuracy | [Media Presentation · Background, Transparency, and Color](MEDIA.md#背景透明与色彩) | `media_backdrop()` |
| Many images make the app slow | [Media Presentation · Performance](MEDIA.md#性能) | `ThumbnailCache` |
| How attachments appear in the input box | [Media Presentation · Sizes](MEDIA.md#尺寸) | AttachmentChip |

### Tasks, AI, and Errors

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| An operation takes seconds or minutes | [Common Patterns · Long Tasks and Queues](PATTERNS.md#长任务与队列) | MultiStateButton, StageProgress, TaskCenter |
| Cancel, retry, queue | [Common Patterns · Long Tasks and Queues](PATTERNS.md#长任务与队列) | TaskCenter |
| Should a finished task notify | [Common Patterns · Long Tasks and Queues](PATTERNS.md#长任务与队列), [Interaction Guidelines · Notifications](UX_GUIDELINES.md#通知横幅与状态) | Toast |
| Streaming output, thinking, tool calls | [Common Patterns · AI Conversations](PATTERNS.md#ai-对话) | — |
| Show model, usage, cost | [Common Patterns · AI Conversations](PATTERNS.md#ai-对话) | — |
| Provider errors, rate limits, invalid keys | [Common Patterns · Error Categories](PATTERNS.md#错误类别) | InlineAlert |
| Offline, no permission, disk full | [Common Patterns · Error Categories](PATTERNS.md#错误类别) | InlineAlert, ErrorCenter |
| Render Markdown, code blocks, long text | [Common Patterns · Text Rendering](PATTERNS.md#文本渲染) | Kit `TextView` |
| A name is too long and gets truncated | [Common Patterns · Text Rendering](PATTERNS.md#文本渲染) | Tooltip |
| Select, snap, zoom, minimap on the canvas | [Common Patterns · Canvas Interaction](PATTERNS.md#画布交互) | `node_graph` |
| Open a second window | [Common Patterns · Multiple Windows](PATTERNS.md#多窗口) | — |
| Animation or list drops frames | [Common Patterns · Performance Budgets](PATTERNS.md#性能预算) | `crates/ui/src/perf.rs` |

### Copy and Formatting

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Write button text | [Copy and Formatting · Buttons and Actions](WRITING.md#按钮与操作) | — |
| Write an error message | [Copy and Formatting · Error Messages](WRITING.md#错误信息) | InlineAlert |
| Write an empty state | [Copy and Formatting · Empty States](WRITING.md#空状态) | EmptyState |
| Write a delete confirmation | [Copy and Formatting · Confirmation](WRITING.md#确认) | AppDialog, HoldToConfirmButton |
| Not sure what a concept is called | [Copy and Formatting · Terminology](WRITING.md#术语) | — |
| Format sizes, durations, dates, relative time, cost | [Copy and Formatting · Data Formats](WRITING.md#数据格式) | `crate::format` |
| The English button doesn't fit | [Copy and Formatting · Chinese-English Differences and Text Expansion](WRITING.md#中英文差异与文本扩展) | — |
| Should the tone be formal or warm | [Copy and Formatting · Tone](WRITING.md#语气) | — |

### Review and Constraints

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Review an interface change | [Review Checklist](REVIEW_CHECKLIST.md) | — |
| What a coding agent should read before writing interface code | `crates/ui/AGENTS.md`, `.agents/skills/openflow-ui/SKILL.md` | — |
| The style check test fails | [Review Checklist](REVIEW_CHECKLIST.md) (items marked [machine-checked]) | `crates/ui/tests/style_hygiene.rs` |
