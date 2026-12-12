use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{AppHandle, Settings};
use gpui_kit::component::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _, Render,
    Subscription, TestAppContext, VisualTestContext, Window, div, px, size,
};
use theme::{ThemePreference, ThemeRegistry};
use ui::home::plugins::{OpenPluginSettings, PluginsView};
use ui::settings::shell_and_general::SettingsShell;
use ui::shell::root::{Navigate, Route, SettingsSection};
use ui::state::app_state::PluginAvailability;
use ui::state::{AppState, UiPreferences};

fn install_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
}

fn start_app() -> (tokio::runtime::Runtime, TestAppHarness) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    (runtime, harness)
}

fn plugin_fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../plugins/tests/fixtures")
        .join(format!("{name}.ofplugin"));
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
}

fn install_fixture(runtime: &tokio::runtime::Runtime, harness: &TestAppHarness, name: &str) {
    runtime
        .block_on(harness.install_plugin_package(plugin_fixture(name)))
        .expect("installed fixture");
}

fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
    for _ in 0..rounds {
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
    }
}

fn open_settings(
    cx: &mut TestAppContext,
    handle: AppHandle,
    settings: Settings,
) -> (Entity<SettingsShell>, VisualTestContext) {
    let mut shell_slot = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        window.resize(size(px(1280.), px(1600.)));
        let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
        let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), Some(settings.clone()), cx));
        let shell =
            cx.new(|cx| SettingsShell::new(SettingsSection::Plugins, app_state, prefs, window, cx));
        shell_slot = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    (shell_slot.expect("settings shell"), window)
}

#[gpui_kit::test]
fn settings_plugins_shows_ffmpeg_and_local_models_as_not_available(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (_shell, window) = open_settings(cx, handle, settings);
    window.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find_all_by_label("Not available yet").len(), 2);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn settings_plugins_open_page_button_navigates_to_the_home_plugins_route(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, window) = open_settings(cx, handle, settings);
    let navigated = Rc::new(RefCell::new(Vec::new()));
    let captured = navigated.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&shell, move |_, _, event: &Navigate, _| {
            captured.borrow_mut().push(event.0);
        })
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("settings-plugins-open", cx);
    });
    assert_eq!(*navigated.borrow(), vec![Route::Plugins]);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn plugins_changed_event_refreshes_the_cached_list(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let state = cx.update(|cx| cx.new(|cx| AppState::new(handle, cx)));
    let initial = cx.update(|cx| {
        let state = state.read(cx);
        assert!(matches!(
            state.plugin_availability(),
            PluginAvailability::Ready
        ));
        state.plugins().len()
    });
    assert_eq!(initial, 1);
    cx.update(|cx| {
        state.update(cx, |state, cx| state.refresh_plugins(cx));
        assert_eq!(state.read(cx).plugins().len(), 1);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

struct PluginsHost {
    view: Entity<PluginsView>,
    _subscription: Subscription,
}

impl Render for PluginsHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.view.clone())
    }
}

#[gpui_kit::test]
fn plugin_card_configure_opens_the_plugin_settings_page(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let opened = Rc::new(Cell::new(0));
    let captured = opened.clone();
    let (_, mut window) = cx.add_window_view(|window, cx| {
        let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
        let view = cx.new(|cx| PluginsView::new(app_state, window, cx));
        let subscription = cx.subscribe(&view, move |_, _, _: &OpenPluginSettings, _| {
            captured.set(captured.get() + 1);
        });
        PluginsHost {
            view,
            _subscription: subscription,
        }
    });
    pump(&runtime, &mut window, 2);
    window.update(|window, cx| {
        window.render_frame(cx);
        let configure = ElementId::NamedChild(
            Arc::new(ElementId::NamedChild(
                Arc::new(ElementId::Name("plugin-row".into())),
                "example.preferences".into(),
            )),
            "configure".into(),
        );
        window.click(configure, cx);
    });
    assert_eq!(opened.get(), 1);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn plugins_unavailable_action_opens_connectors(cx: &mut TestAppContext) {
    install_theme(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let harness = runtime
        .block_on(TestAppHarness::start_with_plugin_capability_unavailable())
        .expect("test app");
    let handle = harness.handle();
    let navigated = Rc::new(RefCell::new(Vec::new()));
    let captured = navigated.clone();
    let (_, mut window) = cx.add_window_view(|window, cx| {
        let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
        let view = cx.new(|cx| PluginsView::new(app_state, window, cx));
        let subscription = cx.subscribe(&view, move |_, _, event: &Navigate, _| {
            captured.borrow_mut().push(event.0);
        });
        Root::new(
            PluginsHost {
                view,
                _subscription: subscription,
            },
            window,
            cx,
        )
    });
    pump(&runtime, &mut window, 2);
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click("plugins-connectors", cx);
    });
    assert_eq!(
        *navigated.borrow(),
        vec![Route::Settings(SettingsSection::Connectors)]
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn settings_plugins_unavailable_hides_the_open_page_button(cx: &mut TestAppContext) {
    install_theme(cx);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let harness = runtime
        .block_on(TestAppHarness::start_with_plugin_capability_unavailable())
        .expect("test app");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (_shell, mut window) = open_settings(cx, handle, settings);
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("settings-plugins-unavailable").is_some());
        assert!(window.try_find("settings-plugins-open").is_none());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
