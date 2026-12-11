use std::ops::Range;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::{
    EmptyState, EmptyStateVariant, Field, InlineAlert, Row, ScrollRegion, StatusTone, icon_button,
    input_style, tab_style, typography,
};
use crate::state::{AppState, ErrorCenter};

pub struct SemanticInspector {
    app_state: Entity<AppState>,
    selected: Option<String>,
    selected_variant: Option<String>,
    name_input: Entity<InputState>,
    alias_input: Entity<InputState>,
    last_saved_name: String,
    last_saved_aliases: Vec<String>,
    snapshot_version: Option<u64>,
    error: Option<SharedString>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl SemanticInspector {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("workspace.inspector.name").into_owned())
        });
        let alias_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.alias_placeholder").into_owned())
        });
        let name_subscription = cx.subscribe_in(
            &name_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change | InputEvent::Focus => cx.notify(),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.commit_name(window, cx),
            },
        );
        let alias_subscription = cx.subscribe_in(
            &alias_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add_alias(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let state_subscription = cx.subscribe_in(
            &app_state,
            window,
            |this, _, event: &crate::state::AppStateEvent, window, cx| match event {
                crate::state::AppStateEvent::ProjectChanged => {
                    this.clear(window, cx);
                }
                crate::state::AppStateEvent::SnapshotReplaced => {
                    this.sync_from_snapshot(window, cx);
                }
                crate::state::AppStateEvent::ProjectsListChanged
                | crate::state::AppStateEvent::CanvasChanged { .. }
                | crate::state::AppStateEvent::CanvasSaveStateChanged { .. }
                | crate::state::AppStateEvent::DocumentChanged
                | crate::state::AppStateEvent::NodeRunBatchUpdated { .. }
                | crate::state::AppStateEvent::TasksUpdated
                | crate::state::AppStateEvent::PendingInteractionsUpdated
                | crate::state::AppStateEvent::ExternalChange { .. }
                | crate::state::AppStateEvent::CapabilitiesChanged
                | crate::state::AppStateEvent::LocalModelsChanged
                | crate::state::AppStateEvent::SettingsChanged
                | crate::state::AppStateEvent::RepositoryChanged
                | crate::state::AppStateEvent::TrashChanged
                | crate::state::AppStateEvent::UpdateChanged => {}
            },
        );
        let observed = cx.observe_in(&app_state, window, |this, _, window, cx| {
            let version = this.app_state.read(cx).semantic_snapshot_version();
            if version != this.snapshot_version {
                this.sync_from_snapshot(window, cx);
            }
        });
        Self {
            app_state,
            selected: None,
            selected_variant: None,
            name_input,
            alias_input,
            last_saved_name: String::new(),
            last_saved_aliases: Vec::new(),
            snapshot_version: None,
            error: None,
            saving: false,
            _subscriptions: vec![
                name_subscription,
                alias_subscription,
                state_subscription,
                observed,
            ],
        }
    }

    pub fn select(
        &mut self,
        address: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let address = address.into();
        let variant = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| default_variant(snapshot, &address));
        self.selected = Some(address);
        self.selected_variant = variant;
        self.error = None;
        self.sync_from_snapshot(window, cx);
        cx.notify();
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = None;
        self.selected_variant = None;
        self.last_saved_name.clear();
        self.last_saved_aliases.clear();
        self.error = None;
        self.name_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.alias_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
    }

    pub fn selected_address(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn edit_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_input.update(cx, |input, cx| {
            input.set_value(name.into(), window, cx);
        });
        self.commit_name(window, cx);
    }

    pub fn add_alias_value(
        &mut self,
        alias: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.alias_input.update(cx, |input, cx| {
            input.set_value(alias.into(), window, cx);
        });
        self.add_alias(window, cx);
    }

    fn sync_from_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        self.snapshot_version = snapshot.as_ref().map(|snapshot| snapshot.version());
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        let Some(row) = snapshot.row(&address) else {
            return;
        };
        let name = row.display_name().to_owned();
        let aliases = row.aliases().to_vec();
        let variant = self
            .selected_variant
            .clone()
            .filter(|variant| variant_exists(&snapshot, &address, variant))
            .or_else(|| default_variant(&snapshot, &address));
        self.selected_variant = variant;
        let focused = self.name_input.read(cx).focus_handle(cx).is_focused(window);
        if !focused && self.name_input.read(cx).value() != name {
            self.name_input.update(cx, |input, cx| {
                input.set_value(name.clone(), window, cx);
            });
        }
        self.last_saved_name = name;
        self.last_saved_aliases = aliases;
        cx.notify();
    }

    fn selected_row(&self, cx: &App) -> Option<app::SymbolRow> {
        let address = self.selected.as_deref()?;
        self.app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| snapshot.row(address).cloned())
    }

    fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if self.selected.is_none() {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let name = self.name_input.read(cx).value().trim().to_owned();
        if name == self.last_saved_name {
            return;
        }
        if let Some(message) = validate_name(&name) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let Some(range) = entity_name_value_range(&source) else {
            self.error = Some(t!("workspace.inspector.diagnostic_name_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let replacement = escape_xml_attribute(&name);
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            name,
            self.last_saved_aliases.clone(),
            window,
            cx,
        );
    }

    fn add_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if self.selected.is_none() {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let alias = self.alias_input.read(cx).value().trim().to_owned();
        if let Some(message) = validate_alias(&self.last_saved_aliases, &alias) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let mut aliases = self.last_saved_aliases.clone();
        aliases.push(alias);
        let Some((range, replacement)) = alias_replacement(&source, &aliases) else {
            self.error = Some(t!("workspace.inspector.diagnostic_alias_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            self.last_saved_name.clone(),
            aliases,
            window,
            cx,
        );
        if self.saving {
            self.alias_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        }
    }

    fn remove_alias(&mut self, alias: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let aliases = self
            .last_saved_aliases
            .iter()
            .filter(|existing| existing.as_str() != alias)
            .cloned()
            .collect::<Vec<_>>();
        let Some((range, replacement)) = alias_replacement(&source, &aliases) else {
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            self.last_saved_name.clone(),
            aliases,
            window,
            cx,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The inspector commits one text patch with the state it updates."
    )]
    fn commit_patch(
        &mut self,
        file: &str,
        range: Range<usize>,
        expected: String,
        replacement: String,
        name: String,
        aliases: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = match app::WorkspacePath::parse(file) {
            Ok(path) => path,
            Err(error) => {
                ErrorCenter::report("workspace.inspector", error.into(), cx);
                return;
            }
        };
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(file) else {
            return;
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let transaction = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::text(
            path,
            revision,
            range,
            expected,
            replacement,
        ));
        self.saving = true;
        self.error = None;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .commit_project_edit(transaction, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.last_saved_name = name;
                        inspector.last_saved_aliases = aliases;
                    }
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector update failed");
            }
        })
        .detach();
    }

    fn select_variant(&mut self, variant: String, cx: &mut Context<Self>) {
        if self.selected_variant.as_deref() != Some(variant.as_str()) {
            self.selected_variant = Some(variant);
            cx.notify();
        }
    }

    fn render_header(
        &self,
        row: &app::SymbolRow,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let focused = self.name_input.read(cx).focus_handle(cx).is_focused(window);
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                Field::new(t!("workspace.inspector.name")).child(input_style(
                    Input::new(&self.name_input)
                        .w_full()
                        .aria_label(t!("workspace.inspector.name").into_owned()),
                    size,
                    !self.saving,
                    focused,
                    false,
                    cx,
                )),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(entity_kind_label(row)),
                    )
                    .child(
                        typography(
                            div().flex_1().min_w_0().truncate(),
                            TypographyRole::Code,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(row.root().as_str().to_owned()),
                    ),
            )
            .into_any_element()
    }
}

fn entity_kind_label(row: &app::SymbolRow) -> SharedString {
    match row.category() {
        app::SymbolCategory::Entity => match row.entity_kind().map(|kind| kind.as_str()) {
            Some("character") => t!("workspace.inspector.kind.character").into(),
            Some("location") => t!("workspace.inspector.kind.location").into(),
            Some("prop") => t!("workspace.inspector.kind.prop").into(),
            Some("style") => t!("workspace.inspector.kind.style").into(),
            Some("voice") => t!("workspace.inspector.kind.voice").into(),
            Some("other") | None => t!("workspace.inspector.kind.other").into(),
            Some(_) => t!("workspace.inspector.kind.other").into(),
        },
        app::SymbolCategory::GenerationNode => t!("workspace.library.kind.generation_node").into(),
        app::SymbolCategory::Document => t!("workspace.library.kind.document").into(),
        app::SymbolCategory::Project
        | app::SymbolCategory::Variant
        | app::SymbolCategory::Media
        | app::SymbolCategory::Section
        | app::SymbolCategory::TimeMarker => t!("workspace.inspector.kind.other").into(),
        _ => t!("workspace.inspector.kind.other").into(),
    }
}

fn default_variant(snapshot: &app::SemanticSnapshot, address: &str) -> Option<String> {
    variants(snapshot, address)
        .into_iter()
        .next()
        .map(|(variant, _)| variant)
}

fn variant_exists(snapshot: &app::SemanticSnapshot, address: &str, variant: &str) -> bool {
    variants(snapshot, address)
        .iter()
        .any(|(id, _)| id == variant)
}

fn variants(snapshot: &app::SemanticSnapshot, address: &str) -> Vec<(String, String)> {
    let Some(root) = snapshot.row(address) else {
        return Vec::new();
    };
    let mut variants = snapshot
        .core()
        .symbols()
        .filter(|row| row.category() == app::SymbolCategory::Variant && row.root() == root.root())
        .filter_map(|row| {
            row.members().first().map(|variant| {
                (
                    variant.as_str().to_owned(),
                    row.display_name().to_owned(),
                    row.definition().start,
                )
            })
        })
        .collect::<Vec<_>>();
    variants.sort_by(|left, right| {
        (left.0 != "default")
            .cmp(&(right.0 != "default"))
            .then_with(|| left.2.cmp(&right.2))
    });
    variants
        .into_iter()
        .map(|(id, name, _)| (id, name))
        .collect()
}

fn media_rows(
    snapshot: &app::SemanticSnapshot,
    address: &str,
    variant: &str,
) -> Vec<(String, Option<String>, String)> {
    let Some(root) = snapshot.row(address) else {
        return Vec::new();
    };
    snapshot
        .core()
        .symbols()
        .filter(|row| row.category() == app::SymbolCategory::Media && row.root() == root.root())
        .filter(|row| {
            row.members()
                .first()
                .is_some_and(|id| id.as_str() == variant)
        })
        .map(|row| {
            (
                row.display_name().to_owned(),
                row.media_source().map(str::to_owned),
                row.members()
                    .get(1)
                    .map(|id| id.as_str().to_owned())
                    .unwrap_or_default(),
            )
        })
        .collect()
}

impl Render for SemanticInspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let Some(snapshot) = snapshot else {
            return no_selection(cx);
        };
        let Some(address) = self.selected.clone() else {
            return no_selection(cx);
        };
        let Some(row) = snapshot.row(&address).cloned() else {
            return v_flex()
                .id("semantic-inspector")
                .test_support()
                .size_full()
                .p(theme.style.space.panel_padding)
                .child(
                    InlineAlert::new(
                        "semantic-inspector-missing",
                        t!("workspace.inspector.missing"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(address),
                )
                .into_any_element();
        };
        let variants = variants(&snapshot, &address);
        let selected_variant = self
            .selected_variant
            .clone()
            .filter(|variant| variants.iter().any(|(id, _)| id == variant))
            .or_else(|| variants.first().map(|(id, _)| id.clone()));
        let selected_variant_name = variants
            .iter()
            .find(|(id, _)| Some(id) == selected_variant.as_ref())
            .map(|(_, name)| name.clone());
        let variant_row = selected_variant.as_deref().and_then(|variant| {
            variants
                .iter()
                .find(|(id, _)| id == variant)
                .and_then(|(_, _)| {
                    snapshot
                        .core()
                        .symbols()
                        .find(|candidate| {
                            candidate.category() == app::SymbolCategory::Variant
                                && candidate.root() == row.root()
                                && candidate
                                    .members()
                                    .first()
                                    .is_some_and(|id| id.as_str() == variant)
                        })
                        .cloned()
                })
        });
        let description = variant_row
            .as_ref()
            .and_then(|variant| variant.description().or_else(|| variant.summary()))
            .map(str::to_owned)
            .or_else(|| row.summary().map(str::to_owned));
        let media = selected_variant
            .as_deref()
            .map(|variant| media_rows(&snapshot, &address, variant))
            .unwrap_or_default();
        let diagnostics = snapshot.diagnostics(row.file());
        let alias_chips = self
            .last_saved_aliases
            .iter()
            .map(|alias| {
                let alias_name = alias.clone();
                let remove = alias.clone();
                h_flex()
                    .items_center()
                    .gap_1()
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .px_2()
                    .py_1()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(alias_name),
                    )
                    .child(
                        icon_button(
                            format!("semantic-alias-remove-{alias}"),
                            Icon::new(concept(Concept::Close)),
                            t!("workspace.inspector.remove_alias", name = alias),
                            !self.saving,
                            cx,
                        )
                        .xsmall()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.remove_alias(&remove, window, cx);
                            },
                        )),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let variant_tabs = {
            let selected_index = selected_variant
                .as_deref()
                .and_then(|selected| variants.iter().position(|(id, _)| id == selected))
                .unwrap_or_default();
            let variants_for_click = variants.clone();
            let tabs = variants
                .iter()
                .map(|(id, name)| {
                    let label = if id == "default" {
                        t!("workspace.inspector.base_variant", name = name).into_owned()
                    } else {
                        name.clone()
                    };
                    tab_style(Tab::new(), Size::XSmall, true, cx).label(label)
                })
                .collect::<Vec<_>>();
            TabBar::new("semantic-inspector-variants")
                .underline()
                .with_size(Size::XSmall)
                .selected_index(selected_index)
                .children(tabs)
                .on_click(cx.listener(move |this, index: &usize, _, cx| {
                    if let Some((id, _)) = variants_for_click.get(*index) {
                        this.select_variant(id.clone(), cx);
                    }
                }))
                .into_any_element()
        };
        let category = entity_kind_label(&row);
        let media_list = if media.is_empty() {
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(t!("workspace.inspector.no_media"))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_1()
                .children(media.into_iter().map(|(name, source, id)| {
                    Row::new(SharedString::from(format!("semantic-inspector-media-{id}")))
                        .with_size(Size::Small)
                        .label(name)
                        .leading(Icon::new(concept(Concept::Image)).small())
                        .trailing(
                            h_flex().max_w(px(120.)).min_w_0().child(
                                typography(div().truncate(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(source.unwrap_or_default()),
                            ),
                        )
                        .into_any_element()
                }))
                .into_any_element()
        };
        let diagnostics_view = h_flex()
            .w_full()
            .flex_col()
            .gap_1()
            .children(diagnostics.iter().map(|diagnostic| {
                let detail = diagnostic
                    .expected()
                    .map(str::to_owned)
                    .or_else(|| diagnostic.field().map(str::to_owned));
                InlineAlert::new(
                    SharedString::from(format!(
                        "semantic-inspector-diagnostic-{}-{}",
                        diagnostic.code().as_str(),
                        diagnostic.range().start
                    )),
                    t!(
                        "workspace.inspector.diagnostic",
                        code = diagnostic.code().as_str()
                    ),
                )
                .tone(if diagnostic.has_error() {
                    StatusTone::Danger
                } else {
                    StatusTone::Warning
                })
                .when_some(detail, |alert, detail| alert.detail(detail))
                .into_any_element()
            }))
            .into_any_element();
        let variant_name = selected_variant_name.unwrap_or_default();
        let inspector = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(self.render_header(&row, window, cx))
            .child(
                Field::new(t!("workspace.inspector.aliases"))
                    .description(t!("workspace.inspector.aliases_hint"))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(h_flex().flex_wrap().gap_1().children(alias_chips))
                            .child(input_style(
                                Input::new(&self.alias_input)
                                    .w_full()
                                    .aria_label(t!("workspace.inspector.add_alias").into_owned()),
                                size,
                                !self.saving,
                                self.alias_input
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window),
                                false,
                                cx,
                            )),
                    ),
            )
            .when(!variants.is_empty(), |panel| {
                panel
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(variant_tabs)
                            .child(
                                typography(div().truncate(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(variant_name),
                            ),
                    )
                    .child(
                        Field::new(t!("workspace.inspector.description")).child(
                            typography(div(), TypographyRole::Body, size, cx)
                                .text_color(theme.colors.text.secondary)
                                .child(description.unwrap_or_default()),
                        ),
                    )
            })
            .child(
                Field::new(t!("workspace.inspector.media"))
                    .description(category)
                    .child(media_list),
            )
            .when(!diagnostics.is_empty(), |panel| {
                panel.child(
                    Field::new(t!("workspace.inspector.diagnostics")).child(diagnostics_view),
                )
            })
            .when_some(self.error.clone(), |panel, error| {
                panel.child(
                    InlineAlert::new("semantic-inspector-error", error).tone(StatusTone::Danger),
                )
            })
            .when(self.saving, |panel| {
                panel.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("workspace.inspector.saving")),
                )
            });
        ScrollRegion::new("semantic-inspector-scroll")
            .child(
                v_flex()
                    .id("semantic-inspector")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .p(theme.style.space.panel_padding)
                    .child(inspector),
            )
            .into_any_element()
    }
}

fn no_selection(cx: &mut Context<SemanticInspector>) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .id("semantic-inspector")
        .test_support()
        .size_full()
        .items_center()
        .justify_center()
        .p(theme.style.space.panel_padding)
        .child(
            EmptyState::new(
                "semantic-inspector-empty",
                Icon::new(concept(Concept::Projects)),
                t!("workspace.inspector.empty_title"),
            )
            .variant(EmptyStateVariant::Inline)
            .description(t!("workspace.inspector.empty_body")),
        )
        .into_any_element()
}

fn validate_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("workspace.inspector.name_required");
    }
    if name.chars().any(char::is_control) {
        return Some("workspace.inspector.invalid_text");
    }
    None
}

fn validate_alias(existing: &[String], alias: &str) -> Option<&'static str> {
    if alias.is_empty() {
        return Some("workspace.inspector.alias_required");
    }
    if alias.chars().any(char::is_control) || alias.chars().count() > 64 {
        return Some("workspace.inspector.alias_invalid");
    }
    if existing.len() >= 8 {
        return Some("workspace.inspector.alias_limit");
    }
    let normalized = alias.to_lowercase();
    if existing
        .iter()
        .any(|value| value.trim().to_lowercase() == normalized)
    {
        return Some("workspace.inspector.alias_duplicate");
    }
    None
}

fn opening_tag_end(source: &str) -> Option<usize> {
    let start = source.find("<entity")?;
    source
        .get(start..)?
        .find('>')
        .map(|offset| start + offset + 1)
}

pub fn entity_name_value_range(source: &str) -> Option<Range<usize>> {
    let start = source.find("<entity")?;
    let end = opening_tag_end(source)?;
    let tag = source.get(start..end)?;
    let mut search_from = 0;
    while let Some(offset) = tag.get(search_from..)?.find("name") {
        let position = search_from + offset;
        let preceded_by_space = position > 0
            && tag
                .as_bytes()
                .get(position - 1)
                .is_some_and(u8::is_ascii_whitespace);
        if !preceded_by_space {
            search_from = position + 4;
            continue;
        }
        let mut cursor = position + 4;
        while tag
            .as_bytes()
            .get(cursor)
            .is_some_and(u8::is_ascii_whitespace)
        {
            cursor += 1;
        }
        if tag.as_bytes().get(cursor) != Some(&b'=') {
            search_from = position + 4;
            continue;
        }
        cursor += 1;
        while tag
            .as_bytes()
            .get(cursor)
            .is_some_and(u8::is_ascii_whitespace)
        {
            cursor += 1;
        }
        let quote = *tag.as_bytes().get(cursor)?;
        if quote != b'"' && quote != b'\'' {
            search_from = position + 4;
            continue;
        }
        cursor += 1;
        let value_start = start + cursor;
        let value_end = source.get(value_start..)?.find(quote as char)? + value_start;
        return Some(value_start..value_end);
    }
    None
}

pub fn alias_replacement(source: &str, aliases: &[String]) -> Option<(Range<usize>, String)> {
    let open_end = opening_tag_end(source)?;
    let boundary = ["<summary", "<variant", "<desc"]
        .iter()
        .filter_map(|marker| {
            source
                .get(open_end..)?
                .find(marker)
                .map(|offset| open_end + offset)
        })
        .min()
        .unwrap_or(source.len());
    let section = source.get(open_end..boundary)?;
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = section.get(cursor..)?.find("<alias") {
        let start = cursor + offset;
        let close = section.get(start..)?.find("</alias>")? + start + "</alias>".len();
        ranges.push(start..close);
        cursor = close;
    }
    let elements = aliases
        .iter()
        .map(|alias| format!("<alias>{}</alias>", escape_xml_text(alias)))
        .collect::<Vec<_>>();
    let Some(first) = ranges.first() else {
        let mut insert_at = open_end;
        let mut after_newline = false;
        if source
            .get(insert_at..)
            .is_some_and(|rest| rest.starts_with("\r\n"))
        {
            insert_at += 2;
            after_newline = true;
        } else if source
            .get(insert_at..)
            .is_some_and(|rest| rest.starts_with('\n'))
        {
            insert_at += 1;
            after_newline = true;
        }
        let replacement = if elements.is_empty() {
            String::new()
        } else if after_newline {
            format!("  {}\n", elements.join("\n  "))
        } else {
            format!("\n  {}\n", elements.join("\n  "))
        };
        return Some((insert_at..insert_at, replacement));
    };
    let last = ranges.last()?;
    let first_start = first.start;
    let same_line = !source
        .get(open_end..open_end + first_start)
        .is_some_and(|between| between.contains('\n'));
    if same_line {
        let replacement = elements.join("");
        return Some((open_end + first_start..open_end + last.end, replacement));
    }
    let line_start = source
        .get(..open_end + first_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(open_end);
    let absolute_last_end = open_end + last.end;
    let line_end = source
        .get(absolute_last_end..)?
        .find('\n')
        .map(|offset| absolute_last_end + offset + 1)
        .unwrap_or(source.len());
    let prefix_is_whitespace = source
        .get(line_start..open_end + first_start)?
        .chars()
        .all(char::is_whitespace);
    let suffix_end = source
        .get(absolute_last_end..)?
        .find('\n')
        .map(|offset| absolute_last_end + offset)
        .unwrap_or(source.len());
    let suffix_is_whitespace = source
        .get(absolute_last_end..suffix_end)?
        .chars()
        .all(char::is_whitespace);
    if !prefix_is_whitespace || !suffix_is_whitespace {
        let replacement = elements.join("");
        return Some((open_end + first_start..open_end + last.end, replacement));
    }
    let indent = source
        .get(line_start..open_end + first_start)?
        .chars()
        .take_while(|character| *character == ' ' || *character == '\t')
        .collect::<String>();
    let replacement = if elements.is_empty() {
        String::new()
    } else {
        elements
            .iter()
            .map(|element| format!("{indent}{element}\n"))
            .collect::<String>()
    };
    Some((line_start..line_end, replacement))
}

fn escape_xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_xml_attribute(value: &str) -> String {
    escape_xml_text(value).replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::{alias_replacement, entity_name_value_range, escape_xml_attribute};

    #[test]
    fn name_attribute_range_targets_the_value_only() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"Lin &amp; Xiao\">\n</entity>";
        let range = entity_name_value_range(source).expect("name range");
        assert_eq!(&source[range], "Lin &amp; Xiao");
        assert_eq!(escape_xml_attribute("A & B"), "A &amp; B");
    }

    #[test]
    fn alias_replacement_inserts_replaces_and_removes_root_aliases() {
        let empty =
            "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <summary>S</summary>\n</entity>";
        let (range, replacement) = alias_replacement(empty, &["One".to_owned()]).expect("insert");
        assert_eq!(&empty[range.clone()], "");
        assert_eq!(replacement, "  <alias>One</alias>\n");
        let updated = format!(
            "{}{}{}",
            &empty[..range.start],
            replacement,
            &empty[range.end..]
        );
        assert!(updated.contains("<alias>One</alias>"));
        let (range, replacement) =
            alias_replacement(&updated, &["Two".to_owned()]).expect("replace");
        assert_eq!(&updated[range], "  <alias>One</alias>\n");
        assert_eq!(replacement, "  <alias>Two</alias>\n");
        let (range, replacement) = alias_replacement(&updated, &[]).expect("remove");
        assert_eq!(&updated[range], "  <alias>One</alias>\n");
        assert_eq!(replacement, "");
    }

    #[test]
    fn alias_replacement_never_removes_a_following_variant() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <alias>One</alias><variant id=\"default\" name=\"B\"><desc /></variant>\n</entity>";
        let (range, replacement) = alias_replacement(source, &[]).expect("remove");
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("<variant id=\"default\""));
        assert!(!updated.contains("<alias>One</alias>"));
    }

    #[test]
    fn alias_replacement_keeps_variant_aliases_untouched() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"B\">\n    <alias>Inner</alias>\n  </variant>\n</entity>";
        let (_, replacement) = alias_replacement(source, &["Outer".to_owned()]).expect("insert");
        assert!(replacement.contains("Outer"));
        assert!(!replacement.contains("Inner"));
    }
}
