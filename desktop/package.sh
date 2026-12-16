#!/bin/sh
# Create a local, ad-hoc signed app without installing it or adding login items.
set -eu
cd "$(dirname "$0")"
case "$#" in
    0) profile=debug ;;
    1) [ "$1" = "--release" ] || { echo "Usage: ./package.sh [--release]" >&2; exit 2; }; profile=release ;;
    *) echo "Usage: ./package.sh [--release]" >&2; exit 2 ;;
esac

cargo build --locked "$@"
target="${CARGO_TARGET_DIR:-target}/$profile"
app="$target/PinkBoard.app"
iconset="$target/PinkBoard.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$iconset"
sips -s format png ../assets/pink-board-icon.svg --out "$target/PinkBoard.png" >/dev/null
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$target/PinkBoard.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$target/PinkBoard.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/PinkBoard.icns"
install -m 755 "$target/pink-board-desktop" "$app/Contents/MacOS/Pink Board"
install -m 644 Info.plist "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
printf '%s\n' "$app"
