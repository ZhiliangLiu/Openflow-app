# The project root may be an ancestor of the data directory, lock directory or startup record directory

Module: app

## Background

The specification requires rejecting a project root that is an ancestor of, or the same directory as, the install directory, data directory, lock directory or startup record directory (`app.project_contains_application_directory`). Today `crates/app/src/project.rs` `switch_project` only rejects a project that is inside or the same as the install directory.

## Current gap

- A path such as the user's home directory that contains the data directory or lock directory is accepted as a project.
- `app.project_contains_application_directory` is missing.

## Impact

Project file watching, project export and `.agent` reads and writes would involve `settings.json`, lock files and logs, and the exported ZIP may contain credentials; cleanup or deletion operations could touch application data.

## Suggested next steps

1. [remediation `APP-4`](../../docs/migration/tasks/remediation.md#app-4) adds `project_checks`, comparing directory identity and paths using `WorkspaceRoot`.
2. Closing condition: `cargo test -p app --locked --test integration project_scope::` covers rejection when the project is an ancestor of, or the same directory as, the install, data, lock and startup record directories.

## Related

- [app module specification](../../docs/architecture/modules/app.md#project-opening-and-locks)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-4](../../docs/migration/tasks/remediation.md#app-4)
- `crates/app/src/project.rs`
