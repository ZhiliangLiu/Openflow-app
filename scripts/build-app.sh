#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ ! -f crates/ui/Cargo.toml ]; then
    echo "scripts/build-app.sh must be run from the Openflow repository" >&2
    exit 1
fi

profile=debug
if [ "$#" -eq 0 ]; then
    cargo build -p ui --bin openflow
elif [ "$#" -eq 1 ] && [ "$1" = "--release" ]; then
    profile=release
    cargo build -p ui --bin openflow --release
else
    echo "usage: scripts/build-app.sh [--release]" >&2
    exit 2
fi

case "$(uname -s)" in
    Darwin)
        app="$PWD/dist/Openflow.app"
        rm -rf "$app"
        mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
        cp "target/$profile/openflow" "$app/Contents/MacOS/openflow"
        cp resources/icons/openflow.icns "$app/Contents/Resources/openflow.icns"
        actool=""
        if command -v xcrun >/dev/null 2>&1; then
            actool="$(xcrun --find actool 2>/dev/null || true)"
        fi
        if [ -z "$actool" ] && [ -x /Applications/Xcode.app/Contents/Developer/usr/bin/actool ]; then
            actool=/Applications/Xcode.app/Contents/Developer/usr/bin/actool
        fi
        icon_name=""
        if [ -n "$actool" ] && [ -x "$actool" ] && [ -f resources/icons/openflow-1024.png ] && [ -f resources/logos/macos/AppIcon-dark-1024.png ]; then
            assets_work="$(mktemp -d)"
            trap 'rm -rf "$assets_work"' EXIT
            appiconset="$assets_work/AppIcon.xcassets/AppIcon.appiconset"
            mkdir -p "$appiconset"
            cp resources/icons/openflow-1024.png "$appiconset/openflow-1024.png"
            cp resources/logos/macos/AppIcon-dark-1024.png "$appiconset/AppIcon-dark-1024.png"
            cat > "$appiconset/Contents.json" <<'JSON'
{
  "images" : [
    {
      "filename" : "openflow-1024.png",
      "idiom" : "universal",
      "platform" : "macos",
      "size" : "1024x1024"
    },
    {
      "appearances" : [
        {
          "appearance" : "luminosity",
          "value" : "dark"
        }
      ],
      "filename" : "AppIcon-dark-1024.png",
      "idiom" : "universal",
      "platform" : "macos",
      "size" : "1024x1024"
    }
  ],
  "info" : {
    "author" : "xcode",
    "version" : 1
  }
}
JSON
            if "$actool" --compile "$app/Contents/Resources" \
                --platform macosx \
                --minimum-deployment-target 13.0 \
                --app-icon AppIcon \
                --output-partial-info-plist "$assets_work/assetcatalog_generated_info.plist" \
                "$assets_work/AppIcon.xcassets" >/dev/null 2>"$assets_work/actool.log" \
                && [ -f "$app/Contents/Resources/Assets.car" ]; then
                icon_name="AppIcon"
            else
                rm -f "$app/Contents/Resources/Assets.car"
                echo "actool could not build Assets.car; using openflow.icns" >&2
                if [ -s "$assets_work/actool.log" ]; then
                    cat "$assets_work/actool.log" >&2
                fi
            fi
        else
            echo "actool unavailable or app icon sources missing; using openflow.icns" >&2
        fi
        cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Openflow</string>
    <key>CFBundleExecutable</key>
    <string>openflow</string>
    <key>CFBundleIconFile</key>
    <string>openflow</string>
PLIST
        if [ -n "$icon_name" ]; then
            cat >> "$app/Contents/Info.plist" <<'PLIST'
    <key>CFBundleIconName</key>
    <string>AppIcon</string>
PLIST
        fi
        cat >> "$app/Contents/Info.plist" <<'PLIST'
    <key>CFBundleIdentifier</key>
    <string>local.openflow.desktop</string>
    <key>CFBundleName</key>
    <string>Openflow</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST
        codesign --force --sign - "$app"
        echo "App bundle: $app"
        ;;
    MINGW*|MSYS*|CYGWIN*)
        echo "App executable: $PWD/target/$profile/openflow.exe"
        ;;
    *)
        echo "App executable: $PWD/target/$profile/openflow"
        ;;
esac
