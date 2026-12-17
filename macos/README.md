# PinkBoard for macOS

SwiftUI renders the board in a floating AppKit panel. The client follows the
PinkBoard server's live task feed and does not publish tasks.

## Build

On macOS with Apple command-line tools, quit any running copy of PinkBoard and
run from the repository root:

```sh
./package.sh
open macos/dist/PinkBoard.app
```

The app and ZIP are in `macos/dist/`. The build targets macOS 12 or later on the
build machine's architecture. It is ad-hoc signed and not notarized.

Open **Settings** from the board or the menu bar. Use your server's HTTPS origin,
or `http://127.0.0.1:8787` for a server on the same Mac. **Save & Connect** stores
the token in Keychain only after receiving a valid snapshot. Drag the board's
header to move it. Show, hide or quit the board from the menu bar icon.

The app reads the previous macOS client's settings and looks up its token in
Keychain. After an ad-hoc build changes, macOS may ask you to allow Keychain
access or you may need to enter your token again.
Older `config.json` settings are read only if no saved server address exists.
Set `PINK_BOARD_URL` and `PINK_BOARD_TOKEN` for a temporary connection. Overrides
do not reuse a saved token or change saved settings.

## Test

```sh
# Synthetic UI only; no credentials or server are used.
open -n macos/dist/PinkBoard.app --args --demo

# Local streaming, reconnection and credential tests.
./macos/test.sh

# Verify the packaged app's loopback transport without opening settings.
./macos/test.sh --bundle

# Optional: test against the Rust server on loopback (cached Cargo dependencies).
./macos/test.sh --rust

# Window and layout checks in an active desktop session.
macos/dist/PinkBoard.app/Contents/MacOS/PinkBoard --smoke
```

Add `--png path/to/demo.png` to the smoke command to capture just its synthetic
board.
