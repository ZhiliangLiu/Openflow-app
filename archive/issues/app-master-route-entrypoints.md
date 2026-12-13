# master's workspace file, export, download and desktop entry points have no app entry

Module: app

## Background

master's `routes/workspaces/{check,clone}.ts`, `routes/workspaces/files/{export,reveal,link,stream,importImage,copy,mkdir}.ts` and `routes/desktop/{openUrl,saveFile,selectSaveFile,providerFile}` were provided by HTTP routes. The specification maps them to `AppHandle` methods and `PlatformPorts` ports (see [legacy route entries](../../docs/architecture/modules/app.md#legacy-route-entries)). Today `crates/app` has only project and canvas saving, and `PlatformPorts` is an empty type.

## Current gap

- There is no `check_project_directory`, `clone_project`, `export_project`, `import_chat_image`, `copy_project_entry`, `create_project_directory`, `project_file_source`, `reveal_project_entry`, `save_project_file_as` or `open_url`.
- `PlatformPorts` has no `Dialogs`, `FileManager`, `UrlOpener`, `Notifications`, `ClipboardAccess` or their fake implementations.
- The workspace interfaces that project export ZIP and executable bundles depend on are not yet consumed.

## Impact

The UI cannot export projects, clone project bundles, import chat images, copy files or reveal files in the file manager.

## Suggested next steps

1. Per [remediation `APP-6`](../../docs/migration/tasks/remediation.md#app-6); depends on `WebClient::download` from [`CN-5`](../../docs/migration/tasks/remediation.md#cn-5) and the workspace project export ZIP.
2. Closing condition: `cargo test -p app --locked --test integration route_entrypoints::` covers success, out-of-bounds paths, cancellation and failure for every entry point.

## Related

- [app module specification](../../docs/architecture/modules/app.md#legacy-route-entries)
- [app work order](../../docs/migration/tasks/app.md)
- [remediation APP-6](../../docs/migration/tasks/remediation.md#app-6)
- [workspace module specification](../../docs/architecture/modules/workspace.md)
- [app-connectors-boundary](app-connectors-boundary.md)
