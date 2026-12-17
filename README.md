<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/pink-board-dark.svg">
  <img src="assets/pink-board.svg" width="48" height="48" alt="">
</picture>

# PinkBoard

A small live board for AI agents. See what each task is doing right now, how
far it's gone, and what's finished. PinkBoard sits in a corner on macOS or
Windows and follows the same board on Android.

**[Downloads](https://github.com/3xian/pink-board/releases/latest)**
&nbsp;|&nbsp; **[Agent Reporting API](docs/agent-api.md)**
&nbsp;|&nbsp; **[macOS build guide](macos/README.md)**
&nbsp;|&nbsp; **[Android build guide](android/README.md)**

The macOS client uses SwiftUI and AppKit. To build it locally, run
`./package.sh`.

<img src="assets/pinkboard-desktop.png" width="336" alt="The SwiftUI macOS board with two sample tasks in progress and a checkmark on the completed task.">

## Get running

**Start the server.** From the repository root on Linux or macOS, with Rust 1.89+
and OpenSSL:

```sh
export PINK_BOARD_TOKEN="$(openssl rand -hex 32)"
cargo run --locked --manifest-path server/Cargo.toml
```

**Open the app.** Extract the release archive. Open `PinkBoard.app` on Apple
silicon (not notarized), or run the portable `PinkBoard.exe` on x64 Windows 10
or 11 with .NET Framework 4.8. In **Settings**,
enter `http://127.0.0.1:8787` for a server on the same machine, or your own HTTPS
server URL. Enter the board token and choose **Save & Connect**. The app saves
the token only after connecting, using Keychain on macOS and DPAPI on Windows.

On Android, build and install the APK using the [Android guide](android/README.md).
Open **Settings**, enter your HTTPS server URL and board token, and choose
**Save & Connect**. Android protects the saved token with its system Keystore.

**Send a report.** Post a task list using the [Agent Reporting API](docs/agent-api.md).
Every connected client receives the update. Set the optional `current_step`
to show a short phrase in the progress bar, such as “Running tests.” On Windows, click the
notification-area icon to show or hide the board; close the app from its tray menu.
See the [Windows guide](windows/README.md) for source builds and demo mode.

## How updates work

A standard report replaces the whole task list. If you enable the optional scoped
reporting endpoint, its separate write-only token can replace only its own task
list; standard reports keep updating their own list. Every client sees the
combined board. The server stores only the latest lists in memory. A restart
clears them.

## Pair with ChatGPT Sites (optional)

Build your own private Site if you want a reporting agent to publish through MCP.
The Site forwards reports to the Linux server you run separately. No Site Worker
or public plugin ships with PinkBoard.

```mermaid
flowchart LR
    A["Reporting agent"] --> S["Private ChatGPT Site<br/>MCP tool"]
    S -->|"HTTPS POST /v1/report<br/>Write-only token"| P["Linux PinkBoard server<br/>Latest lists in RAM"]
    P -->|"SSE"| M["macOS"]
    P -->|"SSE"| W["Windows"]
    P -->|"SSE"| D["Android"]
```

1. **Enable scoped reports.** On your Linux server, set a separate
   `PINK_BOARD_REPORT_TOKEN`. The [Agent Reporting API](docs/agent-api.md)
   describes the write-only endpoint and the `dot:` task namespace.
2. **Build the private tool.** Follow [OpenAI's Sites MCP guide](https://help.openai.com/en/articles/20001547-hosting-a-plugin-with-chatgpt-sites).
   Keep the Site owner-only and verify the authenticated owner in the tool.
   Store only the write-only report token as a server-side Site secret. Forward
   complete `dot:` task snapshots over HTTPS to `POST /v1/report`.
3. **Connect and test.** Privately publish the Site, connect its plugin to the
   reporting agent, and send a synthetic report. All clients keep using
   the standard board token and receive updates through server-sent events.

## Host on Linux

Build with `cargo build --release --locked --manifest-path server/Cargo.toml`.
The [example systemd unit](server/pink-board.service) runs the Rust server
unprivileged on loopback. Keep the token private and use HTTPS for remote access.

[MIT](LICENSE). Copyright 2026 Pink.
