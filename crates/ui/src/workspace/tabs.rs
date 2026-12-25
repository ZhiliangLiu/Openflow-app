use std::collections::HashMap;

use app::WorkspacePath;

use super::file_tree::is_canvas_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CenterMode {
    Canvas,
    Document,
    Split,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceTabTarget {
    Canvas(WorkspacePath),
    Document(WorkspacePath),
}

impl WorkspaceTabTarget {
    pub fn path(&self) -> &WorkspacePath {
        match self {
            WorkspaceTabTarget::Canvas(path) | WorkspaceTabTarget::Document(path) => path,
        }
    }

    pub fn is_canvas(&self) -> bool {
        matches!(self, WorkspaceTabTarget::Canvas(_))
    }
}

pub fn tab_file_name(target: &WorkspaceTabTarget) -> &str {
    let path = target.path().as_str();
    path.rsplit('/').next().unwrap_or(path)
}

pub fn tab_labels(targets: &[WorkspaceTabTarget], root_label: &str) -> Vec<String> {
    let mut name_counts: HashMap<&str, usize> = HashMap::with_capacity(targets.len());
    for target in targets {
        *name_counts.entry(tab_file_name(target)).or_insert(0) += 1;
    }
    targets
        .iter()
        .map(|target| {
            let duplicate = name_counts.get(tab_file_name(target)).copied().unwrap_or(0) > 1;
            tab_label(target, duplicate, root_label)
        })
        .collect()
}

pub fn tab_label(target: &WorkspaceTabTarget, show_parent: bool, root_label: &str) -> String {
    let path = target.path().as_str();
    let name = tab_file_name(target);
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    let parent = parent.rsplit('/').next().unwrap_or(parent);
    if target.is_canvas() && is_canvas_path(path) {
        return parent.to_owned();
    }
    if !show_parent {
        return name.to_owned();
    }
    let parent = if parent.is_empty() {
        root_label
    } else {
        parent
    };
    format!("{parent}/{name}")
}

#[derive(Clone, Debug)]
pub struct WorkspaceTab {
    pub target: WorkspaceTabTarget,
    pub pinned: bool,
}

pub struct TabStripModel {
    tabs: Vec<WorkspaceTab>,
    active: Option<usize>,
    closed: Vec<WorkspaceTabTarget>,
    preview: Option<usize>,
}

impl Default for TabStripModel {
    fn default() -> Self {
        Self::new()
    }
}

impl TabStripModel {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            closed: Vec::new(),
            preview: None,
        }
    }

    pub fn open_preview(&mut self, target: WorkspaceTabTarget) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.target == target) {
            self.active = Some(index);
            return;
        }
        if let Some(index) = self.preview
            && let Some(tab) = self.tabs.get(index)
            && !tab.pinned
        {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.target = target;
            }
            self.active = Some(index);
            return;
        }
        self.tabs.push(WorkspaceTab {
            target,
            pinned: false,
        });
        self.active = Some(self.tabs.len().saturating_sub(1));
        self.preview = self.active;
    }

    pub fn open_pinned(&mut self, target: WorkspaceTabTarget) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.target == target) {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.pinned = true;
            }
            if self.preview == Some(index) {
                self.preview = None;
            }
            self.active = Some(index);
            return;
        }
        self.tabs.push(WorkspaceTab {
            target,
            pinned: true,
        });
        self.active = Some(self.tabs.len().saturating_sub(1));
    }

    pub fn pin_active(&mut self) {
        if let Some(index) = self.active
            && let Some(tab) = self.tabs.get_mut(index)
        {
            tab.pinned = true;
            if self.preview == Some(index) {
                self.preview = None;
            }
        }
    }

    pub fn close(&mut self, target: &WorkspaceTabTarget) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.target == target) else {
            return;
        };
        let removed = self.tabs.remove(index);
        self.push_closed(removed.target);
        match self.active {
            Some(active) if active == index => {
                self.active = if self.tabs.is_empty() {
                    None
                } else {
                    Some(index.min(self.tabs.len().saturating_sub(1)))
                };
            }
            Some(active) if active > index => self.active = Some(active.saturating_sub(1)),
            _ => {}
        }
        match self.preview {
            Some(preview) if preview == index => self.preview = None,
            Some(preview) if preview > index => {
                self.preview = Some(preview.saturating_sub(1));
            }
            _ => {}
        }
    }

    pub fn close_others(&mut self, keep: &WorkspaceTabTarget) {
        if !self.tabs.iter().any(|tab| &tab.target == keep) {
            return;
        }
        let keep_preview = self
            .preview
            .and_then(|index| self.tabs.get(index))
            .is_some_and(|tab| &tab.target == keep && !tab.pinned);
        let removed = self
            .tabs
            .iter()
            .filter(|tab| &tab.target != keep)
            .map(|tab| tab.target.clone())
            .collect::<Vec<_>>();
        self.tabs.retain(|tab| &tab.target == keep);
        for target in removed {
            self.push_closed(target);
        }
        self.active = Some(0);
        self.preview = keep_preview.then_some(0);
    }

    pub fn close_right(&mut self, pivot: &WorkspaceTabTarget) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.target == pivot) else {
            return;
        };
        let removed = self.tabs.split_off(index + 1);
        for tab in removed {
            self.push_closed(tab.target);
        }
        if self.active.is_some_and(|active| active > index) {
            self.active = Some(index);
        }
        if self.preview.is_some_and(|preview| preview > index) {
            self.preview = None;
        }
    }

    pub fn close_all(&mut self) {
        let removed = std::mem::take(&mut self.tabs);
        for tab in removed {
            self.push_closed(tab.target);
        }
        self.active = None;
        self.preview = None;
    }

    pub fn reopen_closed(&mut self) -> Option<WorkspaceTabTarget> {
        let target = self.closed.pop()?;
        self.open_pinned(target.clone());
        Some(target)
    }

    pub fn tabs(&self) -> &[WorkspaceTab] {
        &self.tabs
    }

    pub fn closed_count(&self) -> usize {
        self.closed.len()
    }

    pub fn active_target(&self) -> Option<&WorkspaceTabTarget> {
        self.active
            .and_then(|index| self.tabs.get(index))
            .map(|tab| &tab.target)
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        let moved = |index: usize| {
            if index == from {
                to
            } else if from < index && index <= to {
                index - 1
            } else if to <= index && index < from {
                index + 1
            } else {
                index
            }
        };
        self.active = self.active.map(moved);
        self.preview = self.preview.map(moved);
    }

    pub fn rekey_paths(&mut self, from: &str, to: &str) {
        for tab in &mut self.tabs {
            tab.target = rekey_target(&tab.target, from, to);
        }
        for target in &mut self.closed {
            *target = rekey_target(target, from, to);
        }
    }

    fn push_closed(&mut self, target: WorkspaceTabTarget) {
        self.closed.push(target);
        if self.closed.len() > 20 {
            self.closed.remove(0);
        }
    }
}

fn rekey_target(target: &WorkspaceTabTarget, from: &str, to: &str) -> WorkspaceTabTarget {
    match target {
        WorkspaceTabTarget::Canvas(path) => WorkspaceTabTarget::Canvas(rekey_path(path, from, to)),
        WorkspaceTabTarget::Document(path) => {
            WorkspaceTabTarget::Document(rekey_path(path, from, to))
        }
    }
}

pub(crate) fn rekey_path(path: &WorkspacePath, from: &str, to: &str) -> WorkspacePath {
    let text = path.as_str();
    let rekeyed = if text == from {
        Some(to.to_owned())
    } else {
        text.strip_prefix(from)
            .filter(|rest| rest.starts_with('/'))
            .map(|rest| format!("{to}{rest}"))
    };
    match rekeyed {
        Some(rekeyed) => WorkspacePath::parse(&rekeyed).unwrap_or_else(|_| path.clone()),
        None => path.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::{TabStripModel, WorkspaceTabTarget};
    use app::WorkspacePath;

    fn target(name: &str) -> WorkspaceTabTarget {
        WorkspaceTabTarget::Document(WorkspacePath::parse(name).expect("path"))
    }

    fn canvas_target(name: &str) -> WorkspaceTabTarget {
        WorkspaceTabTarget::Canvas(WorkspacePath::parse(name).expect("path"))
    }

    #[test]
    fn preview_replaces_unpinned_tab() {
        let mut tabs = TabStripModel::new();
        tabs.open_preview(target("a.md"));
        tabs.open_preview(target("b.md"));
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active_target(), Some(&target("b.md")));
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
    }

    #[test]
    fn closing_inactive_tab_keeps_active_target() {
        let mut tabs = TabStripModel::new();
        tabs.open_pinned(target("a.md"));
        tabs.open_pinned(target("b.md"));
        tabs.open_pinned(target("c.md"));
        tabs.close(&target("a.md"));
        assert_eq!(tabs.active_target(), Some(&target("c.md")));
    }

    #[test]
    fn moving_tabs_keeps_the_active_tab_and_the_preview() {
        let mut tabs = TabStripModel::new();
        tabs.open_pinned(target("a.md"));
        tabs.open_pinned(target("b.md"));
        tabs.open_pinned(target("c.md"));
        tabs.open_preview(target("d.md"));
        assert_eq!(tabs.preview, Some(3));
        tabs.move_tab(0, 3);
        assert_eq!(tabs.preview, Some(2));
        assert_eq!(tabs.active_target(), Some(&target("d.md")));
        tabs.move_tab(3, 0);
        assert_eq!(tabs.preview, Some(3));
        assert_eq!(tabs.active_target(), Some(&target("d.md")));
        tabs.move_tab(3, 1);
        assert_eq!(tabs.preview, Some(1));
        assert_eq!(tabs.active_target(), Some(&target("d.md")));
    }

    #[test]
    fn duplicate_names_show_parent_directory() {
        let tabs = [
            target("docs/readme.md"),
            target("notes/readme.md"),
            target("guide.md"),
        ];
        assert_eq!(
            super::tab_labels(&tabs, "Workspace"),
            vec![
                "docs/readme.md".to_owned(),
                "notes/readme.md".to_owned(),
                "guide.md".to_owned()
            ]
        );
    }

    #[test]
    fn duplicate_root_name_uses_root_label() {
        let tabs = [target("readme.md"), target("notes/readme.md")];
        assert_eq!(
            super::tab_labels(&tabs, "Workspace"),
            vec![
                "Workspace/readme.md".to_owned(),
                "notes/readme.md".to_owned(),
            ]
        );
    }

    #[test]
    fn canvas_tabs_are_labeled_with_the_canvas_name() {
        let tabs = [
            canvas_target("canvases/main/canvas.json"),
            canvas_target("canvases/ep02/canvas.json"),
            canvas_target("drafts/canvas.json"),
        ];
        assert_eq!(
            super::tab_labels(&tabs[..1], "Workspace"),
            vec!["main".to_owned()]
        );
        assert_eq!(
            super::tab_labels(&tabs, "Workspace"),
            vec![
                "main".to_owned(),
                "ep02".to_owned(),
                "drafts/canvas.json".to_owned(),
            ]
        );
    }

    #[test]
    fn closed_stack_is_bounded_and_reopens() {
        let mut tabs = TabStripModel::new();
        for index in 0..25 {
            tabs.open_pinned(target(&format!("doc-{index}.md")));
        }
        tabs.close_all();
        assert_eq!(tabs.closed_count(), 20);
        assert!(tabs.reopen_closed().is_some());
        assert_eq!(tabs.len(), 1);
    }
    #[test]
    fn renaming_a_path_rekeys_open_and_closed_tabs() {
        let mut tabs = TabStripModel::new();
        tabs.open_pinned(canvas_target("canvases/main/canvas.json"));
        tabs.open_pinned(target("docs/notes.md"));
        tabs.close(&target("docs/notes.md"));
        tabs.rekey_paths("canvases/main/canvas.json", "canvases/story/canvas.json");
        assert!(matches!(
            tabs.active_target(),
            Some(WorkspaceTabTarget::Canvas(path)) if path.as_str() == "canvases/story/canvas.json"
        ));
        assert!(
            tabs.reopen_closed()
                .is_some_and(|target| target.path().as_str() == "docs/notes.md")
        );
        tabs.rekey_paths("docs", "writing");
        assert_eq!(
            tabs.active_target().map(|target| target.path().as_str()),
            Some("writing/notes.md")
        );
    }

    #[test]
    fn open_pinned_preserves_other_preview_tab_and_clears_promoted_preview() {
        let mut tabs = TabStripModel::new();
        tabs.open_preview(target("preview.md"));
        tabs.open_pinned(target("pinned.md"));
        assert_eq!(tabs.preview, Some(0));
        tabs.open_preview(target("next_preview.md"));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.tabs[0].target, target("next_preview.md"));
        assert_eq!(tabs.tabs[1].target, target("pinned.md"));
        tabs.open_pinned(target("next_preview.md"));
        assert_eq!(tabs.preview, None);
        assert!(tabs.tabs[0].pinned);
        tabs.open_preview(target("third.md"));
        assert_eq!(tabs.len(), 3);
    }
}
