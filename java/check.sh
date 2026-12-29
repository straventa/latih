#!/bin/sh
# Every check of the Java library. Needs JDK 17 or newer, Maven, Rust and
# Python 3 (to find free ports).
set -eu
cd "$(dirname "$0")"
here="$(pwd)"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

# The library and its tests: vectors, hostile input, the token cache.
mvn -B -q clean install
mvn -B -q -f example/pom.xml clean package
(cd .. && cargo build --locked -p latih)

# `latih check` against the example app, with every callback signature.
latih="$(cd .. && pwd)/target/debug/latih"
work="$(mktemp -d)"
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

# A port nothing listens on, below the ones a system gives to other programs.
free_port() {
    port=$1
    while curl --silent --max-time 1 --output /dev/null "http://127.0.0.1:$port" || [ $? -ne 7 ]; do
        port=$((port + 1))
    done
    echo "$port"
}

for signing in rsa hmac; do
    mkdir "$work/$signing"
    cd "$work/$signing"
    "$latih" init >/dev/null
    provider="$(free_port 28100)"
    port="$(free_port 28200)"
    sed -e "s/^port = .*/port = $provider/" \
        -e "s/^app_url = .*/app_url = \"http:\/\/127.0.0.1:$port\"/" \
        -e "s/^#* *signing = .*/signing = \"$signing\"/" \
        -e 's/^# reconcile_path/reconcile_path/' latih.toml >latih.new
    mv latih.new latih.toml

    PORT="$port" LATIH_URL="http://127.0.0.1:$provider" LATIH_SIGNING="$signing" \
        java -jar "$here/example/target/latih-snap-example-0.3.0.jar" >app.log 2>&1 &
    app=$!
    tries=0
    until grep -q 'Started App' app.log; do
        tries=$((tries + 1))
        if [ "$tries" -gt 60 ] || ! kill -0 "$app" 2>/dev/null; then
            cat app.log
            echo "the example app did not start" >&2
            exit 1
        fi
        sleep 1
    done

    for product in qris ewallet; do
        echo "== $product, $signing"
        "$latih" check --product "$product" || { cat app.log; exit 1; }
    done
    stop
done
