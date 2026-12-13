# Task breakdown

Each module's work order lives here, with the file name matching `../../architecture/modules/<name>.md`. Work orders are written for an executor who follows them literally: they give exact files, interfaces, steps and acceptance commands. Design rationale lives in the module documents and is not repeated here. Known gaps for each module are recorded centrally in [`issues/README.md`](../../../issues/README.md); work orders do not repeat them.

| Module | Work order |
|---|---|
| logging | [`logging.md`](logging.md) |
| types | [`types.md`](types.md) |
| workspace | [`workspace.md`](workspace.md) |
| canvas | [`canvas.md`](canvas.md) |
| app | [`app.md`](app.md) |
| providers | [`providers.md`](providers.md) |
| agent | [`agent.md`](agent.md) |
| connectors | [`connectors.md`](connectors.md) |
| theme | [`theme.md`](theme.md) |
| node-graph | [`node-graph.md`](node-graph.md) |
| rich-text | [`rich-text.md`](rich-text.md) |
| media | [`media.md`](media.md) |
| scene | [`scene.md`](scene.md) |
| previz | [`previz.md`](previz.md) |
| ui | [`ui.md`](ui.md) |
| Design revision (cross-module) | [`remediation.md`](remediation.md) |

`remediation.md` runs after each module's first-delivery work order; it applies the revised module designs in waves and closes the corresponding gaps in `issues/`. Where it conflicts with a module work order, it takes precedence.

General rules are in the root `AGENTS.md`, [`../../AGENTS.md`](../../AGENTS.md) and [`../AGENTS.md`](../AGENTS.md). Conventions for writing work orders:

* A work order specifies files, interfaces, steps, tests and acceptance commands; complete code and tests are written and run during implementation and are not required to appear in the work order in advance.
* Code in work orders must also contain no comments.
* Tasks are ordered by dependency, and every task has an executable acceptance command.

The design and implementation of `workspace` and `canvas` can proceed in parallel. The steps that update the root `Cargo.lock` in the two work orders must be serialized: whichever commits later first syncs the other side's lock file, then resolves this module's dependencies.

## `library/` shared packages

`library/` packages do not depend on business modules and can start before `ui`. The scaffolding task in the [theme work order](theme.md) is the only one that modifies the root `Cargo.toml`, and it pins the GPUI Kit version. After it merges, `node-graph` and `rich-text` are implemented in parallel; the tokens both need are provided by the corresponding tasks in the theme work order.

## Providers and Agent

1. The `providers` owner fixes the `TextRequest`, `TextEvent`, error and cancellation contracts, and the `agent` owner reviews the consumption semantics.
2. `providers` implements text and media providers; `agent` copies Codex's turn loop and tools per the [agent work order](agent.md), integrates Openflow's sessions and runtime, and accepts with a scripted model stream. Each module is accepted independently. The root `Cargo.lock` is still updated by each module in order, and whichever merges later first syncs the lock file already merged.
3. The `app` owner completes [provider and Agent assembly](app.md#8-provider-and-agent-assembly), performs headless acceptance in a temporary workspace against local fake providers, and then starts UI work.

## UI

1. The `app` owner first delivers the `U1` scaffolding and re-exports per [app work order §9](app.md#9-ui-support-interfaces); then `U2`–`U9` and `U11` are implemented in parallel on separate files, `U10` starts after `U5` merges, completing the interface support interfaces, document sessions, global asset library, canvas run orchestration, full-text search and replace, personalization and `test-support` that `ui` depends on; `node-graph` concurrently delivers [T10 host interaction and connection rendering extension](node-graph.md#t10-host-interaction-and-edge-presentation-extensions).
2. `ui` starts `UI-1` after `U1` merges, and tasks that need test fixtures wait for `U9`. Waves 0–3 (`UI-1`–`UI-13`, `UI-P`) can interleave with the remaining `app` tasks and `node-graph` `T10`; tasks that already have contract stubs and test fixtures can start against fake implementations, and switch back to the real `app` and `node-graph` `T10` implementations before wave 3c (`UI-11b`) merges.
3. Wave 4 (`UI-14`–`UI-21`) connects to real implementations after the corresponding `app` task is accepted; connector tests and MCPB/A2A operations merge with [`issues/app-connectors-integration.md`](../../../archive/issues/app-connectors-integration.md).
4. `UI-26` can be done after wave 4b, and the first round is accepted with `UI-27` per [ui work order §7](ui.md#7-final-acceptance). `UI-F` is accepted independently with synthetic frames after `UI-1`. Wave 5 connects each part per [app §10](app.md#10-media-and-scene-assembly): `U14` unlocks `UI-22`, `U15` unlocks `UI-25a` and `U16` unlocks `UI-25b`; plugin and local tool settings follow their own prerequisites. After all connections are in place, rerun the full acceptance. Changes to the root `Cargo.lock` are synced serially in order.
