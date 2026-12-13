# Media provider plugin fixtures

Packaged offline plugins used by `crates/plugins/tests/media_provider_v1_1.rs` and
`crates/app/tests/media_provider_plugin.rs`. The host's package digest is the SHA-256 of the whole
archive, so the values below are the digests the plugin system reports.

| Package | Source | SHA-256 |
| --- | --- | --- |
| `example-media-provider-1.1.ofplugin` | `examples/plugins/mediaProviderV11` | `1c82ade32013b5049b27cbd6a1b4f02b4b0d159431e30e0843f4a17d632dc47c` |
| `example-media-provider-1.1-malformed.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-malformed-catalog` | `cc0c3a275e548e3dd6c939df8aaf0c1999c6d96c4cd543f916d89f2d831719d4` |
| `example-media-provider-1.1-unknown-staging.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-unknown-staging` | `0604b9f32b5e4dcd3c8ff262a3f451a238f0bef74663eded8424848c6a8a0319` |
| `example-media-provider.ofplugin` | `examples/plugins/mediaProvider` | `d9bfd5e059957b3df37295652735a681eed48eb2172d92411eed4eed25b37666` |

## Rebuild

Use `wasm-tools` 1.264.0 and the committed `Cargo.lock` files.

```sh
cargo install wasm-tools --version 1.264.0 --locked
./examples/plugins/mediaProviderV11/build.sh crates/app/tests/fixtures/plugins
```

The script prints each SHA-256 and must reproduce the table above. The 1.0.0 compatibility
package comes from the existing example: build its core module, run `wasm-tools component new`
and `wasm-tools validate`, copy `plugin.toml`, `plugin.wasm`, and `i18n/` into a staging
directory, and archive those four entries with Deflated compression, timestamp
`2020-01-01T00:00:00Z`, and mode `0644`. See `examples/plugins/mediaProvider/README.md` for the
full command sequence.

The fixtures contain no secrets and make no network requests unless a test configures the
fixture's loopback `baseUrl` rule.
