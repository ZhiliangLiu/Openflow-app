use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use app::{AppError, ErrorCode, TaskProgress, TaskSnapshot, TaskState};
use chrono::{Datelike, Timelike};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::check_menu_item;
use crate::design::{
    action_button, button_state, clickable, icon_button, link_button, textarea_style, typography,
    wrap_text,
};
use crate::home::new_project::show_new_project_dialog;
use crate::home::projects::{
    ProjectCardLayout, ProjectDetails, load_project_details, project_card,
};
use crate::i18n::{localize_error, localize_stage};
use crate::motion::MotionPolicy;
use crate::shell::menu_and_window::OpenCommandPalette;
use crate::shell::root::{Navigate, Route, SettingsSection};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const MAX_ATTACHMENTS: usize = 20;
const MAX_ATTACHMENT_BYTES: u64 = 100 * 1024 * 1024;
const ATTACHMENT_LIMIT_CODE: &str = "home.attachment_limit";
const ATTACHMENT_TOO_LARGE_CODE: &str = "home.attachment_too_large";
const ACTIVITY_LIMIT: usize = 20;
const PLACEHOLDER_INTERVAL: Duration = Duration::from_secs(4);
const TIP_KEYS: [&str; 4] = [
    "home.tips.command_palette",
    "home.tips.quick_open",
    "home.tips.toggle_files",
    "home.tips.toggle_agent",
];
const PLACEHOLDER_KEYS: [&str; 10] = [
    "home.composer.placeholder_1",
    "home.composer.placeholder_2",
    "home.composer.placeholder_3",
    "home.composer.placeholder_4",
    "home.composer.placeholder_5",
    "home.composer.placeholder_6",
    "home.composer.placeholder_7",
    "home.composer.placeholder_8",
    "home.composer.placeholder_9",
    "home.composer.placeholder_10",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivityFilter {
    All,
    NeedsAttention,
}

struct ActivityEntry {
    title: String,
    detail: String,
    icon: IconName,
    needs_attention: bool,
}

pub struct HomeView {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    composer: Entity<TextareaState>,
    attachments: Vec<app::Attachment>,
    text_models: Vec<app::TextModelChoice>,
    text_models_loaded: bool,
    selected_model: Option<usize>,
    create_new_project: bool,
    starting: bool,
    activity_filter: ActivityFilter,
    recent_details: HashMap<PathBuf, ProjectDetails>,
    placeholder_key: &'static str,
    placeholder_width: Option<Pixels>,
    _placeholder_rotation: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl HomeView {
    fn open_new_project(
        &mut self,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = show_new_project_dialog(initial_prompt, self.app_state.clone(), window, cx);
        cx.subscribe(&dialog, |_, _, event: &Navigate, cx| cx.emit(event.clone()))
            .detach();
    }

    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(t!(placeholder_key(0, false)).into_owned())
        });
        let placeholder_rotation = cx.spawn_in(window, async move |this, cx| {
            let mut index = 0;
            let mut shown = placeholder_key(0, false);
            loop {
                cx.background_executor().timer(PLACEHOLDER_INTERVAL).await;
                index += 1;
                let updated = this.update_in(cx, |view, window, cx| {
                    let ambient = MotionPolicy::from_app(cx).allows_ambient();
                    let key = placeholder_key(index, ambient);
                    if key != shown {
                        shown = key;
                        view.placeholder_key = key;
                        view.apply_placeholder(window, cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        let subscription = cx.subscribe(
            &app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::SnapshotReplaced | AppStateEvent::ProjectsListChanged => {
                    this.load_recent_details(cx);
                    cx.notify();
                }
                AppStateEvent::ProjectChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated => cx.notify(),
                AppStateEvent::SettingsChanged => this.load_text_models(cx),
                AppStateEvent::CanvasChanged { .. }
                | AppStateEvent::CanvasSaveStateChanged { .. }
                | AppStateEvent::DocumentChanged
                | AppStateEvent::NodeRunBatchUpdated { .. }
                | AppStateEvent::ExternalChange { .. }
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::LocalModelsChanged
                | AppStateEvent::UpdateChanged => {}
            },
        );
        let mut view = Self {
            app_state,
            prefs,
            composer,
            attachments: Vec::new(),
            text_models: Vec::new(),
            text_models_loaded: false,
            selected_model: None,
            create_new_project: false,
            starting: false,
            activity_filter: ActivityFilter::All,
            recent_details: HashMap::new(),
            placeholder_key: placeholder_key(0, false),
            placeholder_width: None,
            _placeholder_rotation: placeholder_rotation,
            _subscriptions: vec![subscription],
        };
        view.load_text_models(cx);
        view.load_recent_details(cx);
        view
    }

    fn apply_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let width = self.placeholder_width;
        let placeholder = t!(self.placeholder_key);
        let size = cx.global::<AppTheme>().style.default_size;
        let placeholder = match width {
            Some(width) => wrap_text(&placeholder, TypographyRole::Multiline, size, width, cx),
            None => placeholder.into_owned(),
        };
        self.composer.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
        });
    }

    fn fit_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let width = self
            .composer
            .read(cx)
            .text_bounds()
            .map(|bounds| bounds.size.width);
        if width.is_some() && width != self.placeholder_width {
            self.placeholder_width = width;
            self.apply_placeholder(window, cx);
        }
    }

    fn load_recent_details(&mut self, cx: &mut Context<Self>) {
        self.recent_details.clear();
        let handle = self.app_state.read(cx).handle().clone();
        let directories = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .take(3)
            .map(|project| project.directory().to_path_buf())
            .collect::<Vec<_>>();
        for directory in directories {
            self.recent_details
                .insert(directory.clone(), ProjectDetails::Loading);
            let handle = handle.clone();
            cx.spawn(async move |this, cx| {
                let details = load_project_details(&handle, &directory).await;
                if let Some(this) = this.upgrade() {
                    this.update(cx, |view, cx| {
                        view.recent_details.insert(directory, details);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn load_text_models(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let models = handle.text_model_choices().await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    view.text_models_loaded = true;
                    match models {
                        Ok(models) => {
                            let selected = view
                                .selected_model
                                .and_then(|index| view.text_models.get(index))
                                .map(|choice| {
                                    (
                                        choice.selection().provider_id.clone(),
                                        choice.selection().model_id.clone(),
                                    )
                                });
                            view.selected_model = selected.and_then(|(provider, model)| {
                                models.iter().position(|choice| {
                                    choice.selection().provider_id == provider
                                        && choice.selection().model_id == model
                                })
                            });
                            view.text_models = models;
                        }
                        Err(error) => ErrorCenter::report("home.text_models", error, cx),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn selected_selection(&self) -> Option<app::ModelSelection> {
        let index = self.selected_model.or(if self.text_models.is_empty() {
            None
        } else {
            Some(0)
        })?;
        self.text_models
            .get(index)
            .map(|choice| choice.selection().clone())
    }

    fn start_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        if text.trim().is_empty() && self.attachments.is_empty() {
            return;
        }
        if self.create_new_project || self.app_state.read(cx).project().is_none() {
            self.open_new_project(Some(text), window, cx);
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let selection = self.selected_selection();
        let message = app::UserMessage::new(text).with_attachments(self.attachments.clone());
        self.starting = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let session = handle.open_agent_session(None).await;
            let session = match this.update_in(cx, |view, window, cx| {
                view.starting = false;
                match session {
                    Ok(session) => {
                        view.attachments.clear();
                        view.composer
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        cx.emit(Navigate(Route::Workspace));
                        Some(session)
                    }
                    Err(error) => {
                        ErrorCenter::report("home.start", error, cx);
                        cx.notify();
                        None
                    }
                }
            }) {
                Ok(Some(session)) => session,
                Ok(None) => return,
                Err(error) => {
                    logging::warn!(reason = ?error, "home view released before session opened");
                    return;
                }
            };
            let request = app::AgentMessage::new(
                session,
                message,
                app::RunOptions {
                    delivery: None,
                    selection,
                },
            );
            if let Err(error) = handle.send_agent_message(request).await
                && let Err(update_error) =
                    cx.update(|_, cx| ErrorCenter::report("home.start", error, cx))
            {
                logging::warn!(reason = ?update_error, "home start error not reported");
            }
        })
        .detach();
    }

    fn pick_attachments(&mut self, cx: &mut Context<Self>) {
        if !self.ensure_project(cx) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let Some(files) = rfd::AsyncFileDialog::new().pick_files().await else {
                return;
            };
            let paths = files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect::<Vec<_>>();
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| view.add_attachment_paths(paths, cx));
            }
        })
        .detach();
    }

    fn ensure_project(&self, cx: &mut Context<Self>) -> bool {
        let has_project = self.app_state.read(cx).project().is_some();
        if !has_project {
            ErrorCenter::report(
                "home.attach",
                AppError::new(ErrorCode::from_static("app.no_project")),
                cx,
            );
        }
        has_project
    }

    fn add_attachment_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() || !self.ensure_project(cx) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            for path in paths {
                let Some(view) = this.upgrade() else {
                    return;
                };
                let existing = view.read_with(cx, |view, _| view.attachments.len());
                let size = path.metadata().map(|metadata| metadata.len()).ok();
                if let Some(code) = attachment_rejection(existing, size) {
                    view.update(cx, |_, cx| {
                        ErrorCenter::report(
                            "home.attach",
                            AppError::new(ErrorCode::from_static(code)),
                            cx,
                        );
                    });
                    if code == ATTACHMENT_LIMIT_CODE {
                        return;
                    }
                    continue;
                }
                let imported = handle.import_attachment(path).await;
                let Some(view) = this.upgrade() else {
                    return;
                };
                view.update(cx, |view, cx| match imported {
                    Ok(attachment) => {
                        view.attachments.push(attachment);
                        cx.notify();
                    }
                    Err(error) => ErrorCenter::report("home.attach", error, cx),
                });
            }
        })
        .detach();
    }

    fn select_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        self.create_new_project = false;
        cx.notify();
        let is_current = self
            .app_state
            .read(cx)
            .project()
            .is_some_and(|project| project.directory() == directory);
        if is_current {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = handle
                .open_project(app::ProjectLocation::new(directory))
                .await
                && let Some(this) = this.upgrade()
            {
                this.update(cx, |_, cx| {
                    ErrorCenter::report("home.open_project", error, cx);
                });
            }
        })
        .detach();
    }

    fn open_recent_project(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let opened = handle
                .open_project(app::ProjectLocation::new(directory))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |_, cx| match opened {
                    Ok(_) => cx.emit(Navigate(Route::Workspace)),
                    Err(error) => ErrorCenter::report("home.open_project", error, cx),
                });
            }
        })
        .detach();
    }

    fn fill_template(&mut self, prompt_key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = t!(prompt_key).into_owned();
        self.composer.update(cx, |input, cx| {
            input.set_value(prompt, window, cx);
            input.focus(window, cx);
        });
    }

    fn restore_text_attachment(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self.attachments.get(index).cloned() else {
            return;
        };
        let Ok(path) = app::WorkspacePath::parse(attachment.path()) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(bytes) = handle.read_project_file(&path).await else {
                return;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                return;
            };
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |view, window, cx| {
                    view.composer.update(cx, |input, cx| {
                        input.set_value(text, window, cx);
                    });
                    view.attachments.remove(index);
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "attachment restore failed");
            }
        })
        .detach();
    }

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette_label = t!("home.command_palette");
        let greeting = greeting_key(crate::snapshot::snapshot_local_now().hour());
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        h_flex()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap_4()
            .child(
                v_flex()
                    .flex_auto()
                    .min_w_0()
                    .gap_1()
                    .child(typography(
                        Label::new(t!(greeting)),
                        TypographyRole::PageTitle,
                        size,
                        cx,
                    ))
                    .child(
                        typography(
                            Label::new(t!("home.subtitle")),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted),
                    ),
            )
            .child(
                action_button("home-command-palette", true, cx)
                    .outline()
                    .flex_shrink_0()
                    .icon(Icon::new(IconName::Search))
                    .label(palette_label.clone())
                    .accessibility_label(palette_label)
                    .when_some(
                        Kbd::global_binding_for_action(&OpenCommandPalette, window),
                        |button, kbd| {
                            button.child(typography(kbd, TypographyRole::Shortcut, size, cx))
                        },
                    )
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(OpenCommandPalette), cx);
                    }),
            )
    }

    fn render_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let view = cx.weak_entity();
        let has_model = !self.text_models.is_empty();
        let current_directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let project_label = match (self.create_new_project, self.app_state.read(cx).project()) {
            (false, Some(project)) => project.name().to_owned(),
            (true, _) | (false, None) => t!("home.composer.new_project").into_owned(),
        };
        let projects = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .map(|project| (project.directory().to_path_buf(), project.name().to_owned()))
            .collect::<Vec<_>>();
        let create_new_project = self.create_new_project || current_directory.is_none();
        let project_picker = action_button("home-project-picker", true, cx)
            .outline()
            .icon(Icon::new(IconName::Folder))
            .label(project_label)
            .dropdown_caret(true)
            .tooltip(t!("home.composer.project"))
            .dropdown_menu({
                let view = view.clone();
                move |menu, _, cx| {
                    projects
                        .iter()
                        .fold(menu, |menu, (directory, name)| {
                            let view = view.clone();
                            let target = directory.clone();
                            menu.item(
                                check_menu_item(
                                    name.clone(),
                                    !create_new_project
                                        && current_directory.as_ref() == Some(directory),
                                    Some(Icon::new(IconName::Folder)),
                                    cx,
                                )
                                .on_click(move |_, _, cx| {
                                    update_view(&view, cx, |view, cx| {
                                        view.select_project(target.clone(), cx);
                                    });
                                }),
                            )
                        })
                        .separator()
                        .item({
                            let view = view.clone();
                            check_menu_item(
                                t!("home.composer.new_project"),
                                create_new_project,
                                Some(Icon::new(IconName::Plus)),
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                update_view(&view, cx, |view, cx| {
                                    view.create_new_project = true;
                                    cx.notify();
                                });
                            })
                        })
                }
            });
        let selected_model = self
            .selected_model
            .or(if has_model { Some(0) } else { None });
        let models = self
            .text_models
            .iter()
            .map(|choice| choice.label().to_owned())
            .collect::<Vec<_>>();
        let model_control = if has_model {
            action_button("home-model-picker", true, cx)
                .outline()
                .icon(Icon::new(IconName::Cpu))
                .label(
                    selected_model
                        .and_then(|index| models.get(index))
                        .cloned()
                        .unwrap_or_default(),
                )
                .dropdown_caret(true)
                .tooltip(t!("home.composer.model"))
                .dropdown_menu(move |menu, _, cx| {
                    models
                        .iter()
                        .enumerate()
                        .fold(menu, |menu, (index, model)| {
                            let view = view.clone();
                            menu.item(
                                check_menu_item(
                                    model.clone(),
                                    selected_model == Some(index),
                                    None,
                                    cx,
                                )
                                .on_click(move |_, _, cx| {
                                    update_view(&view, cx, |view, cx| {
                                        view.selected_model = Some(index);
                                        cx.notify();
                                    });
                                }),
                            )
                        })
                })
                .into_any_element()
        } else if self.text_models_loaded {
            link_button("home-configure-model", true, cx)
                .icon(Icon::new(IconName::Cpu))
                .label(t!("home.composer.no_model"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(Navigate(Route::Settings(SettingsSection::TextModels)));
                }))
                .into_any_element()
        } else {
            typography(
                Label::new(t!("home.composer.loading_model")),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(colors.text.muted)
            .into_any_element()
        };
        let attach_label = t!("home.composer.attach");
        let remove_label = t!("home.composer.remove_attachment");
        v_flex()
            .id("home-composer")
            .gap(style.space.section_gap)
            .p(style.space.panel_padding)
            .bg(colors.surface.panel)
            .border(style.border.width)
            .border_color(colors.border.default)
            .rounded(style.radius.lg)
            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                style.border_color(cx.global::<AppTheme>().colors.border.focus)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_attachment_paths(paths.paths().to_vec(), cx);
            }))
            .child(
                typography(
                    Textarea::new(&self.composer)
                        .appearance(false)
                        .with_size(size),
                    TypographyRole::Multiline,
                    size,
                    cx,
                )
                .min_h(px(63.)),
            )
            .on_prepaint({
                let view = cx.entity().downgrade();
                move |_, window, cx| {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        if let Err(error) =
                            view.update(cx, |home, cx| home.fit_placeholder(window, cx))
                        {
                            logging::warn!(reason = ?error, "home composer closed before fitting its placeholder");
                        }
                    });
                }
            })
            .when(!self.attachments.is_empty(), |composer| {
                composer.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .children(self.attachments.iter().enumerate().map(
                            |(index, attachment)| {
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .rounded(style.radius.sm)
                                    .bg(colors.surface.sunken)
                                    .px_2()
                                    .py_1()
                                    .child(Icon::new(IconName::Paperclip).xsmall())
                                    .child(
                                        typography(
                                            Label::new(attachment.name().to_owned()),
                                            TypographyRole::Caption,
                                            size,
                                            cx,
                                        )
                                        .truncate(),
                                    )
                                    .when(attachment.mime_type().starts_with("text/"), |row| {
                                        row.child(
                                            link_button(
                                                ("home-attachment-restore", index),
                                                true,
                                                cx,
                                            )
                                            .xsmall()
                                            .label(t!("home.composer.restore_text"))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.restore_text_attachment(index, window, cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .child(
                                        icon_button(
                                            ("home-attachment-remove", index),
                                            Icon::new(IconName::Close),
                                            remove_label.clone(),
                                            true,
                                            cx,
                                        )
                                        .xsmall()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if index < this.attachments.len() {
                                                    this.attachments.remove(index);
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    )
                            },
                        )),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_auto()
                            .min_w_0()
                            .gap_1()
                            .items_center()
                            .flex_wrap()
                            .child(
                                icon_button(
                                    "home-attach",
                                    Icon::new(IconName::Paperclip),
                                    attach_label,
                                    true,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.pick_attachments(cx);
                                    },
                                )),
                            )
                            .child(project_picker)
                            .child(model_control),
                    )
                    .child(
                        button_state(
                            action_button("home-start", has_model, cx)
                                .primary()
                                .icon(Icon::new(IconName::ArrowRight))
                                .label(t!("home.composer.start")),
                            has_model,
                            self.starting,
                            cx,
                        )
                        .flex_shrink_0()
                        .ml_auto()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_creation(window, cx);
                        })),
                    ),
            )
    }

    fn render_quick_start(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app_theme = cx.global::<AppTheme>();
        let colors = &app_theme.colors;
        let surface = colors.surface.panel;
        let border = colors.border.default;
        let hover = surface.blend(colors.state.hover);
        let pressed = surface.blend(colors.state.pressed);
        let accent = colors.accent.default;
        let accent_subtle = colors.accent.subtle;
        let muted = colors.text.muted;
        let tile_radius = app_theme.style.radius.sm;
        let card_radius = app_theme.style.radius.md;
        let size = app_theme.style.default_size;
        let templates: [(
            &'static str,
            &'static str,
            &'static str,
            IconName,
            Option<&'static str>,
        ); 4] = [
            (
                "home-quick-blank",
                "home.quickstart.blank",
                "home.quickstart.blank_description",
                IconName::SquarePen,
                None,
            ),
            (
                "home-quick-storyboard",
                "home.quickstart.storyboard",
                "home.quickstart.storyboard_description",
                IconName::List,
                Some("home.quickstart.storyboard_prompt"),
            ),
            (
                "home-quick-character",
                "home.quickstart.character",
                "home.quickstart.character_description",
                IconName::BookOpen,
                Some("home.quickstart.character_prompt"),
            ),
            (
                "home-quick-img2vid",
                "home.quickstart.img2vid",
                "home.quickstart.img2vid_description",
                IconName::Play,
                Some("home.quickstart.img2vid_prompt"),
            ),
        ];
        v_flex()
            .gap_2()
            .child(typography(
                Label::new(t!("home.quickstart.title")),
                TypographyRole::PanelTitle,
                size,
                cx,
            ))
            .child(
                h_flex()
                    .items_stretch()
                    .gap_3()
                    .flex_wrap()
                    .children(templates.into_iter().map(
                        |(id, title_key, description_key, icon, prompt_key)| {
                            let title = t!(title_key).into_owned();
                            clickable(
                                h_flex()
                                    .id(id)
                                    .flex_1()
                                    .min_w(px(150.0))
                                    .items_start()
                                    .gap_2()
                                    .p_2()
                                    .border(app_theme.style.border.width)
                                    .border_color(border)
                                    .rounded(card_radius)
                                    .bg(surface)
                                    .role(Role::Button)
                                    .aria_label(title.clone()),
                                true,
                            )
                            .hover(move |style| style.bg(hover))
                            .active(move |style| style.bg(pressed))
                            .on_click(cx.listener(move |this, _, window, cx| match prompt_key {
                                Some(prompt_key) => {
                                    this.fill_template(prompt_key, window, cx);
                                }
                                None => {
                                    this.open_new_project(None, window, cx);
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.0))
                                    .rounded(tile_radius)
                                    .bg(accent_subtle)
                                    .child(Icon::new(icon).small().text_color(accent)),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        typography(
                                            Label::new(title),
                                            TypographyRole::Control,
                                            size,
                                            cx,
                                        )
                                        .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        typography(
                                            Label::new(t!(description_key)),
                                            TypographyRole::Caption,
                                            size,
                                            cx,
                                        )
                                        .text_color(muted),
                                    ),
                            )
                        },
                    )),
            )
    }

    fn render_recent(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let current = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let projects = self
            .app_state
            .read(cx)
            .projects()
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>();
        let cards = projects
            .iter()
            .map(|project| {
                let directory = project.directory().to_path_buf();
                let is_current = current.as_deref() == Some(project.directory());
                let card = project_card(
                    project,
                    self.recent_details.get(project.directory()),
                    is_current,
                    ProjectCardLayout {
                        grid: true,
                        show_canvases: true,
                        show_last_opened: true,
                    },
                    None,
                    cx,
                );
                clickable(
                    div()
                        .id(ElementId::Name(
                            format!("home-recent-{}", project.directory().display()).into(),
                        ))
                        .flex_1()
                        .min_w(px(220.0))
                        .rounded(theme.style.radius.lg)
                        .role(Role::Button)
                        .aria_label(project.name().to_owned()),
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_recent_project(directory.clone(), cx);
                }))
                .child(card)
            })
            .collect::<Vec<_>>();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(typography(
                        Label::new(t!("home.recent.title")),
                        TypographyRole::PanelTitle,
                        size,
                        cx,
                    ))
                    .child(
                        link_button("home-all-projects", true, cx)
                            .label(t!("home.recent.all"))
                            .child(Icon::new(IconName::ArrowRight).xsmall())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(Navigate(Route::Projects));
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .children(cards)
                    .children((projects.len()..3).map(|_| div().flex_1().min_w(px(220.0)))),
            )
    }

    fn render_tip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app_theme = cx.global::<AppTheme>();
        let accent = app_theme.colors.accent.default;
        let muted = app_theme.colors.text.muted;
        let radius = app_theme.style.radius.md;
        let size = app_theme.style.default_size;
        let tip = t!(tip_key(crate::snapshot::snapshot_local_now().ordinal())).into_owned();
        let dismiss = t!("home.tips.dismiss");
        v_flex()
            .gap_2()
            .p_3()
            .bg(app_theme.colors.surface.raised)
            .border_1()
            .border_color(accent.opacity(0.35))
            .rounded(radius)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .bg(accent),
                            )
                            .child(typography(
                                Label::new(t!("home.tips.title")),
                                TypographyRole::FieldLabel,
                                size,
                                cx,
                            )),
                    )
                    .child(
                        icon_button(
                            "home-tip-dismiss",
                            Icon::new(IconName::Close),
                            dismiss,
                            true,
                            cx,
                        )
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.prefs.update(cx, |prefs, cx| {
                                prefs.set_tips_dismissed(true, cx);
                            });
                            cx.notify();
                        })),
                    ),
            )
            .child(typography(Label::new(tip), TypographyRole::Caption, size, cx).text_color(muted))
    }

    fn render_tasks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tasks = self
            .app_state
            .read(cx)
            .tasks()
            .iter()
            .filter(|task| is_unfinished(task.state()))
            .cloned()
            .collect::<Vec<_>>();
        let running = tasks.iter().filter(|task| is_running(task.state())).count();
        let cancel_label = t!("shell.action.cancel");
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(typography(
                        Label::new(t!("home.tasks.title")),
                        TypographyRole::PanelTitle,
                        size,
                        cx,
                    ))
                    .child(
                        typography(
                            Label::new(t!("home.tasks.running", count = running)),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(muted),
                    ),
            )
            .when(tasks.is_empty(), |list| {
                list.child(
                    typography(
                        Label::new(t!("home.tasks.empty")),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(muted),
                )
            })
            .children(tasks.into_iter().map(|task| {
                let id = task.id().clone();
                let stage = task_stage(&task);
                let percent = task.progress().and_then(progress_percent);
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                typography(
                                    Label::new(stage.clone()),
                                    TypographyRole::Caption,
                                    size,
                                    cx,
                                )
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                            )
                            .when_some(percent, |row, percent| {
                                row.child(
                                    typography(
                                        Label::new(format!("{percent:.0}%")),
                                        TypographyRole::Metadata,
                                        size,
                                        cx,
                                    )
                                    .text_color(muted),
                                )
                            })
                            .child(
                                icon_button(
                                    SharedString::from(format!("home-task-cancel-{id}")),
                                    Icon::new(IconName::Close),
                                    cancel_label.clone(),
                                    !task.cancellation_requested(),
                                    cx,
                                )
                                .xsmall()
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let handle = this.app_state.read(cx).handle().clone();
                                        if let Err(error) = handle.cancel(&id) {
                                            ErrorCenter::report("home.task_cancel", error, cx);
                                        }
                                    },
                                )),
                            ),
                    )
                    .child(
                        Progress::new(SharedString::from(format!(
                            "home-task-progress-{}",
                            task.id()
                        )))
                        .small()
                        .loading(percent.is_none())
                        .value(percent.unwrap_or_default())
                        .accessibility_label(stage),
                    )
            }))
    }

    fn render_activity(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.app_state.read(cx);
        let needs_attention_only = self.activity_filter == ActivityFilter::NeedsAttention;
        let entries = state
            .approvals()
            .iter()
            .map(|approval| ActivityEntry {
                title: t!("home.activity.approval").into_owned(),
                detail: approval
                    .project()
                    .map(|project| project.name().to_owned())
                    .unwrap_or_default(),
                icon: IconName::CircleAlert,
                needs_attention: true,
            })
            .chain(state.questions().iter().map(|question| ActivityEntry {
                title: question.request().title.clone(),
                detail: question.request().question.clone(),
                icon: IconName::CircleAlert,
                needs_attention: true,
            }))
            .chain(state.tasks().iter().rev().filter_map(task_activity))
            .filter(|entry| !needs_attention_only || entry.needs_attention)
            .take(ACTIVITY_LIMIT)
            .collect::<Vec<_>>();
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let size = theme.style.default_size;
        let segmented = h_flex()
            .gap_0p5()
            .p_0p5()
            .rounded(theme.style.radius.md)
            .bg(colors.state.hover)
            .child(
                action_button("home-activity-all", true, cx)
                    .ghost()
                    .xsmall()
                    .label(t!("home.activity.all"))
                    .selected(!needs_attention_only)
                    .when(!needs_attention_only, |button| {
                        button
                            .bg(colors.surface.raised)
                            .text_color(colors.text.primary)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.activity_filter = ActivityFilter::All;
                        cx.notify();
                    })),
            )
            .child(
                action_button("home-activity-attention", true, cx)
                    .ghost()
                    .xsmall()
                    .label(t!("home.activity.needs_attention"))
                    .selected(needs_attention_only)
                    .when(needs_attention_only, |button| {
                        button
                            .bg(colors.surface.raised)
                            .text_color(colors.text.primary)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.activity_filter = ActivityFilter::NeedsAttention;
                        cx.notify();
                    })),
            );
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(typography(
                        Label::new(t!("home.activity.title")),
                        TypographyRole::PanelTitle,
                        size,
                        cx,
                    ))
                    .child(segmented),
            )
            .when(entries.is_empty(), |list| {
                list.child(
                    typography(
                        Label::new(t!("home.activity.empty")),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(colors.text.muted),
                )
            })
            .children(entries.into_iter().map(|entry| {
                h_flex()
                    .items_start()
                    .gap_2()
                    .p_3()
                    .border(theme.style.border.width)
                    .border_color(colors.border.default)
                    .rounded(theme.style.radius.md)
                    .child(
                        Icon::new(entry.icon)
                            .small()
                            .text_color(if entry.needs_attention {
                                colors.status.warning
                            } else {
                                colors.text.muted
                            }),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(typography(
                                Label::new(entry.title),
                                TypographyRole::FieldLabel,
                                size,
                                cx,
                            ))
                            .when(!entry.detail.is_empty(), |column| {
                                column.child(
                                    typography(
                                        Label::new(entry.detail),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(colors.text.muted),
                                )
                            }),
                    )
            }))
    }
}

impl gpui_kit::EventEmitter<Navigate> for HomeView {}

impl Render for HomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tips_dismissed = self.prefs.read(cx).tips_dismissed();
        let has_projects = !self.app_state.read(cx).projects().is_empty();
        let panel = cx.global::<AppTheme>().colors.surface.panel;
        let divider = cx.global::<AppTheme>().colors.border.subtle;
        h_flex()
            .id("home-page")
            .size_full()
            .min_h_0()
            .items_stretch()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .id("home-main")
                    .overflow_y_scroll()
                    .pt(px(56.))
                    .px(px(48.))
                    .pb(px(40.))
                    .child(
                        v_flex()
                            .gap(px(28.))
                            .child(self.render_header(window, cx))
                            .child(self.render_composer(cx))
                            .child(self.render_quick_start(cx))
                            .when(has_projects, |main| main.child(self.render_recent(cx))),
                    ),
            )
            .child(
                v_flex()
                    .id("home-activity-panel")
                    .w(px(300.0))
                    .flex_none()
                    .h_full()
                    .justify_between()
                    .gap(px(14.))
                    .bg(panel)
                    .border_l(px(1.))
                    .border_color(divider)
                    .p(px(16.))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap(px(14.))
                            .child(self.render_tasks(cx))
                            .child(self.render_activity(cx)),
                    )
                    .when(!tips_dismissed, |column| column.child(self.render_tip(cx))),
            )
    }
}

pub struct TrumanMapHomeView {
    description: Entity<TextareaState>,
    ratio: usize,
    duration: usize,
}

const TRUMAN_RATIOS: [&str; 5] = ["16:9", "9:16", "2.39:1", "1.85:1", "4:3"];
const TRUMAN_DURATIONS: [Option<u32>; 4] = [None, Some(5), Some(10), Some(15)];

impl TrumanMapHomeView {
    pub fn new(_app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(t!("home.truman.description").into_owned())
        });
        Self {
            description,
            ratio: 0,
            duration: 0,
        }
    }
}

impl gpui_kit::EventEmitter<Navigate> for TrumanMapHomeView {}

impl Render for TrumanMapHomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let focused = self
            .description
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let ratio_control = h_flex()
            .self_start()
            .gap_0p5()
            .p_0p5()
            .flex_wrap()
            .rounded(style.radius.md)
            .bg(colors.state.hover)
            .children(TRUMAN_RATIOS.iter().enumerate().map(|(index, ratio)| {
                action_button(("truman-ratio", index), true, cx)
                    .ghost()
                    .label(*ratio)
                    .selected(self.ratio == index)
                    .when(self.ratio == index, |button| {
                        button
                            .bg(colors.surface.raised)
                            .text_color(colors.text.primary)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ratio = index;
                        cx.notify();
                    }))
            }));
        let duration_control = h_flex()
            .self_start()
            .gap_0p5()
            .p_0p5()
            .flex_wrap()
            .rounded(style.radius.md)
            .bg(colors.state.hover)
            .children(
                TRUMAN_DURATIONS
                    .iter()
                    .enumerate()
                    .map(|(index, duration)| {
                        action_button(("truman-duration", index), true, cx)
                            .ghost()
                            .label(duration_label(*duration))
                            .selected(self.duration == index)
                            .when(self.duration == index, |button| {
                                button
                                    .bg(colors.surface.raised)
                                    .text_color(colors.text.primary)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.duration = index;
                                cx.notify();
                            }))
                    }),
            );
        v_flex()
            .id("truman-page")
            .size_full()
            .overflow_y_scroll()
            .pt(px(48.))
            .px(px(48.))
            .pb(px(40.))
            .gap(px(20.))
            .child(typography(
                Label::new(t!("home.truman.title")),
                TypographyRole::PageTitle,
                size,
                cx,
            ))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(560.))
                    .gap(style.space.section_gap)
                    .p(style.space.panel_padding)
                    .bg(colors.surface.panel)
                    .border(style.border.width)
                    .border_color(colors.border.default)
                    .rounded(style.radius.lg)
                    .child(
                        v_flex()
                            .gap(style.space.control_gap)
                            .child(typography(
                                Label::new(t!("home.truman.description")),
                                TypographyRole::FieldLabel,
                                size,
                                cx,
                            ))
                            .child(textarea_style(
                                Textarea::new(&self.description),
                                true,
                                focused,
                                false,
                                cx,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap(style.space.control_gap)
                            .child(typography(
                                Label::new(t!("home.truman.ratio")),
                                TypographyRole::FieldLabel,
                                size,
                                cx,
                            ))
                            .child(ratio_control),
                    )
                    .child(
                        v_flex()
                            .gap(style.space.control_gap)
                            .child(typography(
                                Label::new(t!("home.truman.duration")),
                                TypographyRole::FieldLabel,
                                size,
                                cx,
                            ))
                            .child(duration_control),
                    )
                    .child(
                        typography(
                            Label::new(t!("home.truman.unavailable")),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(colors.text.muted),
                    ),
            )
    }
}

fn update_view(
    view: &WeakEntity<HomeView>,
    cx: &mut App,
    update: impl FnOnce(&mut HomeView, &mut Context<HomeView>),
) {
    if let Err(error) = view.update(cx, update) {
        logging::warn!(reason = ?error, "home view released");
    }
}

fn duration_label(duration: Option<u32>) -> String {
    match duration {
        None => t!("home.truman.duration_auto").into_owned(),
        Some(seconds) => t!("home.truman.duration_seconds", count = seconds).into_owned(),
    }
}

fn greeting_key(hour: u32) -> &'static str {
    match hour {
        0..=11 => "home.greeting.morning",
        12..=17 => "home.greeting.afternoon",
        _ => "home.greeting.evening",
    }
}

fn placeholder_key(index: usize, ambient: bool) -> &'static str {
    let index = if ambient {
        index % PLACEHOLDER_KEYS.len()
    } else {
        0
    };
    PLACEHOLDER_KEYS[index]
}

fn tip_key(day: u32) -> &'static str {
    TIP_KEYS[day as usize % TIP_KEYS.len()]
}

fn attachment_rejection(existing: usize, size: Option<u64>) -> Option<&'static str> {
    if existing >= MAX_ATTACHMENTS {
        return Some(ATTACHMENT_LIMIT_CODE);
    }
    match size {
        Some(size) if size == 0 || size > MAX_ATTACHMENT_BYTES => Some(ATTACHMENT_TOO_LARGE_CODE),
        Some(_) | None => None,
    }
}

fn is_unfinished(state: &TaskState) -> bool {
    match state {
        TaskState::Queued | TaskState::Running => true,
        TaskState::Succeeded
        | TaskState::Failed(_)
        | TaskState::Cancelled
        | TaskState::Interrupted
        | TaskState::ResultUnknown(_) => false,
        _ => false,
    }
}

fn is_running(state: &TaskState) -> bool {
    match state {
        TaskState::Running => true,
        TaskState::Queued
        | TaskState::Succeeded
        | TaskState::Failed(_)
        | TaskState::Cancelled
        | TaskState::Interrupted
        | TaskState::ResultUnknown(_) => false,
        _ => false,
    }
}

fn progress_percent(progress: &TaskProgress) -> Option<f32> {
    let fraction =
        progress
            .fraction()
            .or_else(|| match (progress.completed(), progress.total()) {
                (Some(completed), Some(total)) if total > 0 => {
                    Some(completed as f64 / total as f64)
                }
                _ => None,
            })?;
    Some((fraction * 100.0) as f32)
}

fn task_stage(task: &TaskSnapshot) -> String {
    task.progress()
        .and_then(|progress| progress.stage())
        .map(localize_stage)
        .filter(|stage| !stage.is_empty())
        .unwrap_or_else(|| t!("home.activity.task").into_owned())
}

fn task_activity(task: &TaskSnapshot) -> Option<ActivityEntry> {
    let (detail, icon, needs_attention) = match task.state() {
        TaskState::Queued | TaskState::Running => return None,
        TaskState::Succeeded => (
            t!("home.activity.succeeded").into_owned(),
            IconName::CircleCheck,
            false,
        ),
        TaskState::Failed(error) => (localize_error(error).message, IconName::CircleX, true),
        TaskState::Cancelled => (
            t!("home.activity.cancelled").into_owned(),
            IconName::CircleX,
            false,
        ),
        TaskState::Interrupted => (
            t!("home.activity.interrupted").into_owned(),
            IconName::TriangleAlert,
            true,
        ),
        TaskState::ResultUnknown(_) => (
            t!("home.activity.result_unknown").into_owned(),
            IconName::TriangleAlert,
            true,
        ),
        _ => return None,
    };
    Some(ActivityEntry {
        title: task_stage(task),
        detail,
        icon,
        needs_attention,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ATTACHMENT_LIMIT_CODE, ATTACHMENT_TOO_LARGE_CODE, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS,
        PLACEHOLDER_KEYS, TIP_KEYS, attachment_rejection, greeting_key, placeholder_key, tip_key,
    };

    #[test]
    fn greeting_follows_local_hour_buckets() {
        assert_eq!(greeting_key(0), "home.greeting.morning");
        assert_eq!(greeting_key(11), "home.greeting.morning");
        assert_eq!(greeting_key(12), "home.greeting.afternoon");
        assert_eq!(greeting_key(17), "home.greeting.afternoon");
        assert_eq!(greeting_key(18), "home.greeting.evening");
        assert_eq!(greeting_key(23), "home.greeting.evening");
    }

    #[test]
    fn attachment_rejection_enforces_count_and_size_limits() {
        assert_eq!(attachment_rejection(0, Some(1)), None);
        assert_eq!(attachment_rejection(19, Some(MAX_ATTACHMENT_BYTES)), None);
        assert_eq!(attachment_rejection(0, None), None);
        assert_eq!(
            attachment_rejection(0, Some(0)),
            Some(ATTACHMENT_TOO_LARGE_CODE)
        );
        assert_eq!(
            attachment_rejection(0, Some(MAX_ATTACHMENT_BYTES + 1)),
            Some(ATTACHMENT_TOO_LARGE_CODE)
        );
        assert_eq!(
            attachment_rejection(MAX_ATTACHMENTS, Some(1)),
            Some(ATTACHMENT_LIMIT_CODE)
        );
    }

    #[test]
    fn placeholder_stays_on_first_phrase_without_ambient_motion() {
        assert_eq!(placeholder_key(3, false), PLACEHOLDER_KEYS[0]);
        assert_eq!(placeholder_key(3, true), PLACEHOLDER_KEYS[3]);
        assert_eq!(
            placeholder_key(PLACEHOLDER_KEYS.len(), true),
            PLACEHOLDER_KEYS[0]
        );
    }

    #[test]
    fn tip_rotates_by_day_and_wraps() {
        assert_eq!(tip_key(0), TIP_KEYS[0]);
        assert_eq!(tip_key(3), TIP_KEYS[3]);
        assert_eq!(tip_key(TIP_KEYS.len() as u32), TIP_KEYS[0]);
        assert_eq!(tip_key(367), TIP_KEYS[3]);
    }
}
