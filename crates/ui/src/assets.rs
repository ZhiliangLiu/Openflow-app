use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::assets::Assets;
use gpui_kit::{AssetSource, IntoElement, ParentElement, SharedString, Styled, Window, img, px};
use theme::ResolvedMode;

gpui_kit::assets::icon_assets!(
    pub ExtraIcons,
    [
        ArchiveRestore,
        AudioLines,
        Box,
        Brain,
        ChevronsLeftRight,
        Circle,
        Clapperboard,
        ClipboardPaste,
        Clock,
        FilePlus,
        Film,
        Focus,
        FolderPlus,
        GitBranch,
        GitFork,
        GitCommitHorizontal,
        Hand,
        House,
        Image,
        ImageOff,
        Images,
        Keyboard,
        Languages,
        LayoutGrid,
        List,
        Logs,
        Magnet,
        MapPin,
        Maximize,
        Minimize,
        MousePointer2,
        Music,
        Package,
        Paperclip,
        Plug,
        Puzzle,
        Repeat,
        RotateCcw,
        Send,
        Share2,
        ShieldAlert,
        ShieldCheck,
        Sparkles,
        SquareDashedMousePointer,
        SquarePen,
        Trash,
        Unplug,
        UserPen,
        Volume2,
        VolumeX,
        Workflow,
        ZoomIn,
        ZoomOut,
    ]
);

const LOGO_PIXEL_SIZES: [u32; 5] = [24, 32, 48, 64, 128];

const LOGOS: &[(&str, &[u8])] = &[
    (
        "logos/mark/logo-24.png",
        include_bytes!("../../../resources/logos/mark/logo-24.png"),
    ),
    (
        "logos/mark/logo-32.png",
        include_bytes!("../../../resources/logos/mark/logo-32.png"),
    ),
    (
        "logos/mark/logo-48.png",
        include_bytes!("../../../resources/logos/mark/logo-48.png"),
    ),
    (
        "logos/mark/logo-64.png",
        include_bytes!("../../../resources/logos/mark/logo-64.png"),
    ),
    (
        "logos/mark/logo-128.png",
        include_bytes!("../../../resources/logos/mark/logo-128.png"),
    ),
    (
        "logos/mark/logo-dark-24.png",
        include_bytes!("../../../resources/logos/mark/logo-dark-24.png"),
    ),
    (
        "logos/mark/logo-dark-32.png",
        include_bytes!("../../../resources/logos/mark/logo-dark-32.png"),
    ),
    (
        "logos/mark/logo-dark-48.png",
        include_bytes!("../../../resources/logos/mark/logo-dark-48.png"),
    ),
    (
        "logos/mark/logo-dark-64.png",
        include_bytes!("../../../resources/logos/mark/logo-dark-64.png"),
    ),
    (
        "logos/mark/logo-dark-128.png",
        include_bytes!("../../../resources/logos/mark/logo-dark-128.png"),
    ),
];

const COVER_ART_COUNT: usize = 4;

const ART_ASSETS: &[(&str, &[u8])] = &[
    (
        "art/welcome-light.jpg",
        include_bytes!("../../../resources/art/welcome-light.jpg"),
    ),
    (
        "art/welcome-dark.jpg",
        include_bytes!("../../../resources/art/welcome-dark.jpg"),
    ),
    (
        "art/cover-0-light.jpg",
        include_bytes!("../../../resources/art/cover-0-light.jpg"),
    ),
    (
        "art/cover-0-dark.jpg",
        include_bytes!("../../../resources/art/cover-0-dark.jpg"),
    ),
    (
        "art/cover-1-light.jpg",
        include_bytes!("../../../resources/art/cover-1-light.jpg"),
    ),
    (
        "art/cover-1-dark.jpg",
        include_bytes!("../../../resources/art/cover-1-dark.jpg"),
    ),
    (
        "art/cover-2-light.jpg",
        include_bytes!("../../../resources/art/cover-2-light.jpg"),
    ),
    (
        "art/cover-2-dark.jpg",
        include_bytes!("../../../resources/art/cover-2-dark.jpg"),
    ),
    (
        "art/cover-3-light.jpg",
        include_bytes!("../../../resources/art/cover-3-light.jpg"),
    ),
    (
        "art/cover-3-dark.jpg",
        include_bytes!("../../../resources/art/cover-3-dark.jpg"),
    ),
    (
        "art/empty-projects-light.jpg",
        include_bytes!("../../../resources/art/empty-projects-light.jpg"),
    ),
    (
        "art/empty-projects-dark.jpg",
        include_bytes!("../../../resources/art/empty-projects-dark.jpg"),
    ),
    (
        "art/empty-assets-light.jpg",
        include_bytes!("../../../resources/art/empty-assets-light.jpg"),
    ),
    (
        "art/empty-assets-dark.jpg",
        include_bytes!("../../../resources/art/empty-assets-dark.jpg"),
    ),
    (
        "art/empty-canvas-light.jpg",
        include_bytes!("../../../resources/art/empty-canvas-light.jpg"),
    ),
    (
        "art/empty-canvas-dark.jpg",
        include_bytes!("../../../resources/art/empty-canvas-dark.jpg"),
    ),
    (
        "art/empty-agent-light.jpg",
        include_bytes!("../../../resources/art/empty-agent-light.jpg"),
    ),
    (
        "art/empty-agent-dark.jpg",
        include_bytes!("../../../resources/art/empty-agent-dark.jpg"),
    ),
];

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = LOGOS.iter().find(|(logo_path, _)| *logo_path == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        if let Some((_, bytes)) = ART_ASSETS.iter().find(|(art_path, _)| *art_path == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = LOGOS
            .iter()
            .filter(|(logo_path, _)| logo_path.starts_with(path))
            .map(|(logo_path, _)| SharedString::from(*logo_path))
            .collect::<Vec<_>>();
        paths.extend(
            ART_ASSETS
                .iter()
                .filter(|(art_path, _)| art_path.starts_with(path))
                .map(|(art_path, _)| SharedString::from(*art_path)),
        );
        paths.extend(ExtraIcons.list(path)?);
        paths.extend(Assets.list(path)?);
        Ok(paths)
    }
}

pub fn logo_mark_path(points: f32, scale_factor: f32, mode: ResolvedMode) -> &'static str {
    let wanted = (points * scale_factor).ceil().max(1.0) as u32;
    let size = LOGO_PIXEL_SIZES
        .iter()
        .copied()
        .find(|size| *size >= wanted)
        .unwrap_or(128);
    let variant = match mode {
        ResolvedMode::Light => "",
        ResolvedMode::Dark => "dark-",
    };
    LOGOS
        .iter()
        .map(|(logo_path, _)| *logo_path)
        .find(|logo_path| *logo_path == format!("logos/mark/logo-{variant}{size}.png"))
        .unwrap_or("logos/mark/logo-128.png")
}

pub fn welcome_art_path(mode: ResolvedMode) -> &'static str {
    match mode {
        ResolvedMode::Light => "art/welcome-light.jpg",
        ResolvedMode::Dark => "art/welcome-dark.jpg",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyArtScene {
    Projects,
    Assets,
    Canvas,
    Agent,
}

pub fn empty_art_path(scene: EmptyArtScene, mode: ResolvedMode) -> &'static str {
    match (scene, mode) {
        (EmptyArtScene::Projects, ResolvedMode::Light) => "art/empty-projects-light.jpg",
        (EmptyArtScene::Projects, ResolvedMode::Dark) => "art/empty-projects-dark.jpg",
        (EmptyArtScene::Assets, ResolvedMode::Light) => "art/empty-assets-light.jpg",
        (EmptyArtScene::Assets, ResolvedMode::Dark) => "art/empty-assets-dark.jpg",
        (EmptyArtScene::Canvas, ResolvedMode::Light) => "art/empty-canvas-light.jpg",
        (EmptyArtScene::Canvas, ResolvedMode::Dark) => "art/empty-canvas-dark.jpg",
        (EmptyArtScene::Agent, ResolvedMode::Light) => "art/empty-agent-light.jpg",
        (EmptyArtScene::Agent, ResolvedMode::Dark) => "art/empty-agent-dark.jpg",
    }
}

pub fn cover_art_path(seed: u64, mode: ResolvedMode) -> &'static str {
    let slot = (seed as usize) % COVER_ART_COUNT;
    match (slot, mode) {
        (0, ResolvedMode::Light) => "art/cover-0-light.jpg",
        (0, ResolvedMode::Dark) => "art/cover-0-dark.jpg",
        (1, ResolvedMode::Light) => "art/cover-1-light.jpg",
        (1, ResolvedMode::Dark) => "art/cover-1-dark.jpg",
        (2, ResolvedMode::Light) => "art/cover-2-light.jpg",
        (2, ResolvedMode::Dark) => "art/cover-2-dark.jpg",
        (_, ResolvedMode::Light) => "art/cover-3-light.jpg",
        (_, ResolvedMode::Dark) => "art/cover-3-dark.jpg",
    }
}

pub fn logo_mark(points: f32, window: &Window, cx: &gpui_kit::App) -> impl IntoElement {
    let mode = cx.global::<theme::AppTheme>().mode;
    let path = logo_mark_path(points, window.scale_factor(), mode);
    gpui_kit::div()
        .size(px(points))
        .flex_shrink_0()
        .child(img(path).size(px(points)))
}

pub fn application_icon_png() -> &'static [u8] {
    application_icon_png_for_mode(ResolvedMode::Light)
}

pub fn application_icon_png_for_mode(mode: ResolvedMode) -> &'static [u8] {
    match mode {
        ResolvedMode::Light => include_bytes!("../../../resources/icons/openflow-1024.png"),
        ResolvedMode::Dark => {
            include_bytes!("../../../resources/logos/macos/AppIcon-dark-1024.png")
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    let bytes = include_bytes!("../../../resources/logos/linux/hicolor/256x256/apps/openflow.png");
    match image::load_from_memory(bytes) {
        Ok(image) => Some(Arc::new(image.to_rgba8())),
        Err(error) => {
            logging::warn!(reason = %error, "window icon could not be decoded");
            None
        }
    }
}

#[cfg(target_os = "macos")]
pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "macos")))]
pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    None
}

#[cfg(test)]
mod tests {
    use super::{
        ART_ASSETS, AppAssets, EmptyArtScene, application_icon_png, application_icon_png_for_mode,
        cover_art_path, empty_art_path, logo_mark_path, welcome_art_path,
    };
    use gpui_kit::AssetSource;
    use theme::ResolvedMode;

    #[test]
    fn application_icon_pngs_are_valid_and_distinct_per_mode() {
        const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
        let light = application_icon_png_for_mode(ResolvedMode::Light);
        let dark = application_icon_png_for_mode(ResolvedMode::Dark);
        assert!(light.starts_with(PNG_SIGNATURE));
        assert!(dark.starts_with(PNG_SIGNATURE));
        assert!(light != dark);
        assert_eq!(application_icon_png(), light);
    }

    #[test]
    fn logo_mark_picks_the_drawn_size_for_the_device_pixels() {
        assert_eq!(
            logo_mark_path(24.0, 2.0, ResolvedMode::Light),
            "logos/mark/logo-48.png"
        );
        assert_eq!(
            logo_mark_path(24.0, 1.0, ResolvedMode::Dark),
            "logos/mark/logo-dark-24.png"
        );
        assert_eq!(
            logo_mark_path(64.0, 2.0, ResolvedMode::Light),
            "logos/mark/logo-128.png"
        );
    }

    #[test]
    fn app_assets_serve_logos_kit_icons_and_extra_icons() {
        let assets = AppAssets;
        for path in [
            "logos/mark/logo-dark-48.png",
            "icons/search.svg",
            "icons/house.svg",
            "icons/folder-plus.svg",
            "icons/focus.svg",
            "icons/magnet.svg",
        ] {
            assert!(
                matches!(assets.load(path), Ok(Some(bytes)) if !bytes.is_empty()),
                "{path} should be served"
            );
        }
    }

    #[test]
    fn curated_art_assets_stay_within_budget() {
        let total: usize = ART_ASSETS.iter().map(|(_, bytes)| bytes.len()).sum();
        assert_eq!(ART_ASSETS.len(), 18);
        assert!(total <= 1_048_576, "curated art is {total} bytes");
    }

    #[test]
    fn curated_art_assets_serve_light_and_dark_variants() {
        let assets = AppAssets;
        for mode in [ResolvedMode::Light, ResolvedMode::Dark] {
            let welcome = welcome_art_path(mode);
            assert!(
                matches!(assets.load(welcome), Ok(Some(bytes)) if !bytes.is_empty()),
                "{welcome} should be served"
            );
            for seed in 0..4u64 {
                let cover = cover_art_path(seed, mode);
                assert!(
                    matches!(assets.load(cover), Ok(Some(bytes)) if !bytes.is_empty()),
                    "{cover} should be served"
                );
            }
            for scene in [
                EmptyArtScene::Projects,
                EmptyArtScene::Assets,
                EmptyArtScene::Canvas,
                EmptyArtScene::Agent,
            ] {
                let path = empty_art_path(scene, mode);
                assert!(
                    matches!(assets.load(path), Ok(Some(bytes)) if !bytes.is_empty()),
                    "{path} should be served"
                );
            }
        }
    }
}
