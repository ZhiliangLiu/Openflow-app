use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use project_model::NodeKey;

use crate::AppHandle;

#[derive(Default)]
pub(crate) struct GeneratingNodes {
    counts: Mutex<HashMap<NodeKey, u32>>,
}

pub(crate) struct GeneratingNodesGuard {
    owner: Arc<GeneratingNodes>,
    keys: Vec<NodeKey>,
}

impl GeneratingNodes {
    pub(crate) fn register(
        self: &Arc<Self>,
        keys: impl IntoIterator<Item = NodeKey>,
    ) -> GeneratingNodesGuard {
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        let mut counts = self
            .counts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for key in keys {
            if !seen.insert(key.clone()) {
                continue;
            }
            let count = counts.entry(key.clone()).or_insert(0);
            *count = count.saturating_add(1);
            unique.push(key);
        }
        drop(counts);
        GeneratingNodesGuard {
            owner: Arc::clone(self),
            keys: unique,
        }
    }

    pub(crate) fn contains(&self, key: &NodeKey) -> bool {
        self.counts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(key)
    }
}

impl Drop for GeneratingNodesGuard {
    fn drop(&mut self) {
        let mut counts = self
            .owner
            .counts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for key in &self.keys {
            if let Some(count) = counts.get_mut(key) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    counts.remove(key);
                }
            }
        }
    }
}

impl AppHandle {
    pub(crate) fn is_node_generating(&self, key: &NodeKey) -> bool {
        self.0.generating_nodes.contains(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(canvas: &str, node: &str) -> NodeKey {
        NodeKey::new(
            project_model::SymbolScope::Canvas(
                project_model::SymbolId::parse(canvas).expect("canvas"),
            ),
            project_model::SymbolId::parse(node).expect("node"),
        )
    }

    #[test]
    fn register_dedupes_counts_and_releases_on_drop() {
        let nodes = Arc::new(GeneratingNodes::default());
        let main_hero = key("main", "hero");
        let other_hero = key("other", "hero");
        {
            let first = nodes.register([main_hero.clone(), main_hero.clone()]);
            assert!(nodes.contains(&main_hero));
            assert!(!nodes.contains(&other_hero));
            let second = nodes.register([main_hero.clone()]);
            drop(first);
            assert!(nodes.contains(&main_hero));
            drop(second);
        }
        assert!(!nodes.contains(&main_hero));
    }

    #[test]
    fn poisoned_mutex_is_recovered() {
        let nodes = Arc::new(GeneratingNodes::default());
        let main_hero = key("main", "hero");
        let guard = nodes.register([main_hero.clone()]);
        let poisoned = Arc::clone(&nodes);
        let result = std::thread::spawn(move || {
            let _held = poisoned.counts.lock().expect("lock");
            panic!("poison generating nodes");
        })
        .join();
        assert!(result.is_err());
        assert!(nodes.contains(&main_hero));
        drop(guard);
        assert!(!nodes.contains(&main_hero));
    }
}
