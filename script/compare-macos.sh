#!/bin/bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$root"
test "$(uname -sm)" = "Darwin arm64"
base=${1:-}
runs=${2:-15}
work="$root/target/bloodcode-mac"
mkdir -p "$work" "$root/dist"
if [ -z "$base" ]; then
  origin=$(mktemp -d "$work/original.XXXXXXXX")
  curl -fL --retry 3 https://github.com/anomalyco/opencode/releases/download/v2.7.0/opencode-desktop-mac-arm64.zip -o "$origin/original.zip"
  echo "0b5defbacda6f0abb482a9ccf1f2aa725c3ea67c844f8ee4072634884bb1beee  $origin/original.zip" | shasum -a 256 -c -
  ditto -x -k "$origin/original.zip" "$origin"
  base=$(find "$origin" -maxdepth 2 -type d -name '*.app' -print -quit)
  test -n "$base"
fi
base=$(cd "$base" && pwd -P)
baseline="$base/Contents/Resources/opencode-cli"
original="$base/Contents/MacOS/$(plutil -extract CFBundleExecutable raw -o - "$base/Contents/Info.plist")"
bundle="$root/dist/BloodCode.app/Contents"
gui="$bundle/MacOS/BloodCode"
server="$bundle/MacOS/bloodcode-server"
cli="$bundle/Helpers/bloodcode"
for path in "$baseline" "$original" "$server" "$gui" "$cli"; do test -x "$path" || { echo "Missing $path" >&2; exit 1; }; done
run=$(mktemp -d "$work/performance.XXXXXXXX")
result=$(mktemp -d "$root/dist/measurements.XXXXXXXX")
{
  sw_vers
  uname -m
  sysctl -n machdep.cpu.brand_string
  node --version
  "$baseline" --version
  "$server" --version
  "$cli" --version
} > "$result/versions.txt"
# Only aggregate samples leave the working directory. The temporary profiles
# contain service registrations, which must never be uploaded.
cd "$root/packages/server-rs"
node scripts/console-check.mjs "$server" "$cli" "$run/console"
node scripts/dispatch-check.mjs "$server" "$run/dispatch"
node scripts/benchmark.mjs "$baseline" - "$server" "$run/api" "$runs"
cp "$run/api"/{summary.json,samples.csv} "$result/"
node scripts/compare-terminal.mjs "$baseline" "$server" "$cli" "$run/terminal" "$runs"
cp "$run/terminal/terminal.csv" "$result/"
node scripts/compare-desktop.mjs "$original" "$baseline" "$gui" "$server" "$run/desktop" "$runs"
cp "$run/desktop/desktop.csv" "$result/"
node scripts/compare-report.mjs "$result" "macOS arm64"
echo "$result"
