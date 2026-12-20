#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod app;
mod worker;
fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--internal-worker") {
        if let Err(e) = worker::entry() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FlashTruth · Hardware, honestly measured")
            .with_inner_size([1180., 800.])
            .with_min_inner_size([820., 600.]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let result = eframe::run_native(
        "FlashTruth",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    );
    worker::finish_cleanup();
    result
}
