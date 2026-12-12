#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ ! -f crates/ui/Cargo.toml ]; then
    echo "scripts/build.sh must be run from the Openflow repository" >&2
    exit 1
fi
exec cargo build --workspace --locked "$@"
