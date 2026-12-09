use std::path::{Component, Path};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::text::TextViewState;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Selectable, Sizable, Size, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::{
    action_button, alert_dialog_style, dialog_footer, dialog_width, textarea_style, typography,
};
use crate::state::{AppState, ErrorCenter, UiPreferences};
use crate::workspace::confirm_workspace_action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentViewMode {
    RichText,
    Source,
    Preview,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocumentDirtyChanged;

pub struct DocumentPanel {
    path: app::WorkspacePath,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    editor: Entity<TextareaState>,
    preview: Entity<TextViewState>,
    document: Option<app::DocumentView>,
    mode: DocumentViewMode,
    error: Option<app::AppError>,
    status: Option<String>,
    saved_text: Arc<str>,
    dirty: bool,
    conflict: bool,
    autosave_task: Option<Task<()>>,
    window_handle: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl DocumentPanel {
    pub fn open(
        path: app::WorkspacePath,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let window_handle = window.window_handle();
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        let preview = cx.new(|cx| {
            TextViewState::markdown("", cx)
                .selectable(true)
                .scrollable(true)
        });
        let handle = app_state.read(cx).handle().clone();
        let open_path = path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.open_document(&open_path).await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    match result {
                        Ok(document) => panel.apply_loaded_document(document, window, cx),
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "document panel closed before load completed");
            }
        })
        .detach();
        let mut panel = Self {
            path,
            app_state,
            prefs,
            editor,
            preview,
            document: None,
            mode: DocumentViewMode::Source,
            error: None,
            status: None,
            saved_text: Arc::from(""),
            dirty: false,
            conflict: false,
            autosave_task: None,
            window_handle,
            _subscriptions: Vec::new(),
        };
        let subscription = cx.subscribe(&panel.editor, |this, _, event: &InputEvent, cx| {
            this.on_editor_event(event, cx);
            if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                cx.notify();
            }
        });
        panel._subscriptions.push(subscription);
        panel
    }

    fn apply_loaded_document(
        &mut self,
        document: app::DocumentView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = document.text().to_string();
        self.editor
            .update(cx, |editor, cx| editor.set_value(text, window, cx));
        self.saved_text = document.text().clone();
        self.path = document.path().clone();
        self.document = Some(document);
        self.conflict = false;
        self.refresh_dirty(cx);
        self.sync_preview(cx);
    }

    fn on_editor_event(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !changes_text(event) {
            return;
        }
        self.refresh_dirty(cx);
        self.sync_preview(cx);
        if self.dirty {
            self.schedule_autosave(cx);
        }
    }

    fn refresh_dirty(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).text();
        let dirty =
            text.len() != self.saved_text.len() || !text.chars().eq(self.saved_text.chars());
        if self.dirty != dirty {
            self.dirty = dirty;
            cx.emit(DocumentDirtyChanged);
            cx.notify();
        }
    }

    fn sync_preview(&mut self, cx: &mut Context<Self>) {
        if self.mode != DocumentViewMode::Preview {
            return;
        }
        let text = self.editor.read(cx).text().to_string();
        self.preview
            .update(cx, |preview, cx| preview.set_text(&text, cx));
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.read(cx).autosave()
            || self.document.is_none()
            || !self.dirty
            || self.conflict
        {
            return;
        }
        self.autosave_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.dirty && !panel.conflict && panel.document.is_some() {
                        panel.flush_save(cx).detach();
                    }
                });
            }
        }));
    }

    pub fn flush_save(&mut self, cx: &mut Context<Self>) -> Task<Result<(), app::AppError>> {
        let Some(document) = self.document.as_ref() else {
            return Task::ready(Err(app::AppError::new(app::ErrorCode::from_static(
                "app.not_found",
            ))));
        };
        if !self.dirty {
            return Task::ready(Ok(()));
        }
        self.conflict = false;
        let id = *document.id();
        let text = self.editor.read(cx).value().to_string();
        let handle = self.app_state.read(cx).handle().clone();
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let result = handle.save_document(&id, text, None).await;
            if let Some(this) = this.upgrade() {
                let conflict = this.update(cx, |panel, cx| panel.apply_save_result(&result, cx));
                if let Some(name) = conflict {
                    open_conflict_dialog(this, name, window_handle, cx);
                }
            }
            result.map(|_| ())
        })
    }

    fn apply_save_result(
        &mut self,
        result: &Result<app::DocumentView, app::AppError>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        match result {
            Ok(document) => {
                self.saved_text = document.text().clone();
                self.path = document.path().clone();
                self.document = Some(document.clone());
                self.conflict = false;
                self.error = None;
                self.status = Some(t!("doc.status.saved").into_owned());
                self.refresh_dirty(cx);
                cx.notify();
                None
            }
            Err(error) => {
                let was_conflict = self.conflict;
                self.status = None;
                self.conflict = error.code().as_str() == "app.conflict";
                self.error = Some(error.clone());
                cx.notify();
                (self.conflict && !was_conflict).then(|| self.file_name())
            }
        }
    }

    fn file_name(&self) -> String {
        self.path
            .as_str()
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(self.path.as_str())
            .to_owned()
    }

    fn confirm_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.entity();
        window.open_alert_dialog(cx, move |alert, window, cx| {
            let panel = panel.clone();
            confirm_workspace_action(
                alert,
                t!("doc.conflict.reload_title").into(),
                t!("doc.conflict.reload").into(),
                false,
                window,
                cx,
            )
            .description(t!("doc.conflict.reload_body").into_owned())
            .on_ok(move |_, window, cx| {
                panel.update(cx, |panel, cx| panel.reload_from_disk(window, cx));
                true
            })
        });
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
                            panel.apply_loaded_document(document, window, cx);
                            panel.error = None;
                            panel.status = Some(t!("doc.status.disk_loaded").into_owned());
                        }
                        Err(error) => {
                            panel.status = None;
                            panel.error = Some(error);
                        }
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "document reload update failed");
            }
        })
        .detach();
    }

    fn confirm_overwrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.file_name();
        let panel = cx.entity();
        window.open_alert_dialog(cx, move |alert, window, cx| {
            let panel = panel.clone();
            confirm_workspace_action(
                alert,
                t!("doc.overwrite.title", name = name.clone()).into(),
                t!("doc.overwrite.confirm").into(),
                true,
                window,
                cx,
            )
            .description(t!("doc.overwrite.body").into_owned())
            .on_ok(move |_, _, cx| {
                panel.update(cx, |panel, cx| panel.overwrite(cx));
                true
            })
        });
    }

    fn overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let id = *document.id();
        let revision = document.revision().clone();
        let text = self.editor.read(cx).value().to_string();
        let handle = self.app_state.read(cx).handle().clone();
        let window_handle = self.window_handle;
        self.conflict = false;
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
                let conflict = this.update(cx, |panel, cx| panel.apply_save_result(&result, cx));
                if let Some(name) = conflict {
                    open_conflict_dialog(this, name, window_handle, cx);
                }
            }
        })
        .detach();
    }

    fn save_copy(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let id = *document.id();
        let text = self.editor.read(cx).value().to_string();
        let file_name = copy_file_name(self.path.as_str());
        let Some(project_directory) = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf())
        else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let target = match handle.select_save_file(file_name).await {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            panel.status = None;
                            panel.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let Some(relative) = project_relative(&project_directory, target.path()) else {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        panel.status = None;
                        panel.error = Some(app::AppError::new(app::ErrorCode::from_static(
                            "app.invalid_path",
                        )));
                        cx.notify();
                    });
                }
                return;
            };
            let result = handle
                .save_document(&id, text, Some(app::SaveResolution::SaveCopy(relative)))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(_) => {
                            panel.error = None;
                            panel.status = Some(t!("doc.status.copy_saved").into_owned());
                        }
                        Err(error) => {
                            panel.status = None;
                            panel.error = Some(error);
                        }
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

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn set_mode(&mut self, mode: DocumentViewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.sync_preview(cx);
        cx.notify();
    }
}

fn open_conflict_dialog(
    panel: Entity<DocumentPanel>,
    name: String,
    window_handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) {
    let opened = window_handle.update(cx, move |_, window, cx| {
        window.open_alert_dialog(cx, move |alert, window, cx| {
            let reload_panel = panel.clone();
            let copy_panel = panel.clone();
            let overwrite_panel = panel.clone();
            let size = cx.global::<AppTheme>().style.default_size;
            alert_dialog_style(alert, dialog_width(px(456.), window), cx)
                .centered()
                .title(
                    typography(div(), TypographyRole::ModalTitle, size, cx)
                        .child(t!("doc.conflict.title", name = name.clone()).into_owned()),
                )
                .description(t!("doc.conflict.body").into_owned())
                .footer(
                    dialog_footer(DialogFooter::new(), cx)
                        .child(
                            action_button("doc-conflict-cancel", true, cx)
                                .outline()
                                .label(t!("doc.conflict.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            action_button("doc-conflict-reload", true, cx)
                                .outline()
                                .label(t!("doc.conflict.reload"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    reload_panel.update(cx, |panel, cx| {
                                        panel.confirm_reload(window, cx);
                                    });
                                }),
                        )
                        .child(
                            action_button("doc-conflict-save-copy", true, cx)
                                .outline()
                                .label(t!("doc.conflict.save_copy"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    copy_panel.update(cx, |panel, cx| panel.save_copy(cx));
                                }),
                        )
                        .child(
                            action_button("doc-conflict-overwrite", true, cx)
                                .danger()
                                .label(t!("doc.conflict.overwrite"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    overwrite_panel.update(cx, |panel, cx| {
                                        panel.confirm_overwrite(window, cx);
                                    });
                                }),
                        ),
                )
        });
    });
    if let Err(error) = opened {
        logging::warn!(reason = ?error, "document conflict dialog could not open");
    }
}

fn changes_text(event: &InputEvent) -> bool {
    match event {
        InputEvent::Change => true,
        InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => false,
    }
}

fn is_external_link(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once("://") else {
        return false;
    };
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

fn markdown_image_source(uri: &SharedUri) -> ImageSource {
    if uri.starts_with("data:image/") {
        ImageSource::Resource(Resource::Uri(uri.clone()))
    } else {
        ImageSource::Custom(Arc::new(|_, _| None))
    }
}

fn project_relative(project_directory: &Path, target: &Path) -> Option<app::WorkspacePath> {
    let relative = target.strip_prefix(project_directory).ok()?;
    let mut segments = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(segment) => segments.push(segment.to_str()?),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    app::WorkspacePath::parse(&segments.join("/")).ok()
}

fn copy_file_name(path: &str) -> String {
    let name = path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or("document.md");
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} copy.{extension}"),
        _ => format!("{name} copy"),
    }
}

impl Render for DocumentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let loaded = self.document.is_some();
        let handle = self.app_state.read(cx).handle().clone();
        let theme = cx.global::<AppTheme>();
        let size = Size::XSmall;
        let modes = [
            (DocumentViewMode::RichText, "doc-rich", "doc.mode.rich"),
            (DocumentViewMode::Source, "doc-source", "doc.mode.source"),
            (DocumentViewMode::Preview, "doc-preview", "doc.mode.preview"),
        ];
        let editor = || {
            textarea_style(
                Textarea::new(&self.editor),
                loaded,
                self.editor.read(cx).focus_handle(cx).is_focused(window),
                false,
                cx,
            )
            .flex_1()
            .min_h_0()
            .when(self.mode == DocumentViewMode::Source, |editor| {
                typography(editor, TypographyRole::Code, theme.style.default_size, cx)
            })
        };
        v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.colors.surface.canvas)
            .child(
                h_flex()
                    .min_h_9()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .bg(theme.colors.surface.panel)
                    .border_b(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .child(
                        typography(div(), TypographyRole::PanelTitle, size, cx)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.file_name()),
                    )
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_0p5()
                            .p_0p5()
                            .flex_wrap()
                            .items_center()
                            .rounded(theme.style.radius.md)
                            .bg(theme.colors.state.hover)
                            .children(modes.into_iter().map(|(mode, id, key)| {
                                action_button(id, true, cx)
                                    .ghost()
                                    .with_size(size)
                                    .selected(self.mode == mode)
                                    .label(t!(key))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.set_mode(mode, cx)),
                                    )
                            })),
                    )
                    .child(
                        action_button("doc-save", self.dirty && loaded, cx)
                            .ghost()
                            .with_size(size)
                            .label(t!("doc.action.save"))
                            .on_click(cx.listener(|this, _, _, cx| this.flush_save(cx).detach())),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p(theme.style.space.panel_padding)
                    .child(match self.mode {
                        DocumentViewMode::RichText => v_flex()
                            .flex_1()
                            .min_h_0()
                            .gap_2()
                            .child(
                                Label::new(t!("doc.rich_unavailable"))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(editor())
                            .into_any_element(),
                        DocumentViewMode::Source => editor().into_any_element(),
                        DocumentViewMode::Preview => TextView::new(&self.preview)
                            .flex_1()
                            .min_h_0()
                            .image_source(markdown_image_source)
                            .on_link_click(move |url, _, _, cx| {
                                if !is_external_link(url.as_ref()) {
                                    return;
                                }
                                let handle = handle.clone();
                                let url = url.to_string();
                                cx.spawn(async move |cx| {
                                    if let Err(error) = handle.open_url(&url).await {
                                        cx.update(|cx| {
                                            ErrorCenter::report("document.preview_link", error, cx);
                                        });
                                    }
                                })
                                .detach();
                            })
                            .into_any_element(),
                    }),
            )
            .child(
                h_flex()
                    .min_h_6()
                    .px_2()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .border_t(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .bg(theme.colors.surface.panel)
                    .text_color(theme.colors.text.muted)
                    .child(Label::new(encoding).text_xs())
                    .when(self.dirty, |row| {
                        row.child(
                            Label::new(t!("doc.status.unsaved"))
                                .text_xs()
                                .text_color(theme.colors.status.warning),
                        )
                    }),
            )
            .when_some(self.status.as_ref(), |view, status| {
                view.child(
                    Label::new(status.clone())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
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

impl gpui_kit::EventEmitter<DocumentDirtyChanged> for DocumentPanel {}

#[cfg(test)]
mod tests {
    use super::{changes_text, copy_file_name, is_external_link, project_relative};
    use gpui_kit::component::input::InputEvent;
    use std::path::Path;

    #[test]
    fn editor_events_only_report_text_changes() {
        assert!(changes_text(&InputEvent::Change));
        assert!(!changes_text(&InputEvent::Focus));
        assert!(!changes_text(&InputEvent::Blur));
        assert!(!changes_text(&InputEvent::PressEnter {
            secondary: false,
            shift: false,
        }));
    }

    #[test]
    fn only_web_links_open_externally() {
        assert!(is_external_link("https://example.com/notes"));
        assert!(is_external_link("HTTPS://example.com"));
        assert!(is_external_link("http://example.com"));
        assert!(!is_external_link("#heading"));
        assert!(!is_external_link("notes/other.md"));
        assert!(!is_external_link("mailto:someone@example.com"));
        assert!(!is_external_link("file:///etc/passwd"));
    }

    #[test]
    fn save_copy_target_must_stay_inside_the_project() {
        let project = Path::new("/projects/one");
        let inside = project_relative(project, Path::new("/projects/one/notes/notes copy.md"));
        assert_eq!(
            inside.as_ref().map(|path| path.as_str()),
            Some("notes/notes copy.md")
        );
        assert!(project_relative(project, Path::new("/projects/two/notes.md")).is_none());
        assert!(project_relative(project, Path::new("/projects/one/../two/notes.md")).is_none());
    }

    #[test]
    fn copy_names_keep_the_extension() {
        assert_eq!(copy_file_name("notes/plan.md"), "plan copy.md");
        assert_eq!(copy_file_name("notes/README"), "README copy");
        assert_eq!(copy_file_name(""), "document copy.md");
    }
}
