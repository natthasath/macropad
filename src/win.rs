//! The Windows side of the radial menu: global hotkeys for the knob's
//! trigger key and for navigating while the menu is open, the tray icon that
//! keeps the app alive in the background, the overlay window tweaks and the
//! actions menu items run.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateEllipticRgn, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, SetWindowRgn,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, ShellExecuteW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the background thread reports to the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    TriggerDown,
    TriggerUp,
    Next,
    Prev,
    Enter,
    Back,
    Escape,
    ShowWindow,
    Quit,
}

static TRIGGER_VK: AtomicU32 = AtomicU32::new(0);
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static TRAY_SHOWN: AtomicBool = AtomicBool::new(false);
static TRAY_WANTED: AtomicBool = AtomicBool::new(false);
static HWND_PTR: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static RELAY: OnceLock<Mutex<Sender<Event>>> = OnceLock::new();
static TRAY_LABELS: Mutex<[String; 2]> = Mutex::new([String::new(), String::new()]);

const CLASS: &str = "KB1KConfiguratorTray";
const WM_TRAY: u32 = WM_APP + 1;
/// Posted by a second copy of the app to bring this one forward.
const WM_SHOW_REQUEST: u32 = WM_APP + 2;
const WM_SET_TRAY: u32 = WM_APP + 3;
const WM_SET_TRIGGER: u32 = WM_APP + 4;
const WM_SET_NAV: u32 = WM_APP + 5;
const MENU_OPEN_ID: usize = 1;
const MENU_QUIT_ID: usize = 2;

const TRIGGER_ID: i32 = 1;
const NAV_ID_BASE: i32 = 100;
/// Keys taken over only while the menu is open. Turning the knob sends
/// volume keys.
const NAV_KEYS: &[(u16, Event)] = &[
    (VK_ESCAPE, Event::Escape),
    (VK_LEFT, Event::Prev),
    (VK_UP, Event::Prev),
    (VK_VOLUME_DOWN, Event::Prev),
    (VK_RIGHT, Event::Next),
    (VK_DOWN, Event::Next),
    (VK_VOLUME_UP, Event::Next),
    (VK_RETURN, Event::Enter),
    (VK_SPACE, Event::Enter),
    (VK_BACK, Event::Back),
];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn send(event: Event) {
    if let Some(tx) = RELAY.get() {
        let _ = tx.lock().unwrap().send(event);
    }
}

fn post(msg: u32, wparam: usize) {
    let hwnd = HWND_PTR.load(Ordering::Relaxed);
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, msg, wparam, 0) };
    }
}

/// Starts the background threads once; events arrive on `tx`.
///
/// Hotkeys rather than a low-level keyboard hook: Windows stops calling a
/// hook that lives in the foreground process often enough to lose presses
/// while the configurator itself has focus.
pub fn start(ctx: egui::Context, tx: Sender<Event>) {
    let (relay_tx, relay_rx) = std::sync::mpsc::channel::<Event>();
    if RELAY.set(Mutex::new(relay_tx)).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("kb1k-messages".into())
        .spawn(|| unsafe { message_thread() })
        .expect("spawn thread");
    // Waking the UI can wait on egui's lock; keep that off the message thread.
    std::thread::Builder::new()
        .name("kb1k-relay".into())
        .spawn(move || {
            for event in relay_rx {
                if tx.send(event).is_err() {
                    break;
                }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        })
        .expect("spawn thread");
}

/// Virtual-key code that opens the menu, or 0 to stop listening.
pub fn set_trigger(vk: u16) {
    if TRIGGER_VK.swap(vk as u32, Ordering::Relaxed) != vk as u32 {
        post(WM_SET_TRIGGER, vk as usize);
    }
}

/// While open, navigation keys (arrows, Enter, Esc, volume) are taken from
/// whatever app has focus.
pub fn set_menu_open(open: bool) {
    if MENU_OPEN.swap(open, Ordering::Relaxed) != open {
        post(WM_SET_NAV, open as usize);
    }
}

pub fn set_tray(shown: bool, open_label: &str, quit_label: &str) {
    let mut labels = TRAY_LABELS.lock().unwrap();
    if labels[0] != open_label || labels[1] != quit_label {
        *labels = [open_label.to_string(), quit_label.to_string()];
    }
    // Only on change: Shell_NotifyIcon is a round trip to Explorer.
    if TRAY_WANTED.swap(shown, Ordering::Relaxed) != shown {
        post(WM_SET_TRAY, shown as usize);
    }
}

/// Asks an already running copy to show its window. Returns false when there
/// is none to ask.
pub fn signal_running_instance() -> bool {
    let class = wide(CLASS);
    let hwnd = unsafe { FindWindowW(class.as_ptr(), null()) };
    !hwnd.is_null() && unsafe { PostMessageW(hwnd, WM_SHOW_REQUEST, 0, 0) } != 0
}

/// Whether a key is physically down right now.
pub fn key_down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

unsafe fn message_thread() {
    unsafe {
        let module = GetModuleHandleW(null());
        let class = wide(CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        // A hidden top-level window (not message-only) so a second copy can
        // find it and the tray menu can take the foreground.
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, null_mut(), null_mut(), module, null());
        HWND_PTR.store(hwnd, Ordering::Relaxed);
        // Catch up on anything set before the window existed.
        set_trigger_hotkey(hwnd, TRIGGER_VK.load(Ordering::Relaxed) as u16);
        set_nav_hotkeys(hwnd, MENU_OPEN.load(Ordering::Relaxed));
        if TRAY_WANTED.load(Ordering::Relaxed) {
            set_tray_icon(hwnd, true);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe fn set_trigger_hotkey(hwnd: HWND, vk: u16) {
    unsafe {
        UnregisterHotKey(hwnd, TRIGGER_ID);
        if vk != 0 {
            RegisterHotKey(hwnd, TRIGGER_ID, MOD_NOREPEAT, vk as u32);
        }
    }
}

unsafe fn set_nav_hotkeys(hwnd: HWND, on: bool) {
    unsafe {
        for (i, (vk, _)) in NAV_KEYS.iter().enumerate() {
            let id = NAV_ID_BASE + i as i32;
            if on {
                RegisterHotKey(hwnd, id, 0, *vk as u32);
            } else {
                UnregisterHotKey(hwnd, id);
            }
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
    unsafe {
        let taskbar_created = *TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        match msg {
            WM_HOTKEY => {
                match wparam as i32 {
                    TRIGGER_ID => send(Event::TriggerDown),
                    id => {
                        if let Some((_, event)) = NAV_KEYS.get((id - NAV_ID_BASE) as usize) {
                            send(*event);
                        }
                    }
                }
                0
            }
            WM_SET_TRIGGER => {
                set_trigger_hotkey(hwnd, wparam as u16);
                0
            }
            WM_SET_NAV => {
                set_nav_hotkeys(hwnd, wparam != 0);
                0
            }
            WM_SET_TRAY => {
                set_tray_icon(hwnd, wparam != 0);
                0
            }
            WM_SHOW_REQUEST => {
                send(Event::ShowWindow);
                0
            }
            WM_TRAY => {
                match lparam as u32 {
                    WM_LBUTTONUP => send(Event::ShowWindow),
                    WM_RBUTTONUP => tray_menu(hwnd),
                    _ => {}
                }
                0
            }
            _ if msg == taskbar_created && TRAY_SHOWN.load(Ordering::Relaxed) => {
                // Explorer restarted and lost our icon.
                TRAY_SHOWN.store(false, Ordering::Relaxed);
                set_tray_icon(hwnd, true);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe fn set_tray_icon(hwnd: HWND, show: bool) {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        if show && !TRAY_SHOWN.load(Ordering::Relaxed) {
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            data.uCallbackMessage = WM_TRAY;
            let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            // Icon resource 1 is the app icon embedded by build.rs.
            data.hIcon = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) as HICON;
            if data.hIcon.is_null() {
                data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            let tip = wide("KB1K Configurator");
            data.szTip[..tip.len()].copy_from_slice(&tip);
            if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
                TRAY_SHOWN.store(true, Ordering::Relaxed);
            }
        } else if !show && TRAY_SHOWN.load(Ordering::Relaxed) {
            Shell_NotifyIconW(NIM_DELETE, &data);
            TRAY_SHOWN.store(false, Ordering::Relaxed);
        }
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    unsafe {
        let [open, quit] = TRAY_LABELS.lock().unwrap().clone().map(|s| wide(&s));
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, MENU_OPEN_ID, open.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, MENU_QUIT_ID, quit.as_ptr());
        SetMenuDefaultItem(menu, MENU_OPEN_ID as u32, 0);
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Required so the menu closes when the user clicks elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
        match chosen as usize {
            MENU_OPEN_ID => send(Event::ShowWindow),
            MENU_QUIT_ID => send(Event::Quit),
            _ => {}
        }
    }
}

// ------------------------------------------------------------- overlay --

pub fn cursor_pos() -> [i32; 2] {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    [pt.x, pt.y]
}

/// Work area (screen minus taskbar) of the monitor under `pt`, and that
/// monitor's scale factor.
pub fn work_area(pt: [i32; 2]) -> ([i32; 4], f32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: pt[0], y: pt[1] }, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = info.rcWork;
        ([r.left, r.top, r.right, r.bottom], dx as f32 / 96.0)
    }
}

pub fn mouse_down(right: bool) -> bool {
    let vk = if right { VK_RBUTTON } else { VK_LBUTTON };
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

pub fn find_window(title: &str) -> Option<isize> {
    let title = wide(title);
    let hwnd = unsafe { FindWindowW(null(), title.as_ptr()) };
    (!hwnd.is_null()).then_some(hwnd as isize)
}

/// Keeps the overlay from taking focus (so shortcuts still reach the app
/// underneath) and off the taskbar and Alt+Tab. winit rewrites the extended
/// style when its own flags change, so this is re-applied every frame.
pub fn prepare_overlay(hwnd: isize) {
    let hwnd = hwnd as HWND;
    let wanted = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST) as isize;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if ex & wanted != wanted {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | wanted) & !(WS_EX_APPWINDOW as isize));
            // Windows 11 outlines, rounds and shadows even borderless
            // windows, which shows as a faint square around the menu.
            use windows_sys::Win32::Graphics::Dwm::*;
            let set = |attr: i32, value: u32| {
                DwmSetWindowAttribute(hwnd, attr as u32, &value as *const u32 as *const c_void, 4);
            };
            set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
            set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32);
            set(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED as u32);
        }
    }
}

/// Clips the window to the circle inscribed in its square, hiding the 1 px
/// line winit leaves at the top of borderless windows and letting clicks in
/// the corners reach the windows below.
pub fn clip_to_circle(hwnd: isize, side: i32) {
    unsafe {
        let region = CreateEllipticRgn(2, 2, side - 2, side - 2);
        // The window owns the region from here on.
        SetWindowRgn(hwnd as HWND, region, 1);
    }
}

pub fn window_rect(hwnd: isize) -> [i32; 4] {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(hwnd as HWND, &mut r) };
    [r.left, r.top, r.right, r.bottom]
}

pub fn move_window(hwnd: isize, x: i32, y: i32) {
    unsafe { SetWindowPos(hwnd as HWND, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// False when the user turned off "Animation effects" in Windows.
pub fn animations_enabled() -> bool {
    let mut on: i32 = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as *mut c_void, 0) };
    on != 0
}

// ------------------------------------------------------------- actions --

fn key_input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_DELETE
            | VK_LWIN | VK_RWIN | VK_APPS | VK_SNAPSHOT | VK_DIVIDE | VK_NUMLOCK
    )
}

/// Presses the keys in order, then releases them in reverse.
pub fn send_keys(vks: &[u16]) {
    let ext = |vk| if is_extended(vk) { KEYEVENTF_EXTENDEDKEY } else { 0 };
    let mut inputs: Vec<INPUT> = vks.iter().map(|&vk| key_input(vk, 0, ext(vk))).collect();
    inputs.extend(vks.iter().rev().map(|&vk| key_input(vk, 0, ext(vk) | KEYEVENTF_KEYUP)));
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
}

/// Types text as Unicode key events, so Thai and emoji work regardless of
/// the active keyboard layout and the clipboard is left alone.
pub fn type_text(text: &str) {
    let mut inputs = Vec::new();
    for unit in text.replace("\r\n", "\n").encode_utf16() {
        if unit == '\n' as u16 {
            inputs.push(key_input(VK_RETURN, 0, 0));
            inputs.push(key_input(VK_RETURN, 0, KEYEVENTF_KEYUP));
        } else {
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE));
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
    }
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
}

/// Opens an app, file, folder, URL or `shell:` / `ms-settings:` target the
/// way Explorer would. Runs on its own thread since the shell can block.
pub fn shell_open(target: &str, args: &str) {
    let (target, args) = (expand_env(target), args.to_string());
    std::thread::spawn(move || unsafe {
        CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let (file, params, verb) = (wide(&target), wide(&args), wide("open"));
        let params = if args.is_empty() { null() } else { params.as_ptr() };
        ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), params, null(), SW_SHOWNORMAL);
    });
}

/// Expands `%USERPROFILE%`-style variables.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let value = after.find('%').and_then(|end| {
            let name = &after[..end];
            let ok = !name.is_empty() && !name.contains(char::is_whitespace);
            ok.then(|| std::env::var(name).ok().map(|v| (v, end))).flatten()
        });
        match value {
            Some((v, end)) => {
                out.push_str(&v);
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn lock_workstation() {
    unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() };
}

#[cfg(test)]
mod tests {
    #[test]
    fn expands_known_variables_only() {
        unsafe { std::env::set_var("KB1K_TEST_DIR", "C:\\Users\\me") };
        assert_eq!(super::expand_env("%KB1K_TEST_DIR%\\Downloads"), "C:\\Users\\me\\Downloads");
        assert_eq!(super::expand_env("100% sure"), "100% sure");
        assert_eq!(super::expand_env("shell:Downloads"), "shell:Downloads");
    }
}
