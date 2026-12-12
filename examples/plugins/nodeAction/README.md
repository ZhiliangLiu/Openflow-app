# nodeAction example

An `interactive-plugin` that contributes the image node action `tag-image`. The action reads the node prompt and references, shows a cancellable status while it runs, clears the status when it finishes, and treats cancellation errors from host calls as a normal outcome.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.60.0 |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.0.0, copied verbatim |
| `plugin.toml` | Manifest with `node_read` and `node_status` permissions and one image node action |
| `i18n/en.json` | English labels, required |
| `i18n/zh-CN.json` | Simplified Chinese labels |

## Build and package

Prerequisites: Rust 1.85 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` from the 1.254 release line, and Info-ZIP `zip` or Python 3 with the standard `zipfile` module.

`cargo generate-lockfile` creates the `Cargo.lock` that `--locked` requires. Run it once before the first `--locked` build when the example has no lock file; `--locked` fails until the file exists.

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
target_dir="${CARGO_TARGET_DIR:-target}"
wasm-tools component new "$target_dir/wasm32-unknown-unknown/release/example_node_action.wasm" -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-node-action.ofplugin
zip -X -D -9 -r ../example-node-action.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-node-action.ofplugin
```

Cargo writes the component input to `${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/<crate>.wasm`, where `CARGO_TARGET_DIR` defaults to `target/`. Cargo replaces each `-` in the crate name with `_`: this crate is `example-node-action`, so the file is `example_node_action.wasm`.

The package is `example-node-action.ofplugin` in this directory. It contains exactly `plugin.toml`, `plugin.wasm`, `i18n/en.json`, and `i18n/zh-CN.json`.

On a host without `zip`, run the commands above through `cp -R i18n dist/`, then create the archive with Python:

```sh
cd dist
rm -f ../example-node-action.ofplugin
python3 - <<'PY'
import zipfile

entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
with zipfile.ZipFile("../example-node-action.ofplugin", "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        archive.write(entry, entry)
PY
cd ..
python3 -m zipfile -l example-node-action.ofplugin
```

The Python archive contains only the listed entries, has no directory entries, and uses Deflated entries.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-node-action.ofplugin`.
3. Review the permission dialog and choose **Install**.
4. Open a project, select a single image node, and open its context menu.
5. Choose **Plugin actions**, then **Tag image**. The action runs directly because it declares no network origins.

The action reads the node through `read-input` and calls `set-status` with `cancellable = true` before it does its work, then `clear-status`. While the status is set, the node card shows a status row with a cancel button. Cancelling revokes the host-side lease and cancels the running call. The generation is marked faulted and its store is destroyed, statics included; `deactivate` is not called on this path. The app then attempts to deliver `node-cancelled`; when cancellation interrupts the call, the generation is already faulted, so `on-host-event` does not run and the event is best-effort. Host calls attempted after cancellation return `plugins.cancelled` or `plugins.stale_handle`; the action treats both from `read-input`, `set-status`, and `clear-status` as a normal cancellation and returns without touching a revoked lease.

This example exercises the read, status, and cancellation flow only. WIT 1.0.0 has no host call that writes node output or project content, so the action does not persist a result; a real action would send the prompt to an approved origin with `host-http` instead.
