# macOS-only code and Apple target dependencies are not checked by the shared build host

Module: app

## Background

The native build has macOS-only code and dependencies that the other targets never compile. `crates/media/src/playback.rs` selects its `macos` playback backend at compile time, `crates/app/src/adapters/execution_host.rs` contains the macOS execution and sandbox path, `crates/app/src/project_library.rs::move_project_to_trash` uses `trash::macos::DeleteMethod::NsFileManager`, and `crates/ui/src/platform.rs` uses AppKit for the application icon. `crates/media/Cargo.toml` and `crates/ui/Cargo.toml` declare Apple-only target dependencies such as `objc2-av-foundation`, `objc2-core-video`, `objc2-app-kit` and `objc2-foundation`. The old Electrobun desktop build (`master:apps/desktop/src/index.ts`) was TypeScript, so there was no Rust Apple target to check.

The shared build host is Linux/WSL without an Apple SDK or Apple linker, and the shared lane does not run an Apple target check, so those target dependencies and the `cfg(target_os = "macos")` branches are not compiled there. The build commands in [crates/AGENTS.md](../crates/AGENTS.md) run the host target only, `.github/workflows/rust-tests.yaml` defines a scheduled `cargo test --workspace` job on `ubuntu-24.04` and `macos-15` that has no recorded result because a scheduled workflow runs only once the default branch contains the file, and the agent work order's `cargo test --target x86_64-apple-darwin` step is a Mac-only runtime test, not a workspace compile check.

## Current gap

- There is no record that `cargo check --workspace --target aarch64-apple-darwin --locked` passes.
- There is no record that `cargo clippy --workspace --all-targets --all-features --target aarch64-apple-darwin --locked -- --deny warnings` passes.
- The macOS-only `cfg` branches and Apple target dependencies are therefore compiled only when someone builds on a Mac, not in the shared lane.

## Impact

An AppKit, AVFoundation or other Apple-only API change, a missing `cfg`, or an Apple target dependency update can merge while Linux tests are green and fail only on the primary macOS release. No user data is at risk, but the macOS build and the features that depend on these modules can be broken without a red check.

## Suggested next steps

1. On Apple silicon with the Xcode command-line tools installed, run `cargo check --workspace --target aarch64-apple-darwin --locked` and `cargo clippy --workspace --all-targets --all-features --target aarch64-apple-darwin --locked -- --deny warnings`. Fix failures in the owning crate (`app`, `media`, `ui`, `workspace` or `agent`).
2. If both commands pass, add a `macos-latest` workflow job that runs the same two commands, so the check is repeatable. Do not substitute a Linux `--target` job without the Apple SDK.
3. Closing condition: `cargo check --workspace --target aarch64-apple-darwin` and `cargo clippy` for that target pass on a Mac, and the target, Xcode command-line tools version and result are recorded.

## Related

- [app module specification](../docs/architecture/modules/app.md)
- [app work order](../docs/migration/tasks/app.md)
- [migration plan › data compatibility and performance acceptance](../docs/migration/MIGRATION_PLAN.md#4-data-compatibility-and-performance-acceptance)
- [crates build and verification rules](../crates/AGENTS.md)
- [agent cross-platform verification issue](agent-cross-platform-verification.md)
- `crates/media/Cargo.toml`, `crates/ui/Cargo.toml`, `crates/app/src/adapters/execution_host.rs`, `crates/ui/src/platform.rs`
