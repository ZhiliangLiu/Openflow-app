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
