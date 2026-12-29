# Ember

<img src="app/assets/icon.png" width="96" alt="Ember icon">

A Windows desktop remote for Amazon Fire TV / Firestick. It talks to the stick over ADB on your local network.

<p>
  <img src="docs/screenshot.png" width="360" alt="Ember full remote">
  <img src="docs/screenshot-mini.png" width="260" alt="Ember mini mode">
</p>

On the desktop — full remote and mini dock:

![Ember on the desktop](docs/desktop-ember-full.jpg)

![Ember mini dock on the desktop](docs/desktop-ember-mini.jpg)

## Build and run on Windows

1. Install [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools (MSVC).
2. Install [Android platform-tools](https://developer.android.com/tools/releases/platform-tools) so `adb.exe` is on PATH, or place `adb.exe` next to the app.
3. From this repo:

```powershell
cd app
cargo build --release
.\target\release\ember.exe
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

Verified with unit tests and against a real Fire TV on the local network (connection, keys, app launch, icon fetching, now playing).

## Known limitations

- **Prime Video cannot be a shortcut on Fire TV.** It has no standalone
  package; it is baked into the Fire OS launcher and its entry activity
  requires a signature-level permission ADB cannot hold. (On Android TV
  devices `com.amazon.amazonvideo` works as a normal shortcut.)
- **Settings** launches via activity
  `com.amazon.tv.launcher/.ui.SettingsActivity` with package
  `com.amazon.tv.settings.v2` (the package provides the icon).
- **Volume keys** only adjust the Fire TV's own audio stream. With
  speakers on HDMI-ARC/optical or an AVR, ADB volume has no effect.
- **Mini dock on mixed-DPI multi-monitor setups** (e.g. one display at
  100% scaling, another at 150%) may snap a few pixels off the true
  edge, since positions convert through a single scale factor.
  Same-scale monitors are exact.
- **Network discovery** scans only the subnet your PC is on, for hosts
  listening on ADB port 5555. A TV on another subnet/VLAN needs its IP
  entered manually.
- **Now playing** only shows apps that publish an Android media
  session in a Playing/Paused state; some players never publish one,
  so the strip can read idle while something is on screen.
- App icons are fetched from the device over ADB and cached in
  `ember-icons/` next to the config. To override one, drop a
  PNG named `<package>.png` in that folder (light artwork reads best on
  the dark tiles) and restart the app.

## Author

Built by **Eric Stevenson** ([@free-hat-00](https://github.com/free-hat-00)) — my first shipped project. Feedback and issues welcome.
