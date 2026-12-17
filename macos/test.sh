#!/bin/sh
# Synthetic loopback requests and a temporary Keychain service; never opens the released board.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d "${TMPDIR:-/tmp}/pinkboard-native-tests.XXXXXX")
pid=''
cleanup() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP
mode=${1:-local}
case "$#:$mode" in
  0:local|1:--rust|1:--bundle) ;;
  *) echo "Usage: ./test.sh [--rust|--bundle]" >&2; exit 2 ;;
esac
if [ "$mode" = "--bundle" ]; then
  bundle="$PWD/dist/PinkBoard.app/Contents/MacOS/PinkBoard"
  test -x "$bundle" || { echo "Run ./package.sh from the repository root first." >&2; exit 2; }
else
  mkdir -p dist/test-cache
  export MACOSX_DEPLOYMENT_TARGET=12.0
  xcrun swiftc -swift-version 5 -O -module-cache-path "$PWD/dist/test-cache" \
    Sources/Protocol.swift Sources/SettingsStore.swift Sources/BoardModel.swift Tests/FeedTests.swift Tests/RustInterop.swift Tests/SettingsConcurrencyTests.swift -o "$work/FeedTests"
  if [ "$mode" = "--rust" ]; then
    cargo build --offline --locked --manifest-path ../server/Cargo.toml --target-dir "$PWD/dist/rust-tests"
    "$work/FeedTests" --rust "$PWD/dist/rust-tests/debug/pink-board-server"
    exit
  fi
fi
python3 Tests/server.py "$work/port" &
pid=$!
i=0
while [ ! -s "$work/port" ]; do
  i=$((i+1)); [ "$i" -lt 100 ] && kill -0 "$pid" || exit 1
  sleep .05
done
origin="http://127.0.0.1:$(cat "$work/port")"
if [ "$mode" = "--bundle" ]; then
  "$bundle" --smoke-loopback "$origin"
else
  "$work/FeedTests" "$origin"
fi
