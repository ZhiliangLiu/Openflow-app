pub mod agent;
pub mod assets;
pub mod bench_fixtures;
pub mod builtin_names;
pub mod canvas;
pub mod cli;
pub mod design;
pub mod document;
pub mod format;
pub mod home;
pub mod i18n;
pub mod layout;
pub mod live_frame;
pub mod motion;
pub mod perf;
pub mod platform;
pub mod plugin_ui;
pub mod settings;
pub mod shell;
pub mod snapshot;
pub mod state;
pub mod workspace;

use std::process::ExitCode;
use std::sync::Arc;

use app::{App, AppConfig, LogConfig, StoragePaths};
use cli::CliArgs;
use gpui_kit::{AppContext, SharedString, TaskExt as _, TitlebarOptions, WindowOptions, px, size};

rust_i18n::i18n!("locales", fallback = "en");

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "ui.runtime_build_failed",
    "ui.single_instance_failed",
    "ui.storage_paths_failed",
    "ui.app_start_failed",
    "ui.app_shutdown_failed",
    "ui.settings_unavailable",
    "ui.startup",
    "ui.perf_frame_budget_exceeded",
    "ui.logs_page_failed",
    "ui.logs_table_update_failed",
    "ui.logs_query_failed",
    "ui.logs_export_failed",
    "ui.logs_export_dialog_unavailable",
    "rich_text.rollback_failed",
])
.with_numeric_fields(&["p95_ms", "p99_ms", "max_ms", "protocol_url_count"]);

pub fn run(args: CliArgs) -> ExitCode {
    let startup_started = std::time::Instant::now();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            logging::error!(
                kind = "runtime",
                error.code = "ui.runtime_build_failed",
                "ui.runtime_build_failed"
            );
            return ExitCode::from(1);
        }
    };
    let single = match shell::single_instance::acquire(&args) {
        Ok(single) => single.map(|single| single.receiver),
        Err(_) => {
            logging::error!(
                error.code = "ui.single_instance_failed",
                "ui.single_instance_failed"
            );
            return ExitCode::from(1);
        }
    };
    if single.is_none() {
        return ExitCode::SUCCESS;
    }
    let paths = match StoragePaths::resolve(args.data_dir.clone()) {
        Ok(paths) => paths,
        Err(error) => {
            logging::log_app_error!(error, error, "ui.storage_paths_failed");
            return ExitCode::from(1);
        }
    };
    let mut log_config = LogConfig::new(paths.logs(), env!("CARGO_PKG_VERSION"));
    if let Some(level) = args.log_level.as_deref() {
        log_config = log_config.with_filter(level);
    }
    log_config = log_config
        .with_events(LOG_EVENTS)
        .with_events(canvas::perf::LOG_EVENTS);
    let config = AppConfig::new(
        paths.data().to_path_buf(),
        paths.installation().to_path_buf(),
        log_config,
    )
    .with_runtime(runtime.handle().clone());
    state::runtime::install(runtime.handle().clone());
    let (bridge, _receiver) = platform::UiPortBridge::new();
    let bridge = Arc::new(bridge);
    let ports = platform::build_platform_ports(Arc::clone(&bridge));
    let mut app = match runtime.block_on(App::start(config, ports)) {
        Ok(app) => app,
        Err(error) => {
            logging::log_app_error!(error, error, "ui.app_start_failed");
            return ExitCode::from(1);
        }
    };
    let handle = app.handle();
    shell::menu_and_window::enqueue_protocol_urls(args.protocol_urls.clone());
    let initial_settings = match runtime.block_on(handle.settings()) {
        Ok(settings) => Some(settings),
        Err(error) => {
            logging::log_app_error!(warn, error, "ui.settings_unavailable");
            None
        }
    };
    let workspace_argument = args.workspace.clone();
    logging::info!(
        has_workspace_arg = args.workspace.is_some(),
        protocol_url_count = args.protocol_urls.len() as u64,
        duration_ms = startup_started.elapsed().as_millis() as u64,
        "ui.startup"
    );
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_action(|_: &shell::menu_and_window::QuitApplication, cx| cx.quit());
            let handle_for_state = handle.clone();
            let app_state = cx.new(move |cx| state::AppState::new(handle_for_state, cx));
            let handle_for_prefs = handle.clone();
            let bridge_for_prefs = Arc::clone(&bridge);
            let prefs = cx.new(move |cx| {
                let mut prefs = state::UiPreferences::new(handle_for_prefs, initial_settings, cx);
                prefs.attach_port_bridge(bridge_for_prefs);
                prefs
            });
            let errors = cx.new(state::ErrorCenter::new);
            state::ErrorCenter::install_global(errors.clone(), cx);
            shell::menu_and_window::sync_keymap_and_menus(cx);
            let app_state_for_shell = app_state.clone();
            let prefs_for_shell = prefs.clone();
            let errors_for_shell = errors.clone();
            let bridge_for_shell = Arc::clone(&bridge);
            let displays = cx
                .displays()
                .iter()
                .map(|display| display.bounds())
                .collect::<Vec<_>>();
            let saved_window = prefs_for_shell.read(cx).window().clone();
            let fullscreen = saved_window.fullscreen;
            let bounds = shell::menu_and_window::clamp_window_bounds(saved_window, &displays);
            let window_bounds = if fullscreen {
                gpui_kit::WindowBounds::Fullscreen(bounds)
            } else {
                gpui_kit::WindowBounds::Windowed(bounds)
            };
            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::new_static("Openflow")),
                    ..TitlebarOptions::default()
                }),
                window_min_size: Some(size(px(960.0), px(700.0))),
                app_id: Some("openflow".to_owned()),
                icon: assets::window_icon(),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| {
                    let mut shell = shell::root::AppShell::new(
                        app_state_for_shell,
                        prefs_for_shell,
                        errors_for_shell,
                        single,
                        workspace_argument,
                        window,
                        cx,
                    );
                    shell.attach_port_bridge(bridge_for_shell, window);
                    shell
                })
            })
            .detach_and_log_err(cx);
        });
    match runtime.block_on(app.shutdown()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            logging::log_app_error!(error, error, "ui.app_shutdown_failed");
            ExitCode::from(1)
        }
    }
}
