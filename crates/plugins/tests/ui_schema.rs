use std::collections::BTreeMap;

use serde_json::{Value, json};

use plugins::{
    Localization, MAX_UI_DEPTH, MAX_UI_ID_CHARS, MAX_UI_JSON_BYTES, MAX_UI_NODES,
    MAX_UI_STRING_CHARS, PluginErrorCode, UiAlignment, UiButtonVariant, UiContent, UiEvent,
    UiEventKind, UiEventValue, UiId, UiSnapshot, UiSpacing, UiTone, UiTree,
};

fn parse(value: &Value) -> UiTree {
    UiTree::parse(&value.to_string()).expect("tree should parse")
}

fn error(value: &Value) -> PluginErrorCode {
    UiTree::parse(&value.to_string())
        .expect_err("tree should be rejected")
        .code()
}

fn raw_error(json: &str) -> PluginErrorCode {
    UiTree::parse(json)
        .expect_err("json should be rejected")
        .code()
}

fn assert_invalid(value: &Value) {
    assert_eq!(error(value), PluginErrorCode::InvalidUi);
}

fn ui_id(value: &str) -> UiId {
    UiId::parse(value).expect("id should parse")
}

fn column(id: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "type": "column", "children": children})
}

fn content<'a>(tree: &'a UiTree, id: &str) -> &'a UiContent {
    tree.node(&ui_id(id)).expect("node should exist").content()
}

fn nested_column(depth: usize) -> Value {
    let mut node = json!({"id": "leaf", "type": "divider"});
    for level in (1..depth).rev() {
        node = json!({"id": format!("level-{level}"), "type": "column", "children": [node]});
    }
    node
}

fn wide_column(children: usize) -> Value {
    column(
        "root",
        (0..children)
            .map(|index| json!({"id": format!("text-{index}"), "type": "text", "labelKey": "body"}))
            .collect(),
    )
}

fn event_tree() -> UiTree {
    parse(&column(
        "root",
        vec![
            json!({"id": "action", "type": "button", "variant": "secondary", "labelKey": "action.label", "a11yKey": "action.a11y"}),
            json!({"id": "toggle", "type": "switch", "value": false, "labelKey": "toggle.label", "a11yKey": "toggle.a11y"}),
            json!({"id": "name", "type": "textInput", "value": "", "labelKey": "name.label", "a11yKey": "name.a11y"}),
        ],
    ))
}

fn event(id: &str, kind: UiEventKind, value: UiEventValue) -> UiEvent {
    UiEvent::new(9, ui_id(id), kind, value)
}

fn accept(snapshot: &UiSnapshot, event: &UiEvent) -> Result<(), PluginErrorCode> {
    if event.revision() != snapshot.revision() {
        return Err(PluginErrorCode::StaleHandle);
    }
    event
        .validate(snapshot.tree())
        .map_err(|error| error.code())
}

#[test]
fn ui_tree_parses_every_component_type() {
    let tree = parse(&json!({
        "id": "root",
        "type": "column",
        "spacing": "tight",
        "alignment": "center",
        "children": [
            {"id": "heading", "type": "heading", "labelKey": "settings.title"},
            {"id": "text", "type": "text", "labelKey": "settings.body"},
            {"id": "divider", "type": "divider"},
            {"id": "badge", "type": "badge", "labelKey": "settings.badge", "tone": "success"},
            {"id": "callout", "type": "callout", "labelKey": "settings.callout", "tone": "warning"},
            {"id": "action", "type": "button", "labelKey": "settings.action", "a11yKey": "settings.action.a11y", "variant": "primary", "disabled": true},
            {"id": "toggle", "type": "switch", "labelKey": "settings.toggle", "a11yKey": "settings.toggle.a11y", "value": true},
            {"id": "name", "type": "textInput", "labelKey": "settings.name", "a11yKey": "settings.name.a11y", "value": "hello", "placeholderKey": "settings.name.placeholder"},
            {"id": "progress", "type": "progress", "value": 0.5},
            {"id": "row", "type": "row", "spacing": "loose", "alignment": "end", "children": [
                {"id": "row-text", "type": "text", "labelKey": "settings.row"}
            ]}
        ]
    }));

    assert_eq!(tree.node_count(), 12);
    assert_eq!(tree.depth(), 3);
    assert_eq!(tree.root().id().as_str(), "root");
    assert_eq!(tree.root().label_key(), None);
    assert_eq!(tree.root().a11y_key(), None);

    match tree.root().content() {
        UiContent::Column {
            spacing,
            alignment,
            children,
        } => {
            assert_eq!(*spacing, UiSpacing::Tight);
            assert_eq!(*alignment, UiAlignment::Center);
            assert_eq!(children.len(), 10);
        }
        other => panic!("unexpected root content: {other:?}"),
    }
    match content(&tree, "row") {
        UiContent::Row {
            spacing,
            alignment,
            children,
        } => {
            assert_eq!(*spacing, UiSpacing::Loose);
            assert_eq!(*alignment, UiAlignment::End);
            assert_eq!(children.len(), 1);
        }
        other => panic!("unexpected row content: {other:?}"),
    }

    assert_eq!(content(&tree, "heading"), &UiContent::Heading);
    assert_eq!(content(&tree, "text"), &UiContent::Text);
    assert_eq!(content(&tree, "divider"), &UiContent::Divider);
    assert_eq!(
        content(&tree, "badge"),
        &UiContent::Badge {
            tone: UiTone::Success
        }
    );
    assert_eq!(
        content(&tree, "callout"),
        &UiContent::Callout {
            tone: UiTone::Warning
        }
    );
    assert_eq!(
        content(&tree, "action"),
        &UiContent::Button {
            variant: UiButtonVariant::Primary,
            disabled: true
        }
    );
    assert_eq!(
        content(&tree, "toggle"),
        &UiContent::Switch {
            value: true,
            disabled: false
        }
    );
    assert_eq!(
        content(&tree, "name"),
        &UiContent::TextInput {
            value: "hello".to_owned(),
            disabled: false,
            placeholder_key: Some("settings.name.placeholder".to_owned())
        }
    );
    assert_eq!(
        content(&tree, "progress"),
        &UiContent::Progress { value: Some(0.5) }
    );
    assert_eq!(
        tree.node(&ui_id("heading")).expect("heading").label_key(),
        Some("settings.title")
    );
    assert_eq!(
        tree.node(&ui_id("action")).expect("action").a11y_key(),
        Some("settings.action.a11y")
    );
}

#[test]
fn ui_tree_applies_container_defaults() {
    let tree = parse(&column(
        "root",
        vec![json!({"id": "body", "type": "text", "labelKey": "body"})],
    ));

    match tree.root().content() {
        UiContent::Column {
            spacing,
            alignment,
            children,
        } => {
            assert_eq!(*spacing, UiSpacing::Normal);
            assert_eq!(*alignment, UiAlignment::Start);
            assert_eq!(children.len(), 1);
        }
        other => panic!("unexpected root content: {other:?}"),
    }
}

#[test]
fn ui_tree_applies_component_defaults() {
    let tree = parse(&column(
        "root",
        vec![
            json!({"id": "badge", "type": "badge", "labelKey": "badge"}),
            json!({"id": "button", "type": "button", "labelKey": "button", "a11yKey": "button.a11y"}),
            json!({"id": "toggle", "type": "switch", "labelKey": "toggle", "a11yKey": "toggle.a11y"}),
            json!({"id": "name", "type": "textInput", "labelKey": "name", "a11yKey": "name.a11y"}),
            json!({"id": "progress", "type": "progress"}),
        ],
    ));

    assert_eq!(
        content(&tree, "badge"),
        &UiContent::Badge {
            tone: UiTone::Neutral
        }
    );
    assert_eq!(
        content(&tree, "button"),
        &UiContent::Button {
            variant: UiButtonVariant::Secondary,
            disabled: false
        }
    );
    assert_eq!(
        content(&tree, "toggle"),
        &UiContent::Switch {
            value: false,
            disabled: false
        }
    );
    assert_eq!(
        content(&tree, "name"),
        &UiContent::TextInput {
            value: String::new(),
            disabled: false,
            placeholder_key: None
        }
    );
    assert_eq!(
        content(&tree, "progress"),
        &UiContent::Progress { value: None }
    );
}

#[test]
fn ui_tree_node_lookup_finds_nested_nodes_by_id() {
    let tree = parse(&column(
        "root",
        vec![json!({"id": "row", "type": "row", "children": [
            {"id": "deep", "type": "text", "labelKey": "body"}
        ]})],
    ));

    assert_eq!(
        tree.node(&ui_id("deep")).expect("deep node").id().as_str(),
        "deep"
    );
    assert!(tree.node(&ui_id("missing")).is_none());
}

#[test]
fn ui_tree_rejects_unknown_keys_components_and_event_kinds() {
    assert_invalid(&json!({"id": "root", "type": "column", "extra": true, "children": []}));
    assert_invalid(&json!({"id": "root", "type": "column", "children": [
        {"id": "child", "type": "text", "labelKey": "body", "extra": 1}
    ]}));
    assert_invalid(&json!({"id": "root", "type": "slider"}));
    assert_invalid(&json!({"id": "root", "type": "Column"}));
    assert_invalid(&json!({"id": "root", "type": "column", "spacing": "wide"}));
    assert_invalid(&json!({"id": "root", "type": "column", "alignment": "middle"}));
    assert_invalid(&json!({"id": "root", "type": "badge", "labelKey": "badge", "tone": "info"}));
    assert_invalid(
        &json!({"id": "root", "type": "button", "labelKey": "b", "a11yKey": "a", "variant": "ghost"}),
    );
    assert_invalid(
        &json!({"id": "root", "type": "switch", "labelKey": "s", "a11yKey": "a", "value": "true"}),
    );

    let tree = event_tree();
    assert_eq!(
        event("toggle", UiEventKind::Click, UiEventValue::Null)
            .validate(&tree)
            .expect_err("click is not a switch event")
            .code(),
        PluginErrorCode::InvalidUi
    );
    assert_eq!(
        event("action", UiEventKind::Commit, UiEventValue::Null)
            .validate(&tree)
            .expect_err("commit is not a button event")
            .code(),
        PluginErrorCode::InvalidUi
    );
}

#[test]
fn ui_tree_rejects_malformed_documents() {
    for json in ["", "null", "[]", "{}", "true", "{}{}", "{\"id\":\"root\"}"] {
        assert_eq!(raw_error(json), PluginErrorCode::InvalidUi, "{json}");
    }
}

#[test]
fn ui_tree_rejects_duplicate_json_keys() {
    assert_eq!(
        raw_error(r#"{"id":"root","id":"root-again","type":"divider"}"#),
        PluginErrorCode::InvalidUi
    );
    assert_eq!(
        raw_error(
            r#"{"id":"root","type":"column","children":[{"id":"a","type":"divider","type":"text"}]}"#
        ),
        PluginErrorCode::InvalidUi
    );
    assert_eq!(
        raw_error(r#"{"id":"root","type":"heading","labelKey":"a","labelKey":"b"}"#),
        PluginErrorCode::InvalidUi
    );
}

#[test]
fn ui_tree_rejects_duplicate_ids_in_a_slot() {
    assert_invalid(&column(
        "root",
        vec![
            json!({"id": "same", "type": "text", "labelKey": "a"}),
            json!({"id": "same", "type": "text", "labelKey": "b"}),
        ],
    ));
}

#[test]
fn ui_tree_rejects_duplicate_ids_across_the_whole_tree() {
    assert_invalid(&column(
        "root",
        vec![
            json!({"id": "dup", "type": "text", "labelKey": "a"}),
            column(
                "nested",
                vec![json!({"id": "dup", "type": "text", "labelKey": "b"})],
            ),
        ],
    ));
    assert_invalid(&column(
        "dup",
        vec![json!({"id": "dup", "type": "text", "labelKey": "a"})],
    ));
}

#[test]
fn ui_tree_enforces_node_depth_and_string_limits() {
    assert!(UiTree::parse(&nested_column(MAX_UI_DEPTH).to_string()).is_ok());
    assert_eq!(
        raw_error(&nested_column(MAX_UI_DEPTH + 1).to_string()),
        PluginErrorCode::InvalidUi
    );

    let longest_label = "x".repeat(MAX_UI_STRING_CHARS);
    let overlong_label = "x".repeat(MAX_UI_STRING_CHARS + 1);
    assert!(
        UiTree::parse(
            &json!({"id": "root", "type": "heading", "labelKey": longest_label}).to_string()
        )
        .is_ok()
    );
    assert_invalid(&json!({"id": "root", "type": "heading", "labelKey": overlong_label}));
    assert_invalid(
        &json!({"id": "root", "type": "button", "labelKey": "b", "a11yKey": overlong_label, "variant": "danger"}),
    );
    assert_invalid(
        &json!({"id": "root", "type": "textInput", "labelKey": "t", "a11yKey": "a", "value": overlong_label}),
    );
    assert_invalid(
        &json!({"id": "root", "type": "textInput", "labelKey": "t", "a11yKey": "a", "value": "ok", "placeholderKey": overlong_label}),
    );

    let longest_id = "i".repeat(MAX_UI_ID_CHARS);
    let overlong_id = "i".repeat(MAX_UI_ID_CHARS + 1);
    assert!(UiTree::parse(&json!({"id": longest_id, "type": "divider"}).to_string()).is_ok());
    assert_invalid(&json!({"id": overlong_id, "type": "divider"}));

    assert_eq!(ui_id(&longest_id).as_str(), longest_id.as_str());
    assert_eq!(
        UiId::parse("").expect_err("empty id is rejected").code(),
        PluginErrorCode::InvalidUi
    );
    assert_eq!(
        UiId::parse(&overlong_id)
            .expect_err("overlong id is rejected")
            .code(),
        PluginErrorCode::InvalidUi
    );
}

#[test]
fn ui_tree_enforces_raw_json_and_node_count_limits() {
    let tree = column(
        "root",
        vec![json!({"id": "body", "type": "text", "labelKey": "body"})],
    )
    .to_string();
    let exact = format!("{tree}{}", " ".repeat(MAX_UI_JSON_BYTES - tree.len()));
    assert_eq!(exact.len(), MAX_UI_JSON_BYTES);
    assert!(UiTree::parse(&exact).is_ok());

    let oversized = format!("{tree}{}", " ".repeat(MAX_UI_JSON_BYTES + 1 - tree.len()));
    assert!(oversized.len() > MAX_UI_JSON_BYTES);
    assert_eq!(raw_error(&oversized), PluginErrorCode::InvalidUi);

    assert!(UiTree::parse(&wide_column(MAX_UI_NODES - 1).to_string()).is_ok());
    assert_eq!(
        raw_error(&wide_column(MAX_UI_NODES).to_string()),
        PluginErrorCode::InvalidUi
    );
}

#[test]
fn ui_tree_requires_labels_on_interactive_nodes() {
    assert_invalid(&json!({"id": "root", "type": "button", "a11yKey": "a", "variant": "primary"}));
    assert_invalid(
        &json!({"id": "root", "type": "button", "labelKey": "", "a11yKey": "a", "variant": "primary"}),
    );
    assert_invalid(&json!({"id": "root", "type": "switch", "a11yKey": "a", "value": true}));
    assert_invalid(&json!({"id": "root", "type": "textInput", "a11yKey": "a", "value": "x"}));

    assert!(UiTree::parse(
        &json!({"id": "root", "type": "button", "labelKey": "b", "a11yKey": "a", "variant": "primary"})
            .to_string()
    )
    .is_ok());
    assert!(UiTree::parse(
        &json!({"id": "root", "type": "switch", "labelKey": "s", "a11yKey": "a", "value": true})
            .to_string()
    )
    .is_ok());
    assert!(UiTree::parse(
        &json!({"id": "root", "type": "textInput", "labelKey": "t", "a11yKey": "a", "value": "x"})
            .to_string()
    )
    .is_ok());
}

#[test]
fn ui_tree_requires_accessible_names_on_interactive_nodes() {
    assert_invalid(&json!({"id": "root", "type": "button", "labelKey": "b", "variant": "primary"}));
    assert_invalid(&json!({"id": "root", "type": "switch", "labelKey": "s", "value": true}));
    assert_invalid(&json!({"id": "root", "type": "textInput", "labelKey": "t", "value": "x"}));
    assert_invalid(
        &json!({"id": "root", "type": "button", "labelKey": "b", "a11yKey": "", "variant": "primary"}),
    );

    assert!(UiTree::parse(&json!({"id": "root", "type": "divider"}).to_string()).is_ok());
    assert!(
        UiTree::parse(&json!({"id": "root", "type": "progress", "value": null}).to_string())
            .is_ok()
    );
}

#[test]
fn ui_tree_requires_labels_on_text_bearing_nodes() {
    assert_invalid(&json!({"id": "root", "type": "heading"}));
    assert_invalid(&json!({"id": "root", "type": "text"}));
    assert_invalid(&json!({"id": "root", "type": "badge", "tone": "neutral"}));
    assert_invalid(&json!({"id": "root", "type": "callout", "tone": "danger"}));

    assert!(
        UiTree::parse(&json!({"id": "root", "type": "heading", "labelKey": "title"}).to_string())
            .is_ok()
    );
    assert!(
        UiTree::parse(
            &json!({"id": "root", "type": "badge", "labelKey": "badge", "tone": "neutral"})
                .to_string()
        )
        .is_ok()
    );
}

#[test]
fn ui_tree_rejects_non_finite_or_out_of_range_progress() {
    for valid in ["null", "0", "0.25", "1"] {
        assert!(
            UiTree::parse(&format!(
                r#"{{"id":"root","type":"progress","value":{valid}}}"#
            ))
            .is_ok(),
            "progress {valid} should parse"
        );
    }
    assert!(UiTree::parse(r#"{"id":"root","type":"progress"}"#).is_ok());

    for invalid in [
        "-0.1", "1.1", "1e400", "-1e400", "\"0.5\"", "true", "[]", "{}",
    ] {
        assert_eq!(
            raw_error(&format!(
                r#"{{"id":"root","type":"progress","value":{invalid}}}"#
            )),
            PluginErrorCode::InvalidUi,
            "progress {invalid} should be rejected"
        );
    }
}

#[test]
fn ui_tree_rejects_fields_from_another_component() {
    assert_invalid(&json!({"id": "root", "type": "heading", "labelKey": "t", "children": []}));
    assert_invalid(&json!({"id": "root", "type": "heading", "labelKey": "t", "spacing": "tight"}));
    assert_invalid(&json!({"id": "root", "type": "column", "tone": "neutral"}));
    assert_invalid(&json!({"id": "root", "type": "divider", "spacing": "tight"}));
    assert_invalid(
        &json!({"id": "root", "type": "badge", "labelKey": "b", "tone": "neutral", "disabled": false}),
    );
    assert_invalid(
        &json!({"id": "root", "type": "button", "labelKey": "b", "a11yKey": "a", "variant": "danger", "value": true}),
    );
    assert_invalid(
        &json!({"id": "root", "type": "switch", "labelKey": "s", "a11yKey": "a", "value": true, "variant": "secondary"}),
    );
    assert_invalid(
        &json!({"id": "root", "type": "textInput", "labelKey": "t", "a11yKey": "a", "value": "x", "children": []}),
    );
    assert_invalid(&json!({"id": "root", "type": "progress", "disabled": true}));
}

#[test]
fn ui_tree_allows_at_most_one_primary_button() {
    assert!(UiTree::parse(
        &column(
            "root",
            vec![
                json!({"id": "primary", "type": "button", "labelKey": "p", "a11yKey": "p", "variant": "primary"}),
                json!({"id": "secondary", "type": "button", "labelKey": "s", "a11yKey": "s", "variant": "secondary"}),
                json!({"id": "danger", "type": "button", "labelKey": "d", "a11yKey": "d", "variant": "danger"}),
            ],
        )
        .to_string()
    )
    .is_ok());
    assert!(UiTree::parse(
        &column(
            "root",
            vec![
                json!({"id": "secondary", "type": "button", "labelKey": "s", "a11yKey": "s", "variant": "secondary"}),
                json!({"id": "danger", "type": "button", "labelKey": "d", "a11yKey": "d", "variant": "danger"}),
            ],
        )
        .to_string()
    )
    .is_ok());
    assert_invalid(&column(
        "root",
        vec![
            json!({"id": "first", "type": "button", "labelKey": "a", "a11yKey": "a", "variant": "primary"}),
            json!({"id": "second", "type": "button", "labelKey": "b", "a11yKey": "b", "variant": "primary"}),
        ],
    ));

    let primary = json!({"id": "nested-primary", "type": "button", "labelKey": "n", "a11yKey": "n", "variant": "primary"});
    assert_invalid(&column(
        "root",
        vec![
            json!({"id": "row", "type": "row", "children": [primary]}),
            json!({"id": "second", "type": "button", "labelKey": "b", "a11yKey": "b", "variant": "primary"}),
        ],
    ));
}

#[test]
fn settings_event_requires_current_revision_and_matching_kind() {
    let snapshot = UiSnapshot::new(9, event_tree());
    assert_eq!(snapshot.revision(), 9);
    assert_eq!(snapshot.tree().node_count(), 4);

    let click = event("action", UiEventKind::Click, UiEventValue::Null);
    assert_eq!(click.revision(), 9);
    assert_eq!(click.id().as_str(), "action");
    assert_eq!(click.kind(), UiEventKind::Click);
    assert_eq!(click.value(), &UiEventValue::Null);
    assert_eq!(accept(&snapshot, &click), Ok(()));

    assert_eq!(
        accept(
            &snapshot,
            &UiEvent::new(8, ui_id("action"), UiEventKind::Click, UiEventValue::Null)
        ),
        Err(PluginErrorCode::StaleHandle)
    );
    assert_eq!(
        accept(
            &snapshot,
            &UiEvent::new(10, ui_id("action"), UiEventKind::Click, UiEventValue::Null)
        ),
        Err(PluginErrorCode::StaleHandle)
    );
    assert_eq!(
        accept(
            &snapshot,
            &event("toggle", UiEventKind::Click, UiEventValue::Null)
        ),
        Err(PluginErrorCode::InvalidUi)
    );
    assert_eq!(
        accept(
            &snapshot,
            &event("action", UiEventKind::Commit, UiEventValue::Null)
        ),
        Err(PluginErrorCode::InvalidUi)
    );
    assert_eq!(
        accept(
            &snapshot,
            &event("missing", UiEventKind::Click, UiEventValue::Null)
        ),
        Err(PluginErrorCode::InvalidUi)
    );
}

#[test]
fn settings_event_requires_matching_value_for_interactive_nodes() {
    let snapshot = UiSnapshot::new(9, event_tree());

    for valid in [
        ("action", UiEventKind::Click, UiEventValue::Null),
        ("toggle", UiEventKind::Commit, UiEventValue::Bool(true)),
        (
            "name",
            UiEventKind::Commit,
            UiEventValue::Text("Ada".to_owned()),
        ),
    ] {
        let event = event(valid.0, valid.1, valid.2);
        assert_eq!(event.validate(snapshot.tree()), Ok(()));
    }

    for invalid in [
        ("action", UiEventKind::Click, UiEventValue::Bool(true)),
        (
            "action",
            UiEventKind::Click,
            UiEventValue::Text("go".to_owned()),
        ),
        ("toggle", UiEventKind::Commit, UiEventValue::Null),
        (
            "toggle",
            UiEventKind::Commit,
            UiEventValue::Text("on".to_owned()),
        ),
        ("name", UiEventKind::Commit, UiEventValue::Null),
        ("name", UiEventKind::Commit, UiEventValue::Bool(true)),
    ] {
        assert_eq!(
            event(invalid.0, invalid.1, invalid.2)
                .validate(snapshot.tree())
                .expect_err("event should be rejected")
                .code(),
            PluginErrorCode::InvalidUi
        );
    }

    let longest = UiEventValue::Text("x".repeat(MAX_UI_STRING_CHARS));
    assert_eq!(
        event("name", UiEventKind::Commit, longest).validate(snapshot.tree()),
        Ok(())
    );
    let overlong = UiEventValue::Text("x".repeat(MAX_UI_STRING_CHARS + 1));
    assert_eq!(
        event("name", UiEventKind::Commit, overlong)
            .validate(snapshot.tree())
            .expect_err("oversized text is rejected")
            .code(),
        PluginErrorCode::InvalidUi
    );
}

#[test]
fn localization_falls_back_from_runtime_locale_to_base_language_to_english() {
    let mut localization = Localization::default();
    localization.insert(
        "zh-CN",
        BTreeMap::from([("settings.save".to_owned(), "保存".to_owned())]),
    );
    localization.insert(
        "zh",
        BTreeMap::from([("settings.title".to_owned(), "标题".to_owned())]),
    );
    localization.insert(
        "en",
        BTreeMap::from([
            ("settings.title".to_owned(), "Title".to_owned()),
            ("settings.help".to_owned(), "Help".to_owned()),
        ]),
    );

    assert_eq!(
        localization.translate("zh-CN", "settings.save"),
        Some("保存")
    );
    assert_eq!(
        localization.translate("zh-CN", "settings.title"),
        Some("标题")
    );
    assert_eq!(
        localization.translate("zh-TW", "settings.title"),
        Some("标题")
    );
    assert_eq!(
        localization.translate("zh-CN", "settings.help"),
        Some("Help")
    );
    assert_eq!(localization.translate("fr", "settings.help"), Some("Help"));
    assert_eq!(localization.translate("fr", "settings.missing"), None);
    assert_eq!(localization.translate("zh-TW", "settings.save"), None);
    assert!(localization.contains_key("zh-CN", "settings.save"));
    assert!(!localization.contains_key("zh-TW", "settings.title"));
    assert!(localization.contains_key("en", "settings.help"));
}
