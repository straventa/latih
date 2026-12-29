#!/bin/sh
# Goal B: the providers' own SNAP SDKs against `latih up`. Needs Node 24, npm,
# docker and openssl. LATIH names a built latih command.
set -eu
cd "$(dirname "$0")/.."
if [ -z "${LATIH:-}" ]; then cargo build --locked -p latih; fi
(cd node && npm ci --ignore-scripts --no-audit --no-fund && npm run build)
sh interop/sdk/fetch.sh
node --test --test-concurrency=1 interop/sdk/sdk.test.mjs
