# `workspace`

> Priority: P0　Owning agent: unassigned　Type: business crate　Location: `crates/workspace/`

## Responsibilities

The **single entry point for all user data disk writes**, and the single entry point for reading user files. Other crates only send and receive bytes or values and do not touch the filesystem (except `logging`, which writes its own log database).

- **Workspace root and path validation**: access relative paths level by level from an opened root handle, rejecting escapes, symbolic links, Windows reparse points and invalid path segments.
- **Atomic saving**: stage the complete file in the target directory, flush it, then atomically overwrite or publish exclusively.
- **File operations**: read (all, a range, or with a limit), list directories (including paged search), metadata, create directories, copy, rename, delete, import external files into the asset directory.
- **Concurrency coordination**: reads and writes of the same path queue up, structural operations on overlapping paths exclude each other, and conflicts return explicit errors.
- **Edit leases and change notifications**: only one Openflow process may edit the same project per user at a time. Active projects can subscribe to filesystem notifications.
- **Asset directory management**: import and move files under `assets/`, and run confirmed cleanup according to asset ownership provided by [canvas](canvas.md). The global asset library is `assets/` under the data directory, opened as an independent `WorkspaceRoot`.
- **Project list**: registration, renaming, recent use and existence checks for known projects and recent scenes.
- **Global settings access**: read and write `settings.json` in the data directory, preserving unknown fields and key order, with the file readable only by the current user, and reload after external modification.
- **Data directory and private temporary root**: create the data directory and its subdirectories, provide the private temporary root used by child processes (browser profile directories), and sweep leftovers at startup.
- **Project export and executable bundles**: write the project directory to a ZIP within bounds; stage, inspect and delete by identity an executable bundle directory tree with an execute-bit policy.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Drop |
|---|---|---|---|
| `apps/server/src/utils/workspace/files.ts` | `resolveWorkspacePath`, `lockWorkspaceFiles`, `copyWorkspaceFile`, `renameWorkspaceFile`, `hasCanvasFile`, `removeWorkspaceFile` | Relative path rules, forbidding modification of the root, mutual exclusion of adjacent paths, keeping published content when a copy fails, rename not overwriting an existing target. Canvas deletion is serialized per project and keeps at least one canvas. The new implementation adds validation of intermediate path segments. | HTTP file link signing, request objects |
| `apps/server/src/utils/workspace/index.ts` | `getWorkspaceRoot`, `resolveWorkspace` | Default root `<data directory>/workspaces`, created when missing, permissions `0700`, must be a regular directory and not a link. A workspace is a regular directory pointed to by an absolute path; the application installation directory and its subdirectories are rejected. | Server-side request authorization |
| `apps/server/src/utils/workspace/download.ts`, `apps/server/src/utils/workspace/chatImages.ts` | `downloadPublicFile`, `importImage` | Project bundles are HTTPS only. Chat image downloads are limited to 20 MiB and 30 seconds, and the actual format is verified before writing to `assets/chatImages`. | HTTP route entry points |
| `apps/server/src/routes/workspaces/clone.ts` | Download a project bundle and validate canvas candidates | ZIP download and unpacked content are each limited to 512 MiB, with at most 20,000 entries in total. Only canvas JSON candidates outside `assets` and no larger than 20 MiB are validated, and files in the bundle are saved as bytes. The target directory name is `<name>-<random suffix>` (`mkdtemp`): the name replaces `<>:"/\|?*` and control characters with `_`, strips trailing dots and spaces, truncates to 80 characters, and uses `Openflow` when the name is empty or a Windows reserved device name. The whole clone (download, unpack, validate, publish) has a 300-second limit, with user cancellation and timeout reported separately. On failure the target directory is cleaned up only after identity verification matches. | Route shell |
| `apps/server/src/routes/workspaces/files/export.ts` | Project export ZIP | At most 10,000 files and directories, with file total bytes and the ZIP each at most 1 GiB. Names containing `\` or `:`, symbolic links and special files are rejected; after opening a file, device number and inode are compared and a change aborts the export, which is cancellable. | Whole-archive in-memory buffering, HTTP response and download file name |
| `apps/server/src/utils/assets/index.ts` | `getAssetsDirectory`, `readAssetFile`, `writeAssetFile`, `createAssetDirectory`, `moveAsset`, `removeAsset`, `importAssetFile`, `queryAssets` | The global asset library is `<data directory>/assets`, created when missing, and read, write, directory creation, move and delete are performed with that directory as the root. Asset edit reads and writes are limited to 100 MiB, and revisions are verified with SHA-256. When no revision is specified, new assets are published exclusively. The default import location is `assets/imported/<UUID><extension>`. `queryAssets` returns at most 50 items per page (default 20) and scans at most 2000 items per page; with a search term it recurses (depth at most 64) and matches files by case-insensitive substring of name and path; the cursor is bound to the directory and search term, and an invalidated cursor triggers a new query. | Route shell, in-process iterator cache |
| `packages/file/src/index.ts`, `packages/file/src/access.ts`, `packages/file/src/renameExclusive.ts` | `writeAtomic`, `acquireFileAccess`, `renameExclusive` | Write the temporary file completely first, then publish by same-volume exclusive rename or hard link; the temporary name is `.write-<UUID>.tmp`, which a legacy crash can leave behind. Default file permissions `0600`. Overwriting renames retry when the target is busy, for 5 seconds in total at 100 ms intervals. Read/write locks are FIFO, with at most 64 readers per file and exclusive writes. | Forwarding to the Node and Bun file APIs |
| `apps/server/src/routes/workspaces/files/read.ts`, `apps/server/src/routes/workspaces/files/write.ts` | The `revision` of a file snapshot, `expectedRevision` of conditional writes | Compute a lowercase hexadecimal SHA-256 over the raw bytes; return a conflict when the old content has changed or has been moved away. | HTTP parameters and encoding conversion; text encoding is handled by [text](text.md) |
| `apps/server/src/routes/workspaces/files/list.ts` | Project directory enumeration | Enumerate regular files and directories and return `/`-separated relative paths. | HTTP parameters and UI-facing sorting |
| `apps/server/src/utils/conf/index.ts`, `apps/server/src/routes/settings/save.ts` | `config`, `removeLegacySettings`, `saveQueue` | `settings.json` under `OPENFLOW_DATA_DIR`, Unix permissions `0600`, serialized saves. Root keys include `settings`, `pluginInstalledAt`, `mediaGenerationDisabledOnce`, `disabledSkills`, `mcpServers`, `mcpBundles`, `toolConfigs`, `nodeConfigs`, `extConfigs`, `remoteConnections`, `a2a`. The data directory is created recursively when missing. `conf` re-reads from disk on every read and watches with `watch: true`, so external modifications are visible immediately. The migration preserves existing data and unknown keys. | Route shell, startup cleanup of the legacy runtime |
| `apps/web/src/stores/workspace.ts`, `apps/web/src/stores/settings.ts`, `apps/web/src/bootstrap/creation.ts` | `useWorkspaceStore` (`addProject`, `openProject`, `renameProject`, `removeProject`, `addScene`, `renameScene`, `removeScene`), `settingsStorage`, `createCreationApp` | `settings.stores["openflow.projectList"]` stores `project`, `projectList` and `sceneList`, deduplicates by canonical directory, puts the most recently opened first, and removing a registration does not delete files. Renaming trims leading and trailing whitespace and must not be empty, and the current project is updated in sync. The scene list is separate from the project list, and entries have the same shape. | The Pinia persistence mechanism and the fallback path that reads legacy `localStorage` per web origin |

`master`'s in-process path locks cannot coordinate two desktop processes. The project edit lease and active project watching use native primitives. The legacy Unix project allows some file names that Windows cannot express, and the native version enforces portable path rules uniformly. Such files stay on disk and can be opened after the user renames them to a valid name.

## Boundaries (what this does not do)

- **Does not parse file content**: the formats of canvases, sessions and documents belong to their own crates; this module handles only bytes, paths and metadata. Judgments such as `isCanvasFile` ("is this a canvas") are provided by `canvas`, and `app` combines the two when it needs to scan a project.
- **Does not decide what to delete**: the delete interfaces require the caller to present evidence confirmed by the user (see the contract), and this module never cleans up assets on its own. Computation of cleanup candidates (which asset directories are no longer referenced) is provided by `canvas` from node data, and `workspace` only executes.
- Does no networking: project bundles and chat images are downloaded by `app` through `WebClient::download` from [connectors](connectors.md); this module contains no HTTP client and only receives bytes and unpacks them safely.
- Does not decide the export target: the target directory of a project export is authorized by `app` through the user's save dialog and handed to this module.
- Does not discover the data directory location: platform default paths and the `OPENFLOW_DATA_DIR` choice belong to `app`; this module only creates and opens at a given path.
- Does no UI: directory picker dialogs are in `ui`.
- Does not write the log database: `logging` writes its own log directory.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Root directory capability and atomic publishing | First verify `cap-std` / `cap-fs-ext` and platform file primitives | Must verify rejecting symbolic links and reparse points segment by segment, and operating through relative handles throughout. Only staging schemes that can publish under the target parent directory handle are accepted. On macOS the real name of a directory entry is obtained safely through parent directory enumeration and handle identity matching, without `unsafe` or platform FFI. |
| Content revision numbers | SHA-256, preferably reusing an existing implementation | Match legacy snapshot revision numbers exactly; algorithm and version selection are in [migration plan §3](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection). |
| Source file digests | `blake3` 1.8.9 | BLAKE3 of the exact bytes read under the checked read permit, with metadata and filesystem identity recorded before and after the read; SHA-256 stays for file revisions and protocol compatibility. |
| Blocking IO, queues and notifications | `tokio` 1 | Reuse the runtime held by `app`, using `spawn_blocking` and synchronization primitives. |
| Edit leases | `std::fs::File::try_lock` | Use the same verified lock file handle, released by the operating system on close or process exit. |
| File watching | `notify` | External change notifications for the active project. Platform limitations are confirmed by acceptance tests. |
| Archives | `zip` | Unpack cloned projects and executable bundles, limiting size and entries, rejecting out-of-bounds paths and non-regular entries; project export is written as a stream. |
| Serialization | `serde_json` with `preserve_order` | Settings files, preserving unknown fields and the original spelling and order of keys. Order must also be preserved when `cargo test -p workspace` builds alone, so it is declared in this crate's manifest rather than relying on feature unification from other crates. |

## Design

### Workspaces and paths

- `app` hands a user-authorized absolute directory to `WorkspaceRoot::open`. Opening canonicalizes the absolute path once, then stores it as a regular directory handle and its identity; the canonicalized path is used for display and project registration. Subsequent reads, enumeration, creation, publishing, renaming and deletion all use handle-relative operations and never reopen by the canonicalized string. The settings data directory uses the same file boundary.
- `WorkspacePath` is a UTF-8 relative path separated by `/`, preserving case and Unicode as-is. Other than the empty string that represents the root, it rejects empty segments, `.`, `..`, absolute paths, backslashes, Windows volume prefixes, control characters, `<>:"|?*`, Windows reserved names and segments ending in a dot or space. Total length is at most 4096 bytes and a single segment at most 255 bytes. The portable rules also apply to existing paths. The empty path may be used only for directory enumeration and metadata. Canvas node IDs must independently pass path segment validation before they can be used for asset directories.
- Open and check directories segment by segment, opening or checking the leaf as required by the operation. Unix uses directory-relative operations that do not follow symbolic links. Windows opens components relative to the parent handle and rejects entries with the reparse attribute, including junctions. Relative opening, checking and subsequent operations are all bound to the same object; validating an absolute string and then reopening by string is forbidden. Operations that create directories create each level safely, and a plain `write` requires the parent directory to already exist. The operation is rejected when the platform or filesystem cannot satisfy these constraints. See the [cap-fs-ext directory interface](https://docs.rs/cap-fs-ext/latest/cap_fs_ext/trait.DirExt.html), [Linux openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) and the [Windows reparse point documentation](https://learn.microsoft.com/en-us/windows/win32/fileio/reparse-points-and-file-operations).
- Enumeration returns only regular files and directories that can be represented as `WorkspacePath`. Links, special files and unrepresentable entries are skipped, and a failure to read the directory itself is returned as a typed error. Direct operations on a known target return the corresponding path, link or type error. Enumeration results can change before use, so each segment is revalidated when used.
- Staging names produced by this module are invisible to enumeration and watching: `.openflow-<UUID>.tmp`, `.openflow-<UUID>.stage` and `.write-<UUID>.tmp` left by legacy crashes (`<UUID>` is 36 lowercase characters with hyphens). `list`, `list_page`, `watch`, export and project copy all skip these names; direct access by name is unaffected.
- Leftover staging items are cleaned up by `Workspace::remove_stale_temporaries`. The caller must already hold the project's edit lease; only the names above, regular files and `.stage` directories whose last modification time is earlier than the given duration (`app` uses 24 hours) are processed, deleted after identity verification without following links, and directory contents are removed regardless of type. The staging and destruction paths themselves never reclaim directories by name.

### Atomic writes

Provides the durable batch and recovery API for [project transactions](project-model.md#project-transactions-wal-and-session-undo), keyed by identity and revision with same-volume staging. A single-project commit allows controlled file moves and before/after mirrors; when recovery meets an unknown revision it preserves external data and the journal. `app` owns business patches, undo, the trash root and the conflict UI.

Exclusively create a temporary file owned only by this operation (name `.openflow-<UUID>.tmp`) in the already opened target parent directory, write all bytes and sync the file, then publish. Conditional overwrite compares the on-disk content revision within the write permit of the same file, as close as possible to the platform atomic replace operation. When the target or parent directory no longer exists, or the current bytes do not match, return `Conflict`. `write_checked` additionally compares the expected directory entry key and re-verifies the project root and parent directory identity before publishing. When recreating a missing target, the original directory entry key is valid only when the parent directory and target name match. New files use an atomic publish primitive in the same directory that does not overwrite the target (a verified exclusive rename or a hard link on filesystems that support it). When the target name already exists, return `AlreadyExists` and keep the existing target. On failure or cancellation before publishing, clean up unpublished temporary files owned only by this operation and preserve the original error. When cleaning up the staging name or syncing the directory fails after publishing, log `warn` and still report the committed revision number. Power-loss durability and directory sync behavior are measured on each platform.

Published files are always `0600` on Unix, and remain `0600` after overwriting an existing file: `write`, `write_checked`, copy, asset import and ZIP unpacking all follow the same rule, matching the default permissions of the legacy `writeAtomic`. Executable bundles are the only exception, see [Executable bundles](#executable-bundles). Windows keeps the directory-inherited ACL by default. `WriteOptions::owner_only` states "accessible only to the current user" as a guarantee: on Unix it is already satisfied by `0600`; on Windows it requires narrowing the ACL to the current user, and returns `UnsupportedFilesystem` when that cannot be guaranteed rather than silently degrading. Settings files, key files and files holding connector credentials are all written with `owner_only`.

On Windows, when an overwriting rename hits a sharing violation or access denied (brief holds by antivirus software or indexers), retry every 100 ms for 5 seconds, reusing the legacy `stubborn-fs` parameters; exclusive publishing does not retry and returns `AlreadyExists` on conflict.

`FileRevision` is the SHA-256 of the exact file bytes; read snapshots are computed over the same bytes, and a successful write-back returns the new revision of the actually published bytes. `Overwrite { expected: None }` is only for flows that explicitly allow unconditional replacement; canvas retries and conflict resolution are in [app](app.md#saving-and-conflicts). Asset import keeps the 100 MiB cap, checked separately during metadata and chunked reads, and the target uses exclusive publishing.

### Concurrency

Reads of the same directory entry share (at most 64 readers), writes are exclusive and FIFO. `WorkspaceEntryKey` consists of the identity of the opened parent directory and the leaf name as recognized by the filesystem, scoped to this process. Equivalent names and multiple open handles to the same directory share one key, and the key stays stable after an atomic overwrite. Hard links with different names occupy different directory entries, because publishing only replaces the specified directory entry. Alias equivalence follows the current filesystem; keying on a lowercase conversion of the display path or on the file inode is not allowed.

When one inode has multiple hard links, if the requested name is not the on-disk spelling of any hard link, it cannot be safely determined which directory entry is meant, and `AmbiguousAlias` is returned. This is an accepted limitation: requests using the on-disk spelling always succeed, and when `app` encounters `AmbiguousAlias` it retries with the spelling returned by `list`, and asks the user to choose an entry if it is still not unique.

Renaming, copying and deletion exclude each other on intersecting paths (including ancestors and descendants), and contention returns `Busy`. Reads, writes and structural operations compare existing path segments by their actual names in the filesystem. Structural permits register segments that do not yet exist under "the identity of the deepest existing ancestor directory": any two structural operations containing non-existent path segments under the same ancestor exclude each other, and the later one returns `Busy`, so alias spellings such as `Assets/New.txt` and `assets/new.txt` do not each get a permit. Exclusive publishing still performs the final arbitration. Cancellable reads or imports respond at queue waits and IO checkpoints. Revision comparison and publishing during a save are serialized against this process's workspace writes. External process modifications may land between the final comparison and publishing, and a detected change reports a conflict. Acceptance records this race window and the power-loss durability boundaries of each filesystem.

Same-volume renames use an exclusive primitive. Names that are case-equivalent but spelled differently may be renamed on the same directory entry. Moving a regular file across volumes first publishes the complete target exclusively, then removes the source after verifying identity. If removing the source fails, only roll back a target that can still be confirmed as published by this operation. Renaming a directory across volumes returns `UnsupportedFilesystem`. Copying a directory keeps the already published part, and copying a directory into itself is rejected.

### Edit leases and watching

Supports structured watching of normalized roots and managed files within the project lease, including closed canvases, the Git HEAD/index and completed batches. `workspace` initializes, creates local checkpoints, reads history and reads specific objects through in-process `gix`. `app` restores text and media with safe transactions; the Git adapter does not check out the working tree directly. See the [Git contract](project-model.md#git-commits-history-and-recovery).

Before publishing an opened project, `app` calls `WorkspaceRoot::try_lock_editing` with the project root handle and a [fixed application lock directory](app.md#project-opening-and-locks) for this user. The fixed directory is independent of the project, `OPENFLOW_DATA_DIR` and the current working directory. The lock file is keyed by the filesystem identity of the opened root, so aliases and different data root choices across processes do not produce two locks. The lock file is empty, stays in place long-term, and has mode `0600` or an equivalent current-user-only ACL. The handle holding the non-blocking operating system exclusive lock is the lease. When a valid lease already exists, return `ProjectInUse`; when opening or verifying the lock file fails, return the specific error. Releasing the lease, a normal exit or process termination all release the operating system lock. This policy coordinates local Openflow instances of the same user.

The active project uses a bounded watch queue. Create, write, move-away and rename convert to relative path notifications, with rename reporting the old and new names separately. Send `RescanRequired` on overflow, when the backend requires a rescan, or when an event cannot be located safely. If the root's display path already points to another object, end this watch and keep the original root handle semantics. When the backend cannot start or stop, `app` can still open, save and manually refresh by revision. Notifications may be duplicated, coalesced or lost; consumers always re-read bytes through the workspace and use revision numbers to distinguish their own saves from external changes.

### Platform primitives

| Capability | macOS | Linux | Windows |
|---|---|---|---|
| Handle-relative open without following links | `cap-std`, `cap-fs-ext` `open_dir_nofollow` and non-following `OpenOptions` | Same as left | Same as left; `cap-primitives` opens with `FILE_FLAG_OPEN_REPARSE_POINT` (`cap-primitives-4.0.3/src/windows/fs/oflags.rs`) |
| Exclusive publishing (fails when the target exists) | `rustix::fs::renameat_with` with `RenameFlags::NOREPLACE`, backed by `RENAME_EXCL` | The same call, backed by `renameat2` with `RENAME_NOREPLACE` (`types.rs` in `rustix-1.1.6`) | No verified handle-relative non-overwriting primitive. `cap-primitives` `rename_unchecked` joins the full path first and then calls `std::fs::rename` (path-based, overwriting), so it cannot serve as exclusive publishing |
| Overwrite publishing | `renameat_with` without flags | Same as left | Same as above, and path-based |
| Directory entry real name | Parent directory enumeration with `(device, inode)` matching | Same as left | Volume serial number with file index matching, unverified |
| Edit lease | `std::fs::File::try_lock` (`flock`, stable since Rust 1.89); the lock file's owner and mode are verified through `rustix` `openat`, `NOFOLLOW`, `fchmod`, `geteuid` | Same as left | `File::try_lock` (`LockFileEx`); no verified safe wrapper for owner SID and ACL verification |
| Active project watching | The platform backend of `notify` | Same as left | Same as left |
| Directory sync | `sync_all` on the directory handle | Same as left | Not applicable |
| File permissions | `0600`, directories `0700` | Same as left | Current-user-only ACL, unverified |

The Unix implementations of `platform.rs` and `lease.rs` depend on `rustix`; the Windows implementation needs a separate branch and must not use `unsafe`. Cells lacking a verified primitive return `UnsupportedFilesystem` on the corresponding platform, without substituting string checks or copy-then-delete.

### Deletion

Before showing the confirmation, `app` uses `prepare_deletion` to capture the opened project, target path, target identity and recursive scope, and only explicit user confirmation of this permanent deletion converts it into a one-time `DeletionApproval`. Execution re-checks the approved root, target identity and scope and rejects a changed target. When the target identity comes from an earlier record (for example the executable bundle directory identity saved in an installation record), `prepare_deletion_expecting` carries the recorded `DirectoryIdentity`: if the current directory identity differs, return `Conflict` and do not enter the confirmation flow. Identifying canvases and protecting the last canvas are done by [app](app.md) calling [canvas](canvas.md); scanning and deletion are serialized per project, and asset and session directories are not counted.

### ZIP project publishing

After `app` obtains ZIP bytes over HTTPS, it stages the whole directory tree in the target parent directory handle. Compressed input and actual unpacked bytes are each at most 512 MiB, with at most 20,000 entries; the caller can tighten the limits. Links, non-regular entries, out-of-bounds paths, duplicate directory entries, name conflicts between files and directories and unrepresentable paths are rejected. File content is decoded, counted, written and synced in chunks. Regular files confirmed valid in the archive are preserved as original bytes.

`app` accesses candidate files through the staging workspace, reads JSON candidates no larger than 20 MiB outside the `assets` directory, and `canvas` confirms at least one openable version 2 canvas. After confirmation passes, the whole directory tree is published exclusively in the same parent directory. An existing target returns `AlreadyExists`. An uncommitted staging directory is cleaned up only after confirming it still belongs to this operation, and business validation failures or cancellation never expose the target. The actual result is returned after commit.

A clone of a semantic project uses an ASCII short name generated from the project name, with a suffix on conflict within the same parent directory; the project identity and display name come from the manifest, see [project model decision 30](project-model.md#key-decisions).

The clone target directory name is generated by `project_directory_name(display_name)`: replace `<>:"/\|?*` and control characters with `_`, strip trailing dots and spaces, truncate to 80 characters; when the result is empty or its stem (before the first `.`) is a Windows reserved device name, use `Openflow`; then append `-` and an 8-character lowercase hexadecimal random suffix. The return value is a single-segment `WorkspacePath` that always passes path validation. When the suffix collides, publishing returns `AlreadyExists` and `app` clones again. The whole clone (download through `connectors`, `stage_project_archive`, canvas validation, `publish`) has a total limit of 300 seconds, and `app` cancels the same `CancellationToken` when the limit is reached; this module only responds to cancellation, and `app` distinguishes user cancellation from timeout and reports them separately.

### Executable bundles

`stage_executable_archive` reuses ZIP staging and `StagedProject::publish` to install MCPB bundles for [connectors](connectors.md#mcpb-local-server-bundles). The caller provides `executable_entries` (an allowlist of relative paths inside the bundle that may be executed) and `ArchiveLimits` (connectors use 50 MiB compressed, 200 MiB unpacked, 20,000 entries). Executable entries that are not inside the archive, are directories, are links or reparse points, and duplicate executable entries that differ only in case are rejected. On Unix the staging directory and all subdirectories are `0700`, regular files `0600` and allowlisted files `0700`; on Windows the target is verified to be under an application-private root accessible only to the current user, and `UnsupportedFilesystem` is returned when this cannot be confirmed. Validate, write and sync first, then publish exclusively, and clean up staging on failure.

`inspect_executable_archive` walks the published directory with capability handles and returns `ArchiveTreeInspection`: the directory identity `DirectoryIdentity` (opaque, serializable as text) and `(relative path, file content SHA-256, executable bit)` sorted by path byte order. Links, abnormal permissions (directories not `0700`, files not `0600`/`0700`), over-limit and directory identity changes during the walk are rejected. The executable bit is decided by whether the allowlist contains the path, not by reading modes in the archive. Encoding and comparison of the tree digest are handled by `connectors`; this module does not interpret entry meanings. Deletion uses `prepare_deletion_expecting` from the previous section.

### Project export

`export_project_archive` writes the project root directory to one ZIP file for the user to save elsewhere. The target is the directory `WorkspaceRoot` (`destination`) that `app` opens after authorization by the save dialog, plus a single-segment file name in it; the canonical path of the target directory must not be inside the project root (including equality), otherwise return `InvalidPath`. The caps are default and maximum: 10,000 entries (files and directories), 1 GiB total file bytes and 1 GiB produced ZIP; the caller can tighten them. Enumerate directory by directory, rejecting names containing `\` or `:`, symbolic links and special files (returning `InvalidPath`, `Symlink`, `UnsupportedEntry`), and skipping this module's staging names; files are opened with non-following handles, and after opening the device number and object number are compared with those seen during enumeration, returning `Conflict` on mismatch; bytes read count toward the limit and exceeding it returns `ArchiveLimit`. The ZIP is written to a staging file as a stream (Deflate, fast level, comparable to the legacy `level: 1`), and cancellation is checked and `ArchiveProgress` reported for each entry and each read chunk. After writing and syncing, publish exclusively; when the target already exists, return `AlreadyExists` if `overwrite` is false, or atomically replace it if true (the user already confirmed in the save dialog). Failure or cancellation cleans up staging and leaves no target. The exported file uses the default Unix new-file permissions (`0666` minus umask), because it is handed to the user to keep.

### Data directory, asset library and private temporary root

`WorkspaceRoot::open_or_create(path)` is used by `app` to open the data directory: the path must be absolute; missing directories are created level by level with permissions `0700`, and existing directories keep their permissions; the final target must be a regular directory and not a link. Afterwards `Workspace::create_private_directory` creates `0700` directories level by level inside the root under the same rules, and `open_directory_root` opens a subdirectory inside the root as a new `WorkspaceRoot` in a handle-relative way. The default project root `<data directory>/workspaces`, the global asset library `<data directory>/assets` and the executable bundle directory `connector-mcpb/` are all created this way. Path selection and legacy directory discovery belong to `app` (see [migration plan §3.2](../../migration/MIGRATION_PLAN.md#32-distribution-and-legacy-data-directories)).

The global asset library is obtained as an independent `WorkspaceRoot` via `open_directory_root("assets")`, after which reads, writes (`WriteMode::Overwrite { expected }` corresponds to the legacy revision check), `create_directory`, `rename` and `prepare_deletion` all use the same interface. `read_limited` checks the byte limit in both the metadata and chunked read phases (100 MiB for assets) and returns `FileTooLarge` when exceeded. `list_page` lists or searches by page: each page has `limit` at most 50 and scans at most 2000 entries; with a search term it recurses (depth at most 64) and returns only files whose name and path in lowercase contain the term; entries are ordered depth-first by path byte order. The cursor is opaque, bound to the root identity, starting directory and search term, records the last returned path, and the next page returns entries after it; directory changes between pages do not produce duplicates. When the cursor does not match the root, directory or search term, or cannot be parsed, return `StaleCursor` and the caller re-queries.

`PrivateTemporaryRoot` is `tmp/` (`0700`) under the data directory, used for private state of child processes such as browser profile directories, and is not user data. `create_directory(prefix)` creates `<prefix>-<UUID>/` (`prefix` must be a single valid path segment), where the `.owner` file is held under an exclusive `File::try_lock` by the owner until the `PrivateTemporaryDirectory` is removed or dropped, and released by the system on process exit. Multiple Openflow processes may run at once, so `sweep_abandoned` deletes only directories whose `.owner` lock can be acquired (the owner has exited) and directories without `.owner` that were created more than 60 seconds ago; deletion does not follow links, and entries such as links and sockets inside a directory are removed directly. `app` calls `sweep_abandoned` once at startup and calls `remove` on directories still held at exit. `PrivateTemporaryDirectory::path` is given to the browser as `--user-data-dir`, and its content is managed by the child process itself.

### Settings file and project list

A semantic project's recent entry is keyed by the [`id` in `openflow.toml`](project-model.md#openflowtoml) and keeps the authorized absolute path, the last opened time and a display cache. The path and file identity are used to open, confirm a copy and relocate; the entry itself does not own the project name. `.openflow/state.json` inside the project uses the existing checked atomic write, and operations verify the same project ID and directory lease. The following describes the pre-cutover behavior of the per-directory project registration rules; scene registration keeps the existing rules.

`settings.json` under the data directory is read as a JSON object. Starting from empty settings is allowed only when the file explicitly does not exist, and the first write uses exclusive publishing. When reading succeeds but the file is not a valid JSON object, return `SettingsCorrupt`, keep the original file in place, and never rename, rebuild or overwrite it automatically. `app` may continue starting with in-memory defaults and display the reason. Permission errors are reported separately from other IO errors, and the original file is still kept.

Updating settings changes only the target path, with nested keys treated as the given path segments and dots in keys treated as ordinary characters. Merge the latest committed object, write back and update the cache serially, preserving unrelated fields at each level. Save by file revision and keep the last committed cache on failure; after an external modification the caller calls `SettingsStore::reload` first and then retries, and the cache never overwrites external content by itself.

`SettingsStore::revision` returns the `SettingsRevision` corresponding to the cache (empty when the file does not exist). `set_if` and `set_many_if` compare the caller revision, the cache revision and the disk revision within the same write lock, and return `Conflict` when any differs. `set_many_if` applies paths and values to the same candidate object in the given order, and commits once all are valid through a single atomic write with a revision check. When the path is empty or an intermediate segment's existing value is not an object, return `InvalidSettingsValue`. A failed commit keeps the original file and the last cache. An empty batch still validates revisions, then returns directly after validation with no disk write.

The legacy `conf` re-reads the disk on every read, so external modifications are visible immediately. The native version uses `SettingsStore::watch` to establish a watch on `settings.json` in the data directory (directory level, non-recursive, only that name, ignoring events caused by its own writes): after an external change it automatically `reload`s after a debounce interval, emitting `SettingsChange::Reloaded` on success, or keeping the last cache and emitting `SettingsChange::ReloadFailed` when content is corrupt or reading fails. When the watch backend is unavailable, `watch` returns an error, `set` and `set_if` still return `Conflict` based on the disk revision, and `app` can `reload` manually.

Settings, keys and project registrations are written with `owner_only`; `open_or_create` guarantees the data directory exists before the first write of `settings.json`.

Project registration uses the `settings.stores["openflow.projectList"]` object. Its `project` is the current project (may be `null`), `projectList` is known projects and `sceneList` is a separate recent scene list. Registration follows a successful semantic open: the directory has a valid `openflow.toml` and Git repository at the same root. `WorkspaceRoot::open` only establishes access to a directory and does not accept a project; legacy directories are refused before registration. Project entries already have the fields `directory` (absolute path), `name` and `lastOpenedAt` (Unix milliseconds). Registration uses the successfully opened directory, preserves existing names and unknown fields, puts the most recently opened item first and makes it the current project; after a project moves, the registration is migrated using the explicitly specified old directory. Registrations are kept when an external disk is disconnected or the directory is temporarily unreachable. `rename` trims leading and trailing whitespace from the name, returns `InvalidName` for an empty name and `NotFound` when the directory is not registered, and updates the current project for the same directory in sync. `sceneList` entries have the same shape as project entries (`directory`, `name`, `lastOpenedAt`): `register_scene` deduplicates by canonical directory and puts the entry first, preserves existing names and defaults the name to the directory name; `rename_scene` and `forget_scene` follow the same rules as project rename and removal, and removal only changes the registration without deleting files. Modifying project registrations preserves `sceneList` and other settings, and modifying scene registrations preserves project registrations. When the key is missing it is read as an empty list; when it exists with an invalid structure, return `InvalidSettingsValue` and keep the original value. The legacy web-origin private cache of `master` only migrates with settings after the legacy version successfully imports it into this on-disk key.

## Contracts

### Provided

```rust
#[derive(Clone)]
pub struct WorkspaceRoot { }
impl WorkspaceRoot {
    pub async fn open(path: &Path) -> Result<Self, WorkspaceError>;
    pub async fn open_or_create(path: &Path) -> Result<Self, WorkspaceError>;
    pub fn path(&self) -> &Path;
    pub fn same_directory(&self, other: &WorkspaceRoot) -> bool;
    pub async fn try_lock_editing(&self, lock_directory: &Path) -> Result<ProjectEditLease, WorkspaceError>;
}

pub struct ProjectEditLease { }

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct WorkspacePath(String);
impl WorkspacePath {
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
    pub fn as_str(&self) -> &str;
    pub fn join(&self, segment: &str) -> Result<Self, WorkspaceError>;
    pub fn parent(&self) -> Option<WorkspacePath>;
}

#[derive(Clone)]
pub struct Workspace { }
impl Workspace {
    pub fn new(root: WorkspaceRoot) -> Self;
    pub async fn read(&self, path: &WorkspacePath, cancel: &CancellationToken) -> Result<FileContent, WorkspaceError>;
    pub async fn read_range(&self, path: &WorkspacePath, range: Range<u64>, cancel: &CancellationToken) -> Result<Vec<u8>, WorkspaceError>;
    pub async fn read_limited(&self, path: &WorkspacePath, max_bytes: u64, cancel: &CancellationToken) -> Result<FileContent, WorkspaceError>;
    pub async fn digest_file(&self, path: &WorkspacePath, cancel: &CancellationToken) -> Result<FileDigest, WorkspaceError>;
    pub async fn digest_file_checked(&self, path: &WorkspacePath, expected: Option<&FileRevision>, cancel: &CancellationToken) -> Result<FileDigest, WorkspaceError>;
    pub async fn stage_checked_input(&self, path: &WorkspacePath, directory: &PrivateTemporaryDirectory, max_bytes: u64, cancel: &CancellationToken) -> Result<StagedInput, WorkspaceError>;
    pub async fn list(&self, path: &WorkspacePath) -> Result<Vec<DirectoryEntry>, WorkspaceError>;
    pub async fn list_page(&self, path: &WorkspacePath, request: &DirectoryPageRequest, cancel: &CancellationToken) -> Result<DirectoryPage, WorkspaceError>;
    pub async fn stat(&self, path: &WorkspacePath) -> Result<Option<FileInfo>, WorkspaceError>;
    pub async fn watch(&self) -> Result<WorkspaceWatcher, WorkspaceError>;
    pub async fn write(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode) -> Result<FileRevision, WorkspaceError>;
    pub async fn write_checked(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, expected_entry: &WorkspaceEntryKey) -> Result<FileRevision, WorkspaceError>;
    pub async fn write_with_options(&self, path: &WorkspacePath, bytes: &[u8], mode: WriteMode, options: WriteOptions) -> Result<FileRevision, WorkspaceError>;
    pub async fn create_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn create_private_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn open_directory_root(&self, path: &WorkspacePath) -> Result<WorkspaceRoot, WorkspaceError>;
    pub async fn copy(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn rename(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), WorkspaceError>;
    pub async fn prepare_deletion(&self, target: &WorkspacePath, recursive: bool) -> Result<DeletionTarget, WorkspaceError>;
    pub async fn prepare_deletion_expecting(&self, target: &WorkspacePath, recursive: bool, expected: &DirectoryIdentity) -> Result<DeletionTarget, WorkspaceError>;
    pub async fn remove_stale_temporaries(&self, older_than: Duration, cancel: &CancellationToken) -> Result<u64, WorkspaceError>;
    pub async fn remove(&self, approval: DeletionApproval) -> Result<(), WorkspaceError>;
    pub async fn import_external(&self, source: &Path, target: &WorkspacePath, cancel: &CancellationToken) -> Result<FileInfo, WorkspaceError>;
    pub async fn import_external_with_revision(&self, source: &Path, target: &WorkspacePath, cancel: &CancellationToken) -> Result<ImportedFile, WorkspaceError>;
    pub async fn stage_project_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, cancel: &CancellationToken) -> Result<StagedProject, WorkspaceError>;
    pub async fn stage_executable_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel: &CancellationToken) -> Result<StagedProject, WorkspaceError>;
    pub async fn inspect_executable_archive(&self, target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel: &CancellationToken) -> Result<ArchiveTreeInspection, WorkspaceError>;
    pub async fn export_project_archive(&self, destination: &WorkspaceRoot, file_name: &WorkspacePath, options: ExportOptions, cancel: &CancellationToken) -> Result<ExportSummary, WorkspaceError>;
}

pub fn project_directory_name(display_name: &str) -> WorkspacePath;

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct WriteOptions { }
impl WriteOptions {
    pub fn owner_only(self) -> Self;
    pub fn with_cancel(self, cancel: CancellationToken) -> Self;
    pub fn with_expected_entry(self, entry: WorkspaceEntryKey) -> Self;
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct DirectoryIdentity(String);
impl DirectoryIdentity {
    pub fn as_str(&self) -> &str;
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
}

pub struct ArchiveTreeInspection { }
impl ArchiveTreeInspection {
    pub fn identity(&self) -> &DirectoryIdentity;
    pub fn entries(&self) -> &[ArchiveTreeEntry];
}
pub struct ArchiveTreeEntry { }
impl ArchiveTreeEntry {
    pub fn path(&self) -> &WorkspacePath;
    pub fn sha256(&self) -> &[u8; 32];
    pub fn executable(&self) -> bool;
}

#[derive(Clone)]
pub struct ExportOptions { }
impl ExportOptions {
    pub fn new() -> Self;
    pub fn with_overwrite(self, overwrite: bool) -> Self;
    pub fn with_limits(self, max_bytes: u64, max_entries: usize) -> Self;
    pub fn with_progress(self, sink: ArchiveProgressSink) -> Self;
}
pub type ArchiveProgressSink = std::sync::Arc<dyn Fn(ArchiveProgress) + Send + Sync>;
pub struct ArchiveProgress { }
impl ArchiveProgress {
    pub fn entries(&self) -> u64;
    pub fn bytes(&self) -> u64;
}
pub struct ExportSummary { }
impl ExportSummary {
    pub fn entries(&self) -> u64;
    pub fn bytes(&self) -> u64;
    pub fn archive_bytes(&self) -> u64;
}

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct DirectoryPageRequest { }
impl DirectoryPageRequest {
    pub fn new(limit: usize) -> Self;
    pub fn with_cursor(self, cursor: DirectoryCursor) -> Self;
    pub fn with_query(self, query: &str) -> Self;
}
pub struct DirectoryPage { }
impl DirectoryPage {
    pub fn entries(&self) -> &[DirectoryEntry];
    pub fn next(&self) -> Option<&DirectoryCursor>;
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryCursor(String);
impl DirectoryCursor {
    pub fn as_str(&self) -> &str;
    pub fn parse(text: &str) -> Result<Self, WorkspaceError>;
}

pub struct PrivateTemporaryRoot { }
impl PrivateTemporaryRoot {
    pub async fn open(data_directory: &WorkspaceRoot) -> Result<Self, WorkspaceError>;
    pub async fn sweep_abandoned(&self, cancel: &CancellationToken) -> Result<u64, WorkspaceError>;
    pub async fn create_directory(&self, prefix: &str) -> Result<PrivateTemporaryDirectory, WorkspaceError>;
}
pub struct PrivateTemporaryDirectory { }
impl PrivateTemporaryDirectory {
    pub fn path(&self) -> &Path;
    pub async fn remove(self) -> Result<(), WorkspaceError>;
}

pub struct WorkspaceWatcher { }
impl WorkspaceWatcher {
    pub async fn next(&mut self) -> Option<WorkspaceChange>;
}

#[non_exhaustive]
pub enum WorkspaceChange {
    PathChanged(WorkspacePath),
    RescanRequired,
}

#[non_exhaustive]
pub enum WriteMode {
    Overwrite { expected: Option<FileRevision> },
    CreateNew,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileRevision(String);
impl FileRevision {
    pub fn as_str(&self) -> &str;
}
pub struct FileContent { }
impl FileContent {
    pub fn path(&self) -> &WorkspacePath;
    pub fn entry_key(&self) -> &WorkspaceEntryKey;
    pub fn into_parts(self) -> (Vec<u8>, FileRevision);
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct FileIdentity(String);
impl FileIdentity {
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileMetadata { }
impl FileMetadata {
    pub fn size(&self) -> u64;
    pub fn modified(&self) -> SystemTime;
    pub fn identity(&self) -> &FileIdentity;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileDigest { }
impl FileDigest {
    pub fn path(&self) -> &WorkspacePath;
    pub fn blake3(&self) -> &str;
    pub fn revision(&self) -> Option<&FileRevision>;
    pub fn metadata_before(&self) -> &FileMetadata;
    pub fn metadata_after(&self) -> &FileMetadata;
    pub fn size(&self) -> u64;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedInput { }
impl StagedInput {
    pub fn staged_path(&self) -> &Path;
    pub fn file_name(&self) -> &str;
    pub fn digest(&self) -> &FileDigest;
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct WorkspaceEntryKey { }

pub struct FileInfo { }
impl FileInfo {
    pub fn path(&self) -> &WorkspacePath;
    pub fn entry_type(&self) -> EntryType;
    pub fn size(&self) -> u64;
    pub fn modified(&self) -> SystemTime;
    pub fn identity(&self) -> &FileIdentity;
    pub fn matches(&self, other: &FileInfo) -> bool;
    pub fn matches_metadata(&self, metadata: &FileMetadata) -> bool;
}

pub struct DirectoryEntry { }
impl DirectoryEntry {
    pub fn path(&self) -> &WorkspacePath;
    pub fn entry_type(&self) -> EntryType;
}

#[non_exhaustive]
pub enum EntryType { File, Directory }
pub struct DeletionTarget { }
impl DeletionTarget {
    pub fn confirmed_by_user(self) -> DeletionApproval;
}
pub struct DeletionApproval { }

#[derive(Clone, Copy)]
pub struct ArchiveLimits { }
impl ArchiveLimits {
    pub fn new(max_archive_bytes: u64, max_unpacked_bytes: u64, max_entries: usize) -> Self;
}
impl Default for ArchiveLimits { }

pub struct StagedProject { }
impl StagedProject {
    pub fn workspace(&self) -> &Workspace;
    pub async fn publish(self, cancel: &CancellationToken) -> Result<(), WorkspaceError>;
    pub async fn discard(self) -> Result<(), WorkspaceError>;
}

pub struct SettingsStore { }
impl SettingsStore {
    pub async fn open(data_directory: &Path) -> Result<Self, WorkspaceError>;
    pub fn get(&self, key: &str) -> Option<serde_json::Value>;
    pub fn revision(&self) -> SettingsRevision;
    pub async fn reload(&self) -> Result<(), WorkspaceError>;
    pub async fn set(&self, path: &[&str], value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub async fn set_if(&self, expected: &SettingsRevision, path: &[&str], value: serde_json::Value) -> Result<(), WorkspaceError>;
    pub async fn set_many_if(&self, expected: &SettingsRevision, changes: Vec<(Vec<String>, serde_json::Value)>) -> Result<(), WorkspaceError>;
    pub fn snapshot(&self) -> serde_json::Map<String, serde_json::Value>;
    pub async fn watch(&self) -> Result<SettingsWatcher, WorkspaceError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsRevision(Option<FileRevision>);
impl SettingsRevision {
    pub fn file(&self) -> Option<&FileRevision>;
}

pub struct SettingsWatcher { }
impl SettingsWatcher {
    pub async fn next(&mut self) -> Option<SettingsChange>;
}

#[non_exhaustive]
pub enum SettingsChange {
    Reloaded(SettingsRevision),
    ReloadFailed(WorkspaceError),
}

pub struct ProjectRegistry { }
impl ProjectRegistry {
    pub fn new(settings: SettingsStore) -> Self;
    pub fn current(&self) -> Result<Option<ProjectEntry>, WorkspaceError>;
    pub fn recent(&self) -> Result<Vec<ProjectEntry>, WorkspaceError>;
    pub async fn register(&self, root: &WorkspaceRoot, name: Option<&str>, previous_directory: Option<&Path>) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn clear_current(&self, root: &Path) -> Result<(), WorkspaceError>;
    pub async fn forget(&self, root: &Path) -> Result<(), WorkspaceError>;
    pub async fn rename(&self, directory: &Path, name: &str) -> Result<ProjectEntry, WorkspaceError>;
    pub fn scenes(&self) -> Result<Vec<ProjectEntry>, WorkspaceError>;
    pub async fn register_scene(&self, root: &WorkspaceRoot) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn rename_scene(&self, directory: &Path, name: &str) -> Result<ProjectEntry, WorkspaceError>;
    pub async fn forget_scene(&self, directory: &Path) -> Result<(), WorkspaceError>;
}

pub struct ProjectEntry { }
impl ProjectEntry {
    pub fn directory(&self) -> &Path;
    pub fn name(&self) -> &str;
    pub fn last_opened_at(&self) -> u64;
}
```

`WorkspaceRoot::path` provides the path for registration and display. `same_directory` compares the filesystem identities of two opened roots so `app` can reuse an existing project session. `try_lock_editing` returns an exclusive lease released with the handle. `Workspace::read` returns the actual relative path of the same opened file, the directory entry key, the bytes and the corresponding revision number. `read_range` reads from `start` up to but not including `end`; a short file ends at EOF, an empty range or a start at EOF returns empty bytes, and a start greater than the end returns `InvalidRange`. `stat` returns `None` only when the path does not exist. Unsupported entry types, insufficient permissions or read failures return the corresponding typed error.

`WorkspaceWatcher::next` waits for the next notification and returns `None` when the backend ends. Dropping the watch handle ends the subscription. Consumers re-read the files involved in the notification, and `RescanRequired` triggers re-enumeration and reconciliation of persistent sessions.

`DeletionTarget::confirmed_by_user` may be called only after the corresponding UI confirmation. `remove` consumes the evidence and rejects a mismatched root, target or scope. `ProjectRegistry` reads and updates project registrations from the shared `SettingsStore`; `register` prefers a non-empty given name, otherwise keeps the existing name or the directory name, and makes the registration entry the current project. The caller validates the manifest and repository first, so a legacy directory is never registered. `clear_current` clears only the current entry matching the given project root, preserving the recent list, scene list and unknown fields. `forget` removes only the registration, clears `project` if it is the current project, and writes nothing back to settings when nothing matched. `reload` re-reads the disk after an external modification and replaces the cache, for retries after `set` returns a conflict.

`WriteOptions` is `#[non_exhaustive]` and implements `Default`: `owner_only` is described in [Atomic writes](#atomic-writes), `with_cancel` checks cancellation before queueing, writing and publishing, and `with_expected_entry` is equivalent to the directory entry key comparison of `write_checked`. `write` and `write_checked` are equivalent to the corresponding default options. `read_limited` behaves like `read` but returns `FileTooLarge` when metadata or read bytes exceed `max_bytes`. The semantics of `list_page` and `DirectoryCursor` are in [Data directory, asset library and private temporary root](#data-directory-asset-library-and-private-temporary-root); `DirectoryPageRequest::new` clamps `limit` to 1 through 50. `open_or_create` and `create_private_directory` return `AlreadyExists` for an existing non-directory and `Symlink` for a link. The `WorkspaceRoot` returned by `open_directory_root` shares the coordinator with the parent root, and `path()` is the parent root display path plus the subpath.

`digest_file` opens the file through the checked relative read path, holds a read permit for the whole read, streams its bytes through BLAKE3, and records `FileMetadata` before and after the read. `blake3` is lowercase hexadecimal over the exact bytes read. `FileIdentity::as_str` is the lowercase hexadecimal device and inode of the opened file separated by `:`, the same shape as `DirectoryManifestEntry::identity`, so the source hash cache can persist it. `digest_file_checked` streams the same read once through both BLAKE3 and SHA-256 and returns the content revision in `FileDigest::revision`; when `expected` is given, a revision that differs from the streaming digest returns `Conflict`, so a caller can verify and record a large media move without buffering the file. `stage_checked_input` performs the same checked read while writing an exclusive staged copy into the caller's `PrivateTemporaryDirectory`; the staged name is one generated segment that keeps the source extension, the file and its directory are synced before returning, and any failure removes the partial copy. `StagedInput::digest` is the digest of the source bytes that were copied. A source that is replaced, truncated, extended or has its modification time changed during the read returns `FileChanged`; no digest or staged path is returned in that case. The caller passes the staged path to media decoding and drops the `PrivateTemporaryDirectory` when the task ends.

`remove_stale_temporaries` returns the number of deleted entries; the rules are in [Workspaces and paths](#workspaces-and-paths); `prepare_deletion_expecting` returns `Conflict` when the identity does not match. The rules of `stage_executable_archive`, `inspect_executable_archive`, `export_project_archive` and `project_directory_name` are in the sections of the same names; `ExportOptions` limits can only be tightened, `ArchiveProgress` is called back for each entry and after at least every 1 MiB read, and callbacks must not block. `DirectoryIdentity::parse` validates only the text shape; whether the identity corresponds to an existing directory is compared in `prepare_deletion_expecting` and `inspect_executable_archive`.

`SettingsStore::open` opens the data directory through `WorkspaceRoot::open_or_create`. `SettingsRevision` is the disk revision corresponding to the cached snapshot and is empty when the file does not exist; `SettingsWatcher::next` returns `None` when the backend ends, and dropping it stops watching. The rules of `ProjectRegistry::rename`, `register_scene`, `rename_scene` and `forget_scene` are in [Settings file and project list](#settings-file-and-project-list).

`PrivateTemporaryRoot::open` creates or opens `tmp/` under the data directory. The directory returned by `create_directory` is cleaned up in the background when the `PrivateTemporaryDirectory` is dropped, and `remove` cleans up explicitly and reports failures.

`ArchiveLimits::default` uses the ZIP caps, and `new` clamps each value given by the caller to the corresponding cap. `StagedProject::workspace` is only for `app`'s read validation. Publishing and discarding consume the staging evidence. An explicit discard reports cleanup failures, and dropping unconsumed evidence schedules background cleanup. Failures before publishing also clean up staging and still return the original error.

### Required ports

None. External file import is given by `app` as a regular file selected or authorized by the user. That input is used only for reading, and the target is published through the workspace write contract. Directory pickers, confirmation dialogs and the trash are orchestrated by `ui` / `app`.

### Events and errors

`WorkspaceError` is a `#[non_exhaustive]` enum. `CopyIncomplete` carries `target: WorkspacePath` and `source: Box<WorkspaceError>`; `Io` carries `operation: &'static str`, `path: Option<PathBuf>` and `source: std::io::Error`. The remaining variants have no payload. `WorkspaceError::code(&self) -> types::ErrorCode` returns a stable code. `impl From<WorkspaceError> for types::AppError` constructs an error with a fixed code and keeps the original error as the in-process `source`. Error displays never output paths, original IO causes or user content.

| Variant | Stable code | Meaning |
|---|---|---|
| `InvalidPath` | `workspace.invalid_path` | Absolute path, `..`, invalid characters, reserved names |
| `OutsideRoot` | `workspace.outside_root` | Resolves outside the root directory |
| `Symlink` | `workspace.symlink_rejected` | The target or an intermediate path segment is a symbolic link or a Windows reparse point |
| `UnsupportedFilesystem` | `workspace.unsupported_filesystem` | The current platform or filesystem lacks a required capability |
| `UnsupportedEntry` | `workspace.unsupported_entry` | The target is a type the current operation does not support, such as a device file |
| `NotFound` | `workspace.not_found` | Does not exist |
| `AlreadyExists` | `workspace.already_exists` | The target of exclusive creation or rename already exists |
| `Busy` | `workspace.busy` | The path is held by another operation |
| `ProjectInUse` | `workspace.project_in_use` | The project edit lease in the fixed lock directory is already held by another open handle |
| `Conflict` | `workspace.revision_conflict` | The file was modified externally and `expected` does not match |
| `FileChanged` | `workspace.file_changed` | The source file was replaced, resized or rewritten during a checked digest or staged-copy read |
| `CopyIncomplete` | `workspace.copy_incomplete` | A copy failed midway, the copied part is kept and the error carries the target path |
| `Protected` | `workspace.protected` | An attempt to modify the root itself, or the delete target, root or approved scope does not match |
| `SettingsCorrupt` | `workspace.settings_corrupt` | The settings bytes read cannot be parsed as a JSON object; the original is still there |
| `InvalidSettingsValue` | `workspace.invalid_settings_value` | The project registration or the settings path to update has an incompatible structure and the old value is kept |
| `ArchiveLimit` | `workspace.archive_limit` | The archive exceeds size or entry limits |
| `InvalidArchive` | `workspace.invalid_archive` | The ZIP is corrupt, contains unsupported entries, has unsafe paths or conflicting entries |
| `InvalidRange` | `workspace.invalid_range` | The start of the read range is greater than its end |
| `FileTooLarge` | `workspace.file_too_large` | The imported file exceeds the size cap |
| `PermissionDenied` | `workspace.permission_denied` | No permission |
| `Io` | `workspace.io` | Another IO error, carrying the operation and path |
| `Cancelled` | `workspace.cancelled` | Cancelled |
| `AmbiguousAlias` | `workspace.ambiguous_alias` | The requested name is not the on-disk spelling and the same inode has multiple hard links, so the directory entry cannot be determined; retry with the spelling returned by `list` |
| `InvalidName` | `workspace.invalid_name` | The project or scene name is empty (after trimming) |
| `StaleCursor` | `workspace.stale_cursor` | The paging cursor cannot be parsed or does not match the root, directory or search term |

`ui` localizes visible failures by stable code, and watch degradation is reported by `app` as state. Opening a project and successful saves are logged at `info` by `app`, and the workspace logs `warn` for lost watch coverage and for post-publish cleanup failures. Errors handed to the caller are logged only where they are handled. Background IO inherits the caller's task, session or run span (when a corresponding ID exists). Fields use `state`, `bytes`, `duration_ms` and `error.code`, following the [logging field allowlist](logging.md#requirements-for-other-modules).

### Data formats

- `settings.json` preserves legacy top-level keys and unknown values, with keys in their original file order and new keys appended at the end of their object. Unix file permissions are `0600`; Windows uses a current-user-only ACL. Key internals are interpreted by their respective business modules; the project registration format is described above.
- Workspace directory layout: `<root>/assets/<node ID>/...` is an asset directory; `<root>/.agent/` is the agent session directory (the session file format is defined by `agent`, and reads and writes still go through this module); other `.json` files may be canvases.
- Data directory defaults, discovery and coexistence policy are in [migration plan §3.2](../../migration/MIGRATION_PLAN.md#32-distribution-and-legacy-data-directories). Development mode uses the repository `data/`. Subdirectories created by this module under the data directory: `workspaces/` (default project root), `assets/` (global asset library) and `tmp/` (private temporary root), all `0700`.
- Staging names: `.openflow-<UUID>.tmp` (files), `.openflow-<UUID>.stage` (directories) and the legacy leftover `.write-<UUID>.tmp`; the `.owner` inside a private temporary directory `tmp/<prefix>-<UUID>/` is an empty lock file. These names are not user data.
- Project leases use an empty `<SHA-256 of the opened root identity>.lock` file in the fixed lock directory. The file content contains no user data. `WorkspaceEntryKey` is only compared within the process and has no persistence format.

### Concurrency and threading

`app` polls asynchronous IO on its Tokio runtime; the workspace hands blocking file operations to the blocking thread pool and waits for an awaitable permit before entering the pool. Path accessors and reads of the committed settings snapshot perform no IO. `Workspace` and `SettingsStore` are cloneable and share state, and along with `PrivateTemporaryRoot` are `Send + Sync`; `WorkspaceWatcher` and `SettingsWatcher` only need `Send`. `ArchiveProgressSink` is called on a blocking thread. Operations with a `CancellationToken` check cancellation while waiting, during chunked reads, during import and during unpacking, and report the actual commit result once publishing has started. A normal save should be awaited after being queued. The role, progress and terminal state of client long-running tasks are published by [app](app.md) through `types`, and workspace operations return bytes, values or typed errors.

### Stability

Read and write primitives and error codes are stable. Asset management (import, cleanup candidates), project registration, export and executable bundles may gain methods, all additive; `WriteOptions`, `DirectoryPageRequest`, `ExportOptions`, `SettingsChange` and `WorkspaceError` are `#[non_exhaustive]`, so added fields or variants are not breaking.

Public items added by the contract are all additive and do not break existing callers. Consumers that need to adopt them: [connectors](connectors.md#native-settings-and-permissions) (`SettingsStore::revision`, `set_if`, `stage_executable_archive`, `inspect_executable_archive`, `prepare_deletion_expecting`, `PrivateTemporaryRoot`, and the result of `WebClient::download` handed to `stage_project_archive`) and [app](app.md) (settings queue, creation of the data directory and asset library roots, project export, rename and scene registration, the clone flow, the startup sweep, and the `AmbiguousAlias` retry).

## Requirements for other modules

- No crate may call `std::fs` or `tokio::fs` write functions directly to write user data (CI checks with `cargo deny`/`clippy::disallowed_methods`).
- The save flow is described in [app](app.md#saving-and-conflicts). Disk content revision numbers are provided by this module, and canvas edit revision numbers are generated by the canvas session.
- `app` is responsible for rejecting the installation directory or its subdirectories as a project, holding the edit lease of the active project, and releasing it after saves and watch shutdown.
- At startup `app` uses `open_or_create` to obtain the data directory, creates `workspaces/` and `assets/`, opens `PrivateTemporaryRoot` and calls `sweep_abandoned` once; after opening a project and acquiring the lease, it calls `remove_stale_temporaries` in the background (retention 24 hours).
- `app`'s clone flow is: obtain bytes through `connectors`' `WebClient::download`, generate the directory name with `project_directory_name`, `stage_project_archive`, validate through `canvas`, `publish`; the 300-second limit for the whole flow is implemented by `app` cancelling the same `CancellationToken`.
- Before a project export, `app` obtains the target directory and file name through the save dialog, opens the target directory as a `WorkspaceRoot` and then calls `export_project_archive`; rejection when the target is inside the project is performed by this module, and the user prompt is shown by `ui`.
- When `app` encounters `AmbiguousAlias`, it retries with the on-disk spelling returned by `list`; `connectors` creates the browser profile directory under `PrivateTemporaryDirectory::path()` and calls `remove` after the browser exits.
- Do not log settings, complete paths or file content.

## Acceptance and tests

The integration acceptance items follow. Run `cargo test -p workspace`, using desensitized samples under `tests/fixtures/` and temporary directories. `master` did not track user settings or project data, so settings fixtures are synthesized in the `conf` format of `master`, project archives are synthesized for the semantic project layout, and sanitized legacy project archives verify refusal with zero writes. All are stripped of real paths, credentials and user content. Platform items are accepted per [Platform primitives](#platform-primitives) on macOS (APFS case-insensitive and case-sensitive volumes), the Linux local filesystem and Windows NTFS. Implementation and execution are in the [task specification](../../migration/tasks/workspace.md).

| Scenario | Acceptance |
|---|---|
| Path safety | Reject lexical escapes, invalid and reserved path segments, link leaves, intermediate links and Windows junctions or other reparse points. Enumeration skips unrepresentable legacy names and special entries. Use a synchronization barrier to replace the parent directory and root path entry between resolution and IO, and assert that the replaced entry is not entered and no target outside the root is modified. |
| Overwrite and exclusive publishing | Inject failures at the temporary write, sync and publish stages. When aborted before publishing, existing content is intact and the new target is invisible. When two writers race for the same new file, only one succeeds and the loser returns `AlreadyExists`. A successful file only ever shows complete content. |
| Revisions and concurrency | Path aliases of the same directory entry, multiple handles sharing a key and queue, and the key is unchanged after an atomic overwrite; different names of a hard link are not merged. Keep FIFO and the reader cap, contention on overlapping paths returns `Busy`, and cancellation releases the waiting permit. External modifications of the same size and modification time, a moved target and stale revision numbers all return `Conflict`. |
| Process leases | Two child processes compete from different application data directories through equivalent paths of the same project root, and only one holds the lease. The lease can be reacquired after close, normal exit and forced termination. The lock file stays in place throughout. An unavailable fixed directory reports an error. |
| Watching | External modification, rename, overflow, root replacement and close. Judge the corresponding revision by the re-read result, and saves still perform revision checks after the watch disconnects. |
| Copy, move, delete | Reject copying a directory into itself. A failed copy keeps the published part, and a failed move reclaims only staging items that can be confirmed as belonging to this operation. Case-only rename overwriting, and rejection of no approval, wrong root and root deletion. Concurrent deletion of the last canvas is accepted in [app](app.md#acceptance-and-testing). |
| ZIP and import | Reject path traversal, links, over-limit files or entries; valid bundles unpack byte for byte. The target is invisible during staging, the whole tree is published exclusively, and cancellation, validation failure and name conflicts preserve external content. Importing an asset with an existing name returns `AlreadyExists`. |
| Settings and project list | Read, modify, write and reopen the legacy settings format, preserving unknown fields of `settings.stores["openflow.projectList"]`, `sceneList`, other settings and root keys; legacy project directories stay unregistered. Cover corrupt JSON, non-objects, permission failures, other IO failures, first creation when missing, concurrent updates and external modifications, verifying the original file and cache behavior. |
| Staging names and permissions | `list`, `list_page`, `watch` and export do not return `.openflow-*` and `.write-*` names; `remove_stale_temporaries` deletes only such entries older than the retention duration, without following links. On Unix, files published by `write`, copy, import and ZIP unpacking are all `0600`, and remain `0600` after overwriting existing files. |
| Aliases | The on-disk spelling of a hard link succeeds, and an alias spelling returns `AmbiguousAlias`; when two tasks start structural operations on `Assets/New.txt` and `assets/new.txt` (which do not exist), the second returns `Busy`. |
| Settings revisions and external modification | `revision` changes with writes; `set_if` returns `Conflict` when the expected revision differs and writes nothing; after `settings.json` is modified externally, `SettingsWatcher` emits `Reloaded`, corrupt content emits `ReloadFailed` and keeps the cache; key order is preserved when `workspace` builds alone. |
| Data directory, asset library and temporary root | `open_or_create` creates `0700` directories level by level and rejects links; reads of the global asset library (100 MiB cap), writes, moves, deletes and paged search (page cap, depth, cursor invalidation); when two processes run concurrently, `sweep_abandoned` does not delete directories whose lock the other holds and can clear directories whose owner was force-killed (including internal symbolic links and sockets). |
| Project export | Exceeding entry or byte caps, names containing `\` or `:`, symbolic links and special files, files replaced after opening, and a target inside the project are all rejected; cancellation and failures leave no target; the ZIP exported from a valid project restores byte for byte. |
| Executable bundles | Directories `0700`, files `0600`, allowlisted files `0700`; executable entries outside the archive, directories, links and case-duplicates are rejected; replacing the directory tree or directory identity after publishing is reported as a change by `inspect_executable_archive` and `prepare_deletion_expecting`. |
| Project and scene registration | Rename, empty names, unregistered directories, current project sync; adding, renaming and removing scene registrations; each operation preserves unknown fields and the other list. |
| Clone naming | The results of `project_directory_name` for invalid characters, trailing dots and spaces, excessive length, reserved device names and empty names, and that it always passes `WorkspacePath::parse`. |
| Platforms and performance | Verify permissions, case and Unicode aliases, no link following and exclusive publishing on APFS case-insensitive and case-sensitive volumes, the Linux local filesystem and NTFS. Measure the elapsed time and peak memory of enumerating 100,000 directory entries and reading a few ranges of a 1 GB file, and record power-loss durability support boundaries. Measured on macOS 15.8.3 / Intel Core i5-8259U / release: whole-directory `list` 369 ms, exact-name read 55 ms, alias read 531 ms, 4 KiB range read of a 1 GiB file 0.28 ms, cleanup of 1000 stale staging items 101 ms; `list_page` over 100,000 entries with 50 per page takes 3.36 s for the first 20 pages, extrapolating to about 336 s for the full 2000 pages (the current implementation re-enumerates and sorts the whole directory per page, an O(n²) to be optimized); 7.7 s for 100,000 entries with a search term. |

## Open questions

- **Windows owner and ACL verification (owner question)**: the owner SID of the lease lock file, ACL narrowing for `owner_only` and the "current user only" check for executable bundles need safe wrappers that do not use `unsafe`. Options: (a) adopt a reviewed safe ACL crate and check star count, activity and license per [migration plan §3](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection); (b) place the lock file and private root under `%LOCALAPPDATA%` in a directory that the system gives current-user-only permissions and omit explicit SID verification, documenting the weaker guarantee. Evaluating (a) first is recommended; until decided, the relevant calls on Windows return `UnsupportedFilesystem`.
- **Windows exclusive publishing primitive**: there is no verified handle-relative, non-overwriting rename. Options: (a) on NTFS publish with `std::fs::hard_link` and then delete the staging name (path-based, requiring parent directory identity re-verification; FAT and exFAT return `UnsupportedFilesystem`); (b) adopt a reviewed safe wrapper. (a) is recommended, with the parent directory identity re-verification limiting the race, validated by a Windows prototype.
