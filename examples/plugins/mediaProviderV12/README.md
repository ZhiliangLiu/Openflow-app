# mediaProviderV12 example

An offline `media-provider-plugin` package for the Openflow 1.2 media ABI. It implements
`bind`, `generate`, `resume`, `cancel`, `price`, and `balance` against an in-memory task table.
It makes no network requests unless a `baseUrl` rule is configured, contains no secrets, and
returns deterministic bytes.

## Files

| File | Contents |
| --- | --- |
| `Cargo.toml` | `cdylib` crate with `wit-bindgen` 0.64.1 and `serde_json` |
| `src/lib.rs` | Plugin implementation |
| `wit/plugin.wit` | Host WIT 1.2.0, copied verbatim from `crates/plugins/wit/v1_2/plugin.wit` |
| `plugin.toml` | Manifest with one media provider contribution and the `loopback` permission |
| `i18n/en.json` | English labels, required |
| `i18n/zh-CN.json` | Simplified Chinese labels |
| `build.sh` | Reproducible build and package script |

## Behavior

`bind` returns a two-model catalog (`fake-image`, `fake-video`) with full 1.2.0 model schemas,
one rule of each type (`fixtureKey` required text, `batch` number, `watermark` boolean, `region` select),
a `baseUrl` text rule for the loopback HTTP tests, and an `auth` declaration with the `Bearer`
scheme and `originFromSetting = "baseUrl"` so the host requires both a stored secret and a
confirmed loopback origin.

- `generate` reads every reference through `host-media.info` and 1 MiB `host-media.read` chunks,
  sums the bytes into `extra-json`, optionally uploads the first reference with `body::media`,
  and returns `pending(task-<n>)`. With the `deferOnce` rule enabled it returns
  `deferred(1.0)` before doing any work, so the host can exercise its readiness retry loop.
- `resume` returns `waiting(0.5)` once, then one staged 3 MiB deterministic PNG. When `baseUrl`
  is set it downloads the staged result with `send-staged` instead.
- `price` returns `{"price":"$0.01","tips":"offline fixture","totalAmount":0.01}`.
- `balance` returns `null`.
- `cancel` returns `cancelled` for a waiting task and `already-finished` otherwise.
- Failures use `providers.*` codes.

The `failure-malformed-catalog` feature returns a catalog with an unknown rule type and a
missing model schema. The `failure-unknown-staging` feature returns a staged artifact with an
unregistered staging token. Both variants exist only for host rejection tests.

## Build and package

Prerequisites: Rust 1.88 or newer with the `wasm32-unknown-unknown` target, `wasm-tools` 1.264.0,
and Python 3.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-tools --version 1.264.0 --locked
```

`cargo generate-lockfile` creates the `Cargo.lock` that `--locked` requires. Run it once before
the first `--locked` build when the lock file is missing.

```sh
./build.sh crates/app/tests/fixtures/plugins
```

The script builds the normal package plus the two failure variants, wraps each core module with
`wasm-tools component new`, validates it, and writes deterministic archives with fixed entry
timestamps. It prints the SHA-256 of every package. The host's package digest is the SHA-256 of
the whole archive, so the printed value is the digest the plugin system reports.

Rebuilding on the same toolchain must reproduce the same bytes. The build lane runs the script
and compares the digests with the values recorded in
`crates/app/tests/fixtures/plugins/README.md`.

## Install and run

1. Open **Plugins**.
2. Choose **Install plugin…** and select `example-media-provider-1.2.ofplugin`.
3. Review the permission dialog, including **Connect to services running on this computer**, and
   choose **Install**.
4. Open the media model settings, choose **Add provider**, pick the plugin provider, enter a raw
   key, and confirm the loopback address when the host asks. The offline tests store a fake key in
   a memory credential store.

`media-provider-plugin` packages have no settings page and no node actions. The provider is
reached through the host provider API: `bind` returns the catalog, `price` shows the offline
price, and a semantic image request polls twice and adopts the staged 3 MiB PNG. A configured
`baseUrl` turns the upload and download into bound-auth HTTP requests against a loopback test
server. The host removes the guest-supplied `authorization` header and injects the configured
`Bearer` value only for the confirmed origin.
