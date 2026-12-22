use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{AppHandle, AssistantContribution, Settings};
use gpui_kit::component::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::Cancel;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, TestAppContext, VisualTestContext, Window, div, px,
    size,
};
use theme::{ThemePreference, ThemeRegistry};
use ui::home::plugins::{OpenPluginSettings, PluginsView};
use ui::i18n::{LocalePreference, scope_locale};
use ui::plugin_ui::permission_element_id;
use ui::settings::shell_and_general::SettingsShell;
use ui::shell::root::{Navigate, Route, SettingsSection};
use ui::state::app_state::{AppStateEvent, PluginAvailability};
use ui::state::{AppState, UiPreferences};

fn install_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_reduce_motion(true);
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
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    (runtime, harness)
}

fn install_fixture(
    runtime: &tokio::runtime::Runtime,
    harness: &TestAppHarness,
    name: &str,
) -> app::InstalledPlugin {
    runtime
        .block_on(harness.install_plugin_fixture(name))
        .expect("installed fixture")
}

fn installed_package_path(harness: &TestAppHarness, plugin: &app::InstalledPlugin) -> PathBuf {
    harness
        .data_directory()
        .join("plugins/packages")
        .join(plugin.plugin().as_str())
        .join(format!("{}.ofplugin", plugin.digest().to_hex()))
}

fn pump(runtime: &tokio::runtime::Runtime, window: &mut VisualTestContext, rounds: usize) {
    for _ in 0..rounds {
        window.run_until_parked();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
    }
}

fn open_settings_with_state(
    cx: &mut TestAppContext,
    handle: AppHandle,
    settings: Settings,
) -> (Entity<SettingsShell>, Entity<AppState>, VisualTestContext) {
    let mut shell_slot = None;
    let mut state_slot = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        window.resize(size(px(1280.), px(1600.)));
        let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
        state_slot = Some(app_state.clone());
        let prefs = cx.new(|cx| UiPreferences::new(handle.clone(), Some(settings.clone()), cx));
        let shell =
            cx.new(|cx| SettingsShell::new(SettingsSection::Plugins, app_state, prefs, window, cx));
        shell_slot = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    (
        shell_slot.expect("settings shell"),
        state_slot.expect("app state"),
        window.clone(),
    )
}

fn open_settings(
    cx: &mut TestAppContext,
    handle: AppHandle,
    settings: Settings,
) -> (Entity<SettingsShell>, VisualTestContext) {
    let (shell, _, window) = open_settings_with_state(cx, handle, settings);
    (shell, window)
}

#[gpui_kit::test]
fn settings_plugins_shows_ffmpeg_and_local_models_as_not_available(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (_shell, mut window) = open_settings(cx, handle, settings);
    pump(&runtime, &mut window, 10);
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
    let (shell, mut window) = open_settings(cx, handle, settings);
    let navigated = Rc::new(RefCell::new(Vec::new()));
    let captured = navigated.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&shell, move |_, event: &Navigate, _| {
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
    let (_, window) = cx.add_window_view(|window, cx| {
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
    pump(&runtime, window, 2);
    let configure = ElementId::NamedChild(
        Arc::new(ElementId::NamedChild(
            Arc::new(ElementId::Name("plugin-row".into())),
            "example.preferences".into(),
        )),
        "configure".into(),
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let found = window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(configure.clone()).is_some()
        });
        if found {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "configure button never appeared"
        );
        pump(&runtime, window, 1);
    }
    window.update(|window, cx| window.click(configure, cx));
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
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime
        .block_on(TestAppHarness::start_with_plugin_capability_unavailable())
        .expect("test app");
    let handle = harness.handle();
    let navigated = Rc::new(RefCell::new(Vec::new()));
    let captured = navigated.clone();
    let (_, window) = cx.add_window_view(|window, cx| {
        let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
        let view = cx.new(|cx| PluginsView::new(app_state, window, cx));
        let subscription = cx.subscribe(&view, move |_, _, event: &Navigate, _| {
            captured.borrow_mut().push(event.0);
        });
        let host = cx.new(|_| PluginsHost {
            view,
            _subscription: subscription,
        });
        Root::new(host, window, cx)
    });
    pump(&runtime, window, 2);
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
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime
        .block_on(TestAppHarness::start_with_plugin_capability_unavailable())
        .expect("test app");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (_shell, mut window) = open_settings(cx, handle, settings);
    pump(&runtime, &mut window, 10);
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("settings-plugins-unavailable").is_some());
        assert!(window.try_find("settings-plugins-open").is_none());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn open_plugins_view(
    cx: &mut TestAppContext,
    handle: AppHandle,
) -> (Entity<PluginsView>, VisualTestContext) {
    let mut slot = None;
    let (_, window) = cx.add_window_view(|window, cx| {
        let app_state = cx.new(|cx| AppState::new(handle.clone(), cx));
        let view = cx.new(|cx| PluginsView::new(app_state, window, cx));
        slot = Some(view.clone());
        let subscription = cx.subscribe(&view, |_, _, _: &OpenPluginSettings, _| {});
        let host = cx.new(|_| PluginsHost {
            view,
            _subscription: subscription,
        });
        Root::new(host, window, cx)
    });
    window.update(|window, cx| window.render_frame(cx));
    (slot.expect("plugins view"), window.clone())
}

fn open_install_dialog(
    runtime: &tokio::runtime::Runtime,
    window: &mut VisualTestContext,
    view: &Entity<PluginsView>,
    path: PathBuf,
) {
    window.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.snapshot_open_install_from(path, window, cx)
        })
        .expect("install dialog");
    });
    pump(runtime, window, 50);
}

fn dialog_visible(window: &mut VisualTestContext, id: &'static str) -> bool {
    window.update(|window, cx| {
        window.render_frame(cx);
        window.has_active_dialog(cx) && window.try_find(format!("{id}-cancel")).is_some()
    })
}

fn cancel_dialog(window: &mut VisualTestContext, id: &'static str) {
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find(format!("{id}-cancel")).is_some(),
            "missing cancel button for {id}"
        );
        window.dispatch_action(Box::new(Cancel), cx);
    });
}

fn wait_for_dialog(
    runtime: &tokio::runtime::Runtime,
    window: &mut VisualTestContext,
    id: &'static str,
) -> bool {
    for _ in 0..100 {
        if dialog_visible(window, id) {
            return true;
        }
        pump(runtime, window, 1);
    }
    false
}

fn wait_for_dialog_closed(
    runtime: &tokio::runtime::Runtime,
    window: &mut VisualTestContext,
    id: &'static str,
) -> bool {
    for _ in 0..100 {
        if !dialog_visible(window, id) {
            return true;
        }
        pump(runtime, window, 1);
    }
    false
}

fn open_delete_data_confirmation(
    runtime: &tokio::runtime::Runtime,
    window: &mut VisualTestContext,
) -> bool {
    for _ in 0..100 {
        if dialog_visible(window, "plugin-delete-data") {
            return true;
        }
        let can_click = window.update(|window, cx| {
            window.render_frame(cx);
            window.has_active_dialog(cx)
                && window.try_find("plugin-uninstall-delete-data").is_some()
        });
        if can_click {
            window.update(|window, cx| window.click("plugin-uninstall-delete-data", cx));
        }
        pump(runtime, window, 1);
    }
    false
}

#[gpui_kit::test]
fn install_flow_shows_digest_id_version_and_every_permission(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let plugin = install_fixture(&runtime, &harness, "example.captions");
    let path = installed_package_path(&harness, &plugin);
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle);
    pump(&runtime, &mut window, 2);
    open_install_dialog(&runtime, &mut window, &view, path);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-install"));
    window.update(|window, _cx| {
        assert!(window.try_find("plugin-install-copy-digest").is_some());
        assert!(window.try_find("plugin-install-primary").is_some());
        assert!(window.try_find("plugin-install-cancel").is_some());
        for permission in [
            "network_origin:https://captions.example.com",
            "node_read",
            "node_status",
        ] {
            assert!(window.try_find(permission_element_id(permission)).is_some());
        }
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn cancelling_the_permission_dialog_installs_nothing_and_restores_focus(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let plugin = install_fixture(&runtime, &harness, "example.captions");
    let path = installed_package_path(&harness, &plugin);
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle.clone());
    pump(&runtime, &mut window, 2);
    open_install_dialog(&runtime, &mut window, &view, path);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-install"));
    cancel_dialog(&mut window, "plugin-install");
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-install"
    ));
    let count = handle
        .plugin_inventory()
        .expect("plugin inventory")
        .plugins()
        .len();
    assert_eq!(count, 1);
    assert!(window.update(|window, cx| window.focused(cx).is_some()));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn uninstall_confirmation_names_the_plugin_and_cancel_keeps_it(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle.clone());
    pump(&runtime, &mut window, 2);
    window.update(|window, cx| {
        view.update(cx, |view, cx| view.snapshot_open_uninstall(window, cx))
            .expect("uninstall dialog");
    });
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-uninstall"));
    cancel_dialog(&mut window, "plugin-uninstall");
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-uninstall"
    ));
    let count = handle
        .plugin_inventory()
        .expect("plugin inventory")
        .plugins()
        .len();
    assert_eq!(count, 1);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn deleting_local_data_requires_the_second_confirmation(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle.clone());
    pump(&runtime, &mut window, 2);
    window.update(|window, cx| {
        view.update(cx, |view, cx| view.snapshot_open_uninstall(window, cx))
            .expect("uninstall dialog");
    });
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-uninstall"));
    assert!(open_delete_data_confirmation(&runtime, &mut window));
    pump(&runtime, &mut window, 2);
    cancel_dialog(&mut window, "plugin-delete-data");
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-delete-data"
    ));
    assert_eq!(
        handle
            .plugin_inventory()
            .expect("plugin inventory")
            .plugins()
            .len(),
        1
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn settings_ready(
    runtime: &tokio::runtime::Runtime,
    window: &mut VisualTestContext,
    shell: &Entity<SettingsShell>,
) -> bool {
    for _ in 0..100 {
        if window.update(|_, cx| shell.read(cx).snapshot_plugin_settings_ready(cx)) {
            return true;
        }
        pump(runtime, window, 1);
    }
    false
}

#[gpui_kit::test]
fn settings_row_configure_opens_the_plugin_detail_and_back_restores_focus(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, mut window) = open_settings(cx, handle, settings);
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.preferences", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    window.update(|window, cx| window.render_frame(cx));
    let back = ElementId::NamedChild(
        Arc::new(ElementId::Name("settings.section.plugins".into())),
        "back".into(),
    );
    window.update(|window, cx| window.click(back, cx));
    pump(&runtime, &mut window, 5);
    assert!(!window.update(|_, cx| shell.read(cx).snapshot_plugin_settings_ready(cx)));
    assert!(window.update(|window, cx| window.focused(cx).is_some()));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn legacy_entry_is_read_only_and_explains_the_incompatibility(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let nodes = harness.data_directory().join("nodes");
    std::fs::create_dir_all(&nodes).expect("legacy nodes directory");
    std::fs::write(nodes.join("legacy.umd.js"), "export default {};").expect("legacy plugin");
    let handle = harness.handle();
    let (_, mut window) = open_plugins_view(cx, handle);
    pump(&runtime, &mut window, 20);
    window.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find_all_by_label("Open migration guide").len(), 1);
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn upgrade_with_changed_digest_warns_before_install(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let plugin = install_fixture(&runtime, &harness, "example.captions");
    let path = installed_package_path(&harness, &plugin);
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle);
    pump(&runtime, &mut window, 2);
    open_install_dialog(&runtime, &mut window, &view, path);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-install"));
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("plugin-install-upgrade").is_some());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn cancelling_uninstall_does_not_call_the_host(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle.clone());
    pump(&runtime, &mut window, 2);
    window.update(|window, cx| {
        view.update(cx, |view, cx| view.snapshot_open_uninstall(window, cx))
            .expect("uninstall dialog");
    });
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-uninstall"));
    cancel_dialog(&mut window, "plugin-uninstall");
    pump(&runtime, &mut window, 5);
    assert_eq!(
        handle
            .plugin_inventory()
            .expect("plugin inventory")
            .plugins()
            .len(),
        1
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn cancelling_the_delete_data_dialog_keeps_the_local_data(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle.clone());
    pump(&runtime, &mut window, 2);
    window.update(|window, cx| {
        view.update(cx, |view, cx| view.snapshot_open_delete_data(window, cx))
            .expect("delete data dialog");
    });
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-delete-data"));
    pump(&runtime, &mut window, 2);
    cancel_dialog(&mut window, "plugin-delete-data");
    pump(&runtime, &mut window, 5);
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-delete-data"
    ));
    assert_eq!(
        handle
            .plugin_inventory()
            .expect("plugin inventory")
            .plugins()
            .len(),
        1
    );
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn plugin_settings_page_shows_busy_copy_and_reloads_when_action_ends(cx: &mut TestAppContext) {
    install_theme(cx);
    let (runtime, harness) = start_app();
    let installed = install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, _state, mut window) = open_settings_with_state(cx, handle.clone(), settings);
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.preferences", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    let plugin = installed.plugin().clone();
    let tree_id = ui::plugin_ui::node_element_id(
        &plugin,
        &app::UiId::parse("preferences.templates.list").expect("list id"),
    );
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(tree_id.clone()).is_some());
    });
    let canvas = app::WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
    let node = app::SymbolId::parse("plugin_action").expect("node");
    handle
        .test_reserve_running_action(installed.plugin(), installed.generation(), &canvas, &node)
        .expect("reserve running action");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let busy = window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("settings-plugin-busy").is_some()
        });
        if busy {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "busy copy never appeared");
        pump(&runtime, &mut window, 1);
    }
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("settings-plugin-busy").is_some());
        assert!(window.try_find(tree_id.clone()).is_none());
    });
    handle
        .test_release_running_action(installed.plugin(), &canvas, &node)
        .expect("release running action");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let reloaded = window.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("settings-plugin-busy").is_none()
                && window.try_find(tree_id.clone()).is_some()
        });
        if reloaded {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "settings page never reloaded");
        pump(&runtime, &mut window, 1);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn locale_change_reloads_resolved_plugin_labels(cx: &mut TestAppContext) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, state, mut window) = open_settings_with_state(cx, handle, settings);
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.preferences", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    rust_i18n::set_locale("zh-CN");
    state.update(cx, |_, cx| cx.emit(AppStateEvent::SettingsChanged));
    assert!(settings_ready(&runtime, &mut window, &shell));
    window.update(|window, cx| window.render_frame(cx));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

fn assistant_switch_id(plugin: &str, kind: &str) -> ElementId {
    ElementId::NamedChild(
        Arc::new(ElementId::NamedChild(
            Arc::new(ElementId::Name("settings-plugin-assistant".into())),
            plugin.to_owned().into(),
        )),
        kind.to_owned().into(),
    )
}

#[gpui_kit::test]
fn assistant_section_shows_declared_switches_with_replace_all_off_and_hook_running(
    cx: &mut TestAppContext,
) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    install_fixture(&runtime, &harness, "example.preferences");
    install_fixture(&runtime, &harness, "example.assistant");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, _state, mut window) =
        open_settings_with_state(cx, handle, settings);
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.assistant", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("settings-plugin-assistant").is_some());
        assert!(window
            .try_find("settings-plugin-assistant-hook-status-example.assistant")
            .is_some());
        for kind in [
            "skills",
            "teams",
            "sections",
            "replace-all",
            "tools",
            "commands",
            "before-turn",
            "after-assistant",
        ] {
            assert!(
                window
                    .try_find(assistant_switch_id("example.assistant", kind))
                    .is_some(),
                "missing assistant switch {kind}"
            );
        }
        assert_eq!(
            window
                .try_find(assistant_switch_id("example.assistant", "replace-all"))
                .and_then(|switch| switch.checked()),
            Some(false)
        );
        assert_eq!(
            window
                .try_find(assistant_switch_id("example.assistant", "sections"))
                .and_then(|switch| switch.checked()),
            Some(true)
        );
    });
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.preferences", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("settings-plugin-assistant").is_none());
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn replace_all_conflict_note_refreshes_when_assistant_state_changes(
    cx: &mut TestAppContext,
) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    let first = install_fixture(&runtime, &harness, "example.assistant");
    let second = install_fixture(&runtime, &harness, "example.assistant-two");
    let handle = harness.handle();
    runtime
        .block_on(handle.set_plugin_assistant_contribution(
            first.plugin(),
            AssistantContribution::ReplaceAll,
            true,
        ))
        .expect("enable first replace all");
    runtime
        .block_on(handle.set_plugin_assistant_contribution(
            second.plugin(),
            AssistantContribution::ReplaceAll,
            true,
        ))
        .expect("enable second replace all");
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, _state, mut window) =
        open_settings_with_state(cx, handle.clone(), settings);
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.assistant-two", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find("settings-plugin-assistant-replace-conflict")
            .is_some());
    });
    runtime
        .block_on(handle.set_plugin_assistant_contribution(
            first.plugin(),
            AssistantContribution::ReplaceAll,
            false,
        ))
        .expect("disable first replace all");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let cleared = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .try_find("settings-plugin-assistant-replace-conflict")
                .is_none()
        });
        if cleared {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "conflict note did not refresh after assistant state changed"
        );
        pump(&runtime, &mut window, 1);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn assistant_order_moves_and_persists_through_the_host(cx: &mut TestAppContext) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    let first = install_fixture(&runtime, &harness, "example.assistant");
    let second = install_fixture(&runtime, &harness, "example.assistant-two");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (_shell, _state, mut window) =
        open_settings_with_state(cx, handle.clone(), settings);
    pump(&runtime, &mut window, 10);
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find("settings-plugins-assistant-order")
            .is_some());
    });
    assert_eq!(
        handle.plugin_assistant_order().expect("order"),
        vec![first.plugin().clone(), second.plugin().clone()]
    );
    let down_id = format!(
        "settings-plugins-assistant-order-down-{}",
        first.plugin().as_str()
    );
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(down_id.clone(), cx);
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if handle.plugin_assistant_order().expect("order")
            == vec![second.plugin().clone(), first.plugin().clone()]
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "assistant order did not persist"
        );
        pump(&runtime, &mut window, 1);
    }
    pump(&runtime, &mut window, 5);
    let up_id = format!(
        "settings-plugins-assistant-order-up-{}",
        first.plugin().as_str()
    );
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(up_id.clone(), cx);
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if handle.plugin_assistant_order().expect("order")
            == vec![first.plugin().clone(), second.plugin().clone()]
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "assistant order did not move back"
        );
        pump(&runtime, &mut window, 1);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn contribution_confirmation_answers_once_and_denies_on_close(cx: &mut TestAppContext) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    let handle = harness.handle();
    let (_view, mut window) = open_plugins_view(cx, handle);
    pump(&runtime, &mut window, 5);
    let answers: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let recorded = answers.clone();
    let on_answer: Rc<dyn Fn(bool, &mut Window, &mut gpui_kit::App)> = Rc::new(
        move |approved: bool, _: &mut Window, _: &mut gpui_kit::App| {
            recorded.borrow_mut().push(approved);
        },
    );
    let kinds = vec![
        AssistantContribution::ReplaceAll,
        AssistantContribution::Tools,
    ];
    window.update(|window, cx| {
        ui::plugin_ui::show_plugin_contribution_confirmation(
            SharedString::from("Prompt Kit"),
            kinds.clone(),
            on_answer.clone(),
            window,
            cx,
        );
    });
    assert!(wait_for_dialog(
        &runtime,
        &mut window,
        "plugin-contribution-confirm"
    ));
    window.update(|window, cx| {
        window.click("plugin-contribution-confirm-primary", cx);
    });
    pump(&runtime, &mut window, 10);
    assert_eq!(*answers.borrow(), vec![true]);
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-contribution-confirm"
    ));
    assert_eq!(*answers.borrow(), vec![true]);
    window.update(|window, cx| {
        ui::plugin_ui::show_plugin_contribution_confirmation(
            SharedString::from("Prompt Kit"),
            kinds,
            on_answer,
            window,
            cx,
        );
    });
    assert!(wait_for_dialog(
        &runtime,
        &mut window,
        "plugin-contribution-confirm"
    ));
    cancel_dialog(&mut window, "plugin-contribution-confirm");
    pump(&runtime, &mut window, 10);
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-contribution-confirm"
    ));
    assert_eq!(*answers.borrow(), vec![true, false]);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn enabling_replace_all_requires_permission_confirmation(cx: &mut TestAppContext) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    let plugin = install_fixture(&runtime, &harness, "example.assistant");
    let handle = harness.handle();
    let settings = runtime.block_on(handle.settings()).expect("settings");
    let (shell, _state, mut window) =
        open_settings_with_state(cx, handle.clone(), settings);
    window.update(|window, cx| {
        shell
            .update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings("example.assistant", window, cx)
            })
            .expect("open plugin settings");
    });
    assert!(settings_ready(&runtime, &mut window, &shell));
    let replace_all_enabled = || {
        handle
            .plugin_assistant_view(plugin.plugin())
            .expect("assistant view")
            .contributions()
            .iter()
            .any(|state| {
                state.kind() == AssistantContribution::ReplaceAll && state.enabled()
            })
    };
    let switch_id = assistant_switch_id("example.assistant", "replace-all");
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(switch_id.clone(), cx);
    });
    assert!(wait_for_dialog(
        &runtime,
        &mut window,
        "plugin-assistant-replace-confirm"
    ));
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window
            .try_find(permission_element_id("assistant_prompt_replace"))
            .is_some());
    });
    assert!(!replace_all_enabled());
    cancel_dialog(&mut window, "plugin-assistant-replace-confirm");
    pump(&runtime, &mut window, 10);
    assert!(wait_for_dialog_closed(
        &runtime,
        &mut window,
        "plugin-assistant-replace-confirm"
    ));
    assert!(!replace_all_enabled());
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(switch_id, cx);
    });
    assert!(wait_for_dialog(
        &runtime,
        &mut window,
        "plugin-assistant-replace-confirm"
    ));
    window.update(|window, cx| {
        window.click("plugin-assistant-replace-confirm-primary", cx);
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if replace_all_enabled() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "replace all did not turn on after confirmation"
        );
        pump(&runtime, &mut window, 1);
    }
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[gpui_kit::test]
fn assistant_install_confirmation_lists_permissions_skills_teams_and_network_notice(
    cx: &mut TestAppContext,
) {
    install_theme(cx);
    let _locale = scope_locale(LocalePreference::En, None);
    let (runtime, harness) = start_app();
    let bytes = TestAppHarness::plugin_fixture_package("example.assistant")
        .expect("assistant package");
    let path = harness.data_directory().join("assistant-install-test.ofplugin");
    std::fs::write(&path, bytes).expect("write assistant package");
    let handle = harness.handle();
    let (view, mut window) = open_plugins_view(cx, handle);
    pump(&runtime, &mut window, 2);
    open_install_dialog(&runtime, &mut window, &view, path);
    assert!(wait_for_dialog(&runtime, &mut window, "plugin-install"));
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("plugin-install-assistant-network").is_some());
        assert!(window.try_find("plugin-install-skill-prompt-review").is_some());
        assert!(window.try_find("plugin-install-team-rewrite-crew").is_some());
        for permission in [
            "assistant_prompt",
            "assistant_prompt_replace",
            "assistant_input",
            "assistant_observe",
            "assistant_tools",
            "assistant_commands",
        ] {
            assert!(window
                .try_find(permission_element_id(permission))
                .is_some());
        }
    });
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
