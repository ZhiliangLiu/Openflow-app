pub mod action_state;
pub mod brand;
pub mod celebration;
pub mod choice;
pub mod composer_frame;
pub mod controls;
pub mod count_badge;
pub mod dialog;
pub mod diff_view;
pub mod disclosure;
pub mod drop_zone;
pub mod empty_state;
pub mod feature_row;
pub mod filter_bar;
pub mod form;
pub mod gallery;
pub mod generative_art;
pub mod hero;
pub mod hold_confirm;
pub mod icon_button;
pub mod icons;
pub mod inline_alert;
pub mod media;
pub mod mention_picker;
pub mod menu;
pub mod option_card;
pub mod overlay_panel;
pub mod page;
pub mod panel_header;
#[cfg(feature = "playground")]
pub mod playground;
pub mod reference_details;
pub mod rolling_number;
pub mod row;
pub mod scroll_region;
pub mod search_field;
pub(crate) mod second_ticker;
pub mod segmented;
pub mod sidebar;
pub mod split;
pub mod stage_progress;
pub mod status;
pub mod surface;
pub mod table;
pub mod tabs;
pub mod task_center;
pub(crate) mod toast;
pub mod trash_card;

pub use action_state::{ActionState, MultiStateButton};
pub use brand::{BrandBackdrop, CoverArt};
pub use celebration::{
    Celebration, CelebrationGate, FIRST_GENERATION, FIRST_PROJECT, celebrate_first_generation,
};
pub use choice::{ChoiceCard, ColorSwatch, ThemePreview};
pub use composer_frame::ComposerFrame;
pub use controls::{
    CheckboxField, FilterChip, InputField, NumberField, SelectField, SelectTrigger,
    SelectTriggerVariant, SwitchField, TextareaField, ToggleChip, ToggleGroup, shortcut_keycap,
};
pub use count_badge::CountBadge;
pub use dialog::{AppDialog, DialogActions, DialogSize, DialogVariant};
pub use diff_view::{DiffLine, DiffLineTone, DiffView};
pub use disclosure::Disclosure;
pub use drop_zone::DropZone;
pub use empty_state::{EmptyState, EmptyStateVariant};
pub use feature_row::{FeatureRow, HorizontalScroller};
pub use filter_bar::{FilterBar, SelectionBar};
pub use form::{Field, FieldRow, FormActions, FormActionsBand, FormSection, SettingRow};
pub use generative_art::{ArtTone, GenerativeArt};
pub use hero::{HeroHeader, HeroHeaderVariant};
pub use hold_confirm::HoldToConfirmButton;
pub use icon_button::{IconButton, IconButtonVariant};
pub use inline_alert::InlineAlert;
pub use mention_picker::{
    MENTION_LIMIT, MentionAcceptance, MentionCandidate, MentionCandidateKind, MentionCompletion,
    MentionPicker, MentionState, ReferenceChip, ReferenceChipResolution, ReferenceChipState,
    ReopenedMention, apply_mention, apply_reference_edit, canvas_image_candidates, category_name,
    completion, completion_in_scope, completion_with_recency, completion_with_recency_in_scope,
    diagnostic_key,
    diagnostic_message, format_diagnostic, format_diagnostic_error, insert_reference,
    mention_page_size, mention_refinement_marker, recent_mentions, record_recent_mention,
    reference_addresses, reference_at_offset, reference_catalog, reference_catalog_for,
    reference_catalog_for_canvas, reference_catalog_in_scope, reference_category,
    reference_chips, reference_preview, reference_source_address,
    reopen_closed_chip_for_refinement,
    reopen_closed_chip_for_refinement_in_scope, resolve_reference_chip,
    with_description_only, without_document_references,
};
pub(crate) use mention_picker::reference_chips_with_canvas_candidates;
pub use menu::{AppMenu, AppMenuItem};
pub use option_card::{OptionCard, OptionCardIndicator, option_media_size, option_media_size_for};
pub use overlay_panel::{OverlayHeader, OverlayPanel};
pub use page::{FloatingToolbar, PageScaffold, PageWidth, SectionHeader, ToolbarSeparator};
pub use panel_header::PanelHeader;
pub use reference_details::{
    ReferenceAnchor, ReferenceDetails, ReferenceDetailsContent, ReferenceDetailsEvent,
    ReferenceDetailsPanel, ReferenceDetailsState, ReferenceEditChoice, ReferenceEditCursor,
    ReferenceEditField, ReferenceEditOptions,
};
pub use rolling_number::{RollingMode, RollingNumber};
pub use row::Row;
pub use scroll_region::{ScrollRegion, contain_vertical_scroll, persistent_scroll_handle};
pub use search_field::SearchField;
pub(crate) use second_ticker::SecondTicker;
pub use segmented::{SegmentedControl, SegmentedItem};
pub use sidebar::{AppSidebar, NavItem, NavSection};
pub use split::{AppSplit, SplitPanel};
pub use stage_progress::StageProgress;
pub use status::{StatusBadge, StatusBadgeVariant, StatusDot, StatusTone, TextStateSwap};
pub use surface::{InteractiveSurface, Surface, SurfaceVariant};
pub use table::{ColumnAlign, ColumnWidth, SimpleTable, TableColumn, TableRow};
pub use tabs::{TabItem, Tabs, TabsVariant};
pub use task_center::{TaskCenterButton, TaskCenterPopover};
pub use trash_card::{TrashCard, TrashCardThumbnail};

use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{
    Button, ButtonRounded, ButtonVariant, ButtonVariants,
};
use gpui_kit::component::dialog::{AlertDialog, Cancel, Confirm, DialogFooter};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{
    Disableable, FocusableExt as _, Icon, Selectable, Sizable, Size, Theme, h_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Action, AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, Font, FontWeight,
    IndentAdjustment, InteractiveElement, Interactivity, IntoElement, LineFragment,
    ParentElement, Pixels, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div, font, px,
};
use theme::{AppTheme, Elevation, FocusRingPlacement, SizeMetrics, TypographyRole};

use icons::{Concept, concept};

pub fn action_button(id: impl Into<ElementId>, enabled: bool, cx: &App) -> ActionButton {
    let size = cx.global::<AppTheme>().style.default_size;
    action_button_sized(id, enabled, size, cx)
}

pub fn action_button_sized(
    id: impl Into<ElementId>,
    enabled: bool,
    size: Size,
    cx: &App,
) -> ActionButton {
    let theme = cx.global::<AppTheme>();
    ActionButton::new(
        button_state(Button::new(id), enabled, false, cx),
        size,
        true,
        theme.style.typography(TypographyRole::Button, size).weight,
    )
}

#[derive(IntoElement)]
pub struct ActionButton {
    button: Button,
    size: Size,
    with_box: bool,
    font_weight: FontWeight,
    has_label: bool,
    has_children: bool,
    kit_size: Option<Size>,
    style: StyleRefinement,
}

impl ActionButton {
    fn new(button: Button, size: Size, with_box: bool, font_weight: FontWeight) -> Self {
        Self {
            button,
            size,
            with_box,
            font_weight,
            has_label: false,
            has_children: false,
            kit_size: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.has_label = true;
        self.button = self.button.label(label);
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.button = self.button.icon(icon);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.button = self.button.tooltip(tooltip);
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.button = self.button.accessibility_label(label);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.button = self.button.on_click(handler);
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.button = self.button.loading(loading);
        self
    }

    pub fn toggled(mut self, toggled: bool) -> Self {
        self.button = self.button.toggled(toggled);
        self
    }

    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.button = self.button.track_focus(focus_handle);
        self
    }

    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.button = self.button.tab_stop(tab_stop);
        self
    }

    pub fn aria_expanded(mut self, expanded: bool) -> Self {
        self.button = self.button.aria_expanded(expanded);
        self
    }

    pub fn outline(mut self) -> Self {
        self.button = self.button.outline();
        self
    }

    pub fn rounded(mut self, rounded: impl Into<ButtonRounded>) -> Self {
        self.button = self.button.rounded(rounded);
        self
    }
}

impl Styled for ActionButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ActionButton {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.has_children = true;
        self.button.extend(elements);
    }
}

impl InteractiveElement for ActionButton {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.button.interactivity()
    }
}

impl Selectable for ActionButton {
    fn selected(mut self, selected: bool) -> Self {
        self.button = self.button.selected(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.button.is_selected()
    }
}

impl Disableable for ActionButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.button = self.button.disabled(disabled);
        self
    }
}

impl Sizable for ActionButton {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.kit_size = Some(size.into());
        self
    }
}

impl ButtonVariants for ActionButton {
    fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.button = self.button.with_variant(variant);
        self
    }
}

impl DropdownMenu for ActionButton {}

impl RenderOnce for ActionButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ActionButton {
            button,
            size,
            with_box,
            font_weight,
            has_label,
            has_children,
            kit_size,
            style,
        } = self;
        let icon_only = with_box && !has_label && !has_children;
        let mut button =
            project_action_button_metrics(button, size, cx, with_box, icon_only)
                .font_weight(font_weight)
                .refine_style(&style);
        if let Some(kit_size) = kit_size {
            button = button.with_size(kit_size);
        }
        button
    }
}

fn projected_kit_size(metrics: SizeMetrics) -> Size {
    Size::Size(px(metrics.icon.as_f32() / 0.75))
}

fn project_action_button_metrics(
    button: Button,
    size: Size,
    cx: &App,
    with_box: bool,
    icon_only: bool,
) -> Button {
    if matches!(size, Size::Size(_)) {
        return button.with_size(size);
    }
    let metrics = cx.global::<AppTheme>().style.size_metrics(size);
    let button = button.with_size(projected_kit_size(metrics));
    if !with_box {
        return button;
    }
    if icon_only {
        let height = scaled(metrics.button_height, cx);
        button
            .w_auto()
            .h(height)
            .min_w(height)
            .px_0()
            .text_size(scaled(metrics.button_text, cx))
    } else {
        button
            .h(scaled(metrics.button_height, cx))
            .px(scaled(metrics.button_padding_x, cx))
            .text_size(scaled(metrics.button_text, cx))
    }
}

pub(crate) fn project_button_metrics(
    button: Button,
    size: Size,
    cx: &App,
    with_box: bool,
) -> Button {
    project_action_button_metrics(button, size, cx, with_box, false)
}

pub fn button_state(button: Button, enabled: bool, loading: bool, cx: &App) -> Button {
    let theme = cx.global::<AppTheme>();
    let button = button
        .disabled(!enabled)
        .loading(loading)
        .focus_ring(false)
        .focus_visible(|style| {
            if enabled && !loading {
                style.shadow(
                    theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel),
                )
            } else {
                style
            }
        })
        .when(!enabled, |button| {
            button.text_color(theme.colors.text.muted)
        });
    clickable(button, enabled && !loading)
}

pub fn selected_control<T: Styled>(control: T, selected: bool, cx: &App) -> T {
    if selected {
        let theme = cx.global::<AppTheme>();
        control
            .bg(theme.colors.state.selected)
            .text_color(theme.colors.accent.text)
    } else {
        control
    }
}

pub fn link_button(id: impl Into<ElementId>, enabled: bool, cx: &App) -> Button {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    project_button_metrics(
        button_state(Button::new(id), enabled, false, cx),
        size,
        cx,
        false,
    )
    .with_variant(ButtonVariant::Link)
    .font_weight(theme.style.typography(TypographyRole::Button, size).weight)
}

pub fn menu_item(label: impl Into<SharedString>, enabled: bool, cx: &App) -> PopupMenuItem {
    menu_row(label.into(), enabled, false, None, None, cx)
}

pub fn check_menu_item(
    label: impl Into<SharedString>,
    checked: bool,
    icon: Option<Icon>,
    cx: &App,
) -> PopupMenuItem {
    let leading = icon.or_else(|| checked.then(|| Icon::new(concept(Concept::Copied))));
    menu_row(label.into(), true, false, None, Some(leading), cx)
        .icon(Icon::empty())
        .checked(checked)
}

fn menu_row(
    label: SharedString,
    enabled: bool,
    danger: bool,
    shortcut: Option<(Box<dyn Action>, Option<FocusHandle>)>,
    icon_column: Option<Option<Icon>>,
    cx: &App,
) -> PopupMenuItem {
    let size = cx.global::<AppTheme>().style.default_size;
    let name = label.clone();
    PopupMenuItem::element(move |window, cx| {
        let theme = cx.global::<AppTheme>();
        let metrics = theme.style.size_metrics(size);
        let key = shortcut.as_ref().and_then(|(action, context)| {
            context
                .as_ref()
                .and_then(|context| Kbd::binding_for_action_in(action.as_ref(), context, window))
                .or_else(|| Kbd::global_binding_for_action(action.as_ref(), window))
        });

        let icon_inset = metrics.icon + metrics.gap;
        let colors = &theme.colors;
        clickable(h_flex().id("content"), enabled)
            .flex_1()
            .min_w_0()
            .min_h(scaled(metrics.list_row_height, cx))
            .mx_neg_2()
            .when(icon_column.is_some(), |row| row.ml(-icon_inset))
            .px_2()
            .justify_between()
            .gap(metrics.gap)
            .rounded(theme.style.radius.sm)
            .when(enabled, |row| {
                row.hover(|style| style.bg(colors.surface.raised.blend(colors.state.hover)))
                    .active(|style| style.bg(colors.surface.raised.blend(colors.state.pressed)))
            })
            .when_some(icon_column.clone().flatten(), |row, icon| {
                row.child(icon.with_size(Size::Small).flex_shrink_0())
            })
            .child(
                typography(div().flex_1().min_w_0(), TypographyRole::Control, size, cx)
                    .when(danger, |label| label.text_color(theme.colors.status.danger))
                    .child(name.clone()),
            )
            .when_some(key, |row, key| {
                row.child(
                    typography(key, TypographyRole::Shortcut, size, cx)
                        .text_color(theme.colors.text.muted)
                        .flex_shrink_0()
                        .p_0()
                        .border_0()
                        .bg(theme.colors.surface.raised.alpha(0.)),
                )
            })
            .when(!enabled, |row| row.opacity(theme.style.disabled_opacity()))
    })
    .accessibility_label(label)
    .disabled(!enabled)
}

pub fn list_row(id: impl Into<ElementId>, enabled: bool, selected: bool, cx: &App) -> ListItem {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    let metrics = theme.style.size_metrics(size);
    let item = ListItem::new(id)
        .disabled(!enabled)
        .selected(selected)
        .min_h(scaled(metrics.list_row_height, cx))
        .py_0()
        .px(theme.style.space.control_padding_x)
        .rounded(theme.style.radius.sm)
        .when(enabled, |item| {
            item.active(|style| style.bg(theme.colors.state.pressed))
                .focus_visible(|style| {
                    style.shadow(
                        theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.panel),
                    )
                })
                .when(selected, |item| item.text_color(theme.colors.accent.text))
        })
        .when(!enabled, |item| {
            item.opacity(theme.style.disabled_opacity())
        });
    clickable(typography(item, TypographyRole::Control, size, cx), enabled)
}

pub(crate) fn focusable_row(
    row: Stateful<Div>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.global::<AppTheme>();
    row.tab_index(0)
        .role(Role::Button)
        .aria_label(label)
        .focus_visible(|style| {
            style.shadow(theme.focus_ring(FocusRingPlacement::Inset, theme.colors.surface.panel))
        })
}

pub fn clickable<T: Styled>(control: T, _enabled: bool) -> T {
    control.cursor_default()
}

pub fn alert_dialog_style(dialog: AlertDialog, preferred_width: Pixels, cx: &App) -> AlertDialog {
    raised_surface(dialog.width(preferred_width), cx)
        .p(px(20.))
        .gap(cx.global::<AppTheme>().style.space.section_gap)
}

pub fn dialog_width(preferred_width: Pixels, window: &Window) -> Pixels {
    let width = window.viewport_size().width;
    let margin = px(24.).min(width / 8.);
    preferred_width.min(width - margin * 2.)
}

pub fn confirm_footer(
    cancel: impl Into<SharedString>,
    confirm: impl Into<SharedString>,
    danger: bool,
    cx: &App,
) -> DialogFooter {
    let confirm_button = action_button("dialog-confirm", true, cx).label(confirm.into());
    let confirm_button = if danger {
        confirm_button.danger()
    } else {
        confirm_button.primary()
    };
    DialogFooter::new()
        .child(
            action_button("dialog-cancel", true, cx)
                .label(cancel.into())
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
        )
        .child(confirm_button.on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
        }))
}

pub fn typography<T: Styled>(element: T, role: TypographyRole, size: Size, cx: &App) -> T {
    let metrics = cx.global::<AppTheme>().style.typography(role, size);
    element
        .font_family(metrics.family)
        .text_size(scaled(metrics.size, cx))
        .line_height(scaled(metrics.line_height, cx))
        .font_weight(metrics.weight)
}

pub fn wrap_text(text: &str, role: TypographyRole, size: Size, width: Pixels, cx: &App) -> String {
    let metrics = cx.global::<AppTheme>().style.typography(role, size);
    let font = Font {
        weight: metrics.weight,
        ..font(metrics.family)
    };
    let mut wrapper = cx
        .text_system()
        .line_wrapper(font, scaled(metrics.size, cx));
    let fragments = [LineFragment::text(text)];
    let mut lines = Vec::new();
    let mut start = 0;
    for boundary in wrapper.wrap_line(&fragments, width, IndentAdjustment::NoIndent) {
        lines.push(text.get(start..boundary.ix).unwrap_or_default().trim());
        start = boundary.ix;
    }
    lines.push(text.get(start..).unwrap_or_default().trim());
    lines.join("\n")
}

#[expect(
    clippy::disallowed_methods,
    reason = "The user's font scale lives only on the Kit theme, so this shared text scale factor reads its runtime font size."
)]
pub(crate) fn text_scale(cx: &App) -> f32 {
    let base_size = cx.global::<AppTheme>().style.font.size_md;
    Theme::global(cx).font_size / base_size
}

pub(crate) fn scaled(length: Pixels, cx: &App) -> Pixels {
    length * text_scale(cx)
}

fn raised_surface<T: Styled>(element: T, cx: &App) -> T {
    let theme = cx.global::<AppTheme>();
    element
        .bg(theme.colors.surface.raised)
        .text_color(theme.colors.text.primary)
        .rounded(theme.style.radius.lg)
        .border(theme.style.border.width)
        .border_color(theme.colors.border.default)
        .shadow(theme.shadow(Elevation::Popover))
}

#[cfg(test)]
pub(crate) fn painted_quads(window: &gpui_kit::Window) -> Vec<gpui_kit::Quad> {
    fn collect(scene: &gpui_kit::Scene, quads: &mut Vec<gpui_kit::Quad>) {
        quads.extend_from_slice(&scene.quads);
        for frame in &scene.layers.frames {
            if let Some(child) = frame.content.scene() {
                collect(child, quads);
            }
        }
    }
    let mut quads = Vec::new();
    collect(window.painted_scene(), &mut quads);
    quads
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use super::{
        ActionState, IconButton, MultiStateButton, action_button, action_button_sized,
        check_menu_item, menu_item, selected_control,
    };
    use app::test_support::TestAppHarness;
    use gpui_kit::component::{
        Root, Sizable as _, Size, WindowExt as _, h_flex, menu::PopupMenu, v_flex,
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
        Role, Styled as _, TestAppContext, Window, div, point, px,
    };
    use rust_i18n::t;
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{ThemePreference, ThemeRegistry};

    use crate::design::icons::{Concept, concept};
    use crate::home::new_project::show_new_project_dialog;
    use crate::state::AppState;
    use crate::workspace::confirm_workspace_action;

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    struct ButtonSizes;

    impl Render for ButtonSizes {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .items_start()
                .gap_2()
                .child(action_button("action-default", true, cx).label("Default"))
                .child(selected_control(
                    action_button("action-selected", true, cx).label("Selected"),
                    true,
                    cx,
                ))
                .child(action_button_sized("action-small", true, Size::Small, cx).label("Small"))
                .child(
                    action_button("action-icon-default", true, cx)
                        .icon(concept(Concept::Add))
                        .accessibility_label("Add"),
                )
                .child(
                    action_button_sized("action-icon-small", true, Size::Small, cx)
                        .icon(concept(Concept::Add))
                        .accessibility_label("Add small"),
                )
                .child(IconButton::new(
                    "icon-default",
                    concept(Concept::Copy),
                    "Default",
                ))
                .child(
                    IconButton::new("icon-small", concept(Concept::Copy), "Small")
                        .with_size(Size::Small),
                )
                .child(
                    MultiStateButton::new("multi-default", ActionState::Idle)
                        .label(ActionState::Idle, "Idle"),
                )
                .child(
                    MultiStateButton::new("multi-small", ActionState::Idle)
                        .with_size(Size::Small)
                        .label(ActionState::Idle, "Idle"),
                )
        }
    }

    #[gpui_kit::test]
    fn button_projection_uses_size_metrics_heights(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| ButtonSizes);
        window.update(|window, cx| {
            window.render_frame(cx);
            for (id, height) in [
                ("action-default", px(32.)),
                ("action-selected", px(32.)),
                ("action-small", px(28.)),
                ("icon-default", px(32.)),
                ("icon-small", px(28.)),
                ("multi-default", px(32.)),
                ("multi-small", px(28.)),
            ] {
                assert_eq!(window.find(id).bounds().size.height, height, "{id}");
            }
        });
    }

    #[gpui_kit::test]
    fn icon_only_action_button_is_square(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let (_, window) = cx.add_window_view(|_, _| ButtonSizes);
        window.update(|window, cx| {
            window.render_frame(cx);
            for (id, size) in [
                ("action-icon-default", px(32.)),
                ("action-icon-small", px(28.)),
            ] {
                let bounds = window.find(id).bounds();
                assert_eq!(bounds.size.width, size, "{id}");
                assert_eq!(bounds.size.height, size, "{id}");
            }
        });
    }

    struct Buttons(Rc<Cell<usize>>);

    impl Render for Buttons {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex().size_full().child(
                h_flex().h(px(32.)).children(
                    [
                        ("enabled", true, false),
                        ("disabled", false, false),
                        ("loading", true, true),
                    ]
                    .into_iter()
                    .map(|(label, enabled, loading)| {
                        let clicks = self.0.clone();
                        action_button(label, enabled, cx)
                            .loading(loading)
                            .label(label)
                            .w(px(100.))
                            .h(px(32.))
                            .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                    }),
                ),
            )
        }
    }

    #[gpui_kit::test]
    fn button_pointer_and_activation_follow_availability(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| Buttons(clicks.clone()));

        for (x, expected) in [(50., "Arrow"), (150., "Arrow"), (250., "Arrow")] {
            let position = point(px(x), px(16.));
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_mouse_move(position, cx);
                window.draw(cx).clear(cx);
            });
            app.update(|cx| {
                assert_eq!(cx.debug_state()["windows"][0]["cursor_style"], expected);
            });
            window.simulate_click(position, Modifiers::default());
        }
        assert_eq!(clicks.get(), 1);
    }

    struct Menu(Entity<PopupMenu>);

    impl Render for Menu {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .cursor_default()
                .child(v_flex().w(px(200.)).child(self.0.clone()))
        }
    }

    #[gpui_kit::test]
    fn menu_row_insets_use_the_same_cursor_as_the_label(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|window, cx| {
            let clicks = clicks.clone();
            Menu(PopupMenu::build(window, cx, |menu, _, cx| {
                menu.item(menu_item("Open", true, cx).on_click(move |_, _, _| {
                    clicks.set(clicks.get() + 1);
                }))
                .item(menu_item("Unavailable", false, cx))
            }))
        });

        for (x, y, expected) in [
            (1., 14., "Arrow"),
            (5., 14., "Arrow"),
            (100., 14., "Arrow"),
            (195., 14., "Arrow"),
            (100., 40., "Arrow"),
        ] {
            let position = point(px(x), px(y));
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_mouse_move(position, cx);
                window.draw(cx).clear(cx);
            });
            app.update(|cx| {
                let debug_state = cx.debug_state();
                let cursor = debug_state["windows"][0]["cursor_style"]
                    .as_str()
                    .unwrap_or("Arrow");
                assert_eq!(cursor, expected, "{x}, {y}");
            });
        }
        window.simulate_click(point(px(5.), px(14.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }

    #[gpui_kit::test]
    fn check_menu_rows_point_across_the_check_column(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|window, cx| {
            let clicks = clicks.clone();
            Menu(PopupMenu::build(window, cx, |menu, _, cx| {
                menu.item(check_menu_item("Newest", true, None, cx)).item(
                    check_menu_item("Oldest", false, None, cx).on_click(move |_, _, _| {
                        clicks.set(clicks.get() + 1);
                    }),
                )
            }))
        });

        for (x, y, expected) in [
            (1., 14., "Arrow"),
            (5., 14., "Arrow"),
            (14., 14., "Arrow"),
            (14., 40., "Arrow"),
            (100., 40., "Arrow"),
        ] {
            let position = point(px(x), px(y));
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_mouse_move(position, cx);
                window.draw(cx).clear(cx);
            });
            app.update(|cx| {
                let debug_state = cx.debug_state();
                let cursor = debug_state["windows"][0]["cursor_style"]
                    .as_str()
                    .unwrap_or("Arrow");
                assert_eq!(cursor, expected, "{x}, {y}");
            });
        }
        window.simulate_click(point(px(14.), px(40.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }

    struct DialogHost;

    impl Render for DialogHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn accessible_dialogs(window: &Window) -> Vec<(Role, Option<String>)> {
        let mut dialogs: Vec<_> = gpui_kit::base::test_support::snapshots(window)
            .into_iter()
            .filter_map(|node| {
                let role = node.role()?;
                matches!(role, Role::Dialog | Role::AlertDialog)
                    .then(|| (role, node.label().map(str::to_owned)))
            })
            .collect();
        dialogs.sort_by_key(|(role, _)| format!("{role:?}"));
        dialogs
    }

    #[gpui_kit::test]
    fn styled_dialogs_are_named_by_their_localized_titles(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            install_theme(cx);
            cx.set_reduce_motion(true);
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| DialogHost);
            Root::new(view, window, cx)
        });

        window.update(|window, cx| {
            let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
            show_new_project_dialog(None, app_state, window, cx);
            window.open_alert_dialog(cx, |alert, window, cx| {
                confirm_workspace_action(
                    alert,
                    t!("file_tree.delete.title", name = "notes.md")
                        .into_owned()
                        .into(),
                    t!("file_tree.delete.confirm").into_owned().into(),
                    true,
                    window,
                    cx,
                )
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let alert_titles = [
            t!("file_tree.delete.title", name = "notes.md", locale = "en").into_owned(),
            t!(
                "file_tree.delete.title",
                name = "notes.md",
                locale = "zh-CN"
            )
            .into_owned(),
        ];
        let dialog_titles = [
            t!("projects.new.title", locale = "en").into_owned(),
            t!("projects.new.title", locale = "zh-CN").into_owned(),
        ];
        let dialogs = window.update(|window, _| accessible_dialogs(window));
        let alert_label = dialogs
            .iter()
            .find(|(role, _)| *role == Role::AlertDialog)
            .and_then(|(_, label)| label.clone());
        let dialog_label = dialogs
            .iter()
            .find(|(role, _)| *role == Role::Dialog)
            .and_then(|(_, label)| label.clone());
        let alert_named = alert_label
            .as_ref()
            .is_some_and(|label| alert_titles.contains(label));
        let dialog_named = dialog_label
            .as_ref()
            .is_some_and(|label| dialog_titles.contains(label));

        assert!(
            alert_named,
            "{alert_label:?} is not a localized delete confirmation title"
        );
        assert!(
            dialog_named,
            "{dialog_label:?} is not a localized new project title"
        );
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
