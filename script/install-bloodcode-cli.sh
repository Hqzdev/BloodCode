#!/bin/bash
set -euo pipefail
app=${1:-/Applications/BloodCode.app}
bin=${2:-"$HOME/.local/bin"}
app=$(cd "$app" && pwd -P)
test -x "$app/Contents/Helpers/bloodcode" && test -x "$app/Contents/MacOS/bloodcode-server" || exit 1
mkdir -p "$bin"
target="$bin/bloodcode"
if [ -L "$target" ] && [ "$(readlink "$target")" = "$app/Contents/Helpers/bloodcode" ]; then
  "$target" --version
  exit
fi
if [ -e "$target" ] || [ -L "$target" ]; then echo "Already exists $target" >&2; exit 1; fi
ln -s "$app/Contents/Helpers/bloodcode" "$target"
"$target" --version
case ":$PATH:" in *":$bin:"*) ;; *) echo "Add $bin to PATH";; esac
