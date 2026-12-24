use std::ops::Range;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, Overflow, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Window, div,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::builtin_names::{builtin_template_description, builtin_template_name};
use crate::design::icons::{Concept, concept};
use crate::design::toast::Toast;
use crate::design::{
    EmptyState, EmptyStateVariant, IconButton, InlineAlert, ScrollRegion, StatusTone, Surface,
    SurfaceVariant, action_button, text_scale, typography,
};
use crate::format;
use crate::i18n::localize_error;
use crate::state::AppState;

const PREVIEW_PATH_MAX_CHARS: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PreviewRetry {
    #[default]
    Load,
    OpenEditor,
    Reveal,
}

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
    scroll_handle: ScrollHandle,
    loading: bool,
    opening_editor: bool,
    error: Option<app::AppError>,
    retry: PreviewRetry,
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
            scroll_handle: ScrollHandle::new(),
            loading: false,
            opening_editor: false,
            error: None,
            retry: PreviewRetry::Load,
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
        self.scroll_handle = ScrollHandle::new();
        self.loading = false;
        self.opening_editor = false;
        self.error = None;
        self.retry = PreviewRetry::Load;
        self.fetch_generation = self.fetch_generation.wrapping_add(1);
        self.editor_generation = self.editor_generation.wrapping_add(1);
        self.reveal_generation = self.reveal_generation.wrapping_add(1);
        cx.notify();
    }

    pub fn open(&mut self, id: String, cx: &mut Context<Self>) {
        self.template_id = Some(id.clone());
        self.document = None;
        self.scroll_handle = ScrollHandle::new();
        self.loading = true;
        self.opening_editor = false;
        self.error = None;
        self.retry = PreviewRetry::Load;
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
        self.retry = PreviewRetry::Load;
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
                        panel.retry = PreviewRetry::Load;
                    }
                    Err(error) => {
                        panel.document = None;
                        panel.error = Some(error);
                        panel.retry = PreviewRetry::Load;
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
                                panel.retry = PreviewRetry::OpenEditor;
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
            let result = handle.reveal_template(&id).await;
            if let Err(update_error) = this.update(cx, |panel, cx| {
                if panel.reveal_generation != generation
                    || panel.template_id.as_deref() != Some(id.as_str())
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        if panel.error.take().is_some() {
                            panel.retry = PreviewRetry::Load;
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        panel.error = Some(error);
                        panel.retry = PreviewRetry::Reveal;
                        cx.notify();
                    }
                }
            }) {
                logging::warn!(reason = ?update_error, "template reveal error dropped");
            }
        })
        .detach();
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.retry {
            PreviewRetry::Load => self.reload(cx),
            PreviewRetry::OpenEditor => self.edit_in_local_editor(window, cx),
            PreviewRetry::Reveal => self.reveal(cx),
        }
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let muted = theme.colors.text.muted;
        if self.loading {
            return typography(
                div().w_full().p(theme.style.space.panel_padding),
                TypographyRole::Caption,
                size,
                cx,
            )
            .text_color(muted)
            .child(t!("file_tree.template.loading").into_owned())
            .into_any_element();
        }
        if let Some(error) = &self.error {
            let localized = localize_error(error);
            return InlineAlert::new("template-preview-error", localized.message)
                .tone(StatusTone::Danger)
                .when_some(localized.external_quote, |alert, quote| alert.detail(quote))
                .action(
                    action_button("template-preview-retry", true, cx)
                        .label(t!("agent.retry.button"))
                        .on_click(cx.listener(|panel, _, window, cx| {
                            panel.retry(window, cx);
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
        let highlight = highlight_color(theme.colors.accent.subtle);
        let markdown = preview_markdown(&body, &highlight);
        ScrollRegion::new("template-preview-scroll")
            .scroll_handle(self.scroll_handle.clone())
            .scrollbar(true)
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Inset)
                    .padding(theme.style.space.panel_padding)
                    .w_full()
                    .min_w_0()
                    .child(typography(
                        TextView::markdown("template-preview-body", markdown)
                            .style(preview_markdown_style())
                            .selectable(true)
                            .w_full()
                            .min_w_0(),
                        TypographyRole::Body,
                        size,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_identity(
        &self,
        entry: &app::TemplateEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let title = SharedString::from(template_display_name(
            entry.scope(),
            entry.id(),
            entry.display_name(),
        ));
        let description = template_description(entry.scope(), entry.id(), entry.description())
            .map(SharedString::from);
        let kind_label = match entry.kind() {
            app::TemplateKind::Drafting => t!("file_tree.template.kind.drafting").into_owned(),
            app::TemplateKind::Fragment => t!("file_tree.template.kind.fragment").into_owned(),
        };
        let scope_label = match entry.scope() {
            app::TemplateScope::Builtin => t!("file_tree.template.scope.builtin").into_owned(),
            app::TemplateScope::Global => t!("file_tree.template.scope.global").into_owned(),
            app::TemplateScope::Project => t!("file_tree.template.scope.project").into_owned(),
        };
        let location = preview_location(entry.scope(), entry.location()).map(str::to_owned);
        let can_reveal = entry.scope() != app::TemplateScope::Builtin;
        let show_refresh = refresh_visible(entry.scope());
        let refresh_label = SharedString::from(t!("file_tree.action.refresh").into_owned());
        let refresh_tooltip = if self.loading {
            SharedString::from(t!("file_tree.action.refreshing").into_owned())
        } else {
            refresh_label.clone()
        };
        let title_tooltip = title.clone();

        v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.field_detail_gap)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                typography(
                                    div()
                                        .id("template-preview-title")
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(title_tooltip.clone()).build(window, cx)
                                        }),
                                    TypographyRole::PanelTitle,
                                    size,
                                    cx,
                                )
                                .text_color(theme.colors.text.primary)
                                .child(title),
                            )
                            .when(show_refresh, |row| {
                                row.child(
                                    IconButton::new(
                                        "template-preview-refresh",
                                        Icon::new(concept(Concept::Retry)),
                                        refresh_label,
                                    )
                                    .disabled(self.loading || self.template_id.is_none())
                                    .tooltip(refresh_tooltip)
                                    .with_size(Size::Small)
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.reload(cx);
                                    })),
                                )
                            }),
                    )
                    .when_some(description, |column, description| {
                        let description_tooltip = description.clone();
                        column.child(
                            typography(
                                div()
                                    .id("template-preview-description")
                                    .w_full()
                                    .min_w_0()
                                    .line_clamp(2)
                                    .whitespace_normal()
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(description_tooltip.clone())
                                            .build(window, cx)
                                    }),
                                TypographyRole::Body,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.secondary)
                            .child(description),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(Size::XSmall)
                            .child(SharedString::from(kind_label)),
                    )
                    .child(
                        Tag::new()
                            .outline()
                            .with_size(Size::XSmall)
                            .child(SharedString::from(scope_label)),
                    ),
            )
            .when_some(location, |column, location| {
                let location_tooltip = SharedString::from(location.clone());
                let location_label = SharedString::from(preview_path_label(
                    &location,
                    text_scale(cx),
                ));
                column.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(theme.style.space.control_gap)
                        .child(
                            div().flex_1().min_w_0().child(
                                typography(
                                    div()
                                        .id("template-preview-location")
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(location_tooltip.clone()).build(window, cx)
                                        }),
                                    TypographyRole::Code,
                                    size,
                                    cx,
                                )
                                .text_color(theme.colors.text.muted)
                                .child(location_label),
                            ),
                        )
                        .when(can_reveal, |row| {
                            row.child(
                                IconButton::new(
                                    "template-preview-reveal",
                                    Icon::new(concept(Concept::Reveal)),
                                    t!("file_tree.action.reveal").into_owned(),
                                )
                                .with_size(Size::Small)
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    panel.reveal(cx);
                                })),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    fn render_actions(
        &self,
        entry: &app::TemplateEntry,
        template_id: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let edit_label = if entry.scope() == app::TemplateScope::Builtin {
            t!("file_tree.template.action.copy_and_edit").into_owned()
        } else {
            t!("file_tree.template.action.edit_external").into_owned()
        };
        let project_doc_path = (entry.scope() == app::TemplateScope::Project)
            .then(|| app::WorkspacePath::parse(entry.location()).ok())
            .flatten();
        let attach_id = template_id;
        let opening_editor = self.opening_editor;

        v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(theme.style.space.control_gap)
            .pt(theme.style.space.control_gap)
            .border_t(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .child(
                action_button("template-preview-edit-external", !opening_editor, cx)
                    .loading(opening_editor)
                    .w_full()
                    .label(edit_label)
                    .on_click(cx.listener(|panel, _, window, cx| {
                        panel.edit_in_local_editor(window, cx);
                    })),
            )
            .when_some(project_doc_path, |footer, path| {
                footer.child(
                    action_button("template-preview-open-doc", true, cx)
                        .ghost()
                        .w_full()
                        .label(t!("file_tree.template.action.open_in_workspace"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(TemplatePreviewEvent::OpenDocument(path.clone()));
                        })),
                )
            })
            .child(
                action_button("template-preview-attach", true, cx)
                    .primary()
                    .icon(Icon::new(concept(Concept::Add)))
                    .w_full()
                    .label(t!("file_tree.template.action.attach"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(TemplatePreviewEvent::Insert(attach_id.clone()));
                    })),
            )
            .into_any_element()
    }
}

impl Render for TemplatePreviewPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let entry = self
            .document
            .as_ref()
            .map(|document| document.entry().clone());
        v_flex()
            .id("template-preview-panel")
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .when_some(entry.as_ref(), |panel, entry| {
                panel.child(self.render_identity(entry, cx))
            })
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.render_body(cx)),
            )
            .when_some(entry.as_ref(), |panel, entry| {
                let template_id = entry.id().to_owned();
                panel.child(self.render_actions(entry, template_id, cx))
            })
    }
}

fn template_display_name(scope: app::TemplateScope, id: &str, source_name: &str) -> String {
    if scope == app::TemplateScope::Builtin {
        return builtin_template_name(id, source_name);
    }
    source_name.to_owned()
}

fn template_description(
    scope: app::TemplateScope,
    id: &str,
    source_description: &str,
) -> Option<String> {
    let description = if scope == app::TemplateScope::Builtin {
        builtin_template_description(id, source_description)
    } else {
        source_description.to_owned()
    };
    let trimmed = description.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn preview_path_label(location: &str, text_scale: f32) -> String {
    let max_chars = (PREVIEW_PATH_MAX_CHARS as f32 / text_scale.max(1.0)).floor() as usize;
    format::middle_ellipsis(location, max_chars.max(8))
}

fn preview_location(scope: app::TemplateScope, location: &str) -> Option<&str> {
    match scope {
        app::TemplateScope::Builtin => None,
        app::TemplateScope::Global | app::TemplateScope::Project => Some(location),
    }
}

fn refresh_visible(scope: app::TemplateScope) -> bool {
    match scope {
        app::TemplateScope::Builtin => false,
        app::TemplateScope::Global | app::TemplateScope::Project => true,
    }
}

fn highlight_color(color: Hsla) -> String {
    let rgba = color.to_rgb();
    let red = color_channel(rgba.r);
    let green = color_channel(rgba.g);
    let blue = color_channel(rgba.b);
    let alpha = color_channel(rgba.a);
    format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
}

fn color_channel(value: f32) -> u8 {
    (value.clamp(0., 1.) * 255.).round() as u8
}

fn preview_markdown_style() -> TextViewStyle {
    let mut table = StyleRefinement::default();
    table.overflow.x = Some(Overflow::Scroll);
    TextViewStyle::default().table(table)
}

fn preview_markdown(body: &str, highlight: &str) -> String {
    let mut markdown = String::with_capacity(body.len() + 32);
    let mut cursor = 0;
    for range in placeholder_ranges(body) {
        push_literal_markdown(&body[cursor..range.start], &mut markdown);
        markdown.push_str("<mark color=\"");
        markdown.push_str(highlight);
        markdown.push_str("\">");
        push_literal_markdown(&body[range.clone()], &mut markdown);
        markdown.push_str("</mark>");
        cursor = range.end;
    }
    push_literal_markdown(&body[cursor..], &mut markdown);
    markdown
}

fn placeholder_ranges(body: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = body[cursor..].find('{') {
        let start = cursor + offset;
        if let Some(end) = placeholder_end(body, start) {
            ranges.push(start..end);
            cursor = end;
        } else {
            cursor = start + 1;
        }
    }
    ranges
}

fn placeholder_end(body: &str, start: usize) -> Option<usize> {
    let rest = body.get(start..)?;
    let (opening, closing) = if rest.starts_with("{{") {
        ("{{", "}}")
    } else {
        ("{", "}")
    };
    let content_start = start + opening.len();
    let close_offset = body.get(content_start..)?.find(closing)?;
    let end = content_start + close_offset + closing.len();
    let placeholder = body.get(start..end)?;
    (!placeholder.contains('\n') && !placeholder.contains('\r')).then_some(end)
}

fn push_literal_markdown(text: &str, output: &mut String) {
    for character in text.chars() {
        match character {
            '\n' => output.push_str("<br>"),
            '\r' => {}
            character if character.is_ascii_punctuation() => {
                output.push('\\');
                output.push(character);
            }
            character => output.push(character),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_names::builtin_template_description;
    use crate::i18n::{LocalePreference, scope_locale};

    #[test]
    fn built_in_templates_hide_location_and_refresh() {
        assert_eq!(
            preview_location(
                app::TemplateScope::Builtin,
                "builtin://templates/character/profile.md"
            ),
            None
        );
        assert!(!refresh_visible(app::TemplateScope::Builtin));
    }

    #[test]
    fn project_and_global_templates_keep_location_and_refresh() {
        assert_eq!(
            preview_location(app::TemplateScope::Project, ".agents/templates/brief.md"),
            Some(".agents/templates/brief.md")
        );
        assert_eq!(
            preview_location(app::TemplateScope::Global, "templates/brief.md"),
            Some("templates/brief.md")
        );
        assert!(refresh_visible(app::TemplateScope::Project));
        assert!(refresh_visible(app::TemplateScope::Global));
    }

    #[test]
    fn built_in_titles_are_localized_with_a_source_name_fallback() {
        let locales = [
            (
                LocalePreference::En,
                "Character profile",
                "Describe a character’s face, body, default outfit and personality for an entity description.",
            ),
            (
                LocalePreference::ZhCn,
                "人物设定",
                "描写人物的五官、身材、默认服装与性格，用于实体描述。",
            ),
        ];
        for (locale, expected_name, expected_description) in locales {
            let _locale_guard = scope_locale(locale, None);
            assert_eq!(
                template_display_name(
                    app::TemplateScope::Builtin,
                    "character/profile",
                    "Character profile"
                ),
                expected_name
            );
            assert_eq!(
                template_display_name(
                    app::TemplateScope::Builtin,
                    "unknown/template",
                    "Unknown template"
                ),
                "Unknown template"
            );
            assert_eq!(
                template_display_name(
                    app::TemplateScope::Global,
                    "character/profile",
                    "Character profile"
                ),
                "Character profile"
            );
            assert_eq!(
                template_display_name(
                    app::TemplateScope::Project,
                    "character/profile",
                    "Character profile"
                ),
                "Character profile"
            );
            assert_eq!(
                builtin_template_description("character/profile", "Source description"),
                expected_description
            );
            assert_eq!(
                builtin_template_description("unknown/template", "Unknown description"),
                "Unknown description"
            );
        }
    }

    #[test]
    fn every_built_in_template_has_a_title_key() {
        let ids = [
            "character/profile",
            "character/variant-state",
            "doc/idea-bank",
            "doc/script-scene",
            "doc/storyboard-table",
            "framing/location-establishing",
            "lighting/cinematic-mood",
            "lighting/studio-neutral",
            "location/scene-design",
            "portrait/front-closeup",
            "prop/design",
            "sheet/character-turnaround",
            "sheet/prop-2x2",
            "style/art-direction",
            "voice/profile",
        ];
        assert_eq!(ids.len(), 15);
        for locale in [LocalePreference::En, LocalePreference::ZhCn] {
            let _locale_guard = scope_locale(locale, None);
            for id in ids {
                assert!(
                    !template_display_name(app::TemplateScope::Builtin, id, "").is_empty(),
                    "missing title key for {id}"
                );
                assert!(
                    !builtin_template_description(id, "").is_empty(),
                    "missing description key for {id}"
                );
            }
        }
    }

    #[test]
    fn template_descriptions_are_localized_for_builtins_and_trimmed_for_custom() {
        let locales = [
            (
                LocalePreference::En,
                "Describe a character’s face, body, default outfit and personality for an entity description.",
            ),
            (
                LocalePreference::ZhCn,
                "描写人物的五官、身材、默认服装与性格，用于实体描述。",
            ),
        ];
        for (locale, expected_description) in locales {
            let _locale_guard = scope_locale(locale, None);
            assert_eq!(
                template_description(
                    app::TemplateScope::Builtin,
                    "character/profile",
                    "Source description"
                )
                .as_deref(),
                Some(expected_description)
            );
            assert_eq!(
                template_description(
                    app::TemplateScope::Builtin,
                    "unknown/template",
                    "Source description"
                )
                .as_deref(),
                Some("Source description")
            );
            assert_eq!(
                template_description(
                    app::TemplateScope::Global,
                    "character/profile",
                    "  Custom description  "
                )
                .as_deref(),
                Some("Custom description")
            );
            assert_eq!(
                template_description(app::TemplateScope::Project, "custom/brief", "   "),
                None
            );
        }
    }

    #[test]
    fn wide_markdown_tables_scroll_horizontally_in_preview() {
        assert_eq!(
            preview_markdown_style().table.overflow.x,
            Some(Overflow::Scroll)
        );
    }

    #[test]
    fn long_custom_template_paths_elide_the_middle_and_keep_the_file_name() {
        let path = ".agents/templates/custom-category/a-very-long-template-name.md";
        let label = preview_path_label(path, 1.0);
        assert_eq!(label.chars().count(), PREVIEW_PATH_MAX_CHARS);
        assert!(label.starts_with(".agents/"));
        assert!(label.contains('…'));
        assert!(label.ends_with("template-name.md"));
        assert_eq!(
            preview_path_label("templates/brief.md", 1.0),
            "templates/brief.md"
        );
        assert_eq!(preview_path_label(path, 1.5).chars().count(), 26);
    }

    #[test]
    fn placeholders_are_highlighted_and_keep_their_text() {
        let markdown = preview_markdown("一位{年龄}岁，{{ref N}}。", "#11223344");
        assert_eq!(
            markdown,
            "一位<mark color=\"#11223344\">\\{年龄\\}</mark>岁，<mark color=\"#11223344\">\\{\\{ref N\\}\\}</mark>。"
        );
        assert_eq!(placeholder_ranges("a {x} b {{y}} c"), vec![2..5, 8..13]);
    }

    #[test]
    fn literal_markdown_keeps_markup_and_line_breaks_visible() {
        assert_eq!(
            preview_markdown("# *Head*\nnext and {slot}", "#00000000"),
            "\\# \\*Head\\*<br>next and <mark color=\"#00000000\">\\{slot\\}</mark>"
        );
        assert_eq!(
            placeholder_ranges("open { brace"),
            Vec::<std::ops::Range<usize>>::new()
        );
        assert_eq!(
            placeholder_ranges("a {x\ny} b"),
            Vec::<std::ops::Range<usize>>::new()
        );
    }
}
