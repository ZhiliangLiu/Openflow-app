#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ ! -f crates/ui/Cargo.toml ]; then
    echo "scripts/gallery.sh must be run from the Openflow repository" >&2
    exit 1
fi
exec cargo run -p ui --example component_gallery --features playground
