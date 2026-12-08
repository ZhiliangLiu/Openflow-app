pub mod file_tree;
pub mod search;
pub mod tabs;
#[expect(
    clippy::module_inception,
    reason = "module name follows the task file layout"
)]
pub mod workspace;

pub use tabs::{CenterMode, TabStripModel, WorkspaceTabTarget};
pub use workspace::WorkspaceShell;
