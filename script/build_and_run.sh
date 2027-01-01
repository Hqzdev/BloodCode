#!/bin/bash
# Execute from a checkout. No installation, publication or changes to shell profiles.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$root"
case "$(uname -sm)" in 'Darwin arm64') ;; *) echo "Requires macOS 15+ on Apple Silicon" >&2; exit 1;; esac
mode=${1:---run}
case "$mode" in --run|--build|--cli|--debug|--logs|--verify) ;; *) echo 'Use --build, --run, --cli, --debug, --logs or --verify' >&2; exit 2;; esac
work="$root/target/bloodcode-mac"
dist="$root/dist"
mkdir -p "$work/core" "$dist"
export MACOSX_DEPLOYMENT_TARGET=15.0
export BLOOD_DB="${BLOOD_DB:-$HOME/Library/Caches/BloodCode/blood-store}"
mkdir -p "$BLOOD_DB"
export BLOODCODE_LIB_DIR="$work/core"
export CARGO_TARGET_DIR="$work/target"
export BLOOD_CPU=generic
version=$(awk -F'"' '/^version = /{print $2;exit}' packages/server-rs/Cargo.toml)
if ! command -v blood >/dev/null || ! blood --version | grep -q '^blood 0\.0\.28 '; then
  compiler="$work/toolchain"
  if [ ! -x "$compiler/blood" ]; then
    curl -fL --retry 3 https://github.com/anomalyco/blood/releases/download/v0.0.28/blood-0.0.28-macos-arm64.tar.gz -o "$work/compiler.tar.gz"
    echo "67037f4b13d6e8eacfd9f320dac2a02f9f6fe393263bed06d02ba281db2d9ee1  $work/compiler.tar.gz" | shasum -a 256 -c -
    mkdir -p "$compiler"
    tar -xzf "$work/compiler.tar.gz" -C "$compiler"
  fi
  export PATH="$compiler:$PATH"
fi
blood --version
(
  cd packages/blood-macos
  blood check
  blood lint
  blood test --engine native
  blood build --release --emit staticlib --emit-header "$BLOODCODE_LIB_DIR/bloodcode.h" -o "$BLOODCODE_LIB_DIR/libbloodcode_core.a"
  cd console
  cargo build --locked --release
)
(
  cd packages/server-rs
  cargo build --locked --release --bin bloodcode-server
)
bin="$CARGO_TARGET_DIR/release"
if [ "$mode" = --cli ]; then
  "$bin/bloodcode" --version
  printf '%s\n' "$bin/bloodcode"
  exit 0
fi
(
  cd packages/desktop
  export OPENCODE_RUST_SERVER=1 OPENCODE_RUNE_WINDOW_TITLE=BloodCode OPENCODE_RUNE_APP_NAME=BloodCode
  export OPENCODE_RUNE_BUNDLE_ID=dev.bloodcode.desktop OPENCODE_RUNE_URL_SCHEME=bloodcode
  export OPENCODE_RUNE_VERSION="$version" OPENCODE_RUNE_BUILD_CHANNEL=local
  export OPENCODE_RUNE_EMBED_I18N=1 OPENCODE_RUNE_EMBED_PLUGINS=1
  config=$(node scripts/bloodcode-motion.mjs)
  cargo --config "$config" build --locked --profile release-quick -p bloodcode-desktop --bin bloodcode-desktop
)
stage=$(mktemp -d "$work/build.XXXXXXXX")
app="$stage/BloodCode.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Helpers,Resources} "$stage/BloodCode.iconset"
install -m 755 "$CARGO_TARGET_DIR/release-quick/bloodcode-desktop" "$contents/MacOS/BloodCode"
install -m 755 "$bin/bloodcode-server" "$contents/MacOS/bloodcode-server"
install -m 755 "$bin/bloodcode" "$contents/Helpers/bloodcode"
"$bin/bloodcode-server" --version > "$contents/Resources/bloodcode-server.version"
cp LICENSE packages/server-rs/scripts/{bloodcode,qwen}.example.json "$contents/Resources/"
cp script/install-bloodcode-cli.sh "$contents/Resources/"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    px=$((size*scale))
    suffix=""
    if [ "$scale" = 2 ]; then suffix="@2x"; fi
    sips -z "$px" "$px" packages/desktop/apps/desktop/assets/bloodcode/app.png --out "$stage/BloodCode.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
  done
done
iconutil -c icns "$stage/BloodCode.iconset" -o "$contents/Resources/BloodCode.icns"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>BloodCode</string>
<key>CFBundleDisplayName</key><string>BloodCode</string>
<key>CFBundleName</key><string>BloodCode</string>
<key>CFBundleIdentifier</key><string>dev.bloodcode.desktop</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>BloodCode</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>BloodCode uses the microphone for voice input when requested.</string>
<key>CFBundleURLTypes</key><array><dict>
<key>CFBundleURLName</key><string>dev.bloodcode.desktop</string>
<key>CFBundleURLSchemes</key><array><string>bloodcode</string></array>
</dict></array>
</dict></plist>
PLIST
plutil -lint "$contents/Info.plist"
for file in "$contents/MacOS/bloodcode-server" "$contents/Helpers/bloodcode" "$app"; do
  codesign --force --sign - "$file"
done
codesign --verify --strict --deep "$app"
"$contents/Helpers/bloodcode" --version
if [ -e "$dist/BloodCode.app" ]; then mv "$dist/BloodCode.app" "$stage/previous.app"; fi
mv "$app" "$dist/"
app="$dist/BloodCode.app"
archive="BloodCode-$version-native-macOS-arm64.zip"
ditto -c -k --keepParent "$app" "$stage/$archive"
mv "$stage/$archive" "$dist/$archive"
(cd "$dist" && shasum -a 256 "$archive" > "$archive.sha256")
echo "$app"
case "$mode" in
  --build) ;;
  --debug) exec lldb "$app/Contents/MacOS/BloodCode" ;;
  --logs) open -n "$app"; exec log stream --predicate 'process == "BloodCode"' ;;
  --verify) open -n "$app"; sleep 3; pgrep -f "$app/Contents/MacOS/BloodCode" ;;
  --run) open -n "$app" ;;
esac
