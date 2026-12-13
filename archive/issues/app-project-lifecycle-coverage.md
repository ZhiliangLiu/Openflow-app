# Coordination of in-flight operations is missing when creating, relocating, removing from the recent list and leaving a project

Module: app

## Background

master's home page supports creating a project by choosing an empty folder (exclusively writing `画布1.json` (canvas 1), with the prompt entry carrying a pending message), reselecting and replacing the recent-list entry when the project folder is lost, and removing an entry from the recent list; leaving the workspace page is refused while canvas operations are unfinished, and when saving fails the user chooses to discard. `workspace`'s `ProjectRegistry::register` supports `previous_directory`, and there is a `forget`. Today `crates/app/src/project.rs` `register_project` always passes `None`, `forget` is never called, and `close_inner` only flushes the save queue.

## Current gap

- There is no `create_project`, `relocate_project`, `forget_project` or `take_pending_agent_message`.
- In-flight canvas operations are not registered, and leaving a project neither waits for nor cancels layout, canvas copying or asset attachment.
- There is no `close_project_discarding_unsaved`; when saving fails, the user cannot discard changes and leave.

## Impact

Users cannot create a project, repair a lost project or clean up the recent list in the app; in-flight operations when leaving a project may write to a closed project.

## Suggested next steps

1. Per [project library operations](../../docs/architecture/modules/app.md#project-library-operations), implemented by [remediation `APP-5`](../../docs/migration/tasks/remediation.md#app-5).
2. Closing condition: `cargo test -p app --locked --test integration project_lifecycle::` covers create (empty/non-empty/with message), relocate, remove without deleting files, wait and cancel on leave, and close after discard.

## Related

- [app module specification](../../docs/architecture/modules/app.md#project-library-operations)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-5](../../docs/migration/tasks/remediation.md#app-5)
- `crates/app/src/project.rs`
