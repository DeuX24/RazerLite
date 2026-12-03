# GearShelf Windows preview

One Windows executable, no .NET runtime or Windows service. The settings window
runs only when opened. The tray uses a native message loop and wakes every five
minutes, on resume, or on an explicit refresh. HID operations run in short-lived
worker processes of the same executable and time out without blocking the tray.

## Getting started

1. Download the Windows CI artifact and extract `GearShelf.exe`.
2. Run it to open Settings. Choose **Start tray now**, and optionally **Start
   tray at Windows sign-in**. Closing Settings does not quit the tray.
3. Right-click the tray icon for **Settings**, **Mouse DPI**, **Refresh
   headset**, **Open log folder**, or **Exit tray**.
4. To enable the DPI menu, use **Apply mouse** once. The legacy DeathAdder
   3.5G/Left-Hand presets are 450, 900, 1800 and 3500 DPI. Its report bundles DPI,
   rate and LEDs, so the shortcut resends the rate and LEDs last applied in this
   app. It does not read settings changed in Synapse or another app. A successful
   Windows HID write is not a hardware readback.
5. The tray supports the **original Cloud Flight** receiver only, not Flight S
   or Logitech. The icon is a voltage-based percentage estimate; charging is
   inferred. No percentage is shown when a valid reply is absent or charging is
   inferred. Close any other tray polling the same headset before testing.

New readings go to `%LOCALAPPDATA%\RazerLiteRust\cloud-flight.csv`. The app uses
a new log file and does not edit or migrate any existing battery tray history.
Windows startup uses its own per-user entry; it does not replace the legacy
app's startup entry or apply peripheral settings at sign-in. If you enabled
startup in the earlier Rust preview, toggle it off and back on in GearShelf
to point the existing startup entry at the renamed EXE.

The Razer packet layouts were ported from the [historical C# implementation](https://github.com/DeuX24/RazerLite/blob/256b970622b12ef04025fc017213829d40c0dccb/RazerProtocol.cs); that app is not built or distributed with GearShelf.
Cloud Flight wire details can be compared with the public
[HeadsetControl protocol implementation](https://github.com/Sapd/HeadsetControl/blob/master/lib/devices/hyperx_cloud_flight.hpp).
No source files or logs from the separate battery tray repository are included.

## Build and verification

```powershell
cargo test --locked --manifest-path rust/Cargo.toml
cargo build --release --locked --manifest-path rust/Cargo.toml
```

On Windows with the devices connected, test tray startup/deduplication, cursor
movement after each DPI change (and unchanged polling rate/LEDs), each keyboard
effect, headset off/on and CSV output, sleep/resume, and Explorer restart.
Measure idle CPU and private bytes with Settings closed and over at least one
scheduled sample. Legacy 3.5G writes may be rejected by Windows HID; do not
replace your mouse driver just to try this build.
