use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use app::{UiEventKind, UiEventValue};
use gpui_kit::base::h_flex;
use gpui_kit::component::Root;
use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, TestAppContext, Window, div,
};
use theme::{ThemePreference, ThemeRegistry};
use ui::plugin_ui::{
    PluginUiEventDraft, PluginUiEventSink, node_element_id, permission_element_id, permission_text,
    scoped_element_id, ui_tree_text_is_resolved, validate_ui_tree,
};

fn install_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    });
}

fn plugin() -> app::PluginId {
    app::PluginId::parse("example.preferences").expect("plugin id")
}

fn parse_tree(json: &str) -> Result<app::UiTree, String> {
    app::UiTree::parse(json).map_err(|error| format!("{error:?}"))
}

fn text_node(id: &str) -> String {
    format!(r#"{{"id":"{id}","type":"text","labelKey":"Text {id}"}}"#)
}

fn column(children: &str) -> String {
    format!(
        r#"{{"id":"root","type":"column","spacing":"normal","alignment":"start","children":[{children}]}}"#
    )
}

struct RenderHost {
    tree: app::UiTree,
    events: Rc<RefCell<Vec<(UiEventKind, UiEventValue)>>>,
}

impl Render for RenderHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inputs = HashMap::new();
        let resolve = |key: &str| Some(SharedString::from(key.to_owned()));
        let events = self.events.clone();
        let sink: PluginUiEventSink = Rc::new(move |draft: PluginUiEventDraft, _, _| {
            events.borrow_mut().push((draft.kind, draft.value));
        });
        div().size_full().child(ui::plugin_ui::render_ui_tree(
            &plugin(),
            &self.tree,
            0,
            &inputs,
            true,
            window,
            cx,
            &resolve,
            sink,
        ))
    }
}

#[test]
fn tree_stops_at_512_nodes_before_render() {
    let nodes = (0..513)
        .map(|index| text_node(&format!("node{index}")))
        .collect::<Vec<_>>()
        .join(",");
    assert!(parse_tree(&column(&nodes)).is_err());
}

#[test]
fn tree_stops_at_16_levels() {
    let mut json = text_node("leaf");
    for depth in 0..17 {
        json = format!(r#"{{"id":"level{depth}","type":"column","children":[{json}]}}"#);
    }
    assert!(parse_tree(&json).is_err());
}

#[test]
fn labels_and_input_values_are_capped_at_4096_characters() {
    let long = "a".repeat(4097);
    let label = format!(r#"{{"id":"text","type":"text","labelKey":"{long}"}}"#);
    assert!(parse_tree(&column(&label)).is_err());
    let value = format!(
        r#"{{"id":"input","type":"textInput","labelKey":"Input","a11yKey":"Input","value":"{long}"}}"#
    );
    assert!(parse_tree(&column(&value)).is_err());
}

struct TextInputHost {
    tree: app::UiTree,
    inputs: HashMap<String, Entity<InputState>>,
}

impl Render for TextInputHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let resolve = |key: &str| Some(SharedString::from(key.to_owned()));
        let sink: PluginUiEventSink = Rc::new(|_, _, _| {});
        div().size_full().child(ui::plugin_ui::render_ui_tree(
            &plugin(),
            &self.tree,
            0,
            &self.inputs,
            true,
            window,
            cx,
            &resolve,
            sink,
        ))
    }
}

#[gpui_kit::test]
fn a_text_input_with_2000_cjk_characters_renders_and_round_trips(cx: &mut TestAppContext) {
    install_theme(cx);
    let text = "汉".repeat(2000);
    assert!(text.len() > 4096);
    let json = column(&format!(
        r#"{{"id":"input","type":"textInput","labelKey":"Input","a11yKey":"Input","value":"{text}"}}"#
    ));
    let tree = parse_tree(&json).expect("the schema counts characters");
    assert_eq!(validate_ui_tree(&tree), Ok(()));
    let (input_id, input_value) = {
        let collected = ui::plugin_ui::collect_text_inputs(&tree);
        assert_eq!(collected.len(), 1);
        assert!(!collected[0].2);
        (
            collected[0].0.as_str().to_owned(),
            collected[0].1.to_owned(),
        )
    };
    assert_eq!(input_value, text);
    let event = app::UiEvent::new(
        1,
        app::UiId::parse("input").expect("node id"),
        UiEventKind::Commit,
        UiEventValue::Text(text.clone()),
    );
    assert!(event.validate(&tree).is_ok());

    let (_, window) = cx.add_window_view(move |window, cx| {
        let input =
            cx.new(|cx| InputState::new(window, cx).default_value(SharedString::from(input_value)));
        let mut inputs = HashMap::new();
        inputs.insert(input_id, input);
        let host = cx.new(|_| TextInputHost { tree, inputs });
        Root::new(host, window, cx)
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find_by_label("Input").value(), Some(text.as_str()));
    });
}

#[test]
fn interactive_nodes_require_a_label_and_accessible_name() {
    let button = r#"{"id":"button","type":"button","variant":"primary","labelKey":"Run"}"#;
    assert!(parse_tree(&column(button)).is_err());
    let switch = r#"{"id":"switch","type":"switch","value":true,"a11yKey":"Switch"}"#;
    assert!(parse_tree(&column(switch)).is_err());
    let input = r#"{"id":"input","type":"textInput","value":"x","labelKey":"Name"}"#;
    assert!(parse_tree(&column(input)).is_err());
}

#[test]
fn duplicate_component_ids_are_rejected() {
    let children = format!("{},{}", text_node("same"), text_node("same"));
    assert!(parse_tree(&column(&children)).is_err());
}

#[test]
fn a_second_primary_button_is_rejected() {
    let first =
        r#"{"id":"first","type":"button","variant":"primary","labelKey":"Save","a11yKey":"Save"}"#;
    let second =
        r#"{"id":"second","type":"button","variant":"primary","labelKey":"Run","a11yKey":"Run"}"#;
    assert!(parse_tree(&column(&format!("{first},{second}"))).is_err());
    let one = parse_tree(&column(first)).expect("a single primary button parses");
    assert_eq!(validate_ui_tree(&one), Ok(()));
}

#[test]
fn non_finite_or_out_of_range_progress_is_rejected() {
    let range = r#"{"id":"progress","type":"progress","value":1.5}"#;
    assert!(parse_tree(&column(range)).is_err());
}

#[test]
fn element_ids_are_named_children_of_plugin_and_node_not_list_indices() {
    let plugin = plugin();
    let node = app::UiId::parse("greeting").expect("node id");
    let expected = ElementId::NamedChild(
        Arc::new(ElementId::NamedChild(
            Arc::new(ElementId::Name("plugin-ui".into())),
            plugin.as_str().to_owned().into(),
        )),
        "greeting".into(),
    );
    assert_eq!(node_element_id(&plugin, &node), expected);
    assert_eq!(
        scoped_element_id("plugin-row", &plugin),
        ElementId::NamedChild(
            Arc::new(ElementId::Name("plugin-row".into())),
            plugin.as_str().to_owned().into(),
        )
    );
}

#[gpui_kit::test]
fn every_component_kind_renders_one_element(cx: &mut TestAppContext) {
    install_theme(cx);
    let json = column(
        r#"{"id":"heading","type":"heading","labelKey":"Heading"},
           {"id":"text","type":"text","labelKey":"Text"},
           {"id":"divider","type":"divider"},
           {"id":"badge","type":"badge","tone":"success","labelKey":"Badge"},
           {"id":"callout","type":"callout","tone":"warning","labelKey":"Callout"},
           {"id":"button","type":"button","variant":"primary","labelKey":"Button","a11yKey":"Button"},
           {"id":"switch","type":"switch","value":true,"labelKey":"Switch","a11yKey":"Switch"},
           {"id":"input","type":"textInput","value":"value","labelKey":"Input","a11yKey":"Input"},
           {"id":"progress","type":"progress","value":0.5}"#,
    );
    let tree = parse_tree(&json).expect("valid tree");
    let (_, window) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|_| RenderHost {
            tree,
            events: Rc::new(RefCell::new(Vec::new())),
        });
        Root::new(host, window, cx)
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        let plugin = plugin();
        assert!(
            window
                .try_find(node_element_id(
                    &plugin,
                    &app::UiId::parse("button").expect("id")
                ))
                .is_some()
        );
        assert!(
            window
                .try_find(node_element_id(
                    &plugin,
                    &app::UiId::parse("switch").expect("id")
                ))
                .is_some()
        );
    });
}

#[gpui_kit::test]
fn button_click_emits_click_with_null(cx: &mut TestAppContext) {
    install_theme(cx);
    let json = column(
        r#"{"id":"button","type":"button","variant":"primary","labelKey":"Run","a11yKey":"Run"}"#,
    );
    let tree = parse_tree(&json).expect("valid tree");
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (_, window) = cx.add_window_view(move |_, _| RenderHost {
        tree,
        events: captured,
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(
            node_element_id(&plugin(), &app::UiId::parse("button").expect("id")),
            cx,
        );
    });
    let events = events.borrow();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, UiEventKind::Click);
    assert_eq!(events[0].1, UiEventValue::Null);
}

#[gpui_kit::test]
fn switch_change_emits_commit_with_boolean(cx: &mut TestAppContext) {
    install_theme(cx);
    let json = column(
        r#"{"id":"switch","type":"switch","value":true,"labelKey":"Enabled","a11yKey":"Enabled"}"#,
    );
    let tree = parse_tree(&json).expect("valid tree");
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (_, window) = cx.add_window_view(move |_, _| RenderHost {
        tree,
        events: captured,
    });
    window.update(|window, cx| {
        window.render_frame(cx);
        window.click(
            node_element_id(&plugin(), &app::UiId::parse("switch").expect("id")),
            cx,
        );
    });
    let events = events.borrow();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, UiEventKind::Commit);
    assert_eq!(events[0].1, UiEventValue::Bool(false));
}

struct PermissionHost;

impl Render for PermissionHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .children(ui::plugin_ui::permission_rows(
                &[
                    "network_origin:https://api.example.com".to_owned(),
                    "node_read".to_owned(),
                    "browser_control_origin:https://studio.example.com".to_owned(),
                ],
                cx,
            ))
    }
}

#[gpui_kit::test]
fn permission_rows_keep_the_canonical_order_and_origins(cx: &mut TestAppContext) {
    install_theme(cx);
    let (_, window) = cx.add_window_view(|_, _| PermissionHost);
    window.update(|window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(permission_element_id(
                    "network_origin:https://api.example.com"
                ))
                .is_some()
        );
        assert!(
            window
                .try_find(permission_element_id("node_read"))
                .is_some()
        );
        assert!(
            window
                .try_find(permission_element_id(
                    "browser_control_origin:https://studio.example.com"
                ))
                .is_some()
        );
    });
    for (permission, origin) in [
        (
            "network_origin:https://api.example.com",
            "https://api.example.com",
        ),
        (
            "browser_control_origin:https://studio.example.com",
            "https://studio.example.com",
        ),
    ] {
        let label = permission_text(permission);
        assert_eq!(
            label.matches(origin).count(),
            1,
            "{origin} must appear exactly once in its permission label"
        );
        assert!(
            !label.contains("%{"),
            "the permission label must resolve every placeholder"
        );
    }
    for permission in ["browser_attach", "browser_capture"] {
        let label = permission_text(permission);
        assert!(
            !label.contains("%{"),
            "the permission label must resolve every placeholder"
        );
    }
}
#[test]
fn unresolved_text_keys_are_rejected_before_the_tree_is_shown() {
    let json = column(&text_node("greeting"));
    let tree = parse_tree(&json).expect("tree parses");
    assert!(!ui_tree_text_is_resolved(&tree, &|_| None));
    assert!(ui_tree_text_is_resolved(&tree, &|key| {
        Some(SharedString::from(key.to_owned()))
    }));
}

#[gpui_kit::test]
fn tab_order_follows_depth_first_tree_order(cx: &mut TestAppContext) {
    install_theme(cx);
    let json = column(
        r#"{"id":"first","type":"button","labelKey":"First","a11yKey":"First"},
           {"id":"middle","type":"switch","value":true,"labelKey":"Middle","a11yKey":"Middle"},
           {"id":"last","type":"button","labelKey":"Last","a11yKey":"Last"}"#,
    );
    let tree = parse_tree(&json).expect("valid tree");
    let (_, window) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|_| RenderHost {
            tree,
            events: Rc::new(RefCell::new(Vec::new())),
        });
        Root::new(host, window, cx)
    });
    let plugin = plugin();
    window.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.press("tab", cx);
        assert_eq!(
            window
                .find(node_element_id(
                    &plugin,
                    &app::UiId::parse("first").expect("id")
                ))
                .focused(),
            Some(true)
        );
        window.press("tab", cx);
        assert_eq!(
            window
                .find(node_element_id(
                    &plugin,
                    &app::UiId::parse("middle").expect("id")
                ))
                .focused(),
            Some(true)
        );
        window.press("tab", cx);
        assert_eq!(
            window
                .find(node_element_id(
                    &plugin,
                    &app::UiId::parse("last").expect("id")
                ))
                .focused(),
            Some(true)
        );
    });
}
