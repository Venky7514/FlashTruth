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
    let options = desktop_options();
    let result = launch(options);
    worker::finish_cleanup();
    result
}

fn desktop_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FlashTruth · Hardware, honestly measured")
            .with_inner_size([1180., 800.])
            .with_min_inner_size([820., 600.]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    }
}

fn launch(options: eframe::NativeOptions) -> eframe::Result<()> {
    // Never retry a running application or replay a benchmark after a runtime error.
    let started = std::cell::Cell::new(false);
    let result = eframe::run_native(
        "FlashTruth",
        options,
        Box::new(|cc| {
            started.set(true);
            Ok(Box::new(app::App::new(cc)))
        }),
    );
    #[cfg(windows)]
    if !started.get()
        && matches!(
            &result,
            Err(eframe::Error::Glutin(_)
                | eframe::Error::NoGlutinConfigs(..)
                | eframe::Error::OpenGL(_))
        )
    {
        tracing::warn!(
            "OpenGL initialization failed. Retrying the desktop with Vulkan or Direct3D 12."
        );
        let fallback = eframe::run_native(
            "FlashTruth",
            fallback_options(),
            Box::new(|cc| {
                started.set(true);
                Ok(Box::new(app::App::new(cc)))
            }),
        );
        if !started.get() && fallback.is_err() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
            // SAFETY: Both strings are static, nul-terminated UTF-16. No owner is required.
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    windows_sys::w!(
                        "FlashTruth could not start with OpenGL, Vulkan or Direct3D 12. Enable graphics acceleration in the virtual machine, or use a Windows desktop with a supported display driver."
                    ),
                    windows_sys::w!("FlashTruth graphics unavailable"),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        return fallback;
    }
    result
}

#[cfg(windows)]
fn fallback_options() -> eframe::NativeOptions {
    let mut options = desktop_options();
    options.renderer = eframe::Renderer::Wgpu;
    // Preserve backend order so a working Vulkan surface can bypass a limited
    // Direct3D shader compiler. Windows without Vulkan can still use DX12/WARP.
    // These options affect only the UI, never benchmark worker adapter selection.
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends =
        eframe::wgpu::Backends::VULKAN | eframe::wgpu::Backends::DX12;
    setup.power_preference = eframe::wgpu::PowerPreference::None;
    options.wgpu_options.wgpu_setup = setup.into();
    options
}

#[cfg(all(test, windows))]
#[test]
fn graphics_retry_is_independent_of_opengl() {
    let options = fallback_options();
    assert_eq!(options.renderer, eframe::Renderer::Wgpu);
    let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = options.wgpu_options.wgpu_setup else {
        panic!("Expected a fresh graphics context");
    };
    assert_eq!(
        setup.instance_descriptor.backends,
        eframe::wgpu::Backends::VULKAN | eframe::wgpu::Backends::DX12
    );
}
