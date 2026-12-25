#!/bin/sh
# The checks that every change must pass. Needs openssl and Node on PATH.
set -eu
cd "$(dirname "$0")/.."
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --target wasm32-unknown-unknown \
    -p latih-core -p latih-sandbox -p latih-wasm
node --check examples/node-receiver/server.mjs
if [ -f web/package.json ]; then
    scripts/build-web.sh
fi
