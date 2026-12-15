# macOS application icon

The macOS app icon ships in Light and Dark variants:

- Light Dock icon and asset catalog primary: `resources/icons/openflow-1024.png` (same image as `resources/logos/macos/logo.iconset/icon_512x512@2x.png`).
- Dark Dock icon and asset catalog dark appearance: `resources/logos/macos/AppIcon-dark-1024.png`.

`resources/icons/openflow.icns` remains the universal bundle fallback. It is copied from `resources/logos/macos/logo.icns`.

## Runtime Dock icon

At window creation and whenever the macOS system appearance changes, the app maps the window appearance (not the in-app theme override) to Light or Dark and calls `NSApplication.setApplicationIconImage` with the matching 1024px PNG. Repeated updates for the same appearance are skipped.

## Bundle icon

`scripts/build-app.sh` always copies `openflow.icns` to `Contents/Resources/openflow.icns` and sets `CFBundleIconFile` to `openflow`. On macOS hosts with `actool` from full Xcode, it compiles a temporary `AppIcon.xcassets` containing the Light image and the Dark (`luminosity` = `dark`) image into `Contents/Resources/Assets.car` and adds `CFBundleIconName` = `AppIcon` to `Contents/Info.plist`. If `actool` is unavailable (for example with Command Line Tools only), the script prints a note and keeps the `.icns` fallback.

Regenerate the icns from that iconset on macOS with:

```sh
iconutil -c icns resources/logos/macos/logo.iconset -o resources/icons/openflow.icns
```
