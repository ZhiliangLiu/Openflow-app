# Connectors cannot connect a new A2A team from the UI

Module: ui

## Background

The legacy Connectors settings page and `docs/user-guide/{en,zh-CN}/10-models-connectors-and-plugins.md` describe an **A2A teams** section where **Connect team…** links a remote Agent-to-Agent team. The host already stores remote teams (`a2a.remote_teams` in `settings.json`), validates their card URLs and tokens, and can import them from legacy settings. The UI wave 2 audit (finding A6-02) found that the settings page only rendered a reload button in the empty state and reused the `connectors.a2a.connect` label on existing team enable buttons.

## Current gap

`crates/app/src/contracts.rs::ConnectorSettingsCommand` exposes only `RemoveRemoteTeam` and `SetRemoteTeamEnabled`. `ConnectorSettingsAction::UpsertRemoteTeam` in `crates/app/src/adapters/connector_settings.rs` is internal and used only by legacy import, and `ConnectorOperation::A2aCard` probes an already configured team by name. `AppHandle` has no operation that fetches an agent card from a user-supplied URL (`crates/connectors/src/a2a.rs::A2aClient::connect` is not exposed through a host command) or upserts a new `A2aTeamRecord`. The Connectors page therefore shows an honest empty state without a connect entry, and existing teams can only be enabled or disabled.

## Impact

Users cannot add or remove an A2A team in Settings > Connectors, so the connect-team workflow promised by the user guide is unavailable. Existing teams imported from legacy settings remain usable, but adding or removing one requires editing settings outside the application.

## Suggested next steps

1. Add a host connector operation in `crates/app` that validates a card URL and optional token, fetches the agent card with `A2aClient`, constructs `A2aTeamRecord`, and persists it through `ConnectorSettingsAction::UpsertRemoteTeam`; expose removal through `ConnectorSettingsCommand::RemoveRemoteTeam`.
2. Add the **Connect team…** entry to the A2A card empty state and an `AppDialog` form in `crates/ui/src/settings/connectors.rs` with name, card URL, token, loading, error and conflict states, plus a remove confirmation for existing teams.
3. Restore the `docs/user-guide/{en,zh-CN}/10-models-connectors-and-plugins.md` A2A workflow wording and add UI tests for connect, validation failure, enable/disable and remove.
4. Closing condition: the connect dialog creates a team visible in the A2A list, cancel does not write, and `ui_snapshot` covers the empty, filled and error states at 1280x800 and 960x700.

## Related

- [ui module specification](../docs/architecture/modules/ui.md)
- [connectors module specification](../docs/architecture/modules/connectors.md)
- [ui work order](../docs/migration/tasks/ui.md)
- [connectors work order](../docs/migration/tasks/connectors.md#t4-implement-the-a2a-remote-team-client)
