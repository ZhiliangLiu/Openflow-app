#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ ! -f crates/ui/Cargo.toml ]; then
    echo "scripts/build.sh must be run from the Openflow repository" >&2
    exit 1
fi
if [ -z "${RUSTC_WRAPPER:-}" ] && [ -z "${RUSTC_WORKSPACE_WRAPPER:-}" ] && command -v sccache >/dev/null 2>&1; then
    export RUSTC_WRAPPER=sccache
    export SCCACHE_DIR="${SCCACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/openflow/sccache}"
    export SCCACHE_CACHE_SIZE="${SCCACHE_CACHE_SIZE:-30G}"
    export SCCACHE_ALLOW_INCREMENTAL="${SCCACHE_ALLOW_INCREMENTAL:-1}"
fi
exec cargo build --workspace --locked "$@"
