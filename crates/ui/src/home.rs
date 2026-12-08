pub mod asset_viewer;
pub mod assets;
#[expect(
    clippy::module_inception,
    reason = "module name follows the task file layout"
)]
pub mod home;
pub mod new_project;
pub mod plugins;
pub mod projects;
pub mod welcome;

pub use home::{HomeView, TrumanMapHomeView};
pub use projects::ProjectsView;
