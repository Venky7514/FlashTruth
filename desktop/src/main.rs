#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod app;
#[cfg(any(windows, test))]
mod renderer;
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
    #[cfg(windows)]
    let options = match std::env::args().nth(1).as_deref() {
        Some("--internal-renderer") => {
            renderer::options(&std::env::args().nth(2).unwrap_or_default())
        }
        _ => return renderer::launch(),
    };
    #[cfg(not(windows))]
    let options = desktop_options();
    let result = eframe::run_native(
        "FlashTruth",
        options,
        Box::new(|cc| {
            #[cfg(windows)]
            renderer::fit_startup_window(cc);
            Ok(Box::new(app::App::new(cc)))
        }),
    );
    worker::finish_cleanup();
    result
}

fn desktop_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FlashTruth · Hardware, honestly measured")
            .with_inner_size([1180., 800.])
            // Let Windows fit the frame even on a small, high-DPI work area.
            .with_min_inner_size(if cfg!(windows) {
                [320., 240.]
            } else {
                [820., 600.]
            }),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    }
}
