<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/pink-board-dark.svg">
  <img src="assets/pink-board.svg" width="48" height="48" alt="">
</picture>

# PinkBoard

A compact macOS task board with a Rust server for Linux. Agents POST their entire
latest task list; the server replaces the previous list and broadcasts it to
every connected app. Task lists stay in memory and are cleared when the server restarts.

<img src="assets/pinkboard-desktop.png" width="336" height="274" alt="PinkBoard for macOS with two sample tasks in progress and one completed.">

**Reporting from an agent?** See the [Agent Reporting API](docs/agent-api.md).

## Open the Mac app

1. With Rust via rustup and the Apple developer tools installed, run `(cd desktop && ./package.sh)` from the project root.
2. Open `desktop/target/debug/PinkBoard.app` and enter your **Server URL** and **Token** in **Settings**. The default URL is for a local server.
3. Click **Save & Connect**. The token is saved to macOS Keychain for that server only after the connection succeeds.

Click the gear or press **⌘,** to open **Settings** again. PinkBoard starts in the
bottom-right corner and stays above ordinary windows by default. Turn off
**Always on Top** to let other windows cover it. The preference applies
immediately and is remembered between launches.

## Run a local server

On macOS or Linux with Rust 1.89+, run from the project root:

```sh
export PINK_BOARD_TOKEN="$(openssl rand -hex 32)"  # Local test token
cargo run --locked --manifest-path server/Cargo.toml
```

Use `http://127.0.0.1:8787` and the same token in Settings and your agent. Stop the server with Ctrl+C.

## Host on Linux

```sh
cargo build --release --locked --manifest-path server/Cargo.toml
```

See the [example systemd unit](server/pink-board.service) for running the service unprivileged on loopback. Keep the token private and use HTTPS for access outside loopback.

## Verify

```sh
./scripts/smoke.sh
```

The smoke test uses loopback only. It checks whole-list replacement, concurrent clients, and an empty board after restart.

## License

[MIT](LICENSE) © 2026 Pink.
