# GearShelf

A small Windows settings app and system tray for the original HyperX Cloud
Flight, Razer DeathAdder 3.5G Left-Hand Edition, and BlackWidow Chroma V2.
GearShelf is written in Rust and ships as a single executable.

**[Download the Windows preview](https://github.com/DeuX24/RazerLite/releases/download/gearshelf-v0.1.0/GearShelf.exe)**.
No ZIP or installer. The preview has not yet been verified on physical devices.

- Open GearShelf to change mouse DPI, polling rate and LEDs, or keyboard lighting.
- Choose **Start tray now** to display and log the Cloud Flight battery.
- After applying mouse settings once, right-click the tray icon to switch DPI.
- Closing Settings leaves only the optional tray process running.

See the [user and build guide](rust/README.md) for supported devices, logging,
and hardware checks. [Windows builds](https://github.com/DeuX24/RazerLite/actions/workflows/rust-peripherals.yml)
also offer the unzipped EXE as an Actions artifact.
