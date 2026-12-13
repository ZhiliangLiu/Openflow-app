# rich-text is not verified with real Chinese IME candidate windows

Module: rich-text

## Background

The protocol tests for `EntityInputHandler` drive composition, commit and cancellation with GPUI `TestInput`, which can prove UTF-16 ranges, that the composing state only changes the display and that undo is one step, but cannot prove the position and lifecycle of platform candidate windows. The specification requires typing Chinese in real windows with macOS Simplified Pinyin, Windows Microsoft Pinyin and Linux IBus/Fcitx5, and observing the candidate window. There are no such records; the old version's Tiptap in `master:packages/ext/md/src/index.vue` runs inside a WebView, where the browser handles candidate windows, so it cannot serve as a baseline for the new version.

## Current gap

- There are no records on any of the three platforms of whether the candidate window sits directly below the composing text and moves with the cursor during composition.
- The call order and returned ranges of `replace_and_mark_text_in_range` and `bounds_for_range` under a real input method have not been observed.
- The full chain of cancelling with Esc, selecting the first candidate and undoing once after commit has not been verified by hand.

## Impact

Chinese users may see the candidate window drift or appear in the wrong place, and composing text may be committed by mistake or fail to cancel. The problem does not corrupt documents, but directly affects the Chinese input experience.

## Suggested next steps

1. Per M1–M3 in [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance), run `cargo run -p rich-text --example editor` on macOS, Windows and Linux.
2. Type `zhongwen`, recording the vertical/horizontal offset of the candidate window from the composing text, the text after selecting a candidate, the number of Mod+Z presses, and the title state after cancelling with Esc.
3. Closing condition: records are complete on all three platforms; when the offset exceeds one line or cancel/undo fails, fix `bounds_for_range`, `marked_text_range` or the composition commit path and rerun `cargo test -p rich-text --test integration ime::`.

## Related

- [rich-text module specification › IME, layout and accessibility](../docs/architecture/modules/rich-text.md#ime-layout-and-accessibility)
- [rich-text work order task 8](../docs/migration/tasks/rich-text.md#task-8-input-methods)
- [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance)
