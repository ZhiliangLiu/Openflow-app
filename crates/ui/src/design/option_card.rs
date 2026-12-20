use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Toggled, Window, div, px,
};
use rust_i18n::t;
use theme::{AppTheme, FocusRingPlacement, Interaction, TypographyRole};

use super::icons::{Concept, concept};
use super::{scaled, typography};

const MEDIA_ASPECT: f32 = 4. / 3.;
const LEADING_MEDIA_FACTOR: f32 = 2.5;
const COMPACT_MEDIA_WIDTH: f32 = 68.;

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);
type HoverHandler = dyn Fn(bool, &mut Window, &mut App);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptionCardIndicator {
    #[default]
    Radio,
    Checkbox,
}

pub fn option_media_size(theme: &AppTheme, image_first: bool) -> (Pixels, Pixels) {
    option_media_size_for(theme, image_first, false)
}

pub fn option_media_size_for(
    theme: &AppTheme,
    image_first: bool,
    compact: bool,
) -> (Pixels, Pixels) {
    if image_first {
        let height = theme.style.layout.candidate_thumbnail_height;
        (height * MEDIA_ASPECT, height)
    } else {
        let width = if compact {
            px(COMPACT_MEDIA_WIDTH)
        } else {
            theme.style.space.control_height * LEADING_MEDIA_FACTOR
        };
        (width, width / MEDIA_ASPECT)
    }
}

#[derive(IntoElement)]
pub struct OptionCard {
    id: ElementId,
    label: SharedString,
    label_content: Option<AnyElement>,
    description: Option<SharedString>,
    description_content: Option<AnyElement>,
    recommended: Option<SharedString>,
    media: Option<AnyElement>,
    media_missing: bool,
    media_compact: bool,
    leading_icon: Option<Icon>,
    indicator: Option<OptionCardIndicator>,
    image_first: bool,
    selected: bool,
    disabled: bool,
    focused: bool,
    size: Option<Size>,
    children: Vec<AnyElement>,
    on_click: Option<Rc<ClickHandler>>,
    on_hover_change: Option<Rc<HoverHandler>>,
}

impl OptionCard {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            label_content: None,
            description: None,
            description_content: None,
            recommended: None,
            media: None,
            media_missing: false,
            media_compact: false,
            leading_icon: None,
            indicator: Some(OptionCardIndicator::Radio),
            image_first: false,
            selected: false,
            disabled: false,
            focused: false,
            size: None,
            children: Vec::new(),
            on_click: None,
            on_hover_change: None,
        }
    }

    pub fn label_content(mut self, content: impl IntoElement) -> Self {
        self.label_content = Some(content.into_any_element());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn description_content(mut self, content: impl IntoElement) -> Self {
        self.description_content = Some(content.into_any_element());
        self
    }

    pub fn media_compact(mut self, compact: bool) -> Self {
        self.media_compact = compact;
        self
    }

    pub fn recommended(mut self, label: impl Into<SharedString>) -> Self {
        self.recommended = Some(label.into());
        self
    }

    pub fn media(mut self, media: impl IntoElement) -> Self {
        self.media = Some(media.into_any_element());
        self
    }

    pub fn media_missing(mut self, missing: bool) -> Self {
        self.media_missing = missing;
        self
    }

    pub fn leading_icon(mut self, icon: impl Into<Icon>) -> Self {
        self.leading_icon = Some(icon.into());
        self
    }

    pub fn multiple(mut self, multiple: bool) -> Self {
        self.indicator = Some(if multiple {
            OptionCardIndicator::Checkbox
        } else {
            OptionCardIndicator::Radio
        });
        self
    }

    pub fn image_first(mut self, image_first: bool) -> Self {
        self.image_first = image_first;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_hover_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for OptionCard {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl Disableable for OptionCard {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for OptionCard {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl ParentElement for OptionCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn border_width(theme: &AppTheme, selected: bool) -> Pixels {
    if selected {
        theme.style.focus_ring_width()
    } else {
        theme.style.border.width
    }
}

fn card_padding(theme: &AppTheme, selected: bool) -> (Pixels, Pixels) {
    let delta = border_width(theme, selected) - theme.style.border.width;
    (
        (theme.style.space.control_padding_x - delta).max(Pixels::ZERO),
        (theme.style.space.control_gap - delta).max(Pixels::ZERO),
    )
}

fn render_indicator(
    theme: &AppTheme,
    size: Size,
    indicator: OptionCardIndicator,
    selected: bool,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let side = scaled(theme.style.size_metrics(size).checkbox, cx);
    let border = theme.style.border.width;
    match indicator {
        OptionCardIndicator::Radio => {
            let dot = (side / 2. - border * 2.).max(Pixels::ZERO);
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .size(side)
                .rounded(theme.style.radius.full)
                .border(border)
                .border_color(if selected {
                    theme.colors.accent.default
                } else {
                    theme.border_control()
                })
                .bg(theme.colors.surface.raised)
                .when(selected, |ring| {
                    ring.child(
                        div()
                            .size(dot)
                            .rounded(theme.style.radius.full)
                            .bg(theme.colors.accent.default),
                    )
                })
                .into_any_element()
        }
        OptionCardIndicator::Checkbox => {
            let check = (side - border * 4.).max(Pixels::ZERO);
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .size(side)
                .rounded(theme.style.radius.xs)
                .border(border)
                .border_color(if selected {
                    theme.colors.accent.default
                } else {
                    theme.border_control()
                })
                .bg(if selected {
                    theme.colors.accent.default
                } else {
                    theme.colors.surface.raised
                })
                .when(selected, |box_| {
                    box_.child(
                        Icon::new(concept(Concept::Copied))
                            .with_size(Size::Size(check))
                            .text_color(if disabled {
                                theme.colors.text.muted
                            } else {
                                theme.colors.text.on_accent
                            }),
                    )
                })
                .into_any_element()
        }
    }
}

fn media_tile(
    theme: &AppTheme,
    id: ElementId,
    media: Option<AnyElement>,
    missing: bool,
    image_first: bool,
    compact: bool,
) -> Option<AnyElement> {
    if media.is_none() && !missing {
        return None;
    }
    let (width, height) = option_media_size_for(theme, image_first, compact);
    let tile = div()
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(theme.style.radius.md)
        .when(image_first, |tile| tile.w_full().aspect_ratio(MEDIA_ASPECT))
        .when(!image_first, |tile| tile.w(width).h(height));
    if missing {
        let tooltip = SharedString::from(t!("design.option_card.media_missing").into_owned());
        let accessible_label = tooltip.clone();
        Some(
            tile.id(id)
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.colors.surface.sunken)
                .border(theme.style.border.width)
                .border_dashed()
                .border_color(theme.colors.border.default)
                .role(Role::Image)
                .aria_label(accessible_label)
                .child(
                    Icon::new(IconName::ImageOff)
                        .with_size(Size::Small)
                        .text_color(theme.colors.text.muted),
                )
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .into_any_element(),
        )
    } else {
        Some(tile.child(media?).into_any_element())
    }
}

impl RenderOnce for OptionCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let theme = &theme;
        let size = self.size.unwrap_or(theme.style.default_size);
        let OptionCard {
            id,
            label,
            label_content,
            description,
            description_content,
            recommended,
            media,
            media_missing,
            media_compact,
            leading_icon,
            indicator,
            image_first,
            selected,
            disabled,
            focused,
            children,
            on_click,
            on_hover_change,
            ..
        } = self;
        let has_media = media.is_some() || media_missing;
        let image_first = image_first && has_media;
        let (pad_x, pad_y) = card_padding(theme, selected);
        let background = if selected {
            theme.colors.accent.subtle
        } else {
            theme.colors.surface.sunken
        };
        let border_color = if selected {
            theme.colors.accent.default
        } else {
            theme.border_hairline()
        };
        let hover_border = if selected {
            theme.colors.accent.default
        } else {
            theme.border_strong()
        };
        let hover_background = theme.state_layer(background, Interaction::Hover);
        let pressed_background = theme.state_layer(background, Interaction::Pressed);
        let focus_ring = theme.focus_ring(FocusRingPlacement::Inset, background);
        let label_color = if selected {
            theme.colors.accent.text
        } else {
            theme.colors.text.primary
        };
        let accessible_label = label.clone();
        let leading = if let Some(icon) = leading_icon {
            Some(
                icon.with_size(Size::Small)
                    .text_color(if disabled {
                        theme.colors.text.muted
                    } else {
                        theme.colors.text.secondary
                    })
                    .into_any_element(),
            )
        } else {
            indicator.map(|indicator| {
                render_indicator(theme, size, indicator, selected, disabled, cx)
            })
        };
        let multiple = matches!(indicator, Some(OptionCardIndicator::Checkbox));
        let media = media_tile(
            theme,
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "media".into()),
            media,
            media_missing,
            image_first,
            media_compact,
        );
        let label_element = match label_content {
            Some(content) => content,
            None => typography(div().min_w_0(), TypographyRole::Control, size, cx)
                .font_weight(FontWeight::MEDIUM)
                .text_color(label_color)
                .child(label)
                .into_any_element(),
        };
        let label_row = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(label_element)
            .when_some(recommended, |row, recommended| {
                row.child(
                    typography(div().flex_shrink_0(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.accent.text)
                        .px(theme.style.space.field_detail_gap)
                        .py(theme.style.border.width)
                        .rounded(theme.style.radius.xs)
                        .bg(if selected {
                            theme.colors.surface.raised
                        } else {
                            theme.colors.accent.subtle
                        })
                        .child(recommended),
                )
            });
        let description = match (description_content, description) {
            (Some(content), _) => Some(content),
            (None, Some(description)) => Some(
                typography(div().min_w_0(), TypographyRole::Body, size, cx)
                    .text_color(theme.colors.text.secondary)
                    .child(description)
                    .into_any_element(),
            ),
            (None, None) => None,
        };
        let text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme.style.space.field_detail_gap)
            .child(label_row)
            .when_some(description, |column, description| {
                column.child(description)
            });
        let main = if image_first {
            div()
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .when_some(media, |column, media| column.child(media))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap(theme.style.space.control_gap)
                        .when_some(leading, |row, leading| row.child(leading))
                        .child(text),
                )
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap(theme.style.space.control_gap)
                .when_some(leading, |row, leading| row.child(leading))
                .when_some(media, |row, media| row.child(media))
                .child(text)
        };
        let role = if multiple {
            Role::CheckBox
        } else {
            Role::RadioButton
        };
        let click = on_click.filter(|_| !disabled);
        let hover = on_hover_change.filter(|_| !disabled);
        let card = div()
            .id(id)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .px(pad_x)
            .py(pad_y)
            .bg(background)
            .rounded(theme.style.radius.md)
            .border(border_width(theme, selected))
            .border_color(border_color)
            .cursor_default()
            .role(role)
            .aria_label(accessible_label)
            .aria_toggled(if selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .when(focused && !disabled, move |card| card.shadow(focus_ring))
            .when(!disabled, move |card| {
                card.hover(move |style| {
                    style
                        .border_color(hover_border)
                        .bg(hover_background)
                })
                .active(move |style| style.bg(pressed_background))
            })
            .when(disabled, |card| {
                card.opacity(theme.style.disabled_opacity())
            })
            .child(main)
            .children(children)
            .when_some(click, |card, handler| {
                card.on_click(move |event, window, cx| handler.as_ref()(event, window, cx))
            })
            .when_some(hover, |card, handler| {
                card.on_hover(move |hovered, window, cx| {
                    handler.as_ref()(*hovered, window, cx)
                })
            });
        card
    }
}
