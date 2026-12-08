use app::WorkspacePath;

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
            self.active = Some(index);
            return;
        }
        self.tabs.push(WorkspaceTab {
            target,
            pinned: true,
        });
        self.active = Some(self.tabs.len().saturating_sub(1));
        self.preview = None;
    }

    pub fn pin_active(&mut self) {
        if let Some(index) = self.active
            && let Some(tab) = self.tabs.get_mut(index)
        {
            tab.pinned = true;
            self.preview = None;
        }
    }

    pub fn close(&mut self, target: &WorkspaceTabTarget) {
        if let Some(index) = self.tabs.iter().position(|tab| &tab.target == target) {
            let removed = self.tabs.remove(index);
            self.push_closed(removed.target);
            if self.preview == Some(index) {
                self.preview = None;
            }
            self.active = if self.tabs.is_empty() {
                None
            } else {
                Some(index.min(self.tabs.len().saturating_sub(1)))
            };
        }
    }

    pub fn close_others(&mut self, keep: &WorkspaceTabTarget) {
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
        self.active = if self.tabs.is_empty() { None } else { Some(0) };
        self.preview = None;
    }

    pub fn close_right(&mut self, pivot: &WorkspaceTabTarget) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.target == pivot) else {
            return;
        };
        let removed = self.tabs.split_off(index + 1);
        for tab in removed {
            self.push_closed(tab.target);
        }
        self.active = Some(index);
        self.preview = None;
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
        self.active = Some(to);
    }

    fn push_closed(&mut self, target: WorkspaceTabTarget) {
        self.closed.push(target);
        if self.closed.len() > 20 {
            self.closed.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TabStripModel, WorkspaceTabTarget};
    use app::WorkspacePath;

    fn target(name: &str) -> WorkspaceTabTarget {
        WorkspaceTabTarget::Document(WorkspacePath::parse(name).expect("path"))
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
}
