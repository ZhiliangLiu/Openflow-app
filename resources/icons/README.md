# macOS application icon

`openflow.icns` is the bundle icon and `openflow-1024.png` is the image embedded as the runtime Dock icon. Both copy the current Openflow macOS exports in `resources/logos/macos`: `logo.icns` and `logo.iconset/icon_512x512@2x.png`.

Regenerate the icns from that iconset on macOS with:

```sh
iconutil -c icns resources/logos/macos/logo.iconset -o resources/icons/openflow.icns
```
