# macOS application icon

The macOS app icon ships in Light and Dark variants for the runtime Dock icon:

- Light Dock icon: `resources/icons/openflow-1024.png` (same image as `resources/logos/macos/logo.iconset/icon_512x512@2x.png`).
- Dark Dock icon: `resources/logos/macos/AppIcon-dark-1024.png`.

`resources/icons/openflow.icns` is the only bundle icon. It is copied from `resources/logos/macos/logo.icns`.

## Runtime Dock icon

At window creation and whenever the macOS system appearance changes, the app maps the window appearance (not the in-app theme override) to Light or Dark and calls `NSApplication.setApplicationIconImage` with the matching 1024px PNG. Repeated updates for the same appearance are skipped.

## Bundle icon

`scripts/build-app.sh` makes a release build by default (`--debug` for a debug build) and assembles the whole bundle in `dist/.Openflow.app.staging` on the same filesystem, copying `openflow.icns` to `Contents/Resources/openflow.icns` and setting `CFBundleIconFile` to `openflow`. Only after the bundle is complete and signed does it replace `dist/Openflow.app`, touch the bundle and, when available, run `lsregister -f` on it so Finder refreshes the icon instead of keeping a placeholder cached from a half-built bundle. The script ships only the `.icns`; a dark bundle icon for Finder and Launchpad is not supported yet ([issue](../../issues/ui-macos-dark-bundle-icon.md)).

Regenerate the icns from that iconset on macOS with:

```sh
iconutil -c icns resources/logos/macos/logo.iconset -o resources/icons/openflow.icns
```
