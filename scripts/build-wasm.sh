#!/bin/sh
# Builds latih-wasm for the web pages and the Cloudflare Worker. Both load the
# `web` target: the pages by address, the Worker by importing the .wasm file.
set -eu
cd "$(dirname "$0")/.."

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
# The CLI must be of the same version as the crate.
version=$(awk '$0 == "name = \"wasm-bindgen\"" { getline; print $3 }' Cargo.lock | tr -d '"')
root=".tools/wasm-bindgen-$version"
cli="$root/bin/wasm-bindgen"
if [ ! -x "$cli" ]; then
    cargo install wasm-bindgen-cli --version "$version" --locked --root "$root"
fi

# Panic messages hold source paths: keep the folders of this computer out of them.
RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$PWD=/latih --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$HOME=/home" \
    cargo build -p latih-wasm --target wasm32-unknown-unknown --profile wasm-release
built="${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/wasm-release/latih_wasm.wasm"
for out in web/src/wasm worker/src/wasm; do
    rm -rf "$out"
    "$cli" --target web --remove-name-section --remove-producers-section \
        --out-dir "$out" "$built"
done

if grep -qF "$HOME" web/src/wasm/latih_wasm_bg.wasm; then
    echo "the wasm file holds a path of this computer" >&2
    exit 1
fi

size=web/src/wasm/latih_wasm_bg.wasm
echo "wasm: $(wc -c <"$size" | tr -d ' ') bytes, $(gzip -9 -c "$size" | wc -c | tr -d ' ') gzipped"
