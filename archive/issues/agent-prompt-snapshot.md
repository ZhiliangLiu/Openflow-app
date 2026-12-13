# System prompts have no snapshot acceptance

Module: agent

## Background

`buildSystemPrompt` and the default prompts in `master:apps/server/src/agent/runtime/prompt.ts`; `build_system_prompt` in `crates/agent/src/runtime.rs` copies the old default prompts and supports one-level conditional blocks, the skill catalog, tool summaries, guidelines, environment JSON and a 50,000-character limit. The module specification requires snapshots of prompt conditional blocks and interpolation.

Current tests cover only run behavior, not fixed prompt output; the default template, skill conditions, tool groups, platform/time-zone interpolation and truncation can only be checked by hand.

## Current gap

- There is no `insta` snapshot fixing the default prompt, conditional blocks, skill/tool/guideline interpolation and the length limit.
- Custom system prompts, an empty tool list, the `skillOperator` branch and the append order of `resources.instructions` are not covered.
- The truncation boundary above 50,000 characters is not covered.

## Impact

Prompt drift or wrong template conditions will not be caught by CI, and may change model behavior or exceed the limit.

## Suggested next steps

1. After the [agent work order](../../docs/migration/tasks/agent.md) is complete, call `build_system_prompt` (which lives in `crates/agent/src/context.rs` after the split) in `crates/agent/tests/prompt.rs`, and use `insta` snapshots to fix the output for default, no tools, with skills, plan mode, scheduled tasks and host-environment priority.
2. Cover the 50,000-character limit, an empty custom prompt and the resource append order.
3. Closing condition: `cargo test -p agent --locked --test integration prompt::` passes, and the new snapshots are reviewed by hand.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- `crates/agent/src/runtime.rs`
