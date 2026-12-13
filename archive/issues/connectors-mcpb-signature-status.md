# MCPB preview does not report package signature status

Module: connectors

## Background

The module specification requires showing the package signature status when it has not been verified. The official MCPB signature block is appended to the end of the ZIP: `MCPB_SIG_V1`, a 4-byte little-endian length, DER-encoded PKCS#7, `MCPB_SIG_END`, and the official tools also add the block length to the ZIP end record's comment length. The specification requires recognizing the signature block before parsing the ZIP, with states `Unsigned`, `PresentUnverified { block_sha256 }` and `Malformed`, and no cryptographic verification. Today `inspect` in `crates/connectors/src/mcp_bundle.rs` parses only the manifest and archive digest, and `McpBundlePreview`, `McpBundleInstallPlan` and `McpBundleRecord` have no signature status.

## Current gap

- There is no `McpBundleSignatureStatus` and no trailing-block recognition.
- Preview, install plan and record cannot tell the host "unsigned", "signature unverified" or "signature block corrupted".
- There are no signature fixtures for unsigned, unverified, corrupted block, and EOCD adjusted and not adjusted.

## Impact

The interface cannot show signature status; the current implementation does not treat the signature as a trust basis, so there is no security regression, but the observable state required by the specification is missing.

## Suggested next steps

1. Implement per [MCPB local server bundles](../../docs/architecture/modules/connectors.md#mcpb-local-server-bundles), implemented by [remediation `CN-3`](../../docs/migration/tasks/remediation.md#cn-3); the ZIP must be parsed over the original bytes including the signature block.
2. Closing condition: `cargo test -p connectors --locked --test integration mcp_bundle::mcpb_signature_block_is_reported_without_trust` covers the four fixtures and passes.

## Related

- [connectors module specification](../../docs/architecture/modules/connectors.md#mcpb-local-server-bundles)
- [connectors work order](../../docs/migration/tasks/connectors.md#t3-implement-mcpb-package-preflight-configuration-and-publication-handoff)
- [remediation CN-3](../../docs/migration/tasks/remediation.md#cn-3)
- `crates/connectors/src/mcp_bundle.rs`
