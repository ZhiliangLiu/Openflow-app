# rich-text table navigation and selection are not verified with a real screen reader

Module: rich-text

## Background

The specification requires table cells to be keyboard-accessible and screen readers to announce focus, content and selection. The code sets `Role::MultilineTextInput` on the editor root, and `Role::Table`, row and column counts and cell roles on tables, drawing the selection with `state.selected`; automated tests assert only roles and visible behavior, and cannot prove what VoiceOver, Narrator/NVDA or Orca actually announce. The old Tiptap ProseMirror accessibility implementation cannot serve as a baseline for the new version.

## Current gap

- macOS VoiceOver, Windows Narrator and NVDA, and Linux Orca have not read editor focus, the current paragraph or complex table cells.
- There are no manual records of row/column position in table cells, row and column spans, selection announcement or task checkbox state.
- CSS grid layout has no "row" elements, so screen readers may not read rows and columns; this is unverified.

## Impact

Users who rely on screen readers may be unable to locate table cells, confirm selection or toggle task state. The problem does not affect data, but violates accessibility acceptance.

## Suggested next steps

1. Per M6 in [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance), run the example on macOS/Windows/Linux.
2. Record: focus and paragraph announcement after entering the editor, table Tab/arrow navigation, row and column position, selection announcement and task checkbox state.
3. Closing condition: records are complete on all three platforms; when rows and columns are not announced, adjust table semantics or add accessible elements in this fix per the [issues rules](AGENTS.md), and rerun `cargo test -p rich-text --test integration editor::` and `--test integration table::`.

## Related

- [rich-text module specification › IME, layout and accessibility](../docs/architecture/modules/rich-text.md#ime-layout-and-accessibility)
- [rich-text work order task 11](../docs/migration/tasks/rich-text.md#task-11-complex-tables)
- [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance)
