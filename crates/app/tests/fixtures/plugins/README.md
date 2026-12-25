# Media provider plugin fixtures

Packaged offline plugins used by `crates/plugins/tests/integration/media_provider_v1_1.rs`,
`crates/plugins/tests/integration/media_provider_v1_2.rs` and
`crates/app/tests/integration/media_provider_plugin.rs`. The host's package digest is the SHA-256
of the whole archive, so the values below are the digests the plugin system reports.

| Package | Source | SHA-256 |
| --- | --- | --- |
| `example-media-provider-1.1.ofplugin` | `examples/plugins/mediaProviderV11` | `7c41eea4a9803231e480f21b5ab32940b8ca6d31bb9001821e472001acb63753` |
| `example-media-provider-1.1-malformed.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-malformed-catalog` | `89305d0ab48e4f5e866d615b91392e064694fa470b9297b9b94dad37dbef68d6` |
| `example-media-provider-1.1-unknown-staging.ofplugin` | `examples/plugins/mediaProviderV11`, feature `failure-unknown-staging` | `70f53153d852520302916d7cc4c19403b84af517be5e80c72d63ba0a14824ff6` |
| `example-media-provider-1.2.ofplugin` | `examples/plugins/mediaProviderV12` | `985e5227906010aa037d6ba4101f1492fa05e8e4f677871b761360fb4e61a46b` |
| `example-media-provider-1.2-malformed.ofplugin` | `examples/plugins/mediaProviderV12`, feature `failure-malformed-catalog` | `83ccf583765ea3a0388c1bf279be0dc480120a3081d0cce515752400df224c57` |
| `example-media-provider-1.2-unknown-staging.ofplugin` | `examples/plugins/mediaProviderV12`, feature `failure-unknown-staging` | `eace8f0b37a5a277086c70ede30d606c0c036944087c1b1f9059b032766c78e4` |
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
