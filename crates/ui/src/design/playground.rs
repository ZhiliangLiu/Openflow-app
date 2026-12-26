use std::sync::Arc;
use std::time::Duration;

use app::AssetType;

use crate::assets::{EmptyArtScene, empty_art_path};
use gpui_kit::base::{
    ReduceMotionPreference, ResizableState, Side, h_flex, set_reduce_motion_preference, v_flex,
};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Disableable as _, Icon, IndexPath, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle,
    Focusable as _, IntoElement, ParentElement as _, Render, RenderImage, SharedString,
    Styled as _, Subscription, Window, WindowAppearance, div, point, px, size,
};
use project_model::{SemanticUpdate, SourceFile, parse_source, update_snapshot};
use rich_text::ReferenceCategory;
use rust_i18n::t;
use theme::{
    AppTheme, AppearanceMode, MediaBackdrop, ResolvedMode, StyleTheme, ThemePreference,
    ThemeRegistry, TypographyRole,
};

use super::dialog::AppDialogWindowExt as _;
use super::icons::{Concept, concept};
use super::media::cache::ThumbnailPresentation;
use super::media::compare::{CompareMode, CompareState, CompareView};
use super::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use super::media::playback::{PlaybackOrigin, PlaybackSource};
use super::media::video::VideoPlayer;
use super::row::navigation_profile;
use super::toast::{Toast, ToastLayer};
use super::{
    ActionState, AppDialog, AppMenu, AppMenuItem, AppSidebar, AppSplit, ArtTone, BrandBackdrop,
    Celebration, CelebrationGate, CheckboxField, ChoiceCard, ColorSwatch, ColumnWidth, ComposerFrame,
    CountBadge,
    CoverArt, DialogActions, DialogSize, DialogVariant, DiffLine, DiffLineTone, DiffView,
    Disclosure, DropZone, EmptyState,
    EmptyStateVariant, FeatureRow, Field, FieldRow, FilterBar, FilterChip, FloatingToolbar,
    FormActions, FormSection, GenerativeArt, HeroHeader, HeroHeaderVariant, HoldToConfirmButton,
    HorizontalScroller, IconButton, IconButtonVariant, InlineAlert, InputField, MentionCandidate,
    MentionPicker, MentionState, MultiStateButton, NavItem, NavSection, NumberField,
    OptionCard, OverlayHeader, OverlayPanel, PanelHeader, ReferenceDetailsContent,
    ReferenceDetailsPanel, ReferenceEditChoice, ReferenceEditCursor, ReferenceEditField,
    ReferenceEditOptions,
    RollingMode, RollingNumber, Row, ScrollRegion, SearchField, SectionHeader, SegmentedControl,
    SegmentedItem, SelectionBar, SelectField, SelectTrigger, SelectTriggerVariant, SettingRow,
    SimpleTable, SplitPanel, StageProgress,
    StatusBadge, StatusBadgeVariant, StatusDot, StatusTone, Surface, SurfaceVariant, SwitchField,
    TableColumn, TableRow, TaskCenterButton, TextStateSwap, TextareaField, ThemePreview,
    TabItem, Tabs, TabsVariant, ToggleChip, ToggleGroup, ToolbarSeparator, ReferenceChip,
    TrashCard, TrashCardThumbnail,
    action_button, action_button_sized, category_name, completion,
    diagnostic_message, list_row, selected_control, typography,
};

pub fn init(cx: &mut App) {
    ToastLayer::register(cx);
    if cx.try_global::<AppTheme>().is_none() {
        let registry = ThemeRegistry::with_builtins();
        let resolved = registry.resolve(&ThemePreference::default(), None);
        theme::install(resolved, cx);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoryCategory {
    Buttons,
    Inputs,
    Layout,
    Collections,
    Feedback,
    Overlays,
    MediaAndBrand,
    ThemeAndIcons,
}

impl StoryCategory {
    pub const ALL: [Self; 8] = [
        Self::Buttons,
        Self::Inputs,
        Self::Layout,
        Self::Collections,
        Self::Feedback,
        Self::Overlays,
        Self::MediaAndBrand,
        Self::ThemeAndIcons,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Buttons => "Buttons & Actions",
            Self::Inputs => "Inputs & Forms",
            Self::Layout => "Layout & Surfaces",
            Self::Collections => "Collections & Nav",
            Self::Feedback => "Feedback & Status",
            Self::Overlays => "Overlays & Toasts",
            Self::MediaAndBrand => "Media & Brand",
            Self::ThemeAndIcons => "Theme & Icons",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentOrigin {
    Custom,
    KitWrapped,
    Hybrid,
}

impl ComponentOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Custom => "Custom",
            Self::KitWrapped => "Kit Wrapped",
            Self::Hybrid => "Custom + Kit",
        }
    }

    pub fn tone(self) -> StatusTone {
        match self {
            Self::Custom => StatusTone::Info,
            Self::KitWrapped => StatusTone::Success,
            Self::Hybrid => StatusTone::Neutral,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoryId {
    Button,
    IconButton,
    MultiStateButton,
    HoldToConfirm,
    SearchField,
    Input,
    Textarea,
    ComposerFrame,
    Select,
    SelectTrigger,
    NumberField,
    CheckboxField,
    MentionPicker,
    ReferenceDetails,
    Switch,
    SegmentedControl,
    ChoiceAndSwatch,
    OptionCard,
    Forms,
    Surface,
    FeatureAndScroller,
    Split,
    SectionAndToolbar,
    PanelHeader,
    FilterAndSelection,
    Tabs,
    Menu,
    Sidebar,
    RowAndListRow,
    SimpleTable,
    Disclosure,
    DiffView,
    Status,
    CountAndTaskButton,
    RollingNumber,
    InlineAlert,
    EmptyState,
    StageProgress,
    DropZone,
    Toast,
    Dialog,
    OverlayPanel,
    MediaFrame,
    TrashCard,
    CompareView,
    VideoPlayer,
    HeroAndBrand,
    GenerativeAndCelebration,
    Icons,
    TypographyAndTokens,
}

#[derive(Clone, Copy, Debug)]
pub struct StoryEntry {
    pub id: StoryId,
    pub name: &'static str,
    pub category: StoryCategory,
    pub origin: ComponentOrigin,
    pub module_path: &'static str,
    pub summary: &'static str,
    pub icon: Concept,
}

pub const CATALOG: &[StoryEntry] = &[
    StoryEntry {
        id: StoryId::Button,
        name: "Button",
        category: StoryCategory::Buttons,
        origin: ComponentOrigin::KitWrapped,
        module_path: "design::action_button / button_state",
        summary: "Theme-styled gpui-kit Button with variants, sizes, loading and disabled states.",
        icon: Concept::Run,
    },
    StoryEntry {
        id: StoryId::IconButton,
        name: "IconButton",
        category: StoryCategory::Buttons,
        origin: ComponentOrigin::Custom,
        module_path: "design::icon_button::IconButton",
        summary: "Accessible icon-only button with optional in-place confirmation.",
        icon: Concept::Add,
    },
    StoryEntry {
        id: StoryId::MultiStateButton,
        name: "MultiStateButton",
        category: StoryCategory::Buttons,
        origin: ComponentOrigin::Custom,
        module_path: "design::action_state::MultiStateButton",
        summary: "Action button transitioning through Idle, Running, Done and Failed states.",
        icon: Concept::Retry,
    },
    StoryEntry {
        id: StoryId::HoldToConfirm,
        name: "HoldToConfirmButton",
        category: StoryCategory::Buttons,
        origin: ComponentOrigin::Custom,
        module_path: "design::hold_confirm::HoldToConfirmButton",
        summary: "Press-and-hold confirmation control for undoable destructive actions.",
        icon: Concept::Delete,
    },
    StoryEntry {
        id: StoryId::SearchField,
        name: "SearchField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::search_field::SearchField",
        summary: "Search input with concept search icon and optional clear trigger.",
        icon: Concept::Search,
    },
    StoryEntry {
        id: StoryId::Input,
        name: "InputField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::controls::InputField",
        summary: "Single-line field with derived border, focus ring, validation, read-only, prefix and suffix states.",
        icon: Concept::Document,
    },
    StoryEntry {
        id: StoryId::Textarea,
        name: "TextareaField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::controls::TextareaField",
        summary: "Multi-line field with Multiline typography, validation border and frameless mode.",
        icon: Concept::Document,
    },
    StoryEntry {
        id: StoryId::ComposerFrame,
        name: "ComposerFrame",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::composer_frame::ComposerFrame",
        summary: "Single responsive composer surface with shared insets, focus treatment, optional tray and toolbar.",
        icon: Concept::Assistant,
    },
    StoryEntry {
        id: StoryId::Select,
        name: "SelectField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::controls::SelectField",
        summary: "Dropdown selector framed once with field tokens, single focus ring and disabled state.",
        icon: Concept::More,
    },
    StoryEntry {
        id: StoryId::SelectTrigger,
        name: "SelectTrigger",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::controls::SelectTrigger",
        summary: "Dropdown menu trigger in field or ghost variant with a rotating chevron and required accessibility label.",
        icon: Concept::More,
    },
    StoryEntry {
        id: StoryId::NumberField,
        name: "NumberField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::controls::NumberField",
        summary: "Number input with themed frame, muted caption suffix and accessible step buttons.",
        icon: Concept::Add,
    },
    StoryEntry {
        id: StoryId::CheckboxField,
        name: "CheckboxField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::controls::CheckboxField",
        summary: "Checkbox with exact indicator metrics, label hit area, indeterminate state and focus ring.",
        icon: Concept::Copied,
    },
    StoryEntry {
        id: StoryId::MentionPicker,
        name: "MentionPicker",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::mention_picker::{MentionPicker, MentionState}",
        summary: "Keyboard-navigable virtualized @-mention completion list with highlighted matches, pinyin tags, child drill buttons, breadcrumb navigation, step-back, a selected candidate preview and default or compact inline ReferenceChips.",
        icon: Concept::Assistant,
    },
    StoryEntry {
        id: StoryId::ReferenceDetails,
        name: "ReferenceDetails",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::reference_details::{ReferenceDetailsPanel, ReferenceDetails}",
        summary: "Anchored reference picker with variant, media and selector editing, jump-to-definition, shortcuts and broken state.",
        icon: Concept::Document,
    },
    StoryEntry {
        id: StoryId::Switch,
        name: "SwitchField",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::controls::SwitchField",
        summary: "Labeled switch with exact track and thumb metrics, whole-row hit area and focus ring.",
        icon: Concept::Settings,
    },
    StoryEntry {
        id: StoryId::SegmentedControl,
        name: "SegmentedControl",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::segmented::{SegmentedControl, SegmentedItem}",
        summary: "Mutually exclusive segmented selector with spring indicator motion.",
        icon: Concept::AutoArrange,
    },
    StoryEntry {
        id: StoryId::ChoiceAndSwatch,
        name: "ChoiceCard & ColorSwatch",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::choice::{ChoiceCard, ColorSwatch, ThemePreview}",
        summary: "Visual selection cards with live theme previews and accent swatches.",
        icon: Concept::Appearance,
    },
    StoryEntry {
        id: StoryId::OptionCard,
        name: "OptionCard",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::option_card::OptionCard",
        summary: "Single- and multi-select option card with recommended badge, description, media thumbnail, missing-media placeholder and focus state.",
        icon: Concept::Copied,
    },
    StoryEntry {
        id: StoryId::Forms,
        name: "Form & SettingRow",
        category: StoryCategory::Inputs,
        origin: ComponentOrigin::Custom,
        module_path: "design::form::{Field, FormSection, SettingRow, FormActions}",
        summary: "Structured form field labels, validation errors, collapsible sections and action bars.",
        icon: Concept::GeneralSettings,
    },
    StoryEntry {
        id: StoryId::Surface,
        name: "Surface",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::Custom,
        module_path: "design::surface::{Surface, InteractiveSurface}",
        summary: "Unified container surface for cards, insets, raised panels, floating bars and overlays.",
        icon: Concept::Group,
    },
    StoryEntry {
        id: StoryId::FeatureAndScroller,
        name: "FeatureRow & HorizontalScroller",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::Custom,
        module_path: "design::feature_row::{FeatureRow, HorizontalScroller}",
        summary: "Responsive feature-plus-grid row (featured at regular width with up to four items) and keyboard-scrollable horizontal strip.",
        icon: Concept::AutoArrange,
    },
    StoryEntry {
        id: StoryId::Split,
        name: "AppSplit & SplitPanel",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::split::{AppSplit, SplitPanel}",
        summary: "Resizable horizontal or vertical workspace split with persistent panel state.",
        icon: Concept::Sidebar,
    },
    StoryEntry {
        id: StoryId::SectionAndToolbar,
        name: "SectionHeader & FloatingToolbar",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::Custom,
        module_path: "design::page::{SectionHeader, FloatingToolbar, ToolbarSeparator}",
        summary: "Section heading hierarchy and floating canvas/viewer toolbars.",
        icon: Concept::Canvas,
    },
    StoryEntry {
        id: StoryId::PanelHeader,
        name: "PanelHeader",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::Custom,
        module_path: "design::panel_header::PanelHeader",
        summary: "Compact panel header with optional back navigation, a truncating title with a full tooltip and a nonshrinking trailing action group.",
        icon: Concept::Sidebar,
    },
    StoryEntry {
        id: StoryId::FilterAndSelection,
        name: "FilterBar, SelectionBar & Chips",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::Custom,
        module_path: "design::filter_bar::{FilterBar, SelectionBar} / design::controls::{FilterChip, ToggleChip, ToggleGroup}",
        summary: "Browse toolbar, bulk selection bar, filter chips and wrapping toggle chips.",
        icon: Concept::Projects,
    },
    StoryEntry {
        id: StoryId::Tabs,
        name: "Tabs",
        category: StoryCategory::Layout,
        origin: ComponentOrigin::KitWrapped,
        module_path: "design::tabs::{Tabs, TabItem, TabsVariant}",
        summary: "Solid and underline tabs with explicit Button typography, labeled overflow menu, context menu and item suffixes.",
        icon: Concept::Sidebar,
    },
    StoryEntry {
        id: StoryId::Menu,
        name: "AppMenu",
        category: StoryCategory::Collections,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::menu::{AppMenu, AppMenuItem}",
        summary: "Menu builder for gpui-kit popup menus with icons, checks, submenus and danger items.",
        icon: Concept::More,
    },
    StoryEntry {
        id: StoryId::Sidebar,
        name: "AppSidebar & NavSection",
        category: StoryCategory::Collections,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::sidebar::{AppSidebar, NavSection, NavItem}",
        summary: "Global navigation sidebar with an untitled selected group, a titled Recent group and an icon rail.",
        icon: Concept::Sidebar,
    },
    StoryEntry {
        id: StoryId::RowAndListRow,
        name: "Row & ListItem",
        category: StoryCategory::Collections,
        origin: ComponentOrigin::Hybrid,
        module_path: "design::row::Row / design::list_row",
        summary: "Tree/collection Row alongside theme-styled gpui-kit ListItem; the Row activates on Enter and Space.",
        icon: Concept::Folder,
    },
    StoryEntry {
        id: StoryId::SimpleTable,
        name: "SimpleTable",
        category: StoryCategory::Collections,
        origin: ComponentOrigin::Custom,
        module_path: "design::table::{SimpleTable, TableColumn, TableRow}",
        summary: "Structured table with fixed/flex columns, selection and empty state fallback.",
        icon: Concept::Logs,
    },
    StoryEntry {
        id: StoryId::Disclosure,
        name: "Disclosure",
        category: StoryCategory::Collections,
        origin: ComponentOrigin::Custom,
        module_path: "design::disclosure::Disclosure",
        summary: "Expandable collapsible group with animated disclosure indicator.",
        icon: Concept::FolderOpen,
    },
    StoryEntry {
        id: StoryId::DiffView,
        name: "DiffView",
        category: StoryCategory::Collections,
        origin: ComponentOrigin::Custom,
        module_path: "design::diff_view::{DiffView, DiffLine, DiffLineTone}",
        summary: "Monospace diff rows with line numbers, tinted changes, gap captions and omission footers.",
        icon: Concept::Document,
    },
    StoryEntry {
        id: StoryId::Status,
        name: "StatusBadge, StatusDot & TextStateSwap",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::status::{StatusBadge, StatusDot, TextStateSwap}",
        summary: "Semantic status pills and compact dots across all six StatusTone values.",
        icon: Concept::About,
    },
    StoryEntry {
        id: StoryId::CountAndTaskButton,
        name: "CountBadge & TaskCenterButton",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::count_badge::CountBadge / design::task_center",
        summary: "Numeric counters with attention state and task center trigger button.",
        icon: Concept::Model,
    },
    StoryEntry {
        id: StoryId::RollingNumber,
        name: "RollingNumber",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::rolling_number::RollingNumber",
        summary: "design.playground.rolling.summary",
        icon: Concept::Model,
    },
    StoryEntry {
        id: StoryId::InlineAlert,
        name: "InlineAlert",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::inline_alert::InlineAlert",
        summary: "Contextual inline banner for info, success, warning and error messages.",
        icon: Concept::About,
    },
    StoryEntry {
        id: StoryId::EmptyState,
        name: "EmptyState",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::empty_state::EmptyState",
        summary: "Zero-data placeholder supporting Page, Inline and Compact density variants with optional curated artwork.",
        icon: Concept::AssetLibrary,
    },
    StoryEntry {
        id: StoryId::StageProgress,
        name: "StageProgress",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::stage_progress::StageProgress",
        summary: "Multi-stage pipeline progress bar with active progress and failure highlight.",
        icon: Concept::Run,
    },
    StoryEntry {
        id: StoryId::DropZone,
        name: "DropZone",
        category: StoryCategory::Feedback,
        origin: ComponentOrigin::Custom,
        module_path: "design::drop_zone::DropZone",
        summary: "Drag-and-drop file target filtered by AssetType.",
        icon: Concept::Attachment,
    },
    StoryEntry {
        id: StoryId::Toast,
        name: "Toast",
        category: StoryCategory::Overlays,
        origin: ComponentOrigin::Custom,
        module_path: "design::toast::{Toast, ToastLayer}",
        summary: "Transient notification stack rendered through Root's ToastLayer plugin.",
        icon: Concept::Generate,
    },
    StoryEntry {
        id: StoryId::Dialog,
        name: "AppDialog & DialogActions",
        category: StoryCategory::Overlays,
        origin: ComponentOrigin::Custom,
        module_path: "design::dialog::{AppDialog, DialogActions}",
        summary: "Modal dialog builder supporting Form, Confirm and Destructive alert variants.",
        icon: Concept::Focus,
    },
    StoryEntry {
        id: StoryId::OverlayPanel,
        name: "OverlayPanel",
        category: StoryCategory::Overlays,
        origin: ComponentOrigin::Custom,
        module_path: "design::overlay_panel::OverlayPanel",
        summary: "Dismissible side panel with focus restoration and reduced-motion-aware enter/exit.",
        icon: Concept::Focus,
    },
    StoryEntry {
        id: StoryId::MediaFrame,
        name: "MediaFrame",
        category: StoryCategory::MediaAndBrand,
        origin: ComponentOrigin::Custom,
        module_path: "design::media::frame::MediaFrame",
        summary: "Media viewport for all placeholder states, fit modes, backdrops and filmstrip/viewer styles.",
        icon: Concept::Image,
    },
    StoryEntry {
        id: StoryId::TrashCard,
        name: "TrashCard",
        category: StoryCategory::MediaAndBrand,
        origin: ComponentOrigin::Custom,
        module_path: "design::trash_card::TrashCard",
        summary: "Trash thumbnail card with selection ring, hover actions, audio waveform and file tiles.",
        icon: Concept::Delete,
    },
    StoryEntry {
        id: StoryId::CompareView,
        name: "CompareView",
        category: StoryCategory::MediaAndBrand,
        origin: ComponentOrigin::Custom,
        module_path: "design::media::compare::CompareView",
        summary: "Drag the divider, double-click it to center it, or select a split point.",
        icon: Concept::Image,
    },
    StoryEntry {
        id: StoryId::VideoPlayer,
        name: "VideoPlayer",
        category: StoryCategory::MediaAndBrand,
        origin: ComponentOrigin::Custom,
        module_path: "design::media::video::VideoPlayer",
        summary: "Single-stream video player with transport controls and optional clip boundary markers on the timeline.",
        icon: Concept::Video,
    },
    StoryEntry {
        id: StoryId::HeroAndBrand,
        name: "HeroHeader & Brand",
        category: StoryCategory::MediaAndBrand,
        origin: ComponentOrigin::Custom,
        module_path: "design::hero::HeroHeader / design::brand::{CoverArt, BrandBackdrop}",
        summary: "Expressive E3 headers, project cover art cards and brand backdrop surface.",
        icon: Concept::Generate,
    },
    StoryEntry {
        id: StoryId::GenerativeAndCelebration,
        name: "GenerativeArt & Celebration",
        category: StoryCategory::MediaAndBrand,
        origin: ComponentOrigin::Custom,
        module_path: "design::generative_art / design::celebration",
        summary: "Deterministic procedural art tiles and glow/burst milestone celebration overlays.",
        icon: Concept::Generate,
    },
    StoryEntry {
        id: StoryId::Icons,
        name: "Concept Icons",
        category: StoryCategory::ThemeAndIcons,
        origin: ComponentOrigin::Custom,
        module_path: "design::icons::Concept",
        summary: "Complete semantic icon map used across all Openflow screens.",
        icon: Concept::Plugins,
    },
    StoryEntry {
        id: StoryId::TypographyAndTokens,
        name: "Typography & Theme Tokens",
        category: StoryCategory::ThemeAndIcons,
        origin: ComponentOrigin::Custom,
        module_path: "design::typography / theme::AppTheme",
        summary: "All TypographyRole scales and the 30 semantic AppTheme color swatches.",
        icon: Concept::Appearance,
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct SelectDemoChoice {
    label: SharedString,
    value: &'static str,
}

impl SelectItem for SelectDemoChoice {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &&'static str {
        &self.value
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ButtonKind {
    Primary,
    Secondary,
    Outline,
    Ghost,
    Danger,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultiStateKind {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaStateKind {
    Loading,
    Broken,
    Missing,
    PosterUnavailable,
    Unsupported,
    TooLarge,
    NoPermission,
    RemoteBlocked,
}

impl MediaStateKind {
    const ALL: [Self; 8] = [
        Self::Loading,
        Self::Broken,
        Self::Missing,
        Self::PosterUnavailable,
        Self::Unsupported,
        Self::TooLarge,
        Self::NoPermission,
        Self::RemoteBlocked,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Loading => "Loading",
            Self::Broken => "Broken",
            Self::Missing => "Missing",
            Self::PosterUnavailable => "NoPoster",
            Self::Unsupported => "Unsupported",
            Self::TooLarge => "TooLarge",
            Self::NoPermission => "NoPerm",
            Self::RemoteBlocked => "Blocked",
        }
    }

    fn to_state(self) -> MediaState {
        match self {
            Self::Loading => MediaState::Loading,
            Self::Broken => MediaState::Broken,
            Self::Missing => MediaState::Missing,
            Self::PosterUnavailable => MediaState::PosterUnavailable,
            Self::Unsupported => MediaState::Unsupported(SharedString::from("audio/wav")),
            Self::TooLarge => MediaState::TooLarge,
            Self::NoPermission => MediaState::NoPermission,
            Self::RemoteBlocked => MediaState::RemoteBlocked,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToastToneKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlaySideKind {
    Left,
    Right,
}

impl OverlaySideKind {
    fn side(self) -> Side {
        match self {
            Self::Left => Side::Left,
            Self::Right => Side::Right,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayHeaderMode {
    Close,
    Title,
    None,
}

impl OverlayHeaderMode {
    fn header(self) -> OverlayHeader {
        match self {
            Self::Close => OverlayHeader::Close,
            Self::Title => OverlayHeader::Title(SharedString::from("Overlay panel")),
            Self::None => OverlayHeader::None,
        }
    }
}

struct PlaygroundProps {
    size: Size,
    disabled: bool,
    selected: bool,
    loading: bool,
    button_kind: ButtonKind,
    button_with_icon: bool,
    icon_variant: IconButtonVariant,
    select_trigger_variant: SelectTriggerVariant,
    icon_concept: Concept,
    icon_confirming: bool,
    multi_state: MultiStateKind,
    multi_outline: bool,
    hold_with_icon: bool,
    search_clearable: bool,
    field_invalid: bool,
    field_read_only: bool,
    field_prefix: bool,
    checkbox_checked: bool,
    checkbox_indeterminate: bool,
    field_rejection_generation: u64,
    field_required: bool,
    field_description: bool,
    form_collapsible: bool,
    switch_checked: bool,
    segmented_value: &'static str,
    media_copy: bool,
    mention_compact: bool,
    mention_drill: bool,
    reference_inline: bool,
    composer_focused: bool,
    composer_tray: bool,
    composer_toolbar: bool,
    composer_narrow: bool,
    panel_header_back: bool,
    panel_header_long_title: bool,
    panel_header_trailing: bool,
    panel_header_narrow: bool,
    segment_full: bool,
    table_mono: bool,
    disclosure_border: bool,
    hero_subtitle: bool,
    nav_title: bool,
    choice_preview: bool,
    option_recommended: bool,
    option_description: bool,
    option_media: bool,
    option_image_first: bool,
    option_missing_media: bool,
    option_multi: bool,
    surface_clip: bool,
    badge_roll: bool,
    segmented_icon_mode: bool,
    mention_count: usize,
    reference_broken: bool,
    reference_editing: bool,
    choice_style: StyleTheme,
    swatch_index: usize,
    surface_variant: SurfaceVariant,
    surface_interactive: bool,
    feature_present: bool,
    feature_items: usize,
    feature_fade: bool,
    drop_zone_frameless: bool,
    split_vertical: bool,
    split_left: bool,
    split_right: bool,
    section_description: bool,
    section_trailing: bool,
    show_selection_bar: bool,
    selection_count: usize,
    filter_choice: &'static str,
    tab_index: usize,
    tab_order: [usize; 3],
    tabs_variant: TabsVariant,
    tabs_menu: bool,
    tabs_icons: bool,
    menu_checked: bool,
    menu_disabled: bool,
    row_depth: usize,
    row_leading: bool,
    row_trailing: bool,
    row_actions: bool,
    row_reserve_actions: bool,
    row_instant: bool,
    table_flush: bool,
    table_empty: bool,
    table_selected: usize,
    disclosure_expanded: bool,
    diff_omitted: bool,
    diff_binary: bool,
    sidebar_collapsed: bool,
    status_tone: StatusTone,
    status_variant: StatusBadgeVariant,
    status_saving: bool,
    badge_count: usize,
    rolling_count: usize,
    badge_attention: bool,
    task_icon_only: bool,
    alert_title: bool,
    alert_detail: bool,
    alert_dismissible: bool,
    alert_dismissed: bool,
    empty_variant: EmptyStateVariant,
    empty_description: bool,
    empty_action: bool,
    empty_art: bool,
    empty_artwork: bool,
    stage_index: usize,
    stage_failed: bool,
    toast_tone: ToastToneKind,
    toast_autohide: bool,
    toast_action: bool,
    toast_custom_copy: bool,
    dialog_variant: DialogVariant,
    dialog_size: DialogSize,
    dialog_primary_disabled: bool,
    overlay_present: bool,
    overlay_side: OverlaySideKind,
    overlay_width: usize,
    overlay_header: OverlayHeaderMode,
    overlay_elevated: bool,
    media_state: MediaStateKind,
    media_fit: MediaFit,
    media_backdrop: MediaBackdrop,
    media_filmstrip: bool,
    media_viewer: bool,
    video_markers: bool,
    hero_variant: HeroHeaderVariant,
    hero_wash: bool,
    hero_art: bool,
    cover_status: bool,
    art_tone: ArtTone,
    art_seed: u64,
    celebration_burst: bool,
    click_count: usize,
    last_event: SharedString,
}

impl Default for PlaygroundProps {
    fn default() -> Self {
        Self {
            size: Size::Medium,
            disabled: false,
            selected: false,
            loading: false,
            button_kind: ButtonKind::Primary,
            button_with_icon: false,
            icon_variant: IconButtonVariant::Outline,
            select_trigger_variant: SelectTriggerVariant::Field,
            icon_concept: Concept::Add,
            icon_confirming: false,
            multi_state: MultiStateKind::Idle,
            multi_outline: true,
            hold_with_icon: true,
            search_clearable: true,
            field_invalid: false,
            field_read_only: false,
            field_prefix: false,
            checkbox_checked: false,
            checkbox_indeterminate: false,
            field_rejection_generation: 0,
            field_required: true,
            field_description: true,
            form_collapsible: false,
            switch_checked: true,
            segmented_value: "canvas",
            media_copy: false,
            mention_compact: true,
            mention_drill: true,
            reference_inline: true,
            composer_focused: true,
            composer_tray: true,
            composer_toolbar: true,
            composer_narrow: false,
            panel_header_back: true,
            panel_header_long_title: true,
            panel_header_trailing: true,
            panel_header_narrow: false,
            segment_full: false,
            table_mono: true,
            disclosure_border: false,
            hero_subtitle: true,
            nav_title: true,
            choice_preview: true,
            option_recommended: true,
            option_description: true,
            option_media: true,
            option_image_first: true,
            option_missing_media: false,
            option_multi: false,
            surface_clip: true,
            badge_roll: true,
            segmented_icon_mode: false,
            mention_count: 3,
            reference_broken: false,
            reference_editing: true,
            choice_style: StyleTheme::Precision,
            swatch_index: 0,
            surface_variant: SurfaceVariant::Card,
            surface_interactive: false,
            feature_present: true,
            feature_items: 4,
            feature_fade: false,
            drop_zone_frameless: false,
            split_vertical: false,
            split_left: true,
            split_right: true,
            section_description: true,
            section_trailing: true,
            show_selection_bar: false,
            selection_count: 3,
            filter_choice: "all",
            tab_index: 0,
            tab_order: [0, 1, 2],
            tabs_variant: TabsVariant::Solid,
            tabs_menu: true,
            tabs_icons: true,
            menu_checked: true,
            menu_disabled: false,
            row_depth: 0,
            row_leading: true,
            row_trailing: true,
            row_actions: true,
            row_reserve_actions: false,
            row_instant: false,
            table_flush: true,
            table_empty: false,
            table_selected: 0,
            disclosure_expanded: true,
            diff_omitted: false,
            diff_binary: false,
            sidebar_collapsed: false,
            status_tone: StatusTone::Info,
            status_variant: StatusBadgeVariant::Dot,
            status_saving: false,
            badge_count: 9,
            rolling_count: 9,
            badge_attention: false,
            task_icon_only: false,
            alert_title: false,
            alert_detail: false,
            alert_dismissible: false,
            alert_dismissed: false,
            empty_variant: EmptyStateVariant::Page,
            empty_description: true,
            empty_action: true,
            empty_art: true,
            empty_artwork: true,
            stage_index: 1,
            stage_failed: false,
            toast_tone: ToastToneKind::Success,
            toast_autohide: true,
            toast_action: true,
            toast_custom_copy: false,
            dialog_variant: DialogVariant::Form,
            dialog_size: DialogSize::Medium,
            dialog_primary_disabled: true,
            overlay_present: true,
            overlay_side: OverlaySideKind::Left,
            overlay_width: 300,
            overlay_header: OverlayHeaderMode::Close,
            overlay_elevated: false,
            media_state: MediaStateKind::Loading,
            media_fit: MediaFit::Contain,
            media_backdrop: MediaBackdrop::Checker,
            media_filmstrip: true,
            media_viewer: false,
            video_markers: true,
            hero_variant: HeroHeaderVariant::Display,
            hero_wash: true,
            hero_art: true,
            cover_status: true,
            art_tone: ArtTone::Vivid,
            art_seed: 3,
            celebration_burst: false,
            click_count: 0,
            last_event: SharedString::from("No interaction yet"),
        }
    }
}

pub struct ComponentGalleryView {
    registry: ThemeRegistry,
    preference: ThemePreference,
    system: Option<ResolvedMode>,
    reduce_motion: ReduceMotionPreference,
    active: StoryId,
    sidebar_search: Entity<InputState>,
    demo_search: Entity<InputState>,
    demo_input: Entity<InputState>,
    demo_number: Entity<InputState>,
    demo_textarea: Entity<TextareaState>,
    demo_select: Entity<SelectState<Vec<SelectDemoChoice>>>,
    split_state_h: Entity<ResizableState>,
    split_state_v: Entity<ResizableState>,
    compare_state: Entity<CompareState>,
    compare_images: Vec<(MediaItem, ThumbnailPresentation)>,
    demo_video: Entity<VideoPlayer>,
    overlay_focus: FocusHandle,
    mention_candidates: Vec<MentionCandidate>,
    mention_state: MentionState,
    props: PlaygroundProps,
    _subscriptions: Vec<Subscription>,
}

impl ComponentGalleryView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        init(cx);
        let sidebar_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter components"));
        let demo_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search assets or nodes"));
        let demo_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter project name")
                .default_value("Night Courier")
        });
        let demo_number = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0")
                .default_value("12")
        });
        let demo_textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Write a prompt or description")
                .default_value("A calm studio workspace with semantic theme tokens.")
        });
        let select_choices = vec![
            SelectDemoChoice {
                label: SharedString::from("Precision"),
                value: "precision",
            },
            SelectDemoChoice {
                label: SharedString::from("Tactile"),
                value: "tactile",
            },
            SelectDemoChoice {
                label: SharedString::from("System default"),
                value: "system",
            },
        ];
        let demo_select = cx.new(|cx| {
            SelectState::new(
                select_choices,
                Some(IndexPath::default().row(0)),
                window,
                cx,
            )
        });
        let compare_state = cx.new(CompareState::new);
        let demo_video = cx.new(|cx| {
            VideoPlayer::new(
                "demo-video-player",
                PlaybackSource::new("/openflow/gallery/demo.mp4").origin(PlaybackOrigin::Card),
                window,
                cx,
            )
            .loop_(false)
            .markers(demo_video_markers(true))
        });
        let compare_images = crate::bench_fixtures::snapshot_media_items(2)
            .into_iter()
            .filter_map(|item| {
                let MediaSource::Encoded(bytes) = item.source() else {
                    return None;
                };
                let image = image::load_from_memory(bytes)
                    .inspect_err(|error| logging::warn!(reason = %error, "invalid compare fixture"))
                    .ok()?
                    .into_rgba8();
                let (width, height) = image.dimensions();
                let image = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
                Some((item, ThumbnailPresentation::extracted(image, width, height)))
            })
            .collect();
        let subscriptions = vec![
            cx.observe(&compare_state, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.system = Some(system_mode(window.appearance()));
                this.apply_theme(cx);
            }),
            cx.subscribe(&sidebar_search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&demo_search, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    this.props.last_event = SharedString::from(format!("search = \"{value}\""));
                    cx.notify();
                }
            }),
            cx.subscribe(&demo_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    this.props.last_event = SharedString::from(format!("input = \"{value}\""));
                    cx.notify();
                }
            }),
            cx.subscribe(&demo_textarea, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let len = state.read(cx).value().chars().count();
                    this.props.last_event = SharedString::from(format!("textarea length = {len}"));
                    cx.notify();
                }
            }),
            cx.subscribe(
                &demo_select,
                |this, _, event: &SelectEvent<Vec<SelectDemoChoice>>, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.props.last_event = SharedString::from(format!("selected = {value}"));
                        cx.notify();
                    }
                },
            ),
        ];
        let default_props = PlaygroundProps::default();
        let mention_candidates = demo_mention_candidates();
        let mut mention_state = MentionState::default();
        mention_state.refresh(
            mention_candidates
                .iter()
                .take(default_props.mention_count)
                .cloned()
                .collect(),
            0..1,
        );
        let mut view = Self {
            registry: ThemeRegistry::with_builtins(),
            preference: ThemePreference::default(),
            system: Some(system_mode(window.appearance())),
            reduce_motion: ReduceMotionPreference::System,
            active: StoryId::Button,
            sidebar_search,
            demo_search,
            demo_input,
            demo_number,
            demo_textarea,
            demo_select,
            split_state_h: cx.new(|_| ResizableState::default()),
            split_state_v: cx.new(|_| ResizableState::default()),
            compare_state,
            compare_images,
            demo_video,
            overlay_focus: cx.focus_handle(),
            mention_candidates,
            mention_state,
            props: default_props,
            _subscriptions: subscriptions,
        };
        view.apply_theme(cx);
        view
    }

    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let resolved = self.registry.resolve(&self.preference, self.system);
        theme::install(resolved, cx);
        cx.notify();
    }

    fn select_story(&mut self, id: StoryId, cx: &mut Context<Self>) {
        if self.active != id {
            self.active = id;
            self.props = PlaygroundProps::default();
            if id == StoryId::VideoPlayer {
                let markers = demo_video_markers(true);
                self.demo_video
                    .update(cx, |player, cx| player.set_markers(markers, cx));
            }
            self.refresh_mentions(cx);
        }
    }

    fn reset_props(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.props = PlaygroundProps::default();
        if self.active == StoryId::CompareView {
            self.compare_state.update(cx, CompareState::reset);
        }
        let markers = demo_video_markers(true);
        self.demo_video
            .update(cx, |player, cx| player.set_markers(markers, cx));
        self.demo_search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.demo_input.update(cx, |state, cx| {
            state.set_value("Night Courier", window, cx);
        });
        self.demo_number.update(cx, |state, cx| {
            state.set_value("12", window, cx);
        });
        self.demo_textarea.update(cx, |state, cx| {
            state.set_value(
                "A calm studio workspace with semantic theme tokens.",
                window,
                cx,
            );
        });
        self.demo_select.update(cx, |state, cx| {
            state.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
        });
        self.split_state_h.update(cx, |state, cx| {
            state.clear();
            cx.notify();
        });
        self.split_state_v.update(cx, |state, cx| {
            state.clear();
            cx.notify();
        });
        self.mention_state.clear();
        self.refresh_mentions(cx);
    }

    fn refresh_mentions(&mut self, cx: &mut Context<Self>) {
        let candidates = self
            .mention_candidates
            .iter()
            .take(self.props.mention_count)
            .cloned()
            .collect();
        self.mention_state.refresh(candidates, 0..1);
        cx.notify();
    }

    fn render_top_bar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let style_control = SegmentedControl::new("playground-style", self.preference.style)
            .small()
            .item(SegmentedItem::text(StyleTheme::Precision, "Precision"))
            .item(SegmentedItem::text(StyleTheme::Tactile, "Tactile"))
            .on_change(cx.listener(|this, value: &StyleTheme, _, cx| {
                this.preference.style = *value;
                this.apply_theme(cx);
            }));

        let appearance_control =
            SegmentedControl::new("playground-appearance", self.preference.appearance)
                .small()
                .item(SegmentedItem::text(AppearanceMode::System, "System"))
                .item(SegmentedItem::text(AppearanceMode::Light, "Light"))
                .item(SegmentedItem::text(AppearanceMode::Dark, "Dark"))
                .on_change(cx.listener(|this, value: &AppearanceMode, _, cx| {
                    this.preference.appearance = *value;
                    this.apply_theme(cx);
                }));

        let motion_control = SegmentedControl::new("playground-motion", self.reduce_motion)
            .small()
            .item(SegmentedItem::text(
                ReduceMotionPreference::System,
                "Motion: Sys",
            ))
            .item(SegmentedItem::text(ReduceMotionPreference::Allow, "Allow"))
            .item(SegmentedItem::text(
                ReduceMotionPreference::Reduce,
                "Reduce",
            ))
            .on_change(cx.listener(|this, value: &ReduceMotionPreference, _, cx| {
                this.reduce_motion = *value;
                set_reduce_motion_preference(*value, cx);
                cx.notify();
            }));

        let palettes = h_flex()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap)
            .children(self.registry.palettes().map(|palette| {
                let id = palette.id.clone();
                let selected = self.preference.palette == id;
                let button = action_button(format!("playground-palette-{}", id.0), true, cx)
                    .small()
                    .label(palette.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preference.palette = id.clone();
                        this.apply_theme(cx);
                    }));
                if selected {
                    button.primary()
                } else {
                    button
                }
            }));

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.style.space.control_gap)
            .px(theme.style.space.panel_padding)
            .py(theme.style.space.control_gap)
            .bg(theme.colors.surface.panel)
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .child(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        typography(
                            div(),
                            TypographyRole::SectionTitle,
                            theme.style.default_size,
                            cx,
                        )
                        .child("Openflow Component Gallery"),
                    )
                    .child(StatusBadge::new(
                        StatusTone::Neutral,
                        SharedString::from(format!("{} items", CATALOG.len())),
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(style_control)
                    .child(appearance_control)
                    .child(palettes)
                    .child(motion_control),
            )
    }

    fn render_sidebar(&self, theme: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let query = self.sidebar_search.read(cx).value().trim().to_lowercase();
        let filtered = filtered_catalog(&query);
        let mut sidebar = AppSidebar::new("playground-sidebar").header(
            div().w_full().child(
                SearchField::new(&self.sidebar_search)
                    .small()
                    .clearable(true),
            ),
        );
        for category in StoryCategory::ALL {
            let items: Vec<&StoryEntry> = filtered
                .iter()
                .copied()
                .filter(|entry| entry.category == category)
                .collect();
            if items.is_empty() {
                continue;
            }
            let mut section = NavSection::new(format!("playground-cat-{}", category.label()))
                .title(category.label());
            for entry in items {
                let id = entry.id;
                section = section.item(
                    NavItem::new(
                        format!("playground-nav-{id:?}"),
                        concept(entry.icon),
                        entry.name,
                    )
                    .selected(self.active == id)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_story(id, cx);
                    })),
                );
            }
            sidebar = sidebar.section(section);
        }
        if filtered.is_empty() {
            sidebar =
                sidebar.section(NavSection::new("playground-empty").title("No components match"));
        }
        div()
            .h_full()
            .border_r(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .child(sidebar)
    }

    fn render_story_header(
        &self,
        entry: &StoryEntry,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let size = theme.style.default_size;
        h_flex()
            .w_full()
            .items_start()
            .justify_between()
            .gap(theme.style.space.section_gap)
            .child(
                v_flex()
                    .gap(theme.style.space.control_gap)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                typography(div(), TypographyRole::PageTitle, size, cx)
                                    .child(entry.name),
                            )
                            .child(
                                StatusBadge::new(entry.origin.tone(), entry.origin.label())
                                    .variant(StatusBadgeVariant::Soft),
                            )
                            .child(
                                StatusBadge::new(StatusTone::Neutral, entry.category.label())
                                    .variant(StatusBadgeVariant::Soft),
                            ),
                    )
                    .child(
                        typography(div(), TypographyRole::Body, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(if entry.id == StoryId::RollingNumber {
                                t!(entry.summary).into_owned()
                            } else {
                                entry.summary.to_owned()
                            }),
                    )
                    .child(
                        typography(div(), TypographyRole::Code, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(entry.module_path),
                    ),
            )
            .child(
                action_button("playground-reset-props", true, cx)
                    .small()
                    .label("Reset props")
                    .on_click(cx.listener(|this, _, window, cx| this.reset_props(window, cx))),
            )
    }

    fn render_preview_stage(
        &mut self,
        theme: &AppTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let preview = self.render_active_preview(theme, window, cx);
        let event_line = SharedString::from(format!(
            "Clicks: {}  |  Last event: {}",
            self.props.click_count, self.props.last_event
        ));
        Surface::new()
            .variant(SurfaceVariant::Card)
            .w_full()
            .gap(theme.style.space.section_gap)
            .child(SectionHeader::new("Preview").trailing(caption(event_line, cx)))
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .w_full()
                    .min_h(px(180.))
                    .items_center()
                    .justify_center()
                    .child(preview),
            )
    }

    fn render_controls_panel(
        &mut self,
        theme: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows = self.render_active_controls(theme, cx);
        Surface::new()
            .variant(SurfaceVariant::Card)
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                SectionHeader::new("Properties")
                    .description("Adjust props to inspect live theme and state changes."),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .children(rows),
            )
    }

    fn render_active_preview(
        &mut self,
        theme: &AppTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &self.props;
        match self.active {
            StoryId::Button => {
                let mut btn = action_button("demo-button", !p.disabled, cx)
                    .loading(p.loading)
                    .with_size(p.size)
                    .label("Run action")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.props.click_count += 1;
                        this.props.last_event = SharedString::from("Button clicked");
                        cx.notify();
                    }));
                if p.button_with_icon {
                    btn = btn.icon(Icon::new(concept(Concept::Run)));
                }
                btn = match p.button_kind {
                    ButtonKind::Primary => btn.primary(),
                    ButtonKind::Secondary => btn,
                    ButtonKind::Outline => btn,
                    ButtonKind::Ghost => btn.ghost(),
                    ButtonKind::Danger => btn.danger(),
                    ButtonKind::Link => btn.link(),
                };
                selected_control(btn, p.selected, cx).into_any_element()
            }
            StoryId::IconButton => {
                let record_click = cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.props.click_count += 1;
                    this.props.last_event = SharedString::from("IconButton clicked");
                    cx.notify();
                });
                let button = IconButton::new(
                    "demo-icon-button",
                    Icon::new(concept(p.icon_concept)),
                    SharedString::from(format!("{:?}", p.icon_concept)),
                )
                .variant(p.icon_variant)
                .with_size(p.size)
                .selected(p.selected)
                .disabled(p.disabled);
                if p.icon_confirming {
                    button.on_click_with_confirmation(
                        concept(Concept::Copied),
                        move |event, window, cx, confirmation| {
                            record_click(event, window, cx);
                            confirmation.confirm(window, cx);
                        },
                    )
                } else {
                    button.on_click(record_click)
                }
                .into_any_element()
            }
            StoryId::MultiStateButton => {
                let state = match p.multi_state {
                    MultiStateKind::Idle => ActionState::Idle,
                    MultiStateKind::Running => ActionState::Running {
                        progress: Some(0.45),
                    },
                    MultiStateKind::Done => ActionState::Done,
                    MultiStateKind::Failed => ActionState::Failed,
                };
                let mut button = MultiStateButton::new("demo-multi-state", state)
                    .with_size(p.size)
                    .disabled(p.disabled)
                    .label(ActionState::Idle, "Start")
                    .label(ActionState::Running { progress: None }, "Running 45%")
                    .label(ActionState::Done, "Completed")
                    .label(ActionState::Failed, "Failed")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.props.click_count += 1;
                        this.props.multi_state = match this.props.multi_state {
                            MultiStateKind::Idle => MultiStateKind::Running,
                            MultiStateKind::Running => MultiStateKind::Done,
                            MultiStateKind::Done => MultiStateKind::Failed,
                            MultiStateKind::Failed => MultiStateKind::Idle,
                        };
                        this.props.last_event =
                            SharedString::from(format!("state -> {:?}", this.props.multi_state));
                        cx.notify();
                    }));
                if p.multi_outline {
                    button = button.variant(ButtonVariant::Default);
                } else {
                    button = button.variant(ButtonVariant::Primary);
                }
                button.into_any_element()
            }
            StoryId::HoldToConfirm => {
                let confirm_view = cx.entity().downgrade();
                let cancel_view = cx.entity().downgrade();
                let mut button = HoldToConfirmButton::new("demo-hold-confirm", "Hold to delete")
                    .with_size(p.size)
                    .disabled(p.disabled)
                    .on_confirm(move |_, cx| {
                        if let Some(view) = confirm_view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.props.click_count += 1;
                                this.props.last_event = SharedString::from("Hold confirmed");
                                cx.notify();
                            });
                        }
                    })
                    .on_cancel(move |_, cx| {
                        if let Some(view) = cancel_view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.props.last_event = SharedString::from("Hold cancelled");
                                cx.notify();
                            });
                        }
                    });
                if p.hold_with_icon {
                    button = button.icon(Icon::new(concept(Concept::Delete)));
                }
                button.into_any_element()
            }
            StoryId::SearchField => div()
                .w(px(300.))
                .child(
                    SearchField::new(&self.demo_search)
                        .with_size(p.size)
                        .clearable(p.search_clearable)
                        .disabled(p.disabled),
                )
                .into_any_element(),
            StoryId::Input => div()
                .w(px(300.))
                .child(
                    InputField::new(&self.demo_input)
                        .with_size(p.size)
                        .invalid(p.field_invalid)
                        .read_only(p.field_read_only)
                        .disabled(p.disabled)
                        .cleanable(true)
                        .aria_label("Project name")
                        .when(p.field_prefix, |field| {
                            field.prefix(
                                typography(
                                    div(),
                                    TypographyRole::Body,
                                    theme.style.default_size,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child("$"),
                            )
                        }),
                )
                .into_any_element(),
            StoryId::Textarea => div()
                .w(px(380.))
                .child(
                    TextareaField::new(&self.demo_textarea)
                        .with_size(p.size)
                        .invalid(p.field_invalid)
                        .disabled(p.disabled),
                )
                .into_any_element(),
            StoryId::ComposerFrame => {
                let focused = p.composer_focused;
                let tray_enabled = p.composer_tray;
                let toolbar_enabled = p.composer_toolbar;
                let narrow = p.composer_narrow;
                let gap = theme.style.space.field_detail_gap;
                let content = div()
                    .w_full()
                    .min_w_0()
                    .py(theme.style.space.field_detail_gap)
                    .child(
                        typography(
                            div().min_w_0().truncate(),
                            TypographyRole::Control,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(t!("agent.composer.placeholder").into_owned()),
                    );
                let tray = h_flex()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(Size::Small)
                            .child("character/profile"),
                    )
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(Size::Small)
                            .child("rain-coat.png"),
                    );
                let model_label = SharedString::from(
                    t!("agent.model.trigger", model = "qwen3.8-flash-next").into_owned(),
                );
                let reasoning_label = SharedString::from(t!("agent.reasoning.high").into_owned());
                let reasoning_full = SharedString::from(
                    t!("agent.reasoning.trigger", level = reasoning_label.as_str()).into_owned(),
                );
                let permission_label = SharedString::from(t!("agent.permission.approve_for_me").into_owned());
                let permission_description = t!("agent.permission.approve_for_me_description").into_owned();
                let permission_tooltip = SharedString::from(
                    t!(
                        "agent.permission.tooltip",
                        name = permission_label.as_str(),
                        description = permission_description.as_str()
                    )
                    .into_owned(),
                );
                let permission_accessibility = SharedString::from(
                    t!("agent.permission.trigger_label", name = permission_label.as_str())
                        .into_owned(),
                );
                let usage_percent = crate::format::percentage(9);
                let usage_used = crate::format::tokens(18_000);
                let usage_limit = crate::format::tokens(200_000);
                let usage_label = SharedString::from(
                    t!(
                        "agent.context.label",
                        percent = usage_percent.as_str(),
                        used = usage_used.as_str(),
                        limit = usage_limit.as_str()
                    )
                    .into_owned(),
                );
                let model_trigger = SelectTrigger::new("demo-composer-model")
                    .variant(SelectTriggerVariant::Ghost)
                    .with_size(Size::Small)
                    .w_full()
                    .min_w_0()
                    .icon(Icon::new(concept(Concept::Model)))
                    .label("qwen3.8-flash-next")
                    .tooltip(model_label.clone())
                    .accessibility_label(model_label)
                    .selected(true)
                    .dropdown_menu(|menu, _, _| {
                        menu.item(PopupMenuItem::new("qwen3.8-flash-next"))
                    });
                let reasoning_trigger = SelectTrigger::new("demo-composer-reasoning")
                    .variant(SelectTriggerVariant::Ghost)
                    .with_size(Size::Small)
                    .icon(Icon::new(concept(Concept::Thinking)))
                    .when(!narrow, |trigger| trigger.label(reasoning_label))
                    .tooltip(reasoning_full.clone())
                    .accessibility_label(reasoning_full)
                    .selected(true)
                    .dropdown_menu(|menu, _, _| {
                        menu.item(PopupMenuItem::new(
                            t!("agent.reasoning.high").into_owned(),
                        ))
                    });
                let permission_trigger = SelectTrigger::new("demo-composer-permission")
                    .variant(SelectTriggerVariant::Ghost)
                    .with_size(Size::Small)
                    .icon(Icon::new(concept(Concept::PermissionAuto)))
                    .tooltip(permission_tooltip)
                    .accessibility_label(permission_accessibility)
                    .dropdown_menu(move |menu, _, _| {
                        menu.item(PopupMenuItem::new(permission_label.clone()))
                    });
                let usage = Button::new("demo-composer-usage")
                    .ghost()
                    .compact()
                    .with_size(Size::Small)
                    .accessibility_label(usage_label.clone())
                    .tooltip(usage_label.clone())
                    .child(
                        ProgressCircle::new("demo-composer-context")
                            .small()
                            .value(9.)
                            .color(theme.colors.text.muted)
                            .accessibility_label(usage_label),
                    )
                    .child(
                        typography(
                            div(),
                            TypographyRole::Metadata,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(SharedString::from(usage_percent)),
                    );
                let toolbar = v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(gap)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(gap)
                            .child(div().flex_1().min_w_0().child(model_trigger))
                            .child(reasoning_trigger)
                            .child(permission_trigger),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(gap)
                            .child(usage)
                            .child(div().flex_1())
                            .child(
                                action_button("demo-composer-send", true, cx)
                                    .primary()
                                    .small()
                                    .label(t!("agent.composer.send").into_owned())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.props.click_count += 1;
                                        this.props.last_event =
                                            SharedString::from("Composer action");
                                        cx.notify();
                                    })),
                            ),
                    );
                let frame = ComposerFrame::new("demo-composer-frame")
                    .focused(focused)
                    .child(content)
                    .when(tray_enabled, |frame| frame.tray(tray))
                    .when(toolbar_enabled, |frame| frame.toolbar(toolbar));
                div()
                    .w(px(if narrow { 320. } else { 400. }))
                    .child(frame)
                    .into_any_element()
            }
            StoryId::Select => div()
                .w(px(260.))
                .child(
                    SelectField::new(&self.demo_select)
                        .with_size(p.size)
                        .invalid(p.field_invalid)
                        .cleanable(true)
                        .placeholder("Select style")
                        .accessibility_label("Style")
                        .disabled(p.disabled),
                )
                .into_any_element(),
            StoryId::SelectTrigger => div()
                .w(px(260.))
                .child(
                    SelectTrigger::new("demo-select-trigger")
                        .variant(p.select_trigger_variant)
                        .with_size(p.size)
                        .invalid(p.field_invalid)
                        .selected(p.selected)
                        .disabled(p.disabled)
                        .label("Precision")
                        .placeholder("Choose style")
                        .icon(Icon::new(concept(Concept::Appearance)))
                        .accessibility_label("Style")
                        .tooltip("Change style")
                        .dropdown_menu(|menu, _, _| menu.item(PopupMenuItem::new("Precision"))),
                )
                .into_any_element(),
            StoryId::NumberField => div()
                .w(px(260.))
                .child(
                    NumberField::new(&self.demo_number)
                        .with_size(p.size)
                        .invalid(p.field_invalid)
                        .suffix("kg")
                        .aria_label("Weight")
                        .disabled(p.disabled),
                )
                .into_any_element(),
            StoryId::CheckboxField => {
                let checked = p.checkbox_checked;
                let indeterminate = p.checkbox_indeterminate;
                let selected = p.selected;
                let disabled = p.disabled;
                let size = p.size;
                v_flex()
                    .gap(theme.style.space.control_gap)
                    .child(
                        CheckboxField::new("demo-checkbox", checked)
                            .label("Enable auto-save")
                            .indeterminate(indeterminate)
                            .with_size(size)
                            .disabled(disabled)
                            .on_change(cx.listener(|this, next, _, cx| {
                                this.props.checkbox_checked = *next;
                                this.props.last_event =
                                    SharedString::from(format!("checked = {next}"));
                                cx.notify();
                            })),
                    )
                    .child(
                        CheckboxField::new("demo-checkbox-unlabeled", selected)
                            .accessibility_label("Unlabeled checkbox")
                            .with_size(size)
                            .disabled(disabled)
                            .on_change(cx.listener(|this, next, _, cx| {
                                this.props.selected = *next;
                                this.props.last_event =
                                    SharedString::from(format!("selected = {next}"));
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            StoryId::MentionPicker => {
                let view = cx.entity().downgrade();
                let drill_view = cx.entity().downgrade();
                let back_view = cx.entity().downgrade();
                let picker = MentionPicker::new("demo-mention-picker", &self.mention_state)
                    .on_pick(move |index, _, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.mention_state.select(index);
                                let address = this
                                    .mention_state
                                    .selected()
                                    .map(|candidate| candidate.address().to_owned())
                                    .unwrap_or_default();
                                this.props.last_event =
                                    SharedString::from(format!("mention = {address}"));
                                cx.notify();
                            });
                        }
                    })
                    .on_back(move |_, cx| {
                        if let Some(view) = back_view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.props.last_event =
                                    SharedString::from("back".to_owned());
                                cx.notify();
                            });
                        }
                    });
                let picker = if p.mention_drill {
                    picker.on_drill(move |index, _, cx| {
                        if let Some(view) = drill_view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.mention_state.select(index);
                                let address = this
                                    .mention_state
                                    .selected()
                                    .map(|candidate| candidate.address().to_owned())
                                    .unwrap_or_default();
                                this.props.last_event =
                                    SharedString::from(format!("drill = {address}"));
                                cx.notify();
                            });
                        }
                    })
                } else {
                    picker
                };
                v_flex()
                    .w_full()
                    .max_w(if p.mention_compact {
                        px(220.)
                    } else {
                        px(520.)
                    })
                    .gap(theme.style.space.control_gap)
                    .child(picker)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                ReferenceChip::new(
                                    "demo-reference-chip",
                                    "林霄 · 少年",
                                    "Entity 林霄 · 少年",
                                    ReferenceCategory::Entity,
                                )
                                .preview("主角，左眉尾有一道浅疤"),
                            )
                            .child(
                                ReferenceChip::new(
                                    "demo-reference-chip-warning",
                                    "shared-shot",
                                    "Found on several canvases: a, b",
                                    ReferenceCategory::Unknown,
                                )
                                .warning(true)
                                .preview("Found on several canvases: a, b"),
                            )
                            .child(
                                ReferenceChip::new(
                                    "demo-reference-chip-invalid",
                                    "missing",
                                    "Invalid reference: missing",
                                    ReferenceCategory::Unknown,
                                )
                                .invalid(true)
                                .preview("Reference not found: missing"),
                            ),
                    )
                    .when(p.reference_inline, |column| {
                        let size = theme.style.default_size;
                        let inline_gap = theme.style.space.field_detail_gap;
                        column.child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .child(
                                    typography(div(), TypographyRole::Body, size, cx)
                                        .child(SharedString::from("Compare")),
                                )
                                .child(
                                    div().flex_shrink_0().ml(inline_gap).mr(inline_gap).child(
                                        ReferenceChip::new(
                                            "demo-reference-chip-inline",
                                            "林霄 · 少年",
                                            "Entity 林霄 · 少年",
                                            ReferenceCategory::Entity,
                                        )
                                        .inline()
                                        .preview("主角，左眉尾有一道浅疤"),
                                    ),
                                )
                                .child(
                                    typography(div(), TypographyRole::Body, size, cx)
                                        .child(SharedString::from("with")),
                                )
                                .child(
                                    div().flex_shrink_0().ml(inline_gap).child(
                                        ReferenceChip::new(
                                            "demo-reference-chip-inline-warning",
                                            "shared-shot",
                                            "Found on several canvases: a, b",
                                            ReferenceCategory::Unknown,
                                        )
                                        .inline()
                                        .warning(true)
                                        .preview("Found on several canvases: a, b"),
                                    ),
                                )
                                .child(
                                    typography(div(), TypographyRole::Body, size, cx)
                                        .child(SharedString::from(".")),
                                ),
                        )
                    })
                    .into_any_element()
            }
            StoryId::ReferenceDetails => {
                let content = if p.reference_broken {
                    ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}")
                        .category(category_name(app::SymbolCategory::Variant))
                        .diagnostic(diagnostic_message("project_model.ref.root_missing"))
                        .detail("linxiao")
                } else {
                    ReferenceDetailsContent::new("林霄 · 老年", "@{linxiao/elder}")
                        .category(category_name(app::SymbolCategory::Variant))
                };
                let options = ReferenceEditOptions::default()
                    .with_choices(
                        ReferenceEditField::Variant,
                        vec![
                            ReferenceEditChoice::new("少年", "linxiao", "@{linxiao}", false),
                            ReferenceEditChoice::new(
                                "老年",
                                "linxiao/elder",
                                "@{linxiao/elder}",
                                true,
                            ),
                        ],
                    )
                    .with_choices(
                        ReferenceEditField::Media,
                        vec![
                            ReferenceEditChoice::new(
                                "无媒体",
                                "linxiao/elder",
                                "@{linxiao/elder}",
                                true,
                            ),
                            ReferenceEditChoice::new(
                                "雨夜片段",
                                "linxiao/elder/rain",
                                "@{linxiao/elder/rain}",
                                false,
                            ),
                        ],
                    )
                    .with_choices(
                        ReferenceEditField::Selector,
                        vec![
                            ReferenceEditChoice::new(
                                "无选择器",
                                "linxiao/elder",
                                "@{linxiao/elder}",
                                true,
                            ),
                            ReferenceEditChoice::new(
                                "描述",
                                "linxiao/elder#desc",
                                "@{linxiao/elder#desc}",
                                false,
                            ),
                            ReferenceEditChoice::new(
                                "图",
                                "linxiao/elder#image",
                                "@{linxiao/elder#image}",
                                false,
                            ),
                        ],
                    );
                let cursor = ReferenceEditCursor::new()
                    .with_active(Some(ReferenceEditField::Variant))
                    .with_highlighted(ReferenceEditField::Variant, 1)
                    .with_highlighted(ReferenceEditField::Media, 1)
                    .with_highlighted(ReferenceEditField::Selector, 1);
                let view = cx.entity().downgrade();
                let panel = ReferenceDetailsPanel::new("demo-reference-details", &content);
                let panel = if p.reference_broken || !p.reference_editing {
                    panel
                } else {
                    panel.editing(options, cursor)
                };
                div()
                    .w(px(360.))
                    .child(
                        panel
                            .on_jump({
                                let view = view.clone();
                                move |_, cx| {
                                    if let Some(view) = view.upgrade() {
                                        view.update(cx, |this, cx| {
                                            this.props.last_event =
                                                SharedString::from("reference jump requested");
                                            cx.notify();
                                        });
                                    }
                                }
                            })
                            .on_edit(move |_, choice, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.props.last_event = SharedString::from(format!(
                                            "reference edit = {}",
                                            choice.value()
                                        ));
                                        cx.notify();
                                    });
                                }
                            }),
                    )
                    .into_any_element()
            }
            StoryId::Switch => {
                let view = cx.entity().downgrade();
                h_flex()
                    .w_full()
                    .max_w(px(420.))
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        SwitchField::new("demo-switch", p.switch_checked)
                            .label("Enable feature")
                            .description("Show the feature across the workspace.")
                            .with_size(p.size)
                            .disabled(p.disabled)
                            .on_change(move |checked, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.props.switch_checked = *checked;
                                        this.props.last_event =
                                            SharedString::from(format!("checked = {checked}"));
                                        cx.notify();
                                    });
                                }
                            }),
                    )
                    .child(caption(
                        if p.switch_checked {
                            "Enabled"
                        } else {
                            "Disabled"
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            StoryId::SegmentedControl => {
                let mut seg = SegmentedControl::new("demo-segmented", p.segmented_value)
                    .full_width(p.segment_full)
                    .with_size(p.size)
                    .disabled(p.disabled)
                    .on_change(cx.listener(|this, value: &&'static str, _, cx| {
                        this.props.segmented_value = *value;
                        this.props.last_event = SharedString::from(format!("segment = {value}"));
                        cx.notify();
                    }));
                if p.segmented_icon_mode {
                    seg = seg
                        .item(SegmentedItem::icon(
                            "canvas",
                            Icon::new(concept(Concept::Canvas)),
                            "Canvas",
                        ))
                        .item(SegmentedItem::icon(
                            "document",
                            Icon::new(concept(Concept::Document)),
                            "Document",
                        ))
                        .item(SegmentedItem::icon(
                            "agent",
                            Icon::new(concept(Concept::Assistant)),
                            "Agent",
                        ));
                } else {
                    seg = seg
                        .item(SegmentedItem::text("canvas", "Canvas"))
                        .item(SegmentedItem::text("document", "Document"))
                        .item(SegmentedItem::text("agent", "Agent"));
                }
                v_flex().w_full().child(seg).into_any_element()
            }
            StoryId::ChoiceAndSwatch => {
                let swatches = [
                    ("Accent", theme.colors.accent.default),
                    ("Info", theme.colors.status.info),
                    ("Success", theme.colors.status.success),
                    ("Warning", theme.colors.status.warning),
                    ("Danger", theme.colors.status.danger),
                ];
                v_flex()
                    .items_center()
                    .gap(theme.style.space.section_gap)
                    .child(
                        h_flex()
                            .gap(theme.style.space.control_gap)
                            .child(
                                ChoiceCard::new("demo-choice-precision", "Precision")
                                    .when(p.choice_preview, |card| {
                                        card.preview(
                                            ThemePreview::new(theme).style(StyleTheme::Precision),
                                        )
                                    })
                                    .selected(p.choice_style == StyleTheme::Precision)
                                    .disabled(p.disabled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.props.choice_style = StyleTheme::Precision;
                                        this.props.last_event =
                                            SharedString::from("ChoiceCard -> Precision");
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ChoiceCard::new("demo-choice-tactile", "Tactile")
                                    .when(p.choice_preview, |card| {
                                        card.preview(
                                            ThemePreview::new(theme).style(StyleTheme::Tactile),
                                        )
                                    })
                                    .selected(p.choice_style == StyleTheme::Tactile)
                                    .disabled(p.disabled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.props.choice_style = StyleTheme::Tactile;
                                        this.props.last_event =
                                            SharedString::from("ChoiceCard -> Tactile");
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .children(swatches.into_iter().enumerate().map(
                                |(index, (label, color))| {
                                    ColorSwatch::new(format!("demo-swatch-{index}"), color, label)
                                        .selected(p.swatch_index == index)
                                        .disabled(p.disabled)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.props.swatch_index = index;
                                            this.props.last_event = SharedString::from(format!(
                                                "ColorSwatch -> {label}"
                                            ));
                                            cx.notify();
                                        }))
                                },
                            )),
                    )
                    .into_any_element()
            }
            StoryId::OptionCard => {
                let media_source = self.compare_images.first().map(|(item, presentation)| {
                    (item.source().clone(), item.asset_type(), presentation.clone())
                });
                let media_for = |id: &'static str| -> Option<AnyElement> {
                    if !p.option_media || p.option_missing_media {
                        return None;
                    }
                    let (source, asset_type, presentation) = media_source.clone()?;
                    Some(
                        MediaFrame::new(id, source)
                            .asset_type(asset_type)
                            .fit(MediaFit::Cover)
                            .fill_container()
                            .presentation(presentation)
                            .show_state_icon(false)
                            .show_state_copy(false)
                            .into_any_element(),
                    )
                };
                let mut first = OptionCard::new("demo-option-card-1", "Rain coat")
                    .multiple(p.option_multi)
                    .selected(p.selected)
                    .disabled(p.disabled)
                    .media_missing(p.option_missing_media)
                    .image_first(p.option_image_first)
                    .focused(p.selected);
                if p.option_recommended {
                    first = first.recommended(
                        t!("agent.question.recommended").into_owned(),
                    );
                }
                if p.option_description {
                    first = first
                        .description("Oiled canvas rain coat with rain beads catching the lantern light.");
                }
                if let Some(media) = media_for("demo-option-media-1") {
                    first = first.media(media);
                }
                let first = first.on_click(cx.listener(|this, _, _, cx| {
                    this.props.selected = true;
                    this.props.last_event = SharedString::from("OptionCard -> Rain coat");
                    cx.notify();
                }));
                let mut second = OptionCard::new("demo-option-card-2", "Cyan linen robe")
                    .multiple(p.option_multi)
                    .selected(false)
                    .disabled(p.disabled)
                    .media_missing(p.option_missing_media)
                    .image_first(p.option_image_first);
                if p.option_description {
                    second = second.description(
                        "Keeps the cyan linen continuity established in the earlier shots.",
                    );
                }
                if let Some(media) = media_for("demo-option-media-2") {
                    second = second.media(media);
                }
                let second = second.on_click(cx.listener(|this, _, _, cx| {
                    this.props.selected = false;
                    this.props.last_event = SharedString::from("OptionCard -> Cyan linen robe");
                    cx.notify();
                }));
                div()
                    .w_full()
                    .min_w_0()
                    .grid()
                    .grid_cols(if p.option_media && p.option_image_first { 2 } else { 1 })
                    .gap(theme.style.space.control_gap)
                    .child(first)
                    .child(second)
                    .into_any_element()
            }
            StoryId::Forms => {
                let mut field = Field::new("Workspace name")
                    .id("demo-rejection-field")
                    .rejection_generation(p.field_rejection_generation);
                if p.field_required {
                    field = field.required();
                }
                if p.field_description {
                    field = field.description("Displayed on the Home screen and window title.");
                }
                if p.field_invalid {
                    field = field.error(Some(SharedString::from("Workspace name is required.")));
                }
                field = field.child(
                    InputField::new(&self.demo_input)
                        .with_size(theme.style.default_size)
                        .invalid(p.field_invalid)
                        .disabled(p.disabled)
                        .aria_label("Workspace name"),
                );
                v_flex()
                    .w_full()
                    .max_w(px(520.))
                    .gap(theme.style.space.control_gap)
                    .child(
                        FormSection::new("demo-form-section")
                            .title("Project configuration")
                            .description(
                                "Shared form layout with Field, SettingRow and FormActions.",
                            )
                            .collapsible(p.form_collapsible)
                            .child(FieldRow::new().child(field))
                            .child(
                                SettingRow::new("Auto-save snapshots")
                                    .description("Save checkpoints automatically on idle.")
                                    .control(
                                        action_button("demo-form-setting-btn", !p.disabled, cx)
                                            .small()
                                            .label("Configure"),
                                    ),
                            ),
                    )
                    .child(
                        FormActions::new()
                            .secondary(
                                action_button("demo-form-cancel", !p.disabled, cx)
                                    .label("Cancel"),
                            )
                            .primary(
                                action_button("demo-form-save", !p.disabled, cx)
                                    .primary()
                                    .label("Save changes")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.props.field_invalid = true;
                                        this.props.field_rejection_generation =
                                            this.props.field_rejection_generation.saturating_add(1);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            StoryId::Surface => {
                if p.surface_interactive {
                    Surface::new()
                        .variant(p.surface_variant)
                        .when(p.surface_clip, |surface| {
                            surface.padding(gpui_kit::Pixels::ZERO).overflow_hidden()
                        })
                        .interactive("demo-surface-interactive")
                        .w(px(260.))
                        .h(px(110.))
                        .selected(p.selected)
                        .disabled(p.disabled)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.props.selected = !this.props.selected;
                            this.props.click_count += 1;
                            this.props.last_event = SharedString::from(format!(
                                "InteractiveSurface selected = {}",
                                this.props.selected
                            ));
                            cx.notify();
                        }))
                        .child(caption(format!("Interactive {:?}", p.surface_variant), cx))
                        .into_any_element()
                } else {
                    Surface::new()
                        .variant(p.surface_variant)
                        .when(p.surface_clip, |surface| {
                            surface.padding(gpui_kit::Pixels::ZERO).overflow_hidden()
                        })
                        .w(px(260.))
                        .h(px(110.))
                        .child(caption(format!("{:?} surface", p.surface_variant), cx))
                        .into_any_element()
                }
            }
            StoryId::FeatureAndScroller => {
                let cards: Vec<AnyElement> = (0..p.feature_items)
                    .map(|index| {
                        Surface::new()
                            .variant(SurfaceVariant::Card)
                            .w_full()
                            .min_h(px(96.))
                            .items_center()
                            .justify_center()
                            .child(caption(format!("Item {}", index + 1), cx))
                            .into_any_element()
                    })
                    .collect();
                let strip_cards: Vec<AnyElement> = (0..5)
                    .map(|index| {
                        Surface::new()
                            .variant(SurfaceVariant::Card)
                            .h(px(88.))
                            .items_center()
                            .justify_center()
                            .child(caption(format!("Card {}", index + 1), cx))
                            .into_any_element()
                    })
                    .collect();
                let mut row = FeatureRow::new("demo-feature-row");
                if p.feature_present {
                    row = row.feature(
                        Surface::new()
                            .variant(SurfaceVariant::Raised)
                            .w_full()
                            .min_h(px(120.))
                            .p(theme.style.space.panel_padding)
                            .gap(theme.style.space.control_gap)
                            .child(SectionHeader::new("Featured project"))
                            .child(caption("The feature card spans two columns.", cx)),
                    );
                }
                let scroller = HorizontalScroller::new("demo-horizontal-scroller")
                    .item_width(px(160.))
                    .children(strip_cards)
                    .when(p.feature_fade, |scroller| {
                        scroller.fade_color(theme.home_background())
                    });
                v_flex()
                    .w_full()
                    .gap(theme.style.space.section_gap)
                    .child(row.items(cards))
                    .child(
                        SectionHeader::new("HorizontalScroller")
                            .description("Arrow keys scroll when the strip is focused."),
                    )
                    .child(
                        div()
                            .w_full()
                            .when(p.feature_fade, |panel| {
                                panel
                                    .bg(theme.home_background())
                                    .p(theme.style.space.control_gap)
                            })
                            .child(scroller),
                    )
                    .into_any_element()
            }
            StoryId::Split => {
                let split = if p.split_vertical {
                    AppSplit::vertical("demo-split-v", &self.split_state_v).available(px(260.))
                } else {
                    AppSplit::horizontal("demo-split-h", &self.split_state_h).available(px(560.))
                };
                let mut split = split.main(
                    px(160.),
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(caption("Main workspace", cx)),
                );
                if p.split_left {
                    split = split.panel(
                        SplitPanel::new("demo-split-left")
                            .side(Side::Left)
                            .default(px(140.))
                            .range(px(96.)..px(220.))
                            .child(
                                Surface::new()
                                    .variant(SurfaceVariant::Card)
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .child(caption("Left panel", cx)),
                            ),
                    );
                }
                if p.split_right {
                    split = split.panel(
                        SplitPanel::new("demo-split-right")
                            .side(Side::Right)
                            .default(px(160.))
                            .range(px(96.)..px(220.))
                            .child(
                                Surface::new()
                                    .variant(SurfaceVariant::Card)
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .child(caption("Right panel", cx)),
                            ),
                    );
                }
                div().w_full().h(px(260.)).child(split).into_any_element()
            }
            StoryId::SectionAndToolbar => {
                let mut header = SectionHeader::new("Recent projects");
                if p.section_description {
                    header = header.description("Pick up where you left off across workspaces.");
                }
                if p.section_trailing {
                    header = header.trailing(
                        action_button("demo-section-trailing", true, cx)
                            .ghost()
                            .small()
                            .label("View all"),
                    );
                }
                v_flex()
                    .w_full()
                    .max_w(px(520.))
                    .gap(theme.style.space.section_gap)
                    .child(header)
                    .child(
                        FloatingToolbar::new("demo-floating-toolbar")
                            .child(IconButton::new(
                                "demo-tb-add",
                                Icon::new(concept(Concept::Add)),
                                "Add node",
                            ))
                            .child(ToolbarSeparator::new())
                            .child(IconButton::new(
                                "demo-tb-search",
                                Icon::new(concept(Concept::Search)),
                                "Search",
                            ))
                            .child(IconButton::new(
                                "demo-tb-settings",
                                Icon::new(concept(Concept::Settings)),
                                "Settings",
                            )),
                    )
                    .into_any_element()
            }
            StoryId::PanelHeader => {
                let title = if p.panel_header_long_title {
                    "A long conversation title that truncates while the full title stays in its tooltip"
                } else {
                    "Conversation"
                };
                let back_view = cx.entity().downgrade();
                let header = PanelHeader::new("demo-panel-title")
                    .title(title)
                    .when(p.panel_header_back, |header| {
                        header.back("demo-panel-back", "Back", move |_, _, cx| {
                            if let Some(view) = back_view.upgrade() {
                                view.update(cx, |this, cx| {
                                    this.props.click_count += 1;
                                    this.props.last_event = SharedString::from("PanelHeader back");
                                    cx.notify();
                                });
                            }
                        })
                    })
                    .when(p.panel_header_trailing, |header| {
                        header
                            .trailing(
                                action_button("demo-panel-new-chat", true, cx)
                                    .icon(Icon::new(concept(Concept::Add)))
                                    .label("New chat")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.props.click_count += 1;
                                        this.props.last_event =
                                            SharedString::from("PanelHeader New chat");
                                        cx.notify();
                                    })),
                            )
                            .trailing(
                                IconButton::new(
                                    "demo-panel-history",
                                    concept(Concept::History),
                                    "Conversation history",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.props.click_count += 1;
                                    this.props.last_event =
                                        SharedString::from("PanelHeader history");
                                    cx.notify();
                                })),
                            )
                            .trailing(
                                IconButton::new(
                                    "demo-panel-menu",
                                    concept(Concept::More),
                                    "Conversation menu",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.props.click_count += 1;
                                    this.props.last_event =
                                        SharedString::from("PanelHeader menu");
                                    cx.notify();
                                })),
                            )
                    });
                div()
                    .w(px(if p.panel_header_narrow { 320. } else { 480. }))
                    .child(
                        Surface::new()
                            .variant(SurfaceVariant::Inset)
                            .padding(gpui_kit::Pixels::ZERO)
                            .overflow_hidden()
                            .child(header),
                    )
                    .into_any_element()
            }
            StoryId::FilterAndSelection => {
                let chips = h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        FilterChip::new("demo-chip-all", "All")
                            .selected(p.filter_choice == "all")
                            .disabled(p.disabled)
                            .leading(
                                div()
                                    .size(theme.style.size_metrics(p.size).gap)
                                    .rounded_full()
                                    .bg(theme.colors.accent.default),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.props.filter_choice = "all";
                                this.props.last_event = SharedString::from("chip = all");
                                cx.notify();
                            })),
                    )
                    .child(
                        FilterChip::new("demo-chip-images", "Images")
                            .with_size(p.size)
                            .icon(Icon::new(concept(Concept::Image)))
                            .selected(p.filter_choice == "images")
                            .disabled(p.disabled)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.props.filter_choice = "images";
                                this.props.last_event = SharedString::from("chip = images");
                                cx.notify();
                            })),
                    )
                    .child(
                        FilterChip::new("demo-chip-videos", "Videos")
                            .with_size(p.size)
                            .selected(p.filter_choice == "videos")
                            .disabled(p.disabled)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.props.filter_choice = "videos";
                                this.props.last_event = SharedString::from("chip = videos");
                                cx.notify();
                            })),
                    )
                    .child(
                        ToggleGroup::new().child(
                            ToggleChip::new("demo-toggle-chip", "Pinned")
                                .with_size(p.size)
                                .icon(Icon::new(concept(Concept::SnapToGrid)))
                                .selected(p.selected)
                                .disabled(p.disabled)
                                .on_change(cx.processor(|this, next: bool, _, cx| {
                                    this.props.selected = next;
                                    this.props.last_event =
                                        SharedString::from(format!("pinned = {next}"));
                                    cx.notify();
                                })),
                        ),
                    );
                let width_box = div().w_full().max_w(px(620.));
                let bar = if p.show_selection_bar {
                    width_box
                        .child(
                            SelectionBar::new("demo-selection-bar", p.selection_count)
                                .on_clear(cx.listener(|this, _, _, cx| {
                                    this.props.show_selection_bar = false;
                                    this.props.last_event = SharedString::from("Selection cleared");
                                    cx.notify();
                                }))
                                .actions(
                                    action_button("demo-sel-copy", true, cx)
                                        .small()
                                        .label("Duplicate"),
                                )
                                .danger(
                                    action_button("demo-sel-delete", true, cx)
                                        .danger()
                                        .small()
                                        .label("Delete"),
                                ),
                        )
                        .into_any_element()
                } else {
                    width_box
                        .child(
                            FilterBar::new("demo-filter-bar")
                                .search(SearchField::new(&self.demo_search).clearable(true))
                                .filters(
                                    SegmentedControl::new("demo-filter-seg", p.filter_choice)
                                        .item(SegmentedItem::text("all", "All"))
                                        .item(SegmentedItem::text("images", "Images"))
                                        .item(SegmentedItem::text("videos", "Videos"))
                                        .on_change(cx.listener(
                                            |this, value: &&'static str, _, cx| {
                                                this.props.filter_choice = *value;
                                                this.props.last_event =
                                                    SharedString::from(format!("filter = {value}"));
                                                cx.notify();
                                            },
                                        )),
                                )
                                .sort(
                                    action_button("demo-filter-sort", true, cx)
                                        .ghost()
                                        .label("Newest"),
                                ),
                        )
                        .into_any_element()
                };
                v_flex()
                    .w_full()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(chips)
                    .child(bar)
                    .into_any_element()
            }
            StoryId::Tabs => {
                let mut tabs = Tabs::new("demo-tabs")
                    .variant(p.tabs_variant)
                    .menu(p.tabs_menu)
                    .menu_label("All tabs")
                    .selected_index(p.tab_order.iter().position(|tab| *tab == p.tab_index))
                    .max_width(px(200.))
                    .on_reorder({
                        let gallery = cx.entity().downgrade();
                        move |from, to, _, cx| {
                            if let Some(gallery) = gallery.upgrade() {
                                gallery.update(cx, |this, cx| {
                                    let order = &mut this.props.tab_order;
                                    if from < to {
                                        order[from..=to].rotate_left(1);
                                    } else {
                                        order[to..=from].rotate_right(1);
                                    }
                                    this.props.last_event =
                                        SharedString::from(format!("tab moved {from} to {to}"));
                                    cx.notify();
                                });
                            }
                        }
                    })
                    .on_select(cx.processor(|this, index: usize, _, cx| {
                        this.props.tab_index = this.props.tab_order[index];
                        this.props.last_event =
                            SharedString::from(format!("tab index = {index}"));
                        cx.notify();
                    }));
                let canvas = if p.tabs_icons {
                    TabItem::new("Canvas").icon(Icon::new(concept(Concept::Canvas)))
                } else {
                    TabItem::new("Canvas")
                };
                let document = if p.tabs_icons {
                    TabItem::new("Document").icon(Icon::new(concept(Concept::Document)))
                } else {
                    TabItem::new("Document")
                };
                let close = |id: &'static str| {
                    cx.listener(move |this, _, _, cx| {
                        this.props.last_event = SharedString::from(id);
                        cx.notify();
                    })
                };
                let canvas = canvas.tooltip("canvases/main/canvas.json").closable(
                    "demo-tab-close-canvas",
                    "Close Canvas",
                    close("close Canvas"),
                );
                let document = document.modified(true).closable(
                    "demo-tab-close-document",
                    "Close Document",
                    close("close Document"),
                );
                let split = if p.tabs_icons {
                    TabItem::new("Split").icon(Icon::new(concept(Concept::Group)))
                } else {
                    TabItem::new("Split")
                };
                let mut items = [Some(canvas), Some(document), Some(split.disabled(p.disabled))];
                for index in p.tab_order {
                    if let Some(item) = items[index].take() {
                        tabs = tabs.item(item);
                    }
                }
                tabs.into_any_element()
            }
            StoryId::Menu => {
                let gallery = cx.entity().downgrade();
                let checked = p.menu_checked;
                let disabled = p.menu_disabled;
                action_button("demo-menu-trigger", true, cx)
                    .label("Open AppMenu")
                    .dropdown_menu(move |menu, window, cx| {
                        let rename_view = gallery.clone();
                        let duplicate_view = gallery.clone();
                        let projects_view = gallery.clone();
                        let archive_view = gallery.clone();
                        let delete_view = gallery.clone();
                        AppMenu::new()
                            .item(
                                AppMenuItem::new("Rename")
                                    .concept(Concept::Document)
                                    .checked(checked)
                                    .on_select(move |_, _, cx| {
                                        if let Some(view) = rename_view.upgrade() {
                                            view.update(cx, |this, cx| {
                                                this.props.last_event =
                                                    SharedString::from("menu = Rename");
                                                cx.notify();
                                            });
                                        }
                                    }),
                            )
                            .item(
                                AppMenuItem::new("Duplicate")
                                    .concept(Concept::Copy)
                                    .on_select(move |_, _, cx| {
                                        if let Some(view) = duplicate_view.upgrade() {
                                            view.update(cx, |this, cx| {
                                                this.props.last_event =
                                                    SharedString::from("menu = Duplicate");
                                                cx.notify();
                                            });
                                        }
                                    }),
                            )
                            .item(
                                AppMenuItem::new("Archive")
                                    .concept(Concept::Folder)
                                    .disabled(disabled),
                            )
                            .separator()
                            .submenu_with_concept(
                                Concept::Folder,
                                "Move to",
                                AppMenu::new()
                                    .item(
                                        AppMenuItem::new("Projects")
                                            .concept(Concept::Projects)
                                            .on_select(move |_, _, cx| {
                                                if let Some(view) = projects_view.upgrade() {
                                                    view.update(cx, |this, cx| {
                                                        this.props.last_event = SharedString::from(
                                                            "menu = Move to / Projects",
                                                        );
                                                        cx.notify();
                                                    });
                                                }
                                            }),
                                    )
                                    .item(
                                        AppMenuItem::new("Archive")
                                            .concept(Concept::Folder)
                                            .on_select(move |_, _, cx| {
                                                if let Some(view) = archive_view.upgrade() {
                                                    view.update(cx, |this, cx| {
                                                        this.props.last_event = SharedString::from(
                                                            "menu = Move to / Archive",
                                                        );
                                                        cx.notify();
                                                    });
                                                }
                                            }),
                                    ),
                            )
                            .item(
                                AppMenuItem::new("Delete")
                                    .concept(Concept::Delete)
                                    .danger()
                                    .on_select(move |_, _, cx| {
                                        if let Some(view) = delete_view.upgrade() {
                                            view.update(cx, |this, cx| {
                                                this.props.last_event =
                                                    SharedString::from("menu = Delete");
                                                cx.notify();
                                            });
                                        }
                                    }),
                            )
                            .build_in(menu, window, cx)
                    })
                    .into_any_element()
            }
            StoryId::Sidebar => {
                let collapsed = p.sidebar_collapsed;
                let profile = navigation_profile(theme, collapsed);
                let header = h_flex()
                    .h(profile.height)
                    .w_full()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .when(collapsed, |row| row.justify_center())
                    .child(Icon::new(concept(Concept::Sidebar)).with_size(Size::Medium))
                    .when(!collapsed, |row| {
                        row.child(
                            typography(
                                div(),
                                TypographyRole::Navigation,
                                theme.style.default_size,
                                cx,
                            )
                            .child("Openflow"),
                        )
                    });
                let recent = NavSection::new("demo-sidebar-recent");
                let recent = if p.nav_title {
                    recent.title(t!("shell.sidebar.recent").into_owned())
                } else {
                    recent
                };
                let sidebar = AppSidebar::new("demo-sidebar")
                    .collapsed(collapsed)
                    .header(header)
                    .section(
                        NavSection::new("demo-sidebar-main")
                            .item(
                                NavItem::new("demo-sidebar-home", concept(Concept::Home), "Home")
                                    .selected(true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.props.last_event =
                                            SharedString::from("sidebar = Home");
                                        cx.notify();
                                    })),
                            )
                            .item(
                                NavItem::new(
                                    "demo-sidebar-projects",
                                    concept(Concept::Projects),
                                    "Projects",
                                )
                                .count(3)
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.props.last_event =
                                            SharedString::from("sidebar = Projects");
                                        cx.notify();
                                    },
                                )),
                            )
                            .item(
                                NavItem::new(
                                    "demo-sidebar-assets",
                                    concept(Concept::AssetLibrary),
                                    "Assets",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.props.last_event =
                                            SharedString::from("sidebar = Assets");
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .section(
                        recent
                            .hide_when_collapsed(true)
                            .item(
                                NavItem::new(
                                    "demo-sidebar-recent-night",
                                    concept(Concept::Folder),
                                    "Night Courier",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.props.last_event =
                                            SharedString::from("sidebar = Night Courier");
                                        cx.notify();
                                    },
                                )),
                            )
                            .item(
                                NavItem::new(
                                    "demo-sidebar-recent-paper",
                                    concept(Concept::Folder),
                                    "Paper Lantern",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.props.last_event =
                                            SharedString::from("sidebar = Paper Lantern");
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
                div()
                    .h(px(360.))
                    .w(if collapsed {
                        theme.style.layout.rail_width
                    } else {
                        theme.style.layout.sidebar_width
                    })
                    .overflow_hidden()
                    .child(sidebar)
                    .into_any_element()
            }
            StoryId::RowAndListRow => {
                let mut row = Row::new("demo-row")
                    .label("scene-01-opening.md")
                    .depth(p.row_depth)
                    .with_size(p.size)
                    .selected(p.selected)
                    .disabled(p.disabled)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.props.selected = !this.props.selected;
                        this.props.click_count += 1;
                        this.props.last_event = SharedString::from("Row clicked");
                        cx.notify();
                    }));
                if p.row_leading {
                    row = row.leading(Icon::new(concept(Concept::Document)));
                }
                if p.row_trailing {
                    row = row.trailing(caption("2.4 KB", cx));
                }
                if p.row_actions {
                    row = row.trailing_actions(
                        action_button_sized("demo-row-action", true, Size::Small, cx)
                            .label("Act")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.props.last_event = SharedString::from("Row action clicked");
                                cx.notify();
                            })),
                    );
                }
                if p.row_reserve_actions {
                    row = row.reserve_trailing_actions();
                }
                if p.row_instant {
                    row = row.instant_selection();
                }
                v_flex()
                    .w_full()
                    .max_w(px(420.))
                    .gap(theme.style.space.control_gap)
                    .child(caption("Custom Row (design::row::Row)", cx))
                    .child(row)
                    .child(caption(
                        "Focus the row and press Enter or Space to activate it",
                        cx,
                    ))
                    .child(caption("Kit Wrapped ListItem (design::list_row)", cx))
                    .child(
                        list_row("demo-list-row", !p.disabled, p.selected, cx)
                            .child("Provider: OpenAI Compatible"),
                    )
                    .into_any_element()
            }
            StoryId::SimpleTable => {
                let kind = TableColumn::new("kind", "Kind").width(ColumnWidth::Fixed(px(110.)));
                let mut table = SimpleTable::new("demo-table")
                    .with_size(p.size)
                    .flush(p.table_flush)
                    .column(TableColumn::new("name", "Name").width(ColumnWidth::Flex(1.)))
                    .column(if p.table_mono { kind.mono() } else { kind })
                    .column(
                        TableColumn::new("status", "Status").width(ColumnWidth::Fixed(px(120.))),
                    )
                    .empty(
                        EmptyState::new(
                            "demo-table-empty",
                            Icon::new(concept(Concept::Logs)),
                            "No records match",
                        )
                        .variant(EmptyStateVariant::Compact),
                    );
                if !p.table_empty {
                    let entries = [
                        ("Hero frame", "Image", StatusTone::Success, "Ready"),
                        ("Voiceover clip", "Audio", StatusTone::Running, "Generating"),
                        ("Export bundle", "Video", StatusTone::Danger, "Failed"),
                    ];
                    for (index, (name, kind, tone, status)) in entries.into_iter().enumerate() {
                        table = table.row(
                            TableRow::new(format!("demo-table-row-{index}"))
                                .selected(p.table_selected == index)
                                .cell(name)
                                .cell(kind)
                                .cell(StatusBadge::new(tone, status))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.props.table_selected = index;
                                    this.props.last_event =
                                        SharedString::from(format!("table row = {name}"));
                                    cx.notify();
                                })),
                        );
                    }
                }
                div()
                    .w_full()
                    .max_w(px(560.))
                    .child(table)
                    .into_any_element()
            }
            StoryId::Disclosure => div()
                .w_full()
                .max_w(px(460.))
                .child(
                    Disclosure::new("demo-disclosure")
                        .with_size(p.size)
                        .bordered(p.disclosure_border)
                        .expanded(p.disclosure_expanded)
                        .disabled(p.disabled)
                        .summary("Advanced generation parameters")
                        .on_change(cx.listener(|this, expanded: &bool, _, cx| {
                            this.props.disclosure_expanded = *expanded;
                            this.props.last_event =
                                SharedString::from(format!("expanded = {expanded}"));
                            cx.notify();
                        }))
                        .child(caption("Seed: 42  |  Steps: 28  |  Guidance: 7.5", cx)),
                )
                .into_any_element(),
            StoryId::DiffView => div()
                .w_full()
                .max_w(px(520.))
                .child(
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .padding(theme.style.space.control_gap)
                        .w_full()
                        .min_w_0()
                        .child(
                            DiffView::new("demo-diff-view", demo_diff_lines())
                                .with_size(p.size)
                                .omitted_lines(if p.diff_omitted { 12 } else { 0 })
                                .binary(p.diff_binary),
                        ),
                )
                .into_any_element(),
            StoryId::Status => h_flex()
                .items_center()
                .gap(theme.style.space.section_gap)
                .child(
                    StatusBadge::new(
                        p.status_tone,
                        SharedString::from(format!("{:?}", p.status_tone)),
                    )
                    .variant(p.status_variant),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(StatusDot::new(p.status_tone))
                        .child(caption("StatusDot", cx)),
                )
                .child(
                    TextStateSwap::new(
                        "demo-text-state",
                        if p.status_saving {
                            t!("workspace.status.saving")
                        } else {
                            t!("workspace.status.saved")
                        },
                    )
                    .reserve([t!("workspace.status.saving"), t!("workspace.status.saved")]),
                )
                .into_any_element(),
            StoryId::CountAndTaskButton => h_flex()
                .items_center()
                .gap(theme.style.space.section_gap)
                .child(
                    CountBadge::new(p.badge_count)
                        .when(p.badge_roll, |badge| badge.id("demo-count-badge"))
                        .attention(p.badge_attention),
                )
                .child(
                    TaskCenterButton::new("demo-task-center-btn")
                        .count(p.badge_count)
                        .attention(p.badge_attention)
                        .icon_only(p.task_icon_only)
                        .selected(p.selected)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.props.selected = !this.props.selected;
                            this.props.click_count += 1;
                            this.props.last_event = SharedString::from("TaskCenterButton toggled");
                            cx.notify();
                        })),
                )
                .into_any_element(),
            StoryId::RollingNumber => {
                let value = crate::format::integer(p.rolling_count as i64);
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap(theme.style.space.section_gap)
                    .children(
                        [
                            ("Odometer", RollingMode::Odometer),
                            ("PopIn", RollingMode::PopIn),
                        ]
                        .map(|(name, mode)| {
                            v_flex()
                                .gap(theme.style.space.control_gap)
                                .child(caption(name, cx))
                                .child(
                                    RollingNumber::new(name, value.clone())
                                        .value(p.rolling_count as f64)
                                        .reserve(crate::format::integer(9_999))
                                        .mode(mode)
                                        .size(p.size),
                                )
                        }),
                    )
                    .child(
                        v_flex()
                            .items_start()
                            .gap(theme.style.space.control_gap)
                            .child(caption("CountBadge", cx))
                            .child(CountBadge::new(p.rolling_count).id("demo-rolling-badge")),
                    )
                    .into_any_element()
            }
            StoryId::InlineAlert => {
                if p.alert_dismissed {
                    return action_button("demo-inline-alert-reopen", true, cx)
                        .label("Show dismissed alert")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.props.alert_dismissed = false;
                            this.props.last_event = SharedString::from("InlineAlert reopened");
                            cx.notify();
                        }))
                        .into_any_element();
                }
                let mut alert = InlineAlert::new(
                    "demo-inline-alert",
                    t!("projects.new.name_required").into_owned(),
                )
                .tone(p.status_tone)
                .dismissible(p.alert_dismissible);
                if p.alert_title {
                    alert = alert.title(t!("projects.new.title").into_owned());
                }
                if p.alert_detail {
                    alert = alert.detail(t!("projects.new.folder_hint").into_owned());
                }
                if p.alert_dismissible {
                    alert = alert.on_close(cx.listener(|this, _, _, cx| {
                        this.props.alert_dismissed = true;
                        this.props.last_event = SharedString::from("InlineAlert dismissed");
                        cx.notify();
                    }));
                }
                div()
                    .w_full()
                    .max_w(px(540.))
                    .child(alert)
                    .into_any_element()
            }
            StoryId::EmptyState => {
                let mut empty = EmptyState::new(
                    "demo-empty-state",
                    Icon::new(concept(Concept::AssetLibrary)),
                    "No media assets yet",
                )
                .variant(p.empty_variant);
                if p.empty_description {
                    empty =
                        empty.description("Generate an image or drag files into this workspace.");
                }
                if p.empty_action {
                    empty = empty.action(
                        action_button("demo-empty-cta", true, cx)
                            .label("Import media")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.props.click_count += 1;
                                this.props.last_event =
                                    SharedString::from("EmptyState CTA clicked");
                                cx.notify();
                            })),
                    );
                }
                if p.empty_art {
                    empty = empty.art(Some(GenerativeArt::new(p.art_seed).tone(p.art_tone)));
                }
                if p.empty_artwork {
                    empty = empty.artwork(empty_art_path(
                        EmptyArtScene::Assets,
                        cx.global::<AppTheme>().mode,
                    ));
                }
                div()
                    .w_full()
                    .max_w(px(440.))
                    .child(empty)
                    .into_any_element()
            }
            StoryId::StageProgress => div()
                .w_full()
                .max_w(px(520.))
                .child(
                    StageProgress::new("demo-stage-progress")
                        .stages(vec![
                            SharedString::from("Queued"),
                            SharedString::from("Generating"),
                            SharedString::from("Finalizing"),
                        ])
                        .current(p.stage_index, Some(0.6))
                        .failed(p.stage_failed.then_some(p.stage_index)),
                )
                .into_any_element(),
            StoryId::DropZone => DropZone::new("demo-drop-zone")
                .label("Drop image or video files")
                .accepts(vec![AssetType::Image, AssetType::Video])
                .child(
                    Surface::new()
                        .variant(SurfaceVariant::Card)
                        .w(px(280.))
                        .h(px(110.))
                        .items_center()
                        .justify_center()
                        .child(caption("Drag files over this DropZone", cx)),
                )
                .when(p.drop_zone_frameless, |zone| {
                    zone.frameless()
                        .p(theme.style.space.panel_padding)
                        .rounded(theme.style.radius.md)
                        .bg(theme.colors.surface.panel)
                        .border(theme.style.border.width)
                        .border_color(theme.colors.border.default)
                })
                .into_any_element(),
            StoryId::Toast => {
                let tone = p.toast_tone;
                let autohide = p.toast_autohide;
                let with_action = p.toast_action;
                let custom_copy = p.toast_custom_copy;
                let toast_view = cx.entity().downgrade();
                action_button("demo-toast-trigger", true, cx)
                    .primary()
                    .label("Push live Toast")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.props.click_count += 1;
                        let mut toast = match tone {
                            ToastToneKind::Info => Toast::info("Background sync completed."),
                            ToastToneKind::Success => {
                                Toast::success("Checkpoint saved to workspace.")
                            }
                            ToastToneKind::Error => Toast::error("Failed to reach model provider."),
                        }
                        .autohide(autohide);
                        if tone == ToastToneKind::Error && custom_copy {
                            toast = toast
                                .copy_text(
                                    "Failed to reach model provider.\nproviders.unreachable\nERR-DEMO-01",
                                )
                                .copy_button_id("demo-toast-copy");
                        }
                        if with_action {
                            let undo_view = toast_view.clone();
                            toast = toast.action("Undo", move |_, cx| {
                                if let Some(view) = undo_view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.props.last_event =
                                            SharedString::from("Toast action: Undo");
                                        cx.notify();
                                    });
                                }
                            });
                        }
                        toast.push(window, cx);
                        this.props.last_event =
                            SharedString::from(format!("Pushed {tone:?} toast"));
                        cx.notify();
                    }))
                    .into_any_element()
            }
            StoryId::Dialog => {
                let variant = p.dialog_variant;
                let dialog_size = p.dialog_size;
                let primary_disabled = p.dialog_primary_disabled;
                let entity = cx.entity().downgrade();
                let destructive = variant == DialogVariant::Destructive;
                action_button("demo-dialog-trigger", true, cx)
                    .label(if destructive {
                        t!("projects.action.delete").into_owned()
                    } else {
                        t!("projects.new.title").into_owned() + "…"
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.props.click_count += 1;
                        let confirm_entity = entity.clone();
                        let cancel_entity = entity.clone();
                        window.open_app_dialog(cx, move |_, _| {
                            let confirm_entity = confirm_entity.clone();
                            let cancel_entity = cancel_entity.clone();
                            let (title, subtitle, primary, reason) = if destructive {
                                (
                                    t!(
                                        "projects.delete.title",
                                        name = t!("projects.new.name_placeholder").into_owned()
                                    )
                                    .into_owned(),
                                    t!("projects.delete.body").into_owned(),
                                    t!("projects.delete.confirm").into_owned(),
                                    t!("projects.delete.current_reason").into_owned(),
                                )
                            } else {
                                (
                                    t!("projects.new.title").into_owned(),
                                    t!("projects.new.folder_hint").into_owned(),
                                    t!("projects.new.create").into_owned(),
                                    t!("projects.new.name_required").into_owned(),
                                )
                            };
                            AppDialog::new("playground-live-dialog")
                                .variant(variant)
                                .size(dialog_size)
                                .title(title)
                                .subtitle(subtitle)
                                .actions(
                                    DialogActions::new()
                                        .primary(primary)
                                        .primary_disabled(primary_disabled)
                                        .primary_disabled_reason(Some(reason.into())),
                                )
                                .on_confirm(move |_, _, cx| {
                                    if let Some(view) = confirm_entity.upgrade() {
                                        view.update(cx, |this, cx| {
                                            this.props.last_event =
                                                SharedString::from("AppDialog confirmed");
                                            cx.notify();
                                        });
                                    }
                                    true
                                })
                                .on_cancel(move |_, _, cx| {
                                    if let Some(view) = cancel_entity.upgrade() {
                                        view.update(cx, |this, cx| {
                                            this.props.last_event =
                                                SharedString::from("AppDialog cancelled");
                                            cx.notify();
                                        });
                                    }
                                })
                        });
                        this.props.last_event =
                            SharedString::from(format!("Opened {variant:?} ({dialog_size:?})"));
                        cx.notify();
                    }))
                    .into_any_element()
            }
            StoryId::OverlayPanel => {
                let view = cx.entity().downgrade();
                let panel = OverlayPanel::new("demo-overlay-panel", p.overlay_side.side())
                    .width(px(p.overlay_width as f32))
                    .present(p.overlay_present)
                    .header(p.overlay_header.header())
                    .header_meta(format!("{} px", p.overlay_width))
                    .header_trailing(
                        action_button("overlay-panel-trailing", true, cx)
                            .small()
                            .label("Action")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.props.last_event =
                                    SharedString::from("OverlayPanel trailing action");
                                cx.notify();
                            })),
                    )
                    .elevated(p.overlay_elevated)
                    .focus_handle(self.overlay_focus.clone())
                    .on_dismiss(move |_, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.props.overlay_present = false;
                                this.props.last_event =
                                    SharedString::from("OverlayPanel dismissed");
                                cx.notify();
                            });
                        }
                    })
                    .child(
                        v_flex()
                            .gap(theme.style.space.control_gap)
                            .child(SectionHeader::new("OverlayPanel"))
                            .child(caption("Press Escape or click outside to dismiss.", cx)),
                    );
                div()
                    .relative()
                    .w_full()
                    .h(px(260.))
                    .child(
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .child(caption(
                                if p.overlay_present {
                                    "Background canvas behind OverlayPanel"
                                } else {
                                    "Panel dismissed; toggle Present to reopen."
                                },
                                cx,
                            )),
                    )
                    .child(panel)
                    .into_any_element()
            }
            StoryId::MediaFrame => {
                let state = p.media_state.to_state();
                let tile_size = if p.media_filmstrip {
                    size(px(96.), px(48.))
                } else {
                    size(px(260.), px(148.))
                };
                MediaFrame::new("demo-media-frame", MediaSource::Placeholder(state.clone()))
                    .asset_type(AssetType::Image)
                    .state(state)
                    .fit(p.media_fit)
                    .filmstrip(p.media_filmstrip)
                    .show_state_copy(p.media_copy)
                    .viewer(p.media_viewer)
                    .backdrop(p.media_backdrop)
                    .paint_size(Some(tile_size))
                    .into_any_element()
            }
            StoryId::TrashCard => {
                let state = p.media_state.to_state();
                let cards = [
                    (
                        "trash-demo-image",
                        TrashCardThumbnail::image(MediaSource::Placeholder(state.clone())),
                        "Rainy doorway · #2",
                        "Discarded · Cleans in 3 days",
                        false,
                        p.selected,
                    ),
                    (
                        "trash-demo-video",
                        TrashCardThumbnail::video(MediaSource::Placeholder(state)).duration(
                            Some(std::time::Duration::from_secs(10)),
                        ),
                        "doorway.mp4",
                        "Replaced · Cleans in 1 day",
                        true,
                        false,
                    ),
                    (
                        "trash-demo-audio",
                        TrashCardThumbnail::audio()
                            .duration(Some(std::time::Duration::from_secs(42))),
                        "theme.wav",
                        "Moved to trash · Cleans in 6 days",
                        false,
                        false,
                    ),
                    (
                        "trash-demo-file",
                        TrashCardThumbnail::file(
                            AssetType::Document,
                            Some(SharedString::from("MD")),
                        ),
                        "story-notes.md",
                        "Moved to trash · Cleans soon",
                        true,
                        false,
                    ),
                ];
                let mut grid = v_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.section_gap);
                for (id, thumbnail, title, caption, warning, selected) in cards {
                    let event_name = SharedString::from(format!("{id} actions"));
                    grid = grid.child(
                        div().w(px(220.)).child(
                            TrashCard::new(id, thumbnail, title, caption)
                                .with_size(p.size)
                                .selected(selected)
                                .busy(p.disabled)
                                .caption_warning(warning)
                                .restore_label("Restore")
                                .more_label("More actions")
                                .preview_label("Preview")
                                .delete_label("Delete permanently")
                                .disabled_reason("Wait for the current trash action to finish")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.props.click_count += 1;
                                    this.props.last_event = SharedString::from("TrashCard selected");
                                    cx.notify();
                                }))
                                .on_restore({
                                    let event_name = event_name.clone();
                                    cx.listener(move |this, _, _, cx| {
                                        this.props.click_count += 1;
                                        this.props.last_event = event_name.clone();
                                        cx.notify();
                                    })
                                })
                                .on_preview({
                                    let event_name = event_name.clone();
                                    cx.listener(move |this, _, _, cx| {
                                        this.props.click_count += 1;
                                        this.props.last_event = event_name.clone();
                                        cx.notify();
                                    })
                                })
                                .on_delete(cx.listener(move |this, _, _, cx| {
                                    this.props.click_count += 1;
                                    this.props.last_event = event_name.clone();
                                    cx.notify();
                                })),
                        ),
                    );
                }
                grid.child(
                    div().w(px(220.)).child(
                        TrashCard::new(
                            "trash-demo-skeleton",
                            TrashCardThumbnail::skeleton(),
                            "",
                            "",
                        )
                        .with_size(p.size),
                    ),
                )
                .into_any_element()
            }
            StoryId::CompareView => {
                let [(before, before_image), (after, after_image)] = self.compare_images.as_slice()
                else {
                    return div().into_any_element();
                };
                div()
                    .w_full()
                    .h(theme.style.space.row_height * 8.)
                    .child(
                        CompareView::new(
                            "demo-compare",
                            before.clone(),
                            after.clone(),
                            self.compare_state.clone(),
                        )
                        .mode(CompareMode::Slider)
                        .presentations(before_image.clone(), after_image.clone()),
                    )
                    .into_any_element()
            }
            StoryId::VideoPlayer => div()
                .w(px(600.))
                .h(px(320.))
                .child(self.demo_video.clone())
                .into_any_element(),
            StoryId::HeroAndBrand => {
                let mut hero = HeroHeader::new("demo-hero", "Welcome back to Openflow")
                    .variant(p.hero_variant)
                    .when(p.hero_subtitle, |hero| {
                        hero.subtitle(t!("home.subtitle").into_owned())
                    })
                    .wash(p.hero_wash);
                if p.hero_art {
                    hero = hero.art(Some(GenerativeArt::new(p.art_seed).tone(p.art_tone)));
                }
                let mut cover = CoverArt::new("demo-cover", SharedString::from("Night Courier"));
                if p.cover_status {
                    cover = cover.status(Some(StatusBadge::new(StatusTone::Success, "Active")));
                }
                v_flex()
                    .w_full()
                    .max_w(px(560.))
                    .gap(theme.style.space.section_gap)
                    .child(hero)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_start()
                            .gap(theme.style.space.section_gap)
                            .child(div().w(px(220.)).child(cover))
                            .child(
                                div().w(px(240.)).h(px(140.)).child(
                                    BrandBackdrop::new().child(
                                        typography(
                                            div(),
                                            TypographyRole::SectionTitle,
                                            theme.style.default_size,
                                            cx,
                                        )
                                        .p(theme.style.space.panel_padding)
                                        .child("BrandBackdrop"),
                                    ),
                                ),
                            ),
                    )
                    .into_any_element()
            }
            StoryId::GenerativeAndCelebration => {
                let celebration_id = ElementId::Name("playground-celebration-demo".into());
                let card = Surface::new()
                    .variant(SurfaceVariant::Raised)
                    .w(px(220.))
                    .h(px(96.))
                    .items_center()
                    .justify_center()
                    .child(caption(
                        if p.celebration_burst {
                            "Burst tier"
                        } else {
                            "Glow tier"
                        },
                        cx,
                    ));
                let celebrated = if p.celebration_burst {
                    Celebration::burst(celebration_id.clone(), point(px(110.), px(48.))).child(card)
                } else {
                    Celebration::glow(celebration_id.clone()).child(card)
                };
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.style.space.section_gap)
                    .child(
                        GenerativeArt::new(p.art_seed)
                            .tone(p.art_tone)
                            .w(px(96.))
                            .h(px(96.)),
                    )
                    .child(celebrated)
                    .child(
                        action_button("demo-trigger-celebration", true, cx)
                            .label("Trigger celebration")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                CelebrationGate::trigger(celebration_id.clone(), window, cx);
                                this.props.click_count += 1;
                                this.props.last_event = SharedString::from("Celebration triggered");
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            StoryId::Icons => {
                let concepts = all_concepts();
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .children(concepts.into_iter().map(|item| {
                        Surface::new()
                            .variant(SurfaceVariant::Card)
                            .w(px(124.))
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                Icon::new(concept(item))
                                    .with_size(p.size)
                                    .text_color(theme.colors.text.primary),
                            )
                            .child(caption(format!("{item:?}"), cx))
                    }))
                    .into_any_element()
            }
            StoryId::TypographyAndTokens => {
                let roles = [
                    TypographyRole::Hero,
                    TypographyRole::Display,
                    TypographyRole::PageTitle,
                    TypographyRole::ModalTitle,
                    TypographyRole::SectionTitle,
                    TypographyRole::PanelTitle,
                    TypographyRole::Body,
                    TypographyRole::Multiline,
                    TypographyRole::Control,
                    TypographyRole::Button,
                    TypographyRole::Navigation,
                    TypographyRole::FieldLabel,
                    TypographyRole::Eyebrow,
                    TypographyRole::Tag,
                    TypographyRole::Caption,
                    TypographyRole::Shortcut,
                    TypographyRole::Metadata,
                    TypographyRole::Code,
                ];
                v_flex()
                    .w_full()
                    .gap(theme.style.space.section_gap)
                    .child(
                        v_flex()
                            .w_full()
                            .gap(theme.style.space.control_gap)
                            .children(roles.into_iter().map(|role| {
                                h_flex()
                                    .items_baseline()
                                    .gap(theme.style.space.section_gap)
                                    .child(
                                        div().w(px(120.)).child(caption(format!("{role:?}"), cx)),
                                    )
                                    .child(
                                        typography(div(), role, p.size, cx)
                                            .child("The quick brown fox jumps over Openflow"),
                                    )
                            })),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap(theme.style.space.control_gap)
                            .children(token_swatches(theme).into_iter().map(|(name, color)| {
                                v_flex()
                                    .w(px(132.))
                                    .gap(theme.style.space.control_gap)
                                    .child(
                                        div()
                                            .h(px(20.))
                                            .w_full()
                                            .rounded(theme.style.radius.xs)
                                            .border(theme.style.border.width)
                                            .border_color(theme.colors.border.subtle)
                                            .bg(color),
                                    )
                                    .child(caption(name, cx))
                            })),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_active_controls(&self, theme: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = &self.props;
        match self.active {
            StoryId::Button => vec![
                self.prop_row(
                    "Variant",
                    SegmentedControl::new("prop-btn-kind", p.button_kind)
                        .small()
                        .item(SegmentedItem::text(ButtonKind::Primary, "Primary"))
                        .item(SegmentedItem::text(ButtonKind::Secondary, "Secondary"))
                        .item(SegmentedItem::text(ButtonKind::Outline, "Outline"))
                        .item(SegmentedItem::text(ButtonKind::Ghost, "Ghost"))
                        .item(SegmentedItem::text(ButtonKind::Danger, "Danger"))
                        .item(SegmentedItem::text(ButtonKind::Link, "Link"))
                        .on_change(cx.listener(|this, value: &ButtonKind, _, cx| {
                            this.props.button_kind = *value;
                            cx.notify();
                        })),
                ),
                self.size_control_row("prop-btn-size", cx),
                self.bool_control_row("Disabled", "prop-btn-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
                self.bool_control_row("Loading", "prop-btn-loading", p.loading, cx, |p, v| {
                    p.loading = v;
                }),
                self.bool_control_row("Selected", "prop-btn-selected", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
                self.bool_control_row(
                    "Leading icon",
                    "prop-btn-icon",
                    p.button_with_icon,
                    cx,
                    |p, v| {
                        p.button_with_icon = v;
                    },
                ),
            ],
            StoryId::IconButton => vec![
                self.prop_row(
                    "Variant",
                    SegmentedControl::new("prop-ib-variant", p.icon_variant)
                        .small()
                        .item(SegmentedItem::text(IconButtonVariant::Ghost, "Ghost"))
                        .item(SegmentedItem::text(IconButtonVariant::Outline, "Outline"))
                        .on_change(cx.listener(|this, value: &IconButtonVariant, _, cx| {
                            this.props.icon_variant = *value;
                            cx.notify();
                        })),
                ),
                self.prop_row(
                    "Concept icon",
                    SegmentedControl::new("prop-ib-concept", p.icon_concept)
                        .small()
                        .item(SegmentedItem::text(Concept::Add, "Add"))
                        .item(SegmentedItem::text(Concept::Search, "Search"))
                        .item(SegmentedItem::text(Concept::Settings, "Settings"))
                        .item(SegmentedItem::text(Concept::Copy, "Copy"))
                        .item(SegmentedItem::text(Concept::Delete, "Delete"))
                        .on_change(cx.listener(|this, value: &Concept, _, cx| {
                            this.props.icon_concept = *value;
                            cx.notify();
                        })),
                ),
                self.size_control_row("prop-ib-size", cx),
                self.bool_control_row(
                    "Confirm in place",
                    "prop-ib-confirming",
                    p.icon_confirming,
                    cx,
                    |p, v| {
                        p.icon_confirming = v;
                    },
                ),
                self.bool_control_row("Selected", "prop-ib-selected", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
                self.bool_control_row("Disabled", "prop-ib-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::MultiStateButton => vec![
                self.prop_row(
                    "ActionState",
                    SegmentedControl::new("prop-ms-state", p.multi_state)
                        .small()
                        .item(SegmentedItem::text(MultiStateKind::Idle, "Idle"))
                        .item(SegmentedItem::text(MultiStateKind::Running, "Running"))
                        .item(SegmentedItem::text(MultiStateKind::Done, "Done"))
                        .item(SegmentedItem::text(MultiStateKind::Failed, "Failed"))
                        .on_change(cx.listener(|this, value: &MultiStateKind, _, cx| {
                            this.props.multi_state = *value;
                            cx.notify();
                        })),
                ),
                self.size_control_row("prop-ms-size", cx),
                self.bool_control_row(
                    "Default style",
                    "prop-ms-outline",
                    p.multi_outline,
                    cx,
                    |p, v| {
                        p.multi_outline = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-ms-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::HoldToConfirm => vec![
                self.size_control_row("prop-hold-size", cx),
                self.bool_control_row(
                    "With icon",
                    "prop-hold-icon",
                    p.hold_with_icon,
                    cx,
                    |p, v| {
                        p.hold_with_icon = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-hold-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::SearchField => vec![
                self.size_control_row("prop-sf-size", cx),
                self.bool_control_row(
                    "Clearable",
                    "prop-sf-clearable",
                    p.search_clearable,
                    cx,
                    |p, v| {
                        p.search_clearable = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-sf-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::Input => vec![
                self.size_control_row("prop-in-size", cx),
                self.bool_control_row("Invalid", "prop-in-invalid", p.field_invalid, cx, |p, v| {
                    p.field_invalid = v;
                }),
                self.bool_control_row(
                    "Read-only",
                    "prop-in-readonly",
                    p.field_read_only,
                    cx,
                    |p, v| {
                        p.field_read_only = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-in-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
                self.bool_control_row("Prefix", "prop-in-prefix", p.field_prefix, cx, |p, v| {
                    p.field_prefix = v;
                }),
            ],
            StoryId::Textarea => vec![
                self.size_control_row("prop-ta-size", cx),
                self.bool_control_row("Invalid", "prop-ta-invalid", p.field_invalid, cx, |p, v| {
                    p.field_invalid = v;
                }),
                self.bool_control_row("Disabled", "prop-ta-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::Select => vec![
                self.size_control_row("prop-sel-size", cx),
                self.bool_control_row("Invalid", "prop-sel-invalid", p.field_invalid, cx, |p, v| {
                    p.field_invalid = v;
                }),
                self.bool_control_row("Disabled", "prop-sel-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::SelectTrigger => vec![
                self.prop_row(
                    "Variant",
                    SegmentedControl::new("prop-st-variant", p.select_trigger_variant)
                        .small()
                        .item(SegmentedItem::text(SelectTriggerVariant::Field, "Field"))
                        .item(SegmentedItem::text(SelectTriggerVariant::Ghost, "Ghost"))
                        .on_change(
                            cx.listener(|this, value: &SelectTriggerVariant, _, cx| {
                                this.props.select_trigger_variant = *value;
                                cx.notify();
                            }),
                        ),
                ),
                self.size_control_row("prop-st-size", cx),
                self.bool_control_row("Invalid", "prop-st-invalid", p.field_invalid, cx, |p, v| {
                    p.field_invalid = v;
                }),
                self.bool_control_row("Disabled", "prop-st-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
                self.bool_control_row("Selected", "prop-st-selected", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
            ],
            StoryId::ComposerFrame => vec![
                self.bool_control_row(
                    "Focused",
                    "prop-composer-focused",
                    p.composer_focused,
                    cx,
                    |p, v| {
                        p.composer_focused = v;
                    },
                ),
                self.bool_control_row(
                    "Tray",
                    "prop-composer-tray",
                    p.composer_tray,
                    cx,
                    |p, v| {
                        p.composer_tray = v;
                    },
                ),
                self.bool_control_row(
                    "Toolbar",
                    "prop-composer-toolbar",
                    p.composer_toolbar,
                    cx,
                    |p, v| {
                        p.composer_toolbar = v;
                    },
                ),
                self.prop_row(
                    "Width",
                    SegmentedControl::new("prop-composer-width", p.composer_narrow)
                        .small()
                        .item(SegmentedItem::text(true, "Narrow 320"))
                        .item(SegmentedItem::text(false, "Panel 400"))
                        .on_change(cx.listener(|this, value: &bool, _, cx| {
                            this.props.composer_narrow = *value;
                            cx.notify();
                        })),
                ),
            ],
            StoryId::NumberField => vec![
                self.size_control_row("prop-num-size", cx),
                self.bool_control_row("Invalid", "prop-num-invalid", p.field_invalid, cx, |p, v| {
                    p.field_invalid = v;
                }),
                self.bool_control_row("Disabled", "prop-num-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::CheckboxField => vec![
                self.size_control_row("prop-cb-size", cx),
                self.bool_control_row(
                    "Checked",
                    "prop-cb-checked",
                    p.checkbox_checked,
                    cx,
                    |p, v| {
                        p.checkbox_checked = v;
                    },
                ),
                self.bool_control_row(
                    "Indeterminate",
                    "prop-cb-indeterminate",
                    p.checkbox_indeterminate,
                    cx,
                    |p, v| {
                        p.checkbox_indeterminate = v;
                    },
                ),
                self.bool_control_row(
                    "Selected",
                    "prop-cb-selected",
                    p.selected,
                    cx,
                    |p, v| {
                        p.selected = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-cb-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::MentionPicker => vec![
                self.bool_control_row(
                    "compact",
                    "prop-mention_compact",
                    p.mention_compact,
                    cx,
                    |p, v| p.mention_compact = v,
                ),
                self.bool_control_row(
                    "drill",
                    "prop-mention_drill",
                    p.mention_drill,
                    cx,
                    |p, v| p.mention_drill = v,
                ),
                self.bool_control_row(
                    "Inline chips",
                    "prop-reference_inline",
                    p.reference_inline,
                    cx,
                    |p, v| p.reference_inline = v,
                ),
                self.prop_row(
                    "Candidates",
                    SegmentedControl::new("prop-mention-count", p.mention_count)
                        .small()
                        .item(SegmentedItem::text(2usize, "2"))
                        .item(SegmentedItem::text(3usize, "3"))
                        .item(SegmentedItem::text(4usize, "4"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.mention_count = *value;
                            this.refresh_mentions(cx);
                        })),
                ),
                self.prop_row(
                    "Selected",
                    caption(
                        self.mention_state
                            .selected()
                            .map(|candidate| candidate.address().to_owned())
                            .unwrap_or_else(|| "none".to_owned()),
                        cx,
                    ),
                ),
            ],
            StoryId::ReferenceDetails => vec![
                self.bool_control_row(
                    "Editing",
                    "prop-ref-editing",
                    p.reference_editing,
                    cx,
                    |p, value| {
                        p.reference_editing = value;
                    },
                ),
                self.bool_control_row(
                    "Broken",
                    "prop-ref-broken",
                    p.reference_broken,
                    cx,
                    |p, value| {
                        p.reference_broken = value;
                    },
                ),
            ],
            StoryId::Switch => vec![
                self.size_control_row("prop-sw-size", cx),
                self.bool_control_row(
                    "Checked",
                    "prop-sw-checked",
                    p.switch_checked,
                    cx,
                    |p, v| {
                        p.switch_checked = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-sw-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::SegmentedControl => vec![
                self.bool_control_row(
                    "full_width",
                    "prop-segment_full",
                    p.segment_full,
                    cx,
                    |p, v| p.segment_full = v,
                ),
                self.size_control_row("prop-seg-size", cx),
                self.bool_control_row(
                    "Icon-only items",
                    "prop-seg-icon",
                    p.segmented_icon_mode,
                    cx,
                    |p, v| {
                        p.segmented_icon_mode = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-seg-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::ChoiceAndSwatch => vec![
                self.bool_control_row(
                    "preview",
                    "prop-choice_preview",
                    p.choice_preview,
                    cx,
                    |p, v| p.choice_preview = v,
                ),
                self.bool_control_row(
                    "Disabled",
                    "prop-choice-disabled",
                    p.disabled,
                    cx,
                    |p, v| {
                        p.disabled = v;
                    },
                ),
            ],
            StoryId::OptionCard => vec![
                self.bool_control_row("Selected", "prop-option-selected", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
                self.bool_control_row(
                    "Recommended",
                    "prop-option-recommended",
                    p.option_recommended,
                    cx,
                    |p, v| p.option_recommended = v,
                ),
                self.bool_control_row(
                    "Description",
                    "prop-option-description",
                    p.option_description,
                    cx,
                    |p, v| p.option_description = v,
                ),
                self.bool_control_row(
                    "Media",
                    "prop-option-media",
                    p.option_media,
                    cx,
                    |p, v| p.option_media = v,
                ),
                self.bool_control_row(
                    "Image first",
                    "prop-option-image-first",
                    p.option_image_first,
                    cx,
                    |p, v| p.option_image_first = v,
                ),
                self.bool_control_row(
                    "Missing media",
                    "prop-option-missing-media",
                    p.option_missing_media,
                    cx,
                    |p, v| p.option_missing_media = v,
                ),
                self.bool_control_row("Disabled", "prop-option-disabled", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
                self.bool_control_row("Multi", "prop-option-multi", p.option_multi, cx, |p, v| {
                    p.option_multi = v;
                }),
            ],
            StoryId::Forms => vec![
                self.bool_control_row("Required", "prop-fm-req", p.field_required, cx, |p, v| {
                    p.field_required = v;
                }),
                self.bool_control_row(
                    "Description",
                    "prop-fm-desc",
                    p.field_description,
                    cx,
                    |p, v| {
                        p.field_description = v;
                    },
                ),
                self.bool_control_row("Error state", "prop-fm-err", p.field_invalid, cx, |p, v| {
                    p.field_invalid = v;
                }),
                self.bool_control_row(
                    "Collapsible section",
                    "prop-fm-coll",
                    p.form_collapsible,
                    cx,
                    |p, v| {
                        p.form_collapsible = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-fm-dis", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::Surface => {
                let mut rows = vec![
                    self.bool_control_row(
                        "overflow_hidden",
                        "prop-surface_clip",
                        p.surface_clip,
                        cx,
                        |p, v| p.surface_clip = v,
                    ),
                    self.prop_row(
                        "SurfaceVariant",
                        SegmentedControl::new("prop-surf-var", p.surface_variant)
                            .small()
                            .item(SegmentedItem::text(SurfaceVariant::Card, "Card"))
                            .item(SegmentedItem::text(SurfaceVariant::Inset, "Inset"))
                            .item(SegmentedItem::text(SurfaceVariant::Raised, "Raised"))
                            .item(SegmentedItem::text(SurfaceVariant::Floating, "Floating"))
                            .item(SegmentedItem::text(SurfaceVariant::Overlay, "Overlay"))
                            .on_change(cx.listener(|this, value: &SurfaceVariant, _, cx| {
                                this.props.surface_variant = *value;
                                cx.notify();
                            })),
                    ),
                    self.bool_control_row(
                        "Interactive",
                        "prop-surf-int",
                        p.surface_interactive,
                        cx,
                        |p, v| {
                            p.surface_interactive = v;
                        },
                    ),
                ];
                if p.surface_interactive {
                    rows.push(self.bool_control_row(
                        "Selected",
                        "prop-surf-sel",
                        p.selected,
                        cx,
                        |p, v| {
                            p.selected = v;
                        },
                    ));
                    rows.push(self.bool_control_row(
                        "Disabled",
                        "prop-surf-dis",
                        p.disabled,
                        cx,
                        |p, v| {
                            p.disabled = v;
                        },
                    ));
                }
                rows
            }
            StoryId::FeatureAndScroller => vec![
                self.bool_control_row(
                    "Feature card",
                    "prop-feat-on",
                    p.feature_present,
                    cx,
                    |p, v| {
                        p.feature_present = v;
                    },
                ),
                self.prop_row(
                    "Items",
                    SegmentedControl::new("prop-feat-count", p.feature_items)
                        .small()
                        .item(SegmentedItem::text(2usize, "2"))
                        .item(SegmentedItem::text(4usize, "4"))
                        .item(SegmentedItem::text(6usize, "6"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.feature_items = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row("Home fade", "prop-feat-fade", p.feature_fade, cx, |p, v| {
                    p.feature_fade = v;
                }),
            ],
            StoryId::Split => vec![
                self.bool_control_row(
                    "Vertical",
                    "prop-split-axis",
                    p.split_vertical,
                    cx,
                    |p, v| {
                        p.split_vertical = v;
                    },
                ),
                self.bool_control_row("Left panel", "prop-split-left", p.split_left, cx, |p, v| {
                    p.split_left = v;
                }),
                self.bool_control_row(
                    "Right panel",
                    "prop-split-right",
                    p.split_right,
                    cx,
                    |p, v| {
                        p.split_right = v;
                    },
                ),
            ],
            StoryId::SectionAndToolbar => vec![
                self.bool_control_row(
                    "Show description",
                    "prop-sec-desc",
                    p.section_description,
                    cx,
                    |p, v| {
                        p.section_description = v;
                    },
                ),
                self.bool_control_row(
                    "Show trailing",
                    "prop-sec-trail",
                    p.section_trailing,
                    cx,
                    |p, v| {
                        p.section_trailing = v;
                    },
                ),
            ],
            StoryId::PanelHeader => vec![
                self.bool_control_row(
                    "Back",
                    "prop-panel-back",
                    p.panel_header_back,
                    cx,
                    |p, v| {
                        p.panel_header_back = v;
                    },
                ),
                self.bool_control_row(
                    "Long title",
                    "prop-panel-long",
                    p.panel_header_long_title,
                    cx,
                    |p, v| {
                        p.panel_header_long_title = v;
                    },
                ),
                self.bool_control_row(
                    "Trailing actions",
                    "prop-panel-trailing",
                    p.panel_header_trailing,
                    cx,
                    |p, v| {
                        p.panel_header_trailing = v;
                    },
                ),
                self.prop_row(
                    "Width",
                    SegmentedControl::new("prop-panel-width", p.panel_header_narrow)
                        .small()
                        .item(SegmentedItem::text(true, "Narrow 320"))
                        .item(SegmentedItem::text(false, "Panel 480"))
                        .on_change(cx.listener(|this, value: &bool, _, cx| {
                            this.props.panel_header_narrow = *value;
                            cx.notify();
                        })),
                ),
            ],
            StoryId::FilterAndSelection => vec![
                self.bool_control_row(
                    "Selection mode",
                    "prop-fs-mode",
                    p.show_selection_bar,
                    cx,
                    |p, v| {
                        p.show_selection_bar = v;
                    },
                ),
                self.prop_row(
                    "Selected count",
                    SegmentedControl::new("prop-fs-count", p.selection_count)
                        .small()
                        .item(SegmentedItem::text(1usize, "1"))
                        .item(SegmentedItem::text(3usize, "3"))
                        .item(SegmentedItem::text(12usize, "12"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.selection_count = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Selected",
                    "prop-fs-selected",
                    p.selected,
                    cx,
                    |p, v| {
                        p.selected = v;
                    },
                ),
                self.bool_control_row(
                    "Disabled",
                    "prop-fs-disabled",
                    p.disabled,
                    cx,
                    |p, v| {
                        p.disabled = v;
                    },
                ),
            ],
            StoryId::Tabs => vec![
                self.prop_row(
                    "Variant",
                    SegmentedControl::new("prop-tab-variant", p.tabs_variant)
                        .small()
                        .item(SegmentedItem::text(TabsVariant::Solid, "Solid"))
                        .item(SegmentedItem::text(TabsVariant::Underline, "Underline"))
                        .on_change(cx.listener(|this, value: &TabsVariant, _, cx| {
                            this.props.tabs_variant = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row("Menu", "prop-tab-menu", p.tabs_menu, cx, |p, v| {
                    p.tabs_menu = v;
                }),
                self.bool_control_row("Icons", "prop-tab-icons", p.tabs_icons, cx, |p, v| {
                    p.tabs_icons = v;
                }),
                self.bool_control_row("Disabled", "prop-tab-dis", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::Menu => vec![
                self.bool_control_row(
                    "Checked item",
                    "prop-menu-check",
                    p.menu_checked,
                    cx,
                    |p, v| {
                        p.menu_checked = v;
                    },
                ),
                self.bool_control_row(
                    "Disabled item",
                    "prop-menu-dis",
                    p.menu_disabled,
                    cx,
                    |p, v| {
                        p.menu_disabled = v;
                    },
                ),
            ],
            StoryId::Sidebar => vec![
                self.bool_control_row("title", "prop-nav_title", p.nav_title, cx, |p, v| {
                    p.nav_title = v
                }),
                self.bool_control_row(
                    "Collapsed",
                    "prop-sidebar-collapsed",
                    p.sidebar_collapsed,
                    cx,
                    |p, v| {
                        p.sidebar_collapsed = v;
                    },
                ),
            ],
            StoryId::RowAndListRow => vec![
                self.size_control_row("prop-row-size", cx),
                self.prop_row(
                    "Tree depth",
                    SegmentedControl::new("prop-row-depth", p.row_depth)
                        .small()
                        .item(SegmentedItem::text(0usize, "0"))
                        .item(SegmentedItem::text(1usize, "1"))
                        .item(SegmentedItem::text(2usize, "2"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.row_depth = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Leading icon",
                    "prop-row-lead",
                    p.row_leading,
                    cx,
                    |p, v| {
                        p.row_leading = v;
                    },
                ),
                self.bool_control_row(
                    "Trailing meta",
                    "prop-row-trail",
                    p.row_trailing,
                    cx,
                    |p, v| {
                        p.row_trailing = v;
                    },
                ),
                self.bool_control_row(
                    "Trailing actions",
                    "prop-row-actions",
                    p.row_actions,
                    cx,
                    |p, v| {
                        p.row_actions = v;
                    },
                ),
                self.bool_control_row(
                    "Reserve action width",
                    "prop-row-reserve",
                    p.row_reserve_actions,
                    cx,
                    |p, v| {
                        p.row_reserve_actions = v;
                    },
                ),
                self.bool_control_row("Selected", "prop-row-sel", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
                self.bool_control_row(
                    "Instant selection",
                    "prop-row-instant",
                    p.row_instant,
                    cx,
                    |p, v| {
                        p.row_instant = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-row-dis", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::SimpleTable => vec![
                self.bool_control_row("mono", "prop-table_mono", p.table_mono, cx, |p, v| {
                    p.table_mono = v
                }),
                self.size_control_row("prop-tbl-size", cx),
                self.bool_control_row(
                    "Flush edges",
                    "prop-tbl-flush",
                    p.table_flush,
                    cx,
                    |p, v| {
                        p.table_flush = v;
                    },
                ),
                self.bool_control_row(
                    "Empty state",
                    "prop-tbl-empty",
                    p.table_empty,
                    cx,
                    |p, v| {
                        p.table_empty = v;
                    },
                ),
            ],
            StoryId::Disclosure => vec![
                self.bool_control_row(
                    "bordered",
                    "prop-disclosure_border",
                    p.disclosure_border,
                    cx,
                    |p, v| p.disclosure_border = v,
                ),
                self.size_control_row("prop-disc-size", cx),
                self.bool_control_row(
                    "Expanded",
                    "prop-disc-exp",
                    p.disclosure_expanded,
                    cx,
                    |p, v| {
                        p.disclosure_expanded = v;
                    },
                ),
                self.bool_control_row("Disabled", "prop-disc-dis", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
            ],
            StoryId::DiffView => vec![
                self.size_control_row("prop-diff-size", cx),
                self.bool_control_row(
                    "Omitted lines",
                    "prop-diff-omitted",
                    p.diff_omitted,
                    cx,
                    |p, v| {
                        p.diff_omitted = v;
                    },
                ),
                self.bool_control_row(
                    "Binary file",
                    "prop-diff-binary",
                    p.diff_binary,
                    cx,
                    |p, v| {
                        p.diff_binary = v;
                    },
                ),
            ],
            StoryId::Status => vec![
                self.status_tone_row("prop-st-tone", cx),
                SettingRow::new("TextStateSwap")
                    .control(
                        SegmentedControl::new("prop-text-state", p.status_saving)
                            .small()
                            .item(SegmentedItem::text(true, t!("workspace.status.saving")))
                            .item(SegmentedItem::text(false, t!("workspace.status.saved")))
                            .on_change(cx.listener(|this, value: &bool, _, cx| {
                                this.props.status_saving = *value;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
                self.prop_row(
                    "StatusBadgeVariant",
                    SegmentedControl::new("prop-st-var", p.status_variant)
                        .small()
                        .item(SegmentedItem::text(StatusBadgeVariant::Dot, "Dot"))
                        .item(SegmentedItem::text(StatusBadgeVariant::Soft, "Soft"))
                        .on_change(cx.listener(|this, value: &StatusBadgeVariant, _, cx| {
                            this.props.status_variant = *value;
                            cx.notify();
                        })),
                ),
            ],
            StoryId::CountAndTaskButton => vec![
                self.bool_control_row(
                    "RollingNumber",
                    "prop-badge_roll",
                    p.badge_roll,
                    cx,
                    |p, v| p.badge_roll = v,
                ),
                self.prop_row(
                    "Count",
                    SegmentedControl::new("prop-cnt-val", p.badge_count)
                        .small()
                        .item(SegmentedItem::text(1usize, "1"))
                        .item(SegmentedItem::text(9usize, "9"))
                        .item(SegmentedItem::text(42usize, "42"))
                        .item(SegmentedItem::text(120usize, "120"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.badge_count = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Attention",
                    "prop-cnt-att",
                    p.badge_attention,
                    cx,
                    |p, v| {
                        p.badge_attention = v;
                    },
                ),
                self.bool_control_row(
                    "Icon-only trigger",
                    "prop-cnt-icon",
                    p.task_icon_only,
                    cx,
                    |p, v| {
                        p.task_icon_only = v;
                    },
                ),
                self.bool_control_row("Selected", "prop-cnt-sel", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
            ],
            StoryId::RollingNumber => {
                let actions = [
                    (
                        "prop-roll-up",
                        t!("design.playground.rolling.increment"),
                        (|count| count + 1) as fn(usize) -> usize,
                    ),
                    (
                        "prop-roll-down",
                        t!("design.playground.rolling.decrement"),
                        |count| count.saturating_sub(1),
                    ),
                    (
                        "prop-roll-grow",
                        t!("design.playground.rolling.grow"),
                        |count| count + count.div_ceil(4),
                    ),
                    (
                        "prop-roll-reset",
                        t!("design.playground.rolling.reset"),
                        |_| 9,
                    ),
                ];
                vec![
                    SettingRow::new(t!("design.playground.rolling.value"))
                        .control(
                            h_flex()
                                .flex_wrap()
                                .gap(theme.style.space.control_gap)
                                .children(actions.map(|(id, label, update)| {
                                    action_button(id, true, cx)
                                        .small()
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.props.rolling_count =
                                                update(this.props.rolling_count).min(9_999);
                                            cx.notify();
                                        }))
                                })),
                        )
                        .into_any_element(),
                    self.size_control_row("prop-roll-size", cx),
                ]
            }
            StoryId::InlineAlert => vec![
                self.status_tone_row("prop-al-tone", cx),
                self.bool_control_row("Title", "prop-al-title", p.alert_title, cx, |p, v| {
                    p.alert_title = v;
                }),
                self.bool_control_row("Detail", "prop-al-detail", p.alert_detail, cx, |p, v| {
                    p.alert_detail = v;
                }),
                self.bool_control_row(
                    "Dismissible",
                    "prop-al-dis",
                    p.alert_dismissible,
                    cx,
                    |p, v| {
                        p.alert_dismissible = v;
                        if !v {
                            p.alert_dismissed = false;
                        }
                    },
                ),
            ],
            StoryId::EmptyState => vec![
                self.prop_row(
                    "EmptyStateVariant",
                    SegmentedControl::new("prop-emp-var", p.empty_variant)
                        .small()
                        .item(SegmentedItem::text(EmptyStateVariant::Page, "Page"))
                        .item(SegmentedItem::text(EmptyStateVariant::Inline, "Inline"))
                        .item(SegmentedItem::text(EmptyStateVariant::Compact, "Compact"))
                        .on_change(cx.listener(|this, value: &EmptyStateVariant, _, cx| {
                            this.props.empty_variant = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Description",
                    "prop-emp-desc",
                    p.empty_description,
                    cx,
                    |p, v| {
                        p.empty_description = v;
                    },
                ),
                self.bool_control_row("Action CTA", "prop-emp-act", p.empty_action, cx, |p, v| {
                    p.empty_action = v;
                }),
                self.bool_control_row(
                    "Generative art (Page)",
                    "prop-emp-art",
                    p.empty_art,
                    cx,
                    |p, v| {
                        p.empty_art = v;
                    },
                ),
                self.bool_control_row(
                    "Artwork (Page)",
                    "prop-emp-artwork",
                    p.empty_artwork,
                    cx,
                    |p, v| {
                        p.empty_artwork = v;
                    },
                ),
            ],
            StoryId::StageProgress => vec![
                self.prop_row(
                    "Active stage",
                    SegmentedControl::new("prop-sp-stage", p.stage_index)
                        .small()
                        .item(SegmentedItem::text(0usize, "Queued"))
                        .item(SegmentedItem::text(1usize, "Generating"))
                        .item(SegmentedItem::text(2usize, "Finalizing"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.stage_index = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Failed state",
                    "prop-sp-fail",
                    p.stage_failed,
                    cx,
                    |p, v| {
                        p.stage_failed = v;
                    },
                ),
            ],
            StoryId::DropZone => vec![
                SettingRow::new("Accepted types")
                    .description("Configured to accept Image and Video files.")
                    .control(caption("AssetType::{Image, Video}", cx))
                    .into_any_element(),
                self.bool_control_row(
                    "Frameless",
                    "prop-drop-frameless",
                    p.drop_zone_frameless,
                    cx,
                    |p, v| {
                        p.drop_zone_frameless = v;
                    },
                ),
            ],
            StoryId::Toast => vec![
                self.prop_row(
                    "Tone",
                    SegmentedControl::new("prop-toast-tone", p.toast_tone)
                        .small()
                        .item(SegmentedItem::text(ToastToneKind::Info, "Info"))
                        .item(SegmentedItem::text(ToastToneKind::Success, "Success"))
                        .item(SegmentedItem::text(ToastToneKind::Error, "Error"))
                        .on_change(cx.listener(|this, value: &ToastToneKind, _, cx| {
                            this.props.toast_tone = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Autohide",
                    "prop-toast-auto",
                    p.toast_autohide,
                    cx,
                    |p, v| {
                        p.toast_autohide = v;
                    },
                ),
                self.bool_control_row(
                    "Include action button",
                    "prop-toast-act",
                    p.toast_action,
                    cx,
                    |p, v| {
                        p.toast_action = v;
                    },
                ),
                self.bool_control_row(
                    "Custom copy report",
                    "prop-toast-custom-copy",
                    p.toast_custom_copy,
                    cx,
                    |p, v| {
                        p.toast_custom_copy = v;
                    },
                ),
            ],
            StoryId::Dialog => vec![
                self.prop_row(
                    "DialogVariant",
                    SegmentedControl::new("prop-dlg-var", p.dialog_variant)
                        .small()
                        .item(SegmentedItem::text(DialogVariant::Form, "Form"))
                        .item(SegmentedItem::text(DialogVariant::Confirm, "Confirm"))
                        .item(SegmentedItem::text(
                            DialogVariant::Destructive,
                            "Destructive",
                        ))
                        .on_change(cx.listener(|this, value: &DialogVariant, _, cx| {
                            this.props.dialog_variant = *value;
                            cx.notify();
                        })),
                ),
                self.prop_row(
                    "DialogSize",
                    SegmentedControl::new("prop-dlg-size", p.dialog_size)
                        .small()
                        .item(SegmentedItem::text(DialogSize::Small, "Small"))
                        .item(SegmentedItem::text(DialogSize::Medium, "Medium"))
                        .item(SegmentedItem::text(DialogSize::Large, "Large"))
                        .item(SegmentedItem::text(DialogSize::Preview, "Preview"))
                        .on_change(cx.listener(|this, value: &DialogSize, _, cx| {
                            this.props.dialog_size = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "primary_disabled",
                    "prop-dlg-dis",
                    p.dialog_primary_disabled,
                    cx,
                    |p, v| {
                        p.dialog_primary_disabled = v;
                    },
                ),
            ],
            StoryId::OverlayPanel => vec![
                self.bool_control_row(
                    "Present",
                    "prop-ov-present",
                    p.overlay_present,
                    cx,
                    |p, v| {
                        p.overlay_present = v;
                    },
                ),
                self.prop_row(
                    "Header",
                    SegmentedControl::new("prop-ov-header", p.overlay_header)
                        .small()
                        .item(SegmentedItem::text(OverlayHeaderMode::Close, "Close"))
                        .item(SegmentedItem::text(OverlayHeaderMode::Title, "Title"))
                        .item(SegmentedItem::text(OverlayHeaderMode::None, "None"))
                        .on_change(cx.listener(|this, value: &OverlayHeaderMode, _, cx| {
                            this.props.overlay_header = *value;
                            cx.notify();
                        })),
                ),
                self.prop_row(
                    "Side",
                    SegmentedControl::new("prop-ov-side", p.overlay_side)
                        .small()
                        .item(SegmentedItem::text(OverlaySideKind::Left, "Left"))
                        .item(SegmentedItem::text(OverlaySideKind::Right, "Right"))
                        .on_change(cx.listener(|this, value: &OverlaySideKind, _, cx| {
                            this.props.overlay_side = *value;
                            cx.notify();
                        })),
                ),
                self.prop_row(
                    "Width",
                    SegmentedControl::new("prop-ov-width", p.overlay_width)
                        .small()
                        .item(SegmentedItem::text(240usize, "240"))
                        .item(SegmentedItem::text(300usize, "300"))
                        .item(SegmentedItem::text(360usize, "360"))
                        .on_change(cx.listener(|this, value: &usize, _, cx| {
                            this.props.overlay_width = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Elevated",
                    "prop-ov-elevated",
                    p.overlay_elevated,
                    cx,
                    |p, v| {
                        p.overlay_elevated = v;
                    },
                ),
            ],
            StoryId::TrashCard => vec![
                self.bool_control_row("Selected", "prop-trash-selected", p.selected, cx, |p, v| {
                    p.selected = v;
                }),
                self.bool_control_row("Busy", "prop-trash-busy", p.disabled, cx, |p, v| {
                    p.disabled = v;
                }),
                self.size_control_row("prop-trash-size", cx),
            ],
            StoryId::MediaFrame => vec![
                self.bool_control_row(
                    "show_state_copy",
                    "prop-media_copy",
                    p.media_copy,
                    cx,
                    |p, v| p.media_copy = v,
                ),
                self.prop_row(
                    "MediaState",
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .children(MediaStateKind::ALL.into_iter().map(|kind| {
                            let selected = p.media_state == kind;
                            let button = action_button(format!("prop-mf-state-{kind:?}"), true, cx)
                                .small()
                                .label(kind.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.props.media_state = kind;
                                    cx.notify();
                                }));
                            if selected {
                                button.primary()
                            } else {
                                button
                            }
                        })),
                ),
                self.prop_row(
                    "MediaFit",
                    SegmentedControl::new("prop-mf-fit", p.media_fit)
                        .small()
                        .item(SegmentedItem::text(MediaFit::Contain, "Contain"))
                        .item(SegmentedItem::text(MediaFit::Cover, "Cover"))
                        .on_change(cx.listener(|this, value: &MediaFit, _, cx| {
                            this.props.media_fit = *value;
                            cx.notify();
                        })),
                ),
                self.prop_row(
                    "MediaBackdrop",
                    SegmentedControl::new("prop-mf-bg", p.media_backdrop)
                        .small()
                        .item(SegmentedItem::text(MediaBackdrop::Dark, "Dark"))
                        .item(SegmentedItem::text(MediaBackdrop::Light, "Light"))
                        .item(SegmentedItem::text(MediaBackdrop::Gray, "Gray"))
                        .item(SegmentedItem::text(MediaBackdrop::Checker, "Checker"))
                        .on_change(cx.listener(|this, value: &MediaBackdrop, _, cx| {
                            this.props.media_backdrop = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Filmstrip mode",
                    "prop-mf-film",
                    p.media_filmstrip,
                    cx,
                    |p, v| {
                        p.media_filmstrip = v;
                    },
                ),
                self.bool_control_row("Viewer mode", "prop-mf-view", p.media_viewer, cx, |p, v| {
                    p.media_viewer = v;
                }),
            ],
            StoryId::CompareView => vec![self.prop_row(
                "Split point",
                h_flex().gap(theme.style.space.control_gap).children(
                    [(0, 0.), (50, 0.5), (100, 1.)].map(|(percent, ratio)| {
                        action_button(("prop-compare-anchor", percent), true, cx)
                            .small()
                            .label(crate::format::percentage(percent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.compare_state
                                    .update(cx, |state, cx| state.snap_ratio(ratio, cx));
                            }))
                    }),
                ),
            )],
            StoryId::VideoPlayer => vec![self.prop_row(
                "Markers",
                SwitchField::new("prop-video-markers", p.video_markers)
                    .accessibility_label("Markers")
                    .divider(false)
                    .with_size(Size::Small)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.props.video_markers = *checked;
                        let markers = demo_video_markers(*checked);
                        this.demo_video
                            .update(cx, |player, cx| player.set_markers(markers, cx));
                        cx.notify();
                    })),
            )],
            StoryId::HeroAndBrand => vec![
                self.bool_control_row(
                    "subtitle",
                    "prop-hero_subtitle",
                    p.hero_subtitle,
                    cx,
                    |p, v| p.hero_subtitle = v,
                ),
                self.prop_row(
                    "HeroHeaderVariant",
                    SegmentedControl::new("prop-hero-var", p.hero_variant)
                        .small()
                        .item(SegmentedItem::text(HeroHeaderVariant::Display, "Display"))
                        .item(SegmentedItem::text(HeroHeaderVariant::Hero, "Hero"))
                        .on_change(cx.listener(|this, value: &HeroHeaderVariant, _, cx| {
                            this.props.hero_variant = *value;
                            cx.notify();
                        })),
                ),
                self.bool_control_row(
                    "Wash gradient",
                    "prop-hero-wash",
                    p.hero_wash,
                    cx,
                    |p, v| {
                        p.hero_wash = v;
                    },
                ),
                self.bool_control_row("Generative art", "prop-hero-art", p.hero_art, cx, |p, v| {
                    p.hero_art = v;
                }),
                self.bool_control_row(
                    "CoverArt status badge",
                    "prop-hero-cover",
                    p.cover_status,
                    cx,
                    |p, v| {
                        p.cover_status = v;
                    },
                ),
            ],
            StoryId::GenerativeAndCelebration => vec![
                self.prop_row(
                    "ArtTone",
                    SegmentedControl::new("prop-art-tone", p.art_tone)
                        .small()
                        .item(SegmentedItem::text(ArtTone::Vivid, "Vivid"))
                        .item(SegmentedItem::text(ArtTone::Soft, "Soft"))
                        .item(SegmentedItem::text(ArtTone::Muted, "Muted"))
                        .on_change(cx.listener(|this, value: &ArtTone, _, cx| {
                            this.props.art_tone = *value;
                            cx.notify();
                        })),
                ),
                self.prop_row(
                    "Seed",
                    h_flex()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            action_button("prop-art-seed-dec", p.art_seed > 0, cx)
                                .small()
                                .label("-")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.props.art_seed = this.props.art_seed.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(caption(format!("{}", p.art_seed), cx))
                        .child(
                            action_button("prop-art-seed-inc", true, cx)
                                .small()
                                .label("+")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.props.art_seed += 1;
                                    cx.notify();
                                })),
                        ),
                ),
                self.bool_control_row(
                    "Burst tier (vs Glow)",
                    "prop-cel-burst",
                    p.celebration_burst,
                    cx,
                    |p, v| {
                        p.celebration_burst = v;
                    },
                ),
            ],
            StoryId::Icons | StoryId::TypographyAndTokens => {
                vec![self.size_control_row("prop-scale-size", cx)]
            }
        }
    }

    fn prop_row(&self, title: &'static str, control: impl IntoElement) -> AnyElement {
        SettingRow::new(title).control(control).into_any_element()
    }

    fn size_control_row(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        self.prop_row(
            "Size",
            SegmentedControl::new(id, self.props.size)
                .small()
                .item(SegmentedItem::text(Size::Small, "SM"))
                .item(SegmentedItem::text(Size::Medium, "MD"))
                .item(SegmentedItem::text(Size::Large, "LG"))
                .on_change(cx.listener(|this, value: &Size, _, cx| {
                    this.props.size = *value;
                    cx.notify();
                })),
        )
    }

    fn status_tone_row(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        self.prop_row(
            "StatusTone",
            SegmentedControl::new(id, self.props.status_tone)
                .small()
                .item(SegmentedItem::text(StatusTone::Neutral, "Neutral"))
                .item(SegmentedItem::text(StatusTone::Info, "Info"))
                .item(SegmentedItem::text(StatusTone::Success, "Success"))
                .item(SegmentedItem::text(StatusTone::Warning, "Warning"))
                .item(SegmentedItem::text(StatusTone::Danger, "Danger"))
                .item(SegmentedItem::text(StatusTone::Running, "Running"))
                .on_change(cx.listener(|this, value: &StatusTone, _, cx| {
                    this.props.status_tone = *value;
                    cx.notify();
                })),
        )
    }

    fn bool_control_row(
        &self,
        title: &'static str,
        id: &'static str,
        checked: bool,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut PlaygroundProps, bool) + 'static,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let control = SwitchField::new(id, checked)
            .accessibility_label(title)
            .divider(false)
            .with_size(Size::Small)
            .on_change(move |next, _, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| {
                        apply(&mut this.props, *next);
                        cx.notify();
                    });
                }
            });
        self.prop_row(title, control)
    }
}

impl Render for ComponentGalleryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let entry = story_entry(self.active);
        let top_bar = self.render_top_bar(&theme, cx);
        let sidebar = self.render_sidebar(&theme, cx);
        let header = self.render_story_header(entry, &theme, cx);
        let preview = self.render_preview_stage(&theme, window, cx);
        let controls = self.render_controls_panel(&theme, cx);

        v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.colors.surface.canvas)
            .text_color(theme.colors.text.primary)
            .child(top_bar)
            .child(
                h_flex().flex_1().min_h_0().w_full().child(sidebar).child(
                    div().flex_1().min_w_0().h_full().child(
                        ScrollRegion::new("playground-main-scroll").child(
                            v_flex()
                                .w_full()
                                .max_w(theme.style.layout.browse_max_width)
                                .mx_auto()
                                .gap(theme.style.space.section_gap)
                                .p(theme.style.space.panel_padding)
                                .child(header)
                                .child(preview)
                                .child(controls),
                        ),
                    ),
                ),
            )
    }
}

fn story_entry(id: StoryId) -> &'static StoryEntry {
    CATALOG
        .iter()
        .find(|entry| entry.id == id)
        .unwrap_or(&CATALOG[0])
}

fn filtered_catalog(query: &str) -> Vec<&'static StoryEntry> {
    if query.is_empty() {
        return CATALOG.iter().collect();
    }
    CATALOG
        .iter()
        .filter(|entry| {
            entry.name.to_lowercase().contains(query)
                || entry.category.label().to_lowercase().contains(query)
                || entry.module_path.to_lowercase().contains(query)
                || entry.origin.label().to_lowercase().contains(query)
        })
        .collect()
}

fn system_mode(appearance: WindowAppearance) -> ResolvedMode {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ResolvedMode::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ResolvedMode::Dark,
    }
}

fn demo_video_markers(enabled: bool) -> Vec<Duration> {
    if enabled {
        vec![Duration::new(3, 0), Duration::new(7, 0)]
    } else {
        Vec::new()
    }
}

fn caption(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let theme = cx.global::<AppTheme>();
    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
        .text_color(theme.colors.text.muted)
        .child(text.into())
}

fn demo_diff_lines() -> Vec<DiffLine> {
    vec![
        DiffLine::new(
            DiffLineTone::Context,
            Some(14),
            "let theme = cx.global::<AppTheme>();",
            0,
        ),
        DiffLine::new(
            DiffLineTone::Removed,
            Some(15),
            "let color = theme.colors.text.muted;",
            0,
        ),
        DiffLine::new(
            DiffLineTone::Added,
            Some(15),
            "let color = theme.colors.text.primary;",
            0,
        ),
        DiffLine::new(
            DiffLineTone::Context,
            Some(16),
            "element.text_color(color)",
            0,
        ),
        DiffLine::gap(18),
        DiffLine::new(DiffLineTone::Context, Some(35), "if reduced_motion {", 0),
        DiffLine::new(
            DiffLineTone::Added,
            Some(36),
            "    return element;",
            0,
        ),
        DiffLine::new(DiffLineTone::Context, Some(37), "}", 0),
    ]
}

fn demo_mention_candidates() -> Vec<MentionCandidate> {
    let sources = [
        (
            "entities/lin-xiao.xml",
            r#"<entity id="lin-xiao" kind="character" name="Lin Xiao">
  <alias>Lin</alias>
  <summary>Lead character for the gallery scene.</summary>
  <variant id="default" name="Young">
    <desc>A calm young lead with short black hair.</desc>
  </variant>
</entity>
"#,
        ),
        (
            "entities/rain-inn.xml",
            r#"<entity id="rain-inn" kind="location" name="Rain Inn">
  <summary>A timber inn in the rain.</summary>
  <variant id="default" name="Night">
    <desc>Warm lantern light behind wet wooden beams.</desc>
  </variant>
</entity>
"#,
        ),
        (
            "entities/signal-lantern.xml",
            r#"<entity id="signal-lantern" kind="prop" name="Signal Lantern">
  <summary>A brass lantern used to signal the ferry.</summary>
  <variant id="default" name="Lit">
    <desc>Amber glass with a copper frame.</desc>
  </variant>
</entity>
"#,
        ),
        (
            "entities/ink-wash.xml",
            r#"<entity id="ink-wash" kind="style" name="Ink Wash">
  <summary>Muted ink wash illustration style.</summary>
  <variant id="default" name="Soft">
    <desc>Loose brush edges with paper grain.</desc>
  </variant>
</entity>
"#,
        ),
    ];
    let mut update = SemanticUpdate::new();
    for (path, xml) in sources {
        update = update.with_file(parse_source(
            SourceFile::new(
                path.to_owned(),
                "gallery-demo".to_owned(),
                Arc::from(xml.as_bytes()),
            ),
            None,
        ));
    }
    let snapshot = update_snapshot(None, update);
    completion(&snapshot, "@", 1).candidates().to_vec()
}

fn all_concepts() -> [Concept; 51] {
    [
        Concept::Home,
        Concept::Projects,
        Concept::Folder,
        Concept::FolderOpen,
        Concept::Canvas,
        Concept::Document,
        Concept::AssetLibrary,
        Concept::Image,
        Concept::Video,
        Concept::Audio,
        Concept::Scene,
        Concept::Group,
        Concept::Assistant,
        Concept::Model,
        Concept::MediaModels,
        Concept::Generate,
        Concept::Thinking,
        Concept::Plugins,
        Concept::Connector,
        Concept::Disconnect,
        Concept::Settings,
        Concept::GeneralSettings,
        Concept::Run,
        Concept::Stop,
        Concept::Pause,
        Concept::Add,
        Concept::Delete,
        Concept::Close,
        Concept::More,
        Concept::Search,
        Concept::Undo,
        Concept::Redo,
        Concept::Retry,
        Concept::Copy,
        Concept::Copied,
        Concept::Attachment,
        Concept::Share,
        Concept::Reveal,
        Concept::Terminal,
        Concept::Logs,
        Concept::Appearance,
        Concept::Personalization,
        Concept::About,
        Concept::Sidebar,
        Concept::Focus,
        Concept::AutoArrange,
        Concept::SnapToGrid,
        Concept::History,
        Concept::Fork,
        Concept::Back,
        Concept::Forward,
    ]
}

fn token_swatches(theme: &AppTheme) -> [(&'static str, gpui_kit::Hsla); 30] {
    let colors = &theme.colors;
    [
        ("surface/canvas", colors.surface.canvas),
        ("surface/panel", colors.surface.panel),
        ("surface/sunken", colors.surface.sunken),
        ("surface/raised", colors.surface.raised),
        ("surface/node", colors.surface.node),
        ("surface/scrim", colors.surface.scrim),
        ("text/primary", colors.text.primary),
        ("text/secondary", colors.text.secondary),
        ("text/muted", colors.text.muted),
        ("text/on_accent", colors.text.on_accent),
        ("border/default", colors.border.default),
        ("border/subtle", colors.border.subtle),
        ("border/focus", colors.border.focus),
        ("accent/default", colors.accent.default),
        ("accent/hover", colors.accent.hover),
        ("accent/subtle", colors.accent.subtle),
        ("accent/text", colors.accent.text),
        ("state/hover", colors.state.hover),
        ("state/pressed", colors.state.pressed),
        ("state/selected", colors.state.selected),
        ("status/success", colors.status.success),
        ("status/warning", colors.status.warning),
        ("status/danger", colors.status.danger),
        ("status/info", colors.status.info),
        ("canvas/grid", colors.canvas.grid),
        ("canvas/edge", colors.canvas.edge),
        ("canvas/edge_active", colors.canvas.edge_active),
        ("canvas/port", colors.canvas.port),
        ("effect/shadow", colors.effect.shadow),
        ("effect/highlight", colors.effect.highlight),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::base::ReduceMotionPreference;
    use gpui_kit::component::{IndexPath, Root, Size};
    use gpui_kit::{AppContext as _, SharedString, TestAppContext};
    use theme::{AppearanceMode, PaletteId, StyleTheme};

    use super::{CATALOG, ComponentGalleryView, PlaygroundProps, filtered_catalog};

    #[test]
    fn catalog_entries_have_unique_ids_and_names() {
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for entry in CATALOG {
            assert!(ids.insert(entry.id), "duplicate story id: {:?}", entry.id);
            assert!(
                names.insert(entry.name),
                "duplicate story name: {}",
                entry.name
            );
        }
    }

    #[test]
    fn catalog_search_matches_name_origin_and_module() {
        assert_eq!(filtered_catalog("").len(), CATALOG.len());
        assert!(filtered_catalog("button").len() >= 3);
        assert!(!filtered_catalog("kit wrapped").is_empty());
        assert!(!filtered_catalog("segmented").is_empty());
        assert!(filtered_catalog("definitely-nonexistent-component").is_empty());
    }

    #[test]
    fn mention_demo_candidates_are_populated() {
        assert!(!super::demo_mention_candidates().is_empty());
    }

    #[gpui_kit::test]
    fn every_story_renders_across_theme_and_motion_modes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
        });
        let mut gallery = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| ComponentGalleryView::new(window, cx));
            gallery = Some(view.clone());
            Root::new(view, window, cx)
        });
        let gallery = gallery.expect("gallery view");

        for entry in CATALOG {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.active = entry.id;
                    this.props = PlaygroundProps::default();
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        for entry in CATALOG {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.active = entry.id;
                    this.props = PlaygroundProps::default();
                    this.props.disabled = true;
                    this.props.selected = true;
                    this.props.size = Size::Large;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        for style in [StyleTheme::Precision, StyleTheme::Tactile] {
            for appearance in [
                AppearanceMode::System,
                AppearanceMode::Light,
                AppearanceMode::Dark,
            ] {
                for palette in ["graphite", "paper", "tide"] {
                    window.update(|_, cx| {
                        gallery.update(cx, |this, cx| {
                            this.preference.style = style;
                            this.preference.appearance = appearance;
                            this.preference.palette = PaletteId(palette.to_owned());
                            this.apply_theme(cx);
                        });
                    });
                    for entry in CATALOG {
                        window.update(|window, cx| {
                            gallery.update(cx, |this, cx| {
                                this.active = entry.id;
                                this.props = PlaygroundProps::default();
                                cx.notify();
                            });
                            window.draw(cx).clear(cx);
                        });
                    }
                }
            }
        }

        window.update(|window, cx| {
            super::set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx);
            gallery.update(cx, |this, _| {
                this.reduce_motion = ReduceMotionPreference::Reduce;
            });
            let search = gallery.read(cx).sidebar_search.clone();
            search.update(cx, |search, cx| search.set_value("table", window, cx));
            window.draw(cx).clear(cx);
        });
        assert!(!filtered_catalog("table").is_empty());

        window.update(|window, cx| {
            gallery.update(cx, |this, cx| {
                this.select_story(super::StoryId::InlineAlert, cx);
                this.props.disabled = true;
                this.props.selected = true;
                this.props.alert_dismissible = true;
                this.props.alert_dismissed = true;
                this.select_story(super::StoryId::OverlayPanel, cx);
                assert!(!this.props.disabled);
                assert!(!this.props.selected);
                assert!(!this.props.alert_dismissed);
                this.props.overlay_present = false;
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });

        for kind in super::MediaStateKind::ALL {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.select_story(super::StoryId::MediaFrame, cx);
                    this.props.media_state = kind;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        for vertical in [false, true] {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.select_story(super::StoryId::Split, cx);
                    this.props.split_vertical = vertical;
                    this.props.split_left = true;
                    this.props.split_right = true;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        for present in [false, true, false] {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.select_story(super::StoryId::OverlayPanel, cx);
                    this.props.overlay_present = present;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        for (header, elevated) in [
            (super::OverlayHeaderMode::Close, false),
            (super::OverlayHeaderMode::Title, false),
            (super::OverlayHeaderMode::Title, true),
            (super::OverlayHeaderMode::None, false),
        ] {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.select_story(super::StoryId::OverlayPanel, cx);
                    this.props.overlay_header = header;
                    this.props.overlay_elevated = elevated;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        for collapsed in [true, false] {
            window.update(|window, cx| {
                gallery.update(cx, |this, cx| {
                    this.select_story(super::StoryId::Sidebar, cx);
                    this.props.sidebar_collapsed = collapsed;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        window.update(|window, cx| {
            gallery.update(cx, |this, cx| {
                this.select_story(super::StoryId::DropZone, cx);
                this.props.drop_zone_frameless = true;
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });

        window.update(|window, cx| {
            gallery.update(cx, |this, cx| {
                this.select_story(super::StoryId::FeatureAndScroller, cx);
                this.props.feature_fade = true;
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
    }

    #[gpui_kit::test]
    fn reset_props_restores_draft_and_controlled_story_state(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
        });
        let mut gallery = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| ComponentGalleryView::new(window, cx));
            gallery = Some(view.clone());
            Root::new(view, window, cx)
        });
        let gallery = gallery.expect("gallery view");

        window.update(|window, cx| {
            gallery.update(cx, |this, cx| {
                this.props.disabled = true;
                this.props.last_event = SharedString::from("changed");
                this.demo_search.update(cx, |state, cx| {
                    state.set_value("changed search", window, cx);
                });
                this.demo_input.update(cx, |state, cx| {
                    state.set_value("changed name", window, cx);
                });
                this.demo_textarea.update(cx, |state, cx| {
                    state.set_value("changed prompt", window, cx);
                });
                this.demo_select.update(cx, |state, cx| {
                    state.set_selected_index(Some(IndexPath::default().row(2)), window, cx);
                });
                this.mention_state.select(2);
                this.split_state_h
                    .update(cx, |state, cx| state.insert_panel(None, None, cx));
                this.split_state_v
                    .update(cx, |state, cx| state.insert_panel(None, None, cx));
                assert!(!this.split_state_h.read(cx).sizes().is_empty());
                assert!(!this.split_state_v.read(cx).sizes().is_empty());
                this.reset_props(window, cx);

                assert!(!this.props.disabled);
                assert_eq!(this.props.last_event.to_string(), "No interaction yet");
                assert_eq!(this.demo_search.read(cx).value().to_string(), "");
                assert_eq!(
                    this.demo_input.read(cx).value().to_string(),
                    "Night Courier"
                );
                assert_eq!(
                    this.demo_textarea.read(cx).value().to_string(),
                    "A calm studio workspace with semantic theme tokens."
                );
                assert_eq!(
                    this.demo_select.read(cx).selected_index(cx),
                    Some(IndexPath::default().row(0))
                );
                assert_eq!(this.mention_state.selected_index(), 0);
                assert!(this.split_state_h.read(cx).sizes().is_empty());
                assert!(this.split_state_v.read(cx).sizes().is_empty());
            });
        });
    }
}
