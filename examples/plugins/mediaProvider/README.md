# mediaProvider example

A `media-provider-plugin` that implements `bind`, `generate`, `resume`, `cancel`, `price`, and `balance` against an in-memory task table. It makes no network requests and contains no secrets.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.60.0 |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.0.0, copied verbatim |
| `plugin.toml` | Manifest with one media provider contribution |
| `i18n/en.json` | English labels, required |
| `i18n/zh-CN.json` | Simplified Chinese labels |

## Build and package

Prerequisites: Rust 1.85 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` from the 1.254 release line, and Info-ZIP `zip`.

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile
cargo build --locked --release --target wasm32-unknown-unknown
wasm-tools component new target/wasm32-unknown-unknown/release/example_media_provider.wasm -o plugin.wasm
wasm-tools validate plugin.wasm
rm -rf dist
mkdir dist
cp plugin.toml dist/plugin.toml
cp plugin.wasm dist/plugin.wasm
cp -R i18n dist/
cd dist
rm -f ../example-media-provider.ofplugin
zip -X -D -9 -r ../example-media-provider.ofplugin plugin.toml plugin.wasm i18n
cd ..
unzip -l example-media-provider.ofplugin
```

The package is `example-media-provider.ofplugin` in this directory.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-media-provider.ofplugin`.
3. Review the permission dialog and choose **Install**.

`media-provider-plugin` packages have no settings page and no node actions. Openflow verifies the package and its WIT ABI at install time. In this release the provider functions are reached through the host provider API rather than a product screen: `bind` returns a two-model catalog, `generate` returns a pending task with a `remote_id`, the first `resume` returns `waiting(0.5)`, the second returns one inline artifact, `cancel` removes a waiting task and reports `already-finished` for a completed or unknown task, and `price` and `balance` return USD amounts. The fake backend uses only the model id, the media type, and the prompt; it ignores the negative prompt, mode, parameters, and references.

The descriptor, model schema, price, and balance values are opaque JSON strings. They follow the shapes that the host ABI fixtures assert: `{"provider":"fake-media","models":[{"id":"fake-image","mediaType":"image"},{"id":"fake-video","mediaType":"video"}]}`, `{"fake-image":{"prompt":{"type":"string"}},"fake-video":{"prompt":{"type":"string"}}}`, and `{"amount":"1.00","currency":"USD"}`. The fake backend ignores `settings_json` and never performs I/O.
