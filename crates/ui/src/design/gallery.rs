use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use app::{AppHandle, AssetType};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription, Window, div,
    point, px, size,
};
use rust_i18n::t;
use theme::{AppTheme, MediaBackdrop, ResolvedMode, StyleTheme, TypographyRole};

use crate::bench_fixtures::{SNAPSHOT_MEDIA_HEIGHT, SNAPSHOT_MEDIA_WIDTH, generated_png};
use crate::format;
use crate::layout::WindowClass;
use crate::state::AppState;

use super::icons::{Concept, concept};
use super::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use super::media::frame::{
    MediaBadge, MediaFit, MediaFrame, MediaItem, MediaMetadata, MediaSource, MediaState,
};
use super::{
    ActionState, ArtTone, BrandBackdrop, Celebration, CelebrationGate, ChoiceCard, ColorSwatch,
    ComposerFrame, CountBadge, CoverArt, Disclosure, DropZone, EmptyState, EmptyStateVariant,
    FeatureRow, Field, FieldRow, FilterBar, FloatingToolbar, FormActions, FormSection,
    GenerativeArt, HeroHeader, HeroHeaderVariant, HoldToConfirmButton, IconButton,
    IconButtonVariant, InlineAlert, MultiStateButton, PanelHeader, Row, ScrollRegion, SearchField,
    SectionHeader, SegmentedControl, SegmentedItem, SelectionBar, SelectTrigger,
    SelectTriggerVariant, SettingRow, SimpleTable, StageProgress, StatusBadge, StatusBadgeVariant,
    StatusDot, StatusTone, Surface, SurfaceVariant, TableColumn, TableRow, TaskCenterButton,
    TaskCenterPopover, ThemePreview, action_button, typography,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GalleryPage {
    One,
    Two,
}

impl GalleryPage {
    pub fn height(self, style: StyleTheme) -> u32 {
        let tactile = matches!(style, StyleTheme::Tactile);
        match self {
            GalleryPage::One if tactile => 1460,
            GalleryPage::One => 1200,
            GalleryPage::Two if tactile => 3210,
            GalleryPage::Two => 2910,
        }
    }
}

const CELEBRATION_ID: &str = "design-gallery-celebration";
const MEDIA_READY_WIDTH: u32 = SNAPSHOT_MEDIA_WIDTH;
const MEDIA_READY_HEIGHT: u32 = SNAPSHOT_MEDIA_HEIGHT;
const ART_TILE: f32 = 44.;
const ART_TILES: usize = 20;
const ART_ROW_COLUMNS: [usize; 6] = [20, 10, 5, 4, 2, 1];
const MEDIA_TILE_WIDTH: f32 = 184.;
const MEDIA_TILE_HEIGHT: f32 = 96.;

pub struct GalleryView {
    page: GalleryPage,
    search: Entity<InputState>,
    search_focused: Entity<InputState>,
    cache: Entity<ThumbnailCache>,
    ready_request: ThumbnailRequest,
    content_bottom: Rc<Cell<Option<Pixels>>>,
    _cache_observation: Subscription,
}

impl GalleryView {
    pub fn new(
        handle: AppHandle,
        page: GalleryPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("assets.search.placeholder").into_owned())
        });
        let search_focused = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("assets.search.placeholder").into_owned())
        });
        let cache = cx.new(|cx| ThumbnailCache::new(handle, 16 << 20, cx));
        let ready_item = MediaItem::new(
            "gallery-media-ready",
            "frame.png",
            AssetType::Image,
            MediaSource::Encoded(generated_png(7, MEDIA_READY_WIDTH, MEDIA_READY_HEIGHT)),
        )
        .metadata(MediaMetadata::default().dimensions(MEDIA_READY_WIDTH, MEDIA_READY_HEIGHT));
        let ready_request = ThumbnailRequest::new(
            ready_item,
            size(px(MEDIA_READY_WIDTH as f32), px(MEDIA_READY_HEIGHT as f32)),
            1.,
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        cache.update(cx, |cache, cx| {
            cache.replace_interest(vec![ready_request.clone()], Vec::new(), window, cx);
        });
        let cache_observation = cx.observe(&cache, |_, _, cx| cx.notify());
        let focus = search_focused.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        Self {
            page,
            search,
            search_focused,
            cache,
            ready_request,
            content_bottom: Rc::new(Cell::new(None)),
            _cache_observation: cache_observation,
        }
    }

    pub fn content_bottom(&self) -> Option<Pixels> {
        self.content_bottom.get()
    }

    pub fn set_page(&mut self, page: GalleryPage, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            cx.notify();
        }
    }

    pub fn seed_celebration(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let offset = cx.global::<AppTheme>().style.motion.fast / 2;
        let start = now.checked_sub(offset).unwrap_or(now);
        let mut gate = CelebrationGate::new();
        gate.try_start(ElementId::Name(CELEBRATION_ID.into()), start);
        cx.set_global(gate);
        cx.notify();
    }
}

impl Render for GalleryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let style_name = match theme.style_theme {
            StyleTheme::Precision => "Precision",
            StyleTheme::Tactile => "Tactile",
            _ => "Custom",
        };
        let ready = self.cache.read(cx).presentation(&self.ready_request);
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(theme.style.space.control_gap)
            .px(theme.style.space.panel_padding)
            .py(theme.style.space.control_gap)
            .bg(theme.colors.surface.panel)
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.default)
            .child(
                typography(div(), TypographyRole::PageTitle, size, cx)
                    .child(SharedString::from("Design gallery")),
            )
            .child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(SharedString::from(format!(
                        "{style_name} / {}",
                        mode_label(&theme)
                    ))),
            );
        let sections: Vec<AnyElement> = match self.page {
            GalleryPage::One => vec![
                action_section(cx, &theme).into_any_element(),
                icon_section(cx, &theme).into_any_element(),
                input_section(cx, &theme, &self.search, &self.search_focused).into_any_element(),
                status_section(cx, &theme).into_any_element(),
                form_section(cx, &theme).into_any_element(),
            ],
            GalleryPage::Two => vec![
                progression_section(cx, &theme).into_any_element(),
                surface_section(cx, &theme).into_any_element(),
                collection_section(cx, &theme, window).into_any_element(),
                layout_section(cx, &theme, window, &self.search).into_any_element(),
                panel_header_section(cx, &theme).into_any_element(),
                empty_section(cx, &theme).into_any_element(),
                expressiveness_section(cx, &theme).into_any_element(),
                generative_section(cx, &theme, window).into_any_element(),
                media_section(cx, &theme, ready).into_any_element(),
            ],
        };
        v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.colors.surface.canvas)
            .text_color(theme.colors.text.primary)
            .child(header)
            .child(
                ScrollRegion::new("design-gallery-scroll").child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .max_w(theme.style.layout.browse_max_width)
                        .mx_auto()
                        .gap(theme.style.space.section_gap)
                        .p(theme.style.space.panel_padding)
                        .on_children_prepainted({
                            let content_bottom = self.content_bottom.clone();
                            move |bounds, _, _| {
                                content_bottom
                                    .set(bounds.iter().map(|bounds| bounds.bottom()).max());
                            }
                        })
                        .children(sections),
                ),
            )
    }
}

fn mode_label(theme: &AppTheme) -> &'static str {
    match theme.mode {
        ResolvedMode::Light => "Light",
        ResolvedMode::Dark => "Dark",
    }
}

fn section(
    title: &'static str,
    body: impl IntoElement,
    theme: &AppTheme,
    _cx: &App,
) -> impl IntoElement {
    Surface::new()
        .variant(SurfaceVariant::Card)
        .w_full()
        .child(SectionHeader::new(title))
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_start()
                .gap(theme.style.space.control_gap)
                .child(body),
        )
}

fn caption(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let theme = cx.global::<AppTheme>();
    let text: SharedString = text.into();
    typography(div(), TypographyRole::Caption, theme.style.default_size, cx)
        .text_color(theme.colors.text.muted)
        .child(text)
}

fn disabled_sample(control: impl IntoElement, reason: &'static str, cx: &App) -> impl IntoElement {
    v_flex()
        .gap(cx.global::<AppTheme>().style.space.control_gap)
        .child(control)
        .child(caption(reason, cx))
}

fn action_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let primary = action_button("gallery-primary", true, cx)
        .primary()
        .label(t!("doc.action.save").into_owned());
    let secondary = action_button("gallery-secondary", true, cx).label("Secondary");
    let link = action_button("gallery-link", true, cx).link().label("Open");
    let outline =
        action_button("gallery-outline", true, cx).label(t!("shell.action.cancel").into_owned());
    let ghost = action_button("gallery-ghost", true, cx)
        .ghost()
        .label(t!("shell.action.close").into_owned());
    let danger = action_button("gallery-danger", true, cx)
        .danger()
        .label(t!("shell.action.retry").into_owned());
    let disabled = action_button("gallery-disabled", false, cx)
        .primary()
        .label(t!("doc.action.save").into_owned());
    let loading = action_button("gallery-loading", true, cx)
        .loading(true)
        .label(t!("shell.action.running").into_owned());
    let sizes = h_flex()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(
            action_button("gallery-size-sm", true, cx)
                .small()
                .label("SM"),
        )
        .child(action_button("gallery-size-md", true, cx).label("MD"))
        .child(
            action_button("gallery-size-lg", true, cx)
                .large()
                .label("LG"),
        );
    let multi = h_flex()
        .items_center()
        .gap(theme.style.space.control_gap)
        .child(
            MultiStateButton::new("gallery-multi-idle", ActionState::Idle)
                .label(ActionState::Idle, t!("shell.action.start").into_owned()),
        )
        .child(
            MultiStateButton::new(
                "gallery-multi-running",
                ActionState::Running {
                    progress: Some(0.4),
                },
            )
            .label(
                ActionState::Running {
                    progress: Some(0.4),
                },
                t!("shell.action.running").into_owned(),
            ),
        )
        .child(
            MultiStateButton::new("gallery-multi-done", ActionState::Done)
                .label(ActionState::Done, t!("shell.action.completed").into_owned()),
        )
        .child(
            MultiStateButton::new("gallery-multi-failed", ActionState::Failed)
                .label(ActionState::Failed, t!("shell.action.failed").into_owned()),
        )
        .child(HoldToConfirmButton::new(
            "gallery-hold",
            t!("shell.action.retry").into_owned(),
        ));
    section(
        "Actions",
        v_flex()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(primary)
                    .child(secondary)
                    .child(outline)
                    .child(ghost)
                    .child(danger)
                    .child(link)
                    .child(disabled_sample(
                        disabled,
                        "Disabled: no project is open",
                        cx,
                    ))
                    .child(loading),
            )
            .child(sizes)
            .child(multi),
        theme,
        cx,
    )
}

fn icon_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let icon = concept_icon(cx, super::icons::Concept::Search);
    let outline = IconButton::new(
        "gallery-icon-outline",
        concept_icon(cx, super::icons::Concept::Add),
        t!("doc.action.save").into_owned(),
    )
    .variant(IconButtonVariant::Outline);
    let ghost = IconButton::new(
        "gallery-icon-ghost",
        concept_icon(cx, super::icons::Concept::Close),
        t!("shell.action.close").into_owned(),
    );
    let selected = IconButton::new(
        "gallery-icon-selected",
        concept_icon(cx, super::icons::Concept::Search),
        t!("assets.search.placeholder").into_owned(),
    )
    .selected(true);
    let disabled = IconButton::new(
        "gallery-icon-disabled",
        concept_icon(cx, super::icons::Concept::Delete),
        t!("shell.action.close").into_owned(),
    )
    .disabled(true);
    section(
        "Icon buttons and badges",
        v_flex()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(icon)
                    .child(outline)
                    .child(ghost)
                    .child(selected)
                    .child(disabled_sample(
                        disabled,
                        "Disabled: built-in assets cannot be deleted",
                        cx,
                    ))
                    .child(
                        IconButton::new(
                            "gallery-icon-small",
                            concept_icon(cx, super::icons::Concept::Search),
                            t!("assets.search.placeholder").into_owned(),
                        )
                        .with_size(Size::Small),
                    )
                    .child(
                        IconButton::new(
                            "gallery-icon-large",
                            concept_icon(cx, super::icons::Concept::Search),
                            t!("assets.search.placeholder").into_owned(),
                        )
                        .with_size(Size::Large),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(CountBadge::new(1))
                    .child(CountBadge::new(9))
                    .child(CountBadge::new(120))
                    .child(CountBadge::new(3).attention(true))
                    .child(
                        TaskCenterButton::new("gallery-task-button")
                            .count(2)
                            .attention(true),
                    )
                    .child(
                        TaskCenterButton::new("gallery-task-button-open")
                            .count(4)
                            .selected(true),
                    ),
            ),
        theme,
        cx,
    )
}

fn input_section(
    cx: &mut App,
    theme: &AppTheme,
    search: &Entity<InputState>,
    search_focused: &Entity<InputState>,
) -> impl IntoElement {
    let search_field = SearchField::new(search);
    let focused = SearchField::new(search_focused).clearable(true);
    let disabled = SearchField::new(search).disabled(true);
    let small_search = SearchField::new(search).with_size(Size::Small);
    let large_search = SearchField::new(search).with_size(Size::Large);
    let mut segmented = SegmentedControl::new("gallery-segmented", "canvas");
    segmented = segmented
        .item(SegmentedItem::text("canvas", "Canvas"))
        .item(SegmentedItem::text("document", "Document"))
        .item(SegmentedItem::text("agent", "Agent"));
    let mut selected_second = SegmentedControl::new("gallery-segmented-selected", "document");
    selected_second = selected_second
        .item(SegmentedItem::text("canvas", "Canvas"))
        .item(SegmentedItem::text("document", "Document"))
        .item(SegmentedItem::text("agent", "Agent"));
    let mut compact = SegmentedControl::new("gallery-segmented-compact", "canvas");
    compact = compact
        .item(SegmentedItem::text("canvas", "Canvas"))
        .item(SegmentedItem::text("document", "Document"));
    let mut segmented_disabled = SegmentedControl::new("gallery-segmented-disabled", "canvas");
    segmented_disabled = segmented_disabled
        .item(SegmentedItem::text("canvas", "Canvas"))
        .item(SegmentedItem::text("document", "Document"))
        .disabled(true);
    let mut small = SegmentedControl::new("gallery-segmented-small", "canvas");
    small = small
        .with_size(Size::Small)
        .item(SegmentedItem::text("canvas", "Canvas"))
        .item(SegmentedItem::text("document", "Document"));
    let model_name = "qwen3.8-flash-next";
    let model_label = SharedString::from(
        t!("agent.model.trigger", model = model_name).into_owned(),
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
        t!("agent.permission.trigger_label", name = permission_label.as_str()).into_owned(),
    );
    let usage_percent = format::percentage(9);
    let usage_used = format::tokens(18_000);
    let usage_limit = format::tokens(200_000);
    let usage_label = SharedString::from(
        t!(
            "agent.context.label",
            percent = usage_percent.as_str(),
            used = usage_used.as_str(),
            limit = usage_limit.as_str()
        )
        .into_owned(),
    );
    let composer_usage = Button::new("gallery-composer-usage")
        .ghost()
        .compact()
        .with_size(Size::Small)
        .accessibility_label(usage_label.clone())
        .tooltip(usage_label.clone())
        .child(
            ProgressCircle::new("gallery-composer-context")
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
    let composer_gap = theme.style.space.field_detail_gap;
    let composer_toolbar = v_flex()
        .w_full()
        .min_w_0()
        .gap(composer_gap)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(composer_gap)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            SelectTrigger::new("gallery-composer-model")
                                .variant(SelectTriggerVariant::Ghost)
                                .with_size(Size::Small)
                                .w_full()
                                .min_w_0()
                                .icon(Icon::new(super::icons::concept(
                                    super::icons::Concept::Model,
                                )))
                                .label(model_name)
                                .tooltip(model_label.clone())
                                .accessibility_label(model_label)
                                .selected(true)
                                .dropdown_menu(move |menu, _, _| {
                                    menu.item(PopupMenuItem::new(model_name))
                                }),
                        ),
                )
                .child(
                    SelectTrigger::new("gallery-composer-reasoning")
                        .variant(SelectTriggerVariant::Ghost)
                        .with_size(Size::Small)
                        .icon(Icon::new(super::icons::concept(
                            super::icons::Concept::Thinking,
                        )))
                        .label(reasoning_label)
                        .tooltip(reasoning_full.clone())
                        .accessibility_label(reasoning_full)
                        .selected(true)
                        .dropdown_menu(|menu, _, _| {
                            menu.item(PopupMenuItem::new(
                                t!("agent.reasoning.high").into_owned(),
                            ))
                        }),
                )
                .child(
                    SelectTrigger::new("gallery-composer-permission")
                        .variant(SelectTriggerVariant::Ghost)
                        .with_size(Size::Small)
                        .icon(Icon::new(super::icons::concept(
                            super::icons::Concept::PermissionAuto,
                        )))
                        .tooltip(permission_tooltip)
                        .accessibility_label(permission_accessibility)
                        .dropdown_menu(move |menu, _, _| {
                            menu.item(PopupMenuItem::new(permission_label.clone()))
                        }),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(composer_gap)
                .child(composer_usage)
                .child(div().flex_1())
                .child(
                    action_button("gallery-composer-send", true, cx)
                        .primary()
                        .small()
                        .label(t!("agent.composer.send").into_owned()),
                ),
        );
    let composer_frame = ComposerFrame::new("gallery-composer-frame")
        .focused(true)
        .tray(
            h_flex()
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
                ),
        )
        .child(
            div()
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
                ),
        )
        .toolbar(composer_toolbar);
    section(
        "Inputs and choices",
        v_flex()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(div().w(px(220.)).child(search_field))
                    .child(div().w(px(220.)).child(focused))
                    .child(disabled_sample(
                        div().w(px(220.)).child(disabled),
                        "Disabled: no active workspace",
                        cx,
                    ))
                    .child(div().w(px(220.)).child(small_search))
                    .child(div().w(px(220.)).child(large_search)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(segmented)
                    .child(selected_second)
                    .child(compact)
                    .child(small)
                    .child(disabled_sample(
                        segmented_disabled,
                        "Disabled: the view is locked",
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(
                        ChoiceCard::new("gallery-choice-a", "Precision")
                            .preview(ThemePreview::new(theme).style(StyleTheme::Precision))
                            .selected(theme.style_theme == StyleTheme::Precision),
                    )
                    .child(
                        ChoiceCard::new("gallery-choice-b", "Tactile")
                            .preview(ThemePreview::new(theme).style(StyleTheme::Tactile))
                            .selected(theme.style_theme == StyleTheme::Tactile),
                    )
                    .child(disabled_sample(
                        ChoiceCard::new("gallery-choice-disabled", "Disabled").disabled(true),
                        "Disabled: the theme is managed by the workspace",
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(div().w(px(360.)).child(composer_frame)),
            ),
        theme,
        cx,
    )
}

fn status_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let tones = [
        StatusTone::Neutral,
        StatusTone::Info,
        StatusTone::Success,
        StatusTone::Warning,
        StatusTone::Danger,
        StatusTone::Running,
    ];
    let badges = h_flex()
        .flex_wrap()
        .items_center()
        .gap(theme.style.space.control_gap)
        .children(tones.iter().map(|tone| {
            StatusBadge::new(*tone, SharedString::from(format!("{tone:?}")))
                .id(SharedString::from(format!("gallery-status-dot-{tone:?}")))
        }))
        .children(tones.iter().map(|tone| {
            StatusBadge::new(*tone, SharedString::from(format!("{tone:?}")))
                .id(SharedString::from(format!("gallery-status-soft-{tone:?}")))
                .variant(StatusBadgeVariant::Soft)
        }));
    let dots = h_flex()
        .flex_wrap()
        .items_center()
        .gap(theme.style.space.section_gap)
        .children(tones.iter().map(|tone| {
            h_flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .child(StatusDot::new(*tone))
                .child(caption(format!("{tone:?}"), cx))
        }));
    section(
        "Status",
        v_flex()
            .gap(theme.style.space.control_gap)
            .child(badges)
            .child(dots)
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .child(
                        InlineAlert::new("gallery-alert-info", "Information message")
                            .tone(StatusTone::Info),
                    )
                    .child(
                        InlineAlert::new("gallery-alert-success", "Saved successfully")
                            .tone(StatusTone::Success),
                    )
                    .child(
                        InlineAlert::new("gallery-alert-warning", "Review before continuing")
                            .tone(StatusTone::Warning)
                            .title("Warning"),
                    )
                    .child(
                        InlineAlert::new("gallery-alert-danger", "The request failed")
                            .tone(StatusTone::Danger)
                            .title("Error")
                            .detail("Check the provider settings and retry."),
                    ),
            ),
        theme,
        cx,
    )
}

fn form_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let field = Field::new("Project name")
        .required()
        .description("Shown on the home screen.")
        .child(
            div()
                .w_full()
                .h(theme
                    .style
                    .size_metrics(theme.style.default_size)
                    .input_height)
                .rounded(theme.style.radius.md)
                .border(theme.style.border.width)
                .border_color(theme.colors.border.default)
                .bg(theme.colors.surface.sunken)
                .child(
                    typography(div(), TypographyRole::Body, theme.style.default_size, cx)
                        .p(theme.style.space.control_gap)
                        .child("Night Courier"),
                ),
        );
    let invalid = Field::new("API key")
        .required()
        .error(Some(SharedString::from("The key is required.")))
        .child(
            div()
                .w_full()
                .h(theme
                    .style
                    .size_metrics(theme.style.default_size)
                    .input_height)
                .rounded(theme.style.radius.md)
                .border(theme.style.border.width)
                .border_color(theme.colors.status.danger)
                .bg(theme.colors.surface.sunken),
        );
    section(
        "Forms",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(FieldRow::new().child(field).child(invalid))
            .child(
                FormSection::new("gallery-form-section")
                    .title("Connection")
                    .description("Used by every request in this project.")
                    .child(
                        SettingRow::new("Reasoning")
                            .description("Inherited from the provider when unset.")
                            .control(
                                action_button("gallery-setting-control", true, cx).label("Inherit"),
                            ),
                    ),
            )
            .child(
                FormActions::new()
                    .secondary(
                        action_button("gallery-form-cancel", true, cx)
                            .label(t!("shell.action.cancel").into_owned()),
                    )
                    .primary(
                        action_button("gallery-form-save", true, cx)
                            .primary()
                            .label(t!("doc.action.save").into_owned()),
                    ),
            ),
        theme,
        cx,
    )
}

fn progression_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let stages = vec![
        SharedString::from(t!("tasks.state.queued").into_owned()),
        SharedString::from(t!("tasks.state.running").into_owned()),
        SharedString::from(t!("tasks.state.succeeded").into_owned()),
    ];
    let failed_stages = vec![
        SharedString::from("Prepare"),
        SharedString::from("Generate"),
        SharedString::from("Save"),
    ];
    section(
        "Disclosure and progress",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                Disclosure::new("gallery-disclosure-collapsed")
                    .summary("Collapsed group")
                    .child("Hidden body"),
            )
            .child(
                Disclosure::new("gallery-disclosure-expanded")
                    .expanded(true)
                    .summary("Expanded group")
                    .child("Visible body"),
            )
            .child(
                StageProgress::new("gallery-stage-running")
                    .stages(stages.clone())
                    .current(1, Some(0.45)),
            )
            .child(
                StageProgress::new("gallery-stage-failed")
                    .stages(failed_stages)
                    .current(2, Some(0.8))
                    .failed(Some(1)),
            ),
        theme,
        cx,
    )
}

fn surface_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let variants = [
        ("gallery-surface-card", SurfaceVariant::Card),
        ("gallery-surface-inset", SurfaceVariant::Inset),
        ("gallery-surface-raised", SurfaceVariant::Raised),
        ("gallery-surface-floating", SurfaceVariant::Floating),
        ("gallery-surface-overlay", SurfaceVariant::Overlay),
    ];
    section(
        "Surfaces",
        h_flex()
            .flex_wrap()
            .items_start()
            .gap(theme.style.space.control_gap)
            .children(variants.into_iter().map(|(_id, variant)| {
                Surface::new()
                    .variant(variant)
                    .w(px(150.))
                    .h(px(72.))
                    .child(caption(format!("{variant:?}"), cx))
            }))
            .child(
                Surface::new()
                    .interactive("gallery-surface-selected")
                    .w(px(150.))
                    .h(px(72.))
                    .selected(true)
                    .child(caption("Selected", cx)),
            )
            .child(disabled_sample(
                Surface::new()
                    .interactive("gallery-surface-disabled")
                    .w(px(150.))
                    .h(px(72.))
                    .disabled(true)
                    .child(caption("Disabled", cx)),
                "Disabled: no compatible file types",
                cx,
            ))
            .child(
                DropZone::new("gallery-drop")
                    .label("Drop files")
                    .accepts(vec![AssetType::Image, AssetType::Video])
                    .child(
                        Surface::new()
                            .variant(SurfaceVariant::Inset)
                            .w(px(150.))
                            .h(px(72.))
                            .child(caption("Drop zone", cx)),
                    ),
            ),
        theme,
        cx,
    )
}

fn collection_section(cx: &App, theme: &AppTheme, window: &Window) -> impl IntoElement {
    let compact = WindowClass::from_width(window.viewport_size().width) == WindowClass::Compact;
    let item_count = if compact { 3 } else { 4 };
    let feature_height = if compact {
        px(120.)
    } else {
        px(240.) + theme.style.space.control_gap
    };
    let items = (0..item_count)
        .map(|index| {
            Surface::new()
                .variant(SurfaceVariant::Card)
                .w_full()
                .h(px(120.))
                .child(caption(format!("Item {}", index + 1), cx))
        })
        .collect::<Vec<_>>();
    let mut table = SimpleTable::new("gallery-table")
        .flush(true)
        .column(TableColumn::new("name", "Name").width(super::ColumnWidth::Flex(1.)))
        .column(TableColumn::new("status", "Status").width(super::ColumnWidth::Fixed(px(120.))));
    for (index, tone) in [StatusTone::Success, StatusTone::Running, StatusTone::Danger]
        .into_iter()
        .enumerate()
    {
        table = table.row(
            TableRow::new(format!("gallery-table-row-{index}"))
                .cell(format!("Item {}", index + 1))
                .cell(StatusBadge::new(
                    tone,
                    SharedString::from(format!("{tone:?}")),
                )),
        );
    }
    section(
        "Collections",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Row::new("gallery-row-plain")
                            .label("Plain row")
                            .trailing(caption("metadata", cx)),
                    )
                    .child(
                        Row::new("gallery-row-leading")
                            .leading(concept_icon(cx, super::icons::Concept::Folder))
                            .label("Leading icon")
                            .trailing_actions(concept_icon(cx, super::icons::Concept::More)),
                    )
                    .child(
                        Row::new("gallery-row-selected")
                            .label("Selected row")
                            .selected(true),
                    ),
            )
            .child(table)
            .child(
                FeatureRow::new("gallery-feature")
                    .feature(
                        Surface::new()
                            .variant(SurfaceVariant::Raised)
                            .w_full()
                            .h(feature_height)
                            .child(caption("Feature", cx)),
                    )
                    .items(items),
            ),
        theme,
        cx,
    )
}

fn layout_section(
    cx: &mut App,
    theme: &AppTheme,
    window: &mut Window,
    search: &Entity<InputState>,
) -> impl IntoElement {
    let filters = FilterBar::new("gallery-filter")
        .search(SearchField::new(search).placeholder(
            t!("assets.search.placeholder").into_owned(),
            window,
            cx,
        ))
        .filters(
            SegmentedControl::new("gallery-filter-choice", "all")
                .item(SegmentedItem::text("all", "All"))
                .item(SegmentedItem::text("current", "Current")),
        )
        .sort(
            action_button("gallery-filter-sort", true, cx)
                .ghost()
                .label("Sort"),
        );
    section(
        "Layout",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                SectionHeader::new("Section title")
                    .description("Section description")
                    .trailing(caption("Trailing", cx)),
            )
            .child(
                FloatingToolbar::new("gallery-toolbar")
                    .child(concept_icon(cx, super::icons::Concept::Add))
                    .child(super::ToolbarSeparator::new())
                    .child(concept_icon(cx, super::icons::Concept::Search))
                    .child(concept_icon(cx, super::icons::Concept::Settings)),
            )
            .child(filters)
            .child(
                SelectionBar::new("gallery-selection", 3)
                    .actions(
                        h_flex()
                            .gap(theme.style.space.control_gap)
                            .child(action_button("gallery-selection-move", true, cx).label("Move"))
                            .child(action_button("gallery-selection-copy", true, cx).label("Copy")),
                    )
                    .danger(
                        action_button("gallery-selection-delete", true, cx)
                            .danger()
                            .label(t!("shell.action.close").into_owned()),
                    ),
            ),
        theme,
        cx,
    )
}

fn panel_header_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let history = PanelHeader::new("gallery-panel-history-title")
        .back("gallery-panel-history-back", "Back", |_, _, _| {})
        .title("History")
        .title_tooltip("Conversation history")
        .trailing(
            action_button("gallery-panel-history-new-chat", true, cx)
                .icon(Icon::new(concept(Concept::Add)))
                .label("New chat"),
        );
    let conversation = PanelHeader::new("gallery-panel-conversation-title")
        .title("雨夜推门分镜")
        .trailing(IconButton::new(
            "gallery-panel-conversation-new-chat",
            concept(Concept::Add),
            "New chat",
        ))
        .trailing(IconButton::new(
            "gallery-panel-conversation-history",
            concept(Concept::History),
            "Conversation history",
        ))
        .trailing(IconButton::new(
            "gallery-panel-conversation-menu",
            concept(Concept::More),
            "Conversation menu",
        ));
    let long = PanelHeader::new("gallery-panel-long-title")
        .title("A narrow conversation header keeps its trailing actions visible")
        .trailing(IconButton::new(
            "gallery-panel-long-menu",
            concept(Concept::More),
            "Conversation menu",
        ));
    section(
        "Panel headers",
        h_flex()
            .flex_wrap()
            .items_start()
            .gap(theme.style.space.control_gap)
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(Pixels::ZERO)
                    .overflow_hidden()
                    .w(px(360.))
                    .child(history),
            )
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(Pixels::ZERO)
                    .overflow_hidden()
                    .w(px(360.))
                    .child(conversation),
            )
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(Pixels::ZERO)
                    .overflow_hidden()
                    .w(px(260.))
                    .child(long),
            ),
        theme,
        cx,
    )
}

fn empty_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let page = EmptyState::new(
        "gallery-empty-page",
        concept_icon(cx, super::icons::Concept::Image),
        "No media yet",
    )
    .description("Generate an image or drop a file here.")
    .action(action_button("gallery-empty-action", true, cx).label("Add media"));
    let inline = EmptyState::new(
        "gallery-empty-inline",
        concept_icon(cx, super::icons::Concept::Search),
        "No results",
    )
    .variant(EmptyStateVariant::Inline)
    .description("Try a different search.");
    let compact = EmptyState::new(
        "gallery-empty-compact",
        concept_icon(cx, super::icons::Concept::Close),
        "Nothing selected",
    )
    .variant(EmptyStateVariant::Compact);
    section(
        "Empty states",
        v_flex()
            .w_full()
            .gap(theme.style.space.section_gap)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.section_gap)
                    .child(
                        v_flex()
                            .gap(theme.style.space.control_gap)
                            .child(caption("Page", cx))
                            .child(div().w(px(360.)).child(page)),
                    )
                    .child(
                        v_flex()
                            .gap(theme.style.space.control_gap)
                            .child(caption("Inline", cx))
                            .child(div().w(px(300.)).child(inline)),
                    ),
            )
            .child(
                v_flex()
                    .gap(theme.style.space.control_gap)
                    .child(caption("Compact", cx))
                    .child(div().w(px(420.)).child(compact)),
            ),
        theme,
        cx,
    )
}

fn expressiveness_section(cx: &App, theme: &AppTheme) -> impl IntoElement {
    let celebration_id = ElementId::Name(CELEBRATION_ID.into());
    section(
        "Expressiveness and brand",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(
                        div().w(px(420.)).child(
                            HeroHeader::new("gallery-hero-display", "Display hero")
                                .variant(HeroHeaderVariant::Display)
                                .subtitle("Supporting subtitle")
                                .art(Some(GenerativeArt::new(3).tone(ArtTone::Vivid))),
                        ),
                    )
                    .child(
                        div().w(px(420.)).child(
                            HeroHeader::new("gallery-hero-hero", "Hero title")
                                .variant(HeroHeaderVariant::Hero)
                                .subtitle("Hero subtitle")
                                .wash(true),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(div().w(px(240.)).child(CoverArt::new(
                        "gallery-cover",
                        SharedString::from("Night Courier"),
                    )))
                    .child(
                        div().w(px(280.)).h(px(180.)).child(
                            BrandBackdrop::new().child(
                                typography(
                                    div(),
                                    TypographyRole::PageTitle,
                                    theme.style.default_size,
                                    cx,
                                )
                                .p(theme.style.space.panel_padding)
                                .child("Brand"),
                            ),
                        ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .children(
                                [
                                    theme.colors.accent.default,
                                    theme.colors.status.info,
                                    theme.colors.status.success,
                                    theme.colors.status.warning,
                                    theme.colors.status.danger,
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, color)| {
                                    ColorSwatch::new(
                                        format!("gallery-swatch-{index}"),
                                        color,
                                        SharedString::from(format!("Tone {index}")),
                                    )
                                }),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Celebration::glow(celebration_id.clone()).child(
                            Surface::new()
                                .variant(SurfaceVariant::Raised)
                                .w(px(220.))
                                .h(px(96.))
                                .child(caption("Glow tier", cx)),
                        ),
                    )
                    .child(
                        Celebration::burst(celebration_id, point(px(120.), px(60.))).child(
                            Surface::new()
                                .variant(SurfaceVariant::Raised)
                                .w(px(220.))
                                .h(px(96.))
                                .child(caption("Burst tier", cx)),
                        ),
                    ),
            ),
        theme,
        cx,
    )
}

fn art_columns(available: Pixels, gap: Pixels) -> usize {
    let stride = px(ART_TILE) + gap;
    let fit = (available + gap) / stride;
    let fit = fit.floor().max(1.) as usize;
    ART_ROW_COLUMNS
        .into_iter()
        .find(|columns| *columns <= fit)
        .unwrap_or(1)
}

fn generative_section(cx: &App, theme: &AppTheme, window: &Window) -> impl IntoElement {
    let tones = [ArtTone::Vivid, ArtTone::Soft, ArtTone::Muted];
    let content_width = window
        .viewport_size()
        .width
        .min(theme.style.layout.browse_max_width);
    let available = (content_width - theme.style.space.panel_padding * 4.).max(px(0.));
    let columns = art_columns(available, theme.style.space.control_gap);
    let seeds = (0..ART_TILES as u64).collect::<Vec<_>>();
    section(
        "Generative art",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .children(tones.into_iter().map(|tone| {
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .children(seeds.chunks(columns).map(|row| {
                        h_flex()
                            .gap(theme.style.space.control_gap)
                            .children(row.iter().map(|seed| {
                                GenerativeArt::new(*seed)
                                    .tone(tone)
                                    .w(px(ART_TILE))
                                    .h(px(ART_TILE))
                            }))
                    }))
            })),
        theme,
        cx,
    )
}

fn media_section(
    cx: &App,
    theme: &AppTheme,
    ready: super::media::cache::ThumbnailPresentation,
) -> impl IntoElement {
    let states = [
        MediaState::Loading,
        MediaState::Broken,
        MediaState::Missing,
        MediaState::PosterUnavailable,
        MediaState::Unsupported(SharedString::from("audio/wav")),
        MediaState::TooLarge,
        MediaState::NoPermission,
        MediaState::RemoteBlocked,
    ];
    let badge_ready = ready.clone();
    let state_tiles = states.into_iter().enumerate().map(|(index, state)| {
        MediaFrame::new(
            format!("gallery-media-state-{index}"),
            MediaSource::Placeholder(state.clone()),
        )
        .asset_type(AssetType::Image)
        .state(state)
        .paint_size(Some(size(px(MEDIA_TILE_WIDTH), px(MEDIA_TILE_HEIGHT))))
    });
    let ready_tile = MediaFrame::new(
        "gallery-media-ready-frame",
        MediaSource::Encoded(generated_png(11, MEDIA_READY_WIDTH, MEDIA_READY_HEIGHT)),
    )
    .asset_type(AssetType::Image)
    .presentation(ready)
    .paint_size(Some(size(px(MEDIA_TILE_WIDTH), px(MEDIA_TILE_HEIGHT))));
    let badge_tiles = [
        MediaBadge::Duration(Duration::new(0, 90_000_000)),
        MediaBadge::CroppedWide,
        MediaBadge::CroppedTall,
        MediaBadge::Type(AssetType::Image),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, badge)| {
        MediaFrame::new(
            format!("gallery-media-badge-{index}"),
            MediaSource::Encoded(generated_png(
                13 + index as u64,
                MEDIA_READY_WIDTH,
                MEDIA_READY_HEIGHT,
            )),
        )
        .presentation(badge_ready.clone())
        .badge(badge)
        .paint_size(Some(size(px(MEDIA_TILE_WIDTH), px(MEDIA_TILE_HEIGHT))))
    });
    section(
        "Media frames",
        v_flex()
            .w_full()
            .gap(theme.style.space.control_gap)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(ready_tile)
                    .children(state_tiles),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .children(badge_tiles),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .children([
                        MediaFrame::new(
                            "gallery-media-cover",
                            MediaSource::Placeholder(MediaState::Loading),
                        )
                        .fit(MediaFit::Cover)
                        .paint_size(Some(size(px(MEDIA_TILE_WIDTH), px(MEDIA_TILE_HEIGHT)))),
                        MediaFrame::new(
                            "gallery-media-filmstrip",
                            MediaSource::Placeholder(MediaState::Loading),
                        )
                        .filmstrip(true)
                        .paint_size(Some(size(px(56.), px(56.)))),
                        MediaFrame::new(
                            "gallery-media-viewer",
                            MediaSource::Placeholder(MediaState::Loading),
                        )
                        .viewer(true)
                        .backdrop(MediaBackdrop::Checker)
                        .paint_size(Some(size(px(MEDIA_TILE_WIDTH), px(MEDIA_TILE_HEIGHT)))),
                    ]),
            ),
        theme,
        cx,
    )
}

fn concept_icon(cx: &App, value: super::icons::Concept) -> Icon {
    let theme = cx.global::<AppTheme>();
    Icon::new(super::icons::concept(value)).text_color(theme.colors.text.secondary)
}

pub struct TaskCenterPreview {
    center: Entity<TaskCenterPopover>,
}

impl TaskCenterPreview {
    pub fn new(handle: AppHandle, cx: &mut Context<Self>) -> Self {
        let app_state = cx.new(|cx| AppState::new(handle, cx));
        let center = cx.new(|cx| TaskCenterPopover::new(app_state, cx));
        Self { center }
    }
}

impl Render for TaskCenterPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        v_flex()
            .size_full()
            .items_start()
            .justify_start()
            .p(theme.style.space.panel_padding)
            .bg(theme.colors.surface.canvas)
            .child(self.center.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{ART_TILES, art_columns};
    use gpui_kit::px;

    #[test]
    fn art_rows_always_fill_completely() {
        for width in [px(300.), px(600.), px(900.), px(1200.), px(1400.)] {
            let columns = art_columns(width, px(4.));
            assert_eq!(ART_TILES % columns, 0);
        }
        assert_eq!(art_columns(px(900.), px(4.)), 10);
        assert_eq!(art_columns(px(1200.), px(4.)), 20);
    }
}
