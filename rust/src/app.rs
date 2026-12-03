use crate::{host, protocol};
use host::wide;
use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TRAY_MSG: u32 = WM_APP + 1;
const DONE: u32 = WM_APP + 2;
const INTERVAL: u32 = 300_000;
const TIMER: usize = 1;
const ID_SETTINGS: usize = 100;
const ID_LOGS: usize = 101;
const ID_SAMPLE: usize = 102;
const ID_QUIT: usize = 103;
const ID_DPI: usize = 200;
const ID_MOUSE: usize = 301;
const ID_KBD: usize = 302;
const ID_TRAY_START: usize = 303;
const ID_STARTUP: usize = 304;
const DPI: usize = 401;
const RATE: usize = 402;
const SCROLL: usize = 403;
const LOGO: usize = 404;
const EFFECT: usize = 405;
const BRIGHT: usize = 406;
const RGB: usize = 407;
const STATUS: usize = 408;
const EDIT_LIMIT_TEXT: u32 = 0x00C5; // Win32 EM_SETLIMITTEXT

enum Task {
    Sample,
    Change(Vec<String>),
    Startup(bool),
}

struct State {
    tray: bool,
    busy: bool,
    reply: Arc<Mutex<Option<(bool, Result<String, String>)>>>,
    battery: String,
    icon: HICON,
    taskbar_created: u32,
}

pub fn run() {
    let a: Vec<_> = std::env::args().skip(1).collect();
    if a.first().map(String::as_str) == Some("--device-worker") {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(8));
            // Also stop if the app hosting the query was closed before its own timeout.
            unsafe {
                windows_sys::Win32::System::Threading::TerminateProcess(
                    windows_sys::Win32::System::Threading::GetCurrentProcess(),
                    124,
                );
            }
        });
        match host::worker(&a[1..]) {
            Ok(v) => println!("{v}"),
            Err(e) => {
                println!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let [mode, failed, message] = a.as_slice() {
        if mode == "--feedback" {
            unsafe {
                dialog(null_mut(), message, failed == "1");
            }
            return;
        }
    }
    let tray = a.first().map(String::as_str) == Some("--tray");
    unsafe {
        let _lease = if tray {
            match host::Lease::take("Local\\RazerLiteRust-Tray") {
                Ok(Some(lock)) => Some(lock),
                Ok(None) => return,
                Err(e) => {
                    dialog(null_mut(), &e.to_string(), true);
                    return;
                }
            }
        } else {
            None
        };
        the_window(tray);
    }
}

unsafe fn the_window(tray: bool) {
    // Let Windows scale this fixed-size layout on high-DPI displays.
    let h = GetModuleHandleW(null());
    let name = wide("RazerLiteRustWindow");
    let title = wide("GearShelf | Peripheral settings");
    let mut class = WNDCLASSW::default();
    class.hInstance = h;
    class.lpszClassName = name.as_ptr();
    class.lpfnWndProc = Some(proc);
    class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    class.hbrBackground = (windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW + 1) as _;
    if RegisterClassW(&class) == 0 {
        return;
    }
    let style = if tray {
        WS_POPUP
    } else {
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
    };
    let hwnd = CreateWindowExW(
        if tray { WS_EX_TOOLWINDOW } else { 0 },
        name.as_ptr(),
        title.as_ptr(),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        525,
        427,
        null_mut(),
        null_mut(),
        h,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    let state = Box::new(RefCell::new(State {
        tray,
        busy: false,
        reply: Arc::new(Mutex::new(None)),
        battery: "Cloud Flight: checking…".into(),
        icon: null_mut(),
        taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
    }));
    SetWindowLongPtrW(
        hwnd,
        GWLP_USERDATA,
        (&*state as *const RefCell<State>) as isize,
    );
    if tray {
        refresh_icon(hwnd, &mut state.borrow_mut(), true);
        SetTimer(hwnd, TIMER, INTERVAL, None);
        start(hwnd, &mut state.borrow_mut(), Task::Sample);
    } else {
        controls(hwnd);
        ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    let mut message = MSG::default();
    while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
        if !tray && IsDialogMessageW(hwnd, &mut message) != 0 {
            continue;
        }
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let user = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<State>;
    let Some(state) = user.as_ref() else {
        return DefWindowProcW(hwnd, message, w, l);
    };
    // TrackPopupMenu pumps messages itself. Drop all state borrows before entering it.
    if message == TRAY_MSG && matches!(l as u32, WM_RBUTTONUP | WM_CONTEXTMENU) {
        let snapshot = state
            .try_borrow()
            .ok()
            .filter(|s| s.tray)
            .map(|s| (s.battery.clone(), s.busy));
        if let Some((battery, busy)) = snapshot {
            let chosen = menu(hwnd, &battery, busy);
            if chosen != 0 {
                PostMessageW(hwnd, WM_COMMAND, chosen, 0);
            }
        }
        return 0;
    }
    let Ok(mut borrowed) = state.try_borrow_mut() else {
        return DefWindowProcW(hwnd, message, w, l);
    };
    let s = &mut *borrowed;
    if s.tray && s.taskbar_created != 0 && message == s.taskbar_created {
        refresh_icon(hwnd, s, true);
        return 0;
    }
    match message {
        WM_COMMAND => {
            command(hwnd, s, w & 0xFFFF);
            0
        }
        WM_TIMER if s.tray && w == TIMER => {
            start(hwnd, s, Task::Sample);
            0
        }
        WM_POWERBROADCAST if s.tray && w == 0x12 => {
            KillTimer(hwnd, TIMER);
            SetTimer(hwnd, TIMER, INTERVAL, None);
            start(hwnd, s, Task::Sample);
            1
        }
        TRAY_MSG if s.tray => {
            if l as u32 == WM_LBUTTONDBLCLK {
                command(hwnd, s, ID_SETTINGS);
            }
            0
        }
        DONE => {
            s.busy = false;
            let response = s.reply.lock().ok().and_then(|mut slot| slot.take());
            if let Some((sample, result)) = response {
                if sample {
                    s.battery = result.unwrap_or_else(|e| format!("Cloud Flight: {e}"));
                    refresh_icon(hwnd, s, false);
                } else {
                    if s.tray {
                        if let Err(error) = result {
                            // A separate short-lived dialog leaves the tray responsive.
                            let _ = host::launch_mode_with_text(&error, true);
                        }
                    } else {
                        if result.is_err() {
                            set_checked(hwnd, ID_STARTUP, host::starts_with_windows());
                        }
                        set_text(hwnd, STATUS, &result.unwrap_or_else(|e| e));
                    }
                }
            }
            0
        }
        WM_DESTROY => {
            if s.tray {
                KillTimer(hwnd, TIMER);
                let mut n = tray_data(hwnd);
                Shell_NotifyIconW(NIM_DELETE, &mut n);
                if !s.icon.is_null() {
                    DestroyIcon(s.icon);
                }
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}

unsafe fn command(hwnd: HWND, s: &mut State, id: usize) {
    match id {
        ID_QUIT => {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        ID_LOGS => {
            let _ = host::open_logs();
        }
        ID_SETTINGS => {
            let _ = host::launch_mode("--settings");
        }
        ID_SAMPLE => start(hwnd, s, Task::Sample),
        ID_DPI..=203 => {
            let dpi = protocol::DPIS[id - ID_DPI];
            start(hwnd, s, Task::Change(vec!["dpi".into(), dpi.to_string()]));
        }
        ID_TRAY_START => match host::launch_mode("--tray") {
            Ok(()) => set_text(
                hwnd,
                STATUS,
                "Tray started. Look for its icon near the taskbar clock.",
            ),
            Err(e) => set_text(hwnd, STATUS, &e),
        },
        ID_STARTUP => {
            let target = checked(hwnd, ID_STARTUP);
            if s.busy {
                set_checked(hwnd, ID_STARTUP, !target);
            } else {
                start(hwnd, s, Task::Startup(target));
            }
        }
        ID_MOUSE => {
            let dpi = selection(hwnd, DPI)
                .and_then(|i| protocol::DPIS.get(i))
                .copied();
            let rate = selection(hwnd, RATE)
                .and_then(|i| protocol::RATES.get(i))
                .copied();
            if let (Some(dpi), Some(rate)) = (dpi, rate) {
                let mut a = vec!["mouse".into()];
                a.extend(host::mouse_args(protocol::Mouse {
                    dpi,
                    rate,
                    scroll: checked(hwnd, SCROLL),
                    logo: checked(hwnd, LOGO),
                }));
                start(hwnd, s, Task::Change(a));
            }
        }
        ID_KBD => {
            if let Some(effect) = selection(hwnd, EFFECT) {
                start(
                    hwnd,
                    s,
                    Task::Change(vec![
                        "keyboard".into(),
                        effect.to_string(),
                        control_text(hwnd, BRIGHT),
                        control_text(hwnd, RGB),
                    ]),
                );
            }
        }
        _ => {}
    }
}

unsafe fn start(hwnd: HWND, s: &mut State, task: Task) {
    if s.busy {
        if !s.tray {
            set_text(hwnd, STATUS, "One operation at a time. Please wait.");
        }
        return;
    }
    if !s.tray {
        set_text(hwnd, STATUS, "Working…");
    }
    s.busy = true;
    let reply = s.reply.clone();
    let hwnd_num = hwnd as usize;
    std::thread::spawn(move || {
        let sample = matches!(task, Task::Sample);
        let result = match task {
            Task::Sample => host::sample(),
            Task::Change(a) => host::run_worker(&a),
            Task::Startup(on) => host::set_startup(on).map(|_| {
                if on {
                    "Tray will start at Windows sign-in.".to_owned()
                } else {
                    "Tray will not start at Windows sign-in.".to_owned()
                }
            }),
        };
        if let Ok(mut slot) = reply.lock() {
            *slot = Some((sample, result));
        }
        PostMessageW(hwnd_num as HWND, DONE, 0, 0);
    });
}

unsafe fn dialog(hwnd: HWND, msg: &str, failed: bool) {
    MessageBoxW(
        hwnd,
        wide(msg).as_ptr(),
        wide("GearShelf").as_ptr(),
        MB_OK
            | if failed {
                MB_ICONWARNING
            } else {
                MB_ICONINFORMATION
            },
    );
}

unsafe fn menu(hwnd: HWND, battery: &str, busy: bool) -> usize {
    let root = CreatePopupMenu();
    if root.is_null() {
        return 0;
    }
    let dpi = CreatePopupMenu();
    AppendMenuW(root, MF_GRAYED, 1, wide(battery).as_ptr());
    AppendMenuW(root, MF_SEPARATOR, 0, null());
    let saved = host::saved_mouse();
    if !dpi.is_null() {
        for (i, n) in protocol::DPIS.iter().enumerate() {
            let flags = match saved {
                Some(m) if m.dpi == *n => MF_CHECKED,
                _ => 0,
            } | if busy || saved.is_none() {
                MF_GRAYED
            } else {
                0
            };
            AppendMenuW(dpi, flags, ID_DPI + i, wide(&format!("{n} DPI")).as_ptr());
        }
        AppendMenuW(
            root,
            MF_POPUP,
            dpi as usize,
            wide("Mouse DPI (DeathAdder)").as_ptr(),
        );
    }
    if saved.is_none() {
        AppendMenuW(
            root,
            MF_GRAYED,
            2,
            wide("Apply mouse settings once to enable DPI switching").as_ptr(),
        );
    }
    for (id, label) in [
        (ID_SETTINGS, "Settings…"),
        (ID_SAMPLE, "Refresh headset"),
        (ID_LOGS, "Open log folder"),
        (ID_QUIT, "Exit tray"),
    ] {
        AppendMenuW(
            root,
            if busy && id == ID_SAMPLE {
                MF_GRAYED
            } else {
                0
            },
            id,
            wide(label).as_ptr(),
        );
    }
    let mut p = POINT::default();
    GetCursorPos(&mut p);
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(
        root,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        p.x,
        p.y,
        0,
        hwnd,
        null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(root);
    id as usize
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW::default();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data
}

unsafe fn refresh_icon(hwnd: HWND, s: &mut State, add: bool) {
    let mut n = tray_data(hwnd);
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    n.uCallbackMessage = TRAY_MSG;
    let level = s
        .battery
        .split_once(": ")
        .and_then(|(_, v)| v.split_once('%'))
        .and_then(|(v, _)| v.parse::<u8>().ok())
        .filter(|v| *v <= 100);
    let new_icon = number_icon(level);
    n.hIcon = if new_icon.is_null() {
        LoadIconW(null_mut(), IDI_APPLICATION)
    } else {
        new_icon
    };
    let tooltip = format!("GearShelf · {}", s.battery);
    for (out, ch) in n.szTip.iter_mut().take(127).zip(tooltip.encode_utf16()) {
        *out = ch;
    }
    let operation = if add { NIM_ADD } else { NIM_MODIFY };
    let ok = Shell_NotifyIconW(operation, &mut n);
    if ok != 0 {
        if !s.icon.is_null() {
            DestroyIcon(s.icon);
        }
        s.icon = new_icon;
    } else if !new_icon.is_null() {
        DestroyIcon(new_icon);
    }
}

unsafe fn number_icon(level: Option<u8>) -> HICON {
    const DIGITS: [[u8; 5]; 11] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
        [0, 0, 7, 0, 0],
    ];
    let mut rgba = [0u8; 16 * 16 * 4];
    let mut mask = [0xffu8; 16 * 2];
    let label = level.map_or_else(|| "-".to_owned(), |v| v.to_string());
    let scale = if label.len() > 2 { 1 } else { 2 };
    let x0 = (16 - (label.len() * 4 - 1) * scale) / 2;
    let y0 = (16 - 5 * scale) / 2;
    for (i, d) in label.bytes().enumerate() {
        let digit = if d == b'-' { 10 } else { (d - b'0') as usize };
        for y in 0..5 * scale {
            for x in 0..3 * scale {
                if DIGITS[digit][y / scale] & (4 >> (x / scale)) != 0 {
                    let yy = 15 - (y0 + y);
                    let xx = x0 + i * 4 * scale + x;
                    mask[yy * 2 + xx / 8] &= !(0x80 >> (xx % 8));
                    let index = (yy * 16 + xx) * 4;
                    rgba[index..index + 4].copy_from_slice(&[0x76, 0xe9, 0x58, 0xff]);
                }
            }
        }
    }
    CreateIcon(
        GetModuleHandleW(null()),
        16,
        16,
        1,
        32,
        mask.as_ptr(),
        rgba.as_ptr(),
    )
}

unsafe fn controls(hwnd: HWND) {
    let m = host::saved_mouse().unwrap_or_default();
    let (effect, brightness, rgb) = host::saved_keyboard().unwrap_or((0, 80, "00E65B".to_owned()));
    label(hwnd, "DeathAdder 3.5G / Left-Hand", 18, 12, 400);
    label(hwnd, "DPI", 18, 45, 80);
    label(hwnd, "Polling rate", 155, 45, 120);
    combo(
        hwnd,
        DPI,
        18,
        68,
        120,
        &["450 DPI", "900 DPI", "1800 DPI", "3500 DPI"],
        protocol::DPIS.iter().position(|v| *v == m.dpi).unwrap_or(2),
    );
    combo(
        hwnd,
        RATE,
        155,
        68,
        120,
        &["125 Hz", "500 Hz", "1000 Hz"],
        protocol::RATES
            .iter()
            .position(|v| *v == m.rate)
            .unwrap_or(2),
    );
    checkbox(hwnd, "Scroll LED", SCROLL, 290, 51, 100, m.scroll);
    checkbox(hwnd, "Logo LED", LOGO, 390, 51, 100, m.logo);
    button(hwnd, "Apply mouse", ID_MOUSE, 290, 79, 190);
    label(hwnd, "BlackWidow Chroma", 18, 125, 400);
    label(hwnd, "Effect", 18, 154, 95);
    label(hwnd, "Brightness (%)", 155, 154, 120);
    label(hwnd, "Hex RGB", 290, 154, 95);
    combo(hwnd, EFFECT, 18, 177, 120, &protocol::EFFECTS, effect);
    edit(hwnd, BRIGHT, 155, 177, 120, &brightness.to_string());
    edit(hwnd, RGB, 290, 177, 100, &rgb);
    button(hwnd, "Apply lighting", ID_KBD, 290, 210, 190);
    label(hwnd, "Cloud Flight battery tray", 18, 252, 400);
    checkbox(
        hwnd,
        "Start tray at Windows sign-in",
        ID_STARTUP,
        18,
        279,
        235,
        host::starts_with_windows(),
    );
    button(hwnd, "Start tray now", ID_TRAY_START, 290, 276, 190);
    button(hwnd, "Open log folder", ID_LOGS, 290, 311, 190);
    control(
        hwnd,
        "STATIC",
        "Ready. Tray monitoring runs independently.",
        0,
        STATUS,
        18,
        353,
        470,
        32,
    );
}

unsafe fn control(
    h: HWND,
    class: &str,
    text: &str,
    style: u32,
    id: usize,
    x: i32,
    y: i32,
    w: i32,
    height: i32,
) -> HWND {
    let c = CreateWindowExW(
        0,
        wide(class).as_ptr(),
        wide(text).as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        height,
        h,
        id as _,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(c, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 1);
    c
}
unsafe fn label(h: HWND, text: &str, x: i32, y: i32, w: i32) {
    control(h, "STATIC", text, 0, 0, x, y, w, 20);
}
unsafe fn button(h: HWND, text: &str, id: usize, x: i32, y: i32, w: i32) {
    control(
        h,
        "BUTTON",
        text,
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        id,
        x,
        y,
        w,
        27,
    );
}
unsafe fn checkbox(h: HWND, text: &str, id: usize, x: i32, y: i32, w: i32, value: bool) {
    control(
        h,
        "BUTTON",
        text,
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        id,
        x,
        y,
        w,
        25,
    );
    set_checked(h, id, value);
}
unsafe fn combo(h: HWND, id: usize, x: i32, y: i32, w: i32, items: &[&str], selected: usize) {
    let c = control(
        h,
        "COMBOBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        id,
        x,
        y,
        w,
        190,
    );
    for item in items {
        SendMessageW(c, CB_ADDSTRING, 0, wide(item).as_ptr() as isize);
    }
    SendMessageW(c, CB_SETCURSEL, selected, 0);
}
unsafe fn edit(h: HWND, id: usize, x: i32, y: i32, w: i32, text: &str) {
    let c = control(
        h,
        "EDIT",
        text,
        WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        id,
        x,
        y,
        w,
        25,
    );
    SendMessageW(c, EDIT_LIMIT_TEXT, 6, 0);
}
unsafe fn checked(h: HWND, id: usize) -> bool {
    SendMessageW(GetDlgItem(h, id as i32), BM_GETCHECK, 0, 0) == 1
}
unsafe fn set_checked(h: HWND, id: usize, v: bool) {
    SendMessageW(GetDlgItem(h, id as i32), BM_SETCHECK, usize::from(v), 0);
}
unsafe fn selection(h: HWND, id: usize) -> Option<usize> {
    SendMessageW(GetDlgItem(h, id as i32), CB_GETCURSEL, 0, 0)
        .try_into()
        .ok()
}
unsafe fn set_text(h: HWND, id: usize, text: &str) {
    SetWindowTextW(GetDlgItem(h, id as i32), wide(text).as_ptr());
}
unsafe fn control_text(h: HWND, id: usize) -> String {
    let mut buf = [0u16; 24];
    let n = GetWindowTextW(GetDlgItem(h, id as i32), buf.as_mut_ptr(), buf.len() as i32) as usize;
    String::from_utf16_lossy(&buf[..n]).trim().to_owned()
}
