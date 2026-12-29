#!/bin/sh
# Fetches the providers' SDKs at fixed versions, without running their install
# scripts. npm checks the hashes in package-lock.json; the PHP archives are
# checked here. Nothing fetched is kept in the repository.
set -eu
cd "$(dirname "$0")"
npm ci --ignore-scripts --no-audit --no-fund

fetch() { # folder repository commit sha256
    archive=$(mktemp)
    curl -fsSL -o "$archive" "https://codeload.github.com/$2/tar.gz/$3"
    echo "$4  $archive" | shasum -a 256 -c - >/dev/null
    rm -rf "vendor/$1" && mkdir -p "vendor/$1"
    tar -xzf "$archive" -C "vendor/$1" --strip-components=1
    rm "$archive"
}
fetch midtrans-php Midtrans/midtrans-php 8ed7fc58ff1ababe675da17acf8233f4028eb3be cc6bf580439db09d8a8111182f8939161b94dbd35b3d03f8954f9b24806e607c
fetch winpay-core Winpay-Integration/core-php c107f6390c2d4d97576e86abe50f76deb8887bfd b469f2ea7cbe0156dc6f442d629468bf9bc35c466d82448acb2ae63f017fc8b2
