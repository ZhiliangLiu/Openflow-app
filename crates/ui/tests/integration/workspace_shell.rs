use app::WorkspacePath;
use ui::workspace::tabs::{TabStripModel, WorkspaceTabTarget};

fn target(name: &str) -> WorkspaceTabTarget {
    WorkspaceTabTarget::Document(WorkspacePath::parse(name).expect("path"))
}

#[test]
fn preview_tab_replacement_and_pin() {
    let mut tabs = TabStripModel::new();
    tabs.open_preview(target("a.md"));
    tabs.open_preview(target("b.md"));
    assert_eq!(tabs.len(), 1);
    tabs.pin_active();
    tabs.open_preview(target("c.md"));
    assert_eq!(tabs.len(), 2);
}

#[test]
fn closing_active_tab_activates_neighbour() {
    let mut tabs = TabStripModel::new();
    tabs.open_pinned(target("a.md"));
    tabs.open_pinned(target("b.md"));
    tabs.open_pinned(target("c.md"));
    tabs.close(&target("b.md"));
    assert_eq!(tabs.active_target(), Some(&target("c.md")));
    tabs.close(&target("c.md"));
    assert_eq!(tabs.active_target(), Some(&target("a.md")));
    tabs.close_all();
    assert_eq!(tabs.active_target(), None);
}

#[test]
fn close_stack_is_bounded() {
    let mut tabs = TabStripModel::new();
    for index in 0..25 {
        tabs.open_pinned(target(&format!("doc-{index}.md")));
    }
    tabs.close_all();
    assert_eq!(tabs.closed_count(), 20);
    assert!(tabs.reopen_closed().is_some());
}
