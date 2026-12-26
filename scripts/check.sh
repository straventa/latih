#!/bin/sh
# The checks that every change must pass. Needs openssl and Node on PATH, and the
# browsers of Playwright: `cd web && npx playwright install chromium firefox webkit`.
set -eu
cd "$(dirname "$0")/.."
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

# First, so that the command and the Worker are tested with the real pages.
scripts/build-web.sh
(cd web && npm test && npm run e2e)
(cd worker && npm ci && npm run typecheck && npm test && npm run build)
node --check examples/node-receiver/server.mjs

cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --target wasm32-unknown-unknown \
    -p latih-core -p latih-sandbox -p latih-wasm

# One payment of each kind on the real pages, with the example app.
cargo build --locked -p latih
(cd web && npm run e2e:real)
