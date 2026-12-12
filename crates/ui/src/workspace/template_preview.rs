use std::ops::Range;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div,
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
        let highlight = highlight_color(theme.colors.accent.subtle);
        let markdown = preview_markdown(&body, &highlight);
        ScrollRegion::new("template-preview-scroll")
            .child(
                div()
                    .w_full()
                    .p(theme.style.space.panel_padding)
                    .rounded(theme.style.radius.md)
                    .bg(theme.colors.surface.sunken)
                    .border(theme.style.border.width)
                    .border_color(theme.colors.border.subtle)
                    .child(
                        typography(
                            TextView::markdown("template-preview-body", markdown)
                                .selectable(true)
                                .w_full()
                                .min_w_0(),
                            TypographyRole::Body,
                            size,
                            cx,
                        ),
                    ),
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
        let is_builtin = entry
            .as_ref()
            .is_some_and(|entry| entry.scope() == app::TemplateScope::Builtin);
        let title = entry.as_ref().map(|entry| {
            SharedString::from(template_display_name(
                entry.scope(),
                entry.id(),
                entry.display_name(),
            ))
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
        let location = entry.as_ref().and_then(|entry| {
            preview_location(entry.scope(), entry.location())
                .map(|location| SharedString::from(location.to_owned()))
        });
        let show_refresh = entry
            .as_ref()
            .is_none_or(|entry| refresh_visible(entry.scope()));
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
                    .when_some(title, |col, title| {
                        col.child(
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
                                .when(show_refresh, |row| {
                                    row.child(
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
                                    )
                                }),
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
                    })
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

fn template_display_name(scope: app::TemplateScope, id: &str, source_name: &str) -> String {
    if scope == app::TemplateScope::Builtin
        && let Some(key) = builtin_title_key(id)
    {
        return t!(key).into_owned();
    }
    source_name.to_owned()
}

fn builtin_title_key(id: &str) -> Option<&'static str> {
    match id {
        "character/profile" => Some("file_tree.template.builtin.character_profile"),
        "character/variant-state" => Some("file_tree.template.builtin.character_variant_state"),
        "doc/script-scene" => Some("file_tree.template.builtin.doc_script_scene"),
        "doc/storyboard-table" => Some("file_tree.template.builtin.doc_storyboard_table"),
        "framing/location-establishing" => {
            Some("file_tree.template.builtin.framing_location_establishing")
        }
        "lighting/cinematic-mood" => Some("file_tree.template.builtin.lighting_cinematic_mood"),
        "lighting/studio-neutral" => Some("file_tree.template.builtin.lighting_studio_neutral"),
        "location/scene-design" => Some("file_tree.template.builtin.location_scene_design"),
        "portrait/front-closeup" => Some("file_tree.template.builtin.portrait_front_closeup"),
        "prop/design" => Some("file_tree.template.builtin.prop_design"),
        "sheet/character-turnaround" => {
            Some("file_tree.template.builtin.sheet_character_turnaround")
        }
        "sheet/prop-2x2" => Some("file_tree.template.builtin.sheet_prop_2x2"),
        "style/art-direction" => Some("file_tree.template.builtin.style_art_direction"),
        "voice/profile" => Some("file_tree.template.builtin.voice_profile"),
        _ => None,
    }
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
            (LocalePreference::En, "Character profile"),
            (LocalePreference::ZhCn, "人物设定"),
        ];
        for (locale, expected) in locales {
            let _locale_guard = scope_locale(locale, None);
            assert_eq!(
                template_display_name(
                    app::TemplateScope::Builtin,
                    "character/profile",
                    "Character profile"
                ),
                expected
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
        }
    }

    #[test]
    fn every_built_in_template_has_a_title_key() {
        let ids = [
            "character/profile",
            "character/variant-state",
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
        for id in ids {
            assert!(builtin_title_key(id).is_some(), "missing title key for {id}");
        }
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
        assert_eq!(placeholder_ranges("open { brace"), Vec::new());
        assert_eq!(placeholder_ranges("a {x\ny} b"), Vec::new());
    }
}
