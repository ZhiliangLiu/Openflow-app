# Legacy canvas data and layouts only have synthetic fixtures; real files are not yet verified

Module: canvas

## Background

`master` does not commit user project data, so `canvas`'s round-trip and layout tests first use synthetic fixtures built in the old format: `crates/canvas/tests/fixtures/legacy-canvas.json` and `legacy-layout.json`. For old behavior, see `master:apps/web/src/pages/workspace/canvasFile.ts`, `canvasFiles.ts`, `canvasQueries.ts`, `arrangeCanvas.ts` and `arrangeSelection.ts`.

## Current gap

The repository has no redacted copies of real legacy project canvases, and no old Dagre layout output. Old-format round trips, unknown-field preservation, query response consistency and layout geometry are only verified against code and synthetic samples; groups, ports, `referenceOrder`, `promptModel`, `mediaTask`, unusual but round-trippable legacy IDs and nested unknown values in real data are not yet covered.

## Impact

A legacy project may contain shapes the synthetic fixtures do not: failure to open, unknown fields accidentally rewritten after an edit, or query results inconsistent with the old version's fields. Layout results may also differ from old Dagre's layering and spacing on real graphs.

## Suggested next steps

1. Per [CV-8](../../docs/migration/tasks/remediation.md#cv-8): the project owner provides at least two redacted legacy project canvas files and their old Dagre layout results; when unavailable, generate canvases with fictional content in a `master` worktree using the old `canvasFile.ts` write path as substitute fixtures, and note their provenance in the record.
2. Re-run `legacy_canvas_round_trips`, `legacy_edge_identifiers_round_trip`, `unedited_document_returns_original_bytes` and the query snapshots with the fixtures.
3. Compare against the output fields of `getCanvas`, `findCanvasNodes`, `getCanvasNodes` and `getCanvasEdges` in `master`, and record the differences item by item.
4. Closing condition: `cargo test -p canvas --locked` passes with the new fixtures, and the acceptance record states the sample provenance, redaction method and differences from the old version's responses.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#acceptance-and-testing)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-8](../../docs/migration/tasks/remediation.md#cv-8)
- [canvas fixtures](../../crates/canvas/tests/fixtures)
- Old implementation reference: `master:apps/web/src/pages/workspace/canvasFile.ts`, `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts`
