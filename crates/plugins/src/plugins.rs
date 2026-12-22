pub mod asset_cache;
pub mod contracts;
pub mod manifest;
pub mod package;
pub mod runtime;
pub mod scope;
pub mod ui_schema;

#[cfg(feature = "test-support")]
pub mod test_support;

pub use asset_cache::*;
pub use contracts::*;
#[allow(unused_imports, reason = "filled by a later Sprint A task")]
pub use manifest::*;
#[allow(unused_imports, reason = "filled by a later Sprint A task")]
pub use package::*;
#[allow(unused_imports, reason = "filled by a later Sprint A task")]
pub use runtime::*;
#[allow(unused_imports, reason = "filled by a later Sprint A task")]
pub use scope::*;
#[allow(unused_imports, reason = "filled by a later Sprint A task")]
pub use ui_schema::*;

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "plugins.actor_abort_timeout",
    "plugins.call_failed",
    "plugins.call_slow",
    "plugins.component_cache_directory_create_failed",
    "plugins.component_cache_directory_metadata_failed",
    "plugins.component_cache_directory_permissions_failed",
    "plugins.component_cache_directory_read_failed",
    "plugins.component_cache_directory_rejected",
    "plugins.component_cache_entry_read_failed",
    "plugins.component_cache_metadata_failed",
    "plugins.component_cache_read_failed",
    "plugins.component_cache_remove_failed",
    "plugins.component_cache_rename_failed",
    "plugins.component_cache_serialize_failed",
    "plugins.component_cache_write_failed",
    "plugins.deactivation_budget_exceeded",
    "plugins.fuel_reset_failed",
    "plugins.installed",
    "plugins.load_failed",
    "plugins.loaded",
    "plugins.uninstalled",
])
.with_numeric_fields(&["generation"]);
