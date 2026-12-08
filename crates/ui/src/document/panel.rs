use gpui_kit::base::Selectable;
use gpui_kit::base::text::TextViewState;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::state::{AppState, UiPreferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentViewMode {
    RichText,
    Source,
    Preview,
}

pub struct DocumentPanel {
    path: app::WorkspacePath,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    editor: Entity<TextareaState>,
    document: Option<app::DocumentView>,
    mode: DocumentViewMode,
    error: Option<app::AppError>,
    preview: Entity<TextViewState>,
    autosave_generation: u64,
    conflict: bool,
    status: Option<String>,
}

impl DocumentPanel {
    pub fn open(
        path: app::WorkspacePath,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        let preview = cx.new(|cx| TextViewState::markdown("", cx));
        let handle = app_state.read(cx).handle().clone();
        let open_path = path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.open_document(&open_path).await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    match result {
                        Ok(document) => {
                            let text = document.text().to_string();
                            panel.editor.update(cx, |editor, cx| {
                                editor.set_value(text, window, cx);
                            });
                            panel.document = Some(document);
                        }
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "document panel closed before load completed");
            }
        })
        .detach();
        let panel = Self {
            path,
            app_state,
            prefs,
            editor,
            document: None,
            mode: DocumentViewMode::Source,
            error: None,
            preview,
            autosave_generation: 0,
            conflict: false,
            status: None,
        };
        cx.observe(&panel.editor, |this, _, cx| {
            let text = this.editor.read(cx).value().to_string();
            this.preview
                .update(cx, |preview, cx| preview.set_text(&text, cx));
            this.schedule_autosave(cx);
            cx.notify();
        })
        .detach();
        panel
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.read(cx).autosave() || self.document.is_none() {
            return;
        }
        self.autosave_generation = self.autosave_generation.saturating_add(1);
        let generation = self.autosave_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.autosave_generation == generation && panel.document.is_some() {
                        panel.flush_save(cx).detach();
                    }
                });
            }
        })
        .detach();
    }

    pub fn flush_save(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Task<Result<(), app::AppError>> {
        let Some(document) = self.document.as_ref() else {
            return gpui_kit::Task::ready(Err(app::AppError::new(app::ErrorCode::from_static(
                "app.not_found",
            ))));
        };
        let id = *document.id();
        let text = self.editor.read(cx).value().to_string();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.save_document(&id, text, None).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match &result {
                        Ok(document) => {
                            panel.document = Some(document.clone());
                            panel.conflict = false;
                            panel.status = Some(t!("doc.status.saved").into_owned());
                        }
                        Err(error) => {
                            panel.conflict = error.code().as_str() == "app.conflict";
                            panel.error = Some(error.clone());
                        }
                    }
                    cx.notify();
                });
            }
            result.map(|_| ())
        })
    }

    fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let id = *document.id();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .save_document(
                    &id,
                    String::new(),
                    Some(app::SaveResolution::Reload { edit_revision: 0 }),
                )
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    match result {
                        Ok(document) => {
                            let text = document.text().to_string();
                            panel
                                .editor
                                .update(cx, |editor, cx| editor.set_value(text, window, cx));
                            panel.preview.update(cx, |preview, cx| {
                                preview.set_text(document.text(), cx);
                            });
                            panel.path = document.path().clone();
                            panel.document = Some(document);
                            panel.conflict = false;
                            panel.error = None;
                            panel.status = Some(t!("doc.status.disk_loaded").into_owned());
                        }
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "document reload update failed");
            }
        })
        .detach();
    }

    fn overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let id = *document.id();
        let revision = document.revision().clone();
        let text = self.editor.read(cx).value().to_string();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .save_document(
                    &id,
                    text,
                    Some(app::SaveResolution::Overwrite {
                        observed_revision: Some(revision),
                    }),
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(document) => {
                            panel.document = Some(document);
                            panel.conflict = false;
                            panel.error = None;
                            panel.status = Some(t!("doc.status.saved").into_owned());
                        }
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn reveal_line_column(&mut self, _line: usize, _column: usize, _cx: &mut Context<Self>) {}

    pub fn path(&self) -> &app::WorkspacePath {
        &self.path
    }

    pub fn set_mode(&mut self, mode: DocumentViewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }
}

impl Render for DocumentPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let encoding = self
            .document
            .as_ref()
            .map(|document| match document.encoding() {
                app::TextEncoding::Utf8 => "UTF-8",
                app::TextEncoding::Utf8Bom => "UTF-8 BOM",
                app::TextEncoding::Utf16Le => "UTF-16 LE",
                app::TextEncoding::Utf16Be => "UTF-16 BE",
                _ => "UTF-8",
            })
            .unwrap_or("UTF-8");
        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("doc-rich")
                            .ghost()
                            .label(t!("doc.mode.rich"))
                            .when(self.mode == DocumentViewMode::RichText, |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_mode(DocumentViewMode::RichText, cx);
                            })),
                    )
                    .child(
                        Button::new("doc-source")
                            .ghost()
                            .label(t!("doc.mode.source"))
                            .when(self.mode == DocumentViewMode::Source, |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_mode(DocumentViewMode::Source, cx);
                            })),
                    )
                    .child(
                        Button::new("doc-preview")
                            .ghost()
                            .label(t!("doc.mode.preview"))
                            .when(self.mode == DocumentViewMode::Preview, |button| {
                                button.selected(true)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_mode(DocumentViewMode::Preview, cx);
                            })),
                    )
                    .child(Label::new(encoding).text_xs())
                    .child(
                        Button::new("doc-save")
                            .ghost()
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.flush_save(cx).detach();
                            })),
                    ),
            )
            .child(match self.mode {
                DocumentViewMode::RichText => v_flex()
                    .gap_2()
                    .child(
                        Label::new(t!("doc.rich_unavailable"))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(Textarea::new(&self.editor).h(px(420.0)))
                    .into_any_element(),
                DocumentViewMode::Source => {
                    Textarea::new(&self.editor).h(px(480.0)).into_any_element()
                }
                DocumentViewMode::Preview => TextView::new(&self.preview).into_any_element(),
            })
            .when(self.conflict, |view| {
                let name = self
                    .path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(self.path.as_str())
                    .to_owned();
                view.child(
                    h_flex()
                        .gap_2()
                        .p_2()
                        .border_1()
                        .border_color(cx.theme().danger)
                        .rounded(cx.theme().radius)
                        .child(
                            Label::new(t!("doc.conflict.title", name = name).into_owned())
                                .text_xs(),
                        )
                        .child(
                            Button::new("doc-conflict-reload")
                                .ghost()
                                .label(t!("doc.conflict.reload"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reload_from_disk(window, cx);
                                })),
                        )
                        .child(
                            Button::new("doc-conflict-overwrite")
                                .ghost()
                                .label(t!("doc.conflict.overwrite"))
                                .on_click(cx.listener(|this, _, _, cx| this.overwrite(cx))),
                        ),
                )
            })
            .when_some(self.status.as_ref(), |view, status| {
                view.child(Label::new(status.clone()).text_xs())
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

impl gpui_kit::EventEmitter<()> for DocumentPanel {}
