# settingsPage example

An `interactive-plugin` that contributes a settings page. The page reads and writes three configuration fields with `get-config` and `set-config`, and it uses columns, rows, headings, text, a divider, a callout, a switch, a text input, a badge, and a primary button.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.60.0 |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.0.0, copied verbatim |
| `plugin.toml` | Manifest |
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
wasm-tools component new "$target_dir/wasm32-unknown-unknown/release/example_settings_page.wasm" -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-settings-page.ofplugin
zip -X -D -9 -r ../example-settings-page.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-settings-page.ofplugin
```

Cargo writes the component input to `${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/<crate>.wasm`, where `CARGO_TARGET_DIR` defaults to `target/`. Cargo replaces each `-` in the crate name with `_`: this crate is `example-settings-page`, so the file is `example_settings_page.wasm`.

The package is `example-settings-page.ofplugin` in this directory. It contains exactly `plugin.toml`, `plugin.wasm`, `i18n/en.json`, and `i18n/zh-CN.json`.

On a host without `zip`, run the commands above through `cp -R i18n dist/`, then create the archive with Python:

```sh
cd dist
rm -f ../example-settings-page.ofplugin
python3 - <<'PY'
import zipfile

entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
with zipfile.ZipFile("../example-settings-page.ofplugin", "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        archive.write(entry, entry)
PY
cd ..
python3 -m zipfile -l example-settings-page.ofplugin
```

The Python archive contains only the listed entries, has no directory entries, and uses Deflated entries.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-settings-page.ofplugin`.
3. Review the permission dialog and choose **Install**.
4. On the plugin card, choose **Configure…**.

The settings page opens under **Settings > Plugins**. Toggle **Compact mode**, edit **Display name**, then choose **Save**. The save writes the complete configuration object with `set-config`; reopening the page reads the stored values with `get-config`.
