#!/bin/sh
# Runs `latih check` against the example, for QRIS and virtual accounts, with RSA
# and HMAC callbacks, on free ports. Build the package and the command first.
set -eu
example="$(cd "$(dirname "$0")" && pwd)"
latih="${CARGO_TARGET_DIR:-$example/../../target}/debug/latih"
work="$(mktemp -d)"
server=""
stop() {
  if [ -n "$server" ]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
    server=""
  fi
}
trap 'stop; rm -rf "$work"' EXIT
trap 'exit 1' INT TERM

free_port() {
  node -e 'const s = require("node:net").createServer();
    s.listen(0, "127.0.0.1", () => { console.log(s.address().port); s.close(); });'
}

for signing in rsa hmac; do
  mkdir "$work/$signing"
  cd "$work/$signing"
  "$latih" init >/dev/null
  port="$(free_port)"
  latih_port="$(free_port)"
  sed -e "s|:3000\"|:$port\"|" \
    -e "s|^port = .*|port = $latih_port|" \
    -e "s|^#* *signing = .*|signing = \"$signing\"|" \
    -e 's|^# reconcile_path|reconcile_path|' latih.toml >latih.new
  mv latih.new latih.toml
  PORT="$port" LATIH_URL="http://127.0.0.1:$latih_port" LATIH_SIGNING="$signing" \
    node "$example/server.mjs" >server.log 2>&1 &
  server=$!
  tries=0
  until grep -q listening server.log; do
    tries=$((tries + 1))
    if [ "$tries" -gt 100 ]; then
      cat server.log
      exit 1
    fi
    sleep 0.1
  done
  for product in qris va; do
    echo "latih check --product $product ($signing)"
    "$latih" check --product "$product" || {
      cat server.log
      exit 1
    }
  done
  stop
done
