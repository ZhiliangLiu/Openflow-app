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

Prerequisites: Rust 1.85 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` from the 1.254 release line, and Info-ZIP `zip`.

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
wasm-tools component new target/wasm32-unknown-unknown/release/example_settings_page.wasm -o plugin.wasm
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

The package is `example-settings-page.ofplugin` in this directory. It contains exactly `plugin.toml`, `plugin.wasm`, `i18n/en.json`, and `i18n/zh-CN.json`.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-settings-page.ofplugin`.
3. Review the permission dialog and choose **Install**.
4. On the plugin card, choose **Configure…**.

The settings page opens under **Settings > Plugins**. Toggle **Compact mode**, edit **Display name**, then choose **Save**. The save writes the complete configuration object with `set-config`; reopening the page reads the stored values with `get-config`.
