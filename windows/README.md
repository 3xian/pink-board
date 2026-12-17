# PinkBoard for Windows

A small native Windows client for the same PinkBoard server as the Mac app.
The board starts at the bottom right and stays on top by default. PinkBoard
lives in the Windows notification area (system tray), not on the taskbar.
Click its tray icon to show or hide the board; if it is not visible, look
under the tray's overflow arrow. Closing the board hides it without
disconnecting. Right-click the tray icon and choose **Quit PinkBoard** to exit.

The progress bar shows the optional current step beside the percentage.
Hover over a long step for the full text. The moving highlight respects
Windows animation settings and pauses while the board is hidden.

## Build and run

On x64 Windows 10 or 11 with .NET Framework 4.8, run from this directory:

```powershell
.\build.ps1
.\dist\PinkBoard.exe
```

Open **Settings** (the gear or **Ctrl+,**), enter your PinkBoard HTTPS server
URL and board token, and choose **Save & Connect**. HTTP is accepted only for
loopback testing. Windows protects the token for your user account with DPAPI;
the app saves it only after it receives a valid snapshot. Toggle **Always on
Top** in Settings. No server changes or separate Windows service are required.

## Verify or preview

```powershell
.\build.ps1 -Test
.\dist\PinkBoard.exe --demo
```

Tests cover URL restrictions, the authenticated event stream, snapshot
replacement, and native window/tray behavior using synthetic data. Demo mode does not
contact a server or save settings.
