use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use futures::future::BoxFuture;
use media::probe::{
    FfmpegRenderer, MediaProbeError, TitleCardFit, TitleCardFontSize, TitleCardLayout,
    TitleCardLook, TitleCardMotion, TitleCardSpec, TitleCardTextStyle,
};
use providers::{
    CreativeField, GeneratedMedia, InputRoleSpec, MediaCancel, MediaInput, MediaInputSource,
    MediaPoll, MediaProviderPlugin, MediaRequest, MediaSource, MediaSubmission, MediaTimeouts,
    MediaType, ModelParameterSchema, ParameterSpec, ParameterValueType, PluginContext,
    PriceRequest, ProviderBalance, ProviderDescriptor, ProviderError, ProviderModel,
    ProviderModelType, ProviderPrice, ProviderTaskData, ReferenceRole, VideoRequest,
};
use serde_json::{Map, Value};
use types::CancellationToken;
use uuid::Uuid;
use workspace::{
    EntryType, PrivateTemporaryRoot, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot,
    WriteMode,
};

use crate::adapters::media_provider_plugin::decode_base64;
use crate::semantic_run::{PreparedSemanticGeneration, SemanticProviderRequest};
use crate::{AppError, AppHandle, app_error};

pub(crate) const LOCAL_COMPOSITOR_PROVIDER_ID: &str = "openflow-local";
pub(crate) const TITLE_CARD_MODEL_ID: &str = "title-card";
pub(crate) const LOCAL_COMPOSITOR_ADAPTER_IDENTITY: &str = "openflow-local-1";

const TITLE_CARD_DURATION_DEFAULT: f64 = 5.0;
const TITLE_CARD_DURATION_MIN: f64 = 0.5;
const TITLE_CARD_DURATION_MAX: f64 = 60.0;
const TITLE_CARD_FADE_DEFAULT: f64 = 0.5;
const TITLE_CARD_FADE_MAX: f64 = 3.0;
const TITLE_CARD_FPS_DEFAULT: u32 = 24;
const TITLE_CARD_RATIO_DEFAULT: &str = "16:9";
const TITLE_CARD_RESOLUTION_DEFAULT: &str = "1080p";
const TITLE_CARD_PREVIEW_DIRECTORY: &str = "title-card-preview";
const TITLE_CARD_PREVIEW_LIMIT: usize = 50;
const MAX_TITLE_CARD_PARAMETER_CHARS: usize = 128;

const LINUX_FONT_CANDIDATES: [&str; 10] = [
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
    "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
    "/usr/share/fonts/TTF/WenQuanYiZenHei.ttf",
];

const MACOS_FONT_CANDIDATES: [&str; 3] = [
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/STHeiti Medium.ttc",
];

const WINDOWS_FONT_CANDIDATES: [&str; 2] = ["msyh.ttc", "simhei.ttf"];

#[derive(Clone, Debug, PartialEq)]
enum TitleCardError {
    CapabilityUnavailable,
    FontUnavailable,
    DrawtextUnavailable,
    InvalidInput(String),
    RenderFailed(String),
}

impl TitleCardError {
    fn into_app(self) -> AppError {
        match self {
            Self::CapabilityUnavailable => app_error("media.capability_unavailable"),
            Self::FontUnavailable => app_error("media.font_unavailable"),
            Self::DrawtextUnavailable => app_error("media.drawtext_unavailable"),
            Self::InvalidInput(_) | Self::RenderFailed(_) => app_error("media.render_failed"),
        }
    }

    fn into_provider(self) -> ProviderError {
        match self {
            Self::CapabilityUnavailable => {
                ProviderError::invalid_config("FFmpeg is required for local title cards")
                    .with_detail_key("media.capability_unavailable")
            }
            Self::FontUnavailable => ProviderError::invalid_config(
                "no title card font is available; set one in Settings -> FFmpeg",
            )
            .with_detail_key("media.font_unavailable"),
            Self::DrawtextUnavailable => {
                ProviderError::invalid_config("FFmpeg is missing the drawtext filter")
                    .with_detail_key("media.drawtext_unavailable")
            }
            Self::InvalidInput(message) | Self::RenderFailed(message) => {
                ProviderError::invalid_config(message).with_detail_key("media.render_failed")
            }
        }
    }
}

impl From<MediaProbeError> for TitleCardError {
    fn from(error: MediaProbeError) -> Self {
        match error {
            MediaProbeError::Cancelled => Self::RenderFailed("render cancelled".to_owned()),
            MediaProbeError::ToolUnavailable(_) => Self::CapabilityUnavailable,
            MediaProbeError::InvalidSpec(message) => Self::InvalidInput(message),
            MediaProbeError::IoFailure(_)
            | MediaProbeError::CommandFailed { .. }
            | MediaProbeError::TimedOut => {
                Self::RenderFailed("title card render failed".to_owned())
            }
            _ => Self::RenderFailed("title card render failed".to_owned()),
        }
    }
}

fn title_card_descriptor() -> ProviderDescriptor {
    let mut descriptor =
        ProviderDescriptor::new(LOCAL_COMPOSITOR_PROVIDER_ID, "Openflow Local", "1");
    descriptor.models = vec![ProviderModel::new(
        TITLE_CARD_MODEL_ID,
        "Title card",
        ProviderModelType::Video,
    )];
    descriptor.supports_price = true;
    descriptor.supports_balance = false;
    descriptor.requires_secret = false;
    descriptor.timeouts = MediaTimeouts::new(
        Duration::from_secs(120),
        Duration::from_secs(600),
        Duration::from_secs(120),
    )
    .with_generate(Duration::from_secs(600));
    descriptor
}

fn string_enumeration(values: &[&str]) -> ParameterValueType {
    ParameterValueType::Enumeration {
        values: values
            .iter()
            .map(|value| Value::String((*value).to_owned()))
            .collect(),
    }
}

fn number_enumeration(values: &[u64]) -> ParameterValueType {
    ParameterValueType::Enumeration {
        values: values.iter().map(|value| Value::from(*value)).collect(),
    }
}

fn title_card_schema() -> ModelParameterSchema {
    let mut schema = ModelParameterSchema::new(
        LOCAL_COMPOSITOR_PROVIDER_ID,
        TITLE_CARD_MODEL_ID,
        "title-card",
        MediaType::Video,
    );
    schema.requires_prompt = false;
    schema.supports_negative_prompt = false;
    schema.allow_unknown_parameters = false;
    schema = schema
        .with_parameter(
            ParameterSpec::new(
                "duration",
                ParameterValueType::Number {
                    minimum: Some(TITLE_CARD_DURATION_MIN),
                    maximum: Some(TITLE_CARD_DURATION_MAX),
                },
            )
            .with_default(Value::from(5)),
        )
        .with_parameter(
            ParameterSpec::new(
                "ratio",
                string_enumeration(&["16:9", "9:16", "1:1", "4:3", "21:9"]),
            )
            .with_default(Value::String(TITLE_CARD_RATIO_DEFAULT.to_owned())),
        )
        .with_parameter(
            ParameterSpec::new("resolution", string_enumeration(&["720p", "1080p", "4k"]))
                .with_default(Value::String(TITLE_CARD_RESOLUTION_DEFAULT.to_owned()))
                .with_creative(CreativeField::Resolution),
        )
        .with_parameter(
            ParameterSpec::new("fps", number_enumeration(&[24, 25, 30]))
                .with_default(Value::from(u64::from(TITLE_CARD_FPS_DEFAULT)))
                .with_creative(CreativeField::FramesPerSecond),
        )
        .with_parameter(
            ParameterSpec::new(
                "layout",
                string_enumeration(&["center", "lower-third", "top-left", "bottom-left", "none"]),
            )
            .with_default(Value::String("center".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "font_size",
                string_enumeration(&["small", "medium", "large", "xlarge"]),
            )
            .with_default(Value::String("large".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "text_color",
                ParameterValueType::Text {
                    maximum_characters: Some(7),
                },
            )
            .with_default(Value::String("#FFFFFF".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "text_style",
                string_enumeration(&["plain", "shadow", "box"]),
            )
            .with_default(Value::String("shadow".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "background_color",
                ParameterValueType::Text {
                    maximum_characters: Some(7),
                },
            )
            .with_default(Value::String("#000000".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new("fit", string_enumeration(&["cover", "contain"]))
                .with_default(Value::String("cover".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "motion",
                string_enumeration(&["static", "push-in", "pull-out", "pan-left", "pan-right"]),
            )
            .with_default(Value::String("static".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "look",
                string_enumeration(&["none", "dim", "mono", "sepia", "blur"]),
            )
            .with_default(Value::String("none".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "fade_in",
                ParameterValueType::Number {
                    minimum: Some(0.0),
                    maximum: Some(TITLE_CARD_FADE_MAX),
                },
            )
            .with_default(Value::from(TITLE_CARD_FADE_DEFAULT)),
        )
        .with_parameter(
            ParameterSpec::new(
                "fade_out",
                ParameterValueType::Number {
                    minimum: Some(0.0),
                    maximum: Some(TITLE_CARD_FADE_MAX),
                },
            )
            .with_default(Value::from(TITLE_CARD_FADE_DEFAULT)),
        )
        .with_parameter(
            ParameterSpec::new("text_fade", ParameterValueType::Boolean)
                .with_default(Value::Bool(true)),
        )
        .with_parameter(ParameterSpec::new(
            "font",
            ParameterValueType::Text {
                maximum_characters: Some(MAX_TITLE_CARD_PARAMETER_CHARS),
            },
        ))
        .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame));
    schema
}

fn title_card_font_setting(settings: &Map<String, Value>) -> Option<String> {
    let root = settings
        .get("settings")
        .and_then(Value::as_object)
        .unwrap_or(settings);
    root.get("ffmpeg")
        .and_then(Value::as_object)
        .and_then(|ffmpeg| ffmpeg.get("title_card_font"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FontPlatform {
    MacOs,
    Windows,
    Linux,
}

fn current_font_platform() -> FontPlatform {
    if cfg!(target_os = "macos") {
        FontPlatform::MacOs
    } else if cfg!(target_os = "windows") {
        FontPlatform::Windows
    } else {
        FontPlatform::Linux
    }
}

fn fc_match_font_family(family: &str) -> Option<PathBuf> {
    let output = match Command::new("fc-match")
        .args(["-f", "%{lang}\n%{file}", family])
        .output()
    {
        Ok(output) => output,
        Err(_) => {
            logging::debug!(state = "degraded", "app.title_card_font_lookup_failed");
            return None;
        }
    };
    if !output.status.success() {
        logging::debug!(state = "degraded", "app.title_card_font_lookup_failed");
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let languages = lines.next().unwrap_or_default();
    let file = lines.next().unwrap_or_default().trim();
    if file.is_empty() {
        return None;
    }
    if family == "Noto Sans CJK SC"
        && !languages
            .split('|')
            .any(|language| matches!(language, "zh-cn" | "zh-tw" | "zh-hk" | "zh-sg" | "zh-mo"))
    {
        return None;
    }
    Some(PathBuf::from(file))
}

fn macos_font_paths() -> Vec<PathBuf> {
    MACOS_FONT_CANDIDATES.iter().map(PathBuf::from).collect()
}

fn windows_font_paths(windows_directory: Option<&Path>) -> Vec<PathBuf> {
    let base = windows_directory
        .map(|directory| directory.to_path_buf())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    WINDOWS_FONT_CANDIDATES
        .iter()
        .map(|file| base.join("Fonts").join(file))
        .collect()
}

fn linux_font_paths() -> Vec<PathBuf> {
    LINUX_FONT_CANDIDATES.iter().map(PathBuf::from).collect()
}

fn resolve_font_candidate(
    value: &str,
    exists: &impl Fn(&Path) -> bool,
    lookup_family: &impl Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let path = PathBuf::from(value);
    let looks_like_path = value.contains('/')
        || value.contains('\\')
        || value.starts_with('.')
        || value.contains(':')
        || path.extension().is_some();
    if looks_like_path {
        return exists(&path).then_some(path);
    }
    let resolved = lookup_family(value)?;
    exists(&resolved).then_some(resolved)
}

fn resolve_font_with(
    settings_font: Option<&str>,
    family: Option<&str>,
    platform: FontPlatform,
    windows_directory: Option<&Path>,
    exists: &impl Fn(&Path) -> bool,
    lookup_family: &impl Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(value) = settings_font
        .map(str::trim)
        .filter(|value| !value.is_empty())
        && let Some(path) = resolve_font_candidate(value, exists, lookup_family)
    {
        return Some(path);
    }
    if let Some(value) = family.map(str::trim).filter(|value| !value.is_empty())
        && let Some(path) = resolve_font_candidate(value, exists, lookup_family)
    {
        return Some(path);
    }
    match platform {
        FontPlatform::MacOs => macos_font_paths().into_iter().find(|path| exists(path)),
        FontPlatform::Windows => windows_font_paths(windows_directory)
            .into_iter()
            .find(|path| exists(path)),
        FontPlatform::Linux => {
            if let Some(path) = lookup_family("Noto Sans CJK SC")
                && exists(&path)
            {
                return Some(path);
            }
            linux_font_paths().into_iter().find(|path| exists(path))
        }
    }
}

fn resolve_font_cached(
    cache: &Mutex<HashMap<(Option<String>, Option<String>), PathBuf>>,
    settings_font: Option<&str>,
    family: Option<&str>,
    platform: FontPlatform,
    windows_directory: Option<&Path>,
    exists: &impl Fn(&Path) -> bool,
    lookup_family: &impl Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let key = (settings_font.map(str::to_owned), family.map(str::to_owned));
    let cached = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .cloned();
    if let Some(path) = cached {
        if exists(&path) {
            return Some(path);
        }
        cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&key);
    }
    let resolved = resolve_font_with(
        settings_font,
        family,
        platform,
        windows_directory,
        exists,
        lookup_family,
    )?;
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(key, resolved.clone());
    Some(resolved)
}

fn resolve_title_card_font(settings_font: Option<&str>, family: Option<&str>) -> Option<PathBuf> {
    static FONT_CACHE: OnceLock<Mutex<HashMap<(Option<String>, Option<String>), PathBuf>>> =
        OnceLock::new();
    let windows_directory = std::env::var_os("WINDIR").map(PathBuf::from);
    resolve_font_cached(
        FONT_CACHE.get_or_init(|| Mutex::new(HashMap::new())),
        settings_font,
        family,
        current_font_platform(),
        windows_directory.as_deref(),
        &|path| path.is_file(),
        &fc_match_font_family,
    )
}

fn ensure_drawtext_support(ffmpeg: &Path) -> Result<(), TitleCardError> {
    static DRAWTEXT_CACHE: OnceLock<Mutex<HashMap<PathBuf, bool>>> = OnceLock::new();
    let cache = DRAWTEXT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(supported) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(ffmpeg)
        .copied()
    {
        return if supported {
            Ok(())
        } else {
            Err(TitleCardError::DrawtextUnavailable)
        };
    }
    let renderer = FfmpegRenderer::new(ffmpeg.to_path_buf(), PathBuf::new());
    let supported = match renderer.supports_drawtext() {
        Ok(supported) => supported,
        Err(_) => {
            logging::debug!(state = "degraded", "app.title_card_drawtext_probe_failed");
            return Err(TitleCardError::CapabilityUnavailable);
        }
    };
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(ffmpeg.to_path_buf(), supported);
    if supported {
        Ok(())
    } else {
        Err(TitleCardError::DrawtextUnavailable)
    }
}

fn other_string(other: &Map<String, Value>, key: &str) -> Option<String> {
    match other.get(key)? {
        Value::String(text) => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn other_number(other: &Map<String, Value>, key: &str) -> Option<f64> {
    match other.get(key)? {
        Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        Value::String(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite()),
        Value::Bool(_) | Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn other_bool(other: &Map<String, Value>, key: &str) -> Option<bool> {
    match other.get(key)? {
        Value::Bool(value) => Some(*value),
        Value::String(text) => match text.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        Value::Number(_) | Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn clamp_number(value: Option<f64>, default: f64, minimum: f64, maximum: f64) -> f64 {
    match value {
        Some(value) if value.is_finite() => value.clamp(minimum, maximum),
        Some(_) | None => default,
    }
}

fn normalize_ratio(value: &str) -> &'static str {
    match value.trim() {
        "16:9" => "16:9",
        "9:16" => "9:16",
        "1:1" => "1:1",
        "4:3" => "4:3",
        "21:9" => "21:9",
        _ => TITLE_CARD_RATIO_DEFAULT,
    }
}

fn normalize_resolution(value: &str) -> &'static str {
    let lowered = value.trim().to_ascii_lowercase();
    match lowered.as_str() {
        "720p" => "720p",
        "1080p" => "1080p",
        "4k" => "4k",
        _ => TITLE_CARD_RESOLUTION_DEFAULT,
    }
}

fn normalize_fps(value: Option<f64>) -> u32 {
    let Some(value) = value.filter(|value| value.is_finite()) else {
        return TITLE_CARD_FPS_DEFAULT;
    };
    let rounded = value.round();
    if (rounded - value).abs() > f64::EPSILON {
        return TITLE_CARD_FPS_DEFAULT;
    }
    match rounded as i64 {
        24 => 24,
        25 => 25,
        30 => 30,
        _ => TITLE_CARD_FPS_DEFAULT,
    }
}

fn even_dimension(value: f64) -> u32 {
    let rounded = value.round().max(2.0) as u32;
    (rounded + 1) & !1
}

fn title_card_dimensions(ratio: &str, resolution: &str) -> (u32, u32) {
    let base = match resolution {
        "720p" => 720.0,
        "1080p" => 1080.0,
        "4k" => 2160.0,
        _ => 1080.0,
    };
    let (ratio_width, ratio_height) = match ratio {
        "16:9" => (16.0, 9.0),
        "9:16" => (9.0, 16.0),
        "1:1" => (1.0, 1.0),
        "4:3" => (4.0, 3.0),
        "21:9" => (21.0, 9.0),
        _ => (16.0, 9.0),
    };
    if ratio_width >= ratio_height {
        (
            even_dimension(base * ratio_width / ratio_height),
            even_dimension(base),
        )
    } else {
        (
            even_dimension(base),
            even_dimension(base * ratio_height / ratio_width),
        )
    }
}

fn title_card_spec_from_request(
    video: &VideoRequest,
    background_image: Option<PathBuf>,
    settings_font: Option<&str>,
    ffmpeg: &Path,
) -> Result<TitleCardSpec, TitleCardError> {
    let other = &video.selection.other;
    let duration = clamp_number(
        video.duration.or_else(|| other_number(other, "duration")),
        TITLE_CARD_DURATION_DEFAULT,
        TITLE_CARD_DURATION_MIN,
        TITLE_CARD_DURATION_MAX,
    );
    let ratio_value = video
        .ratio
        .clone()
        .or_else(|| other_string(other, "ratio"))
        .or_else(|| other_string(other, "aspect-ratio"))
        .unwrap_or_else(|| TITLE_CARD_RATIO_DEFAULT.to_owned());
    let ratio = normalize_ratio(&ratio_value);
    let resolution_value = video
        .resolution
        .clone()
        .or_else(|| other_string(other, "resolution"))
        .unwrap_or_else(|| TITLE_CARD_RESOLUTION_DEFAULT.to_owned());
    let resolution = normalize_resolution(&resolution_value);
    let fps = normalize_fps(video.frame_rate.or_else(|| other_number(other, "fps")));
    let (width, height) = title_card_dimensions(ratio, resolution);
    let layout = other_string(other, "layout")
        .and_then(|value| TitleCardLayout::parse(&value))
        .unwrap_or_default();
    let font_size = other_string(other, "font_size")
        .and_then(|value| TitleCardFontSize::parse(&value))
        .unwrap_or_default();
    let text_style = other_string(other, "text_style")
        .and_then(|value| TitleCardTextStyle::parse(&value))
        .unwrap_or_default();
    let fit = other_string(other, "fit")
        .and_then(|value| TitleCardFit::parse(&value))
        .unwrap_or_default();
    let motion = other_string(other, "motion")
        .and_then(|value| TitleCardMotion::parse(&value))
        .unwrap_or_default();
    let look = other_string(other, "look")
        .and_then(|value| TitleCardLook::parse(&value))
        .unwrap_or_default();
    let text_color = other_string(other, "text_color").unwrap_or_else(|| "#FFFFFF".to_owned());
    let background_color =
        other_string(other, "background_color").unwrap_or_else(|| "#000000".to_owned());
    let fade_in = clamp_number(
        other_number(other, "fade_in"),
        TITLE_CARD_FADE_DEFAULT,
        0.0,
        TITLE_CARD_FADE_MAX,
    );
    let fade_out = clamp_number(
        other_number(other, "fade_out"),
        TITLE_CARD_FADE_DEFAULT,
        0.0,
        TITLE_CARD_FADE_MAX,
    );
    let text_fade = other_bool(other, "text_fade").unwrap_or(true);
    let font_family = other_string(other, "font").filter(|value| !value.is_empty());
    let draw_text = !video.prompt.trim().is_empty() && layout != TitleCardLayout::None;
    let font_file = if draw_text {
        let font = resolve_title_card_font(settings_font, font_family.as_deref())
            .ok_or(TitleCardError::FontUnavailable)?;
        ensure_drawtext_support(ffmpeg)?;
        font
    } else {
        PathBuf::new()
    };
    Ok(TitleCardSpec {
        text: video.prompt.clone(),
        text_file: None,
        duration_seconds: duration,
        width,
        height,
        fps,
        background_image,
        background_color,
        layout,
        font_size,
        text_color,
        text_style,
        fit,
        motion,
        look,
        fade_in_seconds: fade_in,
        fade_out_seconds: fade_out,
        text_fade,
        font_file,
    })
}

fn image_extension(mime_type: &str) -> &'static str {
    let base = mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        _ => "img",
    }
}

enum BackgroundImageInput {
    File { path: PathBuf },
    Bytes { bytes: Vec<u8>, mime_type: String },
}

struct PreparedBackgroundImage {
    input: BackgroundImageInput,
    fingerprint: String,
}

fn bytes_fingerprint(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn file_fingerprint(path: &Path) -> Result<String, TitleCardError> {
    let metadata =
        std::fs::metadata(path).map_err(|error| TitleCardError::InvalidInput(error.to_string()))?;
    if !metadata.is_file() {
        return Err(TitleCardError::InvalidInput(
            "title card background image must be a file".to_owned(),
        ));
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openflow-title-card-image-file-v2");
    let path_text = path.to_string_lossy();
    hasher.update(&(path_text.len() as u64).to_le_bytes());
    hasher.update(path_text.as_bytes());
    hasher.update(&metadata.len().to_le_bytes());
    match metadata.modified() {
        Ok(modified) => match modified.duration_since(UNIX_EPOCH) {
            Ok(duration) => {
                hasher.update(&[1]);
                hasher.update(&duration.as_nanos().to_le_bytes());
            }
            Err(_) => {
                hasher.update(&[0]);
            }
        },
        Err(_) => {
            hasher.update(&[0]);
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn prepare_background_bytes(
    bytes: Vec<u8>,
    mime_type: &str,
) -> Result<PreparedBackgroundImage, TitleCardError> {
    if bytes.is_empty() {
        return Err(TitleCardError::InvalidInput(
            "title card background image is empty".to_owned(),
        ));
    }
    let fingerprint = bytes_fingerprint(&bytes);
    Ok(PreparedBackgroundImage {
        fingerprint,
        input: BackgroundImageInput::Bytes {
            bytes,
            mime_type: mime_type.to_owned(),
        },
    })
}

fn decode_background_image(
    input: Option<&MediaInput>,
) -> Result<Option<PreparedBackgroundImage>, TitleCardError> {
    let Some(input) = input else {
        return Ok(None);
    };
    if input.kind() != Some(MediaType::Image) {
        return Err(TitleCardError::InvalidInput(
            "title card background must be an image".to_owned(),
        ));
    }
    match &input.source {
        MediaInputSource::Bytes(bytes) => Ok(Some(prepare_background_bytes(
            bytes.clone(),
            &input.mime_type,
        )?)),
        MediaInputSource::Base64(encoded) => {
            let trimmed = encoded.trim();
            let payload = trimmed
                .strip_prefix("data:")
                .and_then(|value| value.split_once(',').map(|(_, data)| data))
                .unwrap_or(trimmed);
            let bytes = decode_base64(payload).ok_or_else(|| {
                TitleCardError::InvalidInput(
                    "title card background image is not valid base64".to_owned(),
                )
            })?;
            Ok(Some(prepare_background_bytes(bytes, &input.mime_type)?))
        }
        MediaInputSource::Url(url) => {
            if url.scheme() != "file" {
                return Err(TitleCardError::InvalidInput(
                    "title card background image must be a local file".to_owned(),
                ));
            }
            let path = url.to_file_path().map_err(|_| {
                TitleCardError::InvalidInput("title card background file url is invalid".to_owned())
            })?;
            let fingerprint = file_fingerprint(&path)?;
            Ok(Some(PreparedBackgroundImage {
                input: BackgroundImageInput::File { path },
                fingerprint,
            }))
        }
        _ => Err(TitleCardError::InvalidInput(
            "title card background image source is unsupported".to_owned(),
        )),
    }
}

async fn stage_background_image(
    workspace: &Workspace,
    directory: &Path,
    input: &BackgroundImageInput,
) -> Result<(PathBuf, Option<WorkspacePath>), TitleCardError> {
    match input {
        BackgroundImageInput::File { path } => Ok((path.clone(), None)),
        BackgroundImageInput::Bytes { bytes, mime_type } => {
            let name = format!(
                ".title-card-image-{}.{}",
                Uuid::new_v4().simple(),
                image_extension(mime_type)
            );
            let relative = WorkspacePath::parse(&name).map_err(|_| {
                TitleCardError::RenderFailed(
                    "title card background image path is invalid".to_owned(),
                )
            })?;
            workspace
                .write(&relative, bytes, WriteMode::CreateNew)
                .await
                .map_err(|_| {
                    TitleCardError::RenderFailed(
                        "title card background image could not be staged".to_owned(),
                    )
                })?;
            Ok((directory.join(&name), Some(relative)))
        }
    }
}

async fn stage_text_file(
    workspace: &Workspace,
    directory: &Path,
    text: &str,
) -> Result<(PathBuf, WorkspacePath), TitleCardError> {
    let name = format!(".title-card-text-{}.txt", Uuid::new_v4().simple());
    let relative = WorkspacePath::parse(&name)
        .map_err(|_| TitleCardError::RenderFailed("title card text path is invalid".to_owned()))?;
    workspace
        .write(&relative, text.as_bytes(), WriteMode::CreateNew)
        .await
        .map_err(|_| {
            TitleCardError::RenderFailed("title card text could not be staged".to_owned())
        })?;
    Ok((directory.join(&name), relative))
}

fn preview_image_fingerprint(
    background: Option<&PreparedBackgroundImage>,
    source_digest: Option<&str>,
    source_path: Option<&Path>,
) -> Option<String> {
    let background = background?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openflow-title-card-preview-image-v2");
    hash_text(&mut hasher, &background.fingerprint);
    match &background.input {
        BackgroundImageInput::File { path } => {
            hasher.update(&[1]);
            hash_text(&mut hasher, &path.to_string_lossy());
        }
        BackgroundImageInput::Bytes { .. } => {
            hasher.update(&[0]);
        }
    }
    if let Some(digest) = source_digest {
        hasher.update(&[1]);
        hash_text(&mut hasher, digest);
    } else {
        hasher.update(&[0]);
    }
    match source_path {
        Some(path) => {
            hasher.update(&[1]);
            hash_text(&mut hasher, &path.to_string_lossy());
            match std::fs::metadata(path) {
                Ok(metadata) => {
                    hasher.update(&[1]);
                    hasher.update(&metadata.len().to_le_bytes());
                    match metadata
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    {
                        Some(duration) => {
                            hasher.update(&[1]);
                            hasher.update(&duration.as_nanos().to_le_bytes());
                        }
                        None => {
                            hasher.update(&[0]);
                        }
                    }
                }
                Err(_) => {
                    hasher.update(&[0]);
                }
            }
        }
        None => {
            hasher.update(&[0]);
        }
    }
    Some(hasher.finalize().to_hex().to_string())
}

fn clamped_preview_time(at_seconds: f64, spec: &TitleCardSpec) -> f64 {
    if !at_seconds.is_finite() {
        return 0.0;
    }
    let duration = spec
        .duration_seconds
        .clamp(TITLE_CARD_DURATION_MIN, TITLE_CARD_DURATION_MAX);
    let fps = match spec.fps {
        24 | 25 | 30 => spec.fps,
        _ => TITLE_CARD_FPS_DEFAULT,
    };
    let last = (duration - 1.0 / f64::from(fps)).max(0.0);
    at_seconds.clamp(0.0, last)
}

fn hash_text(hasher: &mut blake3::Hasher, value: &str) {
    hasher.update(&(value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn title_card_preview_cache_key(
    spec: &TitleCardSpec,
    image_fingerprint: Option<&str>,
    at_seconds: f64,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openflow-title-card-preview-v1");
    hash_text(&mut hasher, &spec.text);
    hasher.update(&spec.duration_seconds.to_bits().to_le_bytes());
    hasher.update(&spec.width.to_le_bytes());
    hasher.update(&spec.height.to_le_bytes());
    hasher.update(&spec.fps.to_le_bytes());
    hash_text(&mut hasher, &spec.background_color);
    hash_text(&mut hasher, spec.layout.as_str());
    hash_text(&mut hasher, spec.font_size.as_str());
    hash_text(&mut hasher, &spec.text_color);
    hash_text(&mut hasher, spec.text_style.as_str());
    hash_text(&mut hasher, spec.fit.as_str());
    hash_text(&mut hasher, spec.motion.as_str());
    hash_text(&mut hasher, spec.look.as_str());
    hasher.update(&spec.fade_in_seconds.to_bits().to_le_bytes());
    hasher.update(&spec.fade_out_seconds.to_bits().to_le_bytes());
    hasher.update(&[spec.text_fade as u8]);
    hash_text(&mut hasher, &spec.font_file.to_string_lossy());
    match image_fingerprint {
        Some(fingerprint) => {
            hasher.update(&[1]);
            hash_text(&mut hasher, fingerprint);
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.update(&at_seconds.to_bits().to_le_bytes());
    hasher.finalize().to_hex().to_string()
}

async fn preview_cache_file(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<bool, WorkspaceError> {
    match workspace.stat(path).await {
        Ok(Some(info)) => Ok(info.entry_type() == EntryType::File),
        Ok(None) | Err(WorkspaceError::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}

async fn discard_preview_file(workspace: &Workspace, relative: &WorkspacePath) {
    match workspace.prepare_deletion(relative, false).await {
        Ok(target) => match workspace.remove(target.confirmed_by_user()).await {
            Ok(()) | Err(WorkspaceError::NotFound) => {}
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    "error.code" = %error.code(),
                    "app.title_card_preview_cleanup_failed"
                );
            }
        },
        Err(WorkspaceError::NotFound) => {}
        Err(error) => {
            logging::debug!(
                state = "degraded",
                "error.code" = %error.code(),
                "app.title_card_preview_cleanup_failed"
            );
        }
    }
}

async fn evict_title_card_previews(workspace: &Workspace) {
    let Ok(root) = WorkspacePath::parse("") else {
        return;
    };
    let entries = match workspace.list(&root).await {
        Ok(entries) => entries,
        Err(error) => {
            logging::debug!(
                state = "degraded",
                "error.code" = %error.code(),
                "app.title_card_preview_eviction_failed"
            );
            return;
        }
    };
    let mut previews = Vec::new();
    for entry in entries {
        if entry.entry_type() != EntryType::File {
            continue;
        }
        let name = entry.path().as_str().rsplit('/').next().unwrap_or_default();
        if !name.ends_with(".png") || name.starts_with('.') {
            continue;
        }
        let modified = match workspace.stat(entry.path()).await {
            Ok(Some(info)) if info.entry_type() == EntryType::File => info
                .modified()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0),
            Ok(_) => continue,
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    "error.code" = %error.code(),
                    "app.title_card_preview_eviction_failed"
                );
                continue;
            }
        };
        previews.push((entry.path().clone(), modified));
    }
    if previews.len() <= TITLE_CARD_PREVIEW_LIMIT {
        return;
    }
    previews.sort_by_key(|(_, modified)| *modified);
    let remove_count = previews.len().saturating_sub(TITLE_CARD_PREVIEW_LIMIT);
    for (path, _) in previews.into_iter().take(remove_count) {
        match workspace.prepare_deletion(&path, false).await {
            Ok(target) => match workspace.remove(target.confirmed_by_user()).await {
                Ok(()) | Err(WorkspaceError::NotFound) => {}
                Err(error) => {
                    logging::debug!(
                        state = "degraded",
                        "error.code" = %error.code(),
                        "app.title_card_preview_eviction_failed"
                    );
                }
            },
            Err(WorkspaceError::NotFound) => {}
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    "error.code" = %error.code(),
                    "app.title_card_preview_eviction_failed"
                );
            }
        }
    }
}

fn media_probe_error(error: MediaProbeError) -> AppError {
    match error {
        MediaProbeError::Cancelled => app_error("app.cancelled"),
        MediaProbeError::ToolUnavailable(_) => app_error("media.capability_unavailable"),
        MediaProbeError::IoFailure(_)
        | MediaProbeError::CommandFailed { .. }
        | MediaProbeError::InvalidSpec(_)
        | MediaProbeError::TimedOut => app_error("media.render_failed"),
        _ => app_error("media.render_failed"),
    }
}

pub(crate) struct LocalCompositorProvider {
    ffmpeg: Option<PathBuf>,
    font_setting: Option<String>,
    data_directory: PathBuf,
}

impl LocalCompositorProvider {
    pub(crate) fn new(settings: &Map<String, Value>, data_directory: PathBuf) -> Self {
        Self {
            ffmpeg: crate::media_generation::resolve_ffmpeg(Some(settings)),
            font_setting: title_card_font_setting(settings),
            data_directory,
        }
    }
}

async fn render_title_card_submission(
    mut spec: TitleCardSpec,
    background: Option<PreparedBackgroundImage>,
    temporary_path: PathBuf,
    ffmpeg: PathBuf,
    cancel: CancellationToken,
) -> Result<MediaSubmission, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let temporary_root = WorkspaceRoot::open(&temporary_path).await.map_err(|_| {
        TitleCardError::RenderFailed("title card temporary directory is unavailable".to_owned())
            .into_provider()
    })?;
    let workspace = Workspace::new(temporary_root);
    if let Some(background) = background.as_ref() {
        let (path, _cleanup) =
            stage_background_image(&workspace, &temporary_path, &background.input)
                .await
                .map_err(TitleCardError::into_provider)?;
        spec.background_image = Some(path);
    }
    let draw_text = !spec.text.trim().is_empty() && spec.layout != TitleCardLayout::None;
    if draw_text {
        let (path, _cleanup) = stage_text_file(&workspace, &temporary_path, &spec.text)
            .await
            .map_err(TitleCardError::into_provider)?;
        spec.text_file = Some(path);
    }
    let output_path = temporary_path.join("title-card.mp4");
    let render_output = output_path.clone();
    let rendered = tokio::task::spawn_blocking(move || {
        let renderer = FfmpegRenderer::new(ffmpeg, PathBuf::new());
        renderer.render_title_card(&spec, &render_output, &cancel)?;
        std::fs::read(&render_output).map_err(|error| MediaProbeError::IoFailure(error.to_string()))
    })
    .await;
    let bytes = match rendered {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(MediaProbeError::Cancelled)) => return Err(ProviderError::Cancelled),
        Ok(Err(error)) => return Err(TitleCardError::from(error).into_provider()),
        Err(_) => return Err(ProviderError::bad_response("title card render task failed")),
    };
    if bytes.is_empty() {
        return Err(ProviderError::bad_response(
            "title card render produced an empty file",
        ));
    }
    Ok(MediaSubmission::Complete(vec![GeneratedMedia::new(
        0,
        MediaType::Video,
        MediaSource::Bytes(bytes),
        "video/mp4",
    )]))
}

impl MediaProviderPlugin for LocalCompositorProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        title_card_descriptor()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        if model_id == TITLE_CARD_MODEL_ID {
            Some(title_card_schema())
        } else {
            None
        }
    }

    fn adapter_identity(&self) -> &str {
        LOCAL_COMPOSITOR_ADAPTER_IDENTITY
    }

    fn generate(
        &self,
        request: MediaRequest,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        let ffmpeg = self.ffmpeg.clone();
        let font_setting = self.font_setting.clone();
        let data_directory = self.data_directory.clone();
        Box::pin(async move {
            if context.cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            let MediaRequest::Video(video) = request else {
                return Err(ProviderError::unsupported(
                    "openflow-local title card only generates video",
                ));
            };
            if video.selection.model != TITLE_CARD_MODEL_ID {
                return Err(ProviderError::unsupported(
                    "selected openflow-local model is not available",
                ));
            }
            if video
                .negative_prompt
                .as_deref()
                .is_some_and(|text| !text.trim().is_empty())
            {
                return Err(ProviderError::invalid_config(
                    "title card does not accept a negative prompt",
                ));
            }
            if !video.images.is_empty()
                || !video.videos.is_empty()
                || !video.audios.is_empty()
                || video.last_frame.is_some()
            {
                return Err(ProviderError::invalid_config(
                    "title card accepts only one first-frame image",
                ));
            }
            let ffmpeg =
                ffmpeg.ok_or_else(|| TitleCardError::CapabilityUnavailable.into_provider())?;
            let background = decode_background_image(video.first_frame.as_ref())
                .map_err(TitleCardError::into_provider)?;
            let spec = {
                let video = video.clone();
                let font_setting = font_setting.clone();
                let ffmpeg = ffmpeg.clone();
                tokio::task::spawn_blocking(move || {
                    title_card_spec_from_request(&video, None, font_setting.as_deref(), &ffmpeg)
                })
                .await
                .map_err(|_| {
                    TitleCardError::RenderFailed("title card font probe failed".to_owned())
                        .into_provider()
                })?
                .map_err(TitleCardError::into_provider)?
            };
            let data_root = WorkspaceRoot::open(&data_directory).await.map_err(|_| {
                TitleCardError::RenderFailed("title card data directory is unavailable".to_owned())
                    .into_provider()
            })?;
            let temporary_root = PrivateTemporaryRoot::open(&data_root).await.map_err(|_| {
                TitleCardError::RenderFailed(
                    "title card temporary directory is unavailable".to_owned(),
                )
                .into_provider()
            })?;
            let temporary = temporary_root
                .create_directory("title-card")
                .await
                .map_err(|_| {
                    TitleCardError::RenderFailed(
                        "title card temporary directory is unavailable".to_owned(),
                    )
                    .into_provider()
                })?;
            let temporary_path = temporary.path().to_path_buf();
            let cancel = context.cancel.clone();
            let result =
                render_title_card_submission(spec, background, temporary_path, ffmpeg, cancel)
                    .await;
            if let Err(error) = temporary.remove().await {
                logging::debug!(
                    state = "degraded",
                    "error.code" = %error.code(),
                    "app.title_card_temporary_cleanup_failed"
                );
            }
            result
        })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async {
            Err(ProviderError::unsupported(
                "openflow-local title card renders synchronously",
            ))
        })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async { Ok(MediaCancel::NotCancellable) })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async {
            let mut price = ProviderPrice::default();
            price.price = "0".to_owned();
            price.total_amount = Some(0.0);
            Ok(Some(price))
        })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async {
            Err(ProviderError::unsupported(
                "openflow-local title card has no balance",
            ))
        })
    }
}

impl AppHandle {
    pub async fn render_title_card_preview(
        &self,
        node: project_model::NodeKey,
        at_seconds: f64,
        cancel: CancellationToken,
    ) -> Result<PathBuf, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .render_title_card_preview_in_runtime(node, at_seconds, cancel)
                .await
        })
        .await
    }

    async fn render_title_card_preview_in_runtime(
        &self,
        node: project_model::NodeKey,
        at_seconds: f64,
        cancel: CancellationToken,
    ) -> Result<PathBuf, AppError> {
        self.flush_project_edits().await?;
        let scope = self.capture_semantic_run_scope()?;
        let prepared = match self
            .prepare_semantic_generation(&scope, &node, &cancel)
            .await?
        {
            PreparedSemanticGeneration::Invalid(diagnostics) => {
                return Err(crate::platform_entry::semantic_schema_error(&diagnostics));
            }
            PreparedSemanticGeneration::Ready(prepared) => prepared,
        };
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let materialized = self
            .materialize_semantic_request(&scope, &prepared, &cancel)
            .await?;
        let SemanticProviderRequest::Media { request, .. } = materialized else {
            return Err(app_error("project_model.model_unavailable"));
        };
        let MediaRequest::Video(video) = request else {
            return Err(app_error("project_model.model_unavailable"));
        };
        if video.selection.provider_id != LOCAL_COMPOSITOR_PROVIDER_ID
            || video.selection.model != TITLE_CARD_MODEL_ID
        {
            return Err(app_error("project_model.model_unavailable"));
        }
        let settings = self
            .settings()
            .await
            .map(|settings| settings.values().clone())?;
        let ffmpeg = crate::media_generation::resolve_ffmpeg(Some(&settings))
            .ok_or_else(|| TitleCardError::CapabilityUnavailable.into_app())?;
        let settings_font = title_card_font_setting(&settings);
        let background = decode_background_image(video.first_frame.as_ref())
            .map_err(TitleCardError::into_app)?;
        let mut spec = {
            let video = video.clone();
            let settings_font = settings_font.clone();
            let ffmpeg = ffmpeg.clone();
            tokio::task::spawn_blocking(move || {
                title_card_spec_from_request(&video, None, settings_font.as_deref(), &ffmpeg)
            })
            .await
            .map_err(|_| app_error("media.render_failed"))?
            .map_err(TitleCardError::into_app)?
        };
        let clamp_time = clamped_preview_time(at_seconds, &spec);
        let first_source = prepared.render_inputs().media_sources().first();
        let (_, project_root) = self.current_project()?;
        let project_root = project_root.path().to_path_buf();
        let source_path = first_source.map(|source| project_root.join(source.path().as_str()));
        let image_fingerprint = preview_image_fingerprint(
            background.as_ref(),
            first_source.and_then(|source| source.digest()),
            source_path.as_deref(),
        );
        let cache_key =
            title_card_preview_cache_key(&spec, image_fingerprint.as_deref(), clamp_time);
        let playback_cache = self.playback_cache_directory()?;
        let cache_root = WorkspaceRoot::open_or_create(&playback_cache)
            .await
            .map_err(|_| app_error("media.render_failed"))?;
        let cache_workspace = Workspace::new(cache_root);
        let preview_directory = WorkspacePath::parse(TITLE_CARD_PREVIEW_DIRECTORY)
            .map_err(|_| app_error("media.render_failed"))?;
        match cache_workspace.create_directory(&preview_directory).await {
            Ok(()) | Err(WorkspaceError::AlreadyExists) => {}
            Err(_) => return Err(app_error("media.render_failed")),
        }
        let preview_root = cache_workspace
            .open_directory_root(&preview_directory)
            .await
            .map_err(|_| app_error("media.render_failed"))?;
        let directory = preview_root.path().to_path_buf();
        let preview_workspace = Workspace::new(preview_root);
        let cache_name = format!("{cache_key}.png");
        let cache_relative =
            WorkspacePath::parse(&cache_name).map_err(|_| app_error("media.render_failed"))?;
        let cache_path = directory.join(&cache_name);
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        if preview_cache_file(&preview_workspace, &cache_relative)
            .await
            .map_err(|_| app_error("media.render_failed"))?
        {
            evict_title_card_previews(&preview_workspace).await;
            return Ok(cache_path);
        }
        let mut staged_paths = Vec::new();
        if let Some(background) = background.as_ref() {
            let (path, cleanup) =
                stage_background_image(&preview_workspace, &directory, &background.input)
                    .await
                    .map_err(TitleCardError::into_app)?;
            spec.background_image = Some(path);
            if let Some(cleanup) = cleanup {
                staged_paths.push(cleanup);
            }
        }
        let draw_text = !spec.text.trim().is_empty() && spec.layout != TitleCardLayout::None;
        if draw_text {
            match stage_text_file(&preview_workspace, &directory, &spec.text).await {
                Ok((path, cleanup)) => {
                    spec.text_file = Some(path);
                    staged_paths.push(cleanup);
                }
                Err(error) => {
                    for relative in &staged_paths {
                        discard_preview_file(&preview_workspace, relative).await;
                    }
                    return Err(error.into_app());
                }
            }
        }
        let temp_name = format!(".tmp-{}.png", Uuid::new_v4().simple());
        let temp_relative =
            WorkspacePath::parse(&temp_name).map_err(|_| app_error("media.render_failed"))?;
        let temp_path = directory.join(&temp_name);
        let render_spec = spec.clone();
        let render_ffmpeg = ffmpeg.clone();
        let render_cancel = cancel.clone();
        let render_path = temp_path.clone();
        let rendered = tokio::task::spawn_blocking(move || {
            let renderer = FfmpegRenderer::new(render_ffmpeg, PathBuf::new());
            renderer.render_title_card_frame(&render_spec, clamp_time, &render_path, &render_cancel)
        })
        .await;
        for relative in &staged_paths {
            discard_preview_file(&preview_workspace, relative).await;
        }
        match rendered {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                discard_preview_file(&preview_workspace, &temp_relative).await;
                return Err(media_probe_error(error));
            }
            Err(_) => {
                discard_preview_file(&preview_workspace, &temp_relative).await;
                return Err(app_error("media.render_failed"));
            }
        }
        match preview_workspace
            .rename(&temp_relative, &cache_relative)
            .await
        {
            Ok(()) => {
                evict_title_card_previews(&preview_workspace).await;
                Ok(cache_path)
            }
            Err(WorkspaceError::AlreadyExists) => {
                discard_preview_file(&preview_workspace, &temp_relative).await;
                if preview_cache_file(&preview_workspace, &cache_relative)
                    .await
                    .map_err(|_| app_error("media.render_failed"))?
                {
                    Ok(cache_path)
                } else {
                    Err(app_error("media.render_failed"))
                }
            }
            Err(_) => {
                discard_preview_file(&preview_workspace, &temp_relative).await;
                Err(app_error("media.render_failed"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use providers::MediaSelection;

    use super::*;

    #[test]
    fn title_card_schema_lists_all_contract_parameters() {
        let schema = title_card_schema();
        assert_eq!(schema.provider_id, LOCAL_COMPOSITOR_PROVIDER_ID);
        assert_eq!(schema.model, TITLE_CARD_MODEL_ID);
        assert_eq!(schema.media_type, Some(MediaType::Video));
        assert!(!schema.requires_prompt);
        assert!(!schema.supports_negative_prompt);
        assert!(!schema.allow_unknown_parameters);
        assert_eq!(schema.input_roles.len(), 1);
        assert_eq!(schema.input_roles[0].role, ReferenceRole::FirstFrame);
        assert_eq!(schema.input_roles[0].maximum, 1);
        let keys = schema
            .parameters
            .iter()
            .map(|parameter| parameter.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            vec![
                "duration",
                "ratio",
                "resolution",
                "fps",
                "layout",
                "font_size",
                "text_color",
                "text_style",
                "background_color",
                "fit",
                "motion",
                "look",
                "fade_in",
                "fade_out",
                "text_fade",
                "font",
            ]
        );
        for key in [
            "duration",
            "ratio",
            "resolution",
            "fps",
            "layout",
            "font_size",
            "text_color",
            "text_style",
            "background_color",
            "fit",
            "motion",
            "look",
            "fade_in",
            "fade_out",
            "text_fade",
        ] {
            assert!(
                schema
                    .parameter(key)
                    .and_then(|parameter| parameter.default.as_ref())
                    .is_some(),
                "{key} has a default"
            );
        }
        assert!(
            schema
                .parameter("font")
                .and_then(|parameter| parameter.default.as_ref())
                .is_none()
        );
        assert_eq!(
            schema
                .parameter("ratio")
                .and_then(|parameter| parameter.default.as_ref())
                .and_then(Value::as_str),
            Some("16:9")
        );
        assert_eq!(
            schema
                .parameter("duration")
                .and_then(|parameter| parameter.default.as_ref())
                .and_then(Value::as_f64),
            Some(5.0)
        );
        assert_eq!(
            schema
                .parameter("fade_in")
                .and_then(|parameter| parameter.default.as_ref())
                .and_then(Value::as_f64),
            Some(0.5)
        );
        assert_eq!(
            schema
                .parameter("text_fade")
                .and_then(|parameter| parameter.default.as_ref())
                .and_then(Value::as_bool),
            Some(true)
        );
        let descriptor = title_card_descriptor();
        assert_eq!(descriptor.id, LOCAL_COMPOSITOR_PROVIDER_ID);
        assert_eq!(descriptor.label, "Openflow Local");
        assert_eq!(descriptor.models.len(), 1);
        assert_eq!(descriptor.models[0].id, TITLE_CARD_MODEL_ID);
        assert_eq!(descriptor.models[0].label, "Title card");
        assert_eq!(descriptor.models[0].model_type, ProviderModelType::Video);
        assert!(descriptor.supports_price);
        assert!(!descriptor.requires_secret);
        assert!(!descriptor.supports_balance);
    }

    #[test]
    fn title_card_errors_carry_media_detail_keys_and_stay_local() {
        let cases = [
            (
                TitleCardError::CapabilityUnavailable,
                "media.capability_unavailable",
                "media.capability_unavailable",
            ),
            (
                TitleCardError::FontUnavailable,
                "media.font_unavailable",
                "media.font_unavailable",
            ),
            (
                TitleCardError::DrawtextUnavailable,
                "media.drawtext_unavailable",
                "media.drawtext_unavailable",
            ),
            (
                TitleCardError::RenderFailed("failed".to_owned()),
                "media.render_failed",
                "media.render_failed",
            ),
        ];
        for (error, detail_key, app_code) in cases {
            let provider = error.clone().into_provider();
            assert_eq!(provider.detail_key(), Some(detail_key));
            assert_eq!(provider.code(), "providers.invalid_config");
            assert!(!provider.retryable());
            assert!(provider.is_local());
            assert_eq!(error.into_app().code().as_str(), app_code);
        }
        let tool = TitleCardError::from(MediaProbeError::ToolUnavailable("ffmpeg".to_owned()));
        assert_eq!(
            tool.into_app().code().as_str(),
            "media.capability_unavailable"
        );
    }

    #[tokio::test]
    async fn local_title_card_price_is_zero_and_balance_is_unsupported() {
        let provider = LocalCompositorProvider::new(&Map::new(), PathBuf::new());
        let cancel = CancellationToken::new();
        let price = provider
            .price(
                PriceRequest::new(LOCAL_COMPOSITOR_PROVIDER_ID, TITLE_CARD_MODEL_ID),
                PluginContext::new(None, cancel.clone()),
            )
            .await
            .expect("price")
            .expect("price value");
        assert_eq!(price.price, "0");
        assert_eq!(price.total_amount, Some(0.0));
        let balance = provider.balance(PluginContext::new(None, cancel)).await;
        assert_eq!(
            balance.err().map(|error| error.code()),
            Some("providers.unsupported")
        );
    }

    fn video_request(other: Map<String, Value>, prompt: &str) -> VideoRequest {
        let selection = MediaSelection::new(LOCAL_COMPOSITOR_PROVIDER_ID, TITLE_CARD_MODEL_ID);
        let mut request = VideoRequest::new(selection, prompt);
        request.selection.other = other;
        request
    }

    #[test]
    fn title_card_request_mapping_defaults_clamps_and_validates_enums() {
        let request = video_request(Map::new(), "");
        let spec = title_card_spec_from_request(&request, None, None, Path::new("ffmpeg"))
            .expect("default spec");
        assert_eq!(spec.duration_seconds, 5.0);
        assert_eq!((spec.width, spec.height), (1920, 1080));
        assert_eq!(spec.fps, 24);
        assert_eq!(spec.layout, TitleCardLayout::Center);
        assert_eq!(spec.font_size, TitleCardFontSize::Large);
        assert_eq!(spec.text_color, "#FFFFFF");
        assert_eq!(spec.background_color, "#000000");
        assert_eq!(spec.text_style, TitleCardTextStyle::Shadow);
        assert_eq!(spec.fit, TitleCardFit::Cover);
        assert_eq!(spec.motion, TitleCardMotion::Static);
        assert_eq!(spec.look, TitleCardLook::None);
        assert_eq!(spec.fade_in_seconds, 0.5);
        assert_eq!(spec.fade_out_seconds, 0.5);
        assert!(spec.text_fade);

        let mut other = Map::new();
        other.insert("duration".to_owned(), Value::from(90.0));
        other.insert("ratio".to_owned(), Value::String("9:16".to_owned()));
        other.insert("resolution".to_owned(), Value::String("720p".to_owned()));
        other.insert("fps".to_owned(), Value::from(25));
        other.insert("layout".to_owned(), Value::String("nonsense".to_owned()));
        other.insert("font_size".to_owned(), Value::String("xlarge".to_owned()));
        other.insert("fit".to_owned(), Value::String("contain".to_owned()));
        other.insert("motion".to_owned(), Value::String("pan-left".to_owned()));
        other.insert("look".to_owned(), Value::String("sepia".to_owned()));
        other.insert("fade_in".to_owned(), Value::from(10.0));
        other.insert("fade_out".to_owned(), Value::from(-1.0));
        other.insert("text_fade".to_owned(), Value::Bool(false));
        let request = video_request(other, "");
        let spec = title_card_spec_from_request(&request, None, None, Path::new("ffmpeg"))
            .expect("mapped spec");
        assert_eq!(spec.duration_seconds, 60.0);
        assert_eq!((spec.width, spec.height), (720, 1280));
        assert_eq!(spec.fps, 25);
        assert_eq!(spec.layout, TitleCardLayout::Center);
        assert_eq!(spec.font_size, TitleCardFontSize::XLarge);
        assert_eq!(spec.fit, TitleCardFit::Contain);
        assert_eq!(spec.motion, TitleCardMotion::PanLeft);
        assert_eq!(spec.look, TitleCardLook::Sepia);
        assert_eq!(spec.fade_in_seconds, 3.0);
        assert_eq!(spec.fade_out_seconds, 0.0);
        assert!(!spec.text_fade);

        let mut request = video_request(Map::new(), "");
        request.duration = Some(0.1);
        request.resolution = Some("4k".to_owned());
        request.ratio = Some("21:9".to_owned());
        request.frame_rate = Some(99.0);
        let spec = title_card_spec_from_request(&request, None, None, Path::new("ffmpeg"))
            .expect("clamped spec");
        assert_eq!(spec.duration_seconds, 0.5);
        assert_eq!((spec.width, spec.height), (5040, 2160));
        assert_eq!(spec.fps, 24);
    }

    #[test]
    fn preview_cache_key_changes_with_text_params_image_font_and_time() {
        let base = TitleCardSpec {
            duration_seconds: 5.0,
            width: 1920,
            height: 1080,
            fps: 24,
            layout: TitleCardLayout::Center,
            font_size: TitleCardFontSize::Large,
            text_style: TitleCardTextStyle::Shadow,
            fit: TitleCardFit::Cover,
            motion: TitleCardMotion::Static,
            look: TitleCardLook::None,
            fade_in_seconds: 0.5,
            fade_out_seconds: 0.5,
            text_fade: true,
            background_color: "#000000".to_owned(),
            text_color: "#FFFFFF".to_owned(),
            ..TitleCardSpec::default()
        };
        let key = title_card_preview_cache_key(&base, Some("image-a"), 1.0);
        let mut changed = base.clone();
        changed.text = "changed".to_owned();
        assert_ne!(
            key,
            title_card_preview_cache_key(&changed, Some("image-a"), 1.0)
        );
        let mut changed = base.clone();
        changed.motion = TitleCardMotion::PushIn;
        assert_ne!(
            key,
            title_card_preview_cache_key(&changed, Some("image-a"), 1.0)
        );
        let mut changed = base.clone();
        changed.font_file = PathBuf::from("/tmp/other-font.ttf");
        assert_ne!(
            key,
            title_card_preview_cache_key(&changed, Some("image-a"), 1.0)
        );
        assert_ne!(
            key,
            title_card_preview_cache_key(&base, Some("image-b"), 1.0)
        );
        assert_ne!(key, title_card_preview_cache_key(&base, None, 1.0));
        assert_ne!(
            key,
            title_card_preview_cache_key(&base, Some("image-a"), 1.5)
        );
    }

    #[test]
    fn preview_image_fingerprint_covers_background_path_size_and_mtime() {
        let directory = tempfile::tempdir().expect("tempdir");
        let first = directory.path().join("first.png");
        let second = directory.path().join("second.png");
        std::fs::write(&first, b"same-bytes").expect("first image");
        std::fs::write(&second, b"same-bytes").expect("second image");
        let first_background = PreparedBackgroundImage {
            input: BackgroundImageInput::File {
                path: first.clone(),
            },
            fingerprint: file_fingerprint(&first).expect("first fingerprint"),
        };
        let second_background = PreparedBackgroundImage {
            input: BackgroundImageInput::File {
                path: second.clone(),
            },
            fingerprint: file_fingerprint(&second).expect("second fingerprint"),
        };
        assert_ne!(
            preview_image_fingerprint(Some(&first_background), None, None),
            preview_image_fingerprint(Some(&second_background), None, None)
        );
        let before = preview_image_fingerprint(Some(&first_background), None, Some(&first));
        std::fs::write(&first, b"same-bytes-with-a-different-size").expect("changed image");
        let after = preview_image_fingerprint(Some(&first_background), None, Some(&first));
        assert_ne!(before, after);
    }

    #[tokio::test]
    async fn preview_cache_lookup_reports_hit_and_miss() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("workspace root");
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse("preview.png").expect("preview path");
        assert!(
            !preview_cache_file(&workspace, &path)
                .await
                .expect("cache miss")
        );
        workspace
            .write(&path, b"png", WriteMode::CreateNew)
            .await
            .expect("write preview");
        assert!(
            preview_cache_file(&workspace, &path)
                .await
                .expect("cache hit")
        );
    }

    #[tokio::test]
    async fn preview_cache_eviction_keeps_at_most_fifty_png_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("workspace root");
        let workspace = Workspace::new(root);
        for index in 0..55 {
            let path = WorkspacePath::parse(&format!("{index}.png")).expect("preview path");
            workspace
                .write(&path, b"preview", WriteMode::CreateNew)
                .await
                .expect("write preview");
        }
        let note = WorkspacePath::parse("notes.txt").expect("note path");
        workspace
            .write(&note, b"ignore", WriteMode::CreateNew)
            .await
            .expect("write note");
        let hidden = WorkspacePath::parse(".tmp-hidden.png").expect("hidden path");
        workspace
            .write(&hidden, b"tmp", WriteMode::CreateNew)
            .await
            .expect("write hidden preview");
        evict_title_card_previews(&workspace).await;
        let root_path = WorkspacePath::parse("").expect("root path");
        let entries = workspace.list(&root_path).await.expect("list previews");
        let png_count = entries
            .iter()
            .filter(|entry| {
                let name = entry.path().as_str();
                name.ends_with(".png") && !name.starts_with('.')
            })
            .count();
        assert_eq!(png_count, TITLE_CARD_PREVIEW_LIMIT);
        assert!(
            preview_cache_file(&workspace, &note)
                .await
                .expect("note lookup")
        );
        assert!(
            preview_cache_file(&workspace, &hidden)
                .await
                .expect("hidden lookup")
        );
    }

    #[test]
    fn font_resolution_follows_settings_family_then_platform_defaults_and_caches() {
        let cache = Mutex::new(HashMap::new());
        let windows = PathBuf::from(r"C:\Windows");
        let exists = |path: &Path| {
            let text = path.to_string_lossy().into_owned();
            matches!(
                text.as_str(),
                "/system/setting.ttf" | "/family.ttf" | "/platform.ttf" | "/fc-match.ttf"
            )
        };
        let lookups = Mutex::new(Vec::new());
        let lookup = |family: &str| {
            lookups
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(family.to_owned());
            match family {
                "Setting Family" => Some(PathBuf::from("/setting-family.ttf")),
                "Family" => Some(PathBuf::from("/family.ttf")),
                _ => None,
            }
        };
        let resolved = resolve_font_cached(
            &cache,
            Some("/system/setting.ttf"),
            Some("Family"),
            FontPlatform::Linux,
            Some(&windows),
            &exists,
            &lookup,
        );
        assert_eq!(resolved, Some(PathBuf::from("/system/setting.ttf")));
        assert!(
            lookups
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .is_empty()
        );

        let resolved = resolve_font_cached(
            &cache,
            Some("/missing-setting.ttf"),
            Some("Family"),
            FontPlatform::Linux,
            Some(&windows),
            &exists,
            &lookup,
        );
        assert_eq!(resolved, Some(PathBuf::from("/family.ttf")));

        let resolved = resolve_font_cached(
            &cache,
            Some("Setting Family"),
            None,
            FontPlatform::Linux,
            Some(&windows),
            &exists,
            &lookup,
        );
        assert_eq!(resolved, None);

        let calls_before = lookups
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len();
        let resolved = resolve_font_cached(
            &cache,
            Some("/system/setting.ttf"),
            Some("Family"),
            FontPlatform::Linux,
            Some(&windows),
            &exists,
            &lookup,
        );
        assert_eq!(resolved, Some(PathBuf::from("/system/setting.ttf")));
        assert_eq!(
            lookups
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len(),
            calls_before
        );

        let linux_default = resolve_font_with(
            None,
            None,
            FontPlatform::Linux,
            Some(&windows),
            &|path| path == Path::new("fc-match.ttf") || path == Path::new("/fc-match.ttf"),
            &|family| (family == "Noto Sans CJK SC").then(|| PathBuf::from("/fc-match.ttf")),
        );
        assert_eq!(linux_default, Some(PathBuf::from("/fc-match.ttf")));

        let linux_fallback = resolve_font_with(
            None,
            None,
            FontPlatform::Linux,
            Some(&windows),
            &|path| path == Path::new("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"),
            &|_| None,
        );
        assert_eq!(
            linux_fallback,
            Some(PathBuf::from(
                "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"
            ))
        );

        let mac_default = resolve_font_with(
            None,
            None,
            FontPlatform::MacOs,
            Some(&windows),
            &|path| path == Path::new("/System/Library/Fonts/PingFang.ttc"),
            &|_| None,
        );
        assert_eq!(
            mac_default,
            Some(PathBuf::from("/System/Library/Fonts/PingFang.ttc"))
        );

        let windows_default = resolve_font_with(
            None,
            None,
            FontPlatform::Windows,
            Some(&windows),
            &|path| path.ends_with("msyh.ttc"),
            &|_| None,
        );
        assert_eq!(
            windows_default,
            Some(windows.join("Fonts").join("msyh.ttc"))
        );
    }

    #[test]
    fn resolve_font_cached_evicts_dead_cached_path() {
        let cache = Mutex::new(HashMap::new());
        let key = (Some("/system/setting.ttf".to_owned()), None);
        cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key.clone(), PathBuf::from("/system/deleted.ttf"));
        let windows = PathBuf::from(r"C:\Windows");
        let resolved = resolve_font_cached(
            &cache,
            Some("/system/setting.ttf"),
            None,
            FontPlatform::Linux,
            Some(&windows),
            &|path| path == Path::new("/system/setting.ttf"),
            &|_| None,
        );
        assert_eq!(resolved, Some(PathBuf::from("/system/setting.ttf")));
        assert_eq!(
            cache
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get(&key)
                .cloned(),
            Some(PathBuf::from("/system/setting.ttf"))
        );
    }
}

#[cfg(all(test, feature = "test-support"))]
mod app_tests {
    use super::*;
    use crate::MediaProviderSource;
    use crate::test_support::TestAppHarness;

    #[tokio::test]
    async fn local_title_card_provider_is_registered_without_settings() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let settings = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        let entry = settings
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == LOCAL_COMPOSITOR_PROVIDER_ID)
            .expect("local provider entry");
        assert!(matches!(entry.source(), MediaProviderSource::Builtin));
        assert!(entry.is_ready());
        assert!(!entry.has_api_key());
        assert!(!entry.descriptor().requires_secret);
        assert_eq!(entry.descriptor().label, "Openflow Local");
        assert!(entry.descriptor().models.iter().any(|model| {
            model.id == TITLE_CARD_MODEL_ID
                && model.label == "Title card"
                && model.model_type == ProviderModelType::Video
        }));
        let snapshot = handle.media_snapshot().await.expect("snapshot");
        let schema = snapshot
            .schema(LOCAL_COMPOSITOR_PROVIDER_ID, TITLE_CARD_MODEL_ID)
            .expect("title card schema");
        assert!(!schema.requires_prompt);
    }
}
