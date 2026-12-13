#!/bin/sh
set -eu
invocation_directory="$(pwd)"
cd "$(dirname "$0")"
WASM_TOOLS="${WASM_TOOLS:-wasm-tools}"
OUTPUT_DIRECTORY="${1:-$(pwd)}"
case "$OUTPUT_DIRECTORY" in
    /*) ;;
    *) OUTPUT_DIRECTORY="$invocation_directory/$OUTPUT_DIRECTORY" ;;
esac
mkdir -p "$OUTPUT_DIRECTORY"
OUTPUT_DIRECTORY="$(cd "$OUTPUT_DIRECTORY" && pwd)"

package() {
    package_name="$1"
    rm -rf dist
    mkdir -p dist
    cp plugin.toml dist/plugin.toml
    cp plugin.wasm dist/plugin.wasm
    cp -R i18n dist/i18n
    cd dist
    python3 - "$OUTPUT_DIRECTORY" "$package_name" <<'PY'
import hashlib
import os
import sys
import zipfile

output_directory, package_name = sys.argv[1], sys.argv[2]
entries = ["plugin.toml", "plugin.wasm", "i18n/en.json", "i18n/zh-CN.json"]
path = os.path.join(output_directory, package_name)
with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
    for entry in entries:
        info = zipfile.ZipInfo(entry, date_time=(2020, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        with open(entry, "rb") as source:
            archive.writestr(info, source.read())
with open(path, "rb") as built:
    print(f"{package_name} sha256={hashlib.sha256(built.read()).hexdigest()}")
PY
    cd ..
}

cargo build --locked --release --target wasm32-unknown-unknown
"$WASM_TOOLS" component new target/wasm32-unknown-unknown/release/example_media_provider_v11.wasm -o plugin.wasm
"$WASM_TOOLS" validate plugin.wasm
package example-media-provider-1.2.ofplugin

cargo build --locked --release --target wasm32-unknown-unknown --features failure-malformed-catalog
"$WASM_TOOLS" component new target/wasm32-unknown-unknown/release/example_media_provider_v11.wasm -o plugin.wasm
"$WASM_TOOLS" validate plugin.wasm
package example-media-provider-1.2-malformed.ofplugin

cargo build --locked --release --target wasm32-unknown-unknown --features failure-unknown-staging
"$WASM_TOOLS" component new target/wasm32-unknown-unknown/release/example_media_provider_v11.wasm -o plugin.wasm
"$WASM_TOOLS" validate plugin.wasm
package example-media-provider-1.2-unknown-staging.ofplugin

rm -rf dist plugin.wasm
