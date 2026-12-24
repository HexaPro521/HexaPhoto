#![windows_subsystem = "windows"]
use hexaphoto::ui;

fn main() -> eframe::Result {
    let files = std::env::args_os().skip(1).map(std::path::PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p)).collect();
    eframe::run_native("HexaPhoto", ui::options("HexaPhoto"), Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx, ui::default_data_dir(), files)))))
}
