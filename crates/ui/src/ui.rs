pub mod agent;
pub mod assets;
pub mod bench_fixtures;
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
use gpui_kit::{AppContext, SharedString, TitlebarOptions, WindowOptions, px, size};

rust_i18n::i18n!("locales", fallback = "en");

pub fn run(args: CliArgs) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            logging::error!(kind = "runtime", "failed to build tokio runtime");
            return ExitCode::from(1);
        }
    };
    let single = match shell::single_instance::acquire(&args) {
        Ok(single) => single.map(|single| single.receiver),
        Err(message) => {
            logging::error!(reason = %message, "single instance startup failed");
            return ExitCode::from(1);
        }
    };
    if single.is_none() {
        return ExitCode::SUCCESS;
    }
    let paths = match StoragePaths::resolve(args.data_dir.clone()) {
        Ok(paths) => paths,
        Err(error) => {
            logging::error!(error.code = %error.code(), "failed to resolve storage paths");
            return ExitCode::from(1);
        }
    };
    let mut log_config = LogConfig::new(paths.logs(), env!("CARGO_PKG_VERSION"));
    if let Some(level) = args.log_level.as_deref() {
        log_config = log_config.with_filter(level);
    }
    let config = AppConfig::new(
        paths.data().to_path_buf(),
        paths.installation().to_path_buf(),
        log_config,
    )
    .with_runtime(runtime.handle().clone());
    state::runtime::install(runtime.handle().clone());
    let clip_staging_root = paths.data().join("semantic-media").join("clips");
    if let Err(error) = std::fs::create_dir_all(&clip_staging_root) {
        logging::warn!(
            error = %error,
            "semantic clip staging directory unavailable"
        );
    }
    let (bridge, _receiver) = platform::UiPortBridge::new();
    let bridge = Arc::new(bridge);
    let ports = platform::build_platform_ports(Arc::clone(&bridge), clip_staging_root);
    let mut app = match runtime.block_on(App::start(config, ports)) {
        Ok(app) => app,
        Err(error) => {
            logging::error!(error.code = %error.code(), "failed to start application");
            return ExitCode::from(1);
        }
    };
    let handle = app.handle();
    shell::menu_and_window::enqueue_protocol_urls(args.protocol_urls.clone());
    let initial_settings = match runtime.block_on(handle.settings()) {
        Ok(settings) => Some(settings),
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                error.id = %error.id(),
                "settings unavailable before first frame"
            );
            None
        }
    };
    let workspace_argument = args.workspace.clone();
    logging::info!(
        has_workspace_arg = args.workspace.is_some(),
        protocol_url_count = args.protocol_urls.len(),
        "ui startup"
    );
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_action(|_: &shell::menu_and_window::QuitApplication, cx| cx.quit());
            let handle_for_state = handle.clone();
            let app_state = cx.new(move |cx| state::AppState::new(handle_for_state, cx));
            let handle_for_prefs = handle.clone();
            let prefs =
                cx.new(move |cx| state::UiPreferences::new(handle_for_prefs, initial_settings, cx));
            let errors = cx.new(state::ErrorCenter::new);
            state::ErrorCenter::install_global(errors.clone(), cx);
            shell::menu_and_window::sync_keymap_and_menus(cx);
            let app_state_for_shell = app_state.clone();
            let prefs_for_shell = prefs.clone();
            let errors_for_shell = errors.clone();
            let displays = cx
                .displays()
                .iter()
                .map(|display| display.bounds())
                .collect::<Vec<_>>();
            let bounds = shell::menu_and_window::clamp_window_bounds(
                prefs_for_shell.read(cx).window().clone(),
                &displays,
            );
            let options = WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::new_static("Openflow")),
                    ..TitlebarOptions::default()
                }),
                window_min_size: Some(size(px(960.0), px(700.0))),
                app_id: Some("openflow".to_owned()),
                icon: assets::window_icon(),
                ..WindowOptions::default()
            };
            if gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| {
                    shell::root::AppShell::new(
                        app_state_for_shell,
                        prefs_for_shell,
                        errors_for_shell,
                        single,
                        workspace_argument,
                        window,
                        cx,
                    )
                })
            })
            .is_err()
            {
                logging::error!("failed to open main window");
            }
        });
    match runtime.block_on(app.shutdown()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            logging::error!(error.code = %error.code(), "application shutdown failed");
            ExitCode::from(1)
        }
    }
}
