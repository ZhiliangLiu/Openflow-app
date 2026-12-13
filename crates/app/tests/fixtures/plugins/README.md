# Media provider plugin fixtures

Packaged offline plugins used by `crates/plugins/tests/integration/media_provider_v1_1.rs`,
`crates/plugins/tests/integration/media_provider_v1_2.rs` and
`crates/app/tests/integration/media_provider_plugin.rs`. The host's package digest is the SHA-256
of the whole archive, so the values below are the digests the plugin system reports.

| Package | Source | SHA-256 |
| --- | --- | --- |
| `example-media-provider-1.1.ofplugin` | `examples/plugins/mediaProviderV11` | `b22dc20b02419f0bc54feaf3e2f5a4456575bbd4da21738006f5747de8ea9b9c` |
| `example-media-provider-1.1-malformed.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-malformed-catalog` | `81da1e2b5c6e218ec5ba425568edeb00ee62872ff98f7d283e8f2c8047aa5ad2` |
| `example-media-provider-1.1-unknown-staging.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-unknown-staging` | `0489b6d37fee18549419cb6b81e6106464113f080d068d29283da23effab7dba` |
| `example-media-provider-1.2.ofplugin` | `examples/plugins/mediaProviderV12` | `b30c2bb6dce010ffd2829ee28ac0d36feda5eb14952f70359ab329b6de52cbbf` |
| `example-media-provider-1.2-malformed.ofplugin` | `examples/plugins/mediaProviderV12`, feature `failure-malformed-catalog` | `f4d1d4ed7b3f7022fbfefc1f53643ef5ef7311730728c44b1266e52938fd47b7` |
| `example-media-provider-1.2-unknown-staging.ofplugin` | `examples/plugins/mediaProviderV12`, feature `failure-unknown-staging` | `b34b64d1c4d4b6544800207c3e45ab2f3ca342196ce7bfe12cf8b043bbf28632` |
| `example-media-provider.ofplugin` | `examples/plugins/mediaProvider` | `d9bfd5e059957b3df37295652735a681eed48eb2172d92411eed4eed25b37666` |

## Rebuild

Use `wasm-tools` 1.264.0 and the committed `Cargo.lock` files.

```sh
cargo install wasm-tools --version 1.264.0 --locked
./examples/plugins/mediaProviderV11/build.sh crates/app/tests/fixtures/plugins
./examples/plugins/mediaProviderV12/build.sh crates/app/tests/fixtures/plugins
```

The scripts print each SHA-256 and must reproduce the table above. The 1.0.0 compatibility
package comes from the existing example unchanged: build its core module with the committed
`Cargo.lock`, run `wasm-tools component new` and `wasm-tools validate`, copy `plugin.toml`,
`plugin.wasm`, and `i18n/` into a staging directory, and archive those four entries with the
fixed-timestamp Deflated writer in `examples/plugins/mediaProviderV11/build.sh`, so the digest
stays `d9bfd5e059957b3df37295652735a681eed48eb2172d92411eed4eed25b37666`. See
`examples/plugins/mediaProvider/README.md` for the build commands.

The fixtures contain no secrets and make no network requests unless a test configures the
fixture's loopback `baseUrl` rule.
