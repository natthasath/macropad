#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("KB1K Configurator")
            .with_inner_size([760.0, 720.0])
            .with_min_inner_size([560.0, 480.0])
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
