#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    if !single_instance() {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("KB1K Configurator")
            .with_inner_size([1040.0, 800.0])
            .with_min_inner_size([820.0, 560.0])
            // Gives the GL context an alpha channel so the radial menu
            // window can be see-through; the main window paints opaque.
            .with_transparent(true)
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/icon-64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "KB1K Configurator",
        options,
        Box::new(|cc| Ok(Box::new(kb1k_config::app::App::new(cc)))),
    )
}

/// Holds a named mutex for the life of the process so a second copy can't
/// talk to the pad at the same time; the second copy explains and exits.
#[cfg(windows)]
fn single_instance() -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const MB_ICONINFORMATION: u32 = 0x40;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();

    let name = wide("Local\\KB1KConfigurator");
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return true;
    }
    // The first copy may be hidden in the tray; bring it back instead.
    if kb1k_config::win::signal_running_instance() {
        return false;
    }
    let text = wide("KB1K Configurator เปิดอยู่แล้ว\nKB1K Configurator is already running.");
    let caption = wide("KB1K Configurator");
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_ICONINFORMATION) };
    false
}

#[cfg(not(windows))]
fn single_instance() -> bool {
    true
}
