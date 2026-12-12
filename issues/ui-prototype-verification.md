# UI light/dark screenshots still lack frame-by-frame prototype comparison

Module: ui

## Background

Figma frame IDs are in the UI specification "prototypes and design sources". Old desktop behavior can be compared with `master:apps/web/src/pages/workspace/index.vue`; interface layout and states follow the prototype mapping in the specification.

## Current gap

Light/dark screenshot records for the first round of 114 frames are missing, and the two C6 frames must be checked after real video playback is wired up.

## Impact

Theme, interface scaling, layout overflow and error states may not match the prototype requirements. Headless interaction tests cover only part of this.

## Suggested next steps

Capture each frame per UI work order §7, record differences and their disposition, and keep the expected differences for the unavailable D5/D9 operations. The closing condition is a check record for all 116 frames, with confirmed differences resolved or explained.

## Related

- [UI module specification](../docs/architecture/modules/ui.md#acceptance-and-tests)
- [UI work order](../docs/migration/tasks/ui.md#7-final-acceptance)
