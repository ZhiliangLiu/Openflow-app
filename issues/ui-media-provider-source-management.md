# Media Models page lacks template import preview, test runs and source switching

Module: ui

## Background

Sprint B of the plugin system specifies a unified add-provider flow on the Media Models settings page: importing a template file with a validated preview, a single live test run before confirming, and choosing between built-in, template and plugin sources for the same provider ID (`docs/proposals/plugin-system/02-custom-media-provider.md`, sections "Adding Providers and Test Runs" and "Source Selection and Mid-Run Changes"). The Wasm plugin path is being delivered first; these template and source-management parts were deliberately deferred.

## Current gap

`crates/ui/src/settings/models.rs::MediaModelsPage` has no `models.media.add_provider` dialog with the template/plugin segmented choice, no template preview (identity, model table, supported operations, JSONPath validation errors), no `models.media.template_test` live test run with staged progress and cost warnings, and no `models.media.source` selector with pending switch, impact counts and rollback on failure.

## Impact

Users cannot check a template before activating it or test it with a real request from the UI, and when several sources exist for one provider ID they cannot pick the active one or see the effect on in-flight tasks.

## Suggested next steps

1. Implement the add-provider dialog's template tab: file picker, immutable validated draft bound to the digest and settings revision, preview sections and error list.
2. Implement the single test run with ephemeral credentials and in-memory task evidence, publishing nothing before "Confirm import".
3. Implement source candidates, the pending switch and the disable/revoke/uninstall impact rules from the proposal's table.
4. Update `docs/user-guide/{en,zh-CN}/10-models-connectors-and-plugins.md`.
5. Closing condition: UI tests for preview, validation failure, test-run cancel and source-switch rollback pass, and `ui_snapshot` routes for the dialog states match `docs/design/SCREENS.md`.

## Related

- [ui module specification](../docs/architecture/modules/ui.md)
- [ui work order](../docs/migration/tasks/ui.md)
- [Sprint B: Custom Media Providers](../docs/proposals/plugin-system/02-custom-media-provider.md)
- [providers-template-protocol-scope](providers-template-protocol-scope.md)
