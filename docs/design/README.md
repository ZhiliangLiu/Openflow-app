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
| [Work Plan](../migration/design-work-plan.md) | Work packages for landing the design, and their acceptance | To schedule work |
| [Review Checklist](REVIEW_CHECKLIST.md) | The item-by-item checklist for reviewing any interface diff, each item linking to the rule it checks; marks machine-checkable items | Code review after every interface change |
| [Experience Review](UX_CRITIQUE.md) | The opt-in experience review process for a route, overlay, or named flow: evidence capture, assessment dimensions, personas, severity, report template, exclusions | To check whether a screen or flow is understandable and usable beyond rule conformance |

Priority between documents: numbers follow the [Design Spec](DESIGN_SPEC.md); rules follow the document that owns the topic, and other documents only reference them. Screenshot acceptance uses `ui_snapshot` (`crates/ui/README.md`), and screen names match the route and overlay slugs.

## Scenario Index

### Pages and Layout

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Create a page and don't know how to lay it out | [Page Layout · Page Archetypes](LAYOUT.md#page-archetypes) | PageScaffold, HeroHeader |
| Decide the maximum content width of a page | [Page Layout · Content Width and Grid](LAYOUT.md#content-width-and-grid) | PageScaffold `.width()` |
| Put a title, count, primary action, and filters in the header | [Page Layout · Header Structure](LAYOUT.md#header-structure) | PageScaffold, FilterBar |
| The page deforms in a small window or on an ultra-wide screen | [Page Layout · Window Sizes](LAYOUT.md#window-sizes), [Large Screens and Ultra-Wide](LAYOUT.md#large-screens-and-ultra-wide) | `crate::layout`, `container_query` |
| Add a draggable, resizable side panel | [Page Layout · Splits](LAYOUT.md#splits) | AppSplit, OverlayPanel |
| Whether the header or table header should stick | [Page Layout · Scrolling and Sticky Elements](LAYOUT.md#scrolling-and-sticky-elements) | ScrollRegion |
| Make one row larger than the other cards | [Page Layout · Breaking the Default Grid](LAYOUT.md#breaking-the-default-grid) | FeatureRow |
| How keyboard focus moves between multiple panels | [Page Layout · Multi-Panel Focus](LAYOUT.md#multi-panel-focus) | — |
| One shortcut means different things in two regions | [Page Layout · Multi-Panel Focus](LAYOUT.md#multi-panel-focus) | — |
| Build a wizard or first-run flow | [Page Layout · Wizard and Onboarding](LAYOUT.md#h-wizard-and-onboarding), [Common Patterns · First Run](PATTERNS.md#first-run-and-empty-projects) | HeroHeader |

### Personality and Visuals

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Can this page use gradients, large type, illustrations | [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers) | — |
| The page looks exactly like every other page | [Design Language · Preventing Sameness](DESIGN_LANGUAGE.md#preventing-sameness), [Screen Goals · Page Archetypes and Expressiveness](SCREENS.md#page-archetypes-and-expressiveness) | FeatureRow, HeroHeader |
| Too many elements on the page, it feels noisy | [Design Language · Expressiveness Tiers](DESIGN_LANGUAGE.md#expressiveness-tiers) (expressive element caps) | — |
| Celebrate a finished generation or the first project | [Design Language · Celebration](DESIGN_LANGUAGE.md#celebration) | Celebration |
| The project has no cover | [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#illustrations) | CoverArt, GenerativeArt |
| Choose colors: accent, status, category | [Design Language · Color](DESIGN_LANGUAGE.md#color) | `AppTheme` |
| Choose a font size | [Design Language · Typography](DESIGN_LANGUAGE.md#typography), [Design Spec · Typography](DESIGN_SPEC.md#typography) | `TypographyRole` |
| Should a card have a border or shadow | [Design Language · Material and Elevation](DESIGN_LANGUAGE.md#material-and-elevation) | Surface |
| Add animation | [Design Language · Motion Patterns](DESIGN_LANGUAGE.md#motion-patterns), [Interaction Guidelines · Motion Placement](UX_GUIDELINES.md#motion-placement) | `crate::motion` |
| GPUI cannot do a certain effect | [Design Language · GPUI Feasibility Boundaries](DESIGN_LANGUAGE.md#gpui-feasibility-boundaries) | — |
| Respect reduce motion | [Design Language · Reduced Motion](DESIGN_LANGUAGE.md#reduced-motion) | `crate::motion` |

### Icons and Illustrations

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Pick an icon for a concept | [Icons and Illustrations · Concepts and Icons](ICONOGRAPHY.md#concepts-and-icons) | ConceptIcon |
| How big an icon is and how far it sits from text | [Icons and Illustrations · Sizes and Spacing](ICONOGRAPHY.md#sizes-and-spacing) | Kit `Icon` |
| What color an icon is and how it changes when selected | [Icons and Illustrations · Color and State](ICONOGRAPHY.md#color-and-state) | — |
| Is an icon-only control acceptable | [Icons and Illustrations · Usage](ICONOGRAPHY.md#usage) | IconButton |
| The icon I need is not in the default Lucide set | [Icons and Illustrations · Adding Icons](ICONOGRAPHY.md#adding-icons) | `ExtraIcons` |
| Which icons to use for file types and status | [Icons and Illustrations · Type, File, and Status Icons](ICONOGRAPHY.md#type-file-and-status-icons) | ConceptIcon |
| Place the Openflow mark or a vendor logo | [Icons and Illustrations · Brand Marks](ICONOGRAPHY.md#brand-marks) | `logo_mark` |
| Should an empty state have an illustration | [Icons and Illustrations · Illustrations](ICONOGRAPHY.md#illustrations) | EmptyState `.art()`, GenerativeArt |

### Components and States

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Choose between Tooltip, Popover, Dialog, Toast | [Interaction Guidelines · Component Selection](UX_GUIDELINES.md#component-selection) | — |
| Choose radio, segmented, dropdown, switch | [Interaction Guidelines · Selection Controls](UX_GUIDELINES.md#selection-controls) | SegmentedControl |
| Hover, pressed, selected, disabled states of a control | [Interaction Guidelines · Interaction States](UX_GUIDELINES.md#interaction-states) | Surface, Row, IconButton |
| Build a form: label position, validation timing, saving | [Interaction Guidelines · Forms](UX_GUIDELINES.md#forms) | Field, FormSection, FormActions |
| Build a modal | [Interaction Guidelines · Dialog Structure](UX_GUIDELINES.md#dialog-structure) | AppDialog |
| Empty, loading, error, success states | [Interaction Guidelines · Empty, Loading, Error, and Success](UX_GUIDELINES.md#empty-loading-error-and-success) | EmptyState, InlineAlert, Skeleton |
| List, table, or cards | [Interaction Guidelines · Lists, Tables, and Cards](UX_GUIDELINES.md#lists-tables-and-cards) | Row, SimpleTable, Surface |
| Status dots, counts, badges | [Common Patterns · Badges, Counts, and Status Dots](PATTERNS.md#badges-counts-and-status-dots) | StatusDot, StatusBadge, CountBadge |
| Tags, Chips, @ mentions | [Common Patterns · Tags and Chips](PATTERNS.md#tags-and-chips) | Kit `Tag` |
| Identity marks for workspaces, projects, providers | [Common Patterns · Identity Marks](PATTERNS.md#identity-marks) | — |
| Add a chart | [Common Patterns · Charts](PATTERNS.md#charts) | Kit `chart` |

### Collections and Operations

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Add search, filtering, sorting | [Common Patterns · Search, Filtering, and Sorting](PATTERNS.md#search-filtering-and-sorting) | FilterBar, SearchField |
| The list has thousands of items | [Common Patterns · Long Lists and Pagination](PATTERNS.md#long-lists-and-pagination) | `uniform_list`, `list`, Kit `DataTable` |
| Support multi-select and bulk delete | [Common Patterns · Multi-Selection and Bulk Actions](PATTERNS.md#multi-selection-and-bulk-actions) | SelectionBar, HoldToConfirmButton |
| Support drag to reorder or drop in | [Common Patterns · Drag and Drop](PATTERNS.md#drag-and-drop), [Media Presentation · Drag and Drop](MEDIA.md#drag-and-drop) | DropZone |
| Delete something: confirm or undo | [Interaction Guidelines · Destructive Actions](UX_GUIDELINES.md#destructive-actions), [Common Patterns · Undo and Redo](PATTERNS.md#undo-and-redo) | HoldToConfirmButton, Toast, AppDialog |
| What goes in the context menu, in what order | [Common Patterns · Context Menus](PATTERNS.md#context-menus) | AppMenuItem |
| Add shortcuts, show shortcuts | [Interaction Guidelines · Keyboard and Accessibility](UX_GUIDELINES.md#keyboard-and-accessibility), [Common Patterns · Keyboard Shortcuts and Command Palette](PATTERNS.md#keyboard-shortcuts-and-command-palette) | Kit `Kbd` |
| Make a new command findable in the command palette | [Common Patterns · Command Palette Entries](PATTERNS.md#command-palette-entries) | — |
| Pick a file or folder | [Common Patterns · File and Folder Selection](PATTERNS.md#file-and-folder-selection) | System dialogs, MediaGrid picker |

### Media

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Should a thumbnail be cropped or shown whole | [Media Presentation · Thumbnails and Aspect Ratios](MEDIA.md#thumbnails-and-aspect-ratios) | MediaFrame |
| How big a thumbnail is in a given scenario | [Media Presentation · Sizes](MEDIA.md#sizes) | MediaFrame |
| Thumbnails look blurry | [Media Presentation · Sizes](MEDIA.md#sizes) (decoded size) | MediaFrame |
| Phone photos display sideways | [Media Presentation · Capability Boundaries](MEDIA.md#gpui-capabilities) (EXIF orientation) | MediaFrame |
| Grid, equal-height rows, or list; density | [Media Presentation · Views and Density](MEDIA.md#views-and-density) | MediaGrid |
| Image not loaded yet / failed to load / file missing | [Media Presentation · Loading](MEDIA.md#loading), [Error States](MEDIA.md#error-states) | MediaFrame |
| AI is generating, queued, failed | [Media Presentation · AI Generation States](MEDIA.md#ai-generation-states) | GenerationFrame |
| Large preview, zoom, previous/next | [Media Presentation · Preview and Viewer](MEDIA.md#preview-and-viewer) | MediaViewer |
| Compare two images | [Media Presentation · Compare](MEDIA.md#compare) | CompareView |
| Play video, hover preview, autoplay | [Media Presentation · Video](MEDIA.md#video) | VideoPlayer |
| Play audio, waveform, keep playing across pages | [Media Presentation · Audio](MEDIA.md#audio) | Waveform, MiniPlayer |
| Choose a decoder library, integrate the platform media stack, decide when to use FFmpeg | [Media Presentation · Playback Backends](MEDIA.md#playback-backends) | VideoPlayer, AudioPlayer |
| Show dimensions, duration, model, prompt | [Media Presentation · Metadata](MEDIA.md#metadata) | MediaInfo |
| Transparent images, background color, color accuracy | [Media Presentation · Background, Transparency, and Color](MEDIA.md#background-transparency-and-color) | `media_backdrop()` |
| Many images make the app slow | [Media Presentation · Performance](MEDIA.md#performance) | `ThumbnailCache` |
| How attachments appear in the input box | [Media Presentation · Sizes](MEDIA.md#sizes) | AttachmentChip |

### Tasks, AI, and Errors

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| An operation takes seconds or minutes | [Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues) | MultiStateButton, StageProgress, TaskCenter |
| Cancel, retry, queue | [Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues) | TaskCenter |
| Should a finished task notify | [Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues), [Interaction Guidelines · Notifications](UX_GUIDELINES.md#notifications-banners-and-status) | Toast |
| Streaming output, thinking, tool calls | [Common Patterns · AI Conversations](PATTERNS.md#ai-conversations) | — |
| Show model, usage, cost | [Common Patterns · AI Conversations](PATTERNS.md#ai-conversations) | — |
| Provider errors, rate limits, invalid keys | [Common Patterns · Error Categories](PATTERNS.md#error-categories) | InlineAlert |
| Offline, no permission, disk full | [Common Patterns · Error Categories](PATTERNS.md#error-categories) | InlineAlert, ErrorCenter |
| Render Markdown, code blocks, long text | [Common Patterns · Text Rendering](PATTERNS.md#text-rendering) | Kit `TextView` |
| A name is too long and gets truncated | [Common Patterns · Text Rendering](PATTERNS.md#text-rendering) | Tooltip |
| Select, snap, zoom, minimap on the canvas | [Common Patterns · Canvas Interaction](PATTERNS.md#canvas-interaction) | `node_graph` |
| Open a second window | [Common Patterns · Multiple Windows](PATTERNS.md#multiple-windows) | — |
| Animation or list drops frames | [Common Patterns · Performance Budgets](PATTERNS.md#performance-budgets) | `crates/ui/src/perf.rs` |

### Copy and Formatting

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Write button text | [Copy and Formatting · Buttons and Actions](WRITING.md#buttons-and-actions) | — |
| Write an error message | [Copy and Formatting · Error Messages](WRITING.md#error-messages) | InlineAlert |
| Write an empty state | [Copy and Formatting · Empty States](WRITING.md#empty-states) | EmptyState |
| Write a delete confirmation | [Copy and Formatting · Confirmation](WRITING.md#confirmation) | AppDialog, HoldToConfirmButton |
| Not sure what a concept is called | [Copy and Formatting · Terminology](WRITING.md#terminology) | — |
| Format sizes, durations, dates, relative time, cost | [Copy and Formatting · Data Formats](WRITING.md#data-formats) | `crate::format` |
| The English button doesn't fit | [Copy and Formatting · Chinese-English Differences and Text Expansion](WRITING.md#chinese-english-differences-and-text-expansion) | — |
| Should the tone be formal or warm | [Copy and Formatting · Tone](WRITING.md#tone) | — |

### Review and Constraints

| I want to… / I ran into… | Rule | Components |
| --- | --- | --- |
| Review an interface change | [Review Checklist](REVIEW_CHECKLIST.md) | — |
| Check whether a screen or flow is understandable and usable / users find a page confusing | [Experience Review](UX_CRITIQUE.md) | — |
| What a coding agent should read before writing interface code | `crates/ui/AGENTS.md`, `.agents/skills/openflow-ui/SKILL.md` | — |
| The style check test fails | [Review Checklist](REVIEW_CHECKLIST.md) (items marked [machine-checked]) | `crates/ui/tests/integration/style_hygiene.rs` |
