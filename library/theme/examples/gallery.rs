use gpui_kit::AppContext;
use gpui_kit::Bounds;
use gpui_kit::ClickEvent;
use gpui_kit::Context;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement;
use gpui_kit::Render;
use gpui_kit::SharedString;
use gpui_kit::Styled;
use gpui_kit::Subscription;
use gpui_kit::Window;
use gpui_kit::WindowAppearance;
use gpui_kit::WindowOptions;
use gpui_kit::base::h_flex;
use gpui_kit::base::v_flex;
use gpui_kit::canvas;
use gpui_kit::component::Selectable;
use gpui_kit::component::Sizable;
use gpui_kit::component::Size as ComponentSize;
use gpui_kit::component::button::Button;
use gpui_kit::div;
use gpui_kit::fill;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::rgb;
use gpui_kit::size;
use theme::AppTheme;
use theme::AppearanceMode;
use theme::Elevation;
use theme::ResolvedMode;
use theme::StyleTheme;
use theme::ThemePreference;
use theme::ThemeRegistry;
use theme::install;

struct Gallery {
    registry: ThemeRegistry,
    preference: ThemePreference,
    system: Option<ResolvedMode>,
    _subscription: Subscription,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut gallery = Gallery {
            registry: ThemeRegistry::with_builtins(),
            preference: ThemePreference::default(),
            system: Some(system_mode(window.appearance())),
            _subscription: cx.observe_window_appearance(window, |this, window, cx| {
                this.system = Some(system_mode(window.appearance()));
                this.apply(cx);
            }),
        };
        gallery.apply(cx);
        gallery
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let theme = self.registry.resolve(&self.preference, self.system);
        install(theme, cx);
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let sizes = [
            (StyleTheme::Precision, "Precision"),
            (StyleTheme::Tactile, "Tactile"),
        ];
        let grid_canvas = canvas(|bounds, _, _| bounds, {
            let grid = colors.canvas.grid;
            let grid_size = style.canvas.grid_size;
            let grid_dot = style.canvas.grid_dot;
            move |bounds: Bounds<gpui_kit::Pixels>, _, window, _| {
                let step = f32::from(grid_size);
                let dot = f32::from(grid_dot);
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let mut y = 0.;
                while y < height {
                    let mut x = 0.;
                    while x < width {
                        let origin = point(bounds.origin.x + px(x), bounds.origin.y + px(y));
                        window.paint_quad(fill(Bounds::new(origin, size(px(dot), px(dot))), grid));
                        x += step;
                    }
                    y += step;
                }
            }
        })
        .absolute()
        .w_full()
        .h_full();
        v_flex()
            .w_full()
            .h_full()
            .bg(colors.surface.canvas)
            .text_color(colors.text.primary)
            .child(
                h_flex()
                    .gap(style.space.control_gap)
                    .p(style.space.panel_padding)
                    .bg(colors.surface.panel)
                    .border_b(style.border.width)
                    .border_color(colors.border.default)
                    .children(sizes.into_iter().map(|(option, label)| {
                        option_button(
                            format!("style-{label}"),
                            label,
                            self.preference.style == option,
                            style.default_size,
                            cx.listener(move |this, _, _, cx| {
                                this.preference.style = option;
                                this.apply(cx);
                            }),
                        )
                    }))
                    .child(
                        div()
                            .w(px(1.))
                            .h(style.space.control_height)
                            .bg(colors.border.default),
                    )
                    .children(self.registry.palettes().map(|palette| {
                        let id = palette.id.clone();
                        let label = palette.name.clone();
                        option_button(
                            format!("palette-{}", id.0),
                            label,
                            self.preference.palette == id,
                            style.default_size,
                            cx.listener(move |this, _, _, cx| {
                                this.preference.palette = id.clone();
                                this.apply(cx);
                            }),
                        )
                    }))
                    .child(
                        div()
                            .w(px(1.))
                            .h(style.space.control_height)
                            .bg(colors.border.default),
                    )
                    .children(
                        [
                            (AppearanceMode::System, "System"),
                            (AppearanceMode::Light, "Light"),
                            (AppearanceMode::Dark, "Dark"),
                        ]
                        .map(|(option, label)| {
                            option_button(
                                format!("appearance-{label}"),
                                label,
                                self.preference.appearance == option,
                                style.default_size,
                                cx.listener(move |this, _, _, cx| {
                                    this.preference.appearance = option;
                                    this.apply(cx);
                                }),
                            )
                        }),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(style.space.control_height)
                            .bg(colors.border.default),
                    )
                    .child(option_button(
                        "accent-toggle".into(),
                        if self.preference.accent_override.is_some() {
                            "Accent #409eff"
                        } else {
                            "No accent"
                        },
                        self.preference.accent_override.is_some(),
                        style.default_size,
                        cx.listener(|this, _, _, cx| {
                            this.preference.accent_override =
                                match this.preference.accent_override {
                                    Some(_) => None,
                                    None => Some(rgb(0x409eff)),
                                };
                            this.apply(cx);
                        }),
                    )),
            )
            .child(
                h_flex()
                    .flex_1()
                    .gap(style.space.panel_gap)
                    .p(style.space.panel_inset)
                    .child(
                        v_flex()
                            .w(px(280.))
                            .h_full()
                            .gap(style.space.section_gap)
                            .p(style.space.panel_padding)
                            .bg(colors.surface.panel)
                            .border(style.border.panel_outline)
                            .border_color(colors.border.default)
                            .rounded(style.radius.panel)
                            .shadow(theme.shadow(Elevation::Panel))
                            .child(
                                div()
                                    .text_size(style.font.size_lg)
                                    .child("Openflow theme gallery"),
                            )
                            .child(
                                div()
                                    .text_size(style.font.size_sm)
                                    .text_color(colors.text.secondary)
                                    .child("Primary, secondary and muted text read from the active palette."),
                            )
                            .child(
                                div()
                                    .text_size(style.font.size_md)
                                    .text_color(colors.accent.text)
                                    .child("Accent text link"),
                            )
                            .child(
                                h_flex()
                                    .gap(style.space.control_gap)
                                    .children(
                                        [
                                            colors.status.success,
                                            colors.status.warning,
                                            colors.status.danger,
                                            colors.status.info,
                                        ]
                                        .map(|color| {
                                            div()
                                                .size(px(24.))
                                                .rounded(style.radius.sm)
                                                .bg(color)
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .bg(colors.surface.canvas)
                            .rounded(style.radius.panel)
                            .child(grid_canvas)
                            .child(
                                h_flex()
                                    .absolute()
                                    .top(px(0.))
                                    .left(px(0.))
                                    .w_full()
                                    .h_full()
                                    .items_center()
                                    .justify_center()
                                    .gap(style.space.section_gap)
                                    .children(["Node A", "Node B"].map(|label| {
                                        v_flex()
                                            .w(px(200.))
                                            .gap(style.space.control_gap)
                                            .p(style.space.node_padding)
                                            .bg(colors.surface.node)
                                            .border(style.border.width)
                                            .border_color(colors.border.default)
                                            .rounded(style.radius.md)
                                            .shadow(theme.shadow(Elevation::Node))
                                            .child(
                                                div()
                                                    .text_size(style.font.size_md)
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .text_size(style.font.size_sm)
                                                    .text_color(colors.text.muted)
                                                    .child("surface/node"),
                                            )
                                    })),
                            )
                            .child(
                                v_flex()
                                    .absolute()
                                    .top(px(120.))
                                    .right(px(32.))
                                    .w(px(240.))
                                    .gap(style.space.control_gap)
                                    .p(style.space.panel_padding)
                                    .bg(colors.surface.raised)
                                    .rounded(style.radius.lg)
                                    .shadow(theme.shadow(Elevation::Popover))
                                    .child(
                                        div()
                                            .text_size(style.font.size_md)
                                            .child("Popover surface"),
                                    )
                                    .child(
                                        div()
                                            .text_size(style.font.size_sm)
                                            .text_color(colors.text.secondary)
                                            .child("surface/raised with radius.lg"),
                                    ),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .h(px(190.))
                    .overflow_hidden()
                    .px(style.space.panel_padding)
                    .py(style.space.section_gap)
                    .bg(colors.surface.panel)
                    .border_t(style.border.width)
                    .border_color(colors.border.default)
                    .children(token_swatches(theme).into_iter().map(|(name, color)| {
                        v_flex()
                            .w(px(130.))
                            .gap(px(4.))
                            .child(
                                div()
                                    .h(px(18.))
                                    .w_full()
                                    .bg(color)
                                    .rounded(style.radius.xs),
                            )
                            .child(
                                div()
                                    .text_size(style.font.size_sm)
                                    .text_color(colors.text.muted)
                                    .child(name),
                            )
                    })),
            )
    }
}

fn option_button(
    id: String,
    label: impl Into<SharedString>,
    selected: bool,
    button_size: ComponentSize,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> Button {
    Button::new(SharedString::from(id))
        .label(label)
        .selected(selected)
        .with_size(button_size)
        .on_click(on_click)
}

fn system_mode(appearance: WindowAppearance) -> ResolvedMode {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ResolvedMode::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ResolvedMode::Dark,
    }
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

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let opened = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| Gallery::new(window, cx))
        });
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
