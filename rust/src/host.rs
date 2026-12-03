use crate::protocol::{self, Battery, Mouse};
use hidapi::{DeviceInfo, HidApi};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
use windows_sys::Win32::System::Threading::CreateMutexW;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub struct Lease(HANDLE);
impl Lease {
    pub fn take(name: &str) -> io::Result<Option<Self>> {
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let lease = Self(handle);
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Ok(None);
        }
        Ok(Some(lease))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn appdata() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("RazerLiteRust"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Local AppData was not found"))
}

fn save(path: &Path, text: &str) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    std::fs::create_dir_all(
        path.parent()
            .ok_or_else(|| io::Error::other("No data directory"))?,
    )?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, text)?;
    let w = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe {
        MoveFileExW(
            w(&temp).as_ptr(),
            w(path).as_ptr(),
            MOVEFILE_REPLACE_EXISTING,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn saved_mouse() -> Option<Mouse> {
    let path = appdata().ok()?.join("mouse.txt");
    let text = std::fs::read_to_string(path).ok()?;
    mouse_from_args(
        &text
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
    )
}

fn bit(s: &str) -> Option<bool> {
    match s {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}
fn mouse_from_args(a: &[String]) -> Option<Mouse> {
    let [dpi, rate, scroll, logo] = a else {
        return None;
    };
    let m = Mouse {
        dpi: dpi.parse().ok()?,
        rate: rate.parse().ok()?,
        scroll: bit(scroll)?,
        logo: bit(logo)?,
    };
    protocol::mouse_report(m, 0).map(|_| m)
}
pub fn mouse_args(m: Mouse) -> Vec<String> {
    [m.dpi, m.rate, u16::from(m.scroll), u16::from(m.logo)]
        .map(|v| v.to_string())
        .into()
}

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn find<'a>(api: &'a HidApi, vendor: u16, products: &[u16]) -> Vec<&'a DeviceInfo> {
    api.device_list()
        .filter(|d| d.vendor_id() == vendor && products.contains(&d.product_id()))
        .collect()
}

fn write_mouse(m: Mouse) -> Result<()> {
    let api = HidApi::new().map_err(err)?;
    let devices = find(&api, 0x1532, &[0x0016]);
    let mut last = String::from("DeathAdder Left-Hand / 3.5G (1532:0016) not found.");
    for info in devices {
        match info.open_device(&api) {
            Ok(dev) => {
                for id in [0x10, 0] {
                    let report =
                        protocol::mouse_report(m, id).ok_or("Unsupported mouse setting")?;
                    match dev.send_feature_report(&report) {
                        Ok(()) => return Ok(()),
                        Err(e) => {
                            last =
                                format!("Windows HID did not accept the legacy mouse report: {e}")
                        }
                    }
                }
            }
            Err(e) => last = format!("Could not open the DeathAdder HID collection: {e}"),
        }
    }
    Err(last)
}

fn keyboard(effect: usize, brightness: u8, rgb: [u8; 3]) -> Result<String> {
    let api = HidApi::new().map_err(err)?;
    let mut devices = find(
        &api,
        0x1532,
        &[0x0221, 0x0203, 0x0209, 0x0216, 0x021A, 0x0214],
    );
    if devices.iter().any(|d| d.product_id() == 0x0221) {
        devices.retain(|d| d.product_id() == 0x0221);
    }
    devices.sort_by_key(|d| d.usage_page() < 0xff00);
    let (effect_report, brightness_report) =
        protocol::lighting(effect, brightness, rgb).ok_or("Unsupported lighting effect")?;
    let mut error = String::from("BlackWidow Chroma not found.");
    for info in devices {
        let send = || -> Result<()> {
            let dev = info.open_device(&api).map_err(err)?;
            dev.send_feature_report(&effect_report).map_err(err)?;
            if let Some(report) = brightness_report {
                dev.send_feature_report(&report).map_err(err)?;
            }
            Ok(())
        };
        match send() {
            Ok(()) => {
                let data = appdata().map_err(err)?;
                save(
                    &data.join("keyboard.txt"),
                    &format!(
                        "{effect} {brightness} {:02X}{:02X}{:02X}",
                        rgb[0], rgb[1], rgb[2]
                    ),
                )
                .map_err(|e| format!("Lighting sent, but saving it failed: {e}"))?;
                return Ok("BlackWidow lighting sent.".into());
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}

pub fn saved_keyboard() -> Option<(usize, u8, String)> {
    let path = appdata().ok()?.join("keyboard.txt");
    let text = std::fs::read_to_string(path).ok()?;
    let fields = text.split_whitespace().collect::<Vec<_>>();
    let [effect, brightness, rgb] = fields.as_slice() else {
        return None;
    };
    let effect = effect.parse::<usize>().ok()?;
    let brightness = brightness.parse::<u8>().ok()?;
    if effect >= protocol::EFFECTS.len()
        || brightness > 100
        || rgb.len() != 6
        || u32::from_str_radix(rgb, 16).is_err()
    {
        return None;
    }
    Some((effect, brightness, (*rgb).into()))
}

fn probe() -> Result<Option<Battery>> {
    let api = HidApi::new().map_err(err)?;
    for info in find(&api, 0x0951, &[0x16C4, 0x1723]) {
        if info.usage_page() != 0xFF53 || info.usage() != 0x0303 {
            continue;
        }
        let Ok(device) = info.open_device(&api) else {
            continue;
        };
        if !matches!(device.write(&protocol::FLIGHT_REQUEST), Ok(n) if n >= protocol::FLIGHT_REQUEST.len())
        {
            continue;
        }
        let until = Instant::now() + Duration::from_secs(2);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let mut input = [0; 64];
            let Ok(n) = device.read_timeout(&mut input, left.as_millis().max(1) as i32) else {
                break;
            };
            if n == 0 || n > input.len() {
                break;
            }
            if let Some(reading) = protocol::flight_reply(&input[..n]) {
                return Ok(Some(reading));
            }
        }
    }
    Ok(None)
}

pub fn worker(a: &[String]) -> Result<String> {
    let Some((action, rest)) = a.split_first() else {
        return Err("Missing operation".into());
    };
    let _lease = Lease::take("Local\\RazerLiteRust-HID")
        .map_err(err)?
        .ok_or("Another device query is in progress. Try again.")?;
    match action.as_str() {
        "probe" if rest.is_empty() => Ok(match probe()? {
            Some(Battery { mv, level }) => format!(
                "{mv} {}",
                level.map_or_else(|| "-".into(), |n| n.to_string())
            ),
            None => "unavailable".into(),
        }),
        "mouse" | "dpi" => {
            let m = if action == "dpi" {
                let [dpi] = rest else {
                    return Err("Missing DPI".into());
                };
                let saved = saved_mouse().ok_or("Set and apply your mouse polling rate and LEDs in Settings once before changing DPI here.")?;
                Mouse {
                    dpi: dpi.parse().map_err(err)?,
                    ..saved
                }
            } else {
                mouse_from_args(rest).ok_or("Invalid mouse settings")?
            };
            if protocol::mouse_report(m, 0).is_none() {
                return Err("Unsupported DPI".into());
            }
            write_mouse(m)?;
            let data = appdata().map_err(err)?;
            save(&data.join("mouse.txt"), &mouse_args(m).join(" "))
                .map_err(|e| format!("Mouse report sent, but saving failed: {e}"))?;
            Ok(format!("DeathAdder: {} DPI sent.", m.dpi))
        }
        "keyboard" => {
            let [effect, brightness, rgb] = rest else {
                return Err("Missing lighting settings".into());
            };
            let brightness = brightness.parse::<u8>().map_err(err)?;
            if brightness > 100 || rgb.len() != 6 {
                return Err("Use brightness 0–100 and six hex digits.".into());
            }
            let rgb = u32::from_str_radix(rgb, 16).map_err(err)?.to_be_bytes();
            keyboard(
                effect.parse().map_err(err)?,
                brightness,
                [rgb[1], rgb[2], rgb[3]],
            )
        }
        _ => Err("Invalid operation".into()),
    }
}

pub fn run_worker(a: &[String]) -> Result<String> {
    let mut child = Command::new(std::env::current_exe().map_err(err)?)
        .arg("--device-worker")
        .args(a)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(err)?;
    let deadline = Instant::now() + Duration::from_secs(7);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The Windows device operation timed out.".into());
            }
        }
    }
    let out = child.wait_with_output().map_err(err)?;
    let line = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !line.is_empty() {
        Ok(line)
    } else if line.is_empty() {
        Err("The device worker did not return a result.".into())
    } else {
        Err(line)
    }
}

pub fn sample() -> Result<String> {
    let result = run_worker(&["probe".into()]);
    let (state, mv, level) = match &result {
        Ok(v) if v == "unavailable" => ("unavailable", "", ""),
        Ok(v) => {
            let (mv, level) = v.split_once(' ').ok_or("Invalid battery reading")?;
            if level == "-" {
                ("charging_inferred", mv, "")
            } else {
                ("estimated", mv, level)
            }
        }
        Err(_) => ("query_failed", "", ""),
    };
    let path = appdata().map_err(err)?;
    std::fs::create_dir_all(&path).map_err(err)?;
    let mut csv = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path.join("cloud-flight.csv"))
        .map_err(err)?;
    if csv.metadata().map_err(err)?.len() == 0 {
        writeln!(csv, "timestamp_unix_ms,voltage_mv,percentage,status").map_err(err)?;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(err)?;
    writeln!(csv, "{},{mv},{level},{state}", now.as_millis()).map_err(err)?;
    result.as_ref().map_err(Clone::clone).map(|_| match state {
        "estimated" => format!("Cloud Flight: {level}% estimated"),
        "charging_inferred" => "Cloud Flight: charging inferred".into(),
        _ => "Cloud Flight: no reply".into(),
    })
}

pub fn open_logs() -> Result<()> {
    let path = appdata().map_err(err)?;
    std::fs::create_dir_all(&path).map_err(err)?;
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map_err(err)?;
    Ok(())
}

pub fn launch_mode(mode: &str) -> Result<()> {
    Command::new(std::env::current_exe().map_err(err)?)
        .arg(mode)
        .spawn()
        .map_err(err)?;
    Ok(())
}

pub fn launch_mode_with_text(text: &str, failed: bool) -> Result<()> {
    Command::new(std::env::current_exe().map_err(err)?)
        .args(["--feedback", if failed { "1" } else { "0" }, text])
        .spawn()
        .map_err(err)?;
    Ok(())
}

const RUN: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "RazerLiteRustTray";
fn reg() -> Command {
    let mut cmd = Command::new("reg.exe");
    cmd.creation_flags(0x08000000);
    cmd
}
pub fn starts_with_windows() -> bool {
    reg()
        .args(["query", RUN, "/v", RUN_VALUE])
        .output()
        .is_ok_and(|o| o.status.success())
}
pub fn set_startup(on: bool) -> Result<()> {
    let mut cmd = reg();
    if on {
        let path = std::env::current_exe().map_err(err)?;
        let value = format!("\"{}\" --tray", path.display());
        cmd.args([
            "add", RUN, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &value, "/f",
        ]);
    } else {
        if !starts_with_windows() {
            return Ok(());
        }
        cmd.args(["delete", RUN, "/v", RUN_VALUE, "/f"]);
    }
    let output = cmd.output().map_err(err)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Couldn't update Windows startup: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
