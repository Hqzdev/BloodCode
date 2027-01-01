#!/bin/bash
# Offline release operation. The matching private key is never part of the checkout.
set -euo pipefail
cd "$(dirname "$0")/.."
key=${1:?Specify the existing BloodCode release signing key}
version=$(awk -F'"' '/^version = /{print $2;exit}' packages/server-rs/Cargo.toml)
zip="dist/BloodCode-$version-native-macOS-arm64.zip"
test -s "$zip"
size=$(wc -c < "$zip" | tr -d ' ')
test "$size" -le 314572800
hash=$(shasum -a 256 "$zip" | cut -d ' ' -f1)
dir=$(mktemp -d "dist/sign.XXXXXXXX")
trap 'rm -f "$dir/message" "$dir/update.sig" "$dir/release.pem"; rmdir "$dir"' EXIT
printf 'BloodCode-macOS-arm64\n%s\n%s\n%s\n' "$version" "$size" "$hash" > "$dir/message"
openssl dgst -sha256 -sign "$key" -out "$dir/update.sig" "$dir/message"
openssl rsa -inform DER -RSAPublicKey_in -in packages/server-rs/src/update-key.der -pubout -out "$dir/release.pem"
openssl dgst -sha256 -verify "$dir/release.pem" -signature "$dir/update.sig" "$dir/message"
sig=$(openssl base64 -A -in "$dir/update.sig")
printf '{"version":"%s","size":%s,"sha256":"%s","signature":"%s"}\n' "$version" "$size" "$hash" "$sig" > dist/BloodCode-macOS-arm64-update.json
