# UI real input and release behavior on the three platforms still lack acceptance records

Module: ui

## Background

The old desktop startup, deep links and protocol registration are in `start`, `openUrl` and `restoreInstallRegistration` in `master:apps/desktop/src/index.ts`. The native desktop entry point must be verified by each platform's window system and distribution channel.

## Current gap

Records are missing for real-machine input methods, DPI, menus, protocol forwarding, single instance and installation lifecycle on macOS, Windows and Linux; installers and signed update artifacts must be prepared for each channel per the migration plan. White-model previs also needs verification that the release package can start the Bevy sidecar and correctly preserve the session and data during save, export, standalone close and process failure.

## Impact

Users may encounter input-method candidate window, protocol activation or update behavior problems. Installation and upgrade also need verification that the old data root is preserved.

## Suggested next steps

Build and start on all three platforms per UI work order §7, and run release checks in a temporary directory or on a clean machine. The closing condition is passing evidence for the manual test paths agreed for each platform, and verified installation, upgrade, uninstallation and old-root preservation.

## Related

- [UI module specification](../docs/migration/modules/ui.md#acceptance-and-tests)
- [UI work order](../docs/migration/tasks/ui.md#7-final-acceptance)
- [TrumanMap processes and windows](../docs/migration/modules/trumanmap.md#process-and-window)
