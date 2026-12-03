#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod host;
#[cfg(any(windows, test))]
mod protocol;

fn main() {
    #[cfg(windows)]
    app::run();
}
