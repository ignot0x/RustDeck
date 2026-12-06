# RustDeck

Rust + [GPUI](https://www.gpui.rs/) rewrite of [ConsoleDeck](https://github.com/ignot0x/ConsoleDeck): a physical
macro deck (Arduino, 9 buttons + rotary encoder) that controls media, apps, hotkeys, Discord, Home Assistant and audio
outputs on Windows.

## Features

- 9 configurable buttons, encoder = volume, encoder press = mute, media button = play/pause
- Profiles (create, rename, delete, switch) in the sidebar
- Actions: link, file/app (with optional "focus existing window"), hotkey, media keys, system mute,
  Discord mute/deafen/leave/join, Home Assistant (toggle/turn_on/turn_off), set/toggle audio output
- **Test** button in the editor runs an action without saving it
- Cards flash when the hardware button is pressed
- Tray icon, closes to tray, optional autostart (`--silent`), single instance
- Light/dark/system theme
- Imports an existing ConsoleDeck installation (`%LOCALAPPDATA%\ConsoleDeck`) on first start

## Build

Requires Rust ≥ 1.100 (GPUI Kit uses recently stabilised std APIs) and the MSVC toolchain.

```powershell
cargo run              # debug
cargo build --release  # target\release\rustdeck.exe (no console window)
cargo test
```

Installer (Inno Setup 6, `winget install JRSoftware.InnoSetup`):

```powershell
.\installer\build.ps1   # target\installer\RustDeck-Setup-<version>.exe
```

The installer is per-user (no admin), installs to `%LOCALAPPDATA%\Programs\RustDeck`, optionally enables autostart and
never touches the settings in `%APPDATA%\RustDeck`.

Flash `arduino/rustdeck/rustdeck.ino` with the Arduino IDE. The serial protocol is unchanged, so the old ConsoleDeck
sketch keeps working too.

## Data

`%APPDATA%\RustDeck\` – `profiles\*.json` (same format as ConsoleDeck), `settings.json`, `discord_auth.json`,
`ha_auth.json`. Secrets are encrypted with Windows DPAPI.

## Fixes compared to ConsoleDeck

| Area | ConsoleDeck | RustDeck |
|---|---|---|
| Volume encoder | Last counter kept across reconnects: after the Arduino reset the next turn sent dozens of volume steps; 16-bit counter overflow did the same | Fresh baseline per connection, wrap-aware, steps clamped |
| Serial handshake | Port closed after `WHO` and opened again → second Arduino reset, 2 s of presses lost | Handshake port is kept open |
| Serial scan | Probed every COM port incl. Bluetooth (can block for long) | Skips Bluetooth, probes known Arduino USB vendors first; detects unplugging |
| Every key press | Re-read the profile JSON from disk | Profile cached in memory, external edits picked up by a watcher |
| Hotkeys | `KEYEVENTF_EXTENDEDKEY` on every key; unknown key names silently dropped; US layout only | Extended flag only where needed, scan codes, layout-aware characters, validation in the editor |
| Focus window | `SetForegroundWindow` usually refused for background apps | Foreground-lock workaround, own window excluded, minimised windows restored |
| Programs | Started in ConsoleDeck's directory | Working directory = program folder |
| Audio switching | Tried three IIDs (one was the CLSID) + unsafe vtable hack | Correct `IPolicyConfig` IID; names also shown for unplugged devices |
| Discord | Client shared between watchdog/UI/presses without sync; dead connection only noticed on next press; press while disconnected dropped; RPC errors ignored | One worker thread owns the connection, liveness check, reconnect + retry, errors shown |
| Profiles | Names unvalidated (`a/b`, `CON` …), "created/renamed" toast even when it failed, corrupt JSON crashed the app | Validated names, real error messages, atomic writes, corrupt files backed up |
| Storage | Next to the exe, secrets in plain text | `%APPDATA%`, DPAPI-encrypted secrets |
| Editor | Saved anything (empty URL, invalid entity id, …) | Validation per action type |
| Dead code | Unused `SettingsViewModel`, mixed German/English messages | removed / consistent German UI |
| Firmware | Held button repeated every 500 ms, double presses swallowed | Edge-triggered with 25 ms debounce |
