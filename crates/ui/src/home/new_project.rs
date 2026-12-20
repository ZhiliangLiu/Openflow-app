use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::Size as GeometrySize;
use gpui_kit::base::{TestSupportExt as _, TestTextExt as _, h_flex, v_flex};
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IndexPath, Sizable, Size, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::status;
use crate::design::toast::Toast;
use crate::design::{
    Disclosure, Field, FieldRow, InlineAlert, InputField, SegmentedControl, SegmentedItem,
    SelectField, StatusTone, Surface, SurfaceVariant, TextareaField, action_button, typography,
};
use crate::settings::{SettingsChoice, choice_select, is_select_confirm};
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, AppStateEvent, ErrorCenter};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FolderPick {
    Selected(PathBuf),
    Cancelled,
    Failed,
}

pub(crate) async fn pick_folder(prompt: SharedString, cx: &mut AsyncApp) -> FolderPick {
    let receiver = cx.update(|cx| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        })
    });
    match receiver.await {
        Ok(Ok(Some(paths))) => paths
            .into_iter()
            .next()
            .map(FolderPick::Selected)
            .unwrap_or(FolderPick::Cancelled),
        Ok(Ok(None)) => FolderPick::Cancelled,
        Ok(Err(_)) => {
            logging::warn!("folder picker failed to open");
            FolderPick::Failed
        }
        Err(_) => {
            logging::warn!("folder picker channel closed");
            FolderPick::Failed
        }
    }
}

pub(crate) fn surface_picker_failure(cx: &mut AsyncApp) {
    let message = t!("projects.new.picker_error").into_owned();
    cx.update(|cx| {
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
            logging::warn!("folder picker error had no active window");
            return;
        };
        if let Err(error) = window.update(cx, |_, window, cx| {
            Toast::error(message).push(window, cx);
        }) {
            logging::warn!(reason = %error, "folder picker error toast failed");
        }
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationPresets {
    aspect_ratio: String,
    resolution: String,
    fps: u32,
    language: String,
}

impl CreationPresets {
    pub fn for_locale(locale: &str) -> Self {
        let language = if locale.to_ascii_lowercase().starts_with("zh") {
            "zh-CN"
        } else {
            "en"
        };
        Self {
            aspect_ratio: "16:9".to_owned(),
            resolution: "1080p".to_owned(),
            fps: 24,
            language: language.to_owned(),
        }
    }

    pub fn aspect_ratio(&self) -> &str {
        &self.aspect_ratio
    }

    pub fn resolution(&self) -> &str {
        &self.resolution
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }

    pub fn creative_defaults(&self) -> Option<app::CreativeDefaults> {
        app::CreativeDefaults::new(
            &self.aspect_ratio,
            &self.resolution,
            self.fps,
            &self.language,
        )
        .ok()
    }
}

const LANGUAGE_CHOICES: [&str; 4] = ["zh-CN", "en", "ja", "ko"];
const SCROLL_CUE_FADE_BANDS: usize = 6;

fn language_choice_index(language: &str) -> usize {
    LANGUAGE_CHOICES
        .iter()
        .position(|code| *code == language)
        .unwrap_or(LANGUAGE_CHOICES.len())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreationIssue {
    NameRequired,
    AspectRatio,
    Resolution,
    FrameRate,
    Language,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreationDraft {
    name: String,
    description: Option<String>,
    presets: CreationPresets,
    model_pairs: Vec<(app::ModelTask, String, String)>,
}

impl CreationDraft {
    pub fn new(name: impl Into<String>, presets: CreationPresets) -> Self {
        Self {
            name: name.into(),
            description: None,
            presets,
            model_pairs: Vec::new(),
        }
    }

    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    pub fn with_model_pair(
        mut self,
        task: app::ModelTask,
        provider: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        self.model_pairs.push((task, provider.into(), model.into()));
        self
    }

    pub fn validate(&self) -> Vec<CreationIssue> {
        let mut issues = Vec::new();
        if self.name.trim().is_empty() {
            issues.push(CreationIssue::NameRequired);
        }
        if let Err(error) = app::CreativeDefaults::new(
            &self.presets.aspect_ratio,
            &self.presets.resolution,
            self.presets.fps,
            &self.presets.language,
        ) {
            let issue = match error.field() {
                "creative_defaults.aspect_ratio" => Some(CreationIssue::AspectRatio),
                "creative_defaults.resolution" => Some(CreationIssue::Resolution),
                "creative_defaults.fps" => Some(CreationIssue::FrameRate),
                "creative_defaults.language" => Some(CreationIssue::Language),
                _ => None,
            };
            if let Some(issue) = issue {
                issues.push(issue);
            }
        }
        issues
    }

    fn model_edits(&self) -> Vec<app::ManifestEdit> {
        let mut edits = Vec::new();
        for (task, provider, model) in &self.model_pairs {
            if provider.trim().is_empty() || model.trim().is_empty() {
                continue;
            }
            edits.push(app::ManifestEdit::new(
                app::ManifestField::Provider(*task),
                app::ManifestValue::Text(provider.trim().to_owned()),
            ));
            edits.push(app::ManifestEdit::new(
                app::ManifestField::Model(*task),
                app::ManifestValue::Text(model.trim().to_owned()),
            ));
        }
        edits
    }
}

pub(crate) type OpenProjectCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Debug)]
pub(crate) enum ProjectOpenFailure {
    IdentityConflict(Vec<PathBuf>),
    Legacy(app::LegacyProjectInspection),
    Error(app::AppError),
}

pub(crate) async fn open_project_request(
    handle: &app::AppHandle,
    directory: PathBuf,
) -> Result<(), ProjectOpenFailure> {
    match handle
        .open_semantic_project(app::ProjectLocation::new(directory.clone()))
        .await
    {
        Ok(_) => Ok(()),
        Err(error) if error.code().as_str() == "app.project_identity_conflict" => {
            let conflicts = handle
                .project_identity_conflicts(&directory)
                .await
                .unwrap_or_default();
            Err(ProjectOpenFailure::IdentityConflict(conflicts))
        }
        Err(error) if error.code().as_str() == "project_model.legacy_project" => {
            match handle.inspect_legacy_project(&directory).await {
                Ok(Some(inspection)) => Err(ProjectOpenFailure::Legacy(inspection)),
                Ok(None) | Err(_) => Err(ProjectOpenFailure::Error(error)),
            }
        }
        Err(error) => Err(ProjectOpenFailure::Error(error)),
    }
}

pub(crate) async fn open_project_with_prompts(
    app_state: Entity<AppState>,
    directory: PathBuf,
    on_opened: OpenProjectCallback,
    cx: &mut AsyncApp,
) {
    let handle = cx.update(|cx| app_state.read(cx).handle().clone());
    match open_project_request(&handle, directory.clone()).await {
        Ok(()) => open_in_active_window(cx, &on_opened),
        Err(ProjectOpenFailure::IdentityConflict(conflicts)) => {
            present_in_active_window(cx, move |window, cx| {
                show_identity_conflict_dialog(
                    app_state, directory, conflicts, on_opened, window, cx,
                );
            });
        }
        Err(ProjectOpenFailure::Legacy(inspection)) => {
            present_in_active_window(cx, move |window, cx| {
                show_legacy_migration_dialog(app_state, inspection, on_opened, window, cx);
            });
        }
        Err(ProjectOpenFailure::Error(error)) => {
            cx.update(|cx| ErrorCenter::report("projects.open", error, cx));
        }
    }
}

fn present_in_active_window(cx: &mut AsyncApp, present: impl FnOnce(&mut Window, &mut App)) {
    cx.update(|cx| {
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
            logging::warn!("project dialog had no active window");
            return;
        };
        if let Err(error) = window.update(cx, |_, window, cx| present(window, cx)) {
            logging::warn!(reason = ?error, "project dialog failed");
        }
    });
}

pub(crate) fn show_identity_conflict_dialog(
    app_state: Entity<AppState>,
    directory: PathBuf,
    conflicts: Vec<PathBuf>,
    on_opened: OpenProjectCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = app_state.read(cx).handle().clone();
    let original = conflicts.first().cloned();
    let body = original
        .as_ref()
        .map(|original| {
            t!(
                "projects.identity.body",
                current = directory.display().to_string(),
                original = original.display().to_string()
            )
            .into_owned()
        })
        .unwrap_or_else(|| t!("projects.identity.body_unknown").into_owned());
    let relocate_handle = handle.clone();
    let relocate_directory = directory.clone();
    let relocate_original = original.clone();
    let relocate_opened = on_opened.clone();
    let copy_handle = handle.clone();
    let copy_directory = directory.clone();
    let copy_opened = on_opened.clone();
    let show_relocate = original.is_some();
    window.open_app_dialog(cx, move |_, cx| {
        let copy_handle = copy_handle.clone();
        let copy_directory = copy_directory.clone();
        let copy_opened = copy_opened.clone();
        let mut actions = DialogActions::new()
            .cancel(t!("shell.action.cancel"))
            .primary(t!("projects.identity.open_copy"));
        if show_relocate {
            let relocate_handle = relocate_handle.clone();
            let relocate_directory = relocate_directory.clone();
            let relocate_original = relocate_original.clone();
            let relocate_opened = relocate_opened.clone();
            actions = actions.leading(
                action_button("project-identity-relocate", true, cx)
                    .label(t!("projects.identity.relocate"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let handle = relocate_handle.clone();
                        let directory = relocate_directory.clone();
                        let original = relocate_original.clone();
                        let on_opened = relocate_opened.clone();
                        let task = cx.spawn(async move |cx| {
                            let Some(original) = original else {
                                return;
                            };
                            let result = handle
                                .relocate_semantic_project(
                                    &original,
                                    app::ProjectLocation::new(directory),
                                )
                                .await;
                            match result {
                                Ok(_) => open_in_active_window(cx, &on_opened),
                                Err(error) => cx.update(|cx| {
                                    ErrorCenter::report("projects.open", error, cx);
                                }),
                            }
                        });
                        task.detach();
                    }),
            );
        }
        AppDialog::new("project-identity-conflict")
            .variant(DialogVariant::Form)
            .size(DialogSize::Medium)
            .title(t!("projects.identity.title"))
            .subtitle(body.clone())
            .actions(actions)
            .on_confirm(move |_, window, cx| {
                window.close_dialog(cx);
                let handle = copy_handle.clone();
                let directory = copy_directory.clone();
                let on_opened = copy_opened.clone();
                let task = cx.spawn(async move |cx| {
                    match handle
                        .open_semantic_project_as_copy(app::ProjectLocation::new(directory))
                        .await
                    {
                        Ok(_) => open_in_active_window(cx, &on_opened),
                        Err(error) => cx.update(|cx| {
                            ErrorCenter::report("projects.open", error, cx);
                        }),
                    }
                });
                task.detach();
                false
            })
    });
}

fn open_in_active_window(cx: &mut AsyncApp, on_opened: &OpenProjectCallback) {
    cx.update(|cx| {
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
            return;
        };
        let on_opened = on_opened.clone();
        if let Err(error) = window.update(cx, |_, window, cx| on_opened(window, cx)) {
            logging::warn!(reason = ?error, "open project callback failed");
        }
    });
}

pub(crate) fn show_legacy_migration_dialog(
    app_state: Entity<AppState>,
    inspection: app::LegacyProjectInspection,
    on_started: OpenProjectCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = app_state.read(cx).handle().clone();
    let source = inspection.directory().to_path_buf();
    let folder = source
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| source.display().to_string());
    let body = if inspection.scan_incomplete() {
        t!("projects.legacy.body_incomplete", folder = folder).into_owned()
    } else {
        t!(
            "projects.legacy.body",
            folder = folder,
            canvases = crate::format::integer(inspection.canvas_count() as i64)
        )
        .into_owned()
    };
    window.open_app_dialog(cx, move |_, _cx| {
        let app_state = app_state.clone();
        let handle = handle.clone();
        let source = source.clone();
        let on_started = on_started.clone();
        AppDialog::new("project-legacy-migration")
            .variant(DialogVariant::Confirm)
            .size(DialogSize::Medium)
            .title(t!("projects.legacy.title"))
            .subtitle(body.clone())
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(t!("projects.legacy.start")),
            )
            .on_confirm(move |_, window, cx| {
                let window_handle = window.window_handle();
                window.close_dialog(cx);
                let app_state = app_state.clone();
                let handle = handle.clone();
                let source = source.clone();
                let on_started = on_started.clone();
                let task = cx.spawn(async move |cx| {
                    let prompt = t!("projects.legacy.target_prompt").into_owned();
                    let Some(target) = pick_migration_target(prompt, cx).await else {
                        return;
                    };
                    let started = handle.start_legacy_migration(&source, &target).await;
                    let (project, session, task) = match started {
                        Ok(migration) => migration.into_parts(),
                        Err(error) => {
                            cx.update(|cx| ErrorCenter::report("projects.migration", error, cx));
                            return;
                        }
                    };
                    drop(project);
                    let session_file = session.file().clone();
                    open_in_active_window(cx, &on_started);
                    app_state.update(cx, |state, cx| {
                        state.open_agent_session(session_file, cx);
                    });
                    match task.result().await {
                        Ok(outcome) => {
                            cx.update(|cx| {
                                if let Err(error) = window_handle.update(cx, |_, window, cx| {
                                    show_legacy_migration_result_dialog(
                                        app_state.clone(),
                                        outcome,
                                        window,
                                        cx,
                                    );
                                }) {
                                    logging::warn!(
                                        reason = ?error,
                                        "migration result dialog failed"
                                    );
                                }
                            });
                        }
                        Err(error) => {
                            cx.update(|cx| ErrorCenter::report("projects.migration", error, cx));
                        }
                    }
                });
                task.detach();
                false
            })
    });
}

async fn pick_migration_target(prompt: String, cx: &mut AsyncApp) -> Option<PathBuf> {
    match pick_folder(SharedString::from(prompt), cx).await {
        FolderPick::Selected(path) => Some(path),
        FolderPick::Cancelled => None,
        FolderPick::Failed => {
            surface_picker_failure(cx);
            None
        }
    }
}

pub(crate) fn show_legacy_migration_result_dialog(
    app_state: Entity<AppState>,
    outcome: app::LegacyMigrationOutcome,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = app_state.read(cx).handle().clone();
    let validation = outcome.validation();
    let clean = validation.is_clean();
    let has_omissions = validation.has_omissions();
    let diagnostics = validation.diagnostics().to_vec();
    let unresolved_media = validation.unresolved_media().to_vec();
    let omissions = validation.omissions().to_vec();
    let body = if !clean {
        t!(
            "projects.legacy.result_incomplete",
            diagnostics = crate::format::integer(diagnostics.len() as i64),
            media = crate::format::integer(unresolved_media.len() as i64)
        )
        .into_owned()
    } else if has_omissions {
        t!(
            "projects.legacy.result_omissions",
            omissions = crate::format::integer(omissions.len() as i64)
        )
        .into_owned()
    } else {
        t!("projects.legacy.result_clean").into_owned()
    };
    let project_name = outcome.project().name().to_owned();
    let directory = outcome.project().directory().display().to_string();
    let status_key = if clean && !has_omissions {
        "projects.legacy.result_complete"
    } else {
        "projects.legacy.result_needs_review"
    };
    let status_label: SharedString = t!(status_key).into_owned().into();
    let status_tone = if clean && !has_omissions {
        StatusTone::Success
    } else {
        StatusTone::Warning
    };
    let adoptions = outcome.adoptions().to_vec();
    let report = outcome.report().map(report_excerpt).unwrap_or_default();
    let content = cx.new(|_| MigrationResultContent {
        project_name,
        directory,
        status_label,
        status_tone,
        diagnostics,
        unresolved_media,
        omissions,
        adoptions,
        report,
        report_expanded: false,
    });
    let finish_outcome = outcome.clone();
    let confirm_omissions = has_omissions;
    window.open_app_dialog(cx, move |_, _cx| {
        let handle = handle.clone();
        let content = content.clone();
        let finish_outcome = finish_outcome.clone();
        AppDialog::new("project-legacy-migration-result")
            .variant(DialogVariant::Confirm)
            .size(DialogSize::Medium)
            .title(t!("projects.legacy.result_title"))
            .subtitle(body.clone())
            .child(content)
            .actions(
                DialogActions::new()
                    .cancel(t!("projects.legacy.keep_editing"))
                    .primary(if has_omissions && clean {
                        t!("projects.legacy.finish_with_issues")
                    } else {
                        t!("projects.legacy.finish")
                    })
                    .primary_disabled(!clean),
            )
            .on_confirm(move |_, window, cx| {
                window.close_dialog(cx);
                let handle = handle.clone();
                let outcome = finish_outcome.clone();
                let task = cx.spawn(async move |cx| {
                    if let Err(error) = handle
                        .complete_legacy_migration(&outcome, confirm_omissions)
                        .await
                    {
                        cx.update(|cx| ErrorCenter::report("projects.migration", error, cx));
                    }
                });
                task.detach();
                false
            })
    });
}

struct MigrationResultContent {
    project_name: String,
    directory: String,
    status_label: SharedString,
    status_tone: StatusTone,
    diagnostics: Vec<app::LegacyMigrationDiagnostic>,
    unresolved_media: Vec<String>,
    omissions: Vec<app::LegacyMigrationDiagnostic>,
    adoptions: Vec<app::LegacyMigrationAdoption>,
    report: String,
    report_expanded: bool,
}

impl Render for MigrationResultContent {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let style = &theme.style;
        let size = style.default_size;
        let section_gap = style.space.control_gap;
        let item_gap = style.space.field_detail_gap;
        let status_icon = status(self.status_tone);
        let status_color = self.status_tone.color(&theme);
        let project_path = crate::format::middle_ellipsis(&self.directory, 46);
        let project_path_tooltip = self.directory.clone();
        let report_for_disclosure = self.report.clone();
        let header = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(style.space.control_gap)
            .child(
                Icon::new(status_icon)
                    .with_size(Size::Size(style.size_metrics(size).icon))
                    .text_color(status_color),
            )
            .child(
                typography(div(), TypographyRole::PanelTitle, size, cx)
                    .child(self.status_label.clone())
                    .test_text(self.status_label.clone()),
            );
        let project_surface = Surface::new()
            .variant(SurfaceVariant::Inset)
            .padding(style.space.control_gap)
            .w_full()
            .min_w_0()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(item_gap)
                    .child(
                        typography(div(), TypographyRole::FieldLabel, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!("projects.legacy.result_new_project").into_owned()),
                    )
                    .child(
                        typography(div(), TypographyRole::Control, size, cx)
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.project_name.clone())
                            .test_text(self.project_name.clone()),
                    )
                    .child(
                        div()
                            .id("migration-project-path")
                            .test_support()
                            .w_full()
                            .min_w_0()
                            .tooltip(move |window, cx| {
                                Tooltip::new(project_path_tooltip.clone()).build(window, cx)
                            })
                            .child(
                                typography(
                                    div().w_full().min_w_0().truncate(),
                                    TypographyRole::Code,
                                    size,
                                    cx,
                                )
                                .text_color(theme.colors.text.secondary)
                                .child(project_path),
                            ),
                    ),
            );
        let diagnostics_section = (!self.diagnostics.is_empty()).then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(item_gap)
                .child(
                    typography(div(), TypographyRole::FieldLabel, size, cx)
                        .id("migration-issues-title")
                        .text_color(theme.colors.text.primary)
                        .child(t!("projects.legacy.issues_title").into_owned()),
                )
                .children(self.diagnostics.iter().map(|diagnostic| {
                    div()
                        .id(SharedString::from(format!(
                            "migration-issue-{}-{}",
                            diagnostic.path(),
                            diagnostic.code()
                        )))
                        .min_w_0()
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(migration_issue_line(diagnostic)),
                        )
                }))
        });
        let media_section = (!self.unresolved_media.is_empty()).then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(item_gap)
                .child(
                    typography(div(), TypographyRole::FieldLabel, size, cx)
                        .id("migration-media-title")
                        .text_color(theme.colors.text.primary)
                        .child(t!("projects.legacy.media_title").into_owned()),
                )
                .children(self.unresolved_media.iter().map(|media| {
                    div()
                        .id(SharedString::from(format!("migration-media-{media}")))
                        .min_w_0()
                        .child(
                            typography(div(), TypographyRole::Code, size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(media.clone()),
                        )
                }))
        });
        let omissions_section = (!self.omissions.is_empty()).then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(item_gap)
                .child(
                    typography(div(), TypographyRole::FieldLabel, size, cx)
                        .id("migration-omissions-title")
                        .text_color(theme.colors.text.primary)
                        .child(t!("projects.legacy.omissions_title").into_owned()),
                )
                .children(self.omissions.iter().map(|omission| {
                    div()
                        .id(SharedString::from(format!(
                            "migration-omission-{}-{}",
                            omission.path(),
                            omission.code()
                        )))
                        .min_w_0()
                        .child(
                            typography(div(), TypographyRole::Caption, size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(migration_issue_line(omission)),
                        )
                }))
        });
        let adoptions_section = (!self.adoptions.is_empty()).then(|| {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(item_gap)
                .child(
                    typography(div(), TypographyRole::FieldLabel, size, cx)
                        .id("migration-adoptions-title")
                        .text_color(theme.colors.text.primary)
                        .child(t!("projects.legacy.adoptions_title").into_owned())
                        .test_text(t!("projects.legacy.adoptions_title").into_owned()),
                )
                .child(
                    Surface::new()
                        .variant(SurfaceVariant::Inset)
                        .padding(style.space.control_gap)
                        .w_full()
                        .min_w_0()
                        .child(v_flex().w_full().min_w_0().gap(section_gap).children(
                            self.adoptions.iter().map(|adoption| {
                                let source = adoption.source().to_owned();
                                let source_display = crate::format::middle_ellipsis(&source, 40);
                                let source_tooltip = source.clone();
                                div()
                                    .id(SharedString::from(format!(
                                        "migration-adoption-{}",
                                        adoption.node()
                                    )))
                                    .w_full()
                                    .min_w_0()
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .min_w_0()
                                            .gap(item_gap)
                                            .child(
                                                typography(
                                                    div(),
                                                    TypographyRole::Control,
                                                    size,
                                                    cx,
                                                )
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(adoption.node().to_owned()),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .min_w_0()
                                                    .items_center()
                                                    .gap(item_gap)
                                                    .child(
                                                        typography(
                                                            div(),
                                                            TypographyRole::Caption,
                                                            size,
                                                            cx,
                                                        )
                                                        .flex_shrink_0()
                                                        .text_color(theme.colors.text.muted)
                                                        .child(
                                                            t!("projects.legacy.source_from")
                                                                .into_owned(),
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "migration-adoption-path-{}",
                                                                adoption.node()
                                                            )))
                                                            .flex_1()
                                                            .min_w_0()
                                                            .tooltip(move |window, cx| {
                                                                Tooltip::new(source_tooltip.clone())
                                                                    .build(window, cx)
                                                            })
                                                            .child(
                                                                typography(
                                                                    div()
                                                                        .w_full()
                                                                        .min_w_0()
                                                                        .truncate(),
                                                                    TypographyRole::Code,
                                                                    size,
                                                                    cx,
                                                                )
                                                                .text_color(
                                                                    theme.colors.text.secondary,
                                                                )
                                                                .child(source_display),
                                                            ),
                                                    ),
                                            ),
                                    )
                            }),
                        )),
                )
        });
        let report_disclosure = if report_for_disclosure.is_empty() {
            None
        } else {
            Some(
                Disclosure::new("migration-report")
                    .expanded(self.report_expanded)
                    .summary(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!("projects.legacy.raw_report").into_owned())
                            .test_text(t!("projects.legacy.raw_report").into_owned()),
                    )
                    .on_change(cx.listener(|this, expanded, _, cx| {
                        this.report_expanded = *expanded;
                        cx.notify();
                    }))
                    .child(
                        typography(div().whitespace_normal(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.muted)
                            .child(report_for_disclosure),
                    ),
            )
        };
        v_flex()
            .w_full()
            .min_w_0()
            .gap(style.space.section_gap)
            .child(header)
            .child(project_surface)
            .children(diagnostics_section)
            .children(media_section)
            .children(omissions_section)
            .children(adoptions_section)
            .children(report_disclosure)
    }
}

fn migration_issue_line(diagnostic: &app::LegacyMigrationDiagnostic) -> SharedString {
    let message = crate::i18n::localize_code(diagnostic.code(), &serde_json::Map::new());
    if diagnostic.path().is_empty() {
        message.into()
    } else {
        format!("{}: {}", diagnostic.path(), message).into()
    }
}

fn report_excerpt(report: &str) -> String {
    let mut excerpt = String::new();
    for character in report.chars() {
        if excerpt.len().saturating_add(character.len_utf8()) > 2000 {
            excerpt.push('…');
            break;
        }
        excerpt.push(character);
    }
    excerpt
}

pub fn show_new_project_dialog(
    initial_prompt: Option<String>,
    app_state: Entity<AppState>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<NewProjectDialog> {
    let dialog = cx.new(|cx| NewProjectDialog::new(initial_prompt, app_state, window, cx));
    dialog.update(cx, |dialog, cx| dialog.load_models(window, cx));
    let initial_draft = dialog.read(cx).draft(cx);
    let initial_prompt = dialog.read(cx).prompt.read(cx).value();
    let content = dialog.clone();
    let body_scroll = dialog.read(cx).body_scroll.clone();
    window.open_app_dialog(cx, move |_, cx| {
        let (can_submit, label, is_dirty, reason) = {
            let dialog = content.read(cx);
            let is_dirty = dialog.directory.is_some()
                || dialog.prompt.read(cx).value() != initial_prompt
                || dialog.draft(cx) != initial_draft;
            (
                dialog.can_submit(cx),
                dialog.submit_label(cx),
                is_dirty,
                dialog.disabled_reason(cx),
            )
        };
        let submit = content.clone();
        AppDialog::new("new-project")
            .variant(DialogVariant::Form)
            .size(DialogSize::Medium)
            .body_scroll(body_scroll.clone())
            .dirty(is_dirty)
            .title(t!("projects.new.title"))
            .actions(
                DialogActions::new()
                    .cancel(t!("shell.action.cancel"))
                    .primary(label)
                    .primary_disabled(!can_submit)
                    .primary_disabled_reason(reason),
            )
            .child(content.clone())
            .on_confirm(move |_, window, cx| {
                submit.update(cx, |dialog, cx| dialog.submit(window, cx));
                false
            })
    });
    dialog
}

pub fn pick_and_open_project<T: EventEmitter<Navigate>>(
    app_state: &Entity<AppState>,
    cx: &mut Context<T>,
) {
    let prompt = t!("projects.action.open").into_owned();
    let app_state = app_state.clone();
    cx.spawn(async move |this, cx| {
        let folder = match pick_folder(SharedString::from(prompt), cx).await {
            FolderPick::Selected(folder) => folder,
            FolderPick::Cancelled => return,
            FolderPick::Failed => {
                surface_picker_failure(cx);
                return;
            }
        };
        let navigate = this.clone();
        let on_opened: OpenProjectCallback = Rc::new(move |_: &mut Window, cx: &mut App| {
            if let Some(this) = navigate.upgrade() {
                this.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
            }
        });
        open_project_with_prompts(app_state, folder, on_opened, cx).await;
    })
    .detach();
}

async fn send_pending_message(
    handle: &app::AppHandle,
    message: app::PendingAgentMessage,
) -> Result<(), app::AppError> {
    let session = handle.open_agent_session(None).await?;
    let user_message = app::UserMessage::new(message.content().to_owned())
        .with_attachments(message.attachments().to_vec());
    let request = app::AgentMessage::new(
        session,
        user_message,
        app::RunOptions {
            delivery: None,
            selection: None,
        },
    );
    handle.send_agent_message(request).await?;
    Ok(())
}

fn directory_problem(status: &app::ProjectDirectoryStatus) -> Option<SharedString> {
    if !status.exists() {
        Some(t!("projects.new.folder_missing").into())
    } else if !status.is_writable() {
        Some(t!("projects.new.folder_read_only").into())
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubmissionAction {
    Blocked,
    Create { prompt: bool },
    Open,
}

pub(crate) fn submission_action(
    has_directory: bool,
    status: Option<(bool, bool, bool)>,
    checking: bool,
    submitting: bool,
    prompt_nonempty: bool,
) -> SubmissionAction {
    if submitting || checking || !has_directory {
        return SubmissionAction::Blocked;
    }
    let Some((exists, writable, empty)) = status else {
        return SubmissionAction::Blocked;
    };
    if !exists || !writable {
        return SubmissionAction::Blocked;
    }
    if empty {
        SubmissionAction::Create {
            prompt: prompt_nonempty,
        }
    } else {
        SubmissionAction::Open
    }
}

pub struct NewProjectDialog {
    app_state: Entity<AppState>,
    name: Entity<InputState>,
    description: Entity<InputState>,
    path: Entity<InputState>,
    prompt: Entity<TextareaState>,
    language: Entity<InputState>,
    language_select: Entity<SelectState<Vec<SettingsChoice<Option<String>>>>>,
    language_custom: bool,
    aspect_ratio: String,
    resolution: String,
    fps: u32,
    model_pairs: Vec<ModelChoiceInputs>,
    models_generation: u64,
    models_expanded: bool,
    directory: Option<PathBuf>,
    status: Option<app::ProjectDirectoryStatus>,
    checking: bool,
    submitting: bool,
    error: Option<app::AppError>,
    validation_error: Option<SharedString>,
    picker_failed: bool,
    body_scroll: ScrollHandle,
    _input_subscriptions: Vec<Subscription>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelChoice {
    provider: String,
    model: String,
}

impl ModelChoice {
    fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
        }
    }
}

struct ModelChoiceInputs {
    task: app::ModelTask,
    select: Entity<SelectState<Vec<SettingsChoice<Option<ModelChoice>>>>>,
    loading: bool,
    configured: bool,
}

impl EventEmitter<Navigate> for NewProjectDialog {}

impl NewProjectDialog {
    fn new(
        initial_prompt: Option<String>,
        app_state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let presets = CreationPresets::for_locale(rust_i18n::locale().as_ref());
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("projects.new.name_placeholder").into_owned())
        });
        let description = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("projects.new.description_placeholder").into_owned())
        });
        let path = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("projects.new.folder_example").into_owned())
        });
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("projects.new.prompt_placeholder").into_owned())
        });
        let language = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(presets.language.clone())
                .placeholder(t!("projects.new.language_placeholder").into_owned())
        });
        let language_choices = vec![
            SettingsChoice::new(
                t!("projects.new.language_option_zh_cn"),
                Some("zh-CN".to_owned()),
            ),
            SettingsChoice::new(t!("projects.new.language_option_en"), Some("en".to_owned())),
            SettingsChoice::new(t!("projects.new.language_option_ja"), Some("ja".to_owned())),
            SettingsChoice::new(t!("projects.new.language_option_ko"), Some("ko".to_owned())),
            SettingsChoice::new(t!("projects.new.language_custom"), None),
        ];
        let language_selected = language_choice_index(&presets.language);
        let language_custom = language_selected >= LANGUAGE_CHOICES.len();
        let language_select: Entity<SelectState<Vec<SettingsChoice<Option<String>>>>> =
            choice_select(language_choices, Some(language_selected), window, cx);
        if let Some(prompt_text) = initial_prompt.filter(|text| !text.trim().is_empty()) {
            prompt.update(cx, |input, cx| input.set_value(prompt_text, window, cx));
        }
        let mut input_subscriptions = Vec::new();
        for subscription in [
            cx.observe_in(&name, window, |_, _, window, cx| {
                window.refresh();
                cx.notify();
            }),
            cx.observe_in(&description, window, |_, _, window, cx| {
                window.refresh();
                cx.notify();
            }),
            cx.observe_in(&language, window, |_, _, window, cx| {
                window.refresh();
                cx.notify();
            }),
            cx.observe_in(&prompt, window, |_, _, window, cx| {
                window.refresh();
                cx.notify();
            }),
        ] {
            input_subscriptions.push(subscription);
        }
        input_subscriptions.push(cx.subscribe_in(
            &language_select,
            window,
            |this, _, event: &SelectEvent<Vec<SettingsChoice<Option<String>>>>, window, cx| {
                let Some(value) = is_select_confirm(event) else {
                    return;
                };
                match value {
                    Some(code) => {
                        this.language_custom = false;
                        this.language.update(cx, |input, cx| {
                            input.set_value(code.clone(), window, cx);
                        });
                    }
                    None => {
                        this.language_custom = true;
                    }
                }
                this.validation_error = None;
                window.refresh();
                cx.notify();
            },
        ));
        let model_pairs = app::ModelTask::ALL
            .iter()
            .map(|task| {
                let select: Entity<SelectState<Vec<SettingsChoice<Option<ModelChoice>>>>> =
                    choice_select(
                        vec![SettingsChoice::new(t!("projects.new.model_not_set"), None)],
                        Some(0),
                        window,
                        cx,
                    );
                input_subscriptions.push(cx.subscribe_in(
                    &select,
                    window,
                    |_,
                     _,
                     _: &SelectEvent<Vec<SettingsChoice<Option<ModelChoice>>>>,
                     window,
                     cx| {
                        window.refresh();
                        cx.notify();
                    },
                ));
                ModelChoiceInputs {
                    task: *task,
                    select,
                    loading: true,
                    configured: false,
                }
            })
            .collect();
        input_subscriptions.push(cx.subscribe_in(
            &app_state,
            window,
            |this, _, event: &AppStateEvent, window, cx| match event {
                AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::SettingsChanged
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::SnapshotReplaced => this.load_models(window, cx),
                AppStateEvent::ProjectChanged
                | AppStateEvent::SessionOpenRequested
                | AppStateEvent::OpenGenerationNode
                | AppStateEvent::ProjectsListChanged
                | AppStateEvent::DocumentChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::UpdateChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginNodeStatusChanged { .. } => {}
            },
        ));
        Self {
            app_state,
            name,
            description,
            path,
            prompt,
            language,
            language_select,
            language_custom,
            aspect_ratio: presets.aspect_ratio,
            resolution: presets.resolution,
            fps: presets.fps,
            model_pairs,
            models_generation: 0,
            models_expanded: false,
            directory: None,
            status: None,
            checking: false,
            submitting: false,
            error: None,
            validation_error: None,
            picker_failed: false,
            body_scroll: ScrollHandle::new(),
            _input_subscriptions: input_subscriptions,
        }
    }

    fn draft(&self, cx: &App) -> CreationDraft {
        let description = self.description.read(cx).value().trim().to_owned();
        let mut draft = CreationDraft::new(
            self.name.read(cx).value().trim().to_owned(),
            CreationPresets {
                aspect_ratio: self.aspect_ratio.clone(),
                resolution: self.resolution.clone(),
                fps: self.fps,
                language: self.language.read(cx).value().trim().to_owned(),
            },
        );
        if !description.is_empty() {
            draft = draft.with_description(Some(description));
        }
        for pair in &self.model_pairs {
            let Some(choice) = pair
                .select
                .read(cx)
                .selected_value()
                .and_then(|value| value.as_ref())
                .cloned()
            else {
                continue;
            };
            draft = draft.with_model_pair(pair.task, choice.provider, choice.model);
        }
        draft
    }

    fn load_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.models_generation = self.models_generation.wrapping_add(1);
        let generation = self.models_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let text = handle.text_model_choices().await;
            let media = handle.media_provider_settings().await;
            if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                if dialog.models_generation != generation {
                    return;
                }
                dialog.apply_model_choices(text, media, window, cx);
            }) {
                logging::warn!(reason = ?error, "new project model choices update failed");
            }
        })
        .detach();
    }

    fn apply_model_choices(
        &mut self,
        text: Result<Vec<app::TextModelChoice>, app::AppError>,
        media: Result<app::MediaProviderSettings, app::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = match text {
            Ok(choices) => choices,
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "new project text model choices unavailable"
                );
                Vec::new()
            }
        };
        let media = match media {
            Ok(settings) => Some(settings.providers().to_vec()),
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "new project media model choices unavailable"
                );
                None
            }
        };
        for pair in &mut self.model_pairs {
            let previous_value = pair.select.read(cx).selected_value().cloned();
            let choices = task_model_choices(pair.task, &text, media.as_deref());
            let preserved_index = previous_value.and_then(|previous| {
                choices
                    .iter()
                    .position(|choice| choice.value() == &previous)
                    .map(|row| IndexPath::default().row(row))
            });
            pair.loading = false;
            pair.configured = choices.len() > 1;
            pair.select.update(cx, |state, cx| {
                state.set_items(choices, window, cx);
                if let Some(index) = preserved_index {
                    state.set_selected_index(Some(index), window, cx);
                }
            });
        }
        window.refresh();
        cx.notify();
    }

    fn submission(&self, prompt_nonempty: bool) -> SubmissionAction {
        submission_action(
            self.directory.is_some(),
            self.status
                .map(|status| (status.exists(), status.is_writable(), status.is_empty())),
            self.checking,
            self.submitting,
            prompt_nonempty,
        )
    }

    fn can_submit(&self, cx: &App) -> bool {
        match self.submission(false) {
            SubmissionAction::Blocked => false,
            SubmissionAction::Open => true,
            SubmissionAction::Create { .. } => self.draft(cx).validate().is_empty(),
        }
    }

    fn disabled_reason(&self, cx: &App) -> Option<SharedString> {
        if self.submitting {
            return Some(
                if self.status.as_ref().is_some_and(|status| status.is_empty()) {
                    t!("projects.new.creating").into()
                } else {
                    t!("projects.new.submitting").into()
                },
            );
        }
        if self.checking {
            return Some(t!("projects.new.checking").into());
        }
        if self.directory.is_none() || self.status.is_none() {
            return Some(t!("projects.new.select_to_create").into());
        }
        if let Some(problem) = self.status.as_ref().and_then(directory_problem) {
            return Some(problem);
        }
        let non_empty = self
            .status
            .as_ref()
            .is_some_and(|status| !status.is_empty());
        if non_empty {
            return None;
        }
        creation_issue_message(self.draft(cx).validate().first().copied())
    }

    fn submit_label(&self, cx: &App) -> SharedString {
        let prompt_empty = self.prompt.read(cx).value().trim().is_empty();
        let non_empty = self
            .status
            .as_ref()
            .is_some_and(|status| !status.is_empty());
        if non_empty && !prompt_empty {
            t!("projects.new.remove_prompt_open").into_owned().into()
        } else if non_empty {
            t!("projects.new.open_existing").into_owned().into()
        } else {
            t!("projects.new.create").into_owned().into()
        }
    }

    fn select_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking || self.submitting {
            return;
        }
        self.checking = true;
        self.error = None;
        self.picker_failed = false;
        window.refresh();
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        let prompt = t!("projects.new.choose_folder").into_owned();
        cx.spawn_in(window, async move |this, cx| {
            let pick = pick_folder(SharedString::from(prompt), cx).await;
            match pick {
                FolderPick::Cancelled => {
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.checking = false;
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                FolderPick::Failed => {
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.checking = false;
                        dialog.picker_failed = true;
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                FolderPick::Selected(path) => {
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.path.update(cx, |input, cx| {
                            input.set_value(path.display().to_string(), window, cx);
                        });
                        dialog.directory = None;
                        dialog.status = None;
                        dialog.error = None;
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                    let status = handle.check_project_directory(&path).await;
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.checking = false;
                        match status {
                            Ok(status) => {
                                dialog.path.update(cx, |input, cx| {
                                    input.set_value(path.display().to_string(), window, cx);
                                });
                                dialog.directory = Some(path);
                                dialog.status = Some(status);
                                dialog.error = None;
                            }
                            Err(error) => {
                                dialog.directory = None;
                                dialog.status = None;
                                dialog.error = Some(error);
                            }
                        }
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt_text = self.prompt.read(cx).value().trim().to_owned();
        let action = self.submission(!prompt_text.is_empty());
        let (creates, prompt_nonempty) = match action {
            SubmissionAction::Blocked => return,
            SubmissionAction::Create { prompt } => (true, prompt),
            SubmissionAction::Open => (false, false),
        };
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let draft = self.draft(cx);
        self.validation_error = None;
        if creates {
            let issues = draft.validate();
            if let Some(issue) = issues.first() {
                self.validation_error = creation_issue_message(Some(*issue));
                if self.validation_error.is_some() {
                    window.refresh();
                    cx.notify();
                    return;
                }
            }
        }
        let prompt = if prompt_nonempty {
            prompt_text
        } else {
            String::new()
        };
        let handle = self.app_state.read(cx).handle().clone();
        self.submitting = true;
        self.error = None;
        self.picker_failed = false;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            if creates {
                let Some(creative_defaults) = draft.presets.creative_defaults() else {
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.submitting = false;
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                    return;
                };
                let mut request =
                    app::NewSemanticProject::new(directory.clone(), draft.name.trim().to_owned())
                        .with_creative_defaults(creative_defaults);
                if let Some(description) = draft.description.clone() {
                    request = request.with_description(Some(description));
                }
                if !prompt.is_empty() {
                    request = request.with_message(app::PendingAgentMessage::new(prompt));
                }
                let result = handle.create_semantic_project(request).await;
                let created = result.is_ok();
                let mut model_defaults_error = None;
                if created {
                    let edits = draft.model_edits();
                    if !edits.is_empty() {
                        match (
                            app::WorkspacePath::parse(OPENFLOW_MANIFEST),
                            handle.project_epoch(),
                        ) {
                            (Ok(manifest_path), Ok(epoch)) => {
                                match handle.semantic_source_revision(&manifest_path) {
                                    Ok(Some(revision)) => {
                                        let transaction = app::ProjectTransaction::new(epoch)
                                            .with_patch(app::ProjectPatch::manifest(
                                                revision, edits,
                                            ));
                                        if let Err(error) = handle
                                            .commit_project_edit(transaction, Default::default())
                                            .await
                                        {
                                            logging::warn!(
                                                error.code = %error.code(),
                                                "new project model defaults were not written"
                                            );
                                            model_defaults_error = Some(error);
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(error) => {
                                        logging::warn!(
                                            error.code = %error.code(),
                                            "new project manifest revision unavailable"
                                        );
                                        model_defaults_error = Some(error);
                                    }
                                }
                            }
                            (_, Err(error)) => {
                                logging::warn!(
                                    error.code = %error.code(),
                                    "new project epoch unavailable for model defaults"
                                );
                                model_defaults_error = Some(error);
                            }
                            (Err(_), Ok(_)) => {}
                        }
                    }
                }
                if let Some(error) = model_defaults_error {
                    if let Err(update_error) = cx.update(|_, cx| {
                        ErrorCenter::report("home.new_project", error, cx);
                    }) {
                        logging::warn!(
                            reason = %update_error,
                            "new project model defaults error report failed"
                        );
                    }
                }
                if let Err(error) = this.update_in(cx, |dialog, window, cx| match result {
                    Ok(_) => {
                        cx.emit(Navigate(Route::Workspace));
                        window.close_dialog(cx);
                    }
                    Err(error) => {
                        dialog.submitting = false;
                        dialog.error = Some(error);
                        window.refresh();
                        cx.notify();
                    }
                }) {
                    logging::warn!(reason = %error, "new project dialog update failed");
                }
                if created
                    && let Some(message) = handle.take_pending_agent_message()
                    && let Err(error) = send_pending_message(&handle, message).await
                    && let Err(window_error) =
                        cx.update(|_, cx| ErrorCenter::report("projects.new", error, cx))
                {
                    logging::warn!(reason = %window_error, "pending message error report failed");
                }
                return;
            }
            match open_project_request(&handle, directory.clone()).await {
                Ok(()) => {
                    if let Err(error) = this.update_in(cx, |_, window, cx| {
                        cx.emit(Navigate(Route::Workspace));
                        window.close_dialog(cx);
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                Err(ProjectOpenFailure::IdentityConflict(conflicts)) => {
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.submitting = false;
                        let dialog_entity = cx.entity();
                        let on_opened = Rc::new(move |window: &mut Window, cx: &mut App| {
                            dialog_entity.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            window.close_dialog(cx);
                        });
                        window.close_dialog(cx);
                        show_identity_conflict_dialog(
                            dialog.app_state.clone(),
                            directory.clone(),
                            conflicts.clone(),
                            on_opened,
                            window,
                            cx,
                        );
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                Err(ProjectOpenFailure::Legacy(inspection)) => {
                    if let Err(error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.submitting = false;
                        let dialog_entity = cx.entity();
                        let on_opened = Rc::new(move |window: &mut Window, cx: &mut App| {
                            dialog_entity.update(cx, |_, cx| cx.emit(Navigate(Route::Workspace)));
                            window.close_dialog(cx);
                        });
                        window.close_dialog(cx);
                        show_legacy_migration_dialog(
                            dialog.app_state.clone(),
                            inspection,
                            on_opened,
                            window,
                            cx,
                        );
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %error, "new project dialog update failed");
                    }
                }
                Err(ProjectOpenFailure::Error(error)) => {
                    if let Err(update_error) = this.update_in(cx, |dialog, window, cx| {
                        dialog.submitting = false;
                        dialog.error = Some(error);
                        window.refresh();
                        cx.notify();
                    }) {
                        logging::warn!(reason = %update_error, "new project dialog update failed");
                    }
                }
            }
        })
        .detach();
    }
}

const OPENFLOW_MANIFEST: &str = "openflow.toml";

fn creation_issue_message(issue: Option<CreationIssue>) -> Option<SharedString> {
    let issue = issue?;
    match issue {
        CreationIssue::NameRequired => Some(t!("projects.new.name_required").into()),
        CreationIssue::AspectRatio => Some(t!("projects.new.aspect_ratio_invalid").into()),
        CreationIssue::Resolution => Some(t!("projects.new.resolution_invalid").into()),
        CreationIssue::FrameRate => Some(t!("projects.new.frame_rate_invalid").into()),
        CreationIssue::Language => Some(t!("projects.new.language_invalid").into()),
    }
}

fn task_model_choices(
    task: app::ModelTask,
    text: &[app::TextModelChoice],
    media: Option<&[app::MediaProviderEntry]>,
) -> Vec<SettingsChoice<Option<ModelChoice>>> {
    let mut choices = vec![SettingsChoice::new(t!("projects.new.model_not_set"), None)];
    match task {
        app::ModelTask::Text => {
            choices.extend(text.iter().map(|choice| {
                SettingsChoice::new(
                    choice.label().to_owned(),
                    Some(ModelChoice::new(
                        choice.selection().provider_id.clone(),
                        choice.selection().model_id.clone(),
                    )),
                )
            }));
        }
        app::ModelTask::Image | app::ModelTask::Video | app::ModelTask::Audio => {
            let Some(providers) = media else {
                return choices;
            };
            let Some(model_type) = media_model_type(task) else {
                return choices;
            };
            for entry in providers {
                if !entry.is_ready() {
                    continue;
                }
                let provider = entry.descriptor().id.clone();
                let label = crate::i18n::provider_display_name(
                    &provider,
                    &entry.descriptor().label,
                );
                for model in &entry.descriptor().models {
                    if model.model_type != model_type {
                        continue;
                    }
                    let model_label = crate::i18n::model_display_name(
                        &provider,
                        &model.id,
                        &model.label,
                    );
                    choices.push(SettingsChoice::new(
                        format!("{label} · {model_label}"),
                        Some(ModelChoice::new(provider.clone(), model.id.clone())),
                    ));
                }
            }
        }
        _ => {}
    }
    choices
}

fn media_model_type(task: app::ModelTask) -> Option<app::ProviderModelType> {
    match task {
        app::ModelTask::Image => Some(app::ProviderModelType::Image),
        app::ModelTask::Video => Some(app::ProviderModelType::Video),
        app::ModelTask::Audio => Some(app::ProviderModelType::Audio),
        _ => None,
    }
}

fn model_task_key(task: app::ModelTask) -> &'static str {
    match task {
        app::ModelTask::Text => "projects.new.model_task.text",
        app::ModelTask::Image => "projects.new.model_task.image",
        app::ModelTask::Video => "projects.new.model_task.video",
        app::ModelTask::Audio => "projects.new.model_task.audio",
        _ => "projects.new.model_task.text",
    }
}

fn scroll_cue_thumb(
    offset: Pixels,
    max_scroll: Pixels,
    content_bounds: Bounds<Pixels>,
    inset: Pixels,
    min_length: Pixels,
    width: Pixels,
) -> Option<Bounds<Pixels>> {
    if max_scroll <= Pixels::ZERO
        || content_bounds.size.height <= Pixels::ZERO
        || content_bounds.size.width <= Pixels::ZERO
        || width <= Pixels::ZERO
    {
        return None;
    }
    let track_height = (content_bounds.size.height - inset * 2.).max(Pixels::ZERO);
    if track_height <= Pixels::ZERO {
        return None;
    }
    let total_height = f32::from(content_bounds.size.height) + f32::from(max_scroll);
    let visible_ratio = f32::from(content_bounds.size.height) / total_height;
    let thumb_height = (track_height * visible_ratio).max(min_length).min(track_height);
    let progress = (f32::from(-offset) / f32::from(max_scroll)).clamp(0., 1.);
    let top = content_bounds.origin.y + inset + (track_height - thumb_height) * progress;
    let left = content_bounds.right() - inset - width;
    Some(Bounds::new(
        point(left, top),
        GeometrySize::new(width, thumb_height),
    ))
}

fn paint_new_project_scroll_cue(scroll: &ScrollHandle, theme: &AppTheme, window: &mut Window) {
    let max_scroll = scroll.max_offset().y;
    if max_scroll <= Pixels::ZERO {
        return;
    }
    let viewport = scroll.bounds();
    let body_inset = theme.style.dialog.body_padding;
    let content_width = (viewport.size.width - body_inset * 2.).max(Pixels::ZERO);
    if content_width <= Pixels::ZERO || viewport.size.height <= Pixels::ZERO {
        return;
    }
    let content_bounds = Bounds::new(
        point(viewport.origin.x + body_inset, viewport.origin.y),
        GeometrySize::new(content_width, viewport.size.height),
    );
    let offset = scroll.offset().y;
    let fade_height = theme
        .style
        .space
        .panel_padding
        .min(viewport.size.height * 0.25);
    if fade_height > Pixels::ZERO {
        let band_height = fade_height * (1. / SCROLL_CUE_FADE_BANDS as f32);
        if offset < Pixels::ZERO {
            for index in 0..SCROLL_CUE_FADE_BANDS {
                let alpha = 1. - index as f32 / SCROLL_CUE_FADE_BANDS as f32;
                let origin = point(
                    content_bounds.origin.x,
                    content_bounds.origin.y + band_height * index as f32,
                );
                window.paint_quad(fill(
                    Bounds::new(origin, GeometrySize::new(content_width, band_height)),
                    theme.colors.surface.raised.opacity(alpha),
                ));
            }
        }
        if offset > -max_scroll {
            for index in 0..SCROLL_CUE_FADE_BANDS {
                let alpha = (index as f32 + 1.) / SCROLL_CUE_FADE_BANDS as f32;
                let origin = point(
                    content_bounds.origin.x,
                    content_bounds.bottom() - fade_height + band_height * index as f32,
                );
                window.paint_quad(fill(
                    Bounds::new(origin, GeometrySize::new(content_width, band_height)),
                    theme.colors.surface.raised.opacity(alpha),
                ));
            }
        }
    }
    let inset = theme.style.space.field_detail_gap;
    let width = theme.style.border.width * 3.;
    let min_length = theme.style.size_metrics(theme.style.default_size).icon * 2.;
    if let Some(thumb) =
        scroll_cue_thumb(offset, max_scroll, content_bounds, inset, min_length, width)
    {
        window.paint_quad(
            fill(thumb, theme.colors.text.muted.opacity(0.55)).corner_radii(width * 0.5),
        );
    }
}

impl Render for NewProjectDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let status = self.status;
        let problem = status.as_ref().and_then(directory_problem);
        let prompt_empty = self.prompt.read(cx).value().trim().is_empty();
        let non_empty = status.as_ref().is_some_and(|status| !status.is_empty());
        let enabled = !self.submitting && !self.checking;
        let name_invalid = !self.name.read(cx).value().is_empty()
            && self
                .draft(cx)
                .validate()
                .contains(&CreationIssue::NameRequired);
        let name_field = Field::new(t!("projects.new.name")).required().child(
            InputField::new(&self.name)
                .invalid(name_invalid)
                .disabled(!enabled)
                .aria_label(t!("projects.new.name").into_owned())
                .w_full(),
        );
        let description_field = Field::new(t!("projects.new.description")).child(
            InputField::new(&self.description)
                .disabled(!enabled)
                .aria_label(t!("projects.new.description").into_owned())
                .w_full(),
        );
        let folder_field = problem
            .clone()
            .map(|problem| {
                Field::new(t!("projects.new.folder_placeholder"))
                    .required()
                    .error(Some(problem))
            })
            .unwrap_or_else(|| {
                Field::new(t!("projects.new.folder_placeholder"))
                    .required()
                    .description(t!("projects.new.folder_hint"))
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(theme.style.space.control_gap)
                    .child(
                        InputField::new(&self.path)
                            .read_only(true)
                            .invalid(problem.is_some())
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        action_button("new-project-folder", enabled, cx)
                            .icon(Icon::new(crate::design::icons::concept(
                                crate::design::icons::Concept::FolderOpen,
                            )))
                            .label(t!("projects.new.choose_folder"))
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.select_folder(window, cx);
                            })),
                    ),
            );
        let aspect_ratio =
            SegmentedControl::new("new-project-aspect-ratio", self.aspect_ratio.clone())
                .full_width(true)
                .with_size(size)
                .item(SegmentedItem::text("16:9".to_owned(), "16:9"))
                .item(SegmentedItem::text("9:16".to_owned(), "9:16"))
                .item(SegmentedItem::text("1:1".to_owned(), "1:1"))
                .on_change(cx.listener(|this, value: &String, window, cx| {
                    this.aspect_ratio = value.clone();
                    this.validation_error = None;
                    window.refresh();
                    cx.notify();
                }));
        let resolution = SegmentedControl::new("new-project-resolution", self.resolution.clone())
            .full_width(true)
            .with_size(size)
            .item(SegmentedItem::text("720p".to_owned(), "720p"))
            .item(SegmentedItem::text("1080p".to_owned(), "1080p"))
            .item(SegmentedItem::text("2160p".to_owned(), "2160p"))
            .on_change(cx.listener(|this, value: &String, window, cx| {
                this.resolution = value.clone();
                this.validation_error = None;
                window.refresh();
                cx.notify();
            }));
        let frame_rate = SegmentedControl::new("new-project-frame-rate", self.fps)
            .full_width(true)
            .with_size(size)
            .item(SegmentedItem::text(24, crate::format::frame_rate(24.0)))
            .item(SegmentedItem::text(30, crate::format::frame_rate(30.0)))
            .item(SegmentedItem::text(60, crate::format::frame_rate(60.0)))
            .on_change(cx.listener(|this, value: &u32, window, cx| {
                this.fps = *value;
                this.validation_error = None;
                window.refresh();
                cx.notify();
            }));
        let creative_row_one = FieldRow::new()
            .child(Field::new(t!("projects.new.aspect_ratio")).child(aspect_ratio))
            .child(Field::new(t!("projects.new.resolution")).child(resolution));
        let language_invalid =
            self.language_custom && self.draft(cx).validate().contains(&CreationIssue::Language);
        let language_code = self.language.read(cx).value().trim().to_owned();
        let language_description = if self.language_custom {
            t!("projects.new.language_custom_hint").into_owned()
        } else {
            t!("projects.new.language_hint_with_code", code = language_code).into_owned()
        };
        let language_error: Option<SharedString> =
            language_invalid.then(|| t!("projects.new.language_invalid").into_owned().into());
        let language_control = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                SelectField::new(&self.language_select)
                    .accessibility_label(t!("projects.new.language").into_owned())
                    .disabled(!enabled)
                    .w_full(),
            )
            .when(self.language_custom, |column| {
                column.child(
                    InputField::new(&self.language)
                        .invalid(language_invalid)
                        .disabled(!enabled)
                        .aria_label(t!("projects.new.language").into_owned())
                        .w_full(),
                )
            })
            .into_any_element();
        let language_field = Field::new(t!("projects.new.language"))
            .description(language_description)
            .error(language_error)
            .child(language_control);
        let creative_row_two = FieldRow::new()
            .child(Field::new(t!("projects.new.frame_rate")).child(frame_rate))
            .child(language_field);
        let creative_field = Field::new(t!("projects.new.creative_defaults")).child(
            v_flex()
                .w_full()
                .gap(theme.style.space.field_gap)
                .child(creative_row_one)
                .child(creative_row_two),
        );
        let mut model_rows = v_flex().w_full().gap(theme.style.space.control_gap);
        for pair in &self.model_pairs {
            let hint = if pair.loading {
                Some(t!("projects.new.models_loading").into_owned())
            } else if !pair.configured {
                Some(t!("projects.new.models_empty").into_owned())
            } else {
                None
            };
            let label = t!(model_task_key(pair.task));
            let field = match hint {
                Some(hint) => Field::new(label.clone()).description(hint),
                None => Field::new(label.clone()),
            };
            model_rows = model_rows.child(
                field.child(
                    SelectField::new(&pair.select)
                        .accessibility_label(label.into_owned())
                        .disabled(!(enabled && !pair.loading && pair.configured))
                        .w_full(),
                ),
            );
        }
        let models_field = Disclosure::new("new-project-models")
            .expanded(self.models_expanded)
            .summary(
                typography(div(), TypographyRole::Control, size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(t!("projects.new.models")),
            )
            .on_change(cx.listener(|this, expanded, window, cx| {
                this.models_expanded = *expanded;
                window.refresh();
                cx.notify();
            }))
            .child(model_rows);
        let prompt_field = Field::new(t!("projects.new.prompt_label")).child(
            TextareaField::new(&self.prompt)
                .disabled(self.submitting)
                .h(theme.style.size_metrics(Size::Medium).input_height * 2.),
        );
        let basics = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.field_gap)
            .child(name_field)
            .child(description_field)
            .child(folder_field);
        let scroll_cue = {
            let scroll = self.body_scroll.clone();
            let cue_theme = theme.clone();
            canvas(
                |_, _, _| (),
                move |_, _, window, _cx| {
                    paint_new_project_scroll_cue(&scroll, &cue_theme, window);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        v_flex()
            .id("new-project-dialog")
            .relative()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(basics)
            .child(creative_field)
            .child(models_field)
            .child(prompt_field)
            .when(non_empty && !prompt_empty, |body| {
                body.child(
                    InlineAlert::new("new-project-nonempty", t!("projects.new.non_empty_warn"))
                        .tone(StatusTone::Warning),
                )
            })
            .when_some(self.validation_error.clone(), |body, message| {
                body.child(
                    InlineAlert::new("new-project-validation", message).tone(StatusTone::Danger),
                )
            })
            .when(self.picker_failed, |body| {
                body.child(
                    InlineAlert::new("new-project-picker", t!("projects.new.picker_error"))
                        .tone(StatusTone::Danger),
                )
            })
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    InlineAlert::new(
                        "new-project-error",
                        crate::i18n::localize_error(error).message,
                    )
                    .tone(StatusTone::Danger),
                )
            })
            .child(scroll_cue)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use app::test_support::TestAppHarness;
    use gpui_kit::base::test_support::texts;
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Render, Size as GeometrySize, Styled as _,
        TestAppContext, Window, div, point, px,
    };
    use theme::{ThemePreference, ThemeRegistry};

    use app::{CreativeDefaults, NewSemanticProject};

    use super::{
        CreationDraft, CreationPresets, MigrationResultContent, NewProjectDialog,
        ProjectOpenFailure, SubmissionAction, language_choice_index, open_project_request,
        scroll_cue_thumb, show_new_project_dialog, submission_action,
    };
    use crate::design::StatusTone;
    use crate::state::AppState;

    fn install_test_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
    }

    #[gpui_kit::test]
    fn folder_picker_cancel_keeps_the_validated_folder(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle, cx)));
        let (dialog, window) =
            cx.add_window_view(|window, cx| NewProjectDialog::new(None, app_state, window, cx));
        let previous = PathBuf::from("/previous/project");
        window.update(|_, cx| {
            dialog.update(cx, |dialog, _| {
                dialog.directory = Some(previous.clone());
                dialog.status = Some(app::ProjectDirectoryStatus::new(true, true, true));
            });
        });
        window
            .update(|window, cx| dialog.update(cx, |dialog, cx| dialog.select_folder(window, cx)));
        window.run_until_parked();
        assert!(window.did_prompt_for_paths());
        window.simulate_path_prompt_response(|_| None);
        window.run_until_parked();
        window.update(|_, cx| {
            let dialog = dialog.read(cx);
            assert_eq!(dialog.directory.as_deref(), Some(previous.as_path()));
            assert_eq!(dialog.status.map(|status| status.exists()), Some(true));
            assert_eq!(dialog.status.map(|status| status.is_empty()), Some(true));
            assert!(!dialog.checking);
            assert!(dialog.error.is_none());
            assert!(!dialog.picker_failed);
        });
        assert!(!window.did_prompt_for_paths());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn enter_on_an_unvalidated_new_project_creates_nothing(cx: &mut TestAppContext) {
        struct DialogHost;

        impl Render for DialogHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (_, window) =
            cx.add_window_view(|window, cx| Root::new(cx.new(|_| DialogHost), window, cx));
        window.update(|window, cx| {
            show_new_project_dialog(None, app_state, window, cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_dialog(cx));
            window.press("enter", cx);
        });
        window.run_until_parked();
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_dialog(cx));
            assert!(
                window
                    .try_find((gpui_kit::ElementId::from("new-project"), "disabled-reason"))
                    .is_some()
            );
        });
        let projects = runtime
            .block_on(handle.list_projects())
            .expect("list projects");
        assert!(projects.is_empty());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn submit_ignores_repeated_and_unvalidated_calls(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        install_test_theme(cx);
        let handle = harness.handle();
        let app_state = cx.update(|cx| cx.new(|cx| AppState::new(handle.clone(), cx)));
        let (dialog, window) =
            cx.add_window_view(|window, cx| NewProjectDialog::new(None, app_state, window, cx));
        window.update(|window, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.submit(window, cx);
                assert!(!dialog.submitting);
                assert!(dialog.error.is_none());
                dialog.submitting = true;
                dialog.submit(window, cx);
                assert!(dialog.submitting);
                dialog.submitting = false;
            });
        });
        let projects = runtime
            .block_on(handle.list_projects())
            .expect("list projects");
        assert!(projects.is_empty());
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn migration_result_renders_a_localized_summary_with_collapsed_report(cx: &mut TestAppContext) {
        let _locale = crate::i18n::scope_locale(crate::i18n::LocalePreference::ZhCn, None);
        install_test_theme(cx);
        let (_content, window) = cx.add_window_view(|_, _| MigrationResultContent {
            project_name: "雨夜客栈".to_owned(),
            directory: "/Projects/雨夜客栈".to_owned(),
            status_label: rust_i18n::t!("projects.legacy.result_complete")
                .into_owned()
                .into(),
            status_tone: StatusTone::Success,
            diagnostics: Vec::new(),
            unresolved_media: Vec::new(),
            omissions: Vec::new(),
            adoptions: vec![app::LegacyMigrationAdoption::new(
                "opening".to_owned(),
                "media/imports/opening.md".to_owned(),
                app::LegacyMigrationOutput::Text,
            )],
            report: "Migrated 1 canvas.".to_owned(),
            report_expanded: false,
        });
        window.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.try_find("migration-report").is_some());
            assert!(window.try_find("migration-project-path").is_some());
            let visible = texts(window)
                .into_iter()
                .filter(|text| text.visible())
                .map(|text| text.text().to_owned())
                .collect::<Vec<_>>();
            assert!(visible.iter().any(|text| text.contains("迁移完成")));
            assert!(visible.iter().any(|text| text.contains("雨夜客栈")));
            assert!(visible.iter().any(|text| text.contains("采纳的输出")));
            assert!(
                visible
                    .iter()
                    .any(|text| text.contains("查看迁移报告（原文）"))
            );
        });
    }

    #[test]
    fn new_project_scroll_cue_tracks_an_overflowing_dialog_body() {
        let viewport = Bounds::new(
            point(px(10.), px(100.)),
            GeometrySize::new(px(400.), px(200.)),
        );
        assert!(
            scroll_cue_thumb(px(0.), px(0.), viewport, px(4.), px(24.), px(3.)).is_none(),
            "content that fits shows no scroll cue"
        );
        let top = scroll_cue_thumb(px(0.), px(200.), viewport, px(4.), px(24.), px(3.))
            .expect("top thumb");
        assert_eq!(top.origin.y, px(104.));
        assert_eq!(top.right(), viewport.right() - px(4.));
        let middle =
            scroll_cue_thumb(px(-100.), px(200.), viewport, px(4.), px(24.), px(3.))
                .expect("middle thumb");
        assert!(middle.origin.y > top.origin.y);
        assert!(middle.bottom() < viewport.bottom() - px(4.));
        let bottom = scroll_cue_thumb(px(-200.), px(200.), viewport, px(4.), px(24.), px(3.))
            .expect("bottom thumb");
        assert_eq!(bottom.bottom(), viewport.bottom() - px(4.));
    }

    #[test]
    fn language_choices_include_common_languages_and_custom_fallback() {
        assert_eq!(language_choice_index("zh-CN"), 0);
        assert_eq!(language_choice_index("en"), 1);
        assert_eq!(language_choice_index("ja"), 2);
        assert_eq!(language_choice_index("ko"), 3);
        assert_eq!(language_choice_index("fr"), 4);
    }

    #[test]
    fn submission_action_matches_validated_directory_and_prompt() {
        let empty = Some((true, true, true));
        let nonempty = Some((true, true, false));
        assert_eq!(
            submission_action(false, None, false, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, empty, true, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, empty, false, true, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, Some((false, true, true)), false, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, Some((true, false, true)), false, false, false),
            SubmissionAction::Blocked
        );
        assert_eq!(
            submission_action(true, empty, false, false, false),
            SubmissionAction::Create { prompt: false }
        );
        assert_eq!(
            submission_action(true, empty, false, false, true),
            SubmissionAction::Create { prompt: true }
        );
        assert_eq!(
            submission_action(true, nonempty, false, false, true),
            SubmissionAction::Open
        );
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
    }

    #[test]
    fn plain_directories_are_refused_without_opening_a_project() {
        let runtime = runtime();
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let directory = tempfile::tempdir().expect("project directory");
        std::fs::write(directory.path().join("notes.json"), br#"{"version":2}"#)
            .expect("plain file");
        let result = runtime.block_on(open_project_request(
            &harness.handle(),
            directory.path().to_path_buf(),
        ));
        match result {
            Err(ProjectOpenFailure::Error(error)) => {
                assert_eq!(error.code().as_str(), "project_model.unsupported_project");
            }
            Err(ProjectOpenFailure::IdentityConflict(_)) | Err(ProjectOpenFailure::Legacy(_)) => {
                panic!("a plain directory must not offer migration or copy")
            }
            Ok(()) => panic!("a plain directory must not open"),
        }
        let projects = runtime
            .block_on(harness.handle().list_projects())
            .expect("projects");
        assert!(projects.is_empty());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn a_legacy_folder_offers_migration_and_stays_unopened() {
        let runtime = runtime();
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let directory = tempfile::tempdir().expect("project directory");
        std::fs::write(
            directory.path().join("old.json"),
            br#"{"toonflowCanvas":true,"nodes":[],"edges":[]}"#,
        )
        .expect("legacy canvas");
        let result = runtime.block_on(open_project_request(
            &harness.handle(),
            directory.path().to_path_buf(),
        ));
        match result {
            Err(ProjectOpenFailure::Legacy(inspection)) => {
                assert_eq!(inspection.canvas_count(), 1);
                assert_eq!(inspection.directory(), directory.path());
            }
            Err(ProjectOpenFailure::IdentityConflict(_)) | Err(ProjectOpenFailure::Error(_)) => {
                panic!("a legacy folder must offer migration")
            }
            Ok(()) => panic!("a legacy folder must not open in place"),
        }
        let projects = runtime
            .block_on(harness.handle().list_projects())
            .expect("projects");
        assert!(projects.is_empty());
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn a_semantic_project_opens_through_the_same_request() {
        let runtime = runtime();
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                harness.handle().create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Shared Gate")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("create project");
        runtime
            .block_on(open_project_request(
                &harness.handle(),
                directory.path().to_path_buf(),
            ))
            .expect("semantic project opens");
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn selected_model_defaults_write_provider_and_model_edits() {
        let draft = CreationDraft::new("Inn", CreationPresets::for_locale("en")).with_model_pair(
            app::ModelTask::Image,
            "studio",
            "poster",
        );
        assert_eq!(
            draft.model_edits(),
            vec![
                app::ManifestEdit::new(
                    app::ManifestField::Provider(app::ModelTask::Image),
                    app::ManifestValue::Text("studio".to_owned()),
                ),
                app::ManifestEdit::new(
                    app::ManifestField::Model(app::ModelTask::Image),
                    app::ManifestValue::Text("poster".to_owned()),
                ),
            ]
        );
    }

    #[test]
    fn not_set_model_defaults_write_no_edits() {
        let draft = CreationDraft::new("Inn", CreationPresets::for_locale("en"));
        assert!(draft.model_edits().is_empty());
        let empty_pair = CreationDraft::new("Inn", CreationPresets::for_locale("en"))
            .with_model_pair(app::ModelTask::Text, "", "");
        assert!(empty_pair.model_edits().is_empty());
    }
}
