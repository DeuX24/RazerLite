# GearShelf engineering guide

- GearShelf is the sole maintained app. The Rust crate is in `rust/`.
  The former C# app is in Git history, not part of the current build.
- Work directly on `main` for this repository. Do not force-push, publish a
  release without authorization, or change the separate battery tray project.
- Distribute one Windows EXE. The settings window is on demand; the tray and
  short-lived HID worker are separate modes of that same executable. No .NET
  runtime, installer, or Windows service.
- Keep tray idle overhead low, poll only the original Cloud Flight, and keep
  device queries off the UI thread. Do not import or alter other apps' logs.
- The legacy DeathAdder packet combines DPI, polling rate and LEDs. A tray DPI
  change resends the last settings applied in GearShelf; it is not a full
  hardware readback and does not preserve settings written by other software.
- Run `cargo test --locked --manifest-path rust/Cargo.toml` and the Windows
  build. The Windows workflow runs on qualifying pushes to `main` and uses
  `actions/upload-artifact@v7` with `archive: false` for `GearShelf.exe`.
- See [the build guide](rust/README.md) for hardware verification. The
  [historical protocol notes](https://github.com/DeuX24/RazerLite/blob/256b970622b12ef04025fc017213829d40c0dccb/DOCUMENTATION.md)
  are reference only; do not install or replace drivers as part of testing.
