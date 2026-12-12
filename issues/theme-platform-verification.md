# theme has been checked by hand only on macOS; Windows and Linux window and system appearance are not accepted

Module: theme

## Background

`theme`'s visual result depends on GPUI Kit's fonts, system appearance and GPU rendering in a real window. Automated tests verify only token values, contrast, serde and the field mapping from `AppTheme` to the Kit `Theme`; the manual checklist for `examples/gallery.rs` covers two styles, three palettes, light and dark modes and following the system. The example has currently run only on macOS, with no records for Windows or Linux window appearance, font fallback or system appearance notifications. The old version's `master:apps/web/src/main.ts` and `apps/web/src/lib/appearance.ts` use the browser's `prefers-color-scheme` and cannot represent GPUI behavior on Windows/Linux.

## Current gap

- Windows and Linux have not run `cargo run -p theme --example gallery`, and the window result for all 12 combinations of 2 styles × 3 palettes × Light/Dark has not been checked.
- Whether Linux desktop environments report window appearance through the portal, and whether `System` follows system settings, have not been tested.
- Consistency of Kit component fonts, corner radii, focus rings and custom-drawn areas on Windows/Linux has no screenshots or records.

## Impact

Windows/Linux users may see different spacing, fonts or Kit component colors from macOS; `System` mode may not follow system appearance. The problem does not corrupt user data, but is a visible interface defect.

## Suggested next steps

1. On Windows 11 and Linux (X11; once each when a Wayland session is available), run `cargo build -p theme --locked --example gallery` and `cargo run -p theme --example gallery`.
2. Record each item in the manual checklist of [theme work order T10](../docs/migration/tasks/theme.md#t10-example-window), including platform, desktop environment, display scaling and screenshots.
3. Closing condition: the record table is complete on all three platforms, and the 12 combinations, Precision/Tactile differences, `System` switching and accent color overrides all pass; after fixing failing items, rerun `cargo test -p theme --locked` and the example.

## Related

- [theme module specification](../docs/architecture/modules/theme.md)
- [theme work order](../docs/migration/tasks/theme.md#t10-example-window)
- [Example](../library/theme/examples/gallery.rs)
