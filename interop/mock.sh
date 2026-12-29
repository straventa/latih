#!/bin/sh
# Goal A: an independent mock provider against the example app, the libraries
# and `latih up`. Needs Node 24, Go, a JDK, and PHP or docker. LIBS picks the
# libraries, for example LIBS=node,go. LATIH names a built latih command.
set -eu
cd "$(dirname "$0")/.."
if [ -z "${LATIH:-}" ]; then cargo build --locked -p latih; fi
(cd node && npm ci --ignore-scripts --no-audit --no-fund && npm run build)
if [ -z "${PHP_DOCKER:-}" ] && ! command -v php >/dev/null; then
    export PHP_DOCKER="php:8.2-cli@sha256:c920cf7866c427c21c203fb0e7b1b7996554761bd1c34e5ea646054723df2abb"
fi
node --test --test-concurrency=1 interop/test/*.test.mjs
