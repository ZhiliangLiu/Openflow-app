# Media provider plugin fixtures

Packaged offline plugins used by `crates/plugins/tests/media_provider_v1_1.rs` and
`crates/app/tests/media_provider_plugin.rs`. The host's package digest is the SHA-256 of the whole
archive, so the values below are the digests the plugin system reports.

| Package | Source | SHA-256 |
| --- | --- | --- |
| `example-media-provider-1.1.ofplugin` | `examples/plugins/mediaProviderV11` | `6ba3620559f563b67847342b6a265e415fb0511ca60f6657ab1e55d66c25ec8c` |
| `example-media-provider-1.1-malformed.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-malformed-catalog` | `81da1e2b5c6e218ec5ba425568edeb00ee62872ff98f7d283e8f2c8047aa5ad2` |
| `example-media-provider-1.1-unknown-staging.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-unknown-staging` | `13cef4c9a901c2a448e0b9218bb571fe7b275e0a12ab4874a71b9f2cfb2453a5` |
| `example-media-provider.ofplugin` | `examples/plugins/mediaProvider` | `d9bfd5e059957b3df37295652735a681eed48eb2172d92411eed4eed25b37666` |

## Rebuild

Use `wasm-tools` 1.264.0 and the committed `Cargo.lock` files.

```sh
cargo install wasm-tools --version 1.264.0 --locked
./examples/plugins/mediaProviderV11/build.sh crates/app/tests/fixtures/plugins
```

The script prints each SHA-256 and must reproduce the table above. The 1.0.0 compatibility
package comes from the existing example unchanged: build its core module with the committed
`Cargo.lock`, run `wasm-tools component new` and `wasm-tools validate`, copy `plugin.toml`,
`plugin.wasm`, and `i18n/` into a staging directory, and archive those four entries with the
fixed-timestamp Deflated writer in `examples/plugins/mediaProviderV11/build.sh`, so the digest
stays `d9bfd5e059957b3df37295652735a681eed48eb2172d92411eed4eed25b37666`. See
`examples/plugins/mediaProvider/README.md` for the build commands.

The fixtures contain no secrets and make no network requests unless a test configures the
fixture's loopback `baseUrl` rule.
