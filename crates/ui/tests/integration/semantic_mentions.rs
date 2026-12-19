use std::sync::Arc;
use std::time::Instant;

use gpui_kit::base::test_support::snapshots;
use gpui_kit::{Entity, IntoElement, Render, TestAppContext, VisualTestContext, Window};
use project_model::{
    CreativeDefaults, FileDelta, SemanticSnapshot, SemanticUpdate, SourceFile, SymbolId,
    SymbolScope, parse_source, update_snapshot,
};
use rich_text::{EditorCommand, ReferenceCategory, ReferenceDisposition, RichTextEditor};
use theme::{ThemePreference, ThemeRegistry};
use ui::design::{
    MentionState, ReferenceChip, completion, completion_in_scope, diagnostic_message,
    reference_catalog, reference_catalog_for, reference_chips, reference_preview,
};

const LINXIAO: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <alias>Lin Xiao</alias>
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
"#;

const INN: &str = r#"<entity id="inn" kind="location" name="客栈">
  <summary>雨夜客栈</summary>
  <variant id="default" name="夜景">
    <desc>雨夜里透出暖黄灯光的木质客栈。</desc>
  </variant>
</entity>
"#;

const SCRIPT: &str = "# 雨夜\n\n@{linxiao} 推开木门。\n";

fn source(path: &str, text: &str) -> SourceFile {
    SourceFile::new(
        path.to_owned(),
        "rev-1".to_owned(),
        Arc::from(text.as_bytes()),
    )
}

fn file_delta(path: &str, text: &str) -> FileDelta {
    parse_source(source(path, text), None)
}

fn project_snapshot() -> SemanticSnapshot {
    let update = SemanticUpdate::new()
        .with_defaults(CreativeDefaults::default())
        .with_file(file_delta("entities/linxiao.xml", LINXIAO))
        .with_file(file_delta("entities/inn.xml", INN))
        .with_file(file_delta("docs/script.md", SCRIPT));
    update_snapshot(None, update)
}

fn large_snapshot(symbols: usize) -> SemanticSnapshot {
    let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
    for index in 0..symbols {
        let id = format!("character{index:04}");
        let xml = format!(
            "<entity id=\"{id}\" kind=\"character\" name=\"Character {index:04}\">\n  <variant id=\"default\" name=\"Default\"><desc>Fixture</desc></variant>\n</entity>\n"
        );
        update = update.with_file(file_delta(&format!("entities/{id}.xml"), &xml));
    }
    update_snapshot(None, update)
}

fn selected_address(state: &MentionState) -> String {
    state
        .selected()
        .expect("a selected candidate")
        .address()
        .to_owned()
}

#[test]
fn typing_an_at_sign_completes_names_before_addresses() {
    let snapshot = project_snapshot();
    let source = "甲 @{lin";
    let result = completion(&snapshot, source, source.len());
    assert!(!result.candidates().is_empty());
    assert_eq!(result.candidates()[0].label(), "林霄");
    assert_eq!(result.range(), &(4..9));
    let mut state = MentionState::default();
    state.refresh(result.candidates().to_vec(), result.range().clone());
    let acceptance = state.acceptance().expect("acceptance");
    assert_eq!(acceptance.text(), "@{linxiao}");
    assert_eq!(acceptance.range(), &(4..9));
}

#[test]
fn scoped_completion_lists_globals_and_same_scope_nodes_only() {
    let shot = "<image-gen id=\"shot01\" name=\"{name}\"><params provider=\"studio\" model=\"image-preview\" /><prompt>paint</prompt></image-gen>";
    let update = SemanticUpdate::new()
        .with_defaults(CreativeDefaults::default())
        .with_file(file_delta("entities/linxiao.xml", LINXIAO))
        .with_file(file_delta(
            "canvases/a/nodes/shot01.xml",
            &shot.replace("{name}", "Shot A"),
        ))
        .with_file(file_delta(
            "canvases/b/nodes/shot01.xml",
            &shot.replace("{name}", "Shot B"),
        ));
    let snapshot = update_snapshot(None, update);
    let scope_a = SymbolScope::Canvas(SymbolId::parse("a").expect("canvas a"));
    let labels = |result: ui::design::MentionCompletion| {
        result
            .candidates()
            .iter()
            .map(|candidate| candidate.label().to_owned())
            .collect::<Vec<_>>()
    };
    let canvas_a = labels(completion_in_scope(&snapshot, &scope_a, "@{", 2));
    assert!(canvas_a.contains(&"林霄".to_owned()), "{canvas_a:?}");
    assert!(canvas_a.contains(&"Shot A".to_owned()), "{canvas_a:?}");
    assert!(!canvas_a.contains(&"Shot B".to_owned()), "{canvas_a:?}");
    let scope_b = SymbolScope::Canvas(SymbolId::parse("b").expect("canvas b"));
    let canvas_b = labels(completion_in_scope(&snapshot, &scope_b, "@{", 2));
    assert!(canvas_b.contains(&"Shot B".to_owned()), "{canvas_b:?}");
    assert!(!canvas_b.contains(&"Shot A".to_owned()), "{canvas_b:?}");
    let global = labels(completion(&snapshot, "@{", 2));
    assert!(global.contains(&"林霄".to_owned()), "{global:?}");
    assert!(!global.contains(&"Shot A".to_owned()), "{global:?}");
    assert!(!global.contains(&"Shot B".to_owned()), "{global:?}");
    let document_scope = project_model::classify_project_path("docs/script.md").0;
    assert_eq!(document_scope, SymbolScope::Global);
    let document = labels(completion_in_scope(
        &snapshot,
        &document_scope,
        "@{",
        2,
    ));
    assert!(document.contains(&"林霄".to_owned()), "{document:?}");
    assert!(!document.contains(&"Shot A".to_owned()), "{document:?}");
    assert!(!document.contains(&"Shot B".to_owned()), "{document:?}");
}

#[test]
fn slash_enters_members_and_hash_enters_selectors() {
    let snapshot = project_snapshot();
    let mut state = MentionState::default();
    let result = completion(&snapshot, "甲 @{lin", 9);
    let linxiao = result
        .candidates()
        .iter()
        .position(|candidate| candidate.label() == "林霄")
        .expect("the character matches");
    state.refresh(result.candidates().to_vec(), result.range().clone());
    state.select(linxiao);
    let members = state.refinement('/').expect("members refinement");
    assert_eq!(members.text(), format!("@{{{}/", selected_address(&state)));
    let nested = completion(&snapshot, members.text(), members.text().len());
    assert!(
        nested
            .candidates()
            .iter()
            .any(|candidate| candidate.address().starts_with("linxiao/")),
        "{:?}",
        nested
            .candidates()
            .iter()
            .map(|candidate| candidate.address())
            .collect::<Vec<_>>()
    );
    let selectors = completion(&snapshot, "@{linxiao#", "@{linxiao#".len());
    assert!(!selectors.candidates().is_empty());
    assert!(
        selectors
            .candidates()
            .iter()
            .all(|candidate| candidate.label().starts_with('#'))
    );
}

#[test]
fn arrow_keys_wrap_and_escape_clears_the_completion() {
    let snapshot = project_snapshot();
    let result = completion(&snapshot, "甲 @{", 6);
    let mut state = MentionState::default();
    state.refresh(result.candidates().to_vec(), result.range().clone());
    let first = state.selected_index();
    state.move_down();
    assert_ne!(state.selected_index(), first);
    state.move_up();
    assert_eq!(state.selected_index(), first);
    state.move_up();
    assert_eq!(state.selected_index(), state.candidates().len() - 1);
    state.clear();
    assert!(!state.is_active());
    assert!(state.acceptance().is_none());
}

#[test]
fn the_catalog_names_references_and_keeps_their_accessibility_labels() {
    let snapshot = project_snapshot();
    let catalog = reference_catalog(&snapshot);
    let display = catalog.display("@{linxiao}").expect("catalog entry");
    assert_eq!(display.name, "林霄");
    assert_eq!(display.category, ReferenceCategory::Entity);
    assert!(display.accessibility_label.contains("林霄"));
    assert_eq!(
        reference_preview(&snapshot, &SymbolScope::Global, "@{linxiao}").as_deref(),
        Some("主角，左眉尾有一道浅疤")
    );
}

#[test]
fn the_catalog_resolves_selector_labels_and_marks_broken_addresses() {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    let snapshot = project_snapshot();
    let catalog = reference_catalog_for(
        &snapshot,
        &[
            "@{linxiao#name}".to_owned(),
            "@{linxiao/elder}".to_owned(),
            "@{missing#name}".to_owned(),
        ],
    );
    let selector = catalog.display("@{linxiao#name}").expect("selector entry");
    assert_eq!(selector.name, "林霄 · Name");
    assert_eq!(selector.category, ReferenceCategory::Entity);
    let variant = catalog.display("@{linxiao/elder}").expect("variant entry");
    assert_eq!(variant.name, "林霄 · 老年");
    let broken = catalog.display("@{missing#name}").expect("broken entry");
    assert_eq!(broken.name, "missing#name");
    assert_eq!(broken.disposition, ReferenceDisposition::Broken);
    assert!(broken.accessibility_label.contains("missing#name"));
}

#[test]
fn every_reference_diagnostic_has_a_localized_message() {
    let _locale_guard = ui::i18n::scope_locale(ui::i18n::LocalePreference::En, None);
    assert_eq!(
        diagnostic_message("project_model.ref.root_missing"),
        "The referenced object was not found"
    );
    assert_eq!(
        diagnostic_message("project_model.ref.media_missing"),
        "The referenced media file is missing"
    );
    assert_eq!(
        diagnostic_message("project_model.invalid_xml"),
        "The XML source is invalid"
    );
    assert_ne!(
        diagnostic_message("project_model.ref.no_such_code"),
        "translation missing"
    );
}

#[test]
fn completion_stays_within_the_per_key_interaction_budget() {
    let snapshot = large_snapshot(5_000);
    let started = Instant::now();
    for _ in 0..100 {
        let result = completion(&snapshot, "@{char", 6);
        assert!(!result.candidates().is_empty());
    }
    let per_key = started.elapsed() / 100;
    assert!(
        per_key.as_millis() < 50,
        "completion took {per_key:?} per key"
    );
}

fn install_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
}

struct Host {
    editor: Entity<RichTextEditor>,
}

impl Render for Host {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        self.editor.clone()
    }
}

fn mount<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (Entity<Host>, &'a mut VisualTestContext) {
    install_theme(cx);
    cx.add_window_view(|window, cx| {
        let editor = RichTextEditor::open(source, window, cx).expect("fixture opens");
        Host { editor }
    })
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn rendered_labels(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        snapshots(window)
            .into_iter()
            .filter_map(|snapshot| snapshot.label().map(str::to_string))
            .collect()
    })
}

#[gpui_kit::test]
fn the_shared_reference_catalog_renders_accessible_chips(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao} 推开木门。\n");
    let catalog = reference_catalog(&project_snapshot());
    host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.set_references(catalog, cx));
    });
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "Entity 林霄"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn source_mode_round_trips_chip_sources_and_restores_chips(cx: &mut TestAppContext) {
    let (host, test_cx) = mount(cx, "@{linxiao} 推开木门。\n");
    let catalog = reference_catalog(&project_snapshot());
    host.update(test_cx, |host, cx| {
        host.editor
            .update(cx, |editor, cx| editor.set_references(catalog, cx));
    });
    draw(test_cx);
    let original = host.read_with(test_cx, |host, cx| {
        host.editor.read(cx).source_text().to_string()
    });
    for _ in 0..2 {
        host.update_in(test_cx, |host, window, cx| {
            host.editor.update(cx, |editor, cx| {
                editor
                    .execute(EditorCommand::ToggleSourceMode, window, cx)
                    .expect("source toggle")
            });
        });
    }
    assert_eq!(
        host.read_with(test_cx, |host, cx| host
            .editor
            .read(cx)
            .source_text()
            .to_string()),
        original
    );
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "Entity 林霄"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn reference_chips_expose_labels_and_previews(cx: &mut TestAppContext) {
    install_theme(cx);
    let snapshot = project_snapshot();
    let references = vec!["@{linxiao}".to_owned(), "@{inn}".to_owned()];
    let (_, test_cx) = cx.add_window_view(|_, _| {
        struct Chips {
            snapshot: SemanticSnapshot,
            references: Vec<String>,
        }
        impl Render for Chips {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                reference_chips(
                    "fixture",
                    &self.references,
                    Some(&self.snapshot),
                    &SymbolScope::Global,
                    None,
                )
                .unwrap_or_else(|| gpui_kit::div().into_any_element())
            }
        }
        Chips {
            snapshot,
            references,
        }
    });
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "Entity 林霄"),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label == "Entity 客栈"),
        "{labels:?}"
    );
}

#[gpui_kit::test]
fn a_reference_chip_keeps_its_accessibility_label(cx: &mut TestAppContext) {
    install_theme(cx);
    let (_, test_cx) = cx.add_window_view(|_, _| {
        struct Chip;
        impl Render for Chip {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                ReferenceChip::new(
                    "fixture-chip",
                    "林霄",
                    "Entity 林霄",
                    ReferenceCategory::Entity,
                )
                .preview("主角")
                .into_any_element()
            }
        }
        Chip
    });
    draw(test_cx);
    let labels = rendered_labels(test_cx);
    assert!(
        labels.iter().any(|label| label == "Entity 林霄"),
        "{labels:?}"
    );
}
