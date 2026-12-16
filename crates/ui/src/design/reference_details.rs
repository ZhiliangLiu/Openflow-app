use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Display, Element, ElementId, EventEmitter, FocusHandle,
    GlobalElementId, InspectorElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    LayoutId, ParentElement, Pixels, Point, Position, Render, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Style, Styled as _, TestSupportExt as _, Window, deferred,
    div, point, px, relative, size,
};
use project_model::{
    CompletionQuery, Diagnostic, ResolvedTarget, SelectorValue, SemanticSnapshot, SymbolCategory,
    SymbolId, SymbolScope, Target, TargetAddress, complete_in_scope, resolve_in_scope,
    selector_text,
};
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, TypographyRole};

use super::icons::{Concept, concept};
use super::mention_picker::{category_name, diagnostic_message, selector_label_text};
use super::overlay_panel::claim_right_details;
use super::scroll_region::{contain_vertical_scroll, persistent_scroll_handle};
use super::{
    Field, InlineAlert, StatusTone, Surface, SurfaceVariant, action_button, action_button_sized,
    selected_control, typography,
};

pub type ReferenceDismissHandler = dyn Fn(&mut Window, &mut App);

type ReferenceJumpAction = dyn Fn(&mut Window, &mut App);
type ReferenceEditAction = dyn Fn(ReferenceEditField, &ReferenceEditChoice, &mut Window, &mut App);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReferenceEditField {
    Variant,
    Media,
    Selector,
}

impl ReferenceEditField {
    const ALL: [Self; 3] = [Self::Variant, Self::Media, Self::Selector];

    pub fn label(self) -> String {
        match self {
            Self::Variant => t!("doc.reference.edit.variant").into_owned(),
            Self::Media => t!("doc.reference.edit.media").into_owned(),
            Self::Selector => t!("doc.reference.edit.selector").into_owned(),
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Variant => "variant",
            Self::Media => "media",
            Self::Selector => "selector",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceEditChoice {
    label: String,
    value: String,
    source: String,
    selected: bool,
    accessibility_label: String,
}

impl ReferenceEditChoice {
    pub fn new(
        label: impl Into<String>,
        value: impl Into<String>,
        source: impl Into<String>,
        selected: bool,
    ) -> Self {
        let label = label.into();
        Self {
            accessibility_label: label.clone(),
            label,
            value: value.into(),
            source: source.into(),
            selected,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn selected(&self) -> bool {
        self.selected
    }

    pub fn accessibility_label(&self) -> &str {
        &self.accessibility_label
    }

    pub fn with_accessibility_label(mut self, label: impl Into<String>) -> Self {
        self.accessibility_label = label.into();
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceEditOptions {
    variant: Vec<ReferenceEditChoice>,
    media: Vec<ReferenceEditChoice>,
    selector: Vec<ReferenceEditChoice>,
}

impl ReferenceEditOptions {
    pub fn from_snapshot(snapshot: &SemanticSnapshot, source: &str) -> Self {
        Self::from_snapshot_in_scope(snapshot, &SymbolScope::Global, source)
    }

    pub fn from_snapshot_in_scope(
        snapshot: &SemanticSnapshot,
        scope: &SymbolScope,
        source: &str,
    ) -> Self {
        let Ok(target) = Target::parse(source) else {
            return Self::default();
        };
        if resolve_in_scope(snapshot, scope, &target).is_err() {
            return Self::default();
        }
        let entity = entity_draft(snapshot, scope, &target);
        let mut options = Self::default();
        if let Some(draft) = entity.as_ref() {
            options.variant = variant_choices(snapshot, scope, draft);
            options.media = media_choices(snapshot, scope, draft);
        }
        options.selector = selector_choices(snapshot, scope, &target, entity.as_ref());
        options
    }

    pub fn choices(&self, field: ReferenceEditField) -> &[ReferenceEditChoice] {
        match field {
            ReferenceEditField::Variant => &self.variant,
            ReferenceEditField::Media => &self.media,
            ReferenceEditField::Selector => &self.selector,
        }
    }

    pub fn with_choices(
        mut self,
        field: ReferenceEditField,
        choices: Vec<ReferenceEditChoice>,
    ) -> Self {
        match field {
            ReferenceEditField::Variant => self.variant = choices,
            ReferenceEditField::Media => self.media = choices,
            ReferenceEditField::Selector => self.selector = choices,
        }
        self
    }

    pub fn fields(&self) -> Vec<ReferenceEditField> {
        ReferenceEditField::ALL
            .into_iter()
            .filter(|field| self.choices(*field).len() >= 2)
            .collect()
    }

    pub fn has_fields(&self) -> bool {
        !self.fields().is_empty()
    }

    pub fn selected_index(&self, field: ReferenceEditField) -> Option<usize> {
        self.choices(field)
            .iter()
            .position(ReferenceEditChoice::selected)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceEditCursor {
    active: Option<ReferenceEditField>,
    variant: usize,
    media: usize,
    selector: usize,
}

impl ReferenceEditCursor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active(&self) -> Option<ReferenceEditField> {
        self.active
    }

    pub fn with_active(mut self, active: Option<ReferenceEditField>) -> Self {
        self.active = active;
        self
    }

    pub fn highlighted(&self, field: ReferenceEditField) -> usize {
        match field {
            ReferenceEditField::Variant => self.variant,
            ReferenceEditField::Media => self.media,
            ReferenceEditField::Selector => self.selector,
        }
    }

    pub fn with_highlighted(mut self, field: ReferenceEditField, index: usize) -> Self {
        *self.highlight_mut(field) = index;
        self
    }

    fn highlight_mut(&mut self, field: ReferenceEditField) -> &mut usize {
        match field {
            ReferenceEditField::Variant => &mut self.variant,
            ReferenceEditField::Media => &mut self.media,
            ReferenceEditField::Selector => &mut self.selector,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditPillState {
    committed: bool,
    highlighted: bool,
}

impl EditPillState {
    fn for_choice(
        choice: &ReferenceEditChoice,
        active: bool,
        index: usize,
        highlighted: usize,
    ) -> Self {
        Self {
            committed: choice.selected(),
            highlighted: active && index == highlighted,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ReferenceAnchor {
    placement: ReferenceAnchorPlacement,
}

#[derive(Clone, Debug, PartialEq)]
enum ReferenceAnchorPlacement {
    Point(Point<Pixels>),
    Tracked(rich_text::ReferenceBounds),
}

impl ReferenceAnchor {
    pub fn at(point: Point<Pixels>) -> Self {
        Self {
            placement: ReferenceAnchorPlacement::Point(point),
        }
    }

    pub fn tracking(bounds: rich_text::ReferenceBounds) -> Self {
        Self {
            placement: ReferenceAnchorPlacement::Tracked(bounds),
        }
    }

    pub(crate) fn tracking_with_fallback(
        bounds: rich_text::ReferenceBounds,
        fallback: Option<Bounds<Pixels>>,
    ) -> Self {
        match (bounds.get(), fallback) {
            (None, Some(fallback)) => Self::tracking(rich_text::ReferenceBounds::fixed(fallback)),
            _ => Self::tracking(bounds),
        }
    }

    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        match &self.placement {
            ReferenceAnchorPlacement::Point(point) => {
                Some(Bounds::new(*point, size(px(0.), px(0.))))
            }
            ReferenceAnchorPlacement::Tracked(bounds) => bounds.get(),
        }
    }

    fn follows_painted_bounds(&self) -> bool {
        match &self.placement {
            ReferenceAnchorPlacement::Point(_) => false,
            ReferenceAnchorPlacement::Tracked(_) => true,
        }
    }

    fn tracked(&self) -> Option<&rich_text::ReferenceBounds> {
        match &self.placement {
            ReferenceAnchorPlacement::Point(_) => None,
            ReferenceAnchorPlacement::Tracked(bounds) => Some(bounds),
        }
    }
}

impl From<Point<Pixels>> for ReferenceAnchor {
    fn from(point: Point<Pixels>) -> Self {
        Self::at(point)
    }
}

impl From<rich_text::ReferenceBounds> for ReferenceAnchor {
    fn from(bounds: rich_text::ReferenceBounds) -> Self {
        Self::tracking(bounds)
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ReferenceDetailsState {
    source: String,
    anchor: ReferenceAnchor,
    cursor: ReferenceEditCursor,
    reverse_link_range: Option<Range<usize>>,
}

impl ReferenceDetailsState {
    pub fn new(source: impl Into<String>, anchor: ReferenceAnchor) -> Self {
        Self {
            source: source.into(),
            anchor,
            cursor: ReferenceEditCursor::default(),
            reverse_link_range: None,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn anchor(&self) -> &ReferenceAnchor {
        &self.anchor
    }

    pub fn active_field(&self) -> Option<ReferenceEditField> {
        self.cursor.active()
    }

    pub fn cursor(&self) -> ReferenceEditCursor {
        self.cursor
    }

    fn with_cursor(mut self, cursor: ReferenceEditCursor) -> Self {
        self.cursor = cursor;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReferenceDetailsContent {
    name: String,
    address: String,
    category: Option<String>,
    diagnostic: Option<String>,
    detail: Option<String>,
}

impl ReferenceDetailsContent {
    pub fn new(name: impl Into<String>, address: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            address: address.into(),
            category: None,
            diagnostic: None,
            detail: None,
        }
    }

    pub fn from_resolution(
        source: &str,
        resolution: Option<Result<&ResolvedTarget, &Diagnostic>>,
    ) -> Self {
        match resolution {
            Some(Ok(resolved)) => {
                let mut name = resolved.display_path().to_owned();
                if let Some(selector) = resolved.selector_label() {
                    let label = selector_label_text(selector);
                    if !label.is_empty() {
                        name.push_str(" · ");
                        name.push_str(&label);
                    }
                }
                Self::new(name, source).category(category_name(resolved.category()))
            }
            Some(Err(diagnostic)) => {
                let name = source
                    .strip_prefix("@{")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .unwrap_or(source);
                let mut content = Self::new(name, source)
                    .diagnostic(diagnostic_message(diagnostic.code().as_str()));
                if let Some(detail) = diagnostic.expected() {
                    content.detail = Some(detail.to_owned());
                }
                content
            }
            None => Self::new(source, source)
                .diagnostic(t!("doc.reference.details.unavailable").into_owned()),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    pub fn diagnostic(mut self, message: impl Into<String>) -> Self {
        self.diagnostic = Some(message.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn is_jumpable(&self) -> bool {
        self.diagnostic.is_none()
    }
}

#[derive(IntoElement)]
pub struct ReferenceDetailsPanel {
    id: ElementId,
    content: ReferenceDetailsContent,
    on_jump: Option<Rc<ReferenceJumpAction>>,
    on_reverse_link: Option<Rc<ReferenceJumpAction>>,
    edit: Option<(ReferenceEditOptions, ReferenceEditCursor)>,
    on_edit: Option<Rc<ReferenceEditAction>>,
}

impl ReferenceDetailsPanel {
    pub fn new(id: impl Into<ElementId>, content: &ReferenceDetailsContent) -> Self {
        Self {
            id: id.into(),
            content: content.clone(),
            on_jump: None,
            on_reverse_link: None,
            edit: None,
            on_edit: None,
        }
    }

    pub fn on_jump(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_jump = Some(Rc::new(handler));
        self
    }

    pub fn on_reverse_link(
        mut self,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_reverse_link = Some(Rc::new(handler));
        self
    }

    pub fn editing(mut self, options: ReferenceEditOptions, cursor: ReferenceEditCursor) -> Self {
        self.edit = Some((options, cursor));
        self
    }

    pub fn on_edit(
        mut self,
        handler: impl Fn(ReferenceEditField, &ReferenceEditChoice, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_edit = Some(Rc::new(handler));
        self
    }

    fn edit_fields(
        id: &ElementId,
        options: &ReferenceEditOptions,
        cursor: ReferenceEditCursor,
        on_edit: Option<Rc<ReferenceEditAction>>,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        let theme = cx.global::<AppTheme>().clone();
        let fields = ReferenceEditField::ALL
            .into_iter()
            .filter_map(|field| {
                let choices = options.choices(field);
                if choices.len() < 2 {
                    return None;
                }
                let active = cursor.active() == Some(field);
                let highlighted = cursor.highlighted(field);
                let buttons = choices
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        let state = EditPillState::for_choice(choice, active, index, highlighted);
                        let button = action_button_sized(
                            ElementId::Name(
                                format!("{id}-choice-{}-{}", field.slug(), choice.value()).into(),
                            ),
                            true,
                            Size::Small,
                            cx,
                        )
                        .tab_stop(false)
                        .max_w(relative(1.))
                        .label(SharedString::from(choice.label().to_owned()))
                        .accessibility_label(choice.accessibility_label())
                        .when(state.committed, |button| {
                            button
                                .icon(Icon::new(concept(Concept::Copied)))
                                .border_color(theme.colors.accent.default)
                        })
                        .when(state.highlighted, |button| {
                            button.shadow(theme.focus_ring(
                                FocusRingPlacement::Outset,
                                theme.colors.surface.raised,
                            ))
                        });
                        let button = match on_edit.clone() {
                            Some(handler) => {
                                let choice = choice.clone();
                                button.on_click(move |_, window, cx| {
                                    (handler.as_ref())(field, &choice, window, cx)
                                })
                            }
                            None => button,
                        };
                        selected_control(button, state.committed, cx).into_any_element()
                    })
                    .collect::<Vec<_>>();
                Some(
                    Field::new(field.label())
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap(theme.style.space.control_gap)
                                .children(buttons),
                        )
                        .into_any_element(),
                )
            })
            .collect::<Vec<_>>();
        if fields.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .gap(theme.style.space.section_gap)
                .children(fields)
                .child(
                    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("doc.reference.edit.hint").into_owned()),
                )
                .into_any_element(),
        )
    }
}

impl RenderOnce for ReferenceDetailsPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let alert = self.content.diagnostic.as_ref().map(|message| {
            InlineAlert::new(
                "reference-details-diagnostic",
                SharedString::from(message.clone()),
            )
            .tone(StatusTone::Danger)
            .when_some(self.content.detail.clone(), |alert, detail| {
                alert.detail(SharedString::from(detail))
            })
            .into_any_element()
        });
        let button = self
            .content
            .is_jumpable()
            .then_some(self.on_jump.clone())
            .flatten()
            .map(|handler| {
                action_button("reference-details-jump", true, cx)
                    .label(t!("doc.reference.jump"))
                    .child(Kbd::label(jump_shortcut()))
                    .on_click(move |_, window, cx| (handler.as_ref())(window, cx))
                    .into_any_element()
            });
        let fix_button = self.on_reverse_link.clone().map(|handler| {
            action_button("reference-details-link-from-shot", true, cx)
                .label(t!("doc.reference.fix.link_from_shot"))
                .on_click(move |_, window, cx| (handler.as_ref())(window, cx))
                .into_any_element()
        });
        let category = self.content.category.as_ref().map(|category| {
            Tag::new()
                .outline()
                .with_size(Size::Small)
                .child(SharedString::from(category.clone()))
                .into_any_element()
        });
        let editing = self.edit.as_ref().and_then(|(options, cursor)| {
            Self::edit_fields(&self.id, options, *cursor, self.on_edit.clone(), cx)
        });
        let padding = theme.style.space.panel_padding;
        let control_gap = theme.style.space.control_gap;
        let field_group_gap = theme.style.layout.field_group_gap;
        let divider = theme.style.border.divider_width;
        let hairline = theme.border_hairline();
        let panel_id = self.id.clone();
        let section_id = {
            let panel_id = panel_id.clone();
            move |name: &str| ElementId::Name(format!("{panel_id}-{name}").into())
        };
        let scroll = persistent_scroll_handle((panel_id.clone(), "scroll-handle"), window, cx);
        Surface::new()
            .variant(SurfaceVariant::Floating)
            .padding(Pixels::ZERO)
            .w(theme.style.layout.popover_width)
            .child(
                v_flex()
                    .id(panel_id)
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .max_h(window.viewport_size().height * 0.7)
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_scroll({
                        let scroll = scroll.clone();
                        move |event, window, cx| {
                            contain_vertical_scroll(&scroll, event, window, cx)
                        }
                    })
                    .child(
                        v_flex()
                            .id(section_id("header"))
                            .test_support()
                            .min_w_0()
                            .p(padding)
                            .child(
                                h_flex()
                                    .id(section_id("header-content"))
                                    .test_support()
                                    .items_center()
                                    .gap(control_gap)
                                    .child(
                                        typography(div(), TypographyRole::Caption, size, cx)
                                            .text_color(muted)
                                            .child(t!("doc.reference.details.title").into_owned()),
                                    )
                                    .children(category),
                            ),
                    )
                    .child(
                        v_flex()
                            .id(section_id("body"))
                            .test_support()
                            .min_w_0()
                            .gap(field_group_gap)
                            .p(padding)
                            .border_t(divider)
                            .border_color(hairline)
                            .child(
                                v_flex()
                                    .id(section_id("body-identity"))
                                    .test_support()
                                    .min_w_0()
                                    .gap(control_gap)
                                    .child(
                                        typography(
                                            div().min_w_0().truncate(),
                                            TypographyRole::Control,
                                            size,
                                            cx,
                                        )
                                        .child(SharedString::from(self.content.name.clone())),
                                    )
                                    .child(
                                        typography(
                                            div().min_w_0(),
                                            TypographyRole::Metadata,
                                            size,
                                            cx,
                                        )
                                        .text_color(muted)
                                        .child(SharedString::from(self.content.address.clone())),
                                    ),
                            )
                            .when_some(alert, |body, alert| body.child(alert))
                            .when_some(editing, |body, editing| body.child(editing)),
                    )
                    .child(
                        h_flex()
                            .id(section_id("footer"))
                            .test_support()
                            .items_center()
                            .justify_between()
                            .gap(control_gap)
                            .p(padding)
                            .border_t(divider)
                            .border_color(hairline)
                            .child(
                                h_flex()
                                    .id(section_id("footer-hint"))
                                    .test_support()
                                    .items_center()
                                    .gap(control_gap)
                                    .child(Kbd::label("Esc"))
                                    .child(
                                        typography(div(), TypographyRole::Caption, size, cx)
                                            .text_color(muted)
                                            .child(
                                                t!("doc.reference.details.dismiss").into_owned(),
                                            ),
                                    ),
                            )
                            .children(fix_button)
                            .children(button),
                    ),
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReferenceDetailsEvent {
    Jump { source: String },
    Edit { source: String, replacement: String },
    ReverseLink { source: String, range: Range<usize> },
    Dismissed { source: String, restore_focus: bool },
    AnchorLost { source: String },
}

pub struct ReferenceDetails {
    app_state: gpui_kit::Entity<crate::state::AppState>,
    scope: SymbolScope,
    state: Option<ReferenceDetailsState>,
    focus_handle: FocusHandle,
}

impl ReferenceDetails {
    pub fn new(
        app_state: gpui_kit::Entity<crate::state::AppState>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            app_state,
            scope: SymbolScope::Global,
            state: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn set_scope(&mut self, scope: SymbolScope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            cx.notify();
        }
    }

    pub fn open(
        &mut self,
        source: impl Into<String>,
        anchor: impl Into<ReferenceAnchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = source.into();
        let anchor = anchor.into();
        let cursor = self
            .options_for(&source, cx)
            .map(|options| initial_cursor(&options))
            .unwrap_or_default();
        let details = cx.weak_entity();
        claim_right_details(
            cx.entity_id(),
            move |_, cx| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.dismiss(false, cx));
                }
            },
            window,
            cx,
        );
        self.state = Some(ReferenceDetailsState::new(source, anchor).with_cursor(cursor));
        self.focus_handle.focus(window, cx);
        self.watch_anchor(cx);
        cx.notify();
    }

    pub fn offer_reverse_link(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if let Some(state) = self.state.as_mut() {
            state.reverse_link_range = Some(range);
            cx.notify();
        }
    }

    pub fn retarget(
        &mut self,
        source: impl Into<String>,
        anchor: Option<ReferenceAnchor>,
        cx: &mut Context<Self>,
    ) {
        let Some((source, cursor)) = self.state.as_mut().map(|state| {
            state.source = source.into();
            if let Some(anchor) = anchor {
                state.anchor = anchor;
            }
            (state.source.clone(), state.cursor)
        }) else {
            return;
        };
        if let Some(options) = self.options_for(&source, cx) {
            let cursor = reconciled_cursor(cursor, &options);
            if let Some(state) = self.state.as_mut() {
                state.cursor = cursor;
            }
        }
        self.watch_anchor(cx);
        cx.notify();
    }

    fn watch_anchor(&self, cx: &mut Context<Self>) {
        let Some(tracked) = self
            .state
            .as_ref()
            .and_then(|state| state.anchor.tracked().cloned())
        else {
            return;
        };
        let details = cx.entity().downgrade();
        tracked.on_change(move |cx| {
            if let Some(details) = details.upgrade() {
                cx.notify(details.entity_id());
            }
        });
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.state.take().is_some() {
            cx.notify();
        }
    }

    pub fn state(&self) -> Option<&ReferenceDetailsState> {
        self.state.as_ref()
    }

    pub fn content(&self, cx: &App) -> Option<ReferenceDetailsContent> {
        let state = self.state.as_ref()?;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let resolution = snapshot.as_ref().map(|snapshot| {
            snapshot.resolve_reference_in_scope(&self.scope, &state.source)
        });
        Some(ReferenceDetailsContent::from_resolution(
            &state.source,
            resolution.as_ref().map(|result| result.as_ref()),
        ))
    }

    pub fn edit_options(&self, cx: &App) -> Option<ReferenceEditOptions> {
        let state = self.state.as_ref()?;
        self.options_for(&state.source, cx)
    }

    fn options_for(&self, source: &str, cx: &App) -> Option<ReferenceEditOptions> {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned()?;
        Some(ReferenceEditOptions::from_snapshot_in_scope(
            snapshot.core(),
            &self.scope,
            source,
        ))
    }

    fn dismiss(&mut self, restore_focus: bool, cx: &mut Context<Self>) {
        let Some(state) = self.state.take() else {
            return;
        };
        cx.emit(ReferenceDetailsEvent::Dismissed {
            source: state.source,
            restore_focus,
        });
        cx.notify();
    }

    fn anchor_lost(&mut self, expected: &rich_text::ReferenceBounds, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        if state.anchor.tracked() != Some(expected)
            || !expected.is_measured()
            || expected.get().is_some()
        {
            return;
        }
        let source = state.source.clone();
        self.state = None;
        cx.emit(ReferenceDetailsEvent::AnchorLost { source });
        cx.notify();
    }

    fn jump(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let resolution = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.resolve_reference_in_scope(&self.scope, state.source()));
        if resolution.as_ref().is_some_and(|result| result.is_ok()) {
            let source = state.source.clone();
            self.state = None;
            cx.emit(ReferenceDetailsEvent::Jump { source });
        }
        cx.notify();
    }

    fn reverse_link(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let source = state.source.clone();
        cx.emit(ReferenceDetailsEvent::ReverseLink { source, range });
        cx.notify();
    }

    fn apply_choice(
        &mut self,
        field: ReferenceEditField,
        choice: ReferenceEditChoice,
        cx: &mut Context<Self>,
    ) {
        let Some((source, replacement)) = self.state.as_ref().and_then(|state| {
            (state.source != choice.source())
                .then(|| (state.source.clone(), choice.source().to_owned()))
        }) else {
            return;
        };
        if let Some(state) = self.state.as_mut() {
            state.cursor = state.cursor.with_active(Some(field));
        }
        cx.emit(ReferenceDetailsEvent::Edit {
            source,
            replacement,
        });
    }

    fn activate_field(
        &mut self,
        options: &ReferenceEditOptions,
        shift: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let fields = options.fields();
        if fields.is_empty() {
            return false;
        }
        let next = match self.state.as_ref().and_then(|state| state.active_field()) {
            Some(active) => {
                let index = fields
                    .iter()
                    .position(|field| *field == active)
                    .unwrap_or(0);
                let offset = if shift {
                    (index + fields.len() - 1) % fields.len()
                } else {
                    (index + 1) % fields.len()
                };
                fields.get(offset).copied()
            }
            None if shift => fields.last().copied(),
            None => fields.first().copied(),
        };
        if let (Some(state), Some(field)) = (self.state.as_mut(), next) {
            state.cursor = state.cursor.with_active(Some(field));
        }
        cx.notify();
        true
    }

    fn move_highlight(
        &mut self,
        options: &ReferenceEditOptions,
        step: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(field) = self.state.as_ref().and_then(|state| state.active_field()) else {
            return self.activate_field(options, false, cx);
        };
        let choices = options.choices(field);
        if choices.len() < 2 {
            return false;
        }
        if let Some(state) = self.state.as_mut() {
            let current = state.cursor.highlighted(field).min(choices.len() - 1);
            let next = if step < 0 {
                (current + choices.len() - 1) % choices.len()
            } else {
                (current + 1) % choices.len()
            };
            state.cursor = state.cursor.with_highlighted(field, next);
        }
        cx.notify();
        true
    }

    fn apply_highlighted(&mut self, options: &ReferenceEditOptions, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let Some(field) = state.active_field() else {
            return;
        };
        let choices = options.choices(field);
        if choices.is_empty() {
            return;
        }
        let index = state.cursor.highlighted(field).min(choices.len() - 1);
        let Some(choice) = choices.get(index).cloned() else {
            return;
        };
        self.apply_choice(field, choice, cx);
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        if key == "escape" {
            self.dismiss(true, cx);
            return true;
        }
        if key == "enter" && event.keystroke.modifiers.secondary(cx) {
            self.jump(cx);
            return true;
        }
        if key == "tab" {
            return self
                .edit_options(cx)
                .is_some_and(|options| self.activate_field(&options, shift, cx));
        }
        let Some(options) = self.edit_options(cx) else {
            if key == "enter" {
                self.jump(cx);
                return true;
            }
            return false;
        };
        let active = self.state.as_ref().and_then(|state| state.active_field());
        match key {
            "enter" => {
                match active {
                    Some(_) if options.has_fields() => self.apply_highlighted(&options, cx),
                    Some(_) | None => self.jump(cx),
                }
                true
            }
            "space" if active.is_some() => {
                self.apply_highlighted(&options, cx);
                true
            }
            "left" | "up" => self.move_highlight(&options, -1, cx),
            "right" | "down" => self.move_highlight(&options, 1, cx),
            _ => false,
        }
    }
}

impl EventEmitter<ReferenceDetailsEvent> for ReferenceDetails {}

impl Render for ReferenceDetails {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((cursor, anchor, reverse_link_range)) = self
            .state
            .as_ref()
            .map(|state| {
                (
                    state.cursor(),
                    state.anchor().clone(),
                    state.reverse_link_range.clone(),
                )
            })
        else {
            return div().into_any_element();
        };
        let Some(content) = self.content(cx) else {
            return div().into_any_element();
        };
        let options = self.edit_options(cx);
        let focus_handle = self.focus_handle.clone();
        let gap = cx.global::<AppTheme>().style.space.control_gap;
        let on_missing = anchor.tracked().cloned().map(|tracked| {
            let details = cx.entity().downgrade();
            Rc::new(move |cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.anchor_lost(&tracked, cx));
                }
            }) as Rc<dyn Fn(&mut App)>
        });
        let jump_button = content.is_jumpable().then(|| {
            let details = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.jump(cx));
                }
            }) as Rc<ReferenceJumpAction>
        });
        let reverse_handler = reverse_link_range.map(|range| {
            let details = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.reverse_link(range.clone(), cx));
                }
            }) as Rc<ReferenceJumpAction>
        });
        let edit_handler = {
            let details = cx.entity().downgrade();
            Rc::new(
                move |field: ReferenceEditField,
                      choice: &ReferenceEditChoice,
                      _: &mut Window,
                      cx: &mut App| {
                    if let Some(details) = details.upgrade() {
                        let choice = choice.clone();
                        details.update(cx, |details, cx| details.apply_choice(field, choice, cx));
                    }
                },
            ) as Rc<ReferenceEditAction>
        };
        let dismiss_click = {
            let details = cx.entity().downgrade();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    details.update(cx, |details, cx| details.dismiss(false, cx));
                }
            }) as Rc<ReferenceDismissHandler>
        };
        let key_handler = {
            let details = cx.entity().downgrade();
            Rc::new(move |event: &KeyDownEvent, _: &mut Window, cx: &mut App| {
                if let Some(details) = details.upgrade() {
                    let handled = details.update(cx, |details, cx| details.handle_key(event, cx));
                    if handled {
                        cx.stop_propagation();
                    }
                }
            }) as Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>
        };
        let panel = match jump_button {
            Some(handler) => ReferenceDetailsPanel::new("reference-details-panel", &content)
                .on_jump(move |window, cx| (handler.as_ref())(window, cx)),
            None => ReferenceDetailsPanel::new("reference-details-panel", &content),
        };
        let panel = match reverse_handler {
            Some(handler) => panel.on_reverse_link(move |window, cx| (handler.as_ref())(window, cx)),
            None => panel,
        };
        let panel = match options {
            Some(options) => {
                panel
                    .editing(options, cursor)
                    .on_edit(move |field, choice, window, cx| {
                        (edit_handler.as_ref())(field, choice, window, cx)
                    })
            }
            None => panel,
        };
        deferred(
            AttachedOverlay::new(anchor, on_missing, px(8.), gap).child(
                div().id("reference-details-surface").test_support().child(
                    div()
                        .id("reference-details")
                        .role(Role::Dialog)
                        .aria_label(t!("doc.reference.details.title").into_owned())
                        .key_context("ReferenceDetails")
                        .track_focus(&focus_handle)
                        .occlude()
                        .on_mouse_down_out(move |_, window, cx| {
                            (dismiss_click.as_ref())(window, cx)
                        })
                        .on_key_down(move |event: &KeyDownEvent, window, cx| {
                            (key_handler.as_ref())(event, window, cx)
                        })
                        .child(panel),
                ),
            ),
        )
        .into_any_element()
    }
}

pub type MissingAnchorHandler = dyn Fn(&mut App);

pub struct AttachedOverlay {
    anchor: ReferenceAnchor,
    on_missing: Option<Rc<MissingAnchorHandler>>,
    margin: Pixels,
    gap: Pixels,
    children: Vec<AnyElement>,
}

impl AttachedOverlay {
    pub fn new(
        anchor: ReferenceAnchor,
        on_missing: Option<Rc<MissingAnchorHandler>>,
        margin: Pixels,
        gap: Pixels,
    ) -> Self {
        Self {
            anchor,
            on_missing,
            margin,
            gap,
            children: Vec::new(),
        }
    }
}

impl ParentElement for AttachedOverlay {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Element for AttachedOverlay {
    type RequestLayoutState = Vec<LayoutId>;
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_layout_ids = self
            .children
            .iter_mut()
            .map(|child| child.request_layout(window, cx))
            .collect::<Vec<_>>();
        let style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            ..Style::default()
        };
        let layout_id = window.request_layout(style, child_layout_ids.iter().copied(), cx);
        (layout_id, child_layout_ids)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child_layout_ids: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let Some(target) = self.anchor.bounds() else {
            if let Some(on_missing) = self.on_missing.clone() {
                window.defer(cx, move |_, cx| (on_missing)(cx));
            }
            return false;
        };
        let Some(children_bounds) = child_layout_ids
            .iter()
            .map(|layout_id| window.layout_bounds(*layout_id))
            .reduce(|combined, bounds| combined.union(&bounds))
        else {
            return false;
        };
        let viewport = window.viewport_size();
        let inset = window.client_inset().unwrap_or(px(0.));
        let margin = self.margin + inset;
        let size = children_bounds.size;
        let follows_chip = self.anchor.follows_painted_bounds();
        let mut origin = if follows_chip {
            point(target.left(), target.bottom() + self.gap)
        } else {
            target.origin
        };
        if follows_chip {
            let below_fits = origin.y + size.height <= viewport.height - margin;
            let above = target.top() - self.gap - size.height;
            if !below_fits && above >= margin {
                origin.y = above;
            }
        }
        let max_x = (viewport.width - margin - size.width).max(margin);
        let max_y = (viewport.height - margin - size.height).max(margin);
        origin.x = origin.x.clamp(margin, max_x);
        origin.y = origin.y.clamp(margin, max_y);
        let offset = origin - bounds.origin;
        let offset = point(offset.x.round(), offset.y.round());
        window.with_element_offset(offset, |window| {
            for child in &mut self.children {
                child.prepaint(window, cx);
            }
        });
        true
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        painted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !*painted {
            return;
        }
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}

fn jump_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘↵"
    } else {
        "Ctrl+↵"
    }
}

fn braced(value: &str) -> String {
    format!("@{{{value}}}")
}

fn join_address(
    root: &SymbolId,
    variant: &SymbolId,
    media: Option<&SymbolId>,
    selector: Option<SelectorValue>,
) -> String {
    let mut value = root.as_str().to_owned();
    if media.is_some() || selector.is_some() || !variant.is_base_variant() {
        value.push('/');
        value.push_str(variant.as_str());
    }
    if let Some(media) = media {
        value.push('/');
        value.push_str(media.as_str());
    }
    if let Some(selector) = selector {
        value.push('#');
        value.push_str(&selector_text(selector));
    }
    value
}

fn resolve_value(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    value: &str,
) -> Option<ResolvedTarget> {
    let target = Target::parse(value).ok()?;
    resolve_in_scope(snapshot, scope, &target).ok()
}

#[derive(Clone)]
struct EntityDraft {
    root: SymbolId,
    variant: SymbolId,
    media: Option<SymbolId>,
    selector: Option<SelectorValue>,
}

fn entity_draft(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    target: &Target,
) -> Option<EntityDraft> {
    let TargetAddress::Symbol { root, .. } = target.address() else {
        return None;
    };
    let root_row = snapshot.resolve_row_in_scope(scope, root.as_str())?;
    if root_row.category() != SymbolCategory::Entity {
        return None;
    }
    let variant = match target.members().first() {
        Some(variant) => variant.clone(),
        None => SymbolId::parse(SymbolId::DEFAULT_VARIANT).ok()?,
    };
    Some(EntityDraft {
        root: root.clone(),
        variant,
        media: target.members().get(1).cloned(),
        selector: target.selector(),
    })
}

fn resolved_entity(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    draft: &EntityDraft,
) -> Option<(String, ResolvedTarget)> {
    let value = join_address(
        &draft.root,
        &draft.variant,
        draft.media.as_ref(),
        draft.selector,
    );
    if let Some(resolved) = resolve_value(snapshot, scope, &value) {
        return Some((value, resolved));
    }
    let without_selector = join_address(&draft.root, &draft.variant, draft.media.as_ref(), None);
    if let Some(resolved) = resolve_value(snapshot, scope, &without_selector) {
        return Some((without_selector, resolved));
    }
    let without_media = join_address(&draft.root, &draft.variant, None, None);
    resolve_value(snapshot, scope, &without_media).map(|resolved| (without_media, resolved))
}

fn variant_choices(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    draft: &EntityDraft,
) -> Vec<ReferenceEditChoice> {
    let mut rows = snapshot
        .symbols()
        .filter(|row| {
            row.scope().is_global()
                && row.category() == SymbolCategory::Variant
                && row.root() == &draft.root
                && row.members().len() == 1
        })
        .collect::<Vec<_>>();
    rows.sort_by(|left, right| {
        let left_base = left
            .members()
            .first()
            .is_some_and(SymbolId::is_base_variant);
        let right_base = right
            .members()
            .first()
            .is_some_and(SymbolId::is_base_variant);
        right_base
            .cmp(&left_base)
            .then_with(|| left.display_name().cmp(right.display_name()))
    });
    rows.into_iter()
        .filter_map(|row| {
            let variant = row.members().first()?.clone();
            let mut candidate = draft.clone();
            candidate.variant = variant.clone();
            candidate.media = draft.media.clone().filter(|media| {
                snapshot
                    .resolve_row_in_scope(
                        scope,
                        &format!("{}/{}/{}", draft.root, variant, media),
                    )
                    .is_some_and(|row| row.category() == SymbolCategory::Media)
            });
            let (value, _) = resolved_entity(snapshot, scope, &candidate)?;
            let selected = draft.variant == variant;
            let label = row.display_name().to_owned();
            Some(
                ReferenceEditChoice::new(label.clone(), value.clone(), braced(&value), selected)
                    .with_accessibility_label(option_label(ReferenceEditField::Variant, &label)),
            )
        })
        .collect()
}

fn media_choices(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    draft: &EntityDraft,
) -> Vec<ReferenceEditChoice> {
    let mut rows = snapshot
        .symbols()
        .filter(|row| {
            row.scope().is_global()
                && row.category() == SymbolCategory::Media
                && row.root() == &draft.root
                && row.members().len() == 2
                && row.members().first() == Some(&draft.variant)
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return Vec::new();
    }
    rows.sort_by(|left, right| left.display_name().cmp(right.display_name()));
    let mut choices = Vec::with_capacity(rows.len() + 1);
    let mut without_media = draft.clone();
    without_media.media = None;
    if let Some((value, _)) = resolved_entity(snapshot, scope, &without_media) {
        let label = t!("doc.reference.edit.no_media").into_owned();
        choices.push(
            ReferenceEditChoice::new(
                label.clone(),
                value.clone(),
                braced(&value),
                draft.media.is_none(),
            )
            .with_accessibility_label(option_label(ReferenceEditField::Media, &label)),
        );
    }
    for row in rows {
        let Some(media) = row.members().get(1) else {
            continue;
        };
        let mut candidate = draft.clone();
        candidate.media = Some(media.clone());
        let Some((value, _)) = resolved_entity(snapshot, scope, &candidate) else {
            continue;
        };
        let selected = draft.media.as_ref() == Some(media);
        let label = row.display_name().to_owned();
        choices.push(
            ReferenceEditChoice::new(label.clone(), value.clone(), braced(&value), selected)
                .with_accessibility_label(option_label(ReferenceEditField::Media, &label)),
        );
    }
    choices
}

fn selector_choices(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    target: &Target,
    entity: Option<&EntityDraft>,
) -> Vec<ReferenceEditChoice> {
    let base_value = match entity {
        Some(draft) => join_address(&draft.root, &draft.variant, draft.media.as_ref(), None),
        None => target.address_text(),
    };
    if resolve_value(snapshot, scope, &base_value).is_none() {
        return Vec::new();
    }
    let mut choices = Vec::new();
    let selected_selector = target.selector();
    let none_label = t!("doc.reference.edit.no_selector").into_owned();
    choices.push(
        ReferenceEditChoice::new(
            none_label.clone(),
            base_value.clone(),
            braced(&base_value),
            selected_selector.is_none(),
        )
        .with_accessibility_label(option_label(ReferenceEditField::Selector, &none_label)),
    );
    let query = format!("@{{{base_value}#");
    let completions = complete_in_scope(
        snapshot,
        scope,
        CompletionQuery::new(&query, query.len(), 64),
    );
    for completion in completions {
        let Ok(candidate) = Target::parse(completion.canonical_address()) else {
            continue;
        };
        let Some(selector) = candidate.selector() else {
            continue;
        };
        if selector == SelectorValue::Unknown {
            continue;
        }
        let value = format!("{base_value}#{}", selector_text(selector));
        let Some(candidate_resolved) = resolve_value(snapshot, scope, &value) else {
            continue;
        };
        let Some(label) = candidate_resolved
            .selector_label()
            .map(selector_label_text)
            .filter(|label| !label.is_empty() && label != &none_label)
        else {
            continue;
        };
        if choices.iter().any(|choice| choice.value() == value) {
            continue;
        }
        let selected = selected_selector == Some(selector);
        choices.push(
            ReferenceEditChoice::new(label.clone(), value.clone(), braced(&value), selected)
                .with_accessibility_label(option_label(ReferenceEditField::Selector, &label)),
        );
    }
    if let Some(current) = selected_selector
        && !choices.iter().any(ReferenceEditChoice::selected)
    {
        let value = format!("{base_value}#{}", selector_text(current));
        if let Some(candidate_resolved) = resolve_value(snapshot, scope, &value)
            && let Some(label) = candidate_resolved
                .selector_label()
                .map(selector_label_text)
                .filter(|label| !label.is_empty())
        {
            choices.push(
                ReferenceEditChoice::new(label.clone(), value.clone(), braced(&value), true)
                    .with_accessibility_label(option_label(ReferenceEditField::Selector, &label)),
            );
        }
    }
    choices
}

fn option_label(field: ReferenceEditField, label: &str) -> String {
    t!(
        "doc.reference.edit.option",
        field = field.label(),
        label = label
    )
    .into_owned()
}

fn initial_cursor(options: &ReferenceEditOptions) -> ReferenceEditCursor {
    let mut cursor = ReferenceEditCursor::default();
    for field in ReferenceEditField::ALL {
        if let Some(index) = options.selected_index(field) {
            cursor = cursor.with_highlighted(field, index);
        }
    }
    cursor
}

fn reconciled_cursor(
    cursor: ReferenceEditCursor,
    options: &ReferenceEditOptions,
) -> ReferenceEditCursor {
    let fields = options.fields();
    let active = cursor
        .active()
        .filter(|field| fields.contains(field))
        .or_else(|| fields.first().copied());
    let mut cursor = cursor.with_active(active);
    for field in ReferenceEditField::ALL {
        let choices = options.choices(field);
        let index = options.selected_index(field).unwrap_or_else(|| {
            cursor
                .highlighted(field)
                .min(choices.len().saturating_sub(1))
        });
        cursor = cursor.with_highlighted(field, index);
    }
    cursor
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::base::test_support::texts;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyElement, Bounds, Context, IntoElement, ParentElement as _, Render, TestAppContext,
        Window, div, point, px, size,
    };
    use rich_text::ReferenceBounds;

    use super::{
        AttachedOverlay, EditPillState, ReferenceAnchor, ReferenceDetailsContent,
        ReferenceDetailsPanel, ReferenceEditChoice, ReferenceEditCursor, ReferenceEditField,
        ReferenceEditOptions,
    };
    use theme::{AppTheme, ThemePreference, ThemeRegistry};

    struct PanelHost {
        content: ReferenceDetailsContent,
        jumped: Rc<Cell<usize>>,
    }

    impl Render for PanelHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let jumped = self.jumped.clone();
            ReferenceDetailsPanel::new("reference-details-test", &self.content)
                .on_jump(move |_, _| jumped.set(jumped.get() + 1))
        }
    }

    struct EditingPanelHost {
        content: ReferenceDetailsContent,
        options: ReferenceEditOptions,
        cursor: ReferenceEditCursor,
    }

    impl Render for EditingPanelHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            ReferenceDetailsPanel::new("reference-details-test", &self.content)
                .editing(self.options.clone(), self.cursor)
        }
    }

    fn install_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    #[gpui_kit::test]
    fn a_broken_reference_shows_the_diagnostic_and_no_jump_action(cx: &mut TestAppContext) {
        install_theme(cx);
        let jumped = Rc::new(Cell::new(0));
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}")
                .diagnostic("The referenced object was not found"),
            jumped: jumped.clone(),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("reference-details-diagnostic").is_some());
            assert!(window.try_find("reference-details-jump").is_none());
        });
    }

    #[gpui_kit::test]
    fn a_valid_reference_offers_the_localized_jump_action_with_enter(cx: &mut TestAppContext) {
        install_theme(cx);
        let jumped = Rc::new(Cell::new(0));
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("林霄 · 老年", "@{linxiao/elder}"),
            jumped: jumped.clone(),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("reference-details-jump").is_some());
            assert!(texts(window).iter().any(|text| text.text().contains('↵')));
            window.click("reference-details-jump", cx);
        });
        assert_eq!(jumped.get(), 1);
    }

    #[test]
    fn committed_and_keyboard_highlight_are_separate_pill_states() {
        let committed = ReferenceEditChoice::new("Base", "base", "@{linxiao/elder}", true);
        let pending = ReferenceEditChoice::new("Elder", "elder", "@{linxiao/elder/elder}", false);
        assert_eq!(
            EditPillState::for_choice(&committed, true, 0, 1),
            EditPillState {
                committed: true,
                highlighted: false,
            }
        );
        assert_eq!(
            EditPillState::for_choice(&pending, true, 1, 1),
            EditPillState {
                committed: false,
                highlighted: true,
            }
        );
        assert_eq!(
            EditPillState::for_choice(&committed, true, 0, 0),
            EditPillState {
                committed: true,
                highlighted: true,
            }
        );
        assert_eq!(
            EditPillState::for_choice(&pending, false, 1, 1),
            EditPillState {
                committed: false,
                highlighted: false,
            }
        );
    }

    #[gpui_kit::test]
    fn the_panel_pads_each_section_once_at_the_full_panel_width(cx: &mut TestAppContext) {
        install_theme(cx);
        let theme = cx.update(|cx| cx.global::<AppTheme>().clone());
        let padding = theme.style.space.panel_padding;
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}"),
            jumped: Rc::new(Cell::new(0)),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let panel = window.find("reference-details-test");
            let header = window.find("reference-details-test-header");
            let header_content = window.find("reference-details-test-header-content");
            let body = window.find("reference-details-test-body");
            let identity = window.find("reference-details-test-body-identity");
            assert_eq!(header.bounds().origin.x, panel.bounds().origin.x);
            assert_eq!(header.bounds().size.width, panel.bounds().size.width);
            assert_eq!(body.bounds().origin.x, panel.bounds().origin.x);
            assert_eq!(
                header_content.bounds().origin.x - panel.bounds().origin.x,
                padding
            );
            assert_eq!(
                header_content.bounds().origin.y - header.bounds().origin.y,
                padding
            );
            assert_eq!(
                identity.bounds().origin.x - panel.bounds().origin.x,
                padding
            );
        });
    }

    #[gpui_kit::test]
    fn the_panel_uses_the_popover_width_token(cx: &mut TestAppContext) {
        install_theme(cx);
        let theme = cx.update(|cx| cx.global::<AppTheme>().clone());
        let expected = theme.style.layout.popover_width - theme.style.border.width * 2.;
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}"),
            jumped: Rc::new(Cell::new(0)),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let panel = window.find("reference-details-test");
            assert_eq!(panel.bounds().size.width, expected);
        });
    }

    #[gpui_kit::test]
    fn section_dividers_offset_the_body_by_the_divider_token(cx: &mut TestAppContext) {
        install_theme(cx);
        let theme = cx.update(|cx| cx.global::<AppTheme>().clone());
        let padding = theme.style.space.panel_padding;
        let divider = theme.style.border.divider_width;
        let (_host, window) = cx.add_window_view(|_, _| PanelHost {
            content: ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}"),
            jumped: Rc::new(Cell::new(0)),
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            let header = window.find("reference-details-test-header");
            let body = window.find("reference-details-test-body");
            let identity = window.find("reference-details-test-body-identity");
            let footer = window.find("reference-details-test-footer");
            assert_eq!(header.bounds().bottom(), body.bounds().origin.y);
            assert_eq!(body.bounds().bottom(), footer.bounds().origin.y);
            assert_eq!(
                identity.bounds().origin.y - body.bounds().origin.y,
                padding + divider
            );
        });
    }

    #[gpui_kit::test]
    fn the_edit_panel_renders_committed_and_highlighted_choices(cx: &mut TestAppContext) {
        install_theme(cx);
        let options = ReferenceEditOptions::default().with_choices(
            ReferenceEditField::Variant,
            vec![
                ReferenceEditChoice::new("Base", "base", "@{linxiao/elder}", true),
                ReferenceEditChoice::new("Elder", "elder", "@{linxiao/elder/elder}", false),
            ],
        );
        let cursor = ReferenceEditCursor::new()
            .with_active(Some(ReferenceEditField::Variant))
            .with_highlighted(ReferenceEditField::Variant, 1);
        let (_host, window) = cx.add_window_view(|_, _| EditingPanelHost {
            content: ReferenceDetailsContent::new("linxiao/elder", "@{linxiao/elder}"),
            options,
            cursor,
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(
                window
                    .try_find("reference-details-test-choice-variant-base")
                    .is_some()
            );
            assert!(
                window
                    .try_find("reference-details-test-choice-variant-elder")
                    .is_some()
            );
        });
    }

    #[test]
    fn attached_overlay_is_publicly_constructible() {
        let overlay = AttachedOverlay::new(
            ReferenceAnchor::at(point(px(12.), px(24.))),
            None,
            px(8.),
            px(4.),
        )
        .child(div());
        let _: AnyElement = overlay.into_any_element();
    }

    #[test]
    fn tracked_anchor_falls_back_to_input_bounds_until_caret_bounds_are_measured() {
        let fallback = Bounds::new(point(px(24.), px(48.)), size(px(320.), px(96.)));
        let unmeasured =
            ReferenceAnchor::tracking_with_fallback(ReferenceBounds::default(), Some(fallback));
        assert_eq!(unmeasured.bounds(), Some(fallback));
        let caret = Bounds::new(point(px(40.), px(60.)), size(px(2.), px(18.)));
        let measured = ReferenceAnchor::tracking_with_fallback(
            ReferenceBounds::fixed(caret),
            Some(fallback),
        );
        assert_eq!(measured.bounds(), Some(caret));
        assert_eq!(
            ReferenceAnchor::tracking_with_fallback(ReferenceBounds::default(), None).bounds(),
            None
        );
    }
}
