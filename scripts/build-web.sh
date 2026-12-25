#!/bin/sh
# Builds the web pages. The page of `latih up` goes to crates/latih/assets/, from
# where the next build of `latih` embeds it, and the hosted sandbox's page to
# worker/public/. The public site stays in web/dist-site/.
set -eu
cd "$(dirname "$0")/.."

scripts/build-wasm.sh
(cd web && npm ci && npm run build)
rm -rf crates/latih/assets worker/public
cp -R web/dist-local crates/latih/assets
cp -R web/dist-hosted worker/public
