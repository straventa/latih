#!/bin/sh
# Everything that must pass for the Go library: format, vet, tests with the race
# detector, a short run of each fuzz test, and `latih check` against the example
# app. Needs Go and Cargo. FUZZTIME is how long each fuzz test runs.
set -eu
cd "$(dirname "$0")"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

unformatted=$(gofmt -l .)
if [ -n "$unformatted" ]; then
    echo "gofmt is needed: $unformatted" >&2
    exit 1
fi
go vet ./...
go test -race -timeout 5m ./...
for fuzz in $(go test -list '^Fuzz' . | grep '^Fuzz'); do
    go test -run '^$' -fuzz "^$fuzz\$" -fuzztime "${FUZZTIME:-10s}" -timeout 10m .
done

cargo build --locked --manifest-path ../Cargo.toml -p latih
latih=$(cd .. && cd "${CARGO_TARGET_DIR:-target}" && pwd)/debug/latih
work=$(mktemp -d)
app=
stop() {
    if [ -n "$app" ]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf "$work"' EXIT
trap 'exit 1' INT TERM
go build -o "$work/example" ./example

# A port nothing listens on, for `latih check`. The app picks its own.
free_port() {
    port=$((20000 + $$ % 20000))
    while curl --silent --max-time 1 --output /dev/null "http://127.0.0.1:$port" || [ $? -ne 7 ]; do
        port=$((port + 1))
    done
    echo "$port"
}

for signing in rsa hmac; do
    dir="$work/$signing"
    mkdir "$dir"
    (cd "$dir" && "$latih" init >/dev/null)
    port=$(free_port)
    PORT=0 LATIH_DIR="$dir/.latih" LATIH_URL="http://127.0.0.1:$port" LATIH_SIGNING=$signing \
        "$work/example" 2>"$dir/app.log" &
    app=$!
    address=
    tries=0
    while [ -z "$address" ]; do
        address=$(sed -n 's/.*listening on //p' "$dir/app.log")
        tries=$((tries + 1))
        if [ $tries -gt 100 ]; then
            cat "$dir/app.log" >&2
            exit 1
        fi
        sleep 0.1
    done
    sed -e "s|^app_url = .*|app_url = \"http://$address\"|" \
        -e "s|^# reconcile_path = |reconcile_path = |" \
        -e "s|^#* *signing = .*|signing = \"$signing\"|" \
        -e "s|^port = .*|port = $port|" \
        "$dir/latih.toml" >"$dir/latih.new"
    mv "$dir/latih.new" "$dir/latih.toml"
    for product in qris ewallet; do
        echo "latih check: $product, $signing"
        if ! (cd "$dir" && "$latih" check --product "$product"); then
            cat "$dir/app.log" >&2
            exit 1
        fi
    done
    stop
done
