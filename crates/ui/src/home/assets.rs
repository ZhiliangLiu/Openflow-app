use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::node_card::ThumbnailCache;
use crate::shell::root::{Navigate, Route};
use crate::state::{AppState, AppStateEvent, UiPreferences};

pub struct AssetLibraryView {
    app_state: Entity<AppState>,

    thumbnails: Option<Entity<ThumbnailCache>>,
    sidebar: bool,
    query: Entity<InputState>,
    entries: Vec<app::AssetEntry>,
    cursor: Option<app::AssetCursor>,
    current: app::AssetPath,
    filter: Option<app::AssetType>,
    generation: u64,
    error: Option<app::AppError>,
    _subscriptions: Vec<Subscription>,
}

impl AssetLibraryView {
    pub fn new_page(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, prefs, false, window, cx)
    }

    pub fn new_sidebar_browser(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, prefs, true, window, cx)
    }

    fn new(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("assets.search.placeholder").into_owned())
        });
        let subscription = cx.subscribe_in(&query, window, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.reload(cx);
            }
        });
        let mut view = Self {
            app_state: app_state.clone(),
            thumbnails: None,
            sidebar,
            query,
            entries: Vec::new(),
            cursor: None,
            current: app::AssetPath::root(),
            filter: None,
            generation: 0,
            error: None,
            _subscriptions: vec![subscription],
        };
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(event, AppStateEvent::ProjectChanged) {
                this.reload(cx);
            }
        });
        view._subscriptions.push(subscription);
        view.reload(cx);
        view
    }

    pub fn with_thumbnails(mut self, thumbnails: Entity<ThumbnailCache>) -> Self {
        self.thumbnails = Some(thumbnails);
        self
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        let query = self.query.read(cx).value().to_string();
        let filter = self.filter;
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut request = app::AssetQuery::default();
            if !query.trim().is_empty() {
                request.text = Some(query);
            }
            if let Some(filter) = filter {
                request.types = app::AssetTypeFilter::Only(filter);
            }
            let result = handle.list_assets(&directory, request).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.generation != generation {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            view.entries = page.entries().to_vec();
                            view.cursor = page.next().cloned();
                        }
                        Err(error) => view.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        let query_text = self.query.read(cx).value().to_string();
        let filter = self.filter;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut request = app::AssetQuery::default();
            request.cursor = Some(cursor);
            if !query_text.trim().is_empty() {
                request.text = Some(query_text);
            }
            if let Some(filter) = filter {
                request.types = app::AssetTypeFilter::Only(filter);
            }
            let result = handle.list_assets(&directory, request).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.generation != generation {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            view.entries.extend(page.entries().iter().cloned());
                            view.cursor = page.next().cloned();
                        }
                        Err(error) => view.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        cx.spawn(async move |this, cx| {
            let Some(files) = rfd::AsyncFileDialog::new().pick_files().await else {
                return;
            };
            let sources = files
                .into_iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            let result = match handle.import_assets(sources, directory) {
                Ok(task) => task.result().await.map(|_| ()),
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = result {
                        view.error = Some(error);
                    }
                    view.reload(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn create_folder(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        cx.spawn(async move |this, cx| {
            let path = format!("{}/{}", directory.as_str(), t!("assets.folder.new_name"));
            let path = app::AssetPath::parse(path.trim_start_matches('/'));
            let result = match path {
                Ok(path) => handle.create_asset_directory(&path).await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = result {
                        view.error = Some(error);
                    }
                    view.reload(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn add_to_canvas(&mut self, entry: app::AssetEntry, cx: &mut Context<Self>) {
        let Some(canvas) = self
            .app_state
            .read(cx)
            .snapshot()
            .canvases()
            .first()
            .map(|state| *state.canvas())
        else {
            self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                "app.no_project",
            )));
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let path = entry.path().clone();
        let Ok(position) = app::Point::new(0.0, 0.0) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = handle
                .add_asset_to_canvas(&canvas, vec![path], position)
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |view, cx| {
                    view.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_entry(&mut self, entry: app::AssetEntry, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(
            entry.asset_type(),
            app::AssetType::Image | app::AssetType::Video
        ) {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let images = self
            .entries
            .iter()
            .filter(|candidate| matches!(candidate.asset_type(), app::AssetType::Image))
            .map(|candidate| candidate.path().clone())
            .collect::<Vec<_>>();
        let target = entry.path().clone();
        cx.spawn_in(window, async move |_this, cx| {
            let mut sources = Vec::new();
            let mut index = 0;
            for path in images {
                if path == target {
                    index = sources.len();
                }
                if let Ok(source) = handle.asset_file_source(&path).await {
                    sources.push(source);
                }
            }
            if matches!(entry.asset_type(), app::AssetType::Video) {
                if let Ok(source) = handle.asset_file_source(&target).await
                    && let Err(error) = cx.update(|window, cx| {
                        crate::home::asset_viewer::open_video_viewer(source, window, cx);
                    })
                {
                    logging::warn!(reason = ?error, "video viewer window closed");
                }
                return;
            }
            if let Err(error) = cx.update(|window, cx| {
                crate::home::asset_viewer::open_image_viewer(sources, index, window, cx);
            }) {
                logging::warn!(reason = ?error, "image viewer window closed");
            }
        })
        .detach();
    }

    fn delete(&mut self, entry: app::AssetEntry, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = entry.path().clone();
        let recursive = matches!(entry.asset_type(), app::AssetType::Directory);
        let name = entry.name().to_owned();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let handle = handle.clone();
            let path = path.clone();
            alert
                .title(t!("assets.delete.title", name = name).into_owned())
                .description(if recursive {
                    t!("assets.delete.folder_body").into_owned()
                } else {
                    t!("assets.delete.body").into_owned()
                })
                .confirm()
                .ok_text(t!("local_models.delete.confirm"))
                .on_ok(move |_, _, cx| {
                    let handle = handle.clone();
                    let path = path.clone();
                    cx.spawn(async move |cx| {
                        if let Err(error) = handle.delete_asset(&path, recursive).await {
                            logging::warn!(reason = ?error, "asset deletion failed");
                            crate::i18n::notify_async_error(cx, &error);
                        }
                        cx.update(|cx| cx.refresh_windows());
                    })
                    .detach();
                    true
                })
        });
    }
}

impl gpui_kit::EventEmitter<Navigate> for AssetLibraryView {}

impl Render for AssetLibraryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.entries.clone();
        let mut grid = v_flex().gap_2();
        for entry in entries {
            let name = entry.name().to_owned();
            let path = entry.path().clone();
            let add_entry = entry.clone();
            let delete_entry = entry.clone();
            grid = grid.child(
                v_flex()
                    .gap_1()
                    .p_2()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius)
                    .child(Label::new(name.clone()).text_sm())
                    .child(
                        Label::new(match entry.asset_type() {
                            app::AssetType::Image => t!("assets.filter.image"),
                            app::AssetType::Video => t!("assets.filter.video"),
                            app::AssetType::Audio => t!("assets.filter.audio"),
                            app::AssetType::Document => t!("assets.filter.document"),
                            app::AssetType::Model3d => t!("assets.filter.model3d"),
                            app::AssetType::Directory => t!("assets.filter.folder"),
                            _ => t!("assets.filter.other"),
                        })
                        .text_xs(),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new(format!("asset-open-{}", path.as_str()))
                                    .ghost()
                                    .xsmall()
                                    .label(t!("assets.action.open"))
                                    .on_click(cx.listener({
                                        let entry = entry.clone();
                                        move |this, _, window, cx| {
                                            this.open_entry(entry.clone(), window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new(format!("asset-add-{}", path.as_str()))
                                    .ghost()
                                    .xsmall()
                                    .label(t!("assets.action.add_to_canvas"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.add_to_canvas(add_entry.clone(), cx);
                                    })),
                            )
                            .child(
                                Button::new(format!("asset-delete-{}", path.as_str()))
                                    .ghost()
                                    .xsmall()
                                    .label(t!("local_models.delete.confirm"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete(delete_entry.clone(), window, cx);
                                    })),
                            ),
                    ),
            );
        }
        v_flex()
            .id("assets-page")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_3()
            .when(!self.sidebar, |view| {
                view.child(Label::new(t!("assets.title")).text_2xl())
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.query).w(px(240.0)))
                    .child(
                        Button::new("assets-new-folder")
                            .ghost()
                            .label(t!("assets.action.new_folder"))
                            .on_click(cx.listener(|this, _, _, cx| this.create_folder(cx))),
                    )
                    .child(
                        Button::new("assets-import")
                            .primary()
                            .label(t!("assets.action.import"))
                            .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                    ),
            )
            .child(
                Label::new(t!("assets.detail.drag_hint"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(v_flex().flex_1().min_h_0().gap_2().child(grid))
            .when(self.cursor.is_some(), |view| {
                view.child(
                    Button::new("assets-load-more")
                        .ghost()
                        .label(t!("assets.action.load_more"))
                        .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                )
            })
            .when(!self.sidebar, |view| {
                view.child(
                    Button::new("assets-back")
                        .ghost()
                        .label(t!("shell.sidebar.home"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(Navigate(Route::Home));
                        })),
                )
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
    }
}
