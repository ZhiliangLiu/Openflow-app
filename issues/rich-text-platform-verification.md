# rich-text real windows, input methods and high DPI on Windows and Linux are not accepted

Module: rich-text

## Background

`rich-text` input-method protocol, editing sessions, tables and events are verified in GPUI test windows, but the input-method framework, candidate windows, key bindings and display scaling on real platforms can only be checked in a desktop session. The old Tiptap editor runs in a WebView, so the behavior of `master:packages/ext/md/src/index.vue` and `master:packages/nodes/textNode/src/markdownEditor.vue` cannot directly represent GPUI. The example has currently run only on macOS, with no records for Windows or Linux.

## Current gap

- Windows 11 and Linux (X11 + IBus/Fcitx5) have not run `cargo run -p rich-text --example editor`, and composition, commit, cancellation and undo with Microsoft Pinyin, IBus `libpinyin` and Fcitx5 `pinyin` are unverified.
- Whether the cursor, selection rectangles and candidate window align at 200% display scaling (Windows 150%/200%, Linux `GDK_SCALE=2`) is not recorded.
- Shortcuts (`Mod` is Cmd on macOS and Ctrl elsewhere) and clipboard behavior on the three platforms have not been tested.

## Impact

Windows/Linux users may be unable to type Chinese, see a misplaced candidate window, get a wrong undo step count or see cursor offset at high DPI. The problem does not corrupt documents, but blocks Chinese editing.

## Suggested next steps

1. Per M2, M3 and M4 in [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance), run the example on Windows and Linux and record the results.
2. On each platform, record the input method, display scaling, offset between the candidate window and composing text, undo count and title state after cancellation.
3. Closing condition: M2–M4 records are complete; when a problem is found, fix it in the same change and rerun `cargo test -p rich-text` and `cargo clippy -p rich-text --all-targets -- --deny warnings`.

## Related

- [rich-text module specification](../docs/architecture/modules/rich-text.md)
- [rich-text work order task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance)
- [Editor example](../library/rich-text/examples/editor.rs)
