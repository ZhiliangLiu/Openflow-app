# Declarative media provider templates cover only fixed JSON-over-HTTP protocols

Module: providers

## Background

Third-party media providers can be added without code through version-1 declarative JSON templates, implemented by `crates/providers/src/template.rs::TemplateAdapter`. The format was kept deliberately small so that every template is statically validated and covered by its SHA-256 digest; protocols that need orchestration or response transformation are meant for Wasm adapters (`docs/proposals/plugin-system/02-custom-media-provider.md`).

## Current gap

- Generation requests must be `POST` with an optional JSON body (`validate_request`); no multipart, form or raw-binary bodies.
- Body mapping supports only `{"from": <pointer>, "optional": bool}` and `{"const": …}`; `expression`, `expr`, `concat`, `join` and `script` are rejected (`UNSUPPORTED_MAPPING_FIELDS`).
- Reference media are always sent as `{type:"url",url}` or `{type:"base64",data}` objects (`media_input`); providers that expect another shape cannot be described.
- The only path placeholder is `{remoteId}` (`render_path`); headers are static; authentication is `none`, `bearer` or a fixed `header` (`TemplateAuth`).
- Polling must use `GET` and matches status strings exactly; there is no `POST` polling or webhook.
- Results, sync or async, must be a JSON array whose items hold a URL string on an approved origin (`read_assets`); base64 or binary results and single-object results are not supported.

## Impact

Providers whose APIs deviate from this shape (form uploads, base64 image responses, object results, signed or OAuth auth) cannot be added as templates and need a Wasm plugin, which is a much higher bar for users.

## Suggested next steps

1. Collect the provider APIs users actually need and decide per item whether it belongs in a template version 2 or stays Wasm-only.
2. For accepted items, extend `TemplateDocument` / `RequestTemplate` / `ResponseTemplate` additively under `version: 2`, keeping version 1 parsing unchanged, and update the template schema in the providers module specification.
3. Closing condition: `cargo test -p providers` covers each new field with valid, invalid and digest cases, and a version-1 template fixture still parses byte for byte.

## Related

- [providers module specification](../docs/architecture/modules/providers.md)
- [providers work order](../docs/migration/tasks/providers.md)
- [Sprint B: Custom Media Providers](../docs/proposals/plugin-system/02-custom-media-provider.md)
