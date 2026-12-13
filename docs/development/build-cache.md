# Build Cache

`scripts/build.sh` runs `cargo build --workspace --locked`. When `sccache` is on `PATH` and no compiler wrapper is configured, the script enables sccache for that build and keeps Cargo's incremental compilation on.

## Cache Location and Size

The cache directory is `$XDG_CACHE_HOME/openflow/sccache`, which defaults to `~/.cache/openflow/sccache`. `SCCACHE_CACHE_SIZE` defaults to `30G`; set it before invoking the script to change the cap. Every Openflow worktree of the current user shares this cache, and the script changes no global Cargo or shell configuration. The background sccache server reads the directory and size when it starts, so stop it after changing either variable.

## What Is Cached

Cargo compiles workspace members and path dependencies incrementally in the dev profile. Those crates stay uncached so their incremental state remains valid. External dependencies compile through sccache and are reused across builds and worktrees. The first build in a new worktree recompiles dependencies whose cache key embeds that worktree's path; later builds there reuse the filled entries. Each worktree keeps its own `target/`; the script does not set `CARGO_TARGET_DIR` or disable incremental compilation.

## Overrides and Opt-Out

* An existing `RUSTC_WRAPPER` or `RUSTC_WORKSPACE_WRAPPER` prevents the script from enabling sccache.
* `SCCACHE_DIR` and `SCCACHE_CACHE_SIZE` override the defaults above.
* Without `sccache` on `PATH`, the script runs the original Cargo command unchanged.

## Inspecting the Cache

```sh
sccache --show-stats
sccache --show-stats --stats-format json
sccache --zero-stats
sccache --stop-server
```

The first command reports hits, misses and cache size. `--stop-server` ends the background server; the next build starts it with the current environment.
