use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::AssetType;
use gpui_kit::base::v_flex;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, Window, div, relative,
};
use theme::{AppTheme, FocusRingPlacement, Interaction, TypographyRole};

use super::icons::{Concept, asset_type, concept};
use super::media::cache::ThumbnailPresentation;
use super::media::card::selection_chrome;
use super::media::frame::{MediaBadge, MediaFit, MediaFrame, MediaSource, MediaState};
use super::media::waveform::Waveform;
use super::{AppMenu, AppMenuItem, IconButton, IconButtonVariant, action_button_sized, typography};

const THUMBNAIL_ASPECT: f32 = 4. / 3.;

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

#[derive(Clone)]
pub enum TrashCardThumbnail {
    Image {
        source: MediaSource,
        presentation: Option<ThumbnailPresentation>,
    },
    Video {
        source: MediaSource,
        poster: Option<ThumbnailPresentation>,
        duration: Option<Duration>,
        failed: bool,
    },
    Audio {
        peaks: Option<Arc<[f32]>>,
        duration: Option<Duration>,
    },
    File {
        asset_type: AssetType,
        extension: Option<SharedString>,
    },
    Skeleton,
}

impl TrashCardThumbnail {
    pub fn image(source: MediaSource) -> Self {
        Self::Image {
            source,
            presentation: None,
        }
    }

    pub fn video(source: MediaSource) -> Self {
        Self::Video {
            source,
            poster: None,
            duration: None,
            failed: false,
        }
    }

    pub fn audio() -> Self {
        Self::Audio {
            peaks: None,
            duration: None,
        }
    }

    pub fn file(asset_type: AssetType, extension: Option<SharedString>) -> Self {
        Self::File {
            asset_type,
            extension,
        }
    }

    pub fn skeleton() -> Self {
        Self::Skeleton
    }

    pub fn presentation(mut self, presentation: Option<ThumbnailPresentation>) -> Self {
        match &mut self {
            Self::Image {
                presentation: current,
                ..
            } => *current = presentation,
            Self::Video { poster, .. } => *poster = presentation,
            Self::Audio { .. } | Self::File { .. } | Self::Skeleton => {}
        }
        self
    }

    pub fn duration(mut self, duration: Option<Duration>) -> Self {
        match &mut self {
            Self::Video {
                duration: current, ..
            }
            | Self::Audio {
                duration: current, ..
            } => *current = duration,
            Self::Image { .. } | Self::File { .. } | Self::Skeleton => {}
        }
        self
    }

    pub fn peaks(mut self, peaks: Option<Arc<[f32]>>) -> Self {
        if let Self::Audio {
            peaks: current, ..
        } = &mut self
        {
            *current = peaks;
        }
        self
    }

    pub fn poster_failed(mut self, failed: bool) -> Self {
        if let Self::Video {
            failed: current, ..
        } = &mut self
        {
            *current = failed;
        }
        self
    }
}

#[derive(IntoElement)]
pub struct TrashCard {
    id: ElementId,
    thumbnail: TrashCardThumbnail,
    title: SharedString,
    caption: SharedString,
    caption_warning: bool,
    selected: bool,
    focused: bool,
    disabled: bool,
    busy: bool,
    preview_enabled: bool,
    restore_label: SharedString,
    more_label: SharedString,
    preview_label: SharedString,
    delete_label: SharedString,
    disabled_reason: SharedString,
    size: Option<Size>,
    on_click: Option<Rc<ClickHandler>>,
    on_restore: Option<Rc<ClickHandler>>,
    on_preview: Option<Rc<ClickHandler>>,
    on_delete: Option<Rc<ClickHandler>>,
}

impl TrashCard {
    pub fn new(
        id: impl Into<ElementId>,
        thumbnail: TrashCardThumbnail,
        title: impl Into<SharedString>,
        caption: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            thumbnail,
            title: title.into(),
            caption: caption.into(),
            caption_warning: false,
            selected: false,
            focused: false,
            disabled: false,
            busy: false,
            preview_enabled: true,
            restore_label: SharedString::default(),
            more_label: SharedString::default(),
            preview_label: SharedString::default(),
            delete_label: SharedString::default(),
            disabled_reason: SharedString::default(),
            size: None,
            on_click: None,
            on_restore: None,
            on_preview: None,
            on_delete: None,
        }
    }

    pub fn caption_warning(mut self, warning: bool) -> Self {
        self.caption_warning = warning;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn preview_enabled(mut self, enabled: bool) -> Self {
        self.preview_enabled = enabled;
        self
    }

    pub fn restore_label(mut self, label: impl Into<SharedString>) -> Self {
        self.restore_label = label.into();
        self
    }

    pub fn more_label(mut self, label: impl Into<SharedString>) -> Self {
        self.more_label = label.into();
        self
    }

    pub fn preview_label(mut self, label: impl Into<SharedString>) -> Self {
        self.preview_label = label.into();
        self
    }

    pub fn delete_label(mut self, label: impl Into<SharedString>) -> Self {
        self.delete_label = label.into();
        self
    }

    pub fn disabled_reason(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled_reason = reason.into();
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_restore(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_restore = Some(Rc::new(handler));
        self
    }

    pub fn on_preview(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_preview = Some(Rc::new(handler));
        self
    }

    pub fn on_delete(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_delete = Some(Rc::new(handler));
        self
    }
}

impl Sizable for TrashCard {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for TrashCard {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for TrashCard {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for TrashCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = self.size.unwrap_or(theme.style.default_size);
        let chrome = selection_chrome(&theme);
        let selected_background =
            theme.state_layer(theme.colors.surface.raised, Interaction::Selected);
        let hover_background = theme.state_layer(theme.colors.surface.raised, Interaction::Hover);
        let pressed_background =
            theme.state_layer(theme.colors.surface.raised, Interaction::Pressed);
        let focus_ring = theme.focus_ring(FocusRingPlacement::Outset, theme.colors.surface.panel);
        let hover_border = theme.colors.border.default;
        let skeleton = matches!(&self.thumbnail, TrashCardThumbnail::Skeleton);
        let group = SharedString::from(format!("trash-card-{}", self.id));
        let overlay_visible = self.focused;
        let overlay_group = group.clone();
        let restore_disabled = self.busy || self.disabled;
        let overlay = (!skeleton).then(|| {
            let restore_tooltip = if restore_disabled {
                self.disabled_reason.clone()
            } else {
                self.restore_label.clone()
            };
            let more_tooltip = if restore_disabled {
                self.disabled_reason.clone()
            } else {
                self.more_label.clone()
            };
            let restore = action_button_sized(
                ElementId::NamedChild(Arc::new(self.id.clone()), "restore".into()),
                !restore_disabled,
                Size::Small,
                cx,
            )
            .primary()
            .label(self.restore_label.clone())
            .when(restore_disabled, |button| {
                button.tooltip(restore_tooltip.clone())
            })
            .on_click({
                let handler = self.on_restore.clone();
                move |event, window, cx| {
                    if let Some(handler) = &handler {
                        handler(event, window, cx);
                    }
                }
            });
            let preview = self.on_preview.clone();
            let delete = self.on_delete.clone();
            let preview_label = self.preview_label.clone();
            let delete_label = self.delete_label.clone();
            let preview_enabled = self.preview_enabled;
            let more = IconButton::new(
                ElementId::NamedChild(Arc::new(self.id.clone()), "more".into()),
                concept(Concept::More),
                self.more_label.clone(),
            )
            .variant(IconButtonVariant::Outline)
            .with_size(Size::Small)
            .disabled(restore_disabled)
            .tooltip(more_tooltip)
            .dropdown_menu(move |menu, window, cx| {
                AppMenu::new()
                    .item(
                        AppMenuItem::new(preview_label.clone())
                            .concept(Concept::Preview)
                            .disabled(!preview_enabled)
                            .on_select({
                                let preview = preview.clone();
                                move |event, window, cx| {
                                    if let Some(handler) = &preview {
                                        handler(event, window, cx);
                                    }
                                }
                            }),
                    )
                    .item(
                        AppMenuItem::new(delete_label.clone())
                            .concept(Concept::Delete)
                            .danger()
                            .on_select({
                                let delete = delete.clone();
                                move |event, window, cx| {
                                    if let Some(handler) = &delete {
                                        handler(event, window, cx);
                                    }
                                }
                            }),
                    )
                    .build_in(menu, window, cx)
            });
            div()
                .id(ElementId::NamedChild(
                    Arc::new(self.id.clone()),
                    "overlay".into(),
                ))
                .absolute()
                .top(theme.style.space.control_gap)
                .right(theme.style.space.control_gap)
                .flex()
                .items_center()
                .gap(theme.style.space.control_gap)
                .when(!overlay_visible, |overlay| overlay.invisible().opacity(0.))
                .group_hover(overlay_group, |style| style.visible().opacity(1.))
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(restore)
                .child(more)
        });
        let thumbnail = match self.thumbnail {
            TrashCardThumbnail::Image {
                source,
                presentation,
            } => MediaFrame::new(
                ElementId::NamedChild(Arc::new(self.id.clone()), "thumbnail".into()),
                source,
            )
            .asset_type(AssetType::Image)
            .fit(MediaFit::Cover)
            .aspect(Some(THUMBNAIL_ASPECT))
            .corner_radius(theme.style.radius.sm)
            .when_some(presentation, MediaFrame::presentation)
            .into_any_element(),
            TrashCardThumbnail::Video {
                source,
                poster,
                duration,
                failed,
            } => {
                let loading = poster.is_none() && !failed;
                MediaFrame::new(
                    ElementId::NamedChild(Arc::new(self.id.clone()), "thumbnail".into()),
                    source,
                )
                .asset_type(AssetType::Video)
                .fit(MediaFit::Cover)
                .aspect(Some(THUMBNAIL_ASPECT))
                .corner_radius(theme.style.radius.sm)
                .when_some(poster, MediaFrame::presentation)
                .when(failed, |frame| frame.state(MediaState::PosterUnavailable))
                .when(loading, |frame| {
                    frame
                        .state(MediaState::Loading)
                        .show_state_icon(false)
                        .show_state_copy(false)
                })
                .when_some(duration, |frame, duration| {
                    frame.badge(MediaBadge::Duration(duration))
                })
                .into_any_element()
            }
            TrashCardThumbnail::Audio { peaks, duration } => {
                let metrics = theme.style.size_metrics(Size::Medium);
                let has_waveform = peaks.as_ref().is_some_and(|peaks| !peaks.is_empty());
                let mut tile = div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .aspect_ratio(THUMBNAIL_ASPECT)
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .when_some(peaks, |tile, peaks| {
                        if has_waveform {
                            tile.px(theme.style.space.control_gap).child(
                                Waveform::new(
                                    ElementId::NamedChild(
                                        Arc::new(self.id.clone()),
                                        "waveform".into(),
                                    ),
                                    peaks,
                                )
                                .enabled(false)
                                .height(theme.style.space.control_height),
                            )
                        } else {
                            tile
                        }
                    })
                    .when(!has_waveform, |tile| {
                        tile.child(
                            Icon::new(concept(Concept::Audio))
                                .with_size(metrics.icon * 2.)
                                .text_color(theme.category(theme::Category::Audio)),
                        )
                    });
                if let Some(duration) = duration {
                    tile = tile.child(
                        div()
                            .absolute()
                            .bottom(theme.style.space.control_gap * 0.5)
                            .right(theme.style.space.control_gap * 0.5)
                            .px(theme.style.space.control_gap * 0.5)
                            .py(theme.style.border.width)
                            .rounded(theme.style.radius.xs)
                            .bg(theme.colors.surface.scrim)
                            .child(
                                typography(div(), TypographyRole::Metadata, Size::Small, cx)
                                    .text_color(theme.colors.text.primary)
                                    .child(crate::format::media_duration(duration)),
                            ),
                    );
                }
                tile.into_any_element()
            }
            TrashCardThumbnail::File {
                asset_type: kind,
                extension,
            } => {
                let metrics = theme.style.size_metrics(Size::Medium);
                let (icon, category) = asset_type(kind);
                let icon_color = category.map_or(theme.colors.text.muted, |category| {
                    theme.category(category)
                });
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .aspect_ratio(THUMBNAIL_ASPECT)
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .child(
                        Icon::new(icon)
                            .with_size(metrics.icon * 2.)
                            .text_color(icon_color),
                    )
                    .when_some(extension.filter(|value| !value.is_empty()), |tile, extension| {
                        tile.child(
                            div()
                                .absolute()
                                .bottom(theme.style.space.control_gap * 0.5)
                                .right(theme.style.space.control_gap * 0.5)
                                .px(theme.style.space.control_gap * 0.5)
                                .py(theme.style.border.width)
                                .rounded(theme.style.radius.xs)
                                .bg(theme.colors.surface.raised)
                                .border(theme.style.border.width)
                                .border_color(theme.colors.border.subtle)
                                .child(
                                    typography(
                                        div(),
                                        TypographyRole::Metadata,
                                        Size::Small,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.secondary)
                                    .child(extension),
                                ),
                        )
                    })
                    .into_any_element()
            }
            TrashCardThumbnail::Skeleton => Skeleton::new()
                .w_full()
                .aspect_ratio(THUMBNAIL_ASPECT)
                .rounded(theme.style.radius.sm)
                .into_any_element(),
        };
        let check_badge = self.selected.then(|| {
            let metrics = theme.style.size_metrics(Size::Medium);
            let badge = metrics.checkbox + theme.style.border.width * 2.;
            div()
                .id(ElementId::NamedChild(
                    Arc::new(self.id.clone()),
                    "selected".into(),
                ))
                .absolute()
                .top(Pixels::ZERO)
                .left(Pixels::ZERO)
                .flex()
                .items_center()
                .justify_center()
                .size(badge)
                .rounded(theme.style.radius.full)
                .bg(theme.colors.accent.default)
                .child(
                    Icon::new(concept(Concept::Copied))
                        .with_size(theme.style.size_metrics(Size::Small).icon)
                        .text_color(theme.colors.text.on_accent),
                )
        });
        let title = if skeleton {
            Skeleton::new()
                .w(relative(0.72))
                .h(theme.style.typography(TypographyRole::Body, size).line_height)
                .rounded(theme.style.radius.xs)
                .into_any_element()
        } else {
            typography(
                div().min_w_0().truncate(),
                TypographyRole::Body,
                size,
                cx,
            )
            .text_color(if self.disabled {
                theme.colors.text.muted
            } else {
                theme.colors.text.primary
            })
            .child(self.title.clone())
            .into_any_element()
        };
        let caption = if skeleton {
            Skeleton::new().secondary()
                .w(relative(0.48))
                .h(
                    theme
                        .style
                        .typography(TypographyRole::Caption, size)
                        .line_height,
                )
                .rounded(theme.style.radius.xs)
                .into_any_element()
        } else {
            typography(
                div().min_w_0().truncate(),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(if self.caption_warning {
                theme.colors.status.warning
            } else {
                theme.colors.text.secondary
            })
            .child(self.caption.clone())
            .into_any_element()
        };
        let aria_label = SharedString::from(format!("{} · {}", self.title, self.caption));
        let on_click = self.on_click.clone();
        div()
            .id(self.id.clone())
            .test_support()
            .group(group)
            .relative()
            .w_full()
            .min_w_0()
            .cursor_default()
            .p(chrome.inset())
            .rounded(theme.style.radius.card)
            .bg(if self.selected {
                selected_background
            } else {
                theme.colors.surface.raised
            })
            .when(!self.disabled, |card| {
                card.hover(move |style| {
                    if self.selected {
                        style.bg(hover_background)
                    } else {
                        style
                            .bg(hover_background)
                            .border_color(hover_border)
                    }
                })
                .active(move |style| style.bg(pressed_background))
            })
            .border(chrome.stroke)
            .border_color(if self.selected {
                theme.colors.accent.default
            } else {
                theme.colors.accent.default.alpha(0.)
            })
            .when(self.focused, |card| card.shadow(focus_ring))
            .when(self.disabled, |card| {
                card.opacity(theme.style.disabled_opacity())
            })
            .when(!skeleton, |card| {
                card.role(Role::Button)
                    .aria_label(aria_label)
                    .aria_selected(self.selected)
                    .when_some(on_click, |card, handler| {
                        card.on_click(move |event, window, cx| handler(event, window, cx))
                    })
            })
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .child(thumbnail)
                            .children(overlay)
                            .children(check_badge),
                    )
                    .child(title)
                    .child(caption),
            )
    }
}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::component::Selectable as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window, div,
        px,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::{TrashCard, TrashCardThumbnail};
    use crate::design::media::frame::{MediaSource, MediaState};

    struct CardHost {
        selected: bool,
        clicks: Rc<Cell<usize>>,
    }

    impl Render for CardHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let selected = self.selected;
            let clicks = self.clicks.clone();
            div().size(px(260.)).child(
                TrashCard::new(
                    "test-trash-card",
                    TrashCardThumbnail::image(MediaSource::Placeholder(MediaState::Missing)),
                    "Rainy doorway · #2",
                    "Discarded · Cleans in 3 days",
                )
                .selected(selected)
                .restore_label("Restore")
                .more_label("More actions")
                .preview_label("Preview")
                .delete_label("Delete permanently")
                .disabled_reason("Wait")
                .on_click(move |_, _, cx| {
                    clicks.set(clicks.get() + 1);
                    cx.stop_propagation();
                }),
            )
        }
    }

    #[gpui_kit::test]
    fn trash_card_renders_its_title_caption_and_uses_the_arrow_cursor(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view({
            let clicks = clicks.clone();
            move |_, _| CardHost {
                selected: true,
                clicks,
            }
        });
        window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            let card = window.find("test-trash-card");
            assert_eq!(
                card.label(),
                Some("Rainy doorway · #2 · Discarded · Cleans in 3 days")
            );
            window.hover("test-trash-card", cx);
        });
        window.cx.update(|cx| {
            assert_eq!(cx.debug_state()["windows"][0]["cursor_style"], "Arrow");
        });
        window.update(|window, cx| {
            window.click("test-trash-card", cx);
        });
        assert_eq!(clicks.get(), 1);
    }
}
