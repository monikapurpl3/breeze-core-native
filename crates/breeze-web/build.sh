#!/usr/bin/env bash
# Build the web UI into dist/, which the server is then compiled with.
# Needs the wasm32-unknown-unknown target, wasm-bindgen (the version that is in
# Cargo.lock), wasm-opt and brotli.
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
want=$(grep -A1 'name = "wasm-bindgen"' "$root/Cargo.lock" | sed -n 's/version = "\(.*\)"/\1/p')
have=$(wasm-bindgen --version | cut -d' ' -f2)
[ "$want" = "$have" ] || { echo "wasm-bindgen is $have, and has to be $want: cargo binstall wasm-bindgen-cli@$want" >&2; exit 1; }

# For size: it goes over the air, and waits for people, not for itself.
CARGO_PROFILE_RELEASE_OPT_LEVEL=z cargo build --quiet --release --target wasm32-unknown-unknown --target-dir "$root/target/web"
rm -rf dist
mkdir -p dist/a/new
wasm-bindgen --target web --no-typescript --out-dir dist/a/new "$root/target/web/wasm32-unknown-unknown/release/breeze-web.wasm"
# Only what every browser has had for years; "all" is more than any has.
wasm-opt -Oz --mvp-features --enable-bulk-memory --enable-bulk-memory-opt --enable-mutable-globals \
    --enable-sign-ext --enable-nontrapping-float-to-int --enable-reference-types --enable-multivalue \
    dist/a/new/breeze-web_bg.wasm -o dist/a/new/breeze-web_bg.wasm
cp static/breeze.css static/icon.svg static/start.js dist/a/new/
# Another build is another address, so that browsers may keep this one forever.
hash=$(cd dist/a/new && find . -type f | LC_ALL=C sort | xargs cat | sha256sum | cut -c1-12)
mv dist/a/new "dist/a/$hash"
# Told of every script at the start, the browser asks for all of them at once,
# and not for one after it has read another.
links=$(cd "dist/a/$hash" && find snippets -name '*.js' ! -name patch_console.js ! -name hydrate.js | LC_ALL=C sort |
    sed "s|.*|<link rel=\"modulepreload\" href=\"/a/$hash/&\">|")
awk -v links="$links" '/rel="preload"/ {print links} {print}' static/index.html | sed "s/HASH/$hash/g" > dist/index.html
find dist -type f -exec brotli -q 11 --rm {} +
find dist -type f -printf '%s %P\n' | awk '{n += $1; print} END {print n, "in all"}'
