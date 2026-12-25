#!/bin/sh
# Builds the web page and puts it in crates/latih/assets/, from where the next
# build of `latih` embeds it.
set -eu
cd "$(dirname "$0")/.."

if [ ! -f web/package.json ]; then
    echo "there is no web/ folder: nothing to build" >&2
    exit 1
fi
scripts/build-wasm.sh
(cd web && npm ci && npm run build:local)
rm -rf crates/latih/assets
cp -R web/dist-local crates/latih/assets
