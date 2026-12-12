# Legacy automation fixtures are still synthetic samples

Module: agent

## Background

The old version, `master:apps/server/src/agent/runtime/automations.ts`, reads and writes `agentAutomations.json`, and the module specification requires verifying automation round trips with real old files. The repository has no real sample; `crates/agent/tests/fixtures/agent-automations.json` is synthesized from the old format. Session files written by `master` are not migrated, see the [agent specification](../docs/architecture/modules/agent.md#session-files), and are outside this gap.

## Current gap

- There is no real old `agentAutomations.json` covering unknown fields, run states and historical error formats.
- The fixture README states the synthetic origin, but it still must be replaced before release.

## Impact

The tests can prove the format is self-consistent, but cannot prove that an old automation file opens, continues and reopens compatibly in the Rust implementation.

## Suggested next steps

1. After the [agent work order](../docs/migration/tasks/agent.md) is complete, record an automation file with the old runtime in a temporary workspace.
2. Remove credentials, paths and personal content per the redaction rules in `crates/agent/tests/fixtures/README.md`, preserve record order and unknown fields, and record the sample source and checksum in the README.
3. Closing condition: `cargo test -p agent --locked --test legacy` passes, and the comparison record includes the sample source and checksum.

## Related

- [agent module specification](../docs/architecture/modules/agent.md)
- [agent work order](../docs/migration/tasks/agent.md)
- `crates/agent/tests/fixtures/README.md`
- `crates/agent/src/automation.rs`
