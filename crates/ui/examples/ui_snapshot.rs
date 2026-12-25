use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use app::playback::{
    AudioMetadata, BgraFrame, ExtractionId, ExtractionRequest, ExtractionResult,
    FakePlaybackBackend, FrameStep, OpenRequest, PixelSize, PlaybackBackend, PlaybackError,
    PlaybackEventSink, PlaybackMetadata, PlaybackRate, PlaybackSnapshot, PlaybackStatus, SeekMode,
    SessionId, VideoMetadata,
};
use app::test_support::{ScriptedMediaProvider, TestAppHarness};
use app::{
    AppError, AppHandle, AssetType, CreativeDefaults, FileRevision, MediaProviderChange,
    MediaTrashCandidate, MediaTrashRequest, ModelConfig, NewSemanticProject, ProjectLocation,
    Protocol, ProviderConfig, ProviderDescriptor, ProviderModel, ProviderModelType, Settings,
    SettingsPatch, TextProviderChange, TrashReason, Viewport, WorkspacePath,
};
use gpui_kit::component::Root;
use gpui_kit::component::WindowExt;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, HeadlessAppContext, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    ScrollDelta, ScrollEvent, ScrollSource, SharedString, TitlebarOptions, TouchPhase, Window,
    WindowBounds, WindowOptions, point, px, size,
};
use node_graph::Viewport as CanvasViewport;
use serde_json::{Value, json};
use theme::{AppTheme, AppearanceMode, PaletteId, ResolvedMode, StyleTheme};
use ui::assets::{AppAssets, window_icon};
use ui::bench_fixtures::{snapshot_media_items, snapshot_video_bytes, snapshot_wav};
use ui::canvas::nodes::semantic::SemanticInspectorTarget;
use ui::design::gallery::{GalleryPage, GalleryView};
use ui::design::media::frame::{MediaItem, MediaMetadata, MediaSource};
use ui::design::media::playback::PlaybackState;
use ui::design::media::viewer::{MediaViewer, ViewerOpenResult};
use ui::i18n::LocalePreference;
use ui::shell::menu_and_window::sync_keymap_and_menus;
use ui::shell::root::{AppShell, Route, SettingsSection};
use ui::snapshot::{SnapshotFixture, SnapshotOverlay};
use ui::state::{AppState, ErrorCenter, UiPreferences};
use ui::workspace::WorkspaceTabTarget;

const DEFAULT_WINDOW_SIZE: WindowSize = WindowSize {
    width: 1280,
    height: 800,
};
const MINIMUM_WINDOW_SIZE: WindowSize = WindowSize {
    width: 960,
    height: 700,
};
const FRAME_STEP_DELAY: Duration = Duration::from_millis(16);
const INITIAL_SETTLE_DELAY: Duration = Duration::from_millis(150);
const ROUTE_SETTLE_DELAY: Duration = Duration::from_millis(120);
const GALLERY_BOTTOM_MARGIN: f32 = 32.;
const INITIAL_FRAMES: usize = 3;
const PRE_SETTLE_FRAMES: usize = 2;
const POST_SETTLE_FRAMES: usize = 3;
const ASSEMBLE_FILM_READY_ATTEMPTS: usize = 300;

const POINTER_AWAY: (f32, f32) = (-1.0, -1.0);
const DISMISS_POINT: (f32, f32) = (4.0, 4.0);
const CANVAS_EMPTY_POINT: (f32, f32) = (520.0, 600.0);
const COMPACT_CANVAS_EMPTY_POINT: (f32, f32) = (840.0, 520.0);
const SIDEBAR_WIDTH: f32 = 232.0;
const COMPACT_PANEL_MAX_WIDTH: f32 = 1100.0;
const PRIMARY_BUTTON_OFFSET_FROM_MAIN_CENTER: (f32, f32) = (-150.0, 58.0);

const SAMPLE_PROJECT_DIRECTORY: &str = "openflow-semantic-sample";
const ASSISTANT_REFERENCES_PROJECT_DIRECTORY: &str = "openflow-assistant-references";
const ASSISTANT_INSTALL_PACKAGE_FILE: &str = "assistant-install.ofplugin";
const TITLE_CARD_PROJECT_DIRECTORY: &str = "openflow-title-card-sample";
const SEMANTIC_SAMPLE_ENTITY: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <alias>Lin Xiao</alias>
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="primary" src="media/imports/linxiao-portrait.png" name="正面照" />
    <media id="costume" src="media/imports/linxiao-costume.png" name="服装设定" />
  </variant>
</entity>
"#;
const SEMANTIC_SAMPLE_GENERATION: &str = r#"<image-gen id="shot01" name="雨夜推门">
  <params provider="snapshot-media" model="snapshot-image" />
  <prompt>@{linxiao} 推开 @{inn} 的木门，雨丝斜落，灯笼反光。</prompt>
</image-gen>
"#;
const SEMANTIC_SAMPLE_TITLE_CARD: &str = r##"<video-gen id="title_card" name="二十年前">
  <params provider="openflow-local" model="title-card" duration="5" ratio="16:9" resolution="1080p" fps="24" layout="center" font_size="large" text_color="#F5E6C8" text_style="shadow" background_color="#000000" fit="cover" motion="push-in" look="sepia" fade_in="0.5" fade_out="0.5" text_fade="true" />
  <inputs>
    <ref role="first-frame" target="linxiao/default" />
  </inputs>
  <prompt>二十年前</prompt>
</video-gen>
"##;
const SEMANTIC_SAMPLE_LOCATION: &str = r#"<entity id="inn" kind="location" name="客栈">
  <summary>雨夜客栈</summary>
  <variant id="default" name="夜景">
    <desc>灯笼映着湿漉漉的石阶。</desc>
  </variant>
</entity>
"#;
const SEMANTIC_CANVAS_NODE: &str = r#"<image-gen id="shot" name="雨后街景">
  <params model="image-preview" provider="studio" />
  <inputs>
    <ref role="style-reference" target="inn" />
  </inputs>
  <prompt>@{linxiao} 站在客栈门口，@{linxiao} 抬头看雨。</prompt>
</image-gen>
"#;
const SEMANTIC_CANVAS_DOCUMENT: &str = r#"{
  "openflowCanvas": true,
  "version": 3,
  "id": "main",
  "name": "主画布",
  "layout": {
    "shot": {
      "position": {
        "x": 440,
        "y": 96
      }
    }
  },
  "nodes": [
    {
      "id": "c5",
      "type": "note",
      "position": {
        "x": 440,
        "y": 340
      },
      "data": {
        "text": "雨停之后重拍这一场。"
      }
    }
  ]
}
"#;
const SPINE_SHARED_CHARACTER_CARD: &str = "semantic-card-rail:hero";
const SPINE_FIRST_SHOT_CARD: &str = "semantic-card-shot-01";
const SPINE_THIRD_SHOT_CARD: &str = "semantic-card-shot-03";
const SPINE_SAMPLE_DIRECTORY: &str = "openflow-spine-sample";
const ASSISTANT_REFERENCES_LONG_ENTITY: &str = r#"<entity id="rainy-night-inn-keeper" kind="character" name="雨夜客栈老板娘年轻时的秘密手稿与旧照收藏档案">
  <summary>雨夜客栈的旧日记录</summary>
  <variant id="default" name="青年">
    <desc>穿青色布衣，手持旧照。</desc>
  </variant>
</entity>
"#;
const ASSISTANT_REFERENCES_EP01_NODE: &str = r#"<video-gen id="ep01-shot02" name="镜头名">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>雨夜街头的镜头</prompt>
</video-gen>
"#;
const ASSISTANT_REFERENCES_POSTER_NODE: &str = r#"<image-gen id="poster" name="雨夜海报">
  <params provider="studio" model="image-preview" />
  <prompt>雨夜海报</prompt>
</image-gen>
"#;
const ASSISTANT_REFERENCES_SHARED_NODE: &str = r#"<image-gen id="shared-shot" name="共用镜头">
  <params provider="studio" model="image-preview" />
  <prompt>共用镜头</prompt>
</image-gen>
"#;
const REFERENCE_PROJECT_DIRECTORY: &str = "openflow-reference";
const REFERENCE_PROJECT_NAME: &str = "Reference Editor";
const REFERENCE_DOCUMENT_FILE: &str = "docs/script.md";
const REFERENCE_DOCUMENT_CONTENT: &str = "# 客栈初遇\n\n@{linxiao} 推开木门，@{inn} 的灯还亮着。\n\n## 转身\n\n@{linxiao/elder} 回头看向门外的雨。\n";
const REFERENCE_ENTITY_LINXIAO: &str = "<entity id=\"linxiao\" kind=\"character\" name=\"林霄\">\n  <alias>Lin Xiao</alias>\n  <summary>主角，左眉尾有一道浅疤</summary>\n  <variant id=\"default\" name=\"少年\">\n    <desc>黑发微乱，穿青色布衣。</desc>\n    <media id=\"front\" src=\"media/imports/linxiao.png\" name=\"正面照\" />\n  </variant>\n  <variant id=\"elder\" name=\"老年\">\n    <desc>须发花白。</desc>\n  </variant>\n</entity>\n";
const REFERENCE_ENTITY_INN: &str = "<entity id=\"inn\" kind=\"location\" name=\"客栈\">\n  <summary>雨夜客栈</summary>\n  <variant id=\"default\" name=\"夜景\">\n    <desc>雨夜里透出暖黄灯光的木质客栈。</desc>\n  </variant>\n</entity>\n";

#[derive(Clone, Default)]
struct SnapshotPlaybackDurationOverride {
    duration: Arc<Mutex<Option<Duration>>>,
}

struct SnapshotPlaybackDurationGuard {
    duration_override: SnapshotPlaybackDurationOverride,
}

impl SnapshotPlaybackDurationOverride {
    fn apply(&self, duration: Duration) -> SnapshotPlaybackDurationGuard {
        let mut pending = self
            .duration
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *pending = Some(duration);
        SnapshotPlaybackDurationGuard {
            duration_override: self.clone(),
        }
    }

    fn take(&self) -> Option<Duration> {
        let mut pending = self
            .duration
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pending.take()
    }

    fn clear(&self) {
        let mut pending = self
            .duration
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *pending = None;
    }
}

impl Drop for SnapshotPlaybackDurationGuard {
    fn drop(&mut self) {
        self.duration_override.clear();
    }
}

struct SnapshotPlaybackBackend {
    fake: Arc<FakePlaybackBackend>,
    duration_override: SnapshotPlaybackDurationOverride,
}

impl SnapshotPlaybackBackend {
    fn new(sink: PlaybackEventSink, duration_override: SnapshotPlaybackDurationOverride) -> Self {
        Self {
            fake: Arc::new(FakePlaybackBackend::new(sink)),
            duration_override,
        }
    }

    fn metadata(request: &OpenRequest, duration_override: Option<Duration>) -> PlaybackMetadata {
        let audio_only = request
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));
        let mut metadata = PlaybackMetadata::default();
        metadata.duration = Some(duration_override.unwrap_or(Duration::from_secs(12)));
        let mut audio = AudioMetadata::default();
        audio.sample_rate = Some(48_000);
        audio.channels = Some(2);
        audio.codec = Some("Opus".to_owned());
        metadata.audio = Some(audio);
        if !audio_only {
            let mut video = VideoMetadata::default();
            video.size = Some(PixelSize(1280, 720));
            video.frame_rate = Some(30.0);
            video.codec = Some("VP8".to_owned());
            metadata.video = Some(video);
        }
        metadata
    }
}

impl PlaybackBackend for SnapshotPlaybackBackend {
    fn open(&self, session: SessionId, request: OpenRequest) -> Result<(), PlaybackError> {
        let metadata = Self::metadata(&request, self.duration_override.take());
        self.fake.open(session, request)?;
        self.fake.complete_open(session, Ok(metadata));
        Ok(())
    }

    fn play(&self, session: SessionId) -> Result<(), PlaybackError> {
        self.fake.play(session)
    }

    fn pause(&self, session: SessionId) -> Result<(), PlaybackError> {
        self.fake.pause(session)
    }

    fn seek(
        &self,
        session: SessionId,
        revision: u64,
        time: Duration,
        mode: SeekMode,
    ) -> Result<(), PlaybackError> {
        self.fake.seek(session, revision, time, mode)
    }

    fn step(
        &self,
        session: SessionId,
        revision: u64,
        step: FrameStep,
    ) -> Result<(), PlaybackError> {
        self.fake.step(session, revision, step)
    }

    fn set_rate(&self, session: SessionId, rate: PlaybackRate) -> Result<(), PlaybackError> {
        self.fake.set_rate(session, rate)
    }

    fn set_volume(&self, session: SessionId, volume: f32) -> Result<(), PlaybackError> {
        self.fake.set_volume(session, volume)
    }

    fn set_muted(&self, session: SessionId, muted: bool) -> Result<(), PlaybackError> {
        self.fake.set_muted(session, muted)
    }

    fn set_looping(&self, session: SessionId, looping: bool) -> Result<(), PlaybackError> {
        self.fake.set_looping(session, looping)
    }

    fn set_video_size(
        &self,
        session: SessionId,
        size: Option<PixelSize>,
    ) -> Result<(), PlaybackError> {
        self.fake.set_video_size(session, size)
    }

    fn close(&self, session: SessionId) {
        self.fake.close(session);
    }

    fn extract(
        &self,
        id: ExtractionId,
        path: PathBuf,
        request: ExtractionRequest,
    ) -> Result<(), PlaybackError> {
        self.fake.extract(id, path, request.clone())?;
        let result = match request {
            ExtractionRequest::Metadata => {
                let mut metadata = PlaybackMetadata::default();
                metadata.duration = Some(Duration::from_secs(12));
                ExtractionResult::Metadata(metadata)
            }
            ExtractionRequest::Poster { max_size } => {
                ExtractionResult::Poster(Duration::from_secs(1), snapshot_poster(max_size, 0))
            }
            ExtractionRequest::ScrubFrames { count, max_size } => ExtractionResult::ScrubFrames(
                (0..count)
                    .map(|index| {
                        (
                            Duration::from_millis(u64::from(index) * 1_000),
                            snapshot_poster(max_size, index),
                        )
                    })
                    .collect(),
            ),
            ExtractionRequest::Waveform { bins } => {
                let peaks: Vec<f32> = (0..bins)
                    .map(|index| {
                        let phase = index as f32 / f32::from(bins.max(1)) * std::f32::consts::TAU;
                        (phase * 6.).sin().abs() * (1. - index as f32 / f32::from(bins.max(1)))
                    })
                    .collect();
                ExtractionResult::Waveform(Arc::from(peaks))
            }
        };
        self.fake.complete_extraction(id, Ok(result));
        Ok(())
    }

    fn cancel_extraction(&self, id: ExtractionId) {
        self.fake.cancel_extraction(id);
    }
}

fn snapshot_poster(max_size: PixelSize, index: u16) -> BgraFrame {
    let PixelSize(max_width, max_height) = max_size;
    let width = max_width.clamp(8, 64);
    let height = (width / 2).max(4).min(max_height.max(4));
    let palette: [[u8; 3]; 4] = [
        [92, 104, 168],
        [64, 130, 120],
        [156, 92, 64],
        [104, 76, 150],
    ];
    let base = palette[usize::from(index) % palette.len()];
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let shade = ((x * 4 / width.max(1)) + (y * 2 / height.max(1))) as u8;
            bytes.extend_from_slice(&[
                base[0].saturating_add(shade),
                base[1].saturating_add(shade),
                base[2].saturating_add(shade),
                255,
            ]);
        }
    }
    BgraFrame::new(PixelSize(width, height), bytes).expect("snapshot poster")
}

fn snapshot_playback_items(directory: &Path) -> Vec<MediaItem> {
    let video_path = directory.join("coastline.webm");
    let audio_path = directory.join("theme.wav");
    let image = snapshot_media_items(1).pop().expect("image fixture");
    let video = MediaItem::new(
        "snapshot-video",
        "coastline.webm",
        AssetType::Video,
        MediaSource::LocalFile(video_path),
    )
    .metadata(
        MediaMetadata::default()
            .duration(Duration::from_secs(12))
            .dimensions(1280, 720)
            .codec("VP8"),
    );
    let audio = MediaItem::new(
        "snapshot-audio",
        "theme.wav",
        AssetType::Audio,
        MediaSource::LocalFile(audio_path),
    )
    .metadata(
        MediaMetadata::default()
            .duration(Duration::from_secs(130))
            .sample_rate(48_000)
            .channels(2)
            .format("WAV"),
    );
    vec![image, video, audio]
}

fn write_snapshot_media(directory: &Path) -> Result<(), String> {
    let assets = directory.join("assets");
    std::fs::create_dir_all(&assets)
        .map_err(|error| format!("failed to create asset fixtures: {error}"))?;
    std::fs::write(assets.join("coastline.webm"), snapshot_video_bytes())
        .map_err(|error| format!("failed to write video fixture: {error}"))?;
    std::fs::write(assets.join("theme.wav"), snapshot_wav(4))
        .map_err(|error| format!("failed to write audio fixture: {error}"))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FixtureState {
    Plain,
    DeveloperUnlocked,
    LogsSeeded,
    HomeActivity,
    ReferenceDocument,
    SemanticLibrary,
    SemanticInspector,
    SemanticInspectorGeneration,
    SemanticTitleCardInspector,
    SemanticMediaInspector,
    SemanticCanvas,
    CanvasArrangeSpine,
    CanvasCandidateStrip,
    SemanticGeneration,
    SemanticPromptHelp,
    AssistantPanel,
    AssistantHistory,
    AssistantReferences,
    AssistantThinkingTools,
    AssistantApprovalQuestion,
    AssistantPatchApproval,
    AssistantStructuredQuestion,
    AssistantPluginCommands,
    AssistantPluginProcessing,
    AssistantPluginTranscript,
    TemplatesPreview,
    WorkspaceSplitView,
    WorkspaceSearch,
    WorkspaceLeftAssets,
    DocumentSourceMode,
    DocumentPreviewMode,
    SkillsTab,
    AssembleFilm,
    PluginsInstalled,
    MediaAddProvider,
    PluginAssistantInstalled,
}

fn is_plugin_overlay(overlay: SnapshotOverlay) -> bool {
    matches!(
        overlay,
        SnapshotOverlay::PluginPermission
            | SnapshotOverlay::PluginUninstall
            | SnapshotOverlay::PluginDeleteData
            | SnapshotOverlay::PluginActionPermission
            | SnapshotOverlay::CanvasPluginNodeMenu
            | SnapshotOverlay::AssistantPluginToolApproval
    )
}

fn installed_package_path(harness: &TestAppHarness, plugin: &app::InstalledPlugin) -> PathBuf {
    harness
        .data_directory()
        .join("plugins/packages")
        .join(plugin.plugin().as_str())
        .join(format!("{}.ofplugin", plugin.digest().to_hex()))
}

fn is_semantic_fixture(fixture: FixtureState) -> bool {
    matches!(
        fixture,
        FixtureState::SemanticLibrary
            | FixtureState::SemanticInspector
            | FixtureState::SemanticInspectorGeneration
            | FixtureState::SemanticTitleCardInspector
            | FixtureState::SemanticMediaInspector
            | FixtureState::SemanticCanvas
            | FixtureState::CanvasArrangeSpine
            | FixtureState::CanvasCandidateStrip
            | FixtureState::SemanticGeneration
            | FixtureState::SemanticPromptHelp
    )
}

fn is_reference_fixture(fixture: FixtureState) -> bool {
    fixture == FixtureState::ReferenceDocument
}

fn is_spine_fixture(fixture: FixtureState) -> bool {
    matches!(
        fixture,
        FixtureState::CanvasArrangeSpine | FixtureState::SemanticPromptHelp
    )
}

fn workspace_fixture(fixture: FixtureState) -> Option<SnapshotFixture> {
    match fixture {
        FixtureState::AssistantPanel => Some(SnapshotFixture::AssistantPanel),
        FixtureState::AssistantHistory => Some(SnapshotFixture::AssistantHistory),
        FixtureState::AssistantReferences => Some(SnapshotFixture::AssistantReferences),
        FixtureState::AssistantThinkingTools => Some(SnapshotFixture::AssistantThinkingTools),
        FixtureState::AssistantApprovalQuestion => Some(SnapshotFixture::AssistantApprovalQuestion),
        FixtureState::AssistantPatchApproval => Some(SnapshotFixture::AssistantPatchApproval),
        FixtureState::AssistantStructuredQuestion => {
            Some(SnapshotFixture::AssistantStructuredQuestion)
        }
        FixtureState::AssistantPluginCommands => Some(SnapshotFixture::AssistantPluginCommands),
        FixtureState::AssistantPluginProcessing => Some(SnapshotFixture::AssistantPluginProcessing),
        FixtureState::AssistantPluginTranscript => Some(SnapshotFixture::AssistantPluginTranscript),
        FixtureState::TemplatesPreview => Some(SnapshotFixture::TemplatesPreview),
        FixtureState::WorkspaceSplitView => Some(SnapshotFixture::WorkspaceSplitView),
        FixtureState::WorkspaceSearch => Some(SnapshotFixture::WorkspaceSearch),
        FixtureState::WorkspaceLeftAssets => Some(SnapshotFixture::WorkspaceLeftAssets),
        FixtureState::DocumentSourceMode => Some(SnapshotFixture::DocumentSourceMode),
        FixtureState::DocumentPreviewMode => Some(SnapshotFixture::DocumentPreviewMode),
        FixtureState::SkillsTab => Some(SnapshotFixture::SkillsTab),
        FixtureState::AssembleFilm => Some(SnapshotFixture::AssembleFilm),
        FixtureState::Plain
        | FixtureState::DeveloperUnlocked
        | FixtureState::LogsSeeded
        | FixtureState::HomeActivity
        | FixtureState::ReferenceDocument
        | FixtureState::SemanticLibrary
        | FixtureState::SemanticInspector
        | FixtureState::SemanticInspectorGeneration
        | FixtureState::SemanticTitleCardInspector
        | FixtureState::SemanticMediaInspector
        | FixtureState::SemanticCanvas
        | FixtureState::CanvasArrangeSpine
        | FixtureState::CanvasCandidateStrip
        | FixtureState::SemanticGeneration
        | FixtureState::SemanticPromptHelp
        | FixtureState::PluginsInstalled
        | FixtureState::MediaAddProvider
        | FixtureState::PluginAssistantInstalled => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RouteSpec {
    route: Route,
    slug: &'static str,
    aliases: &'static [&'static str],
    fixture: FixtureState,
    window_height: Option<u32>,
}

const ROUTE_SPECS: &[RouteSpec] = &[
    RouteSpec {
        route: Route::Welcome,
        slug: "welcome",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Home,
        slug: "home",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Projects,
        slug: "projects",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Assets,
        slug: "assets",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Plugins,
        slug: "plugins",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "workspace",
        aliases: &[],
        fixture: FixtureState::SemanticCanvas,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "document",
        aliases: &["workspace-document"],
        fixture: FixtureState::ReferenceDocument,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "document-reference-picker",
        aliases: &[],
        fixture: FixtureState::ReferenceDocument,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::General),
        slug: "settings-general",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::TextModels),
        slug: "settings-text-models",
        aliases: &["settings-textmodels"],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::MediaModels),
        slug: "settings-media-models",
        aliases: &["settings-mediamodels"],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::MediaModels),
        slug: "settings-media-add-provider",
        aliases: &[],
        fixture: FixtureState::MediaAddProvider,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Appearance),
        slug: "settings-appearance",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Appearance),
        slug: "settings-appearance-full",
        aliases: &["settings-appearance-card"],
        fixture: FixtureState::Plain,
        window_height: Some(1400),
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Personalization),
        slug: "settings-personalization",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Connectors),
        slug: "settings-connectors",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugins",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Plugins,
        slug: "plugins-installed",
        aliases: &[],
        fixture: FixtureState::PluginsInstalled,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugins-installed",
        aliases: &[],
        fixture: FixtureState::PluginsInstalled,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugin-example",
        aliases: &[],
        fixture: FixtureState::PluginsInstalled,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Developer),
        slug: "settings-developer",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Logs),
        slug: "settings-logs",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::About),
        slug: "settings-about",
        aliases: &[],
        fixture: FixtureState::Plain,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Developer),
        slug: "settings-developer-unlocked",
        aliases: &[],
        fixture: FixtureState::DeveloperUnlocked,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Logs),
        slug: "settings-logs-seeded",
        aliases: &["settings-logsfixture"],
        fixture: FixtureState::LogsSeeded,
        window_height: None,
    },
];

const SEMANTIC_ROUTE_SPECS: &[RouteSpec] = &[
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-library",
        aliases: &[],
        fixture: FixtureState::SemanticLibrary,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-inspector",
        aliases: &[],
        fixture: FixtureState::SemanticInspector,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-inspector-generation",
        aliases: &[],
        fixture: FixtureState::SemanticInspectorGeneration,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-title-card-inspector",
        aliases: &[],
        fixture: FixtureState::SemanticTitleCardInspector,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-media-inspector",
        aliases: &[],
        fixture: FixtureState::SemanticMediaInspector,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-canvas",
        aliases: &[],
        fixture: FixtureState::SemanticCanvas,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "canvas-arrange-spine",
        aliases: &[],
        fixture: FixtureState::CanvasArrangeSpine,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "canvas-arrange-spine-hover",
        aliases: &[],
        fixture: FixtureState::CanvasArrangeSpine,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "canvas-arrange-spine-selected",
        aliases: &[],
        fixture: FixtureState::CanvasArrangeSpine,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "canvas-arrange-spine-far",
        aliases: &[],
        fixture: FixtureState::CanvasArrangeSpine,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "canvas-arrange-spine-refused",
        aliases: &[],
        fixture: FixtureState::CanvasArrangeSpine,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-canvas-200",
        aliases: &[],
        fixture: FixtureState::SemanticCanvas,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-canvas-50",
        aliases: &[],
        fixture: FixtureState::SemanticCanvas,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-canvas-25",
        aliases: &[],
        fixture: FixtureState::SemanticCanvas,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "canvas-candidate-strip",
        aliases: &[],
        fixture: FixtureState::CanvasCandidateStrip,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-generation",
        aliases: &[],
        fixture: FixtureState::SemanticGeneration,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "semantic-prompt-help",
        aliases: &[],
        fixture: FixtureState::SemanticPromptHelp,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-panel",
        aliases: &[],
        fixture: FixtureState::AssistantPanel,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-history",
        aliases: &[],
        fixture: FixtureState::AssistantHistory,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-references",
        aliases: &[],
        fixture: FixtureState::AssistantReferences,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-thinking-tools",
        aliases: &[],
        fixture: FixtureState::AssistantThinkingTools,
        window_height: Some(1150),
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-approval-question",
        aliases: &[],
        fixture: FixtureState::AssistantApprovalQuestion,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-patch-approval",
        aliases: &[],
        fixture: FixtureState::AssistantPatchApproval,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-structured-question",
        aliases: &[],
        fixture: FixtureState::AssistantStructuredQuestion,
        window_height: Some(1600),
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "workspace-split-view",
        aliases: &[],
        fixture: FixtureState::WorkspaceSplitView,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "workspace-search",
        aliases: &[],
        fixture: FixtureState::WorkspaceSearch,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "workspace-left-assets",
        aliases: &[],
        fixture: FixtureState::WorkspaceLeftAssets,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "document-source-mode",
        aliases: &[],
        fixture: FixtureState::DocumentSourceMode,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "document-preview-mode",
        aliases: &[],
        fixture: FixtureState::DocumentPreviewMode,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "skills-tab",
        aliases: &[],
        fixture: FixtureState::SkillsTab,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "templates-tab-preview",
        aliases: &[],
        fixture: FixtureState::TemplatesPreview,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assemble-film",
        aliases: &[],
        fixture: FixtureState::AssembleFilm,
        window_height: None,
    },
];

const OPT_IN_ROUTE_SPECS: &[RouteSpec] = &[
    RouteSpec {
        route: Route::Home,
        slug: "home-activity",
        aliases: &[],
        fixture: FixtureState::HomeActivity,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assemble-film-ready",
        aliases: &[],
        fixture: FixtureState::AssembleFilm,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugin-busy",
        aliases: &[],
        fixture: FixtureState::PluginsInstalled,
        window_height: None,
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugin-assistant",
        aliases: &[],
        fixture: FixtureState::PluginAssistantInstalled,
        window_height: Some(1000),
    },
    RouteSpec {
        route: Route::Settings(SettingsSection::Plugins),
        slug: "settings-plugins-assistant-order",
        aliases: &[],
        fixture: FixtureState::PluginAssistantInstalled,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-plugin-commands",
        aliases: &[],
        fixture: FixtureState::AssistantPluginCommands,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-plugin-processing",
        aliases: &[],
        fixture: FixtureState::AssistantPluginProcessing,
        window_height: None,
    },
    RouteSpec {
        route: Route::Workspace,
        slug: "assistant-plugin-transcript",
        aliases: &[],
        fixture: FixtureState::AssistantPluginTranscript,
        window_height: None,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GallerySpec {
    slug: &'static str,
    style: StyleTheme,
    page: GalleryPage,
}

const GALLERY_SPECS: &[GallerySpec] = &[
    GallerySpec {
        slug: "design-gallery",
        style: StyleTheme::Precision,
        page: GalleryPage::One,
    },
    GallerySpec {
        slug: "design-gallery-2",
        style: StyleTheme::Precision,
        page: GalleryPage::Two,
    },
    GallerySpec {
        slug: "design-gallery-tactile",
        style: StyleTheme::Tactile,
        page: GalleryPage::One,
    },
    GallerySpec {
        slug: "design-gallery-tactile-2",
        style: StyleTheme::Tactile,
        page: GalleryPage::Two,
    },
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RouteSelection {
    routes: Vec<RouteSpec>,
    galleries: Vec<GallerySpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowSize {
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapshotPalette {
    Graphite,
    Paper,
    Tide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OptInOverlay {
    PluginContributionConfirm,
    PluginInstallAssistant,
}

impl OptInOverlay {
    fn slug(self) -> &'static str {
        match self {
            OptInOverlay::PluginContributionConfirm => "plugin-contribution-confirm",
            OptInOverlay::PluginInstallAssistant => "plugin-install-assistant",
        }
    }

    fn route(self) -> Route {
        Route::Plugins
    }

    fn confirmation_dialog(self) -> &'static str {
        match self {
            OptInOverlay::PluginContributionConfirm => "plugin-contribution-confirm",
            OptInOverlay::PluginInstallAssistant => "plugin-install",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct OverlaySelection {
    builtin: Vec<SnapshotOverlay>,
    opt_in: Vec<OptInOverlay>,
}

impl SnapshotPalette {
    fn id(self) -> &'static str {
        match self {
            SnapshotPalette::Graphite => "graphite",
            SnapshotPalette::Paper => "paper",
            SnapshotPalette::Tide => "tide",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SnapshotOptions {
    output_directory: PathBuf,
    routes: Vec<RouteSpec>,
    galleries: Vec<GallerySpec>,
    overlays: Vec<SnapshotOverlay>,
    opt_in_overlays: Vec<OptInOverlay>,
    modes: Vec<ResolvedMode>,
    locale: LocalePreference,
    window_size: WindowSize,
    palette: Option<SnapshotPalette>,
    style: Option<StyleTheme>,
}

fn default_routes() -> Vec<RouteSpec> {
    ROUTE_SPECS.to_vec()
}

fn default_galleries() -> Vec<GallerySpec> {
    GALLERY_SPECS.to_vec()
}

fn default_overlays() -> Vec<SnapshotOverlay> {
    SnapshotOverlay::ALL
        .into_iter()
        .filter(|overlay| *overlay != SnapshotOverlay::AssistantPluginToolApproval)
        .collect()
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

#[cfg(test)]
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

#[cfg(test)]
fn route_slug(route: Route) -> String {
    match route {
        Route::Welcome => "welcome".to_owned(),
        Route::Home => "home".to_owned(),
        Route::Projects => "projects".to_owned(),
        Route::Assets => "assets".to_owned(),
        Route::Plugins => "plugins".to_owned(),
        Route::Workspace => "workspace".to_owned(),
        Route::Settings(section) => format!("settings-{}", settings_section_slug(section)),
    }
}

fn snapshot_output_path(
    output_directory: &Path,
    locale: LocalePreference,
    mode: ResolvedMode,
    slug: &str,
) -> PathBuf {
    output_directory
        .join(locale_slug(locale))
        .join(mode_slug(mode))
        .join(format!("{slug}.png"))
}

fn overlay_output_path(
    output_directory: &Path,
    locale: LocalePreference,
    mode: ResolvedMode,
    overlay: SnapshotOverlay,
) -> PathBuf {
    slug_output_path(output_directory, locale, mode, overlay.slug())
}

fn slug_output_path(
    output_directory: &Path,
    locale: LocalePreference,
    mode: ResolvedMode,
    slug: &str,
) -> PathBuf {
    output_directory
        .join(locale_slug(locale))
        .join(mode_slug(mode))
        .join(format!("overlay-{slug}.png"))
}

fn normalize_token(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .replace(['_', '/', ':'], "-")
}

fn parse_route_token(token: &str) -> Result<Vec<RouteSpec>, String> {
    let normalized = normalize_token(token);
    if normalized == "settings" {
        return Ok(SettingsSection::ALL
            .into_iter()
            .filter_map(|section| {
                ROUTE_SPECS.iter().copied().find(|spec| {
                    spec.route == Route::Settings(section) && spec.fixture == FixtureState::Plain
                })
            })
            .collect());
    }
    if let Some(spec) = ROUTE_SPECS
        .iter()
        .chain(SEMANTIC_ROUTE_SPECS.iter())
        .chain(OPT_IN_ROUTE_SPECS.iter())
        .copied()
        .find(|spec| spec.slug == normalized || spec.aliases.contains(&normalized.as_str()))
    {
        return Ok(vec![spec]);
    }
    Err(format!("unknown route: {token}"))
}

fn push_gallery(selection: &mut RouteSelection, gallery: GallerySpec) {
    if !selection.galleries.contains(&gallery) {
        selection.galleries.push(gallery);
    }
}

fn parse_routes(value: &str) -> Result<RouteSelection, String> {
    let mut selection = RouteSelection::default();
    for item in value.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "all" => {
                return Ok(RouteSelection {
                    routes: default_routes(),
                    galleries: default_galleries(),
                });
            }
            "none" => return Ok(RouteSelection::default()),
            _ => {}
        }
        let normalized = normalize_token(trimmed);
        match normalized.as_str() {
            "design-gallery" => {
                for gallery in GALLERY_SPECS
                    .iter()
                    .filter(|gallery| gallery.style == StyleTheme::Precision)
                {
                    push_gallery(&mut selection, *gallery);
                }
                continue;
            }
            "design-gallery-tactile" => {
                for gallery in GALLERY_SPECS
                    .iter()
                    .filter(|gallery| gallery.style == StyleTheme::Tactile)
                {
                    push_gallery(&mut selection, *gallery);
                }
                continue;
            }
            _ => {}
        }
        if let Some(gallery) = GALLERY_SPECS
            .iter()
            .find(|gallery| gallery.slug == normalized.as_str())
        {
            push_gallery(&mut selection, *gallery);
            continue;
        }
        for route in parse_route_token(trimmed)? {
            if !selection.routes.contains(&route) {
                selection.routes.push(route);
            }
        }
    }
    if selection.routes.is_empty() && selection.galleries.is_empty() {
        return Err("--routes requires at least one route, 'all' or 'none'".to_owned());
    }
    Ok(selection)
}

fn parse_overlays(value: &str) -> Result<OverlaySelection, String> {
    let mut selection = OverlaySelection::default();
    for item in value.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "all" => {
                return Ok(OverlaySelection {
                    builtin: default_overlays(),
                    opt_in: Vec::new(),
                });
            }
            "none" => return Ok(OverlaySelection::default()),
            _ => {}
        }
        let normalized = normalize_token(trimmed);
        match normalized.as_str() {
            "plugin-contribution-confirm" => {
                let overlay = OptInOverlay::PluginContributionConfirm;
                if !selection.opt_in.contains(&overlay) {
                    selection.opt_in.push(overlay);
                }
                continue;
            }
            "plugin-install-assistant" => {
                let overlay = OptInOverlay::PluginInstallAssistant;
                if !selection.opt_in.contains(&overlay) {
                    selection.opt_in.push(overlay);
                }
                continue;
            }
            _ => {}
        }
        let overlay = SnapshotOverlay::from_slug(trimmed)?;
        if !selection.builtin.contains(&overlay) {
            selection.builtin.push(overlay);
        }
    }
    if selection.builtin.is_empty() && selection.opt_in.is_empty() {
        return Err("--overlays requires at least one overlay, 'all' or 'none'".to_owned());
    }
    Ok(selection)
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

fn parse_palette(value: &str) -> Result<SnapshotPalette, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "graphite" => Ok(SnapshotPalette::Graphite),
        "paper" => Ok(SnapshotPalette::Paper),
        "tide" => Ok(SnapshotPalette::Tide),
        _ => Err(format!(
            "unsupported palette: {value} (expected graphite, paper or tide)"
        )),
    }
}

fn parse_style(value: &str) -> Result<StyleTheme, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "precision" => Ok(StyleTheme::Precision),
        "tactile" => Ok(StyleTheme::Tactile),
        _ => Err(format!(
            "unsupported style: {value} (expected precision or tactile)"
        )),
    }
}

fn parse_window_size(value: &str) -> Result<WindowSize, String> {
    let invalid = || format!("invalid size: {value} (expected WIDTHxHEIGHT, e.g. 1280x800)");
    let (width, height) = value
        .trim()
        .to_ascii_lowercase()
        .split_once('x')
        .map(|(width, height)| (width.trim().parse::<u32>(), height.trim().parse::<u32>()))
        .ok_or_else(invalid)?;
    let window_size = WindowSize {
        width: width.map_err(|_| invalid())?,
        height: height.map_err(|_| invalid())?,
    };
    if window_size.width < MINIMUM_WINDOW_SIZE.width
        || window_size.height < MINIMUM_WINDOW_SIZE.height
    {
        return Err(format!(
            "size {value} is below the {}x{} minimum window",
            MINIMUM_WINDOW_SIZE.width, MINIMUM_WINDOW_SIZE.height
        ));
    }
    Ok(window_size)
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
    let mut routes: Option<RouteSelection> = None;
    let mut overlays: Option<OverlaySelection> = None;
    let mut modes: Option<Vec<ResolvedMode>> = None;
    let mut locale = LocalePreference::ZhCn;
    let mut window_size = DEFAULT_WINDOW_SIZE;
    let mut palette = None;
    let mut style = None;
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
            "--overlays" => {
                let value = next_flag_value("--overlays", inline, &mut iterator)?;
                overlays = Some(parse_overlays(&value)?);
            }
            "--modes" => {
                let value = next_flag_value("--modes", inline, &mut iterator)?;
                modes = Some(parse_modes(&value)?);
            }
            "--locale" => {
                let value = next_flag_value("--locale", inline, &mut iterator)?;
                locale = parse_locale(&value)?;
            }
            "--size" => {
                let value = next_flag_value("--size", inline, &mut iterator)?;
                window_size = parse_window_size(&value)?;
            }
            "--palette" => {
                let value = next_flag_value("--palette", inline, &mut iterator)?;
                palette = Some(parse_palette(&value)?);
            }
            "--style" => {
                let value = next_flag_value("--style", inline, &mut iterator)?;
                style = Some(parse_style(&value)?);
            }
            _ => return Err(format!("unknown argument: {argument}")),
        }
    }
    let output_directory =
        output_directory.ok_or_else(|| "missing required --out <dir> argument".to_owned())?;
    let selection = routes.unwrap_or_else(|| RouteSelection {
        routes: default_routes(),
        galleries: default_galleries(),
    });
    let overlays = overlays.unwrap_or_else(|| OverlaySelection {
        builtin: default_overlays(),
        opt_in: Vec::new(),
    });
    Ok(SnapshotOptions {
        output_directory,
        routes: selection.routes,
        galleries: selection.galleries,
        overlays: overlays.builtin,
        opt_in_overlays: overlays.opt_in,
        modes: modes.unwrap_or_else(default_modes),
        locale,
        window_size,
        palette,
        style,
    })
}

async fn prepare_reference_project(handle: &AppHandle, directory: &Path) -> Result<(), AppError> {
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.to_path_buf(), REFERENCE_PROJECT_NAME)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse("entities/linxiao.xml")?,
            REFERENCE_ENTITY_LINXIAO,
            None,
        )
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse("entities/inn.xml")?,
            REFERENCE_ENTITY_INN,
            None,
        )
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse(REFERENCE_DOCUMENT_FILE)?,
            REFERENCE_DOCUMENT_CONTENT,
            None,
        )
        .await?;
    handle.refresh_semantic_snapshot().await?;
    Ok(())
}

async fn prepare_semantic_sample(handle: &AppHandle, directory: &Path) -> Result<(), AppError> {
    handle
        .create_semantic_project(NewSemanticProject::new(
            directory.to_path_buf(),
            "Semantic Sample",
        ))
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse("entities/linxiao.xml")?,
            SEMANTIC_SAMPLE_ENTITY,
            None,
        )
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse("entities/inn.xml")?,
            SEMANTIC_SAMPLE_LOCATION,
            None,
        )
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse("canvases/main/nodes/shot01.xml")?,
            SEMANTIC_SAMPLE_GENERATION,
            None,
        )
        .await?;
    handle
        .write_project_file(
            &WorkspacePath::parse(REFERENCE_DOCUMENT_FILE)?,
            REFERENCE_DOCUMENT_CONTENT,
            None,
        )
        .await?;
    std::fs::create_dir_all(directory.join("media/imports")).map_err(|error| {
        AppError::builder(app::ErrorCode::from_static("app.io"))
            .source(error)
            .build()
    })?;
    image::RgbaImage::from_pixel(320, 200, image::Rgba([92, 126, 158, 255]))
        .save(directory.join("media/imports/linxiao-portrait.png"))
        .map_err(|error| {
            AppError::builder(app::ErrorCode::from_static("app.io"))
                .source(error)
                .build()
        })?;
    image::RgbaImage::from_pixel(320, 200, image::Rgba([158, 122, 92, 255]))
        .save(directory.join("media/imports/linxiao-costume.png"))
        .map_err(|error| {
            AppError::builder(app::ErrorCode::from_static("app.io"))
                .source(error)
                .build()
        })?;
    for (name, color) in [
        ("take-1.png", [92, 126, 158, 255]),
        ("take-2.png", [158, 122, 92, 255]),
        ("take-3.png", [122, 158, 92, 255]),
        ("take-4.png", [158, 92, 122, 255]),
    ] {
        image::RgbaImage::from_pixel(320, 180, image::Rgba(color))
            .save(directory.join("media/imports").join(name))
            .map_err(|error| {
                AppError::builder(app::ErrorCode::from_static("app.io"))
                    .source(error)
                    .build()
            })?;
    }
    let outputs = directory.join("media/outputs");
    std::fs::create_dir_all(&outputs).map_err(|error| {
        AppError::builder(app::ErrorCode::from_static("app.io"))
            .source(error)
            .build()
    })?;
    for name in ["shot-a.mp4", "shot-b.mp4"] {
        std::fs::write(outputs.join(name), snapshot_video_bytes()).map_err(|error| {
            AppError::builder(app::ErrorCode::from_static("app.io"))
                .source(error)
                .build()
        })?;
    }
    handle.refresh_semantic_snapshot().await?;
    Ok(())
}

async fn prepare_title_card_sample(handle: &AppHandle, directory: &Path) -> Result<(), AppError> {
    prepare_semantic_sample(handle, directory).await?;
    prepare_semantic_canvas_sample(handle).await?;
    handle
        .write_project_file(
            &WorkspacePath::parse("canvases/main/nodes/title_card.xml")?,
            SEMANTIC_SAMPLE_TITLE_CARD,
            None,
        )
        .await?;
    handle.refresh_semantic_snapshot().await?;
    Ok(())
}

async fn prepare_semantic_canvas_sample(handle: &AppHandle) -> Result<(), AppError> {
    handle
        .write_project_file(
            &WorkspacePath::parse("canvases/main/nodes/shot.xml")?,
            SEMANTIC_CANVAS_NODE,
            None,
        )
        .await?;
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json")?;
    let revision = handle.semantic_source_revision(&canvas_path)?;
    handle
        .write_project_file(&canvas_path, SEMANTIC_CANVAS_DOCUMENT, revision)
        .await?;
    handle.refresh_semantic_snapshot().await?;
    Ok(())
}

async fn prepare_spine_sample(handle: &AppHandle, directory: &Path) -> Result<(), AppError> {
    handle
        .create_semantic_project(NewSemanticProject::new(
            directory.to_path_buf(),
            "Spine Sample",
        ))
        .await?;
    for (id, kind, name) in [
        ("hero", "character", "林霄"),
        ("partner", "character", "苏晚"),
        ("inn", "location", "客栈"),
    ] {
        let entity = format!(
            "<entity id=\"{id}\" kind=\"{kind}\" name=\"{name}\">\n  <summary>{name}</summary>\n  <variant id=\"default\" name=\"Default\">\n    <desc>{name}</desc>\n  </variant>\n</entity>\n"
        );
        handle
            .write_project_file(
                &WorkspacePath::parse(&format!("entities/{id}.xml"))?,
                &entity,
                None,
            )
            .await?;
    }
    for (id, name, inputs, prompt) in [
        ("shot-01", "镜头1", &[("first-frame", "key-01")][..], "@{hero} 走进 @{inn}。"),
        (
            "shot-02",
            "镜头2",
            &[("sequence", "shot-01"), ("first-frame", "bridge-02")][..],
            "@{hero} 在 @{inn} 里坐下。",
        ),
        (
            "shot-03",
            "镜头3",
            &[("sequence", "shot-02"), ("reference-image", "mood")][..],
            "@{hero} 望向 @{inn} 的窗外。",
        ),
        ("shot-04", "镜头4", &[("first-frame", "key-04")][..], "@{hero} 遇见 @{partner}。"),
        (
            "shot-05",
            "镜头5",
            &[
                ("sequence", "shot-04"),
                ("reference-image", "mood"),
                ("reference-image", "pose-05"),
            ][..],
            "@{hero} 与 @{partner} 对峙。",
        ),
        ("shot-06", "镜头6", &[("sequence", "shot-05")][..], "@{hero} 转身离开。"),
    ] {
        let inputs: String = inputs
            .iter()
            .map(|(role, target)| format!("    <ref role=\"{role}\" target=\"{target}\" />\n"))
            .collect();
        let xml = format!(
            "<video-gen id=\"{id}\" name=\"{name}\">\n  <params provider=\"studio\" model=\"video-preview\" duration=\"5\" />\n  <inputs>\n{inputs}  </inputs>\n  <prompt>{prompt}</prompt>\n</video-gen>\n"
        );
        handle
            .write_project_file(
                &WorkspacePath::parse(&format!("canvases/main/nodes/{id}.xml"))?,
                &xml,
                None,
            )
            .await?;
    }
    for (id, name, target) in [
        ("score", "配乐", "shot-02"),
        ("footsteps", "脚步声", "shot-02"),
        ("rain", "雨声", "shot-06"),
    ] {
        let xml = format!(
            "<audio-gen id=\"{id}\" name=\"{name}\">\n  <params provider=\"studio\" model=\"audio-preview\" mode=\"music\" />\n  <prompt>@{{{target}}} {name}</prompt>\n</audio-gen>\n"
        );
        handle
            .write_project_file(
                &WorkspacePath::parse(&format!("canvases/main/nodes/{id}.xml"))?,
                &xml,
                None,
            )
            .await?;
    }
    for (id, name, inputs) in [
        ("key-01", "首帧1", ""),
        (
            "bridge-02",
            "衔接帧2",
            "  <inputs>\n    <ref role=\"reference-image\" target=\"shot-01\" />\n  </inputs>\n",
        ),
        ("key-04", "首帧4", ""),
        ("pose-05", "姿势5", ""),
        ("mood", "雨夜气氛", ""),
        ("still-2", "定妆照2", ""),
        ("still-10", "定妆照10", ""),
    ] {
        let xml = format!(
            "<image-gen id=\"{id}\" name=\"{name}\">\n  <params provider=\"studio\" model=\"image-preview\" />\n{inputs}  <prompt>{name}</prompt>\n</image-gen>\n"
        );
        handle
            .write_project_file(
                &WorkspacePath::parse(&format!("canvases/main/nodes/{id}.xml"))?,
                &xml,
                None,
            )
            .await?;
    }
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json")?;
    let revision = handle.semantic_source_revision(&canvas_path)?;
    handle
        .write_project_file(&canvas_path, &spine_canvas_document(), revision)
        .await?;
    handle.refresh_semantic_snapshot().await?;
    Ok(())
}

fn spine_canvas_document() -> String {
    let layout: serde_json::Map<String, serde_json::Value> = [
        ("shot-01", 0, 90),
        ("shot-02", 520, 180),
        ("shot-03", 1040, 0),
        ("shot-04", 1560, 90),
        ("shot-05", 2080, 180),
        ("shot-06", 2600, 0),
        ("key-01", -360, 160),
        ("bridge-02", 260, 480),
        ("key-04", 1300, 480),
        ("pose-05", 1820, 480),
        ("mood", 780, 700),
        ("score", 2960, 480),
        ("footsteps", 520, 900),
        ("rain", 2600, 700),
        ("still-10", 0, 1500),
        ("still-2", 360, 1500),
    ]
    .into_iter()
    .map(|(id, x, y)| (id.to_owned(), json!({"position": {"x": x, "y": y}})))
    .collect();
    let document = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "主画布",
        "layout": layout,
        "nodes": [
            {
                "id": "note-rhythm",
                "type": "note",
                "position": {"x": 780, "y": 1500},
                "data": {"text": "节奏：前三个镜头慢，后三个镜头快。"}
            },
            {
                "id": "note-light",
                "type": "note",
                "position": {"x": 1140, "y": 1500},
                "data": {"text": "全片保持雨夜的冷色光。"}
            }
        ]
    });
    format!("{document:#}\n")
}

async fn prepare_assistant_references_project(
    handle: &AppHandle,
    directory: &Path,
) -> Result<(), AppError> {
    prepare_semantic_sample(handle, directory).await?;
    prepare_assistant_references_sample(handle).await
}

async fn prepare_assistant_references_sample(handle: &AppHandle) -> Result<(), AppError> {
    for (id, name, layout) in [
        (
            "ep01",
            "第一集",
            r#"{"ep01-shot02":{"position":{"x":320,"y":160}}}"#,
        ),
        ("scene01", "海报画布", "{}"),
        ("a", "分镜甲", "{}"),
        ("b", "分镜乙", "{}"),
    ] {
        let path = WorkspacePath::parse(&format!("canvases/{id}/canvas.json"))?;
        let document = format!(
            r#"{{"openflowCanvas":true,"version":3,"id":"{id}","name":"{name}","layout":{layout},"nodes":[]}}"#
        );
        handle.write_project_file(&path, &document, None).await?;
    }
    for (path, text) in [
        (
            "canvases/ep01/nodes/ep01-shot02.xml",
            ASSISTANT_REFERENCES_EP01_NODE,
        ),
        (
            "canvases/ep01/results/ep01-shot02.json",
            r#"{"version":2,"node":"ep01-shot02","src":"media/outputs/ep01-shot02.mp4"}"#,
        ),
        (
            "canvases/scene01/nodes/poster.xml",
            ASSISTANT_REFERENCES_POSTER_NODE,
        ),
        ("canvases/a/nodes/shared-shot.xml", ASSISTANT_REFERENCES_SHARED_NODE),
        ("canvases/b/nodes/shared-shot.xml", ASSISTANT_REFERENCES_SHARED_NODE),
        (
            "entities/rainy-night-inn-keeper.xml",
            ASSISTANT_REFERENCES_LONG_ENTITY,
        ),
    ] {
        handle
            .write_project_file(&WorkspacePath::parse(path)?, text, None)
            .await?;
    }
    handle.refresh_semantic_snapshot().await?;
    Ok(())
}

fn prepare_canvas_candidate_strip_fixture(
    runtime: &tokio::runtime::Runtime,
    handle: &AppHandle,
    provider: &ScriptedMediaProvider,
) -> Result<(), String> {
    let canvas = app::SymbolId::parse("main").map_err(|error| format!("{error:?}"))?;
    let symbol = app::SymbolId::parse("shot").map_err(|error| format!("{error:?}"))?;
    let node = app::NodeKey::new(app::SymbolScope::Canvas(canvas), symbol);
    let assets = [
        [158_u8, 122, 92, 255],
        [122, 158, 92, 255],
        [92, 126, 158, 255],
    ]
    .into_iter()
    .enumerate()
    .map(|(index, color)| {
        app::GeneratedMedia::new(
            index,
            app::MediaType::Image,
            app::MediaSource::Bytes(fixture_png(color)),
            "image/png",
        )
    })
    .collect::<Vec<_>>();
    provider.push_generation(Ok::<_, app::test_support::ProviderError>(assets));
    let request = app::MediaRequest::Image(app::ImageRequest::new(
        app::MediaSelection::new("snapshot-media", "snapshot-image"),
        "雨夜客栈门口，灯笼映着湿漉漉的石阶。",
    ));
    runtime.block_on(async move {
        let takes = handle
            .semantic_generation_execute_media_for_test(
                node.clone(),
                app::TaskId::new(),
                request,
            )
            .await
            .map_err(|error| format!("{error:?}"))?;
        if takes.len() < 3 {
            return Err(format!(
                "candidate strip fixture expected 3 takes, got {}",
                takes.len()
            ));
        }
        let epoch = handle
            .project_epoch()
            .map_err(|error| format!("{error:?}"))?;
        handle
            .adopt_semantic_take(
                app::AdoptSemanticTake::new(epoch, node, takes[0].id().clone()),
                Default::default(),
            )
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok(())
    })
}

fn sample_media_descriptor() -> ProviderDescriptor {
    let mut descriptor = ProviderDescriptor::new("snapshot-media", "Snapshot Media", "1.0.0");
    descriptor.models = vec![
        ProviderModel::new("snapshot-image", "Snapshot Image", ProviderModelType::Image),
        ProviderModel::new("snapshot-video", "Snapshot Video", ProviderModelType::Video),
    ];
    descriptor.rules = vec![
        json!({
            "field": "baseUrl",
            "label": "Endpoint",
            "type": "input",
            "required": true,
            "value": "https://media.example.invalid/v1"
        }),
        json!({
            "field": "steps",
            "label": "Steps",
            "type": "number",
            "value": 30,
            "minimum": 1,
            "maximum": 60
        }),
        json!({
            "field": "stream",
            "label": "Stream results",
            "type": "boolean",
            "value": true
        }),
        json!({
            "field": "region",
            "label": "Region",
            "type": "select",
            "value": "global",
            "options": [
                { "value": "global", "label": "Global" },
                { "value": "eu", "label": "Europe" }
            ]
        }),
    ];
    descriptor.supports_price = true;
    descriptor.supports_balance = false;
    descriptor
}

async fn pin_sample_project_timestamps(handle: &AppHandle) -> Result<(), AppError> {
    let settings = handle.settings().await?;
    let Some(list) = settings
        .value("settings")
        .and_then(|root| root.pointer("/stores/openflow.projectList/projectList"))
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    let last_opened = ui::snapshot::snapshot_now_millis().saturating_sub(60_000);
    let list = list
        .iter()
        .map(|entry| match entry {
            Value::Object(object) => {
                let mut object = object.clone();
                object.insert("lastOpenedAt".to_owned(), Value::from(last_opened));
                Value::Object(object)
            }
            other => other.clone(),
        })
        .collect();
    handle
        .update_settings(
            settings.revision().clone(),
            SettingsPatch::default().with_path(
                vec![
                    "settings".to_owned(),
                    "stores".to_owned(),
                    "openflow.projectList".to_owned(),
                    "projectList".to_owned(),
                ],
                Value::Array(list),
            ),
        )
        .await?;
    Ok(())
}

fn media_fixture_selected(options: &SnapshotOptions) -> bool {
    options.routes.iter().any(|route| {
        route.slug == "settings-media-models" || route.fixture == FixtureState::MediaAddProvider
    }) || options.overlays.iter().any(|overlay| {
        matches!(
            overlay,
            SnapshotOverlay::SettingsMediaConfigure | SnapshotOverlay::SettingsMediaCostReminder
        )
    })
}

async fn seed_sample_media_settings(handle: &AppHandle) -> Result<(), String> {
    let settings = handle
        .media_provider_settings()
        .await
        .map_err(|error| format!("media provider settings unavailable: {error:?}"))?;
    let sample_values = json!({
        "baseUrl": "https://media.example.invalid/v1",
        "steps": 30,
        "stream": true,
        "region": "global"
    });
    let Some(sample_values) = sample_values.as_object().cloned() else {
        return Err("invalid sample media settings".to_owned());
    };
    handle
        .apply_media_provider_settings(
            settings.revision().clone(),
            MediaProviderChange::Configure {
                provider: "snapshot-media".to_owned(),
                settings: sample_values,
                api_key: Some("snapshot-key".to_owned()),
                confirm_loopback: false,
            },
        )
        .await
        .map_err(|error| format!("failed to configure the sample media provider: {error:?}"))?;
    Ok(())
}

fn media_plugin_source_selected(options: &SnapshotOptions) -> bool {
    options.routes.iter().any(|route| {
        route.slug == "settings-media-models" || route.fixture == FixtureState::MediaAddProvider
    })
}

async fn seed_sample_plugin_media_source(
    harness: &TestAppHarness,
    handle: &AppHandle,
) -> Result<(), String> {
    let installed = harness
        .install_plugin_fixture("example.media-provider-v11")
        .await
        .map_err(|error| format!("failed to install example.media-provider-v11: {error:?}"))?;
    let settings = handle
        .media_provider_settings()
        .await
        .map_err(|error| format!("media provider settings unavailable: {error:?}"))?;
    let choices = handle
        .plugin_media_provider_choices()
        .await
        .map_err(|error| format!("plugin media provider choices unavailable: {error:?}"))?;
    let Some(choice) = choices
        .iter()
        .find(|choice| choice.plugin() == installed.plugin())
    else {
        return Err(format!(
            "{} exposes no selectable media provider; its catalog provider id must match its contribution id",
            installed.plugin().as_str()
        ));
    };
    handle
        .apply_media_provider_settings(
            settings.revision().clone(),
            MediaProviderChange::SelectPlugin {
                provider: choice.provider_id().to_owned(),
                plugin: choice.plugin().clone(),
                package_digest: installed.digest().to_hex(),
            },
        )
        .await
        .map_err(|error| format!("failed to select the example media provider: {error:?}"))?;
    Ok(())
}

async fn seed_sample_text_provider(handle: &AppHandle) -> Result<(), String> {
    let settings = handle
        .text_provider_settings()
        .await
        .map_err(|error| format!("text provider settings unavailable: {error:?}"))?;
    let api_url = "https://api.example.invalid/v1"
        .parse()
        .map_err(|error| format!("invalid sample provider URL: {error}"))?;
    let config = ProviderConfig::new("snapshot-provider", api_url, Protocol::OpenAiCompletions)
        .with_label("Snapshot Provider")
        .with_models(vec![ModelConfig::new("snapshot-model", "Snapshot Model")]);
    handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config,
                api_key: None,
            },
        )
        .await
        .map_err(|error| format!("sample text provider rejected: {error:?}"))?;
    Ok(())
}

fn settle(cx: &HeadlessAppContext, duration: Duration) {
    std::thread::sleep(duration);
    cx.advance_clock(duration);
    cx.run_until_parked();
}

fn move_pointer(position: (f32, f32)) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(position.0), px(position.1)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    })
}

fn pump_frames(
    window_handle: AnyWindowHandle,
    frame_count: usize,
    pointer: Option<(f32, f32)>,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    for _ in 0..frame_count {
        cx.run_until_parked();
        cx.update_window(window_handle, |_, window, cx| {
            if let Some(pointer) = pointer {
                window.dispatch_event(move_pointer(pointer), cx);
            }
            window.simulate_next_frame(cx);
            let arena = window.draw(cx);
            arena.clear(cx);
        })
        .map_err(|error| format!("window unavailable while drawing frame: {error}"))?;
        settle(cx, FRAME_STEP_DELAY);
    }
    Ok(())
}

fn dispatch_pointer_click(
    window_handle: AnyWindowHandle,
    position: (f32, f32),
    button: MouseButton,
    click_count: usize,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let position = point(px(position.0), px(position.1));
    cx.update_window(window_handle, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                click_count,
                ..MouseDownEvent::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                click_count,
                ..MouseUpEvent::default()
            }),
            cx,
        );
        window.simulate_next_frame(cx);
        let arena = window.draw(cx);
        arena.clear(cx);
    })
    .map_err(|error| format!("window unavailable while dispatching pointer input: {error}"))
}

fn reset_overlays(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    cx.update_window(window_handle, |_, window, cx| window.close_all_dialogs(cx))
        .map_err(|error| format!("window unavailable while closing dialogs: {error}"))?;
    dispatch_pointer_click(window_handle, DISMISS_POINT, MouseButton::Left, 1, cx)?;
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)
}

#[derive(Clone, Copy, Debug)]
enum PointerGesture {
    None,
    Hover((f32, f32)),
    RightClick((f32, f32)),
    RightClickCard(&'static str),
    RightClickElement(&'static str),
    RightClickWorkspaceTab,
    ClickElement(&'static str),
}

fn primary_button_point(window_size: WindowSize) -> (f32, f32) {
    let main_center_x = SIDEBAR_WIDTH + (window_size.width as f32 - SIDEBAR_WIDTH) / 2.0;
    let main_center_y = window_size.height as f32 / 2.0;
    (
        main_center_x + PRIMARY_BUTTON_OFFSET_FROM_MAIN_CENTER.0,
        main_center_y + PRIMARY_BUTTON_OFFSET_FROM_MAIN_CENTER.1,
    )
}

fn canvas_blank_point(window_size: WindowSize) -> (f32, f32) {
    if window_size.width < COMPACT_PANEL_MAX_WIDTH as u32 {
        COMPACT_CANVAS_EMPTY_POINT
    } else {
        CANVAS_EMPTY_POINT
    }
}

fn overlay_gesture(overlay: SnapshotOverlay, window_size: WindowSize) -> PointerGesture {
    match overlay {
        SnapshotOverlay::CanvasContextMenu => {
            PointerGesture::RightClick(canvas_blank_point(window_size))
        }
        SnapshotOverlay::CanvasNodeContextMenu => {
            PointerGesture::RightClickCard("semantic-card-shot")
        }
        SnapshotOverlay::CanvasAddNodeMenu => PointerGesture::ClickElement("semantic-canvas-add"),
        SnapshotOverlay::WorkspaceFileTreeContextMenu => {
            PointerGesture::RightClickElement("file-tree-row-canvases")
        }
        SnapshotOverlay::WorkspaceTabContextMenu => PointerGesture::RightClickWorkspaceTab,
        SnapshotOverlay::HoverPrimaryButton => {
            PointerGesture::Hover(primary_button_point(window_size))
        }
        SnapshotOverlay::CanvasPluginNodeMenu => {
            PointerGesture::RightClickCard("semantic-card-shot")
        }
        SnapshotOverlay::PluginPermission
        | SnapshotOverlay::PluginUninstall
        | SnapshotOverlay::PluginDeleteData
        | SnapshotOverlay::PluginActionPermission
        | SnapshotOverlay::NewProject
        | SnapshotOverlay::CommandPalette
        | SnapshotOverlay::QuickOpen
        | SnapshotOverlay::SettingsAddConnector
        | SnapshotOverlay::SettingsTextProviderEditor
        | SnapshotOverlay::SettingsTextModelEditor
        | SnapshotOverlay::SettingsMediaConfigure
        | SnapshotOverlay::SettingsMediaCostReminder
        | SnapshotOverlay::SettingsLogsExport
        | SnapshotOverlay::WorkspaceFileRename
        | SnapshotOverlay::WorkspaceFileDeleteConfirm
        | SnapshotOverlay::WorkspaceFilesDeleteConfirm
        | SnapshotOverlay::ProjectsRename
        | SnapshotOverlay::ProjectsDelete
        | SnapshotOverlay::LegacyMigration
        | SnapshotOverlay::LegacyMigrationResult
        | SnapshotOverlay::MediaViewer
        | SnapshotOverlay::MediaViewerCompare
        | SnapshotOverlay::TaskCenter
        | SnapshotOverlay::WorkspaceVersionHistory
        | SnapshotOverlay::WorkspaceTrash
        | SnapshotOverlay::AssistantPluginToolApproval => PointerGesture::None,
    }
}

fn gesture_position(gesture: PointerGesture) -> (f32, f32) {
    match gesture {
        PointerGesture::None
        | PointerGesture::RightClickCard(_)
        | PointerGesture::RightClickElement(_)
        | PointerGesture::RightClickWorkspaceTab
        | PointerGesture::ClickElement(_) => POINTER_AWAY,
        PointerGesture::Hover(position) | PointerGesture::RightClick(position) => position,
    }
}

fn open_overlay(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    overlay: SnapshotOverlay,
    window_size: WindowSize,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let gesture = overlay_gesture(overlay, window_size);
    let pointer = gesture_position(gesture);
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.navigate(overlay.route(), cx));
        cx.refresh_windows();
    });
    if overlay.route() == Route::Workspace {
        reset_snapshot_panels(shell, cx);
        open_snapshot_canvas(window_handle, shell, cx);
    }
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(pointer), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    match gesture {
        PointerGesture::None => {
            let opened = cx.update_window(window_handle, |_, window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.snapshot_open_overlay(overlay, Some("canvases/main/canvas.json"), window, cx)
                })
            });
            opened
                .map_err(|error| format!("window unavailable for {}: {error}", overlay.slug()))?
                .map_err(|error| format!("failed to open {}: {error}", overlay.slug()))?;
        }
        PointerGesture::Hover(_) => {}
        PointerGesture::RightClickCard(id) => {
            let position = cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id).map(|card| card.bounds().center())
            })
            .map_err(|error| format!("window unavailable while locating {id}: {error}"))?
            .ok_or_else(|| format!("missing canvas card {id}"))?;
            dispatch_pointer_click(
                window_handle,
                (f32::from(position.x), f32::from(position.y)),
                MouseButton::Right,
                1,
                cx,
            )?;
        }
        PointerGesture::RightClickElement(id) => {
            let position = cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id).map(|element| element.bounds().center())
            })
            .map_err(|error| format!("window unavailable while locating {id}: {error}"))?
            .ok_or_else(|| format!("missing snapshot element {id}"))?;
            dispatch_pointer_click(
                window_handle,
                (f32::from(position.x), f32::from(position.y)),
                MouseButton::Right,
                1,
                cx,
            )?;
        }
        PointerGesture::RightClickWorkspaceTab => {
            let scope = ElementId::from("workspace-tabs");
            let tab_id = ElementId::from(0usize);
            let position = cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window
                    .elements()
                    .into_iter()
                    .find(|element| {
                        let path = element.path();
                        path.contains(&scope) && path.last() == Some(&tab_id)
                    })
                    .map(|element| element.bounds().center())
            })
            .map_err(|error| format!("window unavailable while locating workspace tab: {error}"))?
            .ok_or_else(|| "missing workspace tab".to_owned())?;
            dispatch_pointer_click(
                window_handle,
                (f32::from(position.x), f32::from(position.y)),
                MouseButton::Right,
                1,
                cx,
            )?;
        }
        PointerGesture::RightClick(position) => {
            dispatch_pointer_click(window_handle, position, MouseButton::Right, 1, cx)?;
        }
        PointerGesture::ClickElement(id) => {
            cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                if window.try_find(id).is_none() {
                    return Err(format!("missing snapshot control {id}"));
                }
                window.click(id, cx);
                Ok(())
            })
            .map_err(|error| format!("window unavailable while clicking {id}: {error}"))??;
        }
    }
    settle(cx, ROUTE_SETTLE_DELAY);
    cx.update(|cx| cx.refresh_windows());
    let settle_pointer = match gesture {
        PointerGesture::Hover(fallback) => {
            if hover_primary_button(window_handle, cx)? {
                None
            } else {
                Some(fallback)
            }
        }
        PointerGesture::None
        | PointerGesture::RightClick(_)
        | PointerGesture::RightClickCard(_)
        | PointerGesture::RightClickElement(_)
        | PointerGesture::RightClickWorkspaceTab
        | PointerGesture::ClickElement(_) => Some(pointer),
    };
    pump_frames(window_handle, POST_SETTLE_FRAMES, settle_pointer, cx)?;
    Ok(())
}

fn hover_primary_button(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<bool, String> {
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        if window.try_find("welcome-new").is_none() {
            return Ok(false);
        }
        window.hover("welcome-new", cx);
        Ok(true)
    })
    .map_err(|error| format!("window unavailable while hovering the primary button: {error}"))?
}

fn hovered_cursor_style(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Option<String> {
    let window_id = window_handle.window_id().as_u64();
    cx.update(|cx| {
        cx.debug_state()
            .get("windows")?
            .as_array()?
            .iter()
            .find(|window| window.get("id").and_then(serde_json::Value::as_u64) == Some(window_id))?
            .get("cursor_style")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    })
}

fn resize_snapshot_window(
    window_handle: AnyWindowHandle,
    width: u32,
    height: u32,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    cx.update_window(window_handle, |_, window, cx| {
        window.resize(size(px(width as f32), px(height as f32)));
        window.bounds_changed(cx);
    })
    .map_err(|error| format!("failed to resize snapshot window: {error}"))
}

struct SnapshotProjects<'a> {
    handle: &'a AppHandle,
    runtime: &'a tokio::runtime::Runtime,
    sample_directory: &'a Path,
    reference_directory: &'a Path,
    spine_directory: &'a Path,
    assistant_references_directory: &'a Path,
    title_card_directory: &'a Path,
    playback_duration_override: &'a SnapshotPlaybackDurationOverride,
}

struct CaptureEnvironment<'a> {
    shell: &'a Entity<AppShell>,
    preferences: &'a Entity<UiPreferences>,
    harness: &'a TestAppHarness,
    projects: &'a SnapshotProjects<'a>,
    options: &'a SnapshotOptions,
}

fn switch_snapshot_project(
    projects: &SnapshotProjects<'_>,
    directory: &Path,
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    projects
        .runtime
        .block_on(
            projects
                .handle
                .open_semantic_project(ProjectLocation::new(directory.to_path_buf())),
        )
        .map_err(|error| format!("failed to switch snapshot project: {error:?}"))?;
    cx.update(|cx| cx.refresh_windows());
    settle(cx, ROUTE_SETTLE_DELAY);
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)
}

fn open_reference_document(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let path = WorkspacePath::parse(REFERENCE_DOCUMENT_FILE)
        .map_err(|error| format!("invalid reference document path: {error:?}"))?;
    cx.update_window(window_handle, |_, window, cx| {
        let workspace = shell
            .read(cx)
            .workspace()
            .cloned()
            .ok_or_else(|| "workspace unavailable for the reference document".to_owned())?;
        workspace.update(cx, |workspace, cx| {
            workspace.open_target(WorkspaceTabTarget::Document(path), window, cx);
        });
        Ok(())
    })
    .map_err(|error| format!("window unavailable while opening the reference document: {error}"))?
}

fn dispatch_key(
    window_handle: AnyWindowHandle,
    key: &str,
    key_char: Option<&str>,
    modifiers: Modifiers,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let keystroke = Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char: key_char.map(str::to_owned),
    };
    cx.update_window(window_handle, |_, window, cx| {
        window.dispatch_keystroke(keystroke, cx);
        window.simulate_next_frame(cx);
        let arena = window.draw(cx);
        arena.clear(cx);
    })
    .map_err(|error| format!("window unavailable while dispatching a snapshot key: {error}"))
}

fn snapshot_control_modifiers() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        platform: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

fn reference_completion_ready(
    window: &Window,
    candidate_count: usize,
    label: &str,
    address: &str,
    preview: &str,
) -> bool {
    let visible = |id: &'static str| {
        window
            .try_find(id)
            .is_some_and(|snapshot| snapshot.visible())
    };
    let selected_row = format!("doc-mention-picker-{address}");
    candidate_count > 0
        && !label.is_empty()
        && !address.is_empty()
        && !preview.is_empty()
        && visible("doc-mention-overlay")
        && visible("doc-mention-picker")
        && visible("doc-mention-picker-count")
        && visible("doc-mention-picker-linxiao")
        && visible("doc-mention-picker-inn")
        && visible("doc-mention-picker-preview-name")
        && visible("doc-mention-picker-preview-address")
        && visible("doc-mention-picker-preview-text")
        && visible("doc-mention-picker-hint")
        && window
            .try_find(selected_row)
            .is_some_and(|snapshot| snapshot.visible() && snapshot.selected() == Some(true))
}

fn open_reference_completion(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let mut editor_focused = false;
    for _ in 0..300 {
        let focused = cx
            .update_window(window_handle, |_, window, cx| {
                let Some(workspace) = shell.read(cx).workspace().cloned() else {
                    return false;
                };
                let Some(document) = workspace.read(cx).document_panel().cloned() else {
                    return false;
                };
                document.update(cx, |document, cx| {
                    document.snapshot_focus_reference_editor(window, cx)
                })
            })
            .map_err(|error| {
                format!("window unavailable while focusing the reference editor: {error}")
            })?;
        if focused {
            editor_focused = true;
            break;
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    if !editor_focused {
        return Err("reference editor did not become ready for the reference picker".to_owned());
    }
    pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    dispatch_key(window_handle, "end", None, snapshot_control_modifiers(), cx)?;
    dispatch_key(window_handle, "@", Some("@"), Modifiers::default(), cx)?;
    let mut picker_ready = false;
    for _ in 0..300 {
        let completion = cx.update(|cx| {
            shell
                .read(cx)
                .workspace()
                .and_then(|workspace| workspace.read(cx).document_panel())
                .and_then(|document| {
                    document
                        .read(cx)
                        .snapshot_reference_completion()
                        .map(|(count, selected)| {
                            (
                                count,
                                selected.label().to_owned(),
                                selected.address().to_owned(),
                                selected.preview().to_owned(),
                            )
                        })
                })
        });
        let rendered_ready = match completion {
            Some((count, label, address, preview)) => cx
                .update_window(window_handle, |_, window, _| {
                    reference_completion_ready(window, count, &label, &address, &preview)
                })
                .map_err(|error| {
                    format!("window unavailable while waiting for the reference picker: {error}")
                })?,
            None => false,
        };
        if rendered_ready {
            picker_ready = true;
            break;
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    if !picker_ready {
        return Err(
            "reference picker did not render its visible count, highlighted preview and hints"
                .to_owned(),
        );
    }
    settle(cx, ROUTE_SETTLE_DELAY);
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)
}

fn ensure_reference_project(projects: &SnapshotProjects<'_>) -> Result<(), String> {
    if projects.reference_directory.join("openflow.toml").exists() {
        return Ok(());
    }
    projects
        .runtime
        .block_on(prepare_reference_project(
            projects.handle,
            projects.reference_directory,
        ))
        .map_err(|error| format!("failed to prepare reference project: {error:?}"))
}

fn ensure_spine_project(projects: &SnapshotProjects<'_>) -> Result<(), String> {
    if projects.spine_directory.join("openflow.toml").exists() {
        let canvas_path = projects
            .spine_directory
            .join("canvases/main/canvas.json");
        return std::fs::write(canvas_path, spine_canvas_document())
            .map_err(|error| format!("failed to reset spine canvas: {error}"));
    }
    std::fs::create_dir_all(projects.spine_directory).map_err(|error| {
        format!(
            "failed to create spine project directory {}: {error}",
            projects.spine_directory.display()
        )
    })?;
    projects
        .runtime
        .block_on(prepare_spine_sample(
            projects.handle,
            projects.spine_directory,
        ))
        .map_err(|error| format!("failed to prepare spine project: {error:?}"))
}

fn set_spine_source_clip(directory: &Path, adopted: bool) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("failed to set the spine source clip: {error}");
    let result = directory.join("canvases/main/results/shot-01.json");
    if !adopted {
        return match std::fs::remove_file(&result) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
            Ok(()) | Err(_) => Ok(()),
        };
    }
    let outputs = directory.join("media/outputs");
    std::fs::create_dir_all(&outputs).map_err(failed)?;
    std::fs::create_dir_all(directory.join("canvases/main/results")).map_err(failed)?;
    std::fs::write(outputs.join("shot-01.mp4"), snapshot_video_bytes()).map_err(failed)?;
    let adoption = json!({"version": 2, "node": "shot-01", "src": "media/outputs/shot-01.mp4"});
    std::fs::write(result, adoption.to_string()).map_err(failed)?;
    std::fs::File::open(directory.join("canvases/main/nodes/shot-02.xml"))
        .and_then(|node| {
            node.set_times(std::fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH))
        })
        .map_err(failed)
}

fn open_snapshot_prompt_help(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    for _ in 0..300 {
        let opened = cx
            .update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                let ready = window.try_find("generation-prompt-outdated").is_some()
                    && window
                        .try_find("generation-ai-help")
                        .is_some_and(|button| button.disabled() != Some(true));
                if ready {
                    window.click("generation-ai-help", cx);
                }
                ready
            })
            .map_err(|error| format!("window unavailable while opening AI help: {error}"))?;
        if opened {
            settle(cx, ROUTE_SETTLE_DELAY);
            return pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx);
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    Err("the outdated prompt notice did not appear".to_owned())
}

fn arrange_spine_snapshot_canvas(
    window_handle: AnyWindowHandle,
    environment: &CaptureEnvironment<'_>,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json")
        .map_err(|error| format!("invalid spine canvas path: {error:?}"))?;
    let before = environment
        .projects
        .runtime
        .block_on(environment.projects.handle.read_project_file(&canvas_path))
        .map_err(|error| format!("failed to read spine canvas: {error:?}"))?;
    let mut clicked = false;
    for _ in 0..300 {
        let ready = cx
            .update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                if window.try_find("semantic-card-shot-01").is_none()
                    || window.try_find("semantic-canvas-arrange").is_none()
                {
                    return false;
                }
                window.click("semantic-canvas-arrange", cx);
                true
            })
            .map_err(|error| {
                format!("window unavailable while arranging the spine canvas: {error}")
            })?;
        if ready {
            clicked = true;
            break;
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    if !clicked {
        return Err("spine canvas arrange control never became ready".to_owned());
    }
    let mut changed = false;
    for _ in 0..300 {
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        let current = environment
            .projects
            .runtime
            .block_on(environment.projects.handle.read_project_file(&canvas_path))
            .map_err(|error| format!("failed to read arranged spine canvas: {error:?}"))?;
        if current != before {
            changed = true;
            break;
        }
    }
    if !changed {
        return Err("spine canvas arrangement was not saved".to_owned());
    }
    let mut fitted = false;
    for _ in 0..300 {
        let ready = cx
            .update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                if window.try_find("semantic-canvas-fit").is_none() {
                    return false;
                }
                window.click("semantic-canvas-fit", cx);
                true
            })
            .map_err(|error| {
                format!("window unavailable while fitting the spine canvas: {error}")
            })?;
        if ready {
            fitted = true;
            break;
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    if !fitted {
        return Err("spine canvas fit control never became ready".to_owned());
    }
    settle(cx, Duration::from_millis(200));
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    Ok(())
}

fn prepare_spine_snapshot_state(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    environment: &CaptureEnvironment<'_>,
    slug: &str,
    cx: &mut HeadlessAppContext,
) -> Result<(f32, f32), String> {
    if slug == "canvas-arrange-spine-refused" {
        click_spine_card(window_handle, SPINE_FIRST_SHOT_CARD, Modifiers::default(), cx)?;
        click_spine_card(window_handle, SPINE_THIRD_SHOT_CARD, Modifiers::shift(), cx)?;
        cx.update_window(window_handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("semantic-canvas-arrange", cx);
            window.render_frame(cx);
        })
        .map_err(|error| format!("window unavailable while arranging two shots: {error}"))?;
        return Ok(POINTER_AWAY);
    }
    arrange_spine_snapshot_canvas(window_handle, environment, cx)?;
    match slug {
        "canvas-arrange-spine-hover" => {
            let pointer = spine_card_header(window_handle, SPINE_SHARED_CHARACTER_CARD, cx)?;
            pump_frames(window_handle, POST_SETTLE_FRAMES, Some(pointer), cx)?;
            settle(cx, ROUTE_SETTLE_DELAY);
            Ok(pointer)
        }
        "canvas-arrange-spine-selected" => {
            click_spine_card(
                window_handle,
                SPINE_SHARED_CHARACTER_CARD,
                Modifiers::default(),
                cx,
            )?;
            cx.update(|cx| {
                if let Some(workspace) = shell.read(cx).workspace().cloned() {
                    workspace.update(cx, |workspace, cx| workspace.close_inspector(cx));
                }
            });
            settle(cx, ROUTE_SETTLE_DELAY);
            Ok(POINTER_AWAY)
        }
        _ => Ok(POINTER_AWAY),
    }
}

fn spine_card_header(
    window_handle: AnyWindowHandle,
    card: &'static str,
    cx: &mut HeadlessAppContext,
) -> Result<(f32, f32), String> {
    for _ in 0..300 {
        let bounds = cx
            .update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(card).map(|element| snapshot_rect(element.bounds()))
            })
            .map_err(|error| format!("window unavailable while finding {card}: {error}"))?;
        if let Some((left, top, width, height)) = bounds {
            return Ok((left + width / 2.0, top + height / 8.0));
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    Err(format!(
        "{card} is not on screen; use a larger --size so that the board fits at 45% zoom or more"
    ))
}

fn click_spine_card(
    window_handle: AnyWindowHandle,
    card: &'static str,
    modifiers: Modifiers,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let header = spine_card_header(window_handle, card, cx)?;
    let position = point(px(header.0), px(header.1));
    cx.update_window(window_handle, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                ..MouseDownEvent::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                ..MouseUpEvent::default()
            }),
            cx,
        );
    })
    .map_err(|error| format!("window unavailable while clicking {card}: {error}"))?;
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)
}

fn ensure_assistant_references_project(projects: &SnapshotProjects<'_>) -> Result<(), String> {
    if projects
        .assistant_references_directory
        .join("openflow.toml")
        .exists()
    {
        return Ok(());
    }
    projects
        .runtime
        .block_on(prepare_assistant_references_project(
            projects.handle,
            projects.assistant_references_directory,
        ))
        .map_err(|error| format!("failed to prepare assistant references project: {error:?}"))
}

fn ensure_title_card_project(projects: &SnapshotProjects<'_>) -> Result<(), String> {
    if projects.title_card_directory.join("openflow.toml").exists() {
        return Ok(());
    }
    projects
        .runtime
        .block_on(prepare_title_card_sample(
            projects.handle,
            projects.title_card_directory,
        ))
        .map_err(|error| format!("failed to prepare title card project: {error:?}"))
}

fn reset_snapshot_panels(shell: &Entity<AppShell>, cx: &mut HeadlessAppContext) {
    cx.update(|cx| {
        let Some(workspace) = shell.read(cx).workspace().cloned() else {
            return;
        };
        workspace.update(cx, |workspace, cx| {
            workspace.close_inspector(cx);
            workspace.snapshot_clear_file_selection(cx);
            if let Some(panel) = workspace.semantic_canvas_panel().cloned() {
                panel.update(cx, |panel, cx| panel.clear_selection(cx));
            }
            if let Some(mut state) = workspace.local_project_state(cx) {
                state.set_panel_tab("left", "files");
                state.set_panel_tab("right", "assistant");
                workspace.apply_local_project_state(state, cx);
            }
        });
        cx.refresh_windows();
    });
}

fn show_snapshot_inspector(shell: &Entity<AppShell>, cx: &mut HeadlessAppContext) {
    cx.update(|cx| {
        let Some(workspace) = shell.read(cx).workspace().cloned() else {
            return;
        };
        workspace.update(cx, |workspace, cx| {
            workspace.show_inspector(cx);
        });
        cx.refresh_windows();
    });
}

fn open_snapshot_canvas(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) {
    let Ok(path) = WorkspacePath::parse("canvases/main/canvas.json") else {
        return;
    };
    let path = ui::workspace::WorkspaceTabTarget::Canvas(path);
    if let Err(error) = cx.update_window(window_handle, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            if let Some(workspace) = shell.workspace().cloned() {
                workspace.update(cx, |workspace, cx| {
                    workspace.open_target(path.clone(), window, cx);
                });
            }
        });
    }) {
        eprintln!("failed to open the snapshot canvas: {error}");
    }
}

fn semantic_canvas_zoom(slug: &str) -> Option<f32> {
    match slug {
        "semantic-canvas-200" => Some(2.0),
        "semantic-canvas-50" => Some(0.5),
        "semantic-canvas-25" | "canvas-arrange-spine-far" => Some(0.25),
        _ => None,
    }
}

fn set_snapshot_canvas_zoom(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    zoom: f32,
    cx: &mut HeadlessAppContext,
) {
    let result = cx.update_window(window_handle, |_, _, cx| {
        shell.update(cx, |shell, cx| {
            let Some(workspace) = shell.workspace().cloned() else {
                return;
            };
            workspace.update(cx, |workspace, cx| {
                if let Some(panel) = workspace.semantic_canvas_panel().cloned() {
                    panel.update(cx, |panel, cx| panel.snapshot_set_zoom(zoom, cx));
                }
            });
        });
    });
    if let Err(error) = result {
        eprintln!("failed to set the snapshot canvas zoom: {error}");
    }
}

fn snapshot_fixture_fits_canvas(fixture: FixtureState) -> bool {
    matches!(
        fixture,
        FixtureState::SemanticLibrary
            | FixtureState::SemanticInspector
            | FixtureState::SemanticInspectorGeneration
            | FixtureState::SemanticMediaInspector
            | FixtureState::SemanticGeneration
    )
}

fn snapshot_rect(bounds: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

fn snapshot_rect_valid(rect: (f32, f32, f32, f32)) -> bool {
    rect.0.is_finite()
        && rect.1.is_finite()
        && rect.2.is_finite()
        && rect.3.is_finite()
        && rect.2 > 0.0
        && rect.3 > 0.0
}

fn snapshot_canvas_card_ids(shell: &Entity<AppShell>, cx: &App) -> Vec<String> {
    let Some(workspace) = shell.read(cx).workspace().cloned() else {
        return Vec::new();
    };
    let Some(panel) = workspace.read(cx).semantic_canvas_panel().cloned() else {
        return Vec::new();
    };
    panel
        .read(cx)
        .projection()
        .cards()
        .iter()
        .map(|card| format!("semantic-card-{}", card.id().as_str()))
        .collect()
}

fn snapshot_canvas_card_rects(
    window: &Window,
    shell: &Entity<AppShell>,
    cx: &App,
) -> Option<Vec<(f32, f32, f32, f32)>> {
    let ids = snapshot_canvas_card_ids(shell, cx);
    if ids.is_empty() {
        return None;
    }
    let mut rects = Vec::with_capacity(ids.len());
    for id in ids {
        let rect = snapshot_rect(window.try_find(id)?.bounds());
        if !snapshot_rect_valid(rect) {
            return None;
        }
        rects.push(rect);
    }
    Some(rects)
}

fn snapshot_canvas_layout_ready(window: &Window) -> bool {
    [
        "semantic-canvas-surface",
        "semantic-canvas-toolbar",
        "semantic-canvas-zoom",
    ]
    .into_iter()
    .all(|id| {
        window
            .try_find(id)
            .is_some_and(|snapshot| snapshot.visible())
    })
}

fn wait_for_snapshot_canvas_cards(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) -> Result<bool, String> {
    let mut previous: Option<Vec<(f32, f32, f32, f32)>> = None;
    let mut stable_frames = 0usize;
    for _ in 0..300 {
        let rects = cx
            .update_window(window_handle, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                snapshot_canvas_card_rects(window, shell, cx)
            })
            .map_err(|error| {
                format!("window unavailable while waiting for the snapshot canvas cards: {error}")
            })?;
        if let Some(rects) = rects {
            if previous.as_ref() == Some(&rects) {
                stable_frames += 1;
                if stable_frames >= 2 {
                    return Ok(true);
                }
            } else {
                previous = Some(rects);
                stable_frames = 0;
            }
        } else {
            previous = None;
            stable_frames = 0;
        }
        cx.run_until_parked();
    }
    Ok(false)
}

const SNAPSHOT_CANVAS_PATH: &str = "canvases/main/canvas.json";

#[derive(Clone, Copy)]
struct SnapshotCanvasViewportState {
    panel: CanvasViewport,
    saved: Option<Viewport>,
    fitted: CanvasViewport,
}

const SNAPSHOT_CANVAS_OVERLAY_GAP: f32 = 4.0;

fn snapshot_canvas_rects_overlap_horizontally(
    left: (f32, f32, f32, f32),
    right: (f32, f32, f32, f32),
) -> bool {
    left.0 < right.0 + right.2 && right.0 < left.0 + left.2
}

fn snapshot_canvas_shift_is_clear(
    surface: (f32, f32, f32, f32),
    cards: &[(f32, f32, f32, f32)],
    obstacles: &[(f32, f32, f32, f32)],
    shift: f32,
) -> bool {
    let surface_right = surface.0 + surface.2;
    let surface_bottom = surface.1 + surface.3;
    cards.iter().all(|card| {
        let top = card.1 + shift;
        let bottom = top + card.3;
        if card.0 < surface.0 - 0.5
            || card.0 + card.2 > surface_right + 0.5
            || top < surface.1 - 0.5
            || bottom > surface_bottom + 0.5
        {
            return false;
        }
        obstacles.iter().all(|obstacle| {
            if !snapshot_canvas_rects_overlap_horizontally(*card, *obstacle) {
                return true;
            }
            let obstacle_top = obstacle.1;
            let obstacle_bottom = obstacle.1 + obstacle.3;
            bottom <= obstacle_top - SNAPSHOT_CANVAS_OVERLAY_GAP + 0.5
                || top >= obstacle_bottom + SNAPSHOT_CANVAS_OVERLAY_GAP - 0.5
        })
    })
}

fn snapshot_canvas_clearance_shift(
    surface: (f32, f32, f32, f32),
    cards: &[(f32, f32, f32, f32)],
    obstacles: &[(f32, f32, f32, f32)],
) -> Option<f32> {
    if cards.is_empty() {
        return Some(0.0);
    }
    let mut candidates = vec![0.0];
    for card in cards {
        candidates.push(surface.1 - card.1);
        candidates.push(surface.1 + surface.3 - (card.1 + card.3));
        for obstacle in obstacles {
            if snapshot_canvas_rects_overlap_horizontally(*card, *obstacle) {
                candidates.push(obstacle.1 - (card.1 + card.3) - SNAPSHOT_CANVAS_OVERLAY_GAP);
                candidates.push(obstacle.1 + obstacle.3 + SNAPSHOT_CANVAS_OVERLAY_GAP - card.1);
            }
        }
    }
    candidates.retain(|shift| shift.is_finite());
    candidates.sort_by(|left, right| left.abs().total_cmp(&right.abs()));
    candidates
        .into_iter()
        .find(|shift| snapshot_canvas_shift_is_clear(surface, cards, obstacles, *shift))
}

fn measure_snapshot_canvas_clearance_shift(
    window: &Window,
    shell: &Entity<AppShell>,
    cx: &App,
) -> Result<f32, String> {
    let surface = window
        .try_find("semantic-canvas-surface")
        .ok_or_else(|| "semantic canvas surface is unavailable for clearance".to_owned())?;
    let surface = snapshot_rect(surface.bounds());
    if !snapshot_rect_valid(surface) {
        return Err("semantic canvas surface bounds are invalid".to_owned());
    }
    let cards = snapshot_canvas_card_rects(window, shell, cx)
        .ok_or_else(|| "semantic canvas card bounds are unavailable for clearance".to_owned())?;
    let mut obstacles = Vec::new();
    for id in ["semantic-canvas-toolbar", "semantic-canvas-zoom"] {
        let Some(element) = window
            .try_find(id)
            .filter(|element| element.visible())
        else {
            continue;
        };
        let rect = snapshot_rect(element.bounds());
        if snapshot_rect_valid(rect) {
            obstacles.push(rect);
        }
    }
    snapshot_canvas_clearance_shift(surface, &cards, &obstacles)
        .ok_or_else(|| "semantic canvas cards cannot clear the canvas overlays".to_owned())
}

fn snapshot_saved_canvas_viewport(shell: &Entity<AppShell>, cx: &App) -> Option<Viewport> {
    let workspace = shell.read(cx).workspace().cloned()?;
    workspace
        .read(cx)
        .canvas_viewport(SNAPSHOT_CANVAS_PATH, cx)
}

fn restore_snapshot_canvas_viewport(
    shell: &Entity<AppShell>,
    state: SnapshotCanvasViewportState,
    handle: &AppHandle,
    runtime: &tokio::runtime::Runtime,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let fitted = cx.update(|cx| -> Result<Viewport, String> {
        let workspace = shell
            .read(cx)
            .workspace()
            .cloned()
            .ok_or_else(|| {
                "workspace is unavailable while restoring the snapshot canvas viewport".to_owned()
            })?;
        let panel = workspace
            .read(cx)
            .semantic_canvas_panel()
            .cloned()
            .ok_or_else(|| {
                "semantic canvas panel is unavailable while restoring the snapshot canvas viewport"
                    .to_owned()
            })?;
        let fitted = Viewport::new(
            f64::from(state.fitted.offset.x),
            f64::from(state.fitted.offset.y),
            f64::from(state.fitted.zoom),
        )
        .map_err(|_| "fitted snapshot canvas viewport is invalid".to_owned())?;
        panel.update(cx, |panel, cx| panel.set_viewport(state.panel, cx));
        Ok(fitted)
    })?;
    let original_saved = state.saved.unwrap_or(Viewport::DEFAULT);
    if fitted != original_saved {
        let mut saved = false;
        for _ in 0..300 {
            if cx.update(|cx| snapshot_saved_canvas_viewport(shell, cx).as_ref() == Some(&fitted)) {
                saved = true;
                break;
            }
            settle(cx, Duration::from_millis(10));
        }
        if !saved {
            return Err("fitted snapshot canvas viewport was not persisted".to_owned());
        }
    }
    runtime
        .block_on(handle.update_local_project_state(move |state| {
            state.set_viewport(SNAPSHOT_CANVAS_PATH, original_saved);
            Ok::<(), AppError>(())
        }))
        .map_err(|error| format!("failed to restore the snapshot canvas viewport: {error:?}"))?;
    Ok(())
}

fn fit_snapshot_canvas(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) -> Result<SnapshotCanvasViewportState, String> {
    let mut fitted = false;
    let mut original = None;
    for _ in 0..300 {
        let ready = cx
            .update_window(window_handle, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                let Some(workspace) = shell.read(cx).workspace().cloned() else {
                    return false;
                };
                let Some(panel) = workspace.read(cx).semantic_canvas_panel().cloned() else {
                    return false;
                };
                if panel.read(cx).projection().cards().is_empty()
                    || !snapshot_canvas_layout_ready(window)
                {
                    return false;
                }
                original = Some((
                    panel.read(cx).viewport(),
                    workspace
                        .read(cx)
                        .canvas_viewport(SNAPSHOT_CANVAS_PATH, cx),
                ));
                panel.read(cx).fit_to_view(window);
                true
            })
            .map_err(|error| {
                format!("window unavailable while fitting the snapshot canvas: {error}")
            })?;
        if ready {
            fitted = true;
            break;
        }
        settle(cx, Duration::from_millis(10));
    }
    if !fitted {
        return Err("semantic canvas panel never became ready for fitting".to_owned());
    }
    let Some((original_panel, original_saved)) = original else {
        return Err("semantic canvas viewport was unavailable for fitting".to_owned());
    };
    if !wait_for_snapshot_canvas_cards(window_handle, shell, cx)? {
        return Err("semantic canvas cards did not settle after fitting".to_owned());
    }
    cx.update_window(window_handle, |_, window, cx| {
        let Some(workspace) = shell.read(cx).workspace().cloned() else {
            return;
        };
        let Some(panel) = workspace.read(cx).semantic_canvas_panel().cloned() else {
            return;
        };
        panel.read(cx).fit_to_view(window);
    })
    .map_err(|error| format!("window unavailable while refitting the snapshot canvas: {error}"))?;
    if !wait_for_snapshot_canvas_cards(window_handle, shell, cx)? {
        return Err("semantic canvas cards did not settle after refitting".to_owned());
    }
    let fitted = cx
        .update(|cx| -> Result<CanvasViewport, String> {
            let workspace = shell
                .read(cx)
                .workspace()
                .cloned()
                .ok_or_else(|| "workspace is unavailable for the snapshot canvas".to_owned())?;
            let panel = workspace
                .read(cx)
                .semantic_canvas_panel()
                .cloned()
                .ok_or_else(|| "semantic canvas panel is unavailable for the snapshot".to_owned())?;
            Ok(panel.read(cx).viewport())
        })
        .map_err(|_| "window unavailable while reading the fitted snapshot canvas".to_owned())?;
    let shift = cx
        .update_window(window_handle, |_, window, cx| {
            measure_snapshot_canvas_clearance_shift(window, shell, cx)
        })
        .map_err(|error| format!("window unavailable while measuring the snapshot canvas: {error}"))??;
    if shift.abs() > 0.5 {
        cx.update(|cx| -> Result<(), String> {
            let workspace = shell
                .read(cx)
                .workspace()
                .cloned()
                .ok_or_else(|| "workspace is unavailable while clearing canvas overlays".to_owned())?;
            let panel = workspace
                .read(cx)
                .semantic_canvas_panel()
                .cloned()
                .ok_or_else(|| {
                    "semantic canvas panel is unavailable while clearing canvas overlays".to_owned()
                })?;
            let mut viewport = panel.read(cx).viewport();
            viewport.offset.y += shift;
            panel.update(cx, |panel, cx| panel.set_viewport(viewport, cx));
            Ok(())
        })?;
        if !wait_for_snapshot_canvas_cards(window_handle, shell, cx)? {
            return Err("semantic canvas cards did not settle after clearing overlays".to_owned());
        }
        let residual = cx
            .update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                measure_snapshot_canvas_clearance_shift(window, shell, cx)
            })
            .map_err(|error| {
                format!("window unavailable while verifying snapshot canvas clearance: {error}")
            })??;
        if residual.abs() > 0.5 {
            return Err("semantic canvas cards did not clear the canvas overlays".to_owned());
        }
    }
    Ok(SnapshotCanvasViewportState {
        panel: original_panel,
        saved: original_saved,
        fitted,
    })
}

fn snapshot_scratch_control_ids(window: &Window) -> Option<Vec<&'static str>> {
    let params = [
        "semantic-scratch-generation-params-freeform",
        "semantic-scratch-generation-params-advanced",
    ]
    .into_iter()
    .find(|id| window.try_find(*id).is_some())?;
    Some(vec![
        "scratch-generation-provider",
        "scratch-generation-model",
        params,
        "scratch-generation-continue",
        "scratch-generation-regenerate",
    ])
}

fn snapshot_scratch_control_rects(window: &Window) -> Option<Vec<(f32, f32, f32, f32)>> {
    let controls = snapshot_scratch_control_ids(window)?;
    let mut rects = Vec::with_capacity(controls.len());
    for id in controls {
        let rect = snapshot_rect(window.try_find(id)?.bounds());
        if !snapshot_rect_valid(rect) {
            return None;
        }
        rects.push(rect);
    }
    Some(rects)
}

fn snapshot_scratch_controls_visible(window: &Window) -> bool {
    let Some(scroll) = window
        .try_find("semantic-inspector-scroll")
        .filter(|element| element.visible())
    else {
        return false;
    };
    let Some(controls) = snapshot_scratch_control_ids(window) else {
        return false;
    };
    if !controls
        .iter()
        .all(|id| window.try_find(*id).is_some_and(|element| element.visible()))
    {
        return false;
    }
    let Some(controls) = snapshot_scratch_control_rects(window) else {
        return false;
    };
    let scroll = snapshot_rect(scroll.bounds());
    if !snapshot_rect_valid(scroll) {
        return false;
    }
    let scroll_left = scroll.0;
    let scroll_top = scroll.1;
    let scroll_right = scroll.0 + scroll.2;
    let scroll_bottom = scroll.1 + scroll.3;
    controls.iter().all(|control| {
        control.0 >= scroll_left - 0.5
            && control.1 >= scroll_top - 0.5
            && control.0 + control.2 <= scroll_right + 0.5
            && control.1 + control.3 <= scroll_bottom + 0.5
    })
}

fn snapshot_scratch_scroll_delta(
    scroll_top: f32,
    scroll_bottom: f32,
    controls_top: f32,
    controls_bottom: f32,
) -> f32 {
    if controls_bottom > scroll_bottom {
        scroll_bottom - controls_bottom
    } else if controls_top < scroll_top {
        scroll_top - controls_top
    } else {
        0.0
    }
}

fn scroll_snapshot_scratch_into_view(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let mut visible = false;
    for _ in 0..300 {
        let done = cx
            .update_window(window_handle, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                if snapshot_scratch_controls_visible(window) {
                    return true;
                }
                let Some(scroll) = window
                    .try_find("semantic-inspector-scroll")
                    .filter(|element| element.visible())
                else {
                    return false;
                };
                let Some(controls) = snapshot_scratch_control_rects(window) else {
                    return false;
                };
                let scroll = snapshot_rect(scroll.bounds());
                if !snapshot_rect_valid(scroll) {
                    return false;
                }
                let viewport = window.viewport_size();
                let center_x = scroll.0 + scroll.2 * 0.5;
                let center_y = scroll.1 + scroll.3 * 0.5;
                if center_x < 0.0
                    || center_y < 0.0
                    || center_x >= f32::from(viewport.width)
                    || center_y >= f32::from(viewport.height)
                {
                    return false;
                }
                let controls_top = controls
                    .iter()
                    .map(|control| control.1)
                    .fold(f32::INFINITY, f32::min);
                let controls_bottom = controls
                    .iter()
                    .map(|control| control.1 + control.3)
                    .fold(f32::NEG_INFINITY, f32::max);
                let delta = snapshot_scratch_scroll_delta(
                    scroll.1,
                    scroll.1 + scroll.3,
                    controls_top,
                    controls_bottom,
                );
                if delta.is_finite() && delta.abs() > 0.5 {
                    window.scroll(
                        "semantic-inspector-scroll",
                        ScrollDelta::Pixels(point(px(0.0), px(delta))),
                        cx,
                    );
                }
                false
            })
            .map_err(|error| {
                format!("window unavailable while scrolling the snapshot inspector: {error}")
            })?;
        if done {
            visible = true;
            break;
        }
        cx.run_until_parked();
    }
    if !visible {
        return Err(
            "semantic scratch generation controls did not become visible in the inspector"
                .to_owned(),
        );
    }
    Ok(())
}

fn reset_snapshot_inspector_scroll(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    for _ in 0..300 {
        let done = cx
            .update_window(window_handle, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                let Some(scroll) = window
                    .try_find("semantic-inspector-scroll")
                    .filter(|element| element.visible())
                else {
                    return false;
                };
                let scroll = snapshot_rect(scroll.bounds());
                if !snapshot_rect_valid(scroll) {
                    return false;
                }
                let position = point(px(scroll.0 + 4.0), px(scroll.1 + 4.0));
                let viewport = window.viewport_size();
                if position.x < px(0.0)
                    || position.y < px(0.0)
                    || position.x >= viewport.width
                    || position.y >= viewport.height
                {
                    return false;
                }
                window.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position,
                        delta: ScrollDelta::Pixels(point(px(0.0), px(100_000.0))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                        source: ScrollSource::Pointer,
                    }),
                    cx,
                );
                window.render_frame(cx);
                true
            })
            .map_err(|error| {
                format!(
                    "window unavailable while resetting the snapshot inspector scroll: {error}"
                )
            })?;
        if done {
            return Ok(());
        }
        cx.run_until_parked();
    }
    Err("semantic inspector scroll region never became ready for reset".to_owned())
}

fn scroll_assistant_order_into_view(
    window_handle: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    for _ in 0..400 {
        let done = cx
            .update_window(window_handle, |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                let viewport = window.viewport_size();
                let Some(card) = window.try_find("settings-plugins-assistant-order") else {
                    return false;
                };
                let bounds = card.bounds();
                let top = f32::from(bounds.origin.y);
                let bottom = top + f32::from(bounds.size.height);
                let viewport_height = f32::from(viewport.height);
                let target_top = 160.0_f32;
                let target_bottom = viewport_height - 24.0;
                if (top >= 0.0 && bottom <= viewport_height)
                    || (top >= target_top - 4.0
                        && top <= target_top + 40.0
                        && bottom <= target_bottom)
                {
                    return true;
                }
                let delta = if bottom > target_bottom {
                    -(bottom - target_bottom).max(60.0)
                } else if top < target_top {
                    (target_top - top).max(60.0)
                } else {
                    -(top - target_top).max(60.0)
                };
                let position = point(viewport.width * 0.5, viewport.height * 0.6);
                window.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position,
                        delta: ScrollDelta::Pixels(point(px(0.0), px(delta))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                        source: ScrollSource::Pointer,
                    }),
                    cx,
                );
                window.render_frame(cx);
                false
            })
            .map_err(|error| {
                format!(
                    "window unavailable while scrolling the assistant extension order: {error}"
                )
            })?;
        if done {
            return Ok(());
        }
        settle(cx, Duration::from_millis(10));
    }
    Err("assistant extension order did not scroll into view".to_owned())
}

fn resync_snapshot_state(shell: &Entity<AppShell>, cx: &mut HeadlessAppContext) {
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.snapshot_resync(cx));
        cx.refresh_windows();
    });
}

fn assemble_film_timeline_duration(
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) -> Result<Duration, String> {
    cx.update(|cx| {
        let workspace = shell
            .read(cx)
            .workspace()
            .cloned()
            .ok_or_else(|| {
                "workspace is unavailable for the assemble-film-ready preview".to_owned()
            })?;
        let panel = workspace.read(cx).assemble_film_panel().clone();
        panel
            .read(cx)
            .snapshot_preview_timeline_duration()
            .ok_or_else(|| {
                "assemble-film-ready requires a non-empty fixture timeline".to_owned()
            })
    })
}

fn assemble_film_ready_playback(
    shell: &Entity<AppShell>,
    cx: &mut HeadlessAppContext,
) -> Option<PlaybackSnapshot> {
    cx.update(|cx| {
        let workspace = shell.read(cx).workspace()?.clone();
        let panel = workspace.read(cx).assemble_film_panel().clone();
        panel.read(cx).snapshot_preview_playback(cx)
    })
}

fn assemble_film_preview_is_ready(
    expected_duration: Duration,
    playback: &PlaybackSnapshot,
) -> bool {
    playback.status == PlaybackStatus::Ready
        && playback.position == Duration::ZERO
        && playback
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.duration)
            == Some(expected_duration)
}

fn wait_for_assemble_film_ready_preview(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    expected_duration: Duration,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let mut last_playback = None;
    for _ in 0..ASSEMBLE_FILM_READY_ATTEMPTS {
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        let playback = assemble_film_ready_playback(shell, cx);
        if playback
            .as_ref()
            .is_some_and(|playback| assemble_film_preview_is_ready(expected_duration, playback))
        {
            return Ok(());
        }
        last_playback = playback;
        settle(cx, Duration::from_millis(10));
    }
    let last_state = match last_playback {
        Some(playback) => format!(
            "status {:?}, position {}ms, metadata duration {:?}ms",
            playback.status,
            playback.position.as_millis(),
            playback
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.duration)
                .map(|duration| duration.as_millis())
        ),
        None => "no preview playback session".to_owned(),
    };
    Err(format!(
        "assemble-film-ready preview timed out after {ASSEMBLE_FILM_READY_ATTEMPTS} polls waiting for paused Ready with zero position and metadata duration {}ms ({last_state})",
        expected_duration.as_millis()
    ))
}

fn capture_route(
    window_handle: AnyWindowHandle,
    environment: &CaptureEnvironment<'_>,
    mode: ResolvedMode,
    spec: RouteSpec,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let reference = is_reference_fixture(spec.fixture);
    let spine = is_spine_fixture(spec.fixture);
    let assistant_references = spec.fixture == FixtureState::AssistantReferences;
    let title_card = spec.fixture == FixtureState::SemanticTitleCardInspector;
    let home_activity = spec.fixture == FixtureState::HomeActivity;
    let autosave = cx.update(|cx| environment.preferences.read(cx).autosave());
    if home_activity {
        environment.harness.seed_snapshot_tasks();
        resync_snapshot_state(environment.shell, cx);
    }
    if reference || title_card {
        cx.update(|cx| {
            environment.preferences.update(cx, |preferences, cx| {
                preferences.set_autosave(false, cx);
            });
        });
    }
    if reference {
        ensure_reference_project(environment.projects)?;
        switch_snapshot_project(
            environment.projects,
            environment.projects.reference_directory,
            window_handle,
            cx,
        )?;
    } else if title_card {
        ensure_title_card_project(environment.projects)?;
        switch_snapshot_project(
            environment.projects,
            environment.projects.title_card_directory,
            window_handle,
            cx,
        )?;
    }
    if spine {
        ensure_spine_project(environment.projects)?;
        set_spine_source_clip(
            environment.projects.spine_directory,
            spec.fixture == FixtureState::SemanticPromptHelp,
        )?;
        switch_snapshot_project(
            environment.projects,
            environment.projects.spine_directory,
            window_handle,
            cx,
        )?;
    }
    if assistant_references {
        ensure_assistant_references_project(environment.projects)?;
        switch_snapshot_project(
            environment.projects,
            environment.projects.assistant_references_directory,
            window_handle,
            cx,
        )?;
    }
    let result = capture_route_inner(window_handle, environment, mode, spec, reference, cx);
    if home_activity {
        environment.harness.clear_snapshot_tasks();
        resync_snapshot_state(environment.shell, cx);
        settle(cx, FRAME_STEP_DELAY);
    }
    if reference || title_card {
        cx.update(|cx| {
            environment.preferences.update(cx, |preferences, cx| {
                preferences.set_autosave(autosave, cx);
            });
        });
        let project_directory = if reference {
            environment.projects.reference_directory
        } else {
            environment.projects.title_card_directory
        };
        let restored = switch_snapshot_project(
            environment.projects,
            environment.projects.sample_directory,
            window_handle,
            cx,
        );
        let forgotten = environment
            .projects
            .runtime
            .block_on(
                environment
                    .projects
                    .handle
                    .forget_project(project_directory),
            )
            .map_err(|error| {
                let label = if reference {
                    "reference"
                } else {
                    "title card"
                };
                format!("failed to forget {label} project: {error:?}")
            });
        if result.is_err() {
            if let Err(restore_error) = restored {
                eprintln!("failed to restore the sample project: {restore_error}");
            }
            if let Err(forget_error) = forgotten {
                eprintln!("failed to remove the snapshot project from the list: {forget_error}");
            }
            return result;
        }
        restored?;
        forgotten?;
    }
    if spine {
        let restored = switch_snapshot_project(
            environment.projects,
            environment.projects.sample_directory,
            window_handle,
            cx,
        );
        let forgotten = environment
            .projects
            .runtime
            .block_on(
                environment
                    .projects
                    .handle
                    .forget_project(environment.projects.spine_directory),
            )
            .map_err(|error| format!("failed to forget spine project: {error:?}"));
        if result.is_err() {
            if let Err(restore_error) = restored {
                eprintln!("failed to restore the sample project: {restore_error}");
            }
            if let Err(forget_error) = forgotten {
                eprintln!("failed to remove the spine project from the list: {forget_error}");
            }
            return result;
        }
        restored?;
        forgotten?;
    }
    if assistant_references {
        let restored = switch_snapshot_project(
            environment.projects,
            environment.projects.sample_directory,
            window_handle,
            cx,
        );
        let forgotten = environment
            .projects
            .runtime
            .block_on(
                environment
                    .projects
                    .handle
                    .forget_project(environment.projects.assistant_references_directory),
            )
            .map_err(|error| format!("failed to forget assistant references project: {error:?}"));
        if result.is_err() {
            if let Err(restore_error) = restored {
                eprintln!("failed to restore the sample project: {restore_error}");
            }
            if let Err(forget_error) = forgotten {
                eprintln!(
                    "failed to remove the assistant references project from the list: {forget_error}"
                );
            }
            return result;
        }
        restored?;
        forgotten?;
    }
    result
}

fn capture_route_inner(
    window_handle: AnyWindowHandle,
    environment: &CaptureEnvironment<'_>,
    mode: ResolvedMode,
    spec: RouteSpec,
    reference: bool,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let slug = spec.slug;
    let options = environment.options;
    let shell = environment.shell;
    let preferences = environment.preferences;
    let output_path = snapshot_output_path(&options.output_directory, options.locale, mode, slug);
    reset_overlays(window_handle, cx)?;
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.snapshot_set_plugin_busy(false, cx));
    });
    let semantic = is_semantic_fixture(spec.fixture);
    let mut fitted_canvas_viewport = None;
    if spec.fixture == FixtureState::DeveloperUnlocked {
        cx.update(|cx| {
            preferences.update(cx, |preferences, cx| {
                preferences.set_developer_unlocked(true, cx);
            });
        });
    }
    cx.update(|cx| {
        shell.update(cx, |shell, cx| {
            if shell.current_route() == spec.route {
                shell.navigate(Route::Welcome, cx);
            }
            shell.navigate(spec.route, cx);
        });
        cx.refresh_windows();
    });
    if spec.slug == "settings-plugins-installed"
        || spec.slug == "settings-plugins-assistant-order"
    {
        cx.update_window(window_handle, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.snapshot_close_plugin_settings(window, cx);
            });
        })
        .map_err(|error| format!("window unavailable for {slug}: {error}"))?;
    }
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    if let Some(fixture) = workspace_fixture(spec.fixture) {
        if let Some(height) = spec
            .window_height
            .filter(|height| *height > options.window_size.height)
        {
            resize_snapshot_window(window_handle, options.window_size.width, height, cx)?;
            settle(cx, ROUTE_SETTLE_DELAY);
            pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        }
        reset_snapshot_panels(shell, cx);
        open_snapshot_canvas(window_handle, shell, cx);
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        let mut applied = false;
        for _ in 0..200 {
            let result = cx
                .update_window(window_handle, |_, window, cx| {
                    let Some(workspace) = shell.read(cx).workspace().cloned() else {
                        return Err("workspace is unavailable for the snapshot fixture".to_owned());
                    };
                    workspace.update(cx, |workspace, cx| {
                        workspace.snapshot_apply_fixture(fixture, window, cx)
                    })
                })
                .map_err(|error| format!("window unavailable for {}: {error}", fixture.slug()))?;
            match result {
                Ok(true) => {
                    applied = true;
                    break;
                }
                Ok(false) => {}
                Err(error) => return Err(error),
            }
            settle(cx, Duration::from_millis(10));
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        }
        if !applied {
            return Err(format!("fixture {} did not apply", fixture.slug()));
        }
        for _ in 0..300 {
            let ready = cx.update(|cx| {
                shell
                    .read(cx)
                    .workspace()
                    .is_some_and(|workspace| workspace.read(cx).snapshot_fixture_ready(fixture, cx))
            });
            if ready {
                break;
            }
            settle(cx, Duration::from_millis(10));
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        }
        let mut assemble_film_ready_duration = None;
        if spec.slug == "assemble-film-ready" {
            let expected_duration = assemble_film_timeline_duration(shell, cx)?;
            let _duration_guard = environment
                .projects
                .playback_duration_override
                .apply(expected_duration);
            cx.update_window(window_handle, |_, window, cx| {
                let Some(workspace) = shell.read(cx).workspace().cloned() else {
                    return Err(
                        "workspace is unavailable for the assemble-film-ready preview".to_owned(),
                    );
                };
                let panel = workspace.read(cx).assemble_film_panel().clone();
                panel.update(cx, |panel, cx| panel.snapshot_preview_ready(window, cx))
            })
            .map_err(|error| format!("window unavailable for assembling film preview: {error}"))??;
            wait_for_assemble_film_ready_preview(window_handle, shell, expected_duration, cx)?;
            assemble_film_ready_duration = Some(expected_duration);
        } else if spec.fixture == FixtureState::AssembleFilm {
            cx.update_window(window_handle, |_, window, cx| {
                let Some(workspace) = shell.read(cx).workspace().cloned() else {
                    return;
                };
                let panel = workspace.read(cx).assemble_film_panel().clone();
                panel.update(cx, |panel, cx| {
                    panel.snapshot_preview_preparing(0.42, window, cx);
                });
            })
            .map_err(|error| format!("window unavailable for assembling film preview: {error}"))?;
        }
        settle(cx, ROUTE_SETTLE_DELAY);
        cx.update(|cx| cx.refresh_windows());
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        if let Some(expected_duration) = assemble_film_ready_duration
            && !assemble_film_ready_playback(shell, cx)
                .as_ref()
                .is_some_and(|playback| {
                    assemble_film_preview_is_ready(expected_duration, playback)
                })
        {
            return Err(
                "assemble-film-ready preview did not remain paused Ready before capture".to_owned(),
            );
        }
        let result = save_capture(window_handle, &output_path, slug, cx);
        if spec
            .window_height
            .is_some_and(|height| height > options.window_size.height)
        {
            resize_snapshot_window(
                window_handle,
                options.window_size.width,
                options.window_size.height,
                cx,
            )?;
            pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        }
        return result;
    }
    if semantic {
        reset_snapshot_panels(shell, cx);
        cx.update_window(window_handle, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                let Some(workspace) = shell.workspace().cloned() else {
                    return;
                };
                match spec.fixture {
                    FixtureState::SemanticLibrary => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.close_inspector(cx);
                            workspace.open_library(window, cx);
                        });
                    }
                    FixtureState::SemanticInspector => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_inspector("linxiao", window, cx);
                        });
                    }
                    FixtureState::SemanticInspectorGeneration => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_inspector("inn", window, cx);
                            workspace.snapshot_seed_scratch_generation(window, cx);
                        });
                    }
                    FixtureState::SemanticTitleCardInspector => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_inspector("title_card", window, cx);
                        });
                    }
                    FixtureState::SemanticMediaInspector => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_inspector_target(
                                SemanticInspectorTarget::Media {
                                    node: "snapshot-media".to_owned(),
                                    title: "linxiao-portrait.png".to_owned(),
                                    path: "media/imports/linxiao-portrait.png".to_owned(),
                                },
                                window,
                                cx,
                            );
                        });
                    }
                    FixtureState::SemanticGeneration => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_inspector("shot01", window, cx);
                        });
                    }
                    FixtureState::SemanticPromptHelp => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.open_inspector("shot-02", window, cx);
                        });
                    }
                    FixtureState::SemanticCanvas | FixtureState::CanvasArrangeSpine | FixtureState::CanvasCandidateStrip => {
                        if let Ok(path) = WorkspacePath::parse("canvases/main/canvas.json") {
                            workspace.update(cx, |workspace, cx| {
                                workspace.open_target(
                                    WorkspaceTabTarget::Canvas(path),
                                    window,
                                    cx,
                                );
                            });
                        }
                    }
                    FixtureState::PluginsInstalled
                    | FixtureState::PluginAssistantInstalled => {}
                    FixtureState::Plain
                    | FixtureState::DeveloperUnlocked
                    | FixtureState::LogsSeeded
                    | FixtureState::HomeActivity
                    | FixtureState::ReferenceDocument
                    | FixtureState::AssistantPanel
                    | FixtureState::AssistantHistory
                    | FixtureState::AssistantReferences
                    | FixtureState::AssistantThinkingTools
                    | FixtureState::AssistantApprovalQuestion
                    | FixtureState::AssistantPatchApproval
                    | FixtureState::AssistantStructuredQuestion
                    | FixtureState::AssistantPluginCommands
                    | FixtureState::AssistantPluginProcessing
                    | FixtureState::AssistantPluginTranscript
                    | FixtureState::TemplatesPreview
                    | FixtureState::WorkspaceSplitView
                    | FixtureState::WorkspaceSearch
                    | FixtureState::WorkspaceLeftAssets
                    | FixtureState::DocumentSourceMode
                    | FixtureState::DocumentPreviewMode
                    | FixtureState::SkillsTab
                    | FixtureState::AssembleFilm
                    | FixtureState::MediaAddProvider => {}
                }
            });
        })
        .map_err(|error| format!("failed to open semantic panel: {error}"))?;
        if spec.fixture == FixtureState::SemanticTitleCardInspector {
            for _ in 0..400 {
                let schema_ready = cx.update(|cx| {
                    shell.read(cx).workspace().is_some_and(|workspace| {
                        workspace
                            .read(cx)
                            .inspector_panel()
                            .read(cx)
                            .generation_schema()
                            .is_some_and(|schema| {
                                schema.provider() == "openflow-local"
                                    && schema.model() == "title-card"
                            })
                    })
                });
                let preview_ready = cx
                    .update_window(window_handle, |_, window, cx| {
                        shell.read(cx).workspace().is_some_and(|workspace| {
                            let inspector = workspace.read(cx).inspector_panel().read(cx);
                            inspector.title_card_preview_error_code().is_some()
                                || inspector.title_card_preview_frame_ready(window, cx)
                        })
                    })
                    .unwrap_or(false);
                if schema_ready && preview_ready {
                    break;
                }
                settle(cx, Duration::from_millis(10));
                pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
            }
        }
        if snapshot_fixture_fits_canvas(spec.fixture) {
            fitted_canvas_viewport = Some(fit_snapshot_canvas(window_handle, shell, cx)?);
        }
        if spec.fixture == FixtureState::SemanticInspectorGeneration {
            reset_snapshot_inspector_scroll(window_handle, cx)?;
            scroll_snapshot_scratch_into_view(window_handle, cx)?;
        }
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    if spec.fixture == FixtureState::CanvasCandidateStrip {
        cx.update_window(window_handle, |_, window, cx| {
            window.render_frame(cx);
            if window.try_find("semantic-card-shot").is_none() {
                return Err("missing semantic canvas card shot".to_owned());
            }
            window.click("semantic-card-shot", cx);
            window.render_frame(cx);
            Ok::<(), String>(())
        })
        .map_err(|error| {
            format!("window unavailable while selecting the candidate strip node: {error}")
        })??;
        let mut ready = false;
        for _ in 0..300 {
            let count = cx.update(|cx| {
                shell
                    .read(cx)
                    .workspace()
                    .map(|workspace| {
                        workspace
                            .read(cx)
                            .semantic_canvas_panel()
                            .and_then(|panel| {
                                panel.read(cx).candidate_strip().map(|strip| {
                                    strip.read(cx).candidates().len()
                                })
                            })
                            .unwrap_or(0)
                    })
                    .unwrap_or(0)
            });
            if count >= 3 {
                ready = true;
                break;
            }
            settle(cx, Duration::from_millis(10));
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        }
        if !ready {
            return Err("candidate strip fixture did not load three candidates".to_owned());
        }
        cx.update(|cx| {
            if let Some(workspace) = shell.read(cx).workspace().cloned() {
                workspace.update(cx, |workspace, cx| workspace.close_inspector(cx));
            }
            cx.refresh_windows();
        });
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    let mut rest_pointer = POINTER_AWAY;
    if spec.fixture == FixtureState::CanvasArrangeSpine {
        rest_pointer = prepare_spine_snapshot_state(window_handle, shell, environment, slug, cx)?;
    }
    if let Some(zoom) = semantic_canvas_zoom(slug) {
        set_snapshot_canvas_zoom(window_handle, shell, zoom, cx);
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    if spec.fixture == FixtureState::SemanticPromptHelp {
        open_snapshot_prompt_help(window_handle, cx)?;
    }
    if spec.fixture == FixtureState::MediaAddProvider {
        let opened = cx.update_window(window_handle, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.snapshot_open_media_add_provider(window, cx)
            })
        });
        opened
            .map_err(|error| format!("window unavailable for {slug}: {error}"))?
            .map_err(|error| format!("failed to open the media add-provider dialog: {error}"))?;
        for _ in 0..300 {
            let ready = cx.update(|cx| shell.read(cx).snapshot_media_add_provider_ready(cx));
            if ready {
                break;
            }
            settle(cx, Duration::from_millis(10));
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        }
        settle(cx, ROUTE_SETTLE_DELAY);
    }
    if spec.slug == "settings-plugin-example"
        || spec.slug == "settings-plugin-busy"
        || spec.slug == "settings-plugin-assistant"
    {
        let plugin_id = if spec.slug == "settings-plugin-assistant" {
            "example.assistant"
        } else {
            "example.preferences"
        };
        let opened = cx.update_window(window_handle, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.snapshot_open_plugin_settings(plugin_id, window, cx)
            })
        });
        opened
            .map_err(|error| format!("window unavailable for {slug}: {error}"))?
            .map_err(|error| format!("failed to open the plugin settings page: {error}"))?;
        for _ in 0..300 {
            let ready = cx.update(|cx| shell.read(cx).snapshot_plugin_settings_ready(cx));
            if ready {
                break;
            }
            settle(cx, Duration::from_millis(10));
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        }
        if spec.slug == "settings-plugin-assistant" {
            let plugin = app::PluginId::parse("example.assistant")
                .map_err(|error| format!("invalid example.assistant plugin id: {error:?}"))?;
            for _ in 0..300 {
                let active = environment
                    .projects
                    .handle
                    .plugin_assistant_view(&plugin)
                    .is_ok_and(|view| view.hook_status().is_active());
                if active {
                    break;
                }
                settle(cx, Duration::from_millis(10));
                pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
            }
        }
        if spec.slug == "settings-plugin-busy" {
            cx.update(|cx| {
                shell.update(cx, |shell, cx| shell.snapshot_set_plugin_busy(true, cx));
            });
            settle(cx, ROUTE_SETTLE_DELAY);
            pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        } else {
            settle(cx, ROUTE_SETTLE_DELAY);
        }
    }
    if spec.route == Route::Settings(SettingsSection::Logs) {
        cx.update(|cx| {
            shell.update(cx, |shell, cx| {
                shell.snapshot_set_log_row_expanded(spec.fixture == FixtureState::LogsSeeded, cx);
            });
        });
        settle(cx, FRAME_STEP_DELAY);
    }
    let tall_height = spec
        .window_height
        .filter(|height| *height > options.window_size.height);
    if let Some(height) = tall_height {
        resize_snapshot_window(window_handle, options.window_size.width, height, cx)?;
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    if slug == "settings-plugins-assistant-order" {
        scroll_assistant_order_into_view(window_handle, cx)?;
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    cx.update(|cx| cx.refresh_windows());
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(rest_pointer), cx)?;
    if spec.route == Route::Assets {
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    if reference {
        open_reference_document(window_handle, shell, cx)?;
        settle(cx, ROUTE_SETTLE_DELAY * 2);
        pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        show_snapshot_inspector(shell, cx);
        settle(cx, ROUTE_SETTLE_DELAY);
        pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        if spec.slug == "document-reference-picker" {
            open_reference_completion(window_handle, shell, cx)?;
        }
    }
    let result = save_capture(window_handle, &output_path, slug, cx);
    if slug == "settings-plugin-busy" {
        cx.update(|cx| {
            shell.update(cx, |shell, cx| shell.snapshot_set_plugin_busy(false, cx));
        });
    }
    if tall_height.is_some() {
        resize_snapshot_window(
            window_handle,
            options.window_size.width,
            options.window_size.height,
            cx,
        )?;
        pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    }
    if spec.fixture == FixtureState::DeveloperUnlocked {
        cx.update(|cx| {
            preferences.update(cx, |preferences, cx| {
                preferences.set_developer_unlocked(false, cx);
            });
        });
    }
    if spec.fixture == FixtureState::SemanticInspectorGeneration && result.is_ok() {
        reset_snapshot_inspector_scroll(window_handle, cx)?;
    }
    if let Some(viewport) = fitted_canvas_viewport
        && result.is_ok()
    {
        restore_snapshot_canvas_viewport(
            shell,
            viewport,
            environment.projects.handle,
            environment.projects.runtime,
            cx,
        )?;
    }
    result
}

#[expect(
    clippy::too_many_arguments,
    reason = "Every overlay capture needs the window, shell, harness, runtime and snapshot options."
)]
fn capture_overlay(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    harness: &TestAppHarness,
    runtime: &tokio::runtime::Runtime,
    options: &SnapshotOptions,
    mode: ResolvedMode,
    overlay: SnapshotOverlay,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let slug = overlay.slug();
    let output_path = overlay_output_path(&options.output_directory, options.locale, mode, overlay);
    if matches!(
        overlay,
        SnapshotOverlay::WorkspaceVersionHistory | SnapshotOverlay::WorkspaceTrash
    ) {
        reset_overlays(window_handle, cx)?;
        if let Err(error) = capture_workspace_panel(
            window_handle,
            shell,
            harness,
            options,
            runtime,
            mode,
            overlay,
            cx,
        ) {
            eprintln!("skipped overlay {slug}: {error}");
            remove_stale_capture(&output_path, slug);
        }
        return Ok(());
    }
    reset_overlays(window_handle, cx)?;
    if overlay == SnapshotOverlay::TaskCenter {
        let result = capture_task_center_window(window_handle, shell, harness, options, mode, cx);
        cx.update_window(window_handle, |_, window, _| window.activate_window())
            .map_err(|error| format!("failed to reactivate snapshot window: {error}"))?;
        if let Err(error) = result {
            eprintln!("skipped overlay {slug}: {error}");
            remove_stale_capture(&output_path, slug);
        }
        return Ok(());
    }
    if matches!(
        overlay,
        SnapshotOverlay::MediaViewer | SnapshotOverlay::MediaViewerCompare
    ) {
        if let Err(error) =
            capture_media_overlay(window_handle, shell, harness, options, mode, overlay, cx)
        {
            eprintln!("skipped overlay {slug}: {error}");
            remove_stale_capture(&output_path, slug);
        }
        return Ok(());
    }
    let plugin_confirmation = plugin_confirmation_dialog(overlay);
    let result = open_overlay(window_handle, shell, overlay, options.window_size, cx);
    let mut dialog_shown = plugin_confirmation.is_none();
    if result.is_ok()
        && let Some(dialog) = plugin_confirmation
    {
        let cancel_id = format!("{dialog}-cancel");
        for _ in 0..300 {
            let active = cx
                .update_window(window_handle, |_, window, cx| {
                    window.render_frame(cx);
                    window.has_active_dialog(cx) && window.try_find(cancel_id.clone()).is_some()
                })
                .map_err(|error| {
                    format!(
                        "window unavailable while waiting for {}: {error}",
                        overlay.slug()
                    )
                })?;
            if active {
                dialog_shown = true;
                break;
            }
            settle(cx, Duration::from_millis(10));
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        }
    }
    if result.is_ok() && !dialog_shown {
        let error = format!("overlay {slug} did not show its confirmation dialog");
        remove_stale_capture(&output_path, slug);
        return Err(error);
    }
    if let Err(error) = result {
        if plugin_confirmation.is_some() {
            remove_stale_capture(&output_path, slug);
            return Err(error);
        }
        eprintln!("skipped overlay {slug}: {error}");
        remove_stale_capture(&output_path, slug);
    } else {
        if overlay == SnapshotOverlay::QuickOpen {
            for _ in 0..300 {
                let ready = cx.update(|cx| shell.read(cx).snapshot_palette_files_ready(cx));
                if ready {
                    break;
                }
                settle(cx, Duration::from_millis(10));
                pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
            }
        }
        if overlay == SnapshotOverlay::CanvasPluginNodeMenu {
            cx.update_window(window_handle, |_, window, cx| {
                if window.try_find("popup-menu").is_none() {
                    return Err("canvas plugin menu did not open".to_owned());
                }
                window.click_at("popup-menu", point(px(2.), px(2.)), cx);
                Ok(())
            })
            .map_err(|error| format!("window unavailable while focusing menu: {error}"))??;
            pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
            for key in ["down", "down", "right"] {
                dispatch_key(window_handle, key, None, Modifiers::default(), cx)?;
            }
            pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        }
        if overlay == SnapshotOverlay::HoverPrimaryButton {
            let cursor = hovered_cursor_style(window_handle, cx);
            match cursor.as_deref() {
                Some(style) => println!("{slug} cursor_style={style}"),
                None => println!("{slug} cursor_style=unset"),
            }
        }
        if let Err(error) = save_capture(window_handle, &output_path, slug, cx) {
            remove_stale_capture(&output_path, slug);
            return Err(error);
        }
    }
    Ok(())
}

fn capture_opt_in_overlay(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    harness: &TestAppHarness,
    options: &SnapshotOptions,
    mode: ResolvedMode,
    overlay: OptInOverlay,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let slug = overlay.slug();
    let output_path = slug_output_path(&options.output_directory, options.locale, mode, slug);
    reset_overlays(window_handle, cx)?;
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.navigate(overlay.route(), cx));
        cx.refresh_windows();
    });
    if overlay == OptInOverlay::PluginInstallAssistant {
        let path = harness.data_directory().join(ASSISTANT_INSTALL_PACKAGE_FILE);
        cx.update(|cx| {
            shell.update(cx, |shell, _| shell.set_snapshot_plugin_install_path(path));
        });
    }
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    let opened = cx.update_window(window_handle, |_, window, cx| match overlay {
        OptInOverlay::PluginContributionConfirm => {
            let on_answer: Rc<dyn Fn(bool, &mut Window, &mut App)> =
                Rc::new(|_: bool, _: &mut Window, _: &mut App| {});
            ui::plugin_ui::show_plugin_contribution_confirmation(
                SharedString::from("Prompt Kit"),
                vec![
                    app::AssistantContribution::ReplaceAll,
                    app::AssistantContribution::Tools,
                    app::AssistantContribution::BeforeTurn,
                ],
                on_answer,
                window,
                cx,
            );
            Ok(())
        }
        OptInOverlay::PluginInstallAssistant => shell.update(cx, |shell, cx| {
            shell.snapshot_open_overlay(
                SnapshotOverlay::PluginPermission,
                Some("canvases/main/canvas.json"),
                window,
                cx,
            )
        }),
    });
    opened
        .map_err(|error| format!("window unavailable for {slug}: {error}"))?
        .map_err(|error| format!("failed to open {slug}: {error}"))?;
    let dialog = overlay.confirmation_dialog();
    let cancel_id = format!("{dialog}-cancel");
    let mut shown = false;
    for _ in 0..300 {
        let active = cx
            .update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.has_active_dialog(cx) && window.try_find(cancel_id.clone()).is_some()
            })
            .map_err(|error| format!("window unavailable for {slug}: {error}"))?;
        if active {
            shown = true;
            break;
        }
        settle(cx, Duration::from_millis(10));
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
    }
    if !shown {
        remove_stale_capture(&output_path, slug);
        return Err(format!("overlay {slug} did not show its confirmation dialog"));
    }
    settle(cx, ROUTE_SETTLE_DELAY);
    cx.update(|cx| cx.refresh_windows());
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    save_capture(window_handle, &output_path, slug, cx)
}

fn save_capture(
    window_handle: AnyWindowHandle,
    output_path: &Path,
    slug: &str,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            format!(
                "failed to create output directory {}: {error}",
                parent.display()
            )
        })?;
    }
    let rendered = cx
        .capture_screenshot(window_handle)
        .map_err(|error| format!("capture failed for {slug}: {error}"))?;
    rendered
        .save(output_path)
        .map_err(|error| format!("failed to write {}: {error}", output_path.display()))?;
    println!("{}", output_path.display());
    Ok(())
}

fn capture_all_snapshots(
    window_handle: AnyWindowHandle,
    shell: Entity<AppShell>,
    preferences: Entity<UiPreferences>,
    harness: &TestAppHarness,
    projects: &SnapshotProjects<'_>,
    options: SnapshotOptions,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    pump_frames(window_handle, INITIAL_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, INITIAL_SETTLE_DELAY);
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;

    let mut current_mode: Option<ResolvedMode> = None;
    let environment = CaptureEnvironment {
        shell: &shell,
        preferences: &preferences,
        harness,
        projects,
        options: &options,
    };
    for mode in &options.modes {
        if current_mode != Some(*mode) {
            apply_snapshot_mode(&preferences, *mode, options.style, options.palette, cx)?;
            current_mode = Some(*mode);
        }
        for spec in options
            .routes
            .iter()
            .filter(|spec| !is_deferred_route(**spec))
        {
            capture_route(window_handle, &environment, *mode, *spec, cx)?;
        }
        for overlay in options
            .overlays
            .iter()
            .filter(|overlay| !captures_in_panel_window(**overlay))
        {
            capture_overlay(
                window_handle,
                &shell,
                harness,
                projects.runtime,
                &options,
                *mode,
                *overlay,
                cx,
            )?;
        }
        if !options.galleries.is_empty() {
            let gallery_style = options
                .style
                .unwrap_or_else(|| cx.update(|cx| preferences.read(cx).theme_preference().style));
            cx.update(|cx| cx.set_reduce_motion(false));
            for spec in &options.galleries {
                let (gallery_handle, gallery_view) = open_gallery_window(
                    projects.handle.clone(),
                    options.window_size,
                    spec.page,
                    spec.style,
                    cx,
                )?;
                pump_frames(gallery_handle, INITIAL_FRAMES, Some(POINTER_AWAY), cx)?;
                settle(cx, INITIAL_SETTLE_DELAY);
                capture_gallery(
                    gallery_handle,
                    &gallery_view,
                    &preferences,
                    &options,
                    *mode,
                    *spec,
                    cx,
                )?;
                cx.update_window(gallery_handle, |_, window, _| window.remove_window())
                    .map_err(|error| {
                        format!("failed to close gallery window {}: {error}", spec.slug)
                    })?;
                cx.update_window(window_handle, |_, window, _| window.activate_window())
                    .map_err(|error| format!("failed to reactivate snapshot window: {error}"))?;
            }
            cx.update(|cx| cx.set_reduce_motion(true));
            apply_snapshot_mode(
                &preferences,
                *mode,
                Some(gallery_style),
                options.palette,
                cx,
            )?;
        }
    }
    for mode in &options.modes {
        apply_snapshot_mode(&preferences, *mode, options.style, options.palette, cx)?;
        for overlay in options
            .overlays
            .iter()
            .filter(|overlay| captures_in_panel_window(**overlay))
        {
            capture_overlay(
                window_handle,
                &shell,
                harness,
                projects.runtime,
                &options,
                *mode,
                *overlay,
                cx,
            )?;
        }
    }
    for mode in &options.modes {
        apply_snapshot_mode(&preferences, *mode, options.style, options.palette, cx)?;
        for spec in options
            .routes
            .iter()
            .filter(|spec| is_deferred_route(**spec))
        {
            capture_route(window_handle, &environment, *mode, *spec, cx)?;
        }
    }
    if !options.opt_in_overlays.is_empty() {
        for mode in &options.modes {
            apply_snapshot_mode(&preferences, *mode, options.style, options.palette, cx)?;
            for overlay in &options.opt_in_overlays {
                capture_opt_in_overlay(
                    window_handle,
                    &shell,
                    harness,
                    &options,
                    *mode,
                    *overlay,
                    cx,
                )?;
            }
        }
    }
    Ok(())
}

fn apply_snapshot_mode(
    preferences: &Entity<UiPreferences>,
    mode: ResolvedMode,
    style: Option<StyleTheme>,
    palette: Option<SnapshotPalette>,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let appearance = appearance_for_mode(mode);
    let (installed_style, installed_palette, installed_mode) = cx.update(|cx| {
        preferences.update(cx, |preferences, cx| {
            let mut theme = preferences.theme_preference().clone();
            theme.appearance = appearance;
            if let Some(style) = style {
                theme.style = style;
            }
            if let Some(palette) = palette {
                theme.palette = PaletteId(palette.id().to_owned());
            }
            preferences.set_theme_preference(theme, cx);
        });
        cx.refresh_windows();
        let installed = cx.global::<AppTheme>();
        (
            installed.style_theme,
            installed.palette.0.clone(),
            installed.mode,
        )
    });
    if installed_mode != mode {
        return Err(format!(
            "snapshot mode {mode} was not installed (installed {installed_mode})"
        ));
    }
    if let Some(style) = style
        && installed_style != style
    {
        return Err(format!(
            "snapshot style {style:?} was not installed (installed {installed_style:?})"
        ));
    }
    if let Some(palette) = palette
        && installed_palette != palette.id()
    {
        return Err(format!(
            "snapshot palette {} was not installed (installed {installed_palette})",
            palette.id()
        ));
    }
    Ok(())
}

fn captures_in_panel_window(overlay: SnapshotOverlay) -> bool {
    matches!(
        overlay,
        SnapshotOverlay::WorkspaceVersionHistory | SnapshotOverlay::WorkspaceTrash
    )
}

fn is_deferred_route(spec: RouteSpec) -> bool {
    is_reference_fixture(spec.fixture) || is_spine_fixture(spec.fixture)
}

fn open_snapshot_window(
    handle: AppHandle,
    initial_settings: Option<Settings>,
    locale: LocalePreference,
    window_size: WindowSize,
    cx: &mut HeadlessAppContext,
) -> Result<(AnyWindowHandle, Entity<AppShell>, Entity<UiPreferences>), String> {
    let (preferences, opened) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        let app_state = cx.new({
            let handle = handle.clone();
            move |cx| AppState::new(handle, cx)
        });
        let preferences = cx.new(move |cx| UiPreferences::new(handle, initial_settings, cx));
        preferences.update(cx, |preferences, cx| {
            preferences.set_locale(locale, cx);
        });
        let errors = cx.new(ErrorCenter::new);
        ErrorCenter::install_global(errors.clone(), cx);
        sync_keymap_and_menus(cx);

        let bounds = Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(window_size.width as f32), px(window_size.height as f32)),
        );
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::new_static("Openflow")),
                ..TitlebarOptions::default()
            }),
            focus: false,
            show: false,
            window_min_size: Some(size(
                px(MINIMUM_WINDOW_SIZE.width as f32),
                px(MINIMUM_WINDOW_SIZE.height as f32),
            )),
            app_id: Some("openflow".to_owned()),
            icon: window_icon(),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(window_options, cx, {
            let preferences = preferences.clone();
            move |window, cx| {
                cx.new(|cx| AppShell::new(app_state, preferences, errors, None, None, window, cx))
            }
        });
        (preferences, opened)
    });
    let (window_handle, shell) = cx
        .foreground_executor
        .block_test(opened)
        .map_err(|error| format!("failed to open snapshot window: {error}"))?;
    cx.update(|cx| {
        window_handle
            .update(cx, |_, window, _| window.activate_window())
            .map_err(|error| format!("failed to activate snapshot window: {error}"))?;
        Ok((window_handle, shell, preferences))
    })
}

fn snapshot_window_options(title: &'static str, window_size: WindowSize) -> WindowOptions {
    let bounds = Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(window_size.width as f32), px(window_size.height as f32)),
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(SharedString::new_static(title)),
            ..TitlebarOptions::default()
        }),
        focus: false,
        show: false,
        window_min_size: Some(size(
            px(MINIMUM_WINDOW_SIZE.width as f32),
            px(MINIMUM_WINDOW_SIZE.height as f32),
        )),
        app_id: Some("openflow".to_owned()),
        icon: window_icon(),
        ..WindowOptions::default()
    }
}

fn open_gallery_window(
    handle: AppHandle,
    window_size: WindowSize,
    page: GalleryPage,
    style: StyleTheme,
    cx: &mut HeadlessAppContext,
) -> Result<(AnyWindowHandle, Entity<GalleryView>), String> {
    let opened = cx.update(|cx| {
        let options = snapshot_window_options(
            "Openflow design gallery",
            WindowSize {
                width: window_size.width,
                height: page.height(style),
            },
        );
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| GalleryView::new(handle, page, window, cx))
        })
    });
    let (window_handle, view) = cx
        .foreground_executor
        .block_test(opened)
        .map_err(|error| format!("failed to open gallery window: {error}"))?;
    cx.update(|cx| {
        window_handle
            .update(cx, |_, window, _| window.activate_window())
            .map_err(|error| format!("failed to activate gallery window: {error}"))?;
        Ok((window_handle, view))
    })
}

fn remove_stale_capture(output_path: &Path, slug: &str) {
    match std::fs::remove_file(output_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => eprintln!("failed to remove stale {slug}: {error}"),
    }
}

fn capture_gallery(
    window_handle: AnyWindowHandle,
    view: &Entity<GalleryView>,
    preferences: &Entity<UiPreferences>,
    options: &SnapshotOptions,
    mode: ResolvedMode,
    spec: GallerySpec,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let output_path =
        snapshot_output_path(&options.output_directory, options.locale, mode, spec.slug);
    cx.update(|cx| {
        preferences.update(cx, |preferences, cx| {
            preferences.set_theme_style(spec.style, cx);
        });
        view.update(cx, |view, cx| {
            view.set_page(spec.page, cx);
            view.seed_celebration(cx);
        });
        cx.refresh_windows();
    });
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    let content_bottom = cx
        .update(|cx| view.read(cx).content_bottom())
        .ok_or_else(|| format!("gallery content did not lay out for {}", spec.slug))?;
    let height = content_bottom + px(GALLERY_BOTTOM_MARGIN);
    let scale_factor = cx
        .update_window(window_handle, |_, window, _| window.scale_factor())
        .map_err(|error| format!("window unavailable for {}: {error}", spec.slug))?;
    cx.update_window(window_handle, |_, window, cx| {
        window.resize(size(px(options.window_size.width as f32), height));
        cx.refresh_windows();
    })
    .map_err(|error| format!("failed to resize {}: {error}", spec.slug))?;
    cx.simulate_window_scale_factor_change(window_handle, scale_factor);
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    save_capture(window_handle, &output_path, spec.slug, cx)
}

fn capture_task_center_window(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    harness: &TestAppHarness,
    options: &SnapshotOptions,
    mode: ResolvedMode,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let output_path = overlay_output_path(
        &options.output_directory,
        options.locale,
        mode,
        SnapshotOverlay::TaskCenter,
    );
    harness.seed_task_center_snapshot_tasks();
    cx.update(|cx| {
        shell.update(cx, |shell, cx| {
            shell.navigate(Route::Workspace, cx);
            shell.snapshot_resync(cx);
        });
        cx.refresh_windows();
    });
    reset_snapshot_panels(shell, cx);
    open_snapshot_canvas(window_handle, shell, cx);
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    cx.update_window(window_handle, |_, window, cx| {
        if window.try_find("task-center-trigger").is_none() {
            return Err("task center trigger is unavailable".to_owned());
        }
        window.click("task-center-trigger", cx);
        Ok(())
    })
    .map_err(|error| format!("window unavailable for task-center: {error}"))??;
    settle(cx, ROUTE_SETTLE_DELAY);
    cx.update(|cx| cx.refresh_windows());
    pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    let result = save_capture(window_handle, &output_path, "task-center", cx);
    if let Err(error) = cx.update_window(window_handle, |_, window, cx| {
        window.click("task-center-trigger", cx);
    }) {
        logging::warn!(reason = %error, "task center close failed");
    }
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    harness.clear_snapshot_tasks();
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.snapshot_resync(cx));
        cx.refresh_windows();
    });
    result
}

const HISTORY_SAMPLE_DIRECTORY: &str = "history-sample";

fn fixture_png(color: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(320, 180, image::Rgba(color));
    let mut bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut bytes);
    if let Err(error) =
        image::DynamicImage::ImageRgba8(image).write_to(&mut cursor, image::ImageFormat::Png)
    {
        logging::warn!(reason = %error, "snapshot png fixture encode failed");
    }
    bytes
}

async fn trash_fixture_entry(
    handle: &AppHandle,
    path: &str,
    bytes: &[u8],
    reason: TrashReason,
    symbol: Option<&str>,
    candidate: Option<&str>,
) -> Result<Option<app::TrashId>, String> {
    let path = WorkspacePath::parse(path).map_err(|error| format!("{error:?}"))?;
    let mut entry = MediaTrashCandidate::new(
        path,
        FileRevision::from_bytes(bytes),
        reason,
    );
    if let Some(symbol) = symbol {
        entry = entry.with_symbol(symbol);
    }
    if let Some(candidate) = candidate {
        entry = entry.with_candidate(candidate);
    }
    let request = MediaTrashRequest::new()
        .with_candidate(entry)
        .without_undo();
    let report = handle
        .trash_media(request, Default::default())
        .await
        .map_err(|error| format!("{error:?}"))?;
    Ok(report.entries().first().map(|entry| entry.id().clone()))
}

fn age_trash_entry(
    directory: &Path,
    id: &app::TrashId,
    age: chrono::Duration,
) -> Result<(), String> {
    let path = directory.join(format!(".openflow/trash/entries/{}.json", id.as_str()));
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("failed to read trash fixture entry: {error}"))?;
    let mut value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("failed to parse trash fixture entry: {error}"))?;
    let removed_at = (chrono::Utc::now() - age)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "removed_at".to_owned(),
            serde_json::Value::String(removed_at),
        );
    }
    let encoded = serde_json::to_vec_pretty(&value)
        .map_err(|error| format!("failed to encode trash fixture entry: {error}"))?;
    std::fs::write(&path, encoded)
        .map_err(|error| format!("failed to write trash fixture entry: {error}"))?;
    Ok(())
}

fn prepare_history_sample(
    runtime: &tokio::runtime::Runtime,
    handle: &AppHandle,
    directory: &Path,
) -> Result<(), String> {
    if directory.join("openflow.toml").is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("failed to create history sample directory: {error}"))?;
    runtime.block_on(async {
        handle
            .create_semantic_project(
                NewSemanticProject::new(directory.to_path_buf(), "History Sample")
                    .with_creative_defaults(CreativeDefaults::default()),
            )
            .await
            .map_err(|error| format!("{error:?}"))?;
        std::fs::create_dir_all(directory.join("media/imports"))
            .map_err(|error| format!("failed to create history media directory: {error}"))?;
        std::fs::create_dir_all(directory.join("media/outputs"))
            .map_err(|error| format!("failed to create history outputs directory: {error}"))?;
        for (path, text) in [
            ("docs/one.md", "# One\n"),
            ("docs/two.md", "# Two\n"),
            ("docs/three.md", "# Three\n"),
        ] {
            let path = WorkspacePath::parse(path).map_err(|error| format!("{error:?}"))?;
            handle
                .write_project_file(&path, text, None)
                .await
                .map_err(|error| format!("{error:?}"))?;
            if path.as_str() != "docs/three.md" {
                let epoch = handle
                    .project_epoch()
                    .map_err(|error| format!("{error:?}"))?;
                handle
                    .checkpoint_before_agent_edit(epoch, Default::default())
                    .await
                    .map_err(|error| format!("{error:?}"))?;
            }
        }
        handle
            .checkpoint_project("Milestone".to_owned())
            .map_err(|error| format!("{error:?}"))?
            .result()
            .await
            .map_err(|error| format!("{error:?}"))?;
        let old_bytes = fixture_png([92, 126, 158, 255]);
        std::fs::write(directory.join("media/imports/old.png"), &old_bytes)
            .map_err(|error| format!("failed to write history media fixture: {error}"))?;
        let media_path =
            WorkspacePath::parse("media/imports/old.png").map_err(|error| format!("{error:?}"))?;
        handle
            .trash_media(
                MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                    media_path,
                    FileRevision::from_bytes(&old_bytes),
                    TrashReason::Replaced,
                )),
                Default::default(),
            )
            .await
            .map_err(|error| format!("{error:?}"))?;
        let node_path = WorkspacePath::parse("canvases/main/nodes/shot01.xml")
            .map_err(|error| format!("{error:?}"))?;
        handle
            .write_project_file(
                &node_path,
                "<image-gen id=\"shot01\" name=\"雨夜推门\">\n  <params provider=\"snapshot-media\" model=\"snapshot-image\" />\n  <prompt>雨夜客栈门口，灯笼映着湿漉漉的石阶。</prompt>\n</image-gen>\n",
                None,
            )
            .await
            .map_err(|error| format!("{error:?}"))?;
        handle
            .refresh_semantic_snapshot()
            .await
            .map_err(|error| format!("{error:?}"))?;
        let image_take = fixture_png([158, 122, 92, 255]);
        std::fs::write(directory.join("media/outputs/shot01-take-01.png"), &image_take)
            .map_err(|error| format!("failed to write candidate fixture: {error}"))?;
        trash_fixture_entry(
            &handle,
            "media/outputs/shot01-take-01.png",
            &image_take,
            TrashReason::CandidateDiscarded,
            Some("shot01"),
            Some("task-shot01:0"),
        )
        .await?;
        let expiring = fixture_png([122, 158, 92, 255]);
        std::fs::write(directory.join("media/outputs/shot01-take-02.png"), &expiring)
            .map_err(|error| format!("failed to write candidate fixture: {error}"))?;
        let expiring_id = trash_fixture_entry(
            &handle,
            "media/outputs/shot01-take-02.png",
            &expiring,
            TrashReason::CandidateDiscarded,
            Some("shot01"),
            Some("task-shot01:1"),
        )
        .await?;
        if let Some(id) = expiring_id {
            age_trash_entry(
                directory,
                &id,
                chrono::Duration::days(6) + chrono::Duration::hours(18),
            )?;
        }
        let video = snapshot_video_bytes();
        std::fs::write(directory.join("media/outputs/shot01-take-03.mp4"), &video)
            .map_err(|error| format!("failed to write video candidate fixture: {error}"))?;
        trash_fixture_entry(
            &handle,
            "media/outputs/shot01-take-03.mp4",
            &video,
            TrashReason::CandidateDiscarded,
            Some("shot01"),
            Some("task-shot01:2"),
        )
        .await?;
        let orphan = fixture_png([158, 92, 122, 255]);
        std::fs::write(directory.join("media/outputs/orphan-take.png"), &orphan)
            .map_err(|error| format!("failed to write orphan fixture: {error}"))?;
        trash_fixture_entry(
            &handle,
            "media/outputs/orphan-take.png",
            &orphan,
            TrashReason::CandidateNotAdopted,
            Some("deleted-shot"),
            Some("task-orphan:0"),
        )
        .await?;
        let notes_path = WorkspacePath::parse("media/imports/treatment-notes.md")
            .map_err(|error| format!("{error:?}"))?;
        let notes = "# Treatment\n\nRain on the inn steps.\n";
        handle
            .write_project_file(&notes_path, notes, None)
            .await
            .map_err(|error| format!("{error:?}"))?;
        trash_fixture_entry(
            &handle,
            "media/imports/treatment-notes.md",
            notes.as_bytes(),
            TrashReason::Manual,
            None,
            None,
        )
        .await?;
        handle
            .close_project()
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok::<(), String>(())
    })
}

fn reset_history_sessions(directory: &Path) -> Result<(), String> {
    let sessions = directory.join(".agent").join("sessions");
    match std::fs::remove_dir_all(&sessions) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("failed to reset history sessions: {error}")),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Every panel capture needs the window, shell, harness, runtime and snapshot options."
)]
fn capture_workspace_panel(
    main_window: AnyWindowHandle,
    shell: &Entity<AppShell>,
    harness: &TestAppHarness,
    options: &SnapshotOptions,
    runtime: &tokio::runtime::Runtime,
    mode: ResolvedMode,
    overlay: SnapshotOverlay,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let slug = overlay.slug();
    let output_path = overlay_output_path(&options.output_directory, options.locale, mode, overlay);
    let handle = harness.handle();
    let history_directory = harness.data_directory().join(HISTORY_SAMPLE_DIRECTORY);
    let sample_directory = harness.data_directory().join(SAMPLE_PROJECT_DIRECTORY);
    reset_history_sessions(&history_directory)?;
    runtime
        .block_on(handle.open_semantic_project(ProjectLocation::new(history_directory)))
        .map_err(|error| format!("failed to open history sample: {error:?}"))?;
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.navigate(Route::Workspace, cx));
        cx.refresh_windows();
    });
    pump_frames(main_window, INITIAL_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    if let Ok(path) = WorkspacePath::parse("docs/three.md") {
        cx.update_window(main_window, |_, window, cx| {
            let Some(workspace) = shell.read(cx).workspace().cloned() else {
                return;
            };
            workspace.update(cx, |workspace, cx| {
                workspace.open_target(WorkspaceTabTarget::Document(path.clone()), window, cx);
            });
        })
        .map_err(|error| format!("failed to open the history document: {error}"))?;
        settle(cx, ROUTE_SETTLE_DELAY);
    }
    cx.update_window(main_window, |_, window, cx| {
        let Some(workspace) = shell.read(cx).workspace().cloned() else {
            return Err("workspace is unavailable for the snapshot panel".to_owned());
        };
        workspace.update(cx, |workspace, cx| match overlay {
            SnapshotOverlay::WorkspaceVersionHistory => workspace.open_version_history(window, cx),
            SnapshotOverlay::WorkspaceTrash => workspace.open_trash(window, cx),
            _ => {}
        });
        Ok::<(), String>(())
    })
    .map_err(|error| format!("window unavailable for {slug}: {error}"))??;
    let mut result = pump_frames(main_window, INITIAL_FRAMES, Some(POINTER_AWAY), cx);
    if result.is_ok() {
        settle(cx, ROUTE_SETTLE_DELAY);
    }
    if result.is_ok() && overlay == SnapshotOverlay::WorkspaceTrash {
        for _ in 0..100 {
            let count = cx.update(|cx| {
                shell
                    .read(cx)
                    .workspace()
                    .map(|workspace| {
                        workspace
                            .read(cx)
                            .project_trash_panel()
                            .read(cx)
                            .entry_count()
                    })
                    .unwrap_or(0)
            });
            if count > 0 {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            if let Err(error) = pump_frames(main_window, 1, Some(POINTER_AWAY), cx) {
                result = Err(error);
                break;
            }
        }
    }
    if result.is_ok() && overlay == SnapshotOverlay::WorkspaceVersionHistory {
        for _ in 0..100 {
            let count = cx.update(|cx| {
                shell
                    .read(cx)
                    .workspace()
                    .map(|workspace| {
                        workspace
                            .read(cx)
                            .project_history_panel()
                            .read(cx)
                            .entry_count()
                    })
                    .unwrap_or(0)
            });
            if count >= 2 {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            if let Err(error) = pump_frames(main_window, 1, Some(POINTER_AWAY), cx) {
                result = Err(error);
                break;
            }
        }
        if result.is_ok() {
            let panel = cx.update(|cx| {
                shell
                    .read(cx)
                    .workspace()
                    .map(|workspace| workspace.read(cx).project_history_panel().clone())
            });
            if let Some(panel) = panel {
                panel.update(cx, |panel, cx| panel.select_entry(1, cx));
            }
        }
        for _ in 0..100 {
            let ready = cx.update(|cx| {
                shell
                    .read(cx)
                    .workspace()
                    .map(|workspace| {
                        workspace
                            .read(cx)
                            .project_history_panel()
                            .read(cx)
                            .plan()
                            .is_some()
                    })
                    .unwrap_or(false)
            });
            if ready {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            if let Err(error) = pump_frames(main_window, 1, Some(POINTER_AWAY), cx) {
                result = Err(error);
                break;
            }
        }
    }
    if result.is_ok() {
        settle(cx, ROUTE_SETTLE_DELAY);
        cx.update(|cx| cx.refresh_windows());
        result = pump_frames(main_window, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx);
    }
    if result.is_ok() {
        result = save_capture(main_window, &output_path, slug, cx);
    }
    if let Err(error) = runtime.block_on(handle.close_project()) {
        logging::warn!(error.code = %error.code(), "history sample close failed");
    }
    runtime
        .block_on(handle.open_semantic_project(ProjectLocation::new(sample_directory)))
        .map_err(|error| format!("failed to reopen sample project: {error:?}"))?;
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.navigate(Route::Workspace, cx));
        cx.refresh_windows();
    });
    if let Err(error) = cx.update_window(main_window, |_, window, _| window.activate_window()) {
        logging::warn!(reason = %error, "snapshot window activation failed");
    }
    if let Err(error) = pump_frames(main_window, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx) {
        logging::warn!(reason = %error, "snapshot window restore failed");
    }
    settle(cx, ROUTE_SETTLE_DELAY);
    result
}

fn compare_media_items() -> Result<(MediaItem, MediaItem), String> {
    let mut items = snapshot_media_items(2).into_iter();
    match (items.next(), items.next()) {
        (Some(before), Some(after)) => Ok((before, after)),
        _ => Err("media comparison fixtures are unavailable".to_owned()),
    }
}

fn capture_media_overlay(
    window_handle: AnyWindowHandle,
    shell: &Entity<AppShell>,
    harness: &TestAppHarness,
    options: &SnapshotOptions,
    mode: ResolvedMode,
    overlay: SnapshotOverlay,
    cx: &mut HeadlessAppContext,
) -> Result<(), String> {
    let output_path = overlay_output_path(&options.output_directory, options.locale, mode, overlay);
    let handle = harness.handle();
    let media_directory = harness.data_directory().join("assets");
    let items = snapshot_playback_items(&media_directory);
    let comparing = overlay == SnapshotOverlay::MediaViewerCompare;
    let pair = if comparing {
        Some(compare_media_items()?)
    } else {
        None
    };
    cx.update(|cx| {
        shell.update(cx, |shell, cx| shell.navigate(Route::Workspace, cx));
        cx.refresh_windows();
    });
    pump_frames(window_handle, PRE_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
    settle(cx, ROUTE_SETTLE_DELAY);
    let opened = cx
        .update_window(window_handle, |_, window, cx| match pair {
            Some((before, after)) => {
                MediaViewer::open_compare(handle.clone(), before, after, None, window, cx)
            }
            None => MediaViewer::open(handle.clone(), items, 1, None, window, cx),
        })
        .map_err(|error| format!("window unavailable for {}: {error}", overlay.slug()))?;
    match opened {
        ViewerOpenResult::Opened => {}
        ViewerOpenResult::Empty => {
            return Err(format!("{} has no media to show", overlay.slug()));
        }
        ViewerOpenResult::OverlayActive => {
            return Err(format!("{} found another overlay open", overlay.slug()));
        }
        ViewerOpenResult::HostUnavailable => {
            return Err(format!("{} found no media viewer host", overlay.slug()));
        }
    }
    let capture = (|| {
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        settle(cx, ROUTE_SETTLE_DELAY);
        cx.update_window(window_handle, |_, window, cx| {
            if comparing && window.try_find("media-viewer-mode-slider").is_some() {
                window.click("media-viewer-mode-slider", cx);
            }
            if window.try_find("media-viewer-info-pane").is_none()
                && window.try_find("media-viewer-info").is_some()
            {
                window.click("media-viewer-info", cx);
            }
        })
        .map_err(|error| {
            format!(
                "window unavailable for {} info pane: {error}",
                overlay.slug()
            )
        })?;
        pump_frames(window_handle, POST_SETTLE_FRAMES, Some(POINTER_AWAY), cx)?;
        save_capture(window_handle, &output_path, overlay.slug(), cx)
    })();
    cx.update_window(window_handle, |_, window, cx| {
        MediaViewer::close(window, cx)
    })
    .map_err(|error| {
        format!(
            "window unavailable while closing {}: {error}",
            overlay.slug()
        )
    })?;
    for _ in 0..40 {
        pump_frames(window_handle, 1, Some(POINTER_AWAY), cx)?;
        let open = cx
            .update_window(window_handle, |_, window, cx| {
                window
                    .root::<Root>()
                    .flatten()
                    .and_then(|root| root.read(cx).plugin::<MediaViewer>())
                    .is_some_and(|viewer| viewer.read(cx).is_open())
            })
            .map_err(|error| {
                format!(
                    "window unavailable while closing {}: {error}",
                    overlay.slug()
                )
            })?;
        if !open {
            break;
        }
    }
    capture
}

fn plugin_confirmation_dialog(overlay: SnapshotOverlay) -> Option<&'static str> {
    match overlay {
        SnapshotOverlay::PluginPermission => Some("plugin-install"),
        SnapshotOverlay::PluginUninstall => Some("plugin-uninstall"),
        SnapshotOverlay::PluginDeleteData => Some("plugin-delete-data"),
        SnapshotOverlay::PluginActionPermission => Some("plugin-action-confirm"),
        _ => None,
    }
}

fn needs_semantic_canvas_fixture(options: &SnapshotOptions) -> bool {
    options
        .routes
        .iter()
        .any(|route| {
            matches!(
                route.fixture,
                FixtureState::SemanticCanvas | FixtureState::CanvasCandidateStrip
            )
        })
        || options.overlays.iter().any(|overlay| {
            matches!(
                overlay,
                SnapshotOverlay::CanvasContextMenu
                    | SnapshotOverlay::CanvasNodeContextMenu
                    | SnapshotOverlay::CanvasAddNodeMenu
                    | SnapshotOverlay::CanvasPluginNodeMenu
                    | SnapshotOverlay::PluginActionPermission
                    | SnapshotOverlay::AssistantPluginToolApproval
            )
        })
        || options.routes.iter().any(|route| {
            workspace_fixture(route.fixture).is_some()
                && route.fixture != FixtureState::AssistantReferences
        })
}

fn run_snapshot(options: SnapshotOptions) -> Result<(), String> {
    ui::snapshot::snapshot_pin_clock();
    ui::snapshot::snapshot_pin_storage_path("/home/openflow/.local/share/openflow");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("failed to build tokio runtime: {error}"))?;
    ui::state::runtime::install(runtime.handle().clone());
    let harness = runtime
        .block_on(TestAppHarness::start_for_snapshot(
            "off,app::snapshot_fixture=debug",
        ))
        .map_err(|error| format!("failed to start test harness: {error:?}"))?;
    let candidate_strip_fixture = options
        .routes
        .iter()
        .any(|route| route.fixture == FixtureState::CanvasCandidateStrip);
    let media_provider = if candidate_strip_fixture {
        ScriptedMediaProvider::new(sample_media_descriptor()).with_enum_parameter(
            "snapshot-image",
            app::MediaType::Image,
            "resolution",
            None,
            &["1024x1024"],
            Some("1024x1024"),
            true,
        )
    } else {
        ScriptedMediaProvider::new(sample_media_descriptor())
    };
    let media_provider = Arc::new(media_provider);
    harness.install_media_provider(Arc::clone(&media_provider));
    harness
        .seed_snapshot_logs()
        .map_err(|error| format!("failed to seed snapshot logs: {error:?}"))?;
    write_snapshot_media(harness.data_directory())?;
    let handle = harness.handle();
    let history_directory = harness.data_directory().join(HISTORY_SAMPLE_DIRECTORY);
    prepare_history_sample(&runtime, &handle, &history_directory)?;
    let plugins_fixture = options
        .routes
        .iter()
        .any(|route| route.fixture == FixtureState::PluginsInstalled)
        || options
            .overlays
            .iter()
            .any(|overlay| is_plugin_overlay(*overlay))
        || !options.opt_in_overlays.is_empty();
    let mut plugin_install_path = None;
    if plugins_fixture {
        runtime
            .block_on(harness.install_plugin_fixture("example.preferences"))
            .map_err(|error| format!("failed to install example.preferences: {error:?}"))?;
        let captions = runtime
            .block_on(harness.install_plugin_fixture("example.captions"))
            .map_err(|error| format!("failed to install example.captions: {error:?}"))?;
        plugin_install_path = Some(installed_package_path(&harness, &captions));
    }
    if options
        .routes
        .iter()
        .any(|route| route.fixture == FixtureState::PluginAssistantInstalled)
    {
        for name in ["example.assistant", "example.assistant-two"] {
            runtime
                .block_on(harness.install_plugin_fixture(name))
                .map_err(|error| format!("failed to install {name}: {error:?}"))?;
        }
    }
    if options
        .opt_in_overlays
        .contains(&OptInOverlay::PluginInstallAssistant)
    {
        let bytes = TestAppHarness::plugin_fixture_package("example.assistant")
            .map_err(|error| format!("failed to build example.assistant: {error:?}"))?;
        std::fs::write(
            harness.data_directory().join(ASSISTANT_INSTALL_PACKAGE_FILE),
            bytes,
        )
        .map_err(|error| format!("failed to write assistant install package: {error}"))?;
    }
    if media_fixture_selected(&options) {
        runtime
            .block_on(seed_sample_media_settings(&handle))
            .map_err(|error| format!("failed to seed sample media settings: {error}"))?;
    }
    if media_plugin_source_selected(&options) {
        runtime
            .block_on(seed_sample_plugin_media_source(&harness, &handle))
            .map_err(|error| format!("failed to seed the sample plugin media source: {error}"))?;
    }
    let reference_directory = harness.data_directory().join(REFERENCE_PROJECT_DIRECTORY);
    let spine_directory = harness.data_directory().join(SPINE_SAMPLE_DIRECTORY);
    let assistant_references_directory = harness
        .data_directory()
        .join(ASSISTANT_REFERENCES_PROJECT_DIRECTORY);
    let title_card_directory = harness
        .data_directory()
        .join(TITLE_CARD_PROJECT_DIRECTORY);
    for directory in [
        &reference_directory,
        &spine_directory,
        &assistant_references_directory,
        &title_card_directory,
    ] {
        std::fs::create_dir_all(directory).map_err(|error| {
            format!(
                "failed to create snapshot project directory {}: {error}",
                directory.display()
            )
        })?;
    }
    if options
        .routes
        .iter()
        .any(|route| is_reference_fixture(route.fixture))
        && !reference_directory.join("openflow.toml").is_file()
    {
        runtime
            .block_on(prepare_reference_project(&handle, &reference_directory))
            .map_err(|error| format!("failed to prepare reference project: {error:?}"))?;
    }
    if options
        .routes
        .iter()
        .any(|route| route.fixture == FixtureState::AssistantReferences)
        && !assistant_references_directory.join("openflow.toml").is_file()
    {
        runtime
            .block_on(prepare_assistant_references_project(
                &handle,
                &assistant_references_directory,
            ))
            .map_err(|error| format!("failed to prepare assistant references project: {error:?}"))?;
    }
    if options
        .routes
        .iter()
        .any(|route| route.fixture == FixtureState::SemanticTitleCardInspector)
        && !title_card_directory.join("openflow.toml").is_file()
    {
        runtime
            .block_on(prepare_title_card_sample(&handle, &title_card_directory))
            .map_err(|error| format!("failed to prepare title card project: {error:?}"))?;
    }
    if options
        .routes
        .iter()
        .any(|route| is_spine_fixture(route.fixture))
        && !spine_directory.join("openflow.toml").is_file()
    {
        runtime
            .block_on(prepare_spine_sample(&handle, &spine_directory))
            .map_err(|error| format!("failed to prepare spine project: {error:?}"))?;
    }
    let project_directory = harness.data_directory().join(SAMPLE_PROJECT_DIRECTORY);
    std::fs::create_dir_all(&project_directory).map_err(|error| {
        format!(
            "failed to create sample project directory {}: {error}",
            project_directory.display()
        )
    })?;
    runtime
        .block_on(prepare_semantic_sample(&handle, &project_directory))
        .map_err(|error| format!("failed to prepare semantic sample: {error:?}"))?;
    if needs_semantic_canvas_fixture(&options) {
        runtime
            .block_on(prepare_semantic_canvas_sample(&handle))
            .map_err(|error| format!("failed to prepare semantic canvas sample: {error:?}"))?;
    }
    if candidate_strip_fixture {
        prepare_canvas_candidate_strip_fixture(&runtime, &handle, &media_provider)?;
    }
    runtime
        .block_on(pin_sample_project_timestamps(&handle))
        .map_err(|error| format!("failed to pin sample project timestamps: {error:?}"))?;
    if let Err(error) = runtime.block_on(seed_sample_text_provider(&handle)) {
        eprintln!("sample text provider unavailable: {error}");
    }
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

    let playback_duration_override = SnapshotPlaybackDurationOverride::default();
    let capture_result = {
        let mut cx = HeadlessAppContext::with_platform(
            gpui_kit::platform::current_platform(true).text_system(),
            Arc::new(AppAssets),
            gpui_kit::platform::current_headless_renderer,
        );
        cx.update(|cx| {
            let duration_override = playback_duration_override.clone();
            PlaybackState::install_with_backend(cx, move |sink| {
                Ok(Arc::new(SnapshotPlaybackBackend::new(sink, duration_override))
                    as Arc<dyn PlaybackBackend>)
            });
        });
        let capture_handle = handle.clone();
        let projects = SnapshotProjects {
            handle: &capture_handle,
            runtime: &runtime,
            sample_directory: &project_directory,
            reference_directory: &reference_directory,
            spine_directory: &spine_directory,
            assistant_references_directory: &assistant_references_directory,
            title_card_directory: &title_card_directory,
            playback_duration_override: &playback_duration_override,
        };
        open_snapshot_window(
            handle,
            initial_settings,
            options.locale,
            options.window_size,
            &mut cx,
        )
        .and_then(|(window_handle, shell, preferences)| {
            if let Some(path) = plugin_install_path.clone() {
                shell.update(&mut cx, |shell, _cx| {
                    shell.set_snapshot_plugin_install_path(path);
                });
            }
            capture_all_snapshots(
                window_handle,
                shell,
                preferences,
                &harness,
                &projects,
                options,
                &mut cx,
            )
        })
    };

    let shutdown_result = runtime.block_on(harness.shutdown());
    capture_result?;
    shutdown_result.map_err(|error| format!("test harness shutdown failed: {error:?}"))?;
    Ok(())
}

fn usage() -> &'static str {
    "usage: ui_snapshot --out <dir> [--routes <list|all|none>] [--overlays <list|all|none>] [--modes light,dark] [--locale en|zh-CN] [--size WIDTHxHEIGHT] [--palette graphite|paper|tide] [--style precision|tactile]\n\
     \n\
     The semantic-library and semantic-inspector routes are opt-in: pass one or both in --routes.\n\
     The home-activity route is opt-in and captures Home with seeded task activity.\n\
     The assemble-film-ready route is opt-in and captures Assemble Film with a paused Ready preview.\n\
     The settings-plugin-busy route is opt-in and captures the example plugin settings page in its busy state.\n\
     The settings-plugin-assistant and settings-plugins-assistant-order routes are opt-in.\n\
     The plugin-contribution-confirm and plugin-install-assistant overlays are opt-in.\n\
     Workspace routes and overlays use the semantic sample project; the document route uses a separate reference project."
}

fn main() -> ExitCode {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }
    let options = match parse_arguments(arguments) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            eprintln!("{}", usage());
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
        DEFAULT_WINDOW_SIZE, FixtureState, GALLERY_SPECS, LocalePreference, OptInOverlay,
        OverlaySelection, ROUTE_SPECS, ResolvedMode, Route, SettingsSection, SnapshotOverlay,
        SnapshotPalette, SnapshotPlaybackBackend, SnapshotPlaybackDurationOverride, WindowSize,
        assemble_film_preview_is_ready, default_galleries, default_modes, default_overlays,
        default_routes, needs_semantic_canvas_fixture, overlay_output_path, parse_arguments,
        parse_overlays, parse_palette, parse_style, parse_window_size, plugin_confirmation_dialog,
        route_slug, snapshot_fixture_fits_canvas, snapshot_output_path,
        snapshot_scratch_scroll_delta,
    };
    use app::playback::{
        ExtractionId, ExtractionRequest, ExtractionResult, OpenRequest, PlaybackBackend,
        PlaybackEvent, PlaybackEventSink, PlaybackMetadata, PlaybackSnapshot, PlaybackStatus,
        SessionId,
    };
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use theme::StyleTheme;

    #[test]
    fn parses_defaults_when_only_output_directory_is_provided() {
        let parsed = parse_arguments(["--out".to_owned(), "/tmp/out".to_owned()]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(options.output_directory, PathBuf::from("/tmp/out"));
            assert_eq!(options.routes, default_routes());
            assert_eq!(options.galleries, default_galleries());
            assert_eq!(options.overlays, default_overlays());
            assert!(options.opt_in_overlays.is_empty());
            assert_eq!(options.modes, default_modes());
            assert_eq!(options.locale, LocalePreference::ZhCn);
            assert_eq!(options.window_size, DEFAULT_WINDOW_SIZE);
            assert_eq!(options.palette, None);
            assert_eq!(options.style, None);
        }
    }

    #[test]
    fn parses_gallery_route_tokens_for_both_styles() {
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "design_gallery, DESIGN-GALLERY-TACTILE".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert!(options.routes.is_empty());
            assert_eq!(options.galleries, GALLERY_SPECS.to_vec());
            assert_eq!(
                options
                    .galleries
                    .iter()
                    .map(|gallery| gallery.slug)
                    .collect::<Vec<_>>(),
                vec![
                    "design-gallery",
                    "design-gallery-2",
                    "design-gallery-tactile",
                    "design-gallery-tactile-2",
                ]
            );
            assert_eq!(
                options
                    .galleries
                    .iter()
                    .map(|gallery| gallery.style)
                    .collect::<Vec<_>>(),
                vec![
                    StyleTheme::Precision,
                    StyleTheme::Precision,
                    StyleTheme::Tactile,
                    StyleTheme::Tactile,
                ]
            );
        }
    }

    #[test]
    fn parses_every_documented_window_size_preset() {
        for (value, width, height) in [
            ("960x700", 960, 700),
            ("1280x800", 1280, 800),
            ("1920x1080", 1920, 1080),
            ("2560x1080", 2560, 1080),
        ] {
            assert_eq!(parse_window_size(value), Ok(WindowSize { width, height }));
        }
    }

    #[test]
    fn parses_window_size_and_rejects_sizes_below_the_minimum_window() {
        assert_eq!(
            parse_window_size("960x700"),
            Ok(WindowSize {
                width: 960,
                height: 700,
            })
        );
        assert_eq!(
            parse_window_size(" 1440X900 "),
            Ok(WindowSize {
                width: 1440,
                height: 900,
            })
        );
        assert!(parse_window_size("959x700").is_err());
        assert!(parse_window_size("960x699").is_err());
        assert!(parse_window_size("1280").is_err());
        assert!(parse_window_size("widex800").is_err());
    }

    #[test]
    fn parses_filtered_routes_overlays_modes_and_locale() {
        let parsed = parse_arguments([
            "--out=/tmp/snap".to_owned(),
            "--routes".to_owned(),
            "home,projects,assets,settings-text-models".to_owned(),
            "--overlays".to_owned(),
            "new-project,canvas_context_menu".to_owned(),
            "--modes".to_owned(),
            "dark".to_owned(),
            "--locale".to_owned(),
            "en".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(options.output_directory, PathBuf::from("/tmp/snap"));
            assert_eq!(
                options
                    .routes
                    .iter()
                    .map(|spec| spec.route)
                    .collect::<Vec<_>>(),
                vec![
                    Route::Home,
                    Route::Projects,
                    Route::Assets,
                    Route::Settings(SettingsSection::TextModels),
                ]
            );
            assert_eq!(
                options.overlays,
                vec![
                    SnapshotOverlay::NewProject,
                    SnapshotOverlay::CanvasContextMenu,
                ]
            );
            assert_eq!(options.modes, vec![ResolvedMode::Dark]);
            assert_eq!(options.locale, LocalePreference::En);
        }
    }

    #[test]
    fn parses_palette_and_style_overrides() {
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--palette".to_owned(),
            "paper".to_owned(),
            "--style".to_owned(),
            "tactile".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(options.palette, Some(SnapshotPalette::Paper));
            assert_eq!(options.style, Some(StyleTheme::Tactile));
        }
        assert_eq!(parse_palette(" TIDE "), Ok(SnapshotPalette::Tide));
        assert_eq!(parse_style("Precision"), Ok(StyleTheme::Precision));
    }

    #[test]
    fn rejects_unknown_palette_and_style_values() {
        for (flag, value) in [("--palette", "neon"), ("--style", "rounded")] {
            assert!(
                parse_arguments([
                    "--out".to_owned(),
                    "/tmp/out".to_owned(),
                    flag.to_owned(),
                    value.to_owned(),
                ])
                .is_err()
            );
        }
        assert!(parse_palette("graphite,paper").is_err());
        assert!(parse_style("precision,tactile").is_err());
        for flag in ["--palette", "--style"] {
            assert!(
                parse_arguments(["--out".to_owned(), "/tmp/out".to_owned(), flag.to_owned(),])
                    .is_err()
            );
            assert!(
                parse_arguments([
                    "--out".to_owned(),
                    "/tmp/out".to_owned(),
                    format!("{flag}="),
                ])
                .is_err()
            );
        }
    }

    #[test]
    fn keeps_home_activity_route_opt_in_and_ordered() {
        assert!(
            !default_routes()
                .iter()
                .any(|spec| spec.slug == "home-activity")
        );
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "home-activity,welcome,home".to_owned(),
            "--overlays".to_owned(),
            "none".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(
                options
                    .routes
                    .iter()
                    .map(|spec| spec.slug)
                    .collect::<Vec<_>>(),
                vec!["home-activity", "welcome", "home"]
            );
            if let Some(spec) = options.routes.first() {
                assert_eq!(spec.slug, "home-activity");
                assert_eq!(spec.route, Route::Home);
                assert_eq!(spec.fixture, FixtureState::HomeActivity);
            }
        }
    }

    #[test]
    fn accepts_none_and_all_for_routes_and_overlays() {
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "none".to_owned(),
            "--overlays".to_owned(),
            "all".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert!(options.routes.is_empty());
            assert_eq!(options.overlays, default_overlays());
        }
        assert_eq!(parse_overlays("none"), Ok(OverlaySelection::default()));
    }

    #[test]
    fn rejects_unknown_overlay() {
        assert!(parse_overlays("not-an-overlay").is_err());
    }

    #[test]
    fn keeps_assistant_routes_and_overlays_opt_in() {
        assert!(!default_routes()
            .iter()
            .any(|spec| spec.slug == "settings-plugin-assistant"
                || spec.slug == "settings-plugins-assistant-order"));
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "settings-plugin-assistant,settings-plugins-assistant-order".to_owned(),
            "--overlays".to_owned(),
            "plugin-contribution-confirm,plugin-install-assistant".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(
                options
                    .routes
                    .iter()
                    .map(|spec| spec.slug)
                    .collect::<Vec<_>>(),
                vec![
                    "settings-plugin-assistant",
                    "settings-plugins-assistant-order",
                ]
            );
            assert!(options.overlays.is_empty());
            assert_eq!(
                options.opt_in_overlays,
                vec![
                    OptInOverlay::PluginContributionConfirm,
                    OptInOverlay::PluginInstallAssistant,
                ]
            );
        }
    }

    #[test]
    fn plugin_confirmation_overlays_expect_their_own_dialogs() {
        assert_eq!(
            plugin_confirmation_dialog(SnapshotOverlay::PluginPermission),
            Some("plugin-install")
        );
        assert_eq!(
            plugin_confirmation_dialog(SnapshotOverlay::PluginUninstall),
            Some("plugin-uninstall")
        );
        assert_eq!(
            plugin_confirmation_dialog(SnapshotOverlay::PluginDeleteData),
            Some("plugin-delete-data")
        );
        assert_eq!(
            plugin_confirmation_dialog(SnapshotOverlay::PluginActionPermission),
            Some("plugin-action-confirm")
        );
        assert_eq!(
            plugin_confirmation_dialog(SnapshotOverlay::NewProject),
            None
        );
    }

    #[test]
    fn plugin_action_permission_overlay_seeds_the_semantic_canvas_fixture() {
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "none".to_owned(),
            "--overlays".to_owned(),
            "plugin-action-permission".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(
                options.overlays,
                vec![SnapshotOverlay::PluginActionPermission]
            );
            assert!(needs_semantic_canvas_fixture(&options));
        }
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "none".to_owned(),
            "--overlays".to_owned(),
            "plugin-permission".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert!(!needs_semantic_canvas_fixture(&options));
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
            if spec.fixture == FixtureState::Plain && spec.window_height.is_none() {
                assert_eq!(spec.slug, route_slug(spec.route));
            }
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
        assert_eq!(slugs.len(), count);
        assert_eq!(count, ROUTE_SPECS.len());
    }

    #[test]
    fn builds_stable_locale_mode_route_output_paths() {
        let path = snapshot_output_path(
            Path::new("/tmp/snapshots"),
            LocalePreference::ZhCn,
            ResolvedMode::Dark,
            "settings-text-models",
        );
        assert_eq!(
            path,
            PathBuf::from("/tmp/snapshots/zh-CN/dark/settings-text-models.png")
        );
    }

    #[test]
    fn builds_stable_locale_mode_overlay_output_paths() {
        let path = overlay_output_path(
            Path::new("/tmp/snapshots"),
            LocalePreference::En,
            ResolvedMode::Light,
            SnapshotOverlay::CanvasContextMenu,
        );
        assert_eq!(
            path,
            PathBuf::from("/tmp/snapshots/en/light/overlay-canvas-context-menu.png")
        );
    }

    #[test]
    fn snapshot_canvas_fit_targets_the_isolated_semantic_sample_routes() {
        for fixture in [
            FixtureState::SemanticLibrary,
            FixtureState::SemanticInspector,
            FixtureState::SemanticInspectorGeneration,
            FixtureState::SemanticMediaInspector,
            FixtureState::SemanticGeneration,
        ] {
            assert!(snapshot_fixture_fits_canvas(fixture));
        }
        for fixture in [
            FixtureState::SemanticCanvas,
            FixtureState::SemanticTitleCardInspector,
            FixtureState::CanvasCandidateStrip,
            FixtureState::WorkspaceSplitView,
        ] {
            assert!(!snapshot_fixture_fits_canvas(fixture));
        }
    }

    #[test]
    fn scratch_scroll_delta_brings_controls_into_the_scroll_region() {
        assert_eq!(
            snapshot_scratch_scroll_delta(100.0, 700.0, 640.0, 760.0),
            -60.0
        );
        assert_eq!(
            snapshot_scratch_scroll_delta(100.0, 700.0, 60.0, 640.0),
            40.0
        );
        assert_eq!(
            snapshot_scratch_scroll_delta(100.0, 700.0, 120.0, 640.0),
            0.0
        );
    }

    #[test]
    fn keeps_assemble_film_ready_route_opt_in_with_workspace_fixture() {
        assert!(
            !default_routes()
                .iter()
                .any(|spec| spec.slug == "assemble-film-ready")
        );
        assert!(
            !default_routes()
                .iter()
                .any(|spec| spec.slug == "assemble-film")
        );
        let parsed = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "assemble-film-ready,assemble-film".to_owned(),
            "--overlays".to_owned(),
            "none".to_owned(),
        ]);
        assert!(parsed.is_ok());
        if let Ok(options) = parsed {
            assert_eq!(
                options
                    .routes
                    .iter()
                    .map(|spec| (spec.slug, spec.route, spec.fixture))
                    .collect::<Vec<_>>(),
                vec![
                    (
                        "assemble-film-ready",
                        Route::Workspace,
                        FixtureState::AssembleFilm
                    ),
                    (
                        "assemble-film",
                        Route::Workspace,
                        FixtureState::AssembleFilm
                    ),
                ]
            );
        }
        let all = parse_arguments([
            "--out".to_owned(),
            "/tmp/out".to_owned(),
            "--routes".to_owned(),
            "all".to_owned(),
            "--overlays".to_owned(),
            "none".to_owned(),
        ]);
        assert!(all.is_ok());
        if let Ok(options) = all {
            assert!(
                !options
                    .routes
                    .iter()
                    .any(|spec| spec.slug == "assemble-film-ready")
            );
            assert_eq!(options.routes, default_routes());
        }
    }

    fn snapshot_backend_with_recorded_events() -> (
        SnapshotPlaybackBackend,
        SnapshotPlaybackDurationOverride,
        Arc<Mutex<Vec<PlaybackEvent>>>,
    ) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let recorded = events.clone();
        let sink: PlaybackEventSink = Arc::new(move |event| {
            recorded
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(event);
        });
        let duration_override = SnapshotPlaybackDurationOverride::default();
        let backend = SnapshotPlaybackBackend::new(sink, duration_override.clone());
        (backend, duration_override, events)
    }

    fn ready_metadata_durations(events: &Arc<Mutex<Vec<PlaybackEvent>>>) -> Vec<Option<Duration>> {
        let events = events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events
            .iter()
            .filter_map(|event| match event {
                PlaybackEvent::State(_, snapshot)
                    if snapshot.status == PlaybackStatus::Ready =>
                {
                    Some(
                        snapshot
                            .metadata
                            .as_ref()
                            .and_then(|metadata| metadata.duration),
                    )
                }
                PlaybackEvent::State(_, _)
                | PlaybackEvent::Frame { .. }
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(_)
                | PlaybackEvent::Extracted(..) => None,
            })
            .collect()
    }

    #[test]
    fn snapshot_playback_duration_override_is_scoped_to_one_open_and_keeps_extraction_metadata() {
        let (backend, duration_override, events) = snapshot_backend_with_recorded_events();
        let mut request = OpenRequest::default();
        request.path = PathBuf::from("media/outputs/shot-a.mp4");
        backend.open(SessionId(1), request.clone()).expect("default open");
        backend.close(SessionId(1));
        let scoped = duration_override.apply(Duration::from_millis(7_800));
        backend.open(SessionId(2), request.clone()).expect("scoped open");
        backend.close(SessionId(2));
        drop(scoped);
        backend
            .open(SessionId(3), request.clone())
            .expect("next open");
        backend.close(SessionId(3));
        let expired = duration_override.apply(Duration::from_millis(7_800));
        drop(expired);
        backend
            .open(SessionId(4), request.clone())
            .expect("cleared open");
        backend.close(SessionId(4));
        assert_eq!(
            ready_metadata_durations(&events),
            vec![
                Some(Duration::from_secs(12)),
                Some(Duration::from_millis(7_800)),
                Some(Duration::from_secs(12)),
                Some(Duration::from_secs(12)),
            ]
        );
        let extraction_scope = duration_override.apply(Duration::from_millis(7_800));
        backend
            .extract(
                ExtractionId(1),
                request.path.clone(),
                ExtractionRequest::Metadata,
            )
            .expect("extraction");
        drop(extraction_scope);
        let extraction = events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .find_map(|event| match event {
                PlaybackEvent::Extracted(_, Ok(ExtractionResult::Metadata(metadata))) => {
                    Some(metadata.duration)
                }
                PlaybackEvent::State(_, _)
                | PlaybackEvent::Frame { .. }
                | PlaybackEvent::Seeked { .. }
                | PlaybackEvent::SeekFailed { .. }
                | PlaybackEvent::CommandFailed(..)
                | PlaybackEvent::Closed(_)
                | PlaybackEvent::Extracted(..) => None,
            });
        assert_eq!(extraction, Some(Some(Duration::from_secs(12))));
    }

    #[test]
    fn assemble_film_ready_guard_requires_ready_zero_position_and_matching_duration() {
        let expected = Duration::from_millis(7_800);
        let mut metadata = PlaybackMetadata::default();
        metadata.duration = Some(expected);
        let mut playback = PlaybackSnapshot::default();
        playback.status = PlaybackStatus::Ready;
        playback.metadata = Some(Arc::new(metadata));
        assert!(assemble_film_preview_is_ready(expected, &playback));
        playback.position = Duration::from_millis(1);
        assert!(!assemble_film_preview_is_ready(expected, &playback));
        playback.position = Duration::ZERO;
        playback.status = PlaybackStatus::Paused;
        assert!(!assemble_film_preview_is_ready(expected, &playback));
        playback.status = PlaybackStatus::Ready;
        assert!(!assemble_film_preview_is_ready(
            Duration::from_secs(12),
            &playback
        ));
        playback.metadata = None;
        assert!(!assemble_film_preview_is_ready(expected, &playback));
    }
}
