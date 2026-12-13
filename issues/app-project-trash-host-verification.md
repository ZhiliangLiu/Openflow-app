# Moving a deleted project to the macOS Trash or Windows Recycle Bin is unverified

Module: app

## Background

`delete_project(directory, move_to_trash)` in `crates/app/src/project_library.rs` validates the registration, symlinks, the open project, the home directory, the edit lease and `openflow.toml`, then calls `move_project_to_trash`; that function uses `trash::TrashContext`, deliberately sets `trash::macos::DeleteMethod::NsFileManager` on macOS instead of the crate's default Finder method, and leaves Windows and Linux on the default backend. The UI exposes the option as `DeleteProjectOptions::move_to_trash` and the `projects-delete-trash` checkbox in `crates/ui/src/home/projects.rs`, unchecked by default. The old version only removed a project from the list (`master:apps/web/src/pages/home/pages/projects/index.vue`); the native version adds the system Trash or Recycle Bin path.

The tests do not exercise the real backend. `delete_project_with_trash_moves_the_folder_and_removes_registration` passes a closure that calls `std::fs::rename` into a temporary `trash` directory, and `trash_failure_keeps_the_project_registered` passes a closure that returns an error. They prove validation, ordering and registration behavior, but not Finder Trash or Recycle Bin integration. The shared build host is Linux/WSL, so it cannot exercise Finder Trash or the Windows Recycle Bin.

## Current gap

- There is no macOS run of the real `trash::TrashContext` with `DeleteMethod::NsFileManager`, and no record that the project folder appears in Finder Trash.
- There is no Windows run of the default backend, and no record that the project folder appears in the Recycle Bin.
- There is no record that "Put Back" or "Restore" returns the complete project tree (`openflow.toml`, canvases, assets and project metadata) and that the restored folder can be relocated and opened again.
- There is no record of the failure case on a volume without a trash, where deletion must return `app.project_trash_failed` and keep the registration.

## Impact

Users who delete a project with the Trash option expect to recover it from the operating system. If the backend silently fails or permanently removes the folder, the project is lost; if the registration is removed after a partial move, the user cannot find it. The current tests cannot distinguish these outcomes.

## Suggested next steps

1. On macOS, create a project in a temporary directory, close it, and delete it with "Also move the project folder to the Trash" checked. Confirm that the folder appears in Finder Trash with its files intact, that the project no longer appears in Openflow, and that "Put Back" restores it to the original parent.
2. On Windows 11, repeat the same steps with the Recycle Bin and confirm that "Restore" returns the complete folder.
3. On a volume without a trash, or with the backend forced to fail, confirm that deletion returns `app.project_trash_failed`, keeps the registration and leaves the folder untouched.
4. If a defect is found, fix it in `crates/app/src/project_library.rs` or `crates/ui/src/home/projects.rs` and rerun the affected case.
5. Closing condition: deleting a project on macOS and Windows puts it in Finder Trash and the Recycle Bin respectively, restoring it returns the complete project tree, and the failed-move case keeps the registration; record the operating system version and filesystem for each run.

## Related

- [app module specification › project library operations](../docs/architecture/modules/app.md#project-library-operations)
- [app work order](../docs/migration/tasks/app.md)
- [remediation APP-5](../docs/migration/tasks/remediation.md#app-5)
- [workspace platform coverage issue](workspace-platform-coverage.md)
- `crates/app/src/project_library.rs`, `crates/ui/src/home/projects.rs`
- `Cargo.toml` (`trash = "5.4.1"`)
