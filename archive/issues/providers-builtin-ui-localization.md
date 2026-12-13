# Localization of built-in provider UI metadata

Module: providers

## Background

`ProviderDescriptor` hands provider metadata to the interface through `label`, `icon`, `readme` and `rules`. The module specification requires built-in adapters' `rules` to contain only localization keys (`titleKey`, `messageKey`), resolved by `ui`; template and plugin `rules` remain opaque.

## Current gap

The Volcengine descriptor in `crates/providers/src/builtin.rs` still carries Chinese rule titles, validation messages and help text directly, with no `titleKey` / `messageKey`; the `ui` work order has no corresponding keys either. Business crates therefore contain user-visible copy that is not translated when the language changes.

## Impact

The form copy for built-in providers does not go through `ui`'s localization keys and is not translated when the language changes; this violates the rule that "business crates do not produce UI strings".

## Suggested next steps

1. In `builtin.rs`, change the Volcengine rule titles and validation messages to keys prefixed with the provider ID, so natural language no longer appears in the descriptor.
2. Hand the keys and their `en` and `zh-CN` text to the `ui` work order; look up the legacy keys corresponding to the old copy in `resources/i18n/` and list them next to the new keys.
3. Closing condition: the assertion in `cargo test -p providers --locked --test integration builtin_adapter::` that "all `rules` string values in the descriptor are keys and contain no CJK characters" passes; `ui`'s key completeness check passes.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-5](../../docs/migration/tasks/remediation.md#prv-5)
