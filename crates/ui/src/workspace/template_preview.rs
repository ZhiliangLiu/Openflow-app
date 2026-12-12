use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::toast::Toast;
use crate::design::{
    EmptyState, EmptyStateVariant, InlineAlert, ScrollRegion, StatusTone, action_button,
    icon_button, typography,
};
use crate::i18n::localize_error;
use crate::shell::root::control_size;
use crate::state::AppState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplatePreviewEvent {
    Insert(String),
    OpenDocument(app::WorkspacePath),
    TemplatesChanged,
}

impl EventEmitter<TemplatePreviewEvent> for TemplatePreviewPanel {}

pub struct TemplatePreviewPanel {
    app_state: Entity<AppState>,
    focus_handle: FocusHandle,
    template_id: Option<String>,
    document: Option<app::TemplateDocument>,
    loading: bool,
    opening_editor: bool,
    error: Option<app::AppError>,
    fetch_generation: u64,
    editor_generation: u64,
    reveal_generation: u64,
}

impl TemplatePreviewPanel {
    pub fn new(app_state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        Self {
            app_state,
            focus_handle: cx.focus_handle().tab_stop(true),
            template_id: None,
            document: None,
            loading: false,
            opening_editor: false,
            error: None,
            fetch_generation: 0,
            editor_generation: 0,
            reveal_generation: 0,
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub(crate) fn snapshot_ready(&self) -> bool {
        !self.loading && self.document.is_some()
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.template_id = None;
        self.document = None;
        self.loading = false;
        self.opening_editor = false;
        self.error = None;
        self.fetch_generation = self.fetch_generation.wrapping_add(1);
        self.editor_generation = self.editor_generation.wrapping_add(1);
        self.reveal_generation = self.reveal_generation.wrapping_add(1);
        cx.notify();
    }

    pub fn open(&mut self, id: String, cx: &mut Context<Self>) {
        self.template_id = Some(id.clone());
        self.document = None;
        self.loading = true;
        self.opening_editor = false;
        self.error = None;
        self.editor_generation = self.editor_generation.wrapping_add(1);
        self.reveal_generation = self.reveal_generation.wrapping_add(1);
        cx.notify();
        self.fetch(id, cx);
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.template_id.clone() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();
        self.fetch(id, cx);
    }

    fn fetch(&mut self, id: String, cx: &mut Context<Self>) {
        self.fetch_generation = self.fetch_generation.wrapping_add(1);
        let generation = self.fetch_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let result = handle.read_template(&id).await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.fetch_generation != generation
                    || panel.template_id.as_deref() != Some(id.as_str())
                {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok(document) => {
                        panel.document = Some(document);
                        panel.error = None;
                    }
                    Err(error) => {
                        panel.document = None;
                        panel.error = Some(error);
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "template preview released before load");
            }
        })
        .detach();
    }

    fn edit_in_local_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.template_id.clone() else {
            return;
        };
        if self.opening_editor {
            return;
        }
        self.opening_editor = true;
        self.editor_generation = self.editor_generation.wrapping_add(1);
        let generation = self.editor_generation;
        cx.notify();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.open_template_in_editor(&id).await;
            if let Err(error) = cx.update(|window, cx| {
                if let Some(panel) = this.upgrade() {
                    panel.update(cx, |panel, cx| {
                        if panel.editor_generation != generation
                            || panel.template_id.as_deref() != Some(id.as_str())
                        {
                            return;
                        }
                        panel.opening_editor = false;
                        match result {
                            Ok(entry) => {
                                Toast::success(
                                    t!(
                                        "file_tree.template.toast.opened_editor",
                                        location = entry.location()
                                    )
                                    .into_owned(),
                                )
                                .push(window, cx);
                                cx.emit(TemplatePreviewEvent::TemplatesChanged);
                                panel.reload(cx);
                            }
                            Err(error) => {
                                panel.error = Some(error);
                                cx.notify();
                            }
                        }
                    });
                }
            }) {
                logging::warn!(reason = ?error, "template preview edit result dropped");
            }
        })
        .detach();
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.template_id.clone() else {
            return;
        };
        self.reveal_generation = self.reveal_generation.wrapping_add(1);
        let generation = self.reveal_generation;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            if let Err(error) = handle.reveal_template(&id).await
                && let Err(update_error) = this.update(cx, |panel, cx| {
                    if panel.reveal_generation != generation
                        || panel.template_id.as_deref() != Some(id.as_str())
                    {
                        return;
                    }
                    panel.error = Some(error);
                    cx.notify();
                })
            {
                logging::warn!(reason = ?update_error, "template reveal error dropped");
            }
        })
        .detach();
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        if self.loading {
            return typography(div().p_2(), TypographyRole::Caption, size, cx)
                .text_color(muted)
                .child(t!("file_tree.template.loading").into_owned())
                .into_any_element();
        }
        if let Some(error) = &self.error {
            return InlineAlert::new("template-preview-error", localize_error(error).message)
                .tone(StatusTone::Danger)
                .action(
                    action_button("template-preview-retry", true, cx)
                        .outline()
                        .xsmall()
                        .label(t!("agent.retry.button"))
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.reload(cx);
                        })),
                )
                .into_any_element();
        }
        let Some(document) = &self.document else {
            return EmptyState::new(
                "template-preview-empty",
                Icon::new(concept(Concept::Document)),
                t!("file_tree.template.preview_empty").into_owned(),
            )
            .variant(EmptyStateVariant::Compact)
            .into_any_element();
        };
        let body = document.body().to_owned();
        ScrollRegion::new("template-preview-scroll")
            .child(
                typography(
                    div()
                        .w_full()
                        .p(theme.style.space.panel_padding)
                        .rounded(theme.style.radius.md)
                        .bg(theme.colors.surface.sunken)
                        .border(theme.style.border.width)
                        .border_color(theme.colors.border.subtle),
                    TypographyRole::Body,
                    size,
                    cx,
                )
                .child(SharedString::from(body)),
            )
            .into_any_element()
    }
}

impl Render for TemplatePreviewPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        let entry = self
            .document
            .as_ref()
            .map(|document| document.entry().clone());
        let title: SharedString = entry
            .as_ref()
            .map(|entry| SharedString::from(entry.display_name().to_owned()))
            .unwrap_or_else(|| {
                SharedString::from(t!("file_tree.template.preview_title").into_owned())
            });
        let kind_label = entry.as_ref().map(|entry| match entry.kind() {
            app::TemplateKind::Drafting => t!("file_tree.template.kind.drafting").into_owned(),
            app::TemplateKind::Fragment => t!("file_tree.template.kind.fragment").into_owned(),
        });
        let scope_label = entry.as_ref().map(|entry| match entry.scope() {
            app::TemplateScope::Builtin => t!("file_tree.template.scope.builtin").into_owned(),
            app::TemplateScope::Global => t!("file_tree.template.scope.global").into_owned(),
            app::TemplateScope::Project => t!("file_tree.template.scope.project").into_owned(),
        });
        let location = entry
            .as_ref()
            .map(|entry| SharedString::from(entry.location().to_owned()));
        let is_builtin = entry
            .as_ref()
            .is_some_and(|entry| entry.scope() == app::TemplateScope::Builtin);
        let project_doc_path = entry.as_ref().and_then(|entry| {
            (entry.scope() == app::TemplateScope::Project)
                .then(|| app::WorkspacePath::parse(entry.location()).ok())
                .flatten()
        });
        let can_reveal = entry
            .as_ref()
            .is_some_and(|entry| entry.scope() != app::TemplateScope::Builtin);
        let edit_label = if is_builtin {
            t!("file_tree.template.action.copy_and_edit").into_owned()
        } else {
            t!("file_tree.template.action.edit_external").into_owned()
        };
        let template_id = entry.as_ref().map(|entry| entry.id().to_owned());
        let opening_editor = self.opening_editor;
        let btn_size = control_size(cx);

        v_flex()
            .id("template-preview-panel")
            .size_full()
            .min_h_0()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                typography(
                                    div().min_w_0().truncate(),
                                    TypographyRole::PanelTitle,
                                    size,
                                    cx,
                                )
                                .child(title),
                            )
                            .child(
                                icon_button(
                                    "template-preview-refresh",
                                    Icon::new(concept(Concept::Retry)).xsmall(),
                                    t!("file_tree.action.refresh").into_owned(),
                                    !self.loading && self.template_id.is_some(),
                                    cx,
                                )
                                .xsmall()
                                .on_click(cx.listener(
                                    |panel, _, _, cx| {
                                        panel.reload(cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .when_some(kind_label, |row, label| {
                                row.child(
                                    Tag::new()
                                        .outline()
                                        .with_size(Size::XSmall)
                                        .child(SharedString::from(label)),
                                )
                            })
                            .when_some(scope_label, |row, label| {
                                row.child(
                                    Tag::new()
                                        .outline()
                                        .with_size(Size::XSmall)
                                        .child(SharedString::from(label)),
                                )
                            }),
                    )
                    .when_some(location, |col, path| {
                        col.child(
                            typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Metadata,
                                size,
                                cx,
                            )
                            .text_color(muted)
                            .child(path),
                        )
                    }),
            )
            .child(v_flex().flex_1().min_h_0().child(self.render_body(cx)))
            .when_some(template_id, |col, id| {
                let attach_id = id.clone();
                col.child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            action_button("template-preview-attach", true, cx)
                                .primary()
                                .with_size(btn_size)
                                .label(t!("file_tree.template.action.attach"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(TemplatePreviewEvent::Insert(attach_id.clone()));
                                })),
                        )
                        .child(
                            action_button("template-preview-edit-external", !opening_editor, cx)
                                .outline()
                                .with_size(btn_size)
                                .label(edit_label)
                                .on_click(cx.listener(|panel, _, window, cx| {
                                    panel.edit_in_local_editor(window, cx);
                                })),
                        )
                        .when_some(project_doc_path, |row, path| {
                            row.child(
                                action_button("template-preview-open-doc", true, cx)
                                    .ghost()
                                    .with_size(btn_size)
                                    .label(t!("file_tree.template.action.open_in_workspace"))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(TemplatePreviewEvent::OpenDocument(path.clone()));
                                    })),
                            )
                        })
                        .when(can_reveal, |row| {
                            row.child(
                                icon_button(
                                    "template-preview-reveal",
                                    Icon::new(concept(Concept::Reveal)).xsmall(),
                                    t!("file_tree.action.reveal").into_owned(),
                                    true,
                                    cx,
                                )
                                .xsmall()
                                .on_click(cx.listener(
                                    |panel, _, _, cx| {
                                        panel.reveal(cx);
                                    },
                                )),
                            )
                        }),
                )
            })
    }
}
