# Chinese Pinyin composition in the AI chat composer is not verified with the macOS system input method

Module: rich-text

## Background

The shared editor implements `EntityInputHandler` in `library/rich-text/src/input.rs` and keeps composition state in `library/rich-text/src/session.rs`; the AI chat composer in `crates/ui/src/agent/composer.rs` hosts a `RichTextEditor` and renders the `agent-composer-placeholder` only while `RichTextEditor::is_empty_including_composition` returns true. The old version used Tiptap in a WebView (`master:packages/ext/md/src/index.vue` and `master:packages/nodes/textNode/src/markdownEditor.vue`), where the browser handled composition, so it is not a baseline for GPUI.

The composition logic is covered by test input, not a real input method: `library/rich-text/tests/ime.rs::empty_editor_is_empty_until_marked_text_appears`, `caret_follows_marked_text_and_returns_to_the_selection`, `crates/ui/src/agent/composer.rs::composing_marked_text_removes_the_placeholder_until_cancel`, `composer_text_placeholder_and_caret_share_one_content_line`, and the `enter_action(false, true, false) == EnterAction::Ignore` unit case. `TestInput::compose_text` and `commit_text` can set marked text, move the caret and commit text, but they do not reproduce the macOS system Pinyin input method's event order, candidate selection or the ranges the platform reports to `replace_and_mark_text_in_range` and `bounds_for_range`.

The candidate window itself is covered separately by [rich-text-ime-candidate-window.md](rich-text-ime-candidate-window.md); this gap is the composer's placeholder and post-commit caret in the macOS host integration.

## Current gap

- There is no manual run with the macOS system Simplified Pinyin input method in the AI chat composer.
- In particular, no record shows that the placeholder stays visible in an empty composer, disappears on the first marked text, and returns after Esc cancels the composition.
- No record shows that the caret lands after the committed text instead of before or inside it, and that the placeholder stays hidden after the commit.
- No record shows that one `Mod+Z` reverts a committed word as one step, and that Enter used to choose a candidate does not send the message.
- The only evidence is GPUI test input and unit tests; there is no macOS version, input method or display scaling recorded for this composer check.

## Impact

Chinese users may see the placeholder overlap the preedit, or the caret jump before the committed text, while composing in the AI chat composer. Enter during candidate selection may send an incomplete message. No document data is lost, but this is the primary text input path for Chinese users.

## Suggested next steps

1. On macOS with the system Simplified Pinyin input method, start the app (`scripts/build-app.sh` for the bundle or `cargo run -p ui --bin openflow`), open a project and focus the AI chat composer.
2. Record the composer before typing, the first marked text, selection of the first candidate, commit, Esc cancellation and one `Mod+Z`. Record the macOS version, input method and display scaling.
3. If the placeholder, caret or Enter behavior differs from the tests, fix it in `crates/ui/src/agent/composer.rs` or the composition projection in `library/rich-text/src/input.rs`, then rerun `cargo test -p rich-text --test integration ime::` and `cargo test -p ui --lib agent::composer`.
4. Closing condition: on macOS with the system Simplified Pinyin input method, the placeholder hides on the first marked text and returns after cancellation, the caret lands after the committed text, one `Mod+Z` reverts the committed word, and Enter during composition does not send the message; record the steps and their results.

## Related

- [rich-text module specification › IME, layout and accessibility](../docs/architecture/modules/rich-text.md#ime-layout-and-accessibility)
- [rich-text work order › task 12](../docs/migration/tasks/rich-text.md#task-12-examples-manual-acceptance-and-final-acceptance)
- [rich-text IME candidate-window issue](rich-text-ime-candidate-window.md)
- [rich-text platform verification issue](rich-text-platform-verification.md)
- `library/rich-text/tests/ime.rs`, `library/rich-text/src/input.rs`
- `crates/ui/src/agent/composer.rs::composing_marked_text_removes_the_placeholder_until_cancel`
