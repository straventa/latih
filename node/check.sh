#!/bin/sh
# Every check of the Node package. Needs Node 20 or newer, and cargo for the
# `latih` command.
set -eu
cd "$(dirname "$0")"
here="$(pwd)"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

npm ci --no-fund
npm run build
npm test
node --check example/server.mjs

# The package holds only what it should, and installs into an empty project.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
npm pack --silent --pack-destination "$work" >/dev/null
tar -tzf "$work"/latih-snap-*.tgz >"$work/files"
if grep -Ev '^package/(dist/[a-z-]+(\.js|\.d\.ts)|package\.json|README\.md|LICENSE)$' "$work/files"; then
  echo "the package holds a file it should not"
  exit 1
fi
mkdir "$work/project"
(
  cd "$work/project"
  echo '{ "private": true, "type": "module" }' >package.json
  npm install --silent --no-fund "$work"/latih-snap-*.tgz
  node -e 'import("latih-snap").then((m) => { if (!m.Verifier || !m.TokenCache) process.exit(1); })'
  # The declarations work for a TypeScript project.
  npm install --silent --no-fund --save-dev typescript@7.1.2 @types/node@20.19.43
  cat >use.ts <<'TS'
import { reject, Verifier, type Reply } from "latih-snap";

export function handle(verifier: Verifier, body: Buffer): Reply | Buffer {
  const result = verifier.verify({ method: "POST", path: "/", headers: {}, body });
  return result.ok ? result.callback.body : reject(result.reason, "52");
}
TS
  npx tsc --noEmit --strict --module nodenext --target es2022 --types node use.ts
)

(cd .. && cargo build --locked -p latih)
"$here/example/check.sh"
echo "node: all checks passed"
