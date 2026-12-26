use app::AssetType;
use gpui_kit::assets::IconName;
use theme::Category;

use crate::design::status::StatusTone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Concept {
    Home,
    Projects,
    Folder,
    FolderOpen,
    Canvas,
    Document,
    AssetLibrary,
    Image,
    Video,
    Audio,
    Scene,
    Group,
    Assistant,
    Model,
    PermissionAuto,
    PermissionFull,
    MediaModels,
    Generate,
    Thinking,
    Plugins,
    Connector,
    Disconnect,
    Settings,
    GeneralSettings,
    Run,
    Stop,
    Pause,
    Compare,
    Add,
    Minus,
    Delete,
    Close,
    More,
    Search,
    Undo,
    Redo,
    Retry,
    Copy,
    Copied,
    Paste,
    SelectAll,
    Expand,
    Preview,
    Attachment,
    Share,
    Reveal,
    Terminal,
    Logs,
    Appearance,
    Personalization,
    About,
    Sidebar,
    LeftPanel,
    RightPanel,
    Inspector,
    Focus,
    AutoArrange,
    SnapToGrid,
    ZoomIn,
    ZoomOut,
    EnterFullscreen,
    ExitFullscreen,
    Tasks,
    Language,
    History,
    Fork,
    Back,
    Forward,
    Edit,
    Collapse,
    NewFile,
    NewFolder,
    ShowHidden,
    Entity,
    Checkpoint,
    Restore,
    Branch,
    Character,
    Location,
    Prop,
    Style,
    Voice,
    Selected,
    Unselected,
    Repeat,
    VolumeOn,
    VolumeMuted,
    SortAscending,
}

pub fn concept(concept: Concept) -> IconName {
    match concept {
        Concept::Home => IconName::House,
        Concept::Projects => IconName::Folder,
        Concept::Folder => IconName::Folder,
        Concept::FolderOpen => IconName::FolderOpen,
        Concept::Canvas => IconName::Workflow,
        Concept::Document => IconName::FileText,
        Concept::AssetLibrary => IconName::Images,
        Concept::Image => IconName::Image,
        Concept::Video => IconName::Film,
        Concept::Audio => IconName::AudioLines,
        Concept::Scene => IconName::Box,
        Concept::Group => IconName::Frame,
        Concept::Assistant => IconName::Bot,
        Concept::Model => IconName::Cpu,
        Concept::PermissionAuto => IconName::ShieldCheck,
        Concept::PermissionFull => IconName::ShieldAlert,
        Concept::MediaModels => IconName::Clapperboard,
        Concept::Generate => IconName::Sparkles,
        Concept::Thinking => IconName::Brain,
        Concept::Plugins => IconName::Puzzle,
        Concept::Connector => IconName::Plug,
        Concept::Disconnect => IconName::Unplug,
        Concept::Settings => IconName::Settings,
        Concept::GeneralSettings => IconName::Settings2,
        Concept::Run => IconName::Play,
        Concept::Stop => IconName::Square,
        Concept::Pause => IconName::Pause,
        Concept::Compare => IconName::ChevronsLeftRight,
        Concept::Add => IconName::Plus,
        Concept::Minus => IconName::Minus,
        Concept::Delete => IconName::Trash,
        Concept::Close => IconName::Close,
        Concept::More => IconName::Ellipsis,
        Concept::Search => IconName::Search,
        Concept::Undo => IconName::Undo2,
        Concept::Redo => IconName::Redo2,
        Concept::Retry => IconName::RefreshCw,
        Concept::Copy => IconName::Copy,
        Concept::Copied => IconName::Check,
        Concept::Paste => IconName::ClipboardPaste,
        Concept::SelectAll => IconName::SquareDashedMousePointer,
        Concept::Expand => IconName::ChevronRight,
        Concept::Preview => IconName::Eye,
        Concept::Attachment => IconName::Paperclip,
        Concept::Share => IconName::Share2,
        Concept::Reveal => IconName::FolderOpen,
        Concept::Terminal => IconName::SquareTerminal,
        Concept::Logs => IconName::Logs,
        Concept::Appearance => IconName::Palette,
        Concept::Personalization => IconName::UserPen,
        Concept::About => IconName::Info,
        Concept::Sidebar => IconName::PanelLeft,
        Concept::LeftPanel => IconName::PanelLeftOpen,
        Concept::RightPanel => IconName::PanelRight,
        Concept::Inspector => IconName::Inspector,
        Concept::Focus => IconName::Focus,
        Concept::AutoArrange => IconName::LayoutGrid,
        Concept::SnapToGrid => IconName::Magnet,
        Concept::ZoomIn => IconName::ZoomIn,
        Concept::ZoomOut => IconName::ZoomOut,
        Concept::EnterFullscreen => IconName::Maximize,
        Concept::ExitFullscreen => IconName::Minimize,
        Concept::Tasks => IconName::Inbox,
        Concept::Language => IconName::Languages,
        Concept::History => IconName::Clock,
        Concept::Fork => IconName::GitFork,
        Concept::Back => IconName::ChevronLeft,
        Concept::Forward => IconName::ChevronRight,
        Concept::Edit => IconName::SquarePen,
        Concept::Collapse => IconName::ChevronDown,
        Concept::NewFile => IconName::FilePlus,
        Concept::NewFolder => IconName::FolderPlus,
        Concept::ShowHidden => IconName::Eye,
        Concept::Entity => IconName::Box,
        Concept::Checkpoint => IconName::GitCommitHorizontal,
        Concept::Restore => IconName::ArchiveRestore,
        Concept::Branch => IconName::GitBranch,
        Concept::Character => IconName::User,
        Concept::Location => IconName::MapPin,
        Concept::Prop => IconName::Package,
        Concept::Style => IconName::Palette,
        Concept::Voice => IconName::Mic,
        Concept::Selected => IconName::CircleCheck,
        Concept::Unselected => IconName::Circle,
        Concept::Repeat => IconName::Repeat,
        Concept::VolumeOn => IconName::Volume2,
        Concept::VolumeMuted => IconName::VolumeX,
        Concept::SortAscending => IconName::ChevronUp,
    }
}

pub fn asset_type(asset_type: AssetType) -> (IconName, Option<Category>) {
    match asset_type {
        AssetType::Directory => (concept(Concept::Folder), None),
        AssetType::Image => (concept(Concept::Image), Some(Category::Image)),
        AssetType::Video => (concept(Concept::Video), Some(Category::Video)),
        AssetType::Audio => (concept(Concept::Audio), Some(Category::Audio)),
        AssetType::Document => (concept(Concept::Document), Some(Category::Text)),
        AssetType::Model3d => (concept(Concept::Scene), None),
        AssetType::Other => (IconName::File, None),
        _ => (IconName::File, None),
    }
}

pub fn status(tone: StatusTone) -> IconName {
    match tone {
        StatusTone::Neutral => IconName::Circle,
        StatusTone::Info => IconName::Info,
        StatusTone::Success => IconName::CircleCheck,
        StatusTone::Warning => IconName::TriangleAlert,
        StatusTone::Danger => IconName::CircleAlert,
        StatusTone::Running => IconName::LoaderCircle,
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource as _;

    use super::*;
    use crate::assets::AppAssets;

    #[test]
    fn asset_types_map_to_type_icons_and_category_colors() {
        assert_eq!(asset_type(AssetType::Directory), (IconName::Folder, None));
        assert_eq!(
            asset_type(AssetType::Image),
            (IconName::Image, Some(Category::Image))
        );
        assert_eq!(
            asset_type(AssetType::Video),
            (IconName::Film, Some(Category::Video))
        );
        assert_eq!(
            asset_type(AssetType::Audio),
            (IconName::AudioLines, Some(Category::Audio))
        );
        assert_eq!(
            asset_type(AssetType::Document),
            (IconName::FileText, Some(Category::Text))
        );
        assert_eq!(asset_type(AssetType::Model3d), (IconName::Box, None));
        assert_eq!(asset_type(AssetType::Other), (IconName::File, None));
    }

    #[test]
    fn status_tones_map_to_state_icons() {
        assert_eq!(status(StatusTone::Neutral), IconName::Circle);
        assert_eq!(status(StatusTone::Info), IconName::Info);
        assert_eq!(status(StatusTone::Success), IconName::CircleCheck);
        assert_eq!(status(StatusTone::Warning), IconName::TriangleAlert);
        assert_eq!(status(StatusTone::Danger), IconName::CircleAlert);
        assert_eq!(status(StatusTone::Running), IconName::LoaderCircle);
    }

    #[test]
    fn concepts_use_the_unified_concept_icons() {
        assert_eq!(concept(Concept::Video), IconName::Film);
        assert_eq!(concept(Concept::Audio), IconName::AudioLines);
        assert_eq!(concept(Concept::Model), IconName::Cpu);
        assert_eq!(concept(Concept::PermissionAuto), IconName::ShieldCheck);
        assert_eq!(concept(Concept::PermissionFull), IconName::ShieldAlert);
        assert_eq!(concept(Concept::MediaModels), IconName::Clapperboard);
        assert_eq!(concept(Concept::Copied), IconName::Check);
        assert_eq!(concept(Concept::Paste), IconName::ClipboardPaste);
        assert_eq!(
            concept(Concept::SelectAll),
            IconName::SquareDashedMousePointer
        );
        assert_eq!(concept(Concept::Compare), IconName::ChevronsLeftRight);
        assert_eq!(concept(Concept::Minus), IconName::Minus);
        assert_eq!(concept(Concept::Expand), IconName::ChevronRight);
        assert_eq!(concept(Concept::Preview), IconName::Eye);
        assert_eq!(concept(Concept::Reveal), IconName::FolderOpen);
        assert_eq!(concept(Concept::Personalization), IconName::UserPen);
        assert_eq!(concept(Concept::About), IconName::Info);
        assert_eq!(concept(Concept::Sidebar), IconName::PanelLeft);
        assert_eq!(concept(Concept::LeftPanel), IconName::PanelLeftOpen);
        assert_eq!(concept(Concept::Selected), IconName::CircleCheck);
        assert_eq!(concept(Concept::Unselected), IconName::Circle);
        assert_eq!(concept(Concept::RightPanel), IconName::PanelRight);
        assert_eq!(concept(Concept::Inspector), IconName::Inspector);
        assert_eq!(concept(Concept::Focus), IconName::Focus);
        assert_eq!(concept(Concept::AutoArrange), IconName::LayoutGrid);
        assert_eq!(concept(Concept::SnapToGrid), IconName::Magnet);
        assert_eq!(concept(Concept::ZoomIn), IconName::ZoomIn);
        assert_eq!(concept(Concept::ZoomOut), IconName::ZoomOut);
        assert_eq!(concept(Concept::EnterFullscreen), IconName::Maximize);
        assert_eq!(concept(Concept::ExitFullscreen), IconName::Minimize);
        assert_eq!(concept(Concept::Tasks), IconName::Inbox);
        assert_eq!(concept(Concept::Language), IconName::Languages);
        assert_eq!(concept(Concept::History), IconName::Clock);
        assert_eq!(concept(Concept::Fork), IconName::GitFork);
        assert_eq!(concept(Concept::Back), IconName::ChevronLeft);
        assert_eq!(concept(Concept::Forward), IconName::ChevronRight);
        assert_eq!(concept(Concept::Character), IconName::User);
        assert_eq!(concept(Concept::Location), IconName::MapPin);
        assert_eq!(concept(Concept::Prop), IconName::Package);
        assert_eq!(concept(Concept::Style), IconName::Palette);
        assert_eq!(concept(Concept::Voice), IconName::Mic);
    }

    #[test]
    fn app_assets_serve_the_media_and_status_icons() {
        for icon in [
            concept(Concept::Audio),
            concept(Concept::MediaModels),
            concept(Concept::Model),
            concept(Concept::PermissionAuto),
            concept(Concept::PermissionFull),
            concept(Concept::Generate),
            concept(Concept::Compare),
            concept(Concept::Video),
            status(StatusTone::Running),
            IconName::Ban,
            IconName::ImageOff,
            IconName::Music,
            IconName::Repeat,
            IconName::Volume2,
            IconName::VolumeX,
        ] {
            let path = icon.path();
            assert!(
                matches!(AppAssets.load(&path), Ok(Some(bytes)) if !bytes.is_empty()),
                "{path}"
            );
        }
    }

    #[test]
    fn app_assets_serve_the_panel_and_inspector_icons() {
        for icon in [
            concept(Concept::Sidebar),
            concept(Concept::LeftPanel),
            concept(Concept::RightPanel),
            concept(Concept::Inspector),
            concept(Concept::ZoomIn),
            concept(Concept::ZoomOut),
            concept(Concept::Tasks),
            concept(Concept::Language),
            concept(Concept::History),
            concept(Concept::Fork),
            concept(Concept::Back),
            concept(Concept::Forward),
        ] {
            let path = icon.path();
            assert!(
                matches!(AppAssets.load(&path), Ok(Some(bytes)) if !bytes.is_empty()),
                "{path}"
            );
        }
    }

    #[test]
    fn app_assets_serve_every_concept_icon() {
        for concept_value in [
            Concept::Home,
            Concept::Projects,
            Concept::Folder,
            Concept::FolderOpen,
            Concept::Canvas,
            Concept::Document,
            Concept::AssetLibrary,
            Concept::Image,
            Concept::Video,
            Concept::Audio,
            Concept::Scene,
            Concept::Group,
            Concept::Assistant,
            Concept::Model,
            Concept::PermissionAuto,
            Concept::PermissionFull,
            Concept::MediaModels,
            Concept::Generate,
            Concept::Thinking,
            Concept::Plugins,
            Concept::Connector,
            Concept::Disconnect,
            Concept::Settings,
            Concept::GeneralSettings,
            Concept::Run,
            Concept::Stop,
            Concept::Pause,
            Concept::Compare,
            Concept::Add,
            Concept::Minus,
            Concept::Delete,
            Concept::Close,
            Concept::More,
            Concept::Search,
            Concept::Undo,
            Concept::Redo,
            Concept::Retry,
            Concept::Copy,
            Concept::Copied,
            Concept::Paste,
            Concept::SelectAll,
            Concept::Expand,
            Concept::Preview,
            Concept::Attachment,
            Concept::Share,
            Concept::Reveal,
            Concept::Terminal,
            Concept::Logs,
            Concept::Appearance,
            Concept::Personalization,
            Concept::About,
            Concept::Sidebar,
            Concept::LeftPanel,
            Concept::RightPanel,
            Concept::Inspector,
            Concept::Focus,
            Concept::AutoArrange,
            Concept::SnapToGrid,
            Concept::ZoomIn,
            Concept::ZoomOut,
            Concept::EnterFullscreen,
            Concept::ExitFullscreen,
            Concept::Tasks,
            Concept::Language,
            Concept::History,
            Concept::Fork,
            Concept::Back,
            Concept::Forward,
            Concept::Edit,
            Concept::Collapse,
            Concept::NewFile,
            Concept::NewFolder,
            Concept::ShowHidden,
            Concept::Entity,
            Concept::Checkpoint,
            Concept::Restore,
            Concept::Branch,
            Concept::Character,
            Concept::Location,
            Concept::Prop,
            Concept::Style,
            Concept::Voice,
            Concept::Selected,
            Concept::Unselected,
            Concept::Repeat,
            Concept::VolumeOn,
            Concept::VolumeMuted,
            Concept::SortAscending,
        ] {
            let path = concept(concept_value).path();
            assert!(
                matches!(AppAssets.load(&path), Ok(Some(bytes)) if !bytes.is_empty()),
                "{concept_value:?} asset missing at {path}"
            );
        }
    }
}
