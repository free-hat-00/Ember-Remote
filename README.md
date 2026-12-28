# Firestick Remote

A Windows desktop remote for Amazon Fire TV / Firestick. It talks to the stick over ADB on your local network.

![Firestick Remote](docs/screenshot.png)

## Build and run on Windows

1. Install [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools (MSVC).
2. Install [Android platform-tools](https://developer.android.com/tools/releases/platform-tools) so `adb.exe` is on PATH, or place `adb.exe` next to the app.
3. From this repo:

```powershell
cd app
cargo build --release
.\target\release\firestick-remote.exe
```

The first launch looks for ADB, then you can connect with the Firestick address (`IP:5555`). Connection and pairing stay in a drawer once the stick is online.

## Use

- Click the on-screen remote, or use the keyboard: arrows, Enter, Esc, Home, Space, volume `=` / `-`, and Ctrl/Alt+1–8 for app shortcuts.
- **Apps** holds favorite and sideloaded tiles with their real icons, pulled from the Firestick over ADB and cached locally (hover a tile for its name). Edit to add, rename, reorder, or sync third-party packages from the device.
- **Ctrl+Shift+M** toggles mini mode: a small always-on-top remote that snaps to a screen edge, fades when the mouse leaves, collapses to a slim tab, and can sit as a horizontal bar on the top or bottom.
- **F1** shows the shortcut overlay. **Ctrl+Shift+V** pastes the clipboard to the TV.

## Extra tools

- Auto-reconnect and saved devices
- Now-playing strip (from `dumpsys media_session`)
- TV screenshot (`screencap`)
- Sleep timer (sends the Sleep key)
- Hold volume / D-pad to repeat

ADB work runs on a background thread so the window stays responsive.

## Notes

This project was verified with unit tests and a local UI build. Live Firestick control still needs a real device on the same network.
