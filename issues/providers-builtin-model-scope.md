# Model scope of the first built-in providers

Module: providers

## Background

The old version wrote Volcengine models into user-editable TS providers, so users could add or remove models themselves. The first batch implements only one built-in `volcengine` adapter, with default models Seedance 2.5 and Seedream 5.5, and allows the model ID or endpoint ID to be overridden in settings (`crates/providers/src/builtin.rs`). The module specification lists "whether to add other models" as an open question, because it depends on the list the owner has actually provisioned.

## Current gap

The built-in list has no Seedance 2.0 or Seedream 5.0/4.0, and no pricing, balance or update checks; the owner has not yet provided the model and endpoint list that must be covered, so which entries are missing cannot be determined.

## Impact

Old projects using other model IDs require the user to override them manually; without the corresponding model capability fields, the interface may show only the default model. Pricing and balance are unavailable for Volcengine.

## Suggested next steps

1. Have the project owner confirm the actually provisioned models and endpoint list, and write the conclusion into the module specification's open questions (turning it into design).
2. Per the list, add model entries and capability fields in `builtin.rs`, keep the list overridable in settings, and do not hardcode one account's endpoint ID.
3. Closing condition: `cargo test -p providers --locked --test integration builtin_adapter::` passes, covering the descriptor fields of each new model and the override settings; the owner confirms the list in the module specification.

## Related

- [providers module specification](../docs/architecture/modules/providers.md)
- [providers work order](../docs/migration/tasks/providers.md)
- [remediation work order PRV-5](../docs/migration/tasks/remediation.md#prv-5)
