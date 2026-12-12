use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::*;
use rust_i18n::t;

use crate::design::icons::{Concept, concept};
use crate::design::{InlineAlert, PageScaffold, PageWidth, StatusTone, action_button};
use crate::home::projects::RevealBatch;
use crate::shell::root::{Navigate, Route, SettingsSection};

pub struct PluginsView {
    region: FocusHandle,
    reveal: RevealBatch,
}

impl PluginsView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut reveal = RevealBatch::default();
        reveal.start([ElementId::from("plugins-unavailable")], cx);
        Self {
            region: cx.focus_handle(),
            reveal,
        }
    }

    pub(crate) fn skip_reveal(&mut self, cx: &mut Context<Self>) {
        self.reveal.cancel();
        cx.notify();
    }
}

impl gpui_kit::EventEmitter<Navigate> for PluginsView {}

impl Render for PluginsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connectors = action_button("plugins-connectors", true, cx)
            .ghost()
            .icon(Icon::new(concept(Concept::Connector)))
            .label(t!("plugins.connectors"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(Navigate(Route::Settings(SettingsSection::Connectors)));
            }));
        let unavailable = InlineAlert::new("plugins-unavailable", t!("plugins.unavailable"))
            .tone(StatusTone::Info)
            .action(connectors)
            .into_any_element();
        div()
            .id("plugins-region")
            .size_full()
            .track_focus(&self.region)
            .focusable()
            .child(
                PageScaffold::new("plugins-page")
                    .width(PageWidth::Wide)
                    .title(t!("plugins.title"))
                    .child(self.reveal.item(
                        &ElementId::from("plugins-unavailable"),
                        unavailable,
                        window,
                        cx,
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        Subscription, TestAppContext, Window, div,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use super::PluginsView;
    use crate::shell::root::Navigate;

    struct Host {
        plugins: Entity<PluginsView>,
        _subscription: Subscription,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.plugins.clone())
        }
    }

    #[gpui_kit::test]
    fn plugins_unavailable_action_opens_connectors(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let opens = Rc::new(Cell::new(0));
        let counted = opens.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let plugins = cx.new(|cx| PluginsView::new(window, cx));
            let host = {
                let counted = counted.clone();
                let subscribed = plugins.clone();
                cx.new(move |cx| {
                    let subscription = cx.subscribe(&subscribed, move |_, _, _: &Navigate, _| {
                        counted.set(counted.get() + 1);
                    });
                    Host {
                        plugins: subscribed.clone(),
                        _subscription: subscription,
                    }
                })
            };
            Root::new(host, window, cx)
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("plugins-connectors", cx);
        });
        assert_eq!(opens.get(), 1);
    }
}
