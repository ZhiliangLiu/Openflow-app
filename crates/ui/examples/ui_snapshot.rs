use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::test_support::TestAppHarness;
use app::{
    AppError, AppHandle, CanvasCommand, NewConnection, NewProject, NodeId, Point, Viewport,
    WorkspacePath,
};
use gpui_kit::{
    AnyWindowHandle, AppContext, AsyncApp, Bounds, Entity, Modifiers, MouseMoveEvent,
    PlatformInput, SharedString, TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};
use serde_json::json;
use theme::{AppearanceMode, ResolvedMode};
use ui::assets::{AppAssets, window_icon};
use ui::i18n::LocalePreference;
use ui::shell::menu_and_window::{QuitApplication, sync_keymap_and_menus};
use ui::shell::root::{AppShell, Route, SettingsSection};
use ui::state::{AppState, ErrorCenter, UiPreferences};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const FRAME_STEP_DELAY: Duration = Duration::from_millis(16);
const INITIAL_SETTLE_DELAY: Duration = Duration::from_millis(150);
const ROUTE_SETTLE_DELAY: Duration = Duration::from_millis(120);
const INITIAL_FRAMES: usize = 3;
const PRE_SETTLE_FRAMES: usize = 2;
const POST_SETTLE_FRAMES: usize = 3;

const SAMPLE_PROJECT_DIRECTORY: &str = "openflow-sample";
const SAMPLE_PROJECT_NAME: &str = "Night Courier";
const SAMPLE_CANVAS_FILE: &str = "画布1.json";
const SAMPLE_DOCUMENT_FILE: &str = "script.md";
const SAMPLE_DOCUMENT_CONTENT: &str = "# Night Courier Storyboard\n\n## Scene 1: Rooftop Exchange\n\nRain reflects neon signage across the concrete roof. Two couriers meet beside the ventilation shaft and trade a glowing amber canister.\n\n## Shot List\n\n1. Wide establishing view of the rain-slicked skyline.\n2. Slow dolly push toward the exchange at eye level.\n3. Close-up on the canister pulsing against the wet pavement.\n";

const NODE_STORY_ID: &str = "node-story";
const NODE_SCRIPT_ID: &str = "node-script";
const NODE_CONCEPT_ID: &str = "node-concept";
const NODE_VIDEO_ID: &str = "node-video";
const NODE_AUDIO_ID: &str = "node-audio";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RouteSpec {
    route: Route,
    slug: &'static str,
    aliases: &'static [&'static str],
}

const ROUTE_SPECS: &[RouteSpec] = &[
    RouteSpec {
        route: Route::Welcome,
        slug: "welcome",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Home,
        slug: "home",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Projects,
        slug: "projects",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Assets,
        slug: "assets",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Plugins,
        slug: "plugins",
        aliases: &[],
    },
    RouteSpec {
        route: Route::TrumanMap,
        slug: "truman-map",
        aliases: &["trumanmap"],
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "workspace",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::General),
        slug: "settings-general",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::TextModels),
        slug: "settings-text-models",
        aliases: &["settings-textmodels"],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::MediaModels),
        slug: "settings-media-models",
        aliases: &["settings-mediamodels"],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Appearance),
        slug: "settings-appearance",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Personalization),
        slug: "settings-personalization",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Connectors),
        slug: "settings-connectors",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugins",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Developer),
        slug: "settings-developer",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Logs),
        slug: "settings-logs",
        aliases: &[],
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::About),
        slug: "settings-about",
        aliases: &[],
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct SnapshotOptions {
    output_directory: PathBuf,
    routes: Vec<Route>,
    modes: Vec<ResolvedMode>,
    locale: LocalePreference,
}

fn default_routes() -> Vec<Route> {
    ROUTE_SPECS.iter().map(|spec| spec.route).collect()
}

fn default_modes() -> Vec<ResolvedMode> {
    vec![ResolvedMode::Light, ResolvedMode::Dark]
}

fn mode_slug(mode: ResolvedMode) -> &'static str {
    match mode {
        ResolvedMode::Light => "light",
        ResolvedMode::Dark => "dark",
    }
}

fn locale_slug(locale: LocalePreference) -> &'static str {
    match locale {
        LocalePreference::En => "en",
        LocalePreference::ZhCn | LocalePreference::System => "zh-CN",
    }
}

fn appearance_for_mode(mode: ResolvedMode) -> AppearanceMode {
    match mode {
        ResolvedMode::Light => AppearanceMode::Light,
        ResolvedMode::Dark => AppearanceMode::Dark,
    }
}

fn settings_section_slug(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => "general",
        SettingsSection::TextModels => "text-models",
        SettingsSection::MediaModels => "media-models",
        SettingsSection::Appearance => "appearance",
        SettingsSection::Personalization => "personalization",
        SettingsSection::Connectors => "connectors",
        SettingsSection::Plugins => "plugins",
        SettingsSection::Developer => "developer",
        SettingsSection::Logs => "logs",
        SettingsSection::About => "about",
    }
}

fn route_slug(route: Route) -> String {
    match route {
        Route::Welcome => "welcome".to_owned(),
        Route::Home => "home".to_owned(),
        Route::Projects => "projects".to_owned(),
        Route::Assets => "assets".to_owned(),
        Route::Plugins => "plugins".to_owned(),
        Route::TrumanMap => "truman-map".to_owned(),
        Route::Workspace => "workspace".to_owned(),
        Route::Settings(section) => format!("settings-{}", settings_section_slug(section)),
    }
}

fn snapshot_output_path(
    output_directory: &Path,
    locale: LocalePreference,
    mode: ResolvedMode,
    route: Route,
) -> PathBuf {
    output_directory
        .join(locale_slug(locale))
        .join(mode_slug(mode))
        .join(format!("{}.png", route_slug(route)))
}

fn normalize_token(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .replace(['_', '/', ':'], "-")
}

fn parse_route_token(token: &str) -> Result<Vec<Route>, String> {
    let normalized = normalize_token(token);
    if normalized == "settings" {
        return Ok(SettingsSection::ALL
            .into_iter()
            .map(Route::Settings)
            .collect());
    }
    if let Some(spec) = ROUTE_SPECS
        .iter()
        .find(|spec| spec.slug == normalized || spec.aliases.contains(&normalized.as_str()))
    {
        return Ok(vec![spec.route]);
    }
    Err(format!("unknown route: {token}"))
}

fn parse_routes(value: &str) -> Result<Vec<Route>, String> {
    let mut routes = Vec::new();
    for item in value.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        for route in parse_route_token(trimmed)? {
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
    }
    if routes.is_empty() {
        return Err("--routes requires at least one route".to_owned());
    }
    Ok(routes)
}

fn parse_modes(value: &str) -> Result<Vec<ResolvedMode>, String> {
    let mut modes = Vec::new();
    for item in value.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mode = match trimmed.to_ascii_lowercase().as_str() {
            "light" => ResolvedMode::Light,
            "dark" => ResolvedMode::Dark,
            _ => return Err(format!("unknown mode: {trimmed}")),
        };
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    if modes.is_empty() {
        return Err("--modes requires at least one mode".to_owned());
    }
    Ok(modes)
}

fn parse_locale(value: &str) -> Result<LocalePreference, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "en" => Ok(LocalePreference::En),
        "zh-cn" => Ok(LocalePreference::ZhCn),
        _ => Err(format!(
            "unsupported locale: {value} (expected en or zh-CN)"
        )),
    }
}

fn next_flag_value<I>(flag: &str, inline: Option<&str>, arguments: &mut I) -> Result<String, String>
where
    I: Iterator<Item = String>,
{
    if let Some(value) = inline {
        if value.is_empty() {
            return Err(format!("missing value for {flag}"));
        }
        return Ok(value.to_owned());
    }
    arguments
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_arguments<I>(arguments: I) -> Result<SnapshotOptions, String>
where
    I: IntoIterator<Item = String>,
{
    let mut output_directory: Option<PathBuf> = None;
    let mut routes: Option<Vec<Route>> = None;
    let mut modes: Option<Vec<ResolvedMode>> = None;
    let mut locale = LocalePreference::ZhCn;
    let mut iterator = arguments.into_iter();
    while let Some(argument) = iterator.next() {
        let (flag, inline) = match argument.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (argument.as_str(), None),
        };
        match flag {
            "--out" => {
                let value = next_flag_value("--out", inline, &mut iterator)?;
                output_directory = Some(PathBuf::from(value));
            }
            "--routes" => {
                let value = next_flag_value("--routes", inline, &mut iterator)?;
                routes = Some(parse_routes(&value)?);
            }
            "--modes" => {
                let value = next_flag_value("--modes", inline, &mut iterator)?;
                modes = Some(parse_modes(&value)?);
            }
            "--locale" => {
                let value = next_flag_value("--locale", inline, &mut iterator)?;
                locale = parse_locale(&value)?;
            }
            _ => return Err(format!("unknown argument: {argument}")),
        }
    }
    let output_directory =
        output_directory.ok_or_else(|| "missing required --out <dir> argument".to_owned())?;
    Ok(SnapshotOptions {
        output_directory,
        routes: routes.unwrap_or_else(default_routes),
        modes: modes.unwrap_or_else(default_modes),
        locale,
    })
}

fn build_sample_nodes() -> Result<Vec<CanvasCommand>, AppError> {
    Ok(vec![
        CanvasCommand::AddNode {
            id: Some(NodeId::parse(NODE_STORY_ID)?),
            node_type: "remote-textNode".to_owned(),
            position: Point::new(60.0, 120.0)?,
            data: json!({
                "label": "故事大纲",
                "textSnapshot": "午夜雨后的霓虹天台，两名信使在通风井旁交接发光的琥珀色容器。"
            }),
            parent: None,
        },
        CanvasCommand::AddNode {
            id: Some(NodeId::parse(NODE_SCRIPT_ID)?),
            node_type: "remote-llmNode".to_owned(),
            position: Point::new(430.0, 120.0)?,
            data: json!({
                "label": "分镜拆解",
                "textSnapshot": "镜头 1：俯拍雨夜天际线全景。镜头 2：平视推进至天台交接现场。镜头 3：发光容器特写。"
            }),
            parent: None,
        },
        CanvasCommand::AddNode {
            id: Some(NodeId::parse(NODE_CONCEPT_ID)?),
            node_type: "remote-imageGenerationNode".to_owned(),
            position: Point::new(800.0, 80.0)?,
            data: json!({
                "label": "概念帧生成",
                "prompt": "雨夜赛博朋克天台，湿润地面霓虹倒影，暖琥珀色逆光，35mm 电影质感"
            }),
            parent: None,
        },
        CanvasCommand::AddNode {
            id: Some(NodeId::parse(NODE_VIDEO_ID)?),
            node_type: "remote-videoGenerationNode".to_owned(),
            position: Point::new(800.0, 440.0)?,
            data: json!({
                "label": "开场镜头生成",
                "prompt": "缓慢前推镜头，雨夜天台上两个剪影完成交接，5 秒 24fps"
            }),
            parent: None,
        },
        CanvasCommand::AddNode {
            id: Some(NodeId::parse(NODE_AUDIO_ID)?),
            node_type: "remote-audioGenerationNode".to_owned(),
            position: Point::new(430.0, 440.0)?,
            data: json!({
                "label": "环境配乐",
                "prompt": "远处细雨声、低频城市环境音与克制的模拟合成器铺底"
            }),
            parent: None,
        },
    ])
}

fn build_sample_connections() -> Result<CanvasCommand, AppError> {
    let story_id = NodeId::parse(NODE_STORY_ID)?;
    let script_id = NodeId::parse(NODE_SCRIPT_ID)?;
    let concept_id = NodeId::parse(NODE_CONCEPT_ID)?;
    let video_id = NodeId::parse(NODE_VIDEO_ID)?;
    let audio_id = NodeId::parse(NODE_AUDIO_ID)?;
    Ok(CanvasCommand::Connect {
        connections: vec![
            NewConnection::new(
                story_id,
                "output".to_owned(),
                script_id.clone(),
                "input".to_owned(),
            )?,
            NewConnection::new(
                script_id.clone(),
                "output".to_owned(),
                concept_id.clone(),
                "input".to_owned(),
            )?,
            NewConnection::new(
                concept_id,
                "output".to_owned(),
                video_id,
                "input".to_owned(),
            )?,
            NewConnection::new(script_id, "output".to_owned(), audio_id, "input".to_owned())?,
        ],
    })
}

fn build_sample_canvas_commands() -> Result<Vec<CanvasCommand>, AppError> {
    let mut commands = build_sample_nodes()?;
    commands.push(build_sample_connections()?);
    commands.push(CanvasCommand::SetViewport {
        viewport: Viewport::new(20.0, 60.0, 0.56)?,
    });
    Ok(commands)
}

async fn write_sample_document(handle: &AppHandle) -> Result<(), AppError> {
    let document_path = WorkspacePath::parse(SAMPLE_DOCUMENT_FILE)?;
    handle
        .write_project_file(&document_path, SAMPLE_DOCUMENT_CONTENT, None)
        .await?;
    Ok(())
}

async fn populate_sample_canvas(handle: &AppHandle) -> Result<(), AppError> {
    let canvas_path = WorkspacePath::parse(SAMPLE_CANVAS_FILE)?;
    let canvas_view = handle.open_canvas(&canvas_path).await?;
    let canvas_id = *canvas_view.id();
    let commands = build_sample_canvas_commands()?;
    handle
        .apply_canvas(&canvas_id, CanvasCommand::Batch { commands })
        .await?;
    handle.save_canvas(&canvas_id, None).await?;
    Ok(())
}

async fn prepare_sample_project(handle: &AppHandle, directory: &Path) -> Result<(), AppError> {
    handle
        .create_project(NewProject::new(directory.to_path_buf()))
        .await?;
    handle
        .rename_project(directory, SAMPLE_PROJECT_NAME)
        .await?;
    populate_sample_canvas(handle).await?;
    write_sample_document(handle).await?;
    Ok(())
}

async fn pump_frames(
    window_handle: AnyWindowHandle,
    frame_count: usize,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    for _ in 0..frame_count {
        window_handle
            .update(cx, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(-1.0), px(-1.0)),
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                window.simulate_next_frame(cx);
                let arena = window.draw(cx);
                arena.clear(cx);
            })
            .map_err(|error| format!("window unavailable while drawing frame: {error}"))?;
        cx.background_executor().timer(FRAME_STEP_DELAY).await;
    }
    Ok(())
}

async fn capture_all_snapshots(
    window_handle: AnyWindowHandle,
    shell: Entity<AppShell>,
    preferences: Entity<UiPreferences>,
    options: SnapshotOptions,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    pump_frames(window_handle, INITIAL_FRAMES, cx).await?;
    cx.background_executor().timer(INITIAL_SETTLE_DELAY).await;
    pump_frames(window_handle, PRE_SETTLE_FRAMES, cx).await?;

    let mut current_mode: Option<ResolvedMode> = None;
    for mode in &options.modes {
        if current_mode != Some(*mode) {
            let appearance = appearance_for_mode(*mode);
            cx.update(|cx| {
                preferences.update(cx, |preferences, cx| {
                    let mut theme = preferences.theme_preference().clone();
                    theme.appearance = appearance;
                    preferences.set_theme_preference(theme, cx);
                });
                cx.refresh_windows();
            });
            current_mode = Some(*mode);
        }
        for route in &options.routes {
            let route = *route;
            let slug = route_slug(route);
            let output_path =
                snapshot_output_path(&options.output_directory, options.locale, *mode, route);
            if let Some(parent) = output_path.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    format!(
                        "failed to create output directory {}: {error}",
                        parent.display()
                    )
                })?;
            }
            cx.update(|cx| {
                shell.update(cx, |shell, cx| {
                    shell.navigate(route, cx);
                });
                cx.refresh_windows();
            });
            pump_frames(window_handle, PRE_SETTLE_FRAMES, cx).await?;
            cx.background_executor().timer(ROUTE_SETTLE_DELAY).await;
            cx.update(|cx| cx.refresh_windows());
            pump_frames(window_handle, POST_SETTLE_FRAMES, cx).await?;

            let rendered = window_handle
                .update(cx, |_, window, _| window.render_to_image())
                .map_err(|error| format!("window unavailable for {slug}: {error}"))?
                .map_err(|error| format!("render_to_image failed for {slug}: {error}"))?;
            rendered
                .save(&output_path)
                .map_err(|error| format!("failed to write {}: {error}", output_path.display()))?;
            println!("{}", output_path.display());
        }
    }
    Ok(())
}

fn record_failure(slot: &Arc<Mutex<Option<String>>>, message: String) {
    match slot.lock() {
        Ok(mut guard) => {
            if guard.is_none() {
                *guard = Some(message);
            }
        }
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            if guard.is_none() {
                *guard = Some(message);
            }
        }
    }
}

fn take_failure(slot: &Arc<Mutex<Option<String>>>) -> Option<String> {
    match slot.lock() {
        Ok(mut guard) => guard.take(),
        Err(poisoned) => poisoned.into_inner().take(),
    }
}

fn run_snapshot(options: SnapshotOptions) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("failed to build tokio runtime: {error}"))?;
    let harness = runtime
        .block_on(TestAppHarness::start())
        .map_err(|error| format!("failed to start test harness: {error:?}"))?;
    let handle = harness.handle();
    let project_directory = harness.data_directory().join(SAMPLE_PROJECT_DIRECTORY);
    std::fs::create_dir_all(&project_directory).map_err(|error| {
        format!(
            "failed to create sample project directory {}: {error}",
            project_directory.display()
        )
    })?;
    runtime
        .block_on(prepare_sample_project(&handle, &project_directory))
        .map_err(|error| format!("failed to prepare sample project: {error:?}"))?;
    let initial_settings = match runtime.block_on(handle.settings()) {
        Ok(settings) => Some(settings),
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                error.id = %error.id(),
                "settings unavailable before snapshot window"
            );
            None
        }
    };

    let failure = Arc::new(Mutex::new(None::<String>));
    let failure_for_app = Arc::clone(&failure);
    let handle_for_app = handle.clone();
    let locale = options.locale;

    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            cx.on_action(|_: &QuitApplication, cx| cx.quit());
            let app_state = cx.new({
                let handle = handle_for_app.clone();
                move |cx| AppState::new(handle, cx)
            });
            let preferences = cx.new({
                let handle = handle_for_app.clone();
                move |cx| UiPreferences::new(handle, initial_settings, cx)
            });
            preferences.update(cx, |preferences, cx| {
                preferences.set_locale(locale, cx);
            });
            let errors = cx.new(ErrorCenter::new);
            ErrorCenter::install_global(errors.clone(), cx);
            sync_keymap_and_menus(cx);

            let bounds = Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)),
            );
            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::new_static("Openflow")),
                    ..TitlebarOptions::default()
                }),
                focus: false,
                show: false,
                window_min_size: Some(size(px(960.0), px(600.0))),
                app_id: Some("openflow".to_owned()),
                icon: window_icon(),
                ..WindowOptions::default()
            };
            let opened = gpui_kit::open_window(window_options, cx, {
                let app_state = app_state.clone();
                let preferences = preferences.clone();
                let errors = errors.clone();
                move |window, cx| {
                    cx.new(|cx| {
                        AppShell::new(app_state, preferences, errors, None, None, window, cx)
                    })
                }
            });
            let (window_handle, shell) = match opened {
                Ok(pair) => pair,
                Err(error) => {
                    record_failure(
                        &failure_for_app,
                        format!("failed to open snapshot window: {error}"),
                    );
                    cx.quit();
                    return;
                }
            };
            cx.spawn(async move |cx| {
                if let Err(error) =
                    capture_all_snapshots(window_handle, shell, preferences, options, cx).await
                {
                    record_failure(&failure_for_app, error);
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    let shutdown_result = runtime.block_on(harness.shutdown());
    if let Some(error) = take_failure(&failure) {
        return Err(error);
    }
    if let Err(error) = shutdown_result {
        return Err(format!("test harness shutdown failed: {error:?}"));
    }
    Ok(())
}

fn main() -> ExitCode {
    let options = match parse_arguments(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    if let Err(error) = run_snapshot(options) {
        eprintln!("{error}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{
        LocalePreference, ROUTE_SPECS, ResolvedMode, Route, SettingsSection, default_modes,
        default_routes, parse_arguments, route_slug, snapshot_output_path,
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn parses_defaults_when_only_output_directory_is_provided() {
        let parsed = parse_arguments(["--out".to_owned(), "/tmp/out".to_owned()]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(options.output_directory, PathBuf::from("/tmp/out"));
            assert_eq!(options.routes, default_routes());
            assert_eq!(options.modes, default_modes());
            assert_eq!(options.locale, LocalePreference::ZhCn);
        }
    }

    #[test]
    fn parses_filtered_routes_modes_and_locale() {
        let parsed = parse_arguments([
            "--out=/tmp/snap".to_owned(),
            "--routes".to_owned(),
            "home,projects,truman_map,settings-text-models".to_owned(),
            "--modes".to_owned(),
            "dark".to_owned(),
            "--locale".to_owned(),
            "en".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(options.output_directory, PathBuf::from("/tmp/snap"));
            assert_eq!(
                options.routes,
                vec![
                    Route::Home,
                    Route::Projects,
                    Route::TrumanMap,
                    Route::Settings(SettingsSection::TextModels),
                ]
            );
            assert_eq!(options.modes, vec![ResolvedMode::Dark]);
            assert_eq!(options.locale, LocalePreference::En);
        }
    }

    #[test]
    fn rejects_missing_output_or_unknown_values() {
        assert!(parse_arguments(Vec::<String>::new()).is_err());
        assert!(
            parse_arguments([
                "--out".to_owned(),
                "/tmp/out".to_owned(),
                "--routes".to_owned(),
                "nonexistent".to_owned(),
            ])
            .is_err()
        );
        assert!(
            parse_arguments([
                "--out".to_owned(),
                "/tmp/out".to_owned(),
                "--modes".to_owned(),
                "sepia".to_owned(),
            ])
            .is_err()
        );
        assert!(
            parse_arguments([
                "--out".to_owned(),
                "/tmp/out".to_owned(),
                "--locale".to_owned(),
                "fr".to_owned(),
            ])
            .is_err()
        );
    }

    #[test]
    fn route_table_covers_every_settings_section_with_unique_kebab_slugs() {
        for section in SettingsSection::ALL {
            assert!(
                ROUTE_SPECS
                    .iter()
                    .any(|spec| spec.route == Route::Settings(section))
            );
        }
        let mut slugs = Vec::with_capacity(ROUTE_SPECS.len());
        for spec in ROUTE_SPECS {
            assert_eq!(spec.slug, route_slug(spec.route));
            assert!(
                spec.slug
                    .chars()
                    .all(|character| character.is_ascii_lowercase() || character == '-')
            );
            slugs.push(spec.slug);
        }
        let count = slugs.len();
        slugs.sort();
        slugs.dedup();
        assert_eq!(count, 7 + SettingsSection::ALL.len());
        assert_eq!(slugs.len(), count);
    }

    #[test]
    fn builds_stable_locale_mode_route_output_paths() {
        let path = snapshot_output_path(
            Path::new("/tmp/snapshots"),
            LocalePreference::ZhCn,
            ResolvedMode::Dark,
            Route::Settings(SettingsSection::TextModels),
        );
        assert_eq!(
            path,
            PathBuf::from("/tmp/snapshots/zh-CN/dark/settings-text-models.png")
        );
    }
}
