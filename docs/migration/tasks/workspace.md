# workspace task sheet

## 1. Overview

`workspace` provides project directory capabilities, atomic reads and writes, editing leases and change hints. The first path opens a legacy project, edits, undoes, saves and reopens through `app`, followed by the other file operations, settings, project registration and ZIP publishing. The public contract and acceptance of this task sheet follow the [workspace module spec](../../architecture/modules/workspace.md).

## 2. Implementation rules

1. Implement in a separate worktree based on `rust`. Each implementer modifies only the files of its own task. Shared manifests, the lockfile, the crate root and re-exports are owned exclusively by T1.
2. Source code and signature examples must have no comments. Production code must not contain `unwrap`, `expect`, `panic!`, `todo!`, `unreachable!` or `unsafe`. Report to T0 when a platform primitive is insufficient.
3. Use the dependencies and features fixed by T1. When a dependency addition, a lockfile change or a contract change is needed, hand it to the module owner.
4. Before implementing, read the legacy symbols listed for each task with `git show master:<path>`. Migrate only desktop behavior and data formats. All disk tests use temporary directories, and every compatibility fixture is first stripped of real paths, credentials and user content.
5. IO is dispatched by `app`'s Tokio runtime to the blocking thread pool. Acquire permits before submitting background IO, release and re-resolve when waiting conditions change, and perform operations on safely opened handles.
6. Logging goes through the interface exported by `logging`, and blocking closures inherit the caller's span. Apart from the events listed per task, errors are logged once by the handler. Convert stable error codes through `types::AppError`; interface text is in [UI localization](../../architecture/modules/ui.md#localization).
7. For each task run `cargo build -p workspace --locked` and that task's tests. T1 runs one build without `--locked` the first time it resolves the manifest.

## 3. Dependency graph and parallel batches

| Batch | Tasks that can run in parallel | Handoff |
|---|---|---|
| 0 | T0 platform prototype | First provide the macOS directory capability and publishing evidence. |
| 1 | T1 scaffolding | T0 passed; `types` provides `AppError`, `ErrorCode` and `CancellationToken`. |
| 2 | T2 root, paths and primitives; T3 permission queue and errors | T1. T1 provides the shared signatures in the interface table. |
| 3 | T4 snapshots and publishing; T5 editing lease and watch | T2, T3. T5 depends only on the same directory primitives; the watch does not call T4. |
| 4 | T6 file operations; T7 settings and registration; T8 ZIP publishing | T4. T6 and T8 share the recursion and publishing primitives of T2 and T4. |
| 5 | T9 merge acceptance | T1–T8; run macOS verification and compatibility tests. |

`canvas` can implement the pure byte contract in parallel, and `app` can verify the save and reminder flows with a fake workspace first. Real open-and-save integration waits for T5; ZIP canvas detection is proven by `app` through `canvas` tests. After each batch, the module owner merges and runs the checks.

## 4. Final file tree

| Path | Responsibility |
|---|---|
| `Cargo.lock`, `crates/workspace/Cargo.toml` | Pin direct and transitive dependencies. |
| `crates/workspace/src/workspace.rs`, `crates/workspace/src/contracts.rs` | Crate root and public re-exports. |
| `crates/workspace/src/path.rs`, `crates/workspace/src/platform.rs` | Relative paths and directory authorization; handle-relative file primitives. |
| `crates/workspace/src/access.rs`, `crates/workspace/src/error.rs` | FIFO, intersecting path permits and error conversion. |
| `crates/workspace/src/files.rs` | `Workspace`, snapshots, metadata and file publishing. |
| `crates/workspace/src/lease.rs`, `crates/workspace/src/watch.rs` | Editing lease and active root watching. |
| `crates/workspace/src/operations.rs` | Directory creation, copy, move, import and approved deletion. |
| `crates/workspace/src/settings.rs` | Settings and project registration. |
| `crates/workspace/src/archive.rs` | Bounded ZIP unpacking, staging and exclusive publishing. |
| `crates/workspace/tests/{paths,files,lease,watch,operations,settings,archive}.rs` | Public interface and cross-process integration tests. |
| `crates/workspace/tests/fixtures/{legacy-settings.json,legacy-project.zip}` | A sanitized settings file and project ZIP synthesized per `master`'s `conf` format and the legacy project layout. |

## 5. Data flow

`WorkspacePath` goes through lexical validation, and the open handle of `WorkspaceRoot` authorizes platform-relative IO. `files.rs` reads the bytes, revision number and directory entry key of the same file under the permit from `access.rs`, or commits bytes through a synchronized staging file and atomic publishing. Settings and structural operations reuse this boundary. The lease coordinates only Openflow processes, and the watch only produces hints.

## 6. Tasks

### T0 Platform prototype

- **Purpose** Verify that the primitives satisfy the path, safe publishing and persistable permission contracts, so an opened directory capability is not simulated with absolute multi-segment paths.
- **Prerequisites** None. Read the module spec and [migration plan §3](../MIGRATION_PLAN.md#3-module-migration-and-dependency-selection).
- **Files** Create `workspace-probe/Cargo.toml` and `workspace-probe/tests/platform.rs` in a separate temporary directory. Put the prototype and build artifacts in a temporary directory.
- **Interfaces** Test only single-segment no-follow opening, exclusive creation in the same parent directory, overwrite, exclusive rename of files and directories, object identity and user-only permissions. The probe exposes no interface to business crates.
- **Steps**

  1. Use `cap-std` / `cap-fs-ext` 4.0.3 to check `DirExt::open_dir_nofollow`, single-segment no-follow `OpenOptions`, handle-based identity, enumeration, opening within a directory and staging. Run the current delivery on macOS APFS.
  2. Use `rustix` 1.1.6 `fs` from the lockfile to verify the handle-relative exclusive flag of `renameat_with` on macOS. Check both the overwrite-target and no-overwrite-target paths, and that the source and destination handles are bound during the change.
  3. Check directory entry name comparison on the APFS default case-insensitive volume and on a case-sensitive volume. Use parent directory enumeration and handle identity matching to obtain the real on-disk name, and distinguish hard links by name; cover case, Unicode equivalence and different hard links in the same parent directory. Return `UnsupportedFilesystem` when one inode has multiple hard links and the requested name is not the on-disk spelling. Verify that the directory entry key remains equivalent after atomic overwrite replaces the file identity.
  4. Use `std::fs::File::try_lock` to verify two-process mutual exclusion, release on process exit and aliases of the same root, and verify `0600` creation and reopening. Record directory sync support and power-loss durability boundaries.
  5. Check the maintenance, license, chosen features and target toolchain of new dependencies per [migration plan §3](../MIGRATION_PLAN.md#3-module-migration-and-dependency-selection). For `sha2`, verify raw byte digests; for `notify`, verify the target platform backend; for `zip`, verify Stored and Deflate, which legacy packages actually use, plus limits and integrity checks during extraction. Hand the accepted versions and minimal feature list to T1.

- **Cautions** An external process can modify the same file between the final revision check and the replacement, so a compare-and-swap with an external process cannot be claimed. The overwrite semantics of `Dir::rename` cannot serve as exclusive directory publishing. When any primitive does not meet the constraints, record the failing command and platform and hand it to the owner; the affected platform must not be replaced by string checks, copy-then-delete or silent degradation. No product logging and no i18n; the probe only outputs test results.
- **Tests** `nofollow_is_bound_to_open_parent` uses a barrier to replace the root directory and an intermediate component. `atomic_publish_never_exposes_partial_or_overwrites_exclusive_target` concurrently overwrites and exclusively publishes files and directories. `entry_slot_survives_replacement` and `native_lease_excludes_other_process` verify steps 3 and 4.
- **Done criteria** On the macOS APFS default case-insensitive volume, run `cargo test --test platform` from `workspace-probe/`; the four tests pass, and submit the platform, file system, test command, deployment restrictions and measured results to the module owner.

### T1 Scaffolding

- **Purpose** Pin dependencies, module interfaces and file ownership.
- **Prerequisites** T0's verified platform primitives and dependencies. `types` provides the three public items above.
- **Files** Modify the root `Cargo.lock`, `crates/workspace/Cargo.toml`, `crates/workspace/src/workspace.rs` and `crates/workspace/src/contracts.rs`; create the remaining `src/` files in the final file tree.
- **Interfaces** `workspace.rs` uses private module declarations, keeps `pub mod contracts;` and `pub use contracts::*;`. `contracts.rs` re-exports [all public types of the module spec](../../architecture/modules/workspace.md#provided) from the files that own them.
- **Steps**

  1. Keep the current `types` and `logging` path dependencies. Reuse the lockfile versions of the already pinned `tokio`, `uuid`, `serde_json`, `thiserror` and the test-only `tempfile`; enable `preserve_order` for `serde_json`, use `rt`, `sync`, `time` and `macros` for `tokio` and additionally `rt-multi-thread` for tests, and `v4` for `uuid`. The platform wrapper uses `cap-std` / `cap-fs-ext` 4.0.3 and `rustix` 1.1.6 (`fs`); `sha2` 0.11.3, `notify` 9.0.0 and `zip` 9.9.0 use `default-features = false` with `deflate-flate2-zlib-rs`.
  2. Create the modules, public types and signatures per the final tree, returning placeholder IO interfaces with the typed `UnsupportedFilesystem`. Expose only the minimal internal dependencies that compile after each task completes; before T2 and T3 are done, provide public signatures downstream where possible.
  3. Run `cargo build -p workspace` and `cargo test -p workspace --no-run` to update the lockfile and review the dependency diff. Declare third-party dependencies in the crate manifest and keep the compatible versions already resolved in the lockfile.

- **Cautions** No logging and no i18n; the scaffolding phase delivers no file operations. Dependencies not confirmed by T0 do not enter the main manifest.
- **Tests** `cargo build -p workspace --locked` verifies the module declarations and public re-exports.
- **Done criteria** The build above exits 0, and the artifacts let subsequent subtasks implement and replace the placeholders.

### T2 Root, paths and platform primitives

- **Purpose** Establish the directory capabilities, path validation and object identity shared by all IO.
- **Prerequisites** T1's `path.rs` and `platform.rs`, and the primitives T0 measured. First read `resolveWorkspace` in `master:apps/server/src/utils/workspace/index.ts` and `resolveWorkspacePath` in `master:apps/server/src/utils/workspace/files.ts`.
- **Files** Replace the placeholders in `crates/workspace/src/path.rs` and `crates/workspace/src/platform.rs` entirely. Create `crates/workspace/tests/paths.rs`.
- **Interfaces** Implement `WorkspacePath::{parse, as_str, join, parent}` and `WorkspaceRoot::{open, path, same_directory}`, with signatures per the module contract. The platform file takes the crate-private `DirectoryHandle`, `EntryIdentity` and post-open types as input and output, and provides single-segment opening, metadata, enumeration, creation, synchronization, publishing and deletion. Record device or volume identity and object number. Provide consistent type classification for folders, files and special entries for T3, T4 and T5.
- **Steps**

  1. Implement the lexical rules defined by the spec in `path.rs`: total length at most 4096 bytes and each segment at most 255 bytes. After removing the extension, detect Windows reserved device names case-insensitively, including `CONIN$`, `CONOUT$` and `COM` and `LPT` names with superscript digits `¹²³`. `join` accepts only one valid segment, `parent` returns `None` for the root and an empty root for a top-level entry.
  2. In `platform.rs`, implement segment-by-segment opening and checking from the authorized root using the scheme T0 approved. Normalize the root once, then store it with the verified handle and identity; every leaf reached through a path gets a type check. Verify the type with an open mode that cannot block on special files first, then perform regular file IO. On macOS, read the real directory entry name through parent directory enumeration and handle identity matching, without `unsafe` or platform FFI.
  3. Provide the parent directory identity and file system name determination needed for directory entry slot recognition, for T3 to coordinate intersecting paths and T4 to return `WorkspaceEntryKey`. For hard links with the same name, keep the requested name through parent directory enumeration; for case and Unicode aliases, use the real on-disk name. The source handle and parent handle stay valid until the primitive returns.

- **Cautions** Do not reopen a verified object by path string between the check and the operation. The legality of an absolute root is validated by `WorkspaceRoot::open`, and `app` validates that the application installation directory cannot be used as a project. A successful root open emits `debug` with fields `state = "success"` and `duration_ms`, inheriting the caller's span. Project opening is logged by `app` after acquiring the lease. Direct errors are logged by the caller. i18n uses `workspace.invalid_path`, `workspace.outside_root`, `workspace.symlink_rejected`, `workspace.unsupported_entry`, `workspace.unsupported_filesystem`, `workspace.permission_denied`, `workspace.not_found` and `workspace.io`.
- **Tests** Add `portable_paths_and_root_semantics`, `opens_root_by_identity` and `rejects_linked_components` in `tests/paths.rs`, including valid Chinese paths, reserved device names, root and path aliases, and macOS symbolic link rejection.
- **Done criteria** `cargo test -p workspace --test integration paths:: --locked` exits 0.

### T3 Permit queue and errors

- **Purpose** Handle reads and writes of the same directory entry, intersecting structural operations and error conversion in one place.
- **Prerequisites** T1's shared signatures. Read `acquireFileAccess` in `master:packages/file/src/access.ts` and `lockWorkspaceFiles` in `master:apps/server/src/utils/workspace/files.ts`.
- **Files** Replace the placeholders in `crates/workspace/src/access.rs` and `crates/workspace/src/error.rs` entirely.
- **Interfaces** Implement `WorkspaceError` and `impl From<WorkspaceError> for types::AppError`. Inside `access.rs`, provide shared root identity registration, asynchronous entry points for acquiring shared read and exclusive write permits, an entry point for immediately requesting permits on intersecting paths, and RAII permits. Put the directory entry equivalence rules in the same coordinator.
- **Steps**

  1. Share coordination state by opened root identity, and distinguish queue entries by directory entry rather than file object. A read operation occupies one slot, a write operation exclusively occupies all 64 slots of the same directory entry, and later requests cannot bypass a queued write. Wake the head of the queue after a permit is released. For overlapping hierarchical structural operations, check immediately and return `Busy`.
  2. When a wait is cancelled, a request that has not been granted leaves the queue, and a permit granted but not yet started is released immediately. Acquire the permit before dispatching blocking IO, so blocking threads do not consume waiter quotas.
  3. Implement the stable error codes per the module spec. `Io` keeps the operation, path and original IO cause for in-process inspection, and `Display` shows no path or cause details. The `AppError` builder sets the fixed code and the retryable flag, saves the original error as `source`, and only `Busy` explicitly allows a direct retry after the state changes.

- **Cautions** Wiring is done by T4; T3 verifies contention directly with private tests at the end of the file. No standalone logging; errors are handled by the caller. i18n uses the codes listed in the spec, `workspace.busy` for permit contention and `workspace.cancelled` for cancellation.
- **Tests** `access::tests::queued_writer_precedes_later_reader`, `access::tests::cancelled_wait_does_not_hold_permits`, `access::tests::overlap_is_busy`. Iterate over all `WorkspaceError` codes and verify them with `ErrorCode::parse`.
- **Done criteria** `cargo test -p workspace --lib --locked` exits 0, and tests that hold permits are driven by barriers or pinned futures rather than depending on sleep ordering.

### T4 File snapshots and atomic publishing

- **Purpose** Provide file reads and saves for the first path.
- **Prerequisites** T2, T3. Read the snapshot and `expectedRevision` paths in `master:apps/server/src/routes/workspaces/files/read.ts` and `master:apps/server/src/routes/workspaces/files/write.ts`, the enumeration in `master:apps/server/src/routes/workspaces/files/list.ts`, and `writeAtomic` in `master:packages/file/src/index.ts`. Preserve raw byte hashing, exclusive creation and conditional conflict semantics.
- **Files** Replace the placeholder in `crates/workspace/src/files.rs` entirely and create `crates/workspace/tests/files.rs`.
- **Interfaces** Implement `Workspace::{new, read, read_range, list, stat, write}`, plus `WriteMode`, `FileContent`, `FileRevision`, `WorkspaceEntryKey`, `FileInfo`, `DirectoryEntry` and `EntryType` from the module contract. The file staging write primitive lets constrained callers set permissions and cancellation checkpoints, for T6, T7 and T8 to call.
- **Steps**

  1. `read` acquires a shared permit, reads a regular file in chunks, checks cancellation per chunk and updates the digest with `Sha256`. Assemble the returned bytes, the 64-character lowercase hexadecimal revision string and the stable directory entry key into `FileContent`. `read_range` validates the range first, then reads at most the needed bytes from the given offset.
  2. Bind `list` and `stat` to the opened directory capability. Listing skips invalid names, links and special entries, and keeps portable paths and entry types. `stat` returns `None` only for a non-existent entry.
  3. `write` opens the existing parent directory under an exclusive permit and creates an exclusive temporary file in the same parent directory, then writes it completely and calls `sync_all`. For a conditional overwrite, re-read and compute the SHA-256 of the existing file before committing; return `Conflict` when the target or parent no longer exists or the hash does not match. Publish with the platform-verified overwrite or exclusive primitive. An exclusive publish that finds an existing target returns `AlreadyExists`.
  4. Reclaim only staging files that identity checks still attribute to this operation. Keep the original error before publishing; return the new bytes' revision number after a successful publish, and report committed even if reclaiming the staging name or the post-publish directory sync fails.

- **Cautions** Permit release and staging reclamation cover early-return paths. A regular save is awaited by `app` for the actual result after dispatch. A successful file publish emits `debug` with fields `state = "success"`, `bytes` and `duration_ms`. A cleanup or sync failure after publishing emits `warn` with fields `state = "degraded"` and `error.code = "workspace.io"`. Inherit the caller's span. i18n adds `workspace.revision_conflict`, `workspace.already_exists` and `workspace.invalid_range`.
- **Tests** Add `snapshot_uses_master_sha256`, `range_stops_at_eof`, `alias_key_survives_overwrite`, `external_edit_or_move_conflicts`, `exclusive_publish_has_one_winner` and `listing_skips_unrepresentable_entries` in `tests/files.rs`. In the private tests in `files.rs`, inject failures into staging writes, syncs and before and after commit.
- **Done criteria** `cargo test -p workspace --test integration files:: --locked` and `cargo test -p workspace --lib --locked` exit 0.

### T5 Editing lease and watch

- **Purpose** Prevent processes of the same user from editing the same project at the same time, and provide file change hints for active projects.
- **Prerequisites** T2, T3. `lockWorkspaceFiles` in `master:apps/server/src/utils/workspace/files.ts` serves only as an in-process coordination reference; the lease and watch use the new platform contract.
- **Files** Replace the placeholders in `crates/workspace/src/lease.rs` and `crates/workspace/src/watch.rs` entirely, and create `crates/workspace/tests/lease.rs` and `crates/workspace/tests/watch.rs`.
- **Interfaces** Implement `WorkspaceRoot::try_lock_editing`, the non-cloneable `ProjectEditLease`, `Workspace::watch`, `WorkspaceWatcher::next` and `WorkspaceChange`.
- **Steps**

  1. Safely create or open a regular lock directory accessible only to the current user at the fixed location provided by `app`. Build the key from the volume, device and object identity of the opened root with each field in a fixed-width endian representation, then compute a lowercase hexadecimal SHA-256. Open `<key>.lock` relative to it, ensuring a regular file, current-user-only permissions and `nlink == 1`, without truncating, deleting or replacing it.
  2. Call `try_lock` on the verified regular lock file handle, mapping only `TryLockError::WouldBlock` to `ProjectInUse`. Store the locked handle in `ProjectEditLease`, and close the handle in its destructor.
  3. Start a recursive watch on the active root with `notify`. The callback uses `try_send` on a channel with capacity 256, and background handling validates the hint source against the current root identity and path. When the queue is full or the backend requires a rescan, keep a single `RescanRequired` with a coalescing bit, and the consumer checks that bit before waiting and after waking. End the watch when the root is replaced or the backend terminates. `Drop` stops registration and background reading, and native listener cleanup runs in the background.

- **Cautions** The existence of a lock file does not prove a process still holds the lock. Temporary scan events do not trigger file writes. Watch degradation emits one `warn` at the workspace, with fields `state = "degraded"` and `error.code = "workspace.io"`, in the project session span. i18n uses `workspace.project_in_use`; watch status text is reported by `app` to `ui`.
- **Tests** Add `same_root_excludes_two_processes_with_different_data_roots` and `lease_reacquired_after_process_exit` in `tests/lease.rs`. Verify with the child process's locked signal and a normal exit and kill. Add `outside_write_and_rename_are_hints` and `replaced_root_closes_watcher` in `tests/watch.rs`. Inject overflow events in the private tests in `watch.rs` to verify `RescanRequired`.
- **Done criteria** `cargo test -p workspace --test integration --locked -- lease:: watch::` and `cargo test -p workspace --lib --locked` exit 0.

### T6 Other file operations

- **Purpose** Operate on the project tree and import assets through the same safety boundary as reads and writes.
- **Prerequisites** T4. Read `copyWorkspaceFile`, `renameWorkspaceFile` and `protectWorkspaceRoot` in `master:apps/server/src/utils/workspace/files.ts`, and `importAssetFile` in `master:apps/server/src/utils/assets/index.ts`.
- **Files** Replace the placeholder in `crates/workspace/src/operations.rs` entirely and create `crates/workspace/tests/operations.rs`.
- **Interfaces** Implement `Workspace::{create_directory, copy, rename, prepare_deletion, remove, import_external}`, `DeletionTarget::confirmed_by_user` and the one-shot `DeletionApproval`, with signatures per the module contract.
- **Steps**

  1. Hold permits for the intersecting paths of the source, destination and related subtrees before writing. Reject root changes and copying into the destination's own subtree. Create directories by handle and exclusively publish file by file; on a partial failure return `CopyIncomplete` with the destination path, keeping what was already published.
  2. Rename on the same file system with exclusive primitives. A case-only rename is allowed only when the native file system treats the old and new names as the same original directory entry. For a regular file across volumes, copy fully and exclusively publish before removing the source. If removing the source fails, roll back only the destination published by this operation after confirming identity. Renaming a directory across volumes returns `UnsupportedFilesystem`.
  3. Deletion preparation captures the root, target path, target identity and recursive scope. After consuming the confirmed approval, re-acquire the intersecting path permits and the target handle, and re-check these fields. A non-recursive directory deletion allows only an empty directory. A recursive deletion first checks that the whole target subtree contains only supported entries, then removes item by item with directory-relative operations and identity re-checks, refusing to follow links or dispose of entries outside scope.
  4. For an external asset, `app` passes the authorized absolute path of a regular file and the destination `WorkspacePath`. Limit to 100 MiB, check the size both in metadata and in the actual stream, check cancellation per chunk, and finally publish exclusively. `app` generates the default `assets/imported/<UUID><extension>`.

- **Cautions** Protecting the last openable canvas is orchestrated by `app`. A successful operation emits `debug` with fields `state = "success"` and `duration_ms`. Import adds `bytes` when a byte count exists. The caller handles and logs errors. i18n uses the error codes such as `workspace.protected`, `workspace.copy_incomplete`, `workspace.cancelled` and `workspace.file_too_large` as appropriate.
- **Tests** Add `copy_rejects_descendant_and_retains_published_files`, `rename_does_not_overwrite_target`, `deletion_approval_rejects_other_root_and_replaced_entry`, `import_is_exclusive_and_cancel_leaves_destination` and `import_rejects_oversize_source` in `tests/operations.rs`.
- **Done criteria** `cargo test -p workspace --test integration operations:: --locked` exits 0.

### T7 Settings and project registration

- **Purpose** Read, update and reopen legacy settings and project registration in place, preserving data that is not part of the update.
- **Prerequisites** T4. Read `config` in `master:apps/server/src/utils/conf/index.ts`, `saveQueue` in `master:apps/server/src/routes/settings/save.ts`, and `project`, `projectList` and `sceneList` in `master:apps/web/src/stores/workspace.ts`.
- **Files** Replace the placeholder in `crates/workspace/src/settings.rs` entirely. Create `crates/workspace/tests/settings.rs` and `crates/workspace/tests/fixtures/legacy-settings.json`.
- **Interfaces** Implement `SettingsStore::{open, get, reload, set, snapshot}`, `ProjectRegistry::{new, current, recent, register, forget}` and the `ProjectEntry` accessors from the module contract.
- **Steps**

  1. Open the data directory selected by the application through `WorkspaceRoot::open`, and read the JSON object and revision number from the regular file `settings.json`. Use empty settings only when the file does not exist and mark the first write as an exclusive create. A non-object or a JSON parse failure returns `SettingsCorrupt`; permission and other IO failures are converted as-is. `reload` re-reads the file and replaces the cache; `set` returns `Conflict` when the cached revision number differs from disk, and the caller must `reload` and retry.
  2. The same opened data directory shares one cache and one serial update lock. Updated keys are treated as the given path segments; missing intermediate keys create objects, and an empty target path or a non-object intermediate value returns `InvalidSettingsValue`. Merge on a copy of the committed snapshot and update the cache only after a successful write. Each update publishes against the committed file revision number.
  3. Keep project registration in `settings.stores["openflow.projectList"]`. Preserve unknown root keys, sibling keys, entry fields and `sceneList`. Migrate project entries only from the explicitly given legacy locations. Deduplicate by exact path, legacy directory and root identity; `register` sets the registered entry as the current project. `forget` updates settings only and clears a matching current project, writing nothing when nothing matched.
  4. Synthesize two projects and one scene registration per the `conf` structure in `master:apps/server/src/utils/conf/index.ts`, replacing paths with fictional directories such as `/Users/example/...`, add unknown keys and save the result as `tests/fixtures/legacy-settings.json`. After saving, reopen it and check the fields that were not updated.

- **Cautions** The cache lock only protects snapshot assembly and replacement; an independent awaitable serial lock is held during writes. New settings files and replacements follow `0600` or the equivalent Windows ACL. A successful update emits `debug` with fields `state = "success"` and `duration_ms`, inheriting the caller's span. i18n uses `workspace.settings_corrupt`, `workspace.invalid_settings_value`, `workspace.revision_conflict` and the IO error codes.
- **Tests** Add `legacy_settings_round_trip_preserves_unknown_fields`, `corrupt_settings_remain_untouched`, `missing_settings_use_exclusive_create`, `concurrent_setting_updates_and_external_conflict` and `permissions_and_io_are_distinct_from_corruption` in `tests/settings.rs`.
- **Done criteria** `cargo test -p workspace --test integration settings:: --locked` exits 0.

### T8 ZIP staging and exclusive publishing

- **Purpose** Let `app` first verify that a legacy package contains an openable canvas, then publish the complete project.
- **Prerequisites** T4. Read the download, limits, candidate filtering and cleanup in `master:apps/server/src/routes/workspaces/clone.ts`. Preserve the limits and the raw bytes of valid files; `app` handles HTTPS and canvas parsing.
- **Files** Replace the placeholder in `crates/workspace/src/archive.rs` entirely. Create `crates/workspace/tests/archive.rs` and `crates/workspace/tests/fixtures/legacy-project.zip`.
- **Interfaces** Implement `Workspace::stage_project_archive`, `ArchiveLimits::{new, default}` and `StagedProject::{workspace, publish, discard}`, with signatures per the module contract.
- **Steps**

  1. Validate the compressed byte count, open the ZIP central directory and validate the entry count. Validate each entry's original name with the portable path rules, stripping a single trailing separator from directory entries. Allow only regular files and directories, rejecting links, unknown types, duplicate names and conflicts. A directory placeholder with the same name is allowed only for the first later declaration of that directory. Validate the declared size and the actual size during chunked extraction, check the total and the CRC, and check cancellation per entry and per chunk.
  2. Create exclusively, in the destination parent directory, a later-to-be-published directory owned by this operation, and write files and sync in chunks through the workspace handle. On a parse failure, cancellation or limit overrun, check identity and clean up, keeping this operation's target invisible. On success, return a `StagedProject` holding the staging directory, the parent directory and the target information, for `app` to read candidates.
  3. `publish` re-verifies the staging directory identity under the intersecting path permits and checks cancellation before entering the atomic exclusive rename. Return the commit result after publishing. When a target already exists, return `AlreadyExists`. `discard` cleans up explicitly. Destructors only schedule background cleanup of staging directories owned by this operation. Directories left behind by abnormal process termination are not reclaimed by name from the staging or destructor paths, only by `remove_stale_temporaries` while holding the editing lease and after the retention period.
  4. Synthesize `tests/fixtures/legacy-project.zip` per the legacy project layout, containing a canvas and regular assets. Separately build test packages that exceed the actual output limit, have malicious paths, links and alias conflicts, using small data and lowered `ArchiveLimits`.

- **Cautions** Stage on the destination volume, and publish using only the exclusive directory rename. `workspace` interprets no canvas structure. A successful publish emits `debug` with fields `state = "success"`, `count` and `duration_ms`. A reclaim failure emits `warn` with fields `state = "degraded"` and `error.code = "workspace.io"`. Correlate with the caller's span. i18n uses `workspace.invalid_archive`, `workspace.archive_limit`, `workspace.already_exists` and `workspace.cancelled`.
- **Tests** Add `legacy_archive_is_published_as_a_complete_tree`, `archive_rejects_traversal_links_and_alias_collisions`, `archive_counts_actual_bytes` and `discard_cancel_and_conflict_keep_target_intact` in `tests/archive.rs`. The tests accept by reading the `StagedProject` content directly; canvas rules are proven in `app` integration tests.
- **Done criteria** `cargo test -p workspace --test integration archive:: --locked` exits 0.

### T9 Merge acceptance

- **Purpose** Prove the real contracts, legacy data compatibility and cross-platform failure semantics.
- **Prerequisites** T1–T8 all merged.
- **Files** No new files. Platform test results go into the module delivery record.
- **Interfaces** Verify that `workspace::contracts` and the root re-exports match the module spec and that `app` can complete the first path through the public interface.
- **Steps**

  1. Run the final acceptance commands on the macOS APFS default case-insensitive volume and run the T0 platform gate and the platform-branch tests.
  2. With a sanitized legacy project, run `app`'s open, edit, undo, save and reopen, and check the original unknown fields and asset references. Reproduce external modification, parent directory replacement, process exit and publish failures with synchronization barriers.
  3. On macOS, record the duration and peak memory of enumerating 100,000 directory entries and of a few range reads from a 1 GB file, and record the guaranteed boundaries of directory sync and power loss.

- **Cautions** No new logging or text.
- **Tests** Run the final acceptance commands below and check the behaviors in the module spec acceptance table.
- **Done criteria** The checks pass; submit the macOS data and acceptance record.

## 7. Final acceptance

```sh
cargo fmt --check
cargo build -p workspace --locked
cargo clippy -p workspace --all-targets --locked -- --deny warnings
cargo test -p workspace --locked
cargo metadata --locked --no-deps --format-version 1
```

| Delivery condition | Evidence |
|---|---|
| Contract matches implementation | T1 re-export review and all public integration tests. |
| Build, formatting, lint and tests pass | The listed commands exit 0. |
| Legacy data can be handled in place | T4 raw byte hashing, T7 legacy settings round trip, T8 legacy ZIP bytes and T9 first integration path pass. |
| Internal dependencies are valid | In metadata, `workspace`'s internal edges are exactly `types` and `logging`. |
| Failures and cancellation are covered | T3–T8 IO failure, contention, cancellation and degradation tests pass. Long task progress is accepted by `app` integration. |
| Migration scope follows the rules | Check that no HTTP routes, multi-tenancy or cross-business-crate dependencies exist. |
