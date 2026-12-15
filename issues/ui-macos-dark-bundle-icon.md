# Finder, Launchpad and the pre-launch Dock do not show a dark bundle icon under Dark appearance

Module: ui

## Background

The macOS app icon has Light and Dark PNG variants: `resources/icons/openflow-1024.png` and `resources/logos/macos/AppIcon-dark-1024.png`. `crates/ui/src/platform.rs` uses them at runtime by calling `NSApplication.setApplicationIconImage` with the PNG matching the window appearance whenever the system appearance changes, so the Dock icon follows Light and Dark while the app is running.

The bundle itself is packaged by `scripts/build-app.sh`, which copies only `resources/icons/openflow.icns` to `Contents/Resources/openflow.icns` and sets `CFBundleIconFile` to `openflow` in `Contents/Info.plist`. The script assembles the bundle in a staging directory, replaces `dist/Openflow.app` only after signing and refreshes the Finder icon with `touch` and `lsregister -f`. The previous `actool` asset-catalog step was removed because it never produced `Assets.car` or a usable dark icon.

A dark bundle icon needs an Icon Composer `.icon` source compiled by Xcode 26 `actool` for macOS 26. The packaging toolchain is macOS 15 with Xcode 16.3: `actool` 16.3 produces no `Assets.car` from a single 1024px universal AppIcon entry, and a full macOS size set (16 to 512 px at 1x and 2x) drops the dark-appearance entries. The gap could not be closed on that toolchain because it has neither macOS 26 nor an Icon Composer document format that `actool` compiles into dark appearances.

## Current gap

- `Contents/Resources` contains only `openflow.icns`, whose resolutions encode the Light artwork, and `Contents/Info.plist` has only `CFBundleIconFile` with no `CFBundleIconName` or asset catalog.
- Finder, Launchpad and the Dock before the app launches its first window therefore show the light bundle icon regardless of system appearance.
- The runtime Dock icon switches to Dark, but that happens only after the app starts and does not affect the icon that Finder, Launchpad or the pre-launch Dock display.

## Impact

Users running Dark appearance see the light Openflow icon in Finder, Launchpad and the Dock until the app is running, and in Finder and Launchpad for as long as the app is closed. There is no data loss, payment or security risk; the mismatch is cosmetic and limited to the bundle icon surfaces.

## Suggested next steps

1. In the `ui` module, add an Icon Composer `.icon` source under `resources/icons/` that defines the Openflow icon with Light and Dark appearances, reusing the artwork in `resources/icons/openflow-1024.png` and `resources/logos/macos/AppIcon-dark-1024.png`.
2. On a macOS 26 host with Xcode 26, modify the Darwin branch of `scripts/build-app.sh` to compile the `.icon` with Xcode 26 `actool` into `Contents/Resources/Assets.car` and add `CFBundleIconName` pointing at the compiled icon name to `Contents/Info.plist`, keeping `CFBundleIconFile` and `openflow.icns` as fallback. Preserve staged assembly, signing before replacement, `touch` and `lsregister -f`; the `actool` step must fail loudly or fall back explicitly instead of silently leaving a stale bundle.
3. Re-run `scripts/build-app.sh` on macOS 26, confirm `dist/Openflow.app/Contents/Resources/Assets.car` exists and `Contents/Info.plist` carries `CFBundleIconName`, then update `resources/icons/README.md` to describe the `.icon` bundle path.
4. Closing condition: manual acceptance on macOS 26 under Dark appearance after a fresh `scripts/build-app.sh` run shows the dark icon for `dist/Openflow.app` in Finder, Launchpad and the Dock before launch, and switching to Light appearance shows the light icon.

## Related

- [UI module specification](../docs/architecture/modules/ui.md)
- [UI work order](../docs/migration/tasks/ui.md)
- [macOS application icon README](../resources/icons/README.md)
- `scripts/build-app.sh`
- `crates/ui/src/platform.rs`
- `resources/icons/openflow-1024.png`, `resources/logos/macos/AppIcon-dark-1024.png`
