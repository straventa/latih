#!/bin/sh
# Every check of the PHP library. Needs Docker, Cargo and curl; no PHP on this
# computer. It starts one container at a time and removes what it started.
set -eu
cd "$(dirname "$0")"
root="$(cd .. && pwd)"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

php_image=php:8.2-cli@sha256:c920cf7866c427c21c203fb0e7b1b7996554761bd1c34e5ea646054723df2abb
composer_image=composer:2@sha256:e9b7acaf51666397cca0df2e570b7e1bf01a3bb8154737244025b6e215baaa0e
user="$(id -u):$(id -g)"
name="latih-php-$$"
work="$(mktemp -d)"

cleanup() {
    docker rm -f "$name" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# Stops a command that takes longer than the seconds given. macOS has no
# `timeout`, and every one has perl.
limit() {
    perl -e 'alarm shift; exec @ARGV' "$@"
}

# A container with php/ and spec/ mounted as they are in the repository.
php() {
    limit 300 docker run --rm --name "$name" --user "$user" \
        -v "$root/php:/latih/php" -v "$root/spec:/latih/spec:ro" -w /latih/php "$@"
}

php -e COMPOSER_HOME=/tmp/composer "$composer_image" install --no-interaction --no-progress
php -e COMPOSER_HOME=/tmp/composer "$composer_image" validate --strict --no-check-version
php "$php_image" sh -c 'for f in src/*.php tests/*.php example/public/*.php example/src/*.php; do php -l "$f" >/dev/null || exit 1; done'
php "$php_image" vendor/bin/phpunit

(cd "$root" && cargo build --locked -p latih)
latih="${CARGO_TARGET_DIR:-$root/target}/debug/latih"

# A port that nothing answers on, below the ones a system gives to other programs.
free_port() {
    port=$1
    while curl -s -o /dev/null -m 1 "http://127.0.0.1:$port" || [ $? -ne 7 ]; do
        port=$((port + 1))
    done
    echo "$port"
}
app_port="$(free_port 29100)"
latih_port="$(free_port 29200)"

(cd "$work" && "$latih" init >/dev/null)

# The example app against `latih check`, with each way of signing. The container
# uses the host's network, so that the app and Latih reach each other on
# 127.0.0.1.
for signing in rsa hmac; do
    sed -e "s|^app_url = .*|app_url = \"http://127.0.0.1:$app_port\"|" \
        -e "s|^port = .*|port = $latih_port|" \
        -e "s|^#* *signing = .*|signing = \"$signing\"|" \
        -e 's|^# reconcile_path|reconcile_path|' \
        "$work/latih.toml" >"$work/$signing.toml"
    mkdir "$work/data-$signing"
    docker run -d --rm --init --name "$name" --user "$user" --network host \
        -v "$root/php:/latih/php:ro" -v "$work:/work" -w /latih/php/example \
        -e LATIH_DIR=/work/.latih -e APP_DATA="/work/data-$signing" \
        -e LATIH_URL="http://127.0.0.1:$latih_port" -e LATIH_SIGNING="$signing" \
        -e PHP_CLI_SERVER_WORKERS=6 \
        "$php_image" php -S "127.0.0.1:$app_port" -t public public/index.php >/dev/null
    tries=0
    until curl -s -o /dev/null -m 1 "http://127.0.0.1:$app_port"; do
        tries=$((tries + 1))
        if [ "$tries" -gt 100 ]; then
            docker logs "$name"
            exit 1
        fi
        sleep 0.2
    done
    for product in qris va; do
        echo "== latih check: $product, $signing"
        if ! (cd "$work" && limit 180 "$latih" check --config "$signing.toml" --product "$product"); then
            docker logs "$name"
            exit 1
        fi
    done
    docker rm -f "$name" >/dev/null
done
echo "php: all checks passed"
