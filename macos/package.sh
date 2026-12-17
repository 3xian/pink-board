#!/bin/sh
# Build and archive the native macOS app without installing or launching it.
set -eu
cd "$(dirname "$0")"
out="$PWD/dist"
arch=$(uname -m)
archive="PinkBoard-$arch.zip"
[ ! -L "$out" ] || { echo "Refusing a symlinked dist directory." >&2; exit 1; }
mkdir -p "$out"
stage=$(mktemp -d "$out/.package.XXXXXX")
published=0
cleanup() {
    if [ "$published" = 0 ] && [ -d "$stage/previous.app" ]; then
        echo "Previous app preserved in $stage/previous.app" >&2
    else
        rm -rf "$stage"
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT QUIT TERM

app="$stage/bundle/PinkBoard.app"
resources="$app/Contents/Resources"
iconset="$stage/PinkBoard.iconset"
mkdir -p "$stage/cache" "$app/Contents/MacOS" "$resources" "$iconset" "$stage/roundtrip"
xcrun swiftc -swift-version 5 -Osize -whole-module-optimization \
    -target "$arch-apple-macos12.0" -module-cache-path "$stage/cache" \
    -module-name PinkBoard Sources/*.swift -o "$app/Contents/MacOS/PinkBoard"
/usr/bin/strip -x "$app/Contents/MacOS/PinkBoard"
install -m 644 Info.plist "$app/Contents/Info.plist"
sips -s format png ../assets/pink-board-icon.svg --out "$stage/icon.png" >/dev/null
sips -s format png ../assets/pink-board-dark.svg --out "$resources/BrandMark.png" >/dev/null
for px in 16 32 128 256 512; do
    doubled=$((px * 2))
    sips -z "$px" "$px" "$stage/icon.png" --out "$iconset/icon_${px}x${px}.png" >/dev/null
    sips -z "$doubled" "$doubled" "$stage/icon.png" --out "$iconset/icon_${px}x${px}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/PinkBoard.icns"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent --norsrc "$app" "$stage/$archive"
unzip -tq "$stage/$archive" >/dev/null
ditto -x -k "$stage/$archive" "$stage/roundtrip"
codesign --verify --deep --strict "$stage/roundtrip/PinkBoard.app"
diff -qr "$stage/bundle" "$stage/roundtrip"

# Finish the short commit even if the invoking shell is interrupted.
trap '' HUP INT QUIT TERM
# Serialize promotion only. The old ZIP remains in place until the final rename.
python3 - "$stage" "$archive" <<'PY'
import fcntl
import os
from pathlib import Path
import sys

stage = Path(sys.argv[1])
out = stage.parent
archive = sys.argv[2]
lock = os.open(out, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
fcntl.flock(lock, fcntl.LOCK_EX)
app, zip_path = out / "PinkBoard.app", out / archive
if (app.is_symlink() or (app.exists() and not app.is_dir()) or
        zip_path.is_symlink() or (zip_path.exists() and not zip_path.is_file())):
    sys.exit("Refusing an unexpected package output path.")
fresh, previous = stage / "bundle" / app.name, stage / "previous.app"
if app.exists():
    app.rename(previous)
try:
    fresh.rename(app)
    try:
        (stage / archive).replace(zip_path)
    except OSError:
        app.rename(fresh)
        raise
except OSError:
    if previous.exists() and not app.exists():
        previous.rename(app)
    raise
PY
published=1
printf '%s\n%s\n' "$out/PinkBoard.app" "$out/$archive"
