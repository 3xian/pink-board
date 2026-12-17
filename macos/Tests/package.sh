#!/bin/sh
# Isolated release-artifact regression. Never opens an app or accesses Keychain.
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d "${TMPDIR:-/tmp}/pinkboard-package-test.XXXXXX")
repo="$work/fixture with spaces"
out="$repo/macos/dist"
app="$out/PinkBoard.app"
zip="$out/PinkBoard-$(uname -m).zip"
cleanup() {
    if [ -f "$zip" ]; then chflags nouchg "$zip"; fi
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
mkdir -p "$repo/macos/Sources" "$repo/assets"
cp package.sh Info.plist "$repo/macos/"
cp ../assets/pink-board-icon.svg ../assets/pink-board-dark.svg "$repo/assets/"
printf '%s\n' 'print("first fixture")' > "$repo/macos/Sources/main.swift"
build() { "$repo/macos/package.sh" >/dev/null; }
build

# Deliberately contaminate the *prior* local bundle. Neither entry may be signed.
printf '%s\n' protected > "$work/witness"
cp "$work/witness" "$app/Contents/Resources/obsolete.txt"
ln -s "$work/witness" "$app/Contents/Resources/obsolete-link"
printf '%s\n' 'print("clean replacement")' > "$repo/macos/Sources/main.swift"
build
ditto -x -k "$zip" "$work/extracted"
diff -qr "$app" "$work/extracted/PinkBoard.app"
codesign --verify --deep --strict "$work/extracted/PinkBoard.app"
test ! -e "$app/Contents/Resources/obsolete.txt"
test ! -L "$app/Contents/Resources/obsolete-link"
test "$(cat "$work/witness")" = protected

# Force the last rename to fail after a *different* app has been built and signed.
# The immutable flag belongs only to the temporary fixture and is cleared on exit.
ditto "$app" "$work/previous.app"
cp "$zip" "$work/previous.zip"
chflags uchg "$zip"
printf '%s\n' 'print("must not be published")' > "$repo/macos/Sources/main.swift"
if build 2>"$work/expected-error"; then
    echo "Expected the protected ZIP to reject replacement." >&2; exit 1
fi
grep -F 'PermissionError: [Errno 1]' "$work/expected-error" >/dev/null
cmp "$work/previous.zip" "$zip"
diff -qr "$work/previous.app" "$app"
codesign --verify --deep --strict "$app"
test -z "$(find "$out" -maxdepth 1 -name '.package.*' -print)"
echo "Package regression passed: stale content excluded and both prior outputs restored after failed promotion."
