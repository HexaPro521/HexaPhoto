#![windows_subsystem = "windows"]
use hexaphoto::ui;

fn main() -> eframe::Result {
    let files = std::env::args_os().skip(1).map(std::path::PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p)).collect();
    let dir = ui::default_data_dir();
    let plan = ui::graphics::plan(dir.as_deref());
    let mut options = ui::options("HexaPhoto");
    plan.apply(&mut options);
    eframe::run_native("HexaPhoto", options, Box::new(|cc| Ok(Box::new(plan.launch(cc, dir, files)))))
}
