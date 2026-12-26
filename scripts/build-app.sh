#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ ! -f crates/ui/Cargo.toml ]; then
    echo "scripts/build-app.sh must be run from the Openflow repository" >&2
    exit 1
fi

profile=release
if [ "$#" -eq 0 ] || { [ "$#" -eq 1 ] && [ "$1" = "--release" ]; }; then
    cargo build -p ui --bin openflow --release
elif [ "$#" -eq 1 ] && [ "$1" = "--debug" ]; then
    profile=debug
    cargo build -p ui --bin openflow
else
    echo "usage: scripts/build-app.sh [--debug|--release]" >&2
    exit 2
fi

case "$(uname -s)" in
    Darwin)
        app="$PWD/dist/Openflow.app"
        staging="$PWD/dist/.Openflow.app.staging"
        rm -rf "$staging"
        mkdir -p "$staging/Contents/MacOS" "$staging/Contents/Resources"
        cp "target/$profile/openflow" "$staging/Contents/MacOS/openflow"
        cp resources/icons/openflow.icns "$staging/Contents/Resources/openflow.icns"
        cat > "$staging/Contents/Info.plist" <<'PLIST'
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
        codesign --force --sign - "$staging"
        rm -rf "$app"
        mv "$staging" "$app"
        touch "$app"
        lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
        if [ -x "$app/Contents/MacOS/openflow" ] && [ -x "$lsregister" ]; then
            "$lsregister" -f "$app" || true
        fi
        echo "App bundle: $app"
        ;;
    MINGW*|MSYS*|CYGWIN*)
        echo "App executable: $PWD/target/$profile/openflow.exe"
        ;;
    *)
        echo "App executable: $PWD/target/$profile/openflow"
        ;;
esac
