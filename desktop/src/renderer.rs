//! A graphics driver can abort the process, bypassing Rust error handling.
//! A renderer may accept input only once the launcher has committed to it.
use std::{
    io::{self, BufRead, Write},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    time::Duration,
};

const READY: &str = "FlashTruth renderer ready";
const START: &[u8] = b"start\n";
const BACKENDS: [&str; 3] = ["glow", "dx12", "vulkan"];

fn attempt(command: &mut Command, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let output = child.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::channel();
    // Drain output for the child's whole lifetime, including any driver logging.
    std::thread::spawn(move || {
        for line in io::BufReader::new(output).lines().map_while(Result::ok) {
            if line == READY {
                let _ = tx.send(());
            } else {
                eprintln!("{line}");
            }
        }
    });
    if rx.recv_timeout(timeout).is_err() {
        if child.try_wait()?.is_none() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        // Closing the window during startup is a normal exit, not a failed backend.
        return Ok(status.success().then_some(status));
    }
    // Even a broken pipe or failed wait past this point must not trigger a replay.
    let mut input = child.stdin.take().expect("piped stdin");
    let _ = input.write_all(START);
    drop(input);
    child.wait().map(Some)
}

fn supervise(
    mut run: impl FnMut(&str) -> io::Result<Option<ExitStatus>>,
) -> io::Result<Option<ExitStatus>> {
    for backend in BACKENDS {
        if let Some(status) = run(backend)? {
            return Ok(Some(status));
        }
        eprintln!("FlashTruth: {backend} failed before graphics startup completed.");
    }
    Ok(None)
}

#[cfg(windows)]
pub fn launch() -> eframe::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let result = supervise(|backend| {
        let mut command = Command::new(std::env::current_exe()?);
        command.args(["--internal-renderer", backend]);
        attempt(&mut command, Duration::from_secs(30))
    });
    let message = match result {
        Ok(Some(status)) if status.success() => return Ok(()),
        Ok(Some(_)) => windows_sys::w!(
            "FlashTruth closed unexpectedly after startup. No test was restarted. Reopen the application to check saved results."
        ),
        Ok(None) => windows_sys::w!(
            "FlashTruth could not start with OpenGL, Direct3D 12 or Vulkan. Enable virtual graphics or use a supported Windows display driver."
        ),
        Err(_) => windows_sys::w!(
            "FlashTruth could not launch or monitor its desktop process. Check application permissions and retry."
        ),
    };
    // SAFETY: Static nul-terminated UTF-16 strings, no window owner.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message,
            windows_sys::w!("FlashTruth desktop unavailable"),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1)
}

// Work in the same screen coordinates as the native frame. Negative origins
// are normal for monitors to the left of or above the primary display.
fn fit_axis(origin: i32, end: i32, start: i32, limit: i32) -> Option<(i32, i32)> {
    let extent = end.checked_sub(origin)?.min(limit.checked_sub(start)?);
    (extent > 0).then(|| (origin.clamp(start, limit - extent), extent))
}

#[cfg(windows)]
pub fn fit_startup_window(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{GetWindowRect, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos},
    };
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return;
    };
    let hwnd = window.hwnd.get() as _;
    let mut outer = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: eframe owns this live HWND on the UI thread. Both output
    // structures are writable and the monitor structure declares its size.
    unsafe {
        let screen = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if screen.is_null()
            || GetMonitorInfoW(screen, &mut monitor) == 0
            || GetWindowRect(hwnd, &mut outer) == 0
        {
            return;
        }
    }
    // The outer rectangle already includes DPI-scaled borders and title bar.
    // rcWork excludes the taskbar. Do this once, before the first visible frame.
    let work = monitor.rcWork;
    let Some((x, width)) = fit_axis(outer.left, outer.right, work.left, work.right) else {
        return;
    };
    let Some((y, height)) = fit_axis(outer.top, outer.bottom, work.top, work.bottom) else {
        return;
    };
    if (x, y, x + width, y + height) != (outer.left, outer.top, outer.right, outer.bottom) {
        // SAFETY: same borrowed window. SWP_NOZORDER ignores the insert-after handle.
        if unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        } == 0
        {
            tracing::warn!("Windows could not fit the startup window to the monitor");
        }
    }
}

#[test]
fn fit_outer_frame_to_work_area() {
    // Reported 125% MSVC and GNU cascaded launches, with a bottom taskbar.
    for top in [136, 200] {
        assert_eq!(fit_axis(top, top + 1047, 0, 1032), Some((0, 1032)));
        assert_eq!(fit_axis(top, top + 1047, 0, 1080), Some((33, 1047)));
    }
    assert_eq!(fit_axis(80, 1260, 0, 1920), Some((80, 1180)));
    assert_eq!(fit_axis(-1930, -530, -1872, 0), Some((-1872, 1400)));
    assert_eq!(fit_axis(-900, 700, -1280, 0), Some((-1280, 1280)));
    assert_eq!(fit_axis(0, 680, 48, 768), Some((48, 680)));
    assert_eq!(fit_axis(0, 680, 0, 0), None);
}

#[cfg(windows)]
pub fn options(backend: &str) -> eframe::NativeOptions {
    use eframe::wgpu;
    let mut options = super::desktop_options();
    let backends = match backend {
        "glow" => return options,
        "dx12" => wgpu::Backends::DX12,
        "vulkan" => wgpu::Backends::VULKAN,
        _ => std::process::exit(2),
    };
    options.renderer = eframe::Renderer::Wgpu;
    options.wgpu_options.surface = eframe::SurfaceConfig::LOW_LATENCY;
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = backends;
    setup.power_preference = wgpu::PowerPreference::LowPower;
    // Limit UI allocation pressure on virtual devices. Worker devices are independent.
    let descriptor = setup.device_descriptor;
    setup.device_descriptor = std::sync::Arc::new(move |adapter| {
        let mut desc = descriptor(adapter);
        desc.memory_hints = wgpu::MemoryHints::MemoryUsage;
        desc
    });
    options.wgpu_options.wgpu_setup = setup.into();
    options
}

#[cfg(windows)]
pub fn prepare_device(state: &eframe::egui_wgpu::RenderState) {
    use eframe::wgpu;
    state.device.set_device_lost_callback(|reason, detail| {
        if reason == wgpu::DeviceLostReason::Unknown {
            eprintln!("Desktop graphics device lost: {detail}");
            std::process::exit(3);
        }
    });
    state
        .device
        .on_uncaptured_error(std::sync::Arc::new(|err: wgpu::Error| {
            eprintln!("Desktop graphics queue error: {err}");
            std::process::exit(3);
        }));
    if state.adapter.get_info().backend == wgpu::Backend::Vulkan {
        // Exercise the same staging path as egui's index upload before publishing
        // the window. Buffer capacity alone cannot prove the queue is usable.
        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Desktop index upload check"),
            size: 64 * 1024,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::INDEX,
            mapped_at_creation: false,
        });
        let Some(mut upload) =
            state
                .queue
                .write_buffer_with(&buffer, 0, buffer.size().try_into().unwrap())
        else {
            eprintln!("Desktop Vulkan index staging unavailable");
            std::process::exit(3);
        };
        upload.copy_from_slice(&[0; 64 * 1024]);
        drop(upload);
        state.queue.submit([]);
        finish_uploads(state);
    }
}

#[cfg(windows)]
pub fn finish_uploads(state: &eframe::egui_wgpu::RenderState) {
    if let Err(error) = state.device.poll(eframe::wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(5)),
    }) {
        eprintln!("Desktop startup submission failed: {error}");
        std::process::exit(3);
    }
}

#[cfg(windows)]
pub fn activate() -> io::Result<()> {
    use std::io::Read;
    writeln!(io::stdout(), "{READY}")?;
    io::stdout().flush()?;
    let mut reply = [0; START.len()];
    io::stdin().read_exact(&mut reply)?;
    if reply != START {
        return Err(io::Error::other("Renderer authorization failed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_fixture() {
        let Ok(mode) = std::env::var("FLASHTRUTH_TEST_RENDERER") else {
            return;
        };
        match mode.as_str() {
            "hang" => std::thread::sleep(Duration::from_secs(10)),
            "fail" => std::process::exit(17),
            "ready" | "late_failure" => {
                // A test harness may have printed a prefix without a newline.
                println!("\n{READY}");
                io::stdout().flush().unwrap();
                let mut line = String::new();
                io::stdin().read_line(&mut line).unwrap();
                assert_eq!(line.as_bytes(), START);
                if mode == "late_failure" {
                    std::process::exit(18);
                }
            }
            _ => panic!("Unknown test scenario"),
        }
    }

    fn fixture(mode: &str) -> io::Result<Option<ExitStatus>> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.args([
            "--exact",
            "renderer::tests::renderer_fixture",
            "--nocapture",
        ])
        .env("FLASHTRUTH_TEST_RENDERER", mode);
        attempt(
            &mut cmd,
            if mode == "hang" {
                Duration::from_millis(300)
            } else {
                Duration::from_secs(5)
            },
        )
    }

    #[test]
    fn failed_and_stalled_renderers_fall_through_in_order() {
        let mut calls = vec![];
        let status = supervise(|name| {
            calls.push(name.to_owned());
            fixture(match name {
                "glow" => "fail",
                "dx12" => "hang",
                _ => "ready",
            })
        })
        .unwrap()
        .unwrap();
        assert!(status.success());
        assert_eq!(calls, ["glow", "dx12", "vulkan"]);
    }

    #[test]
    fn never_relaunch_after_readiness() {
        let mut calls = 0;
        let status = supervise(|_| {
            calls += 1;
            fixture("late_failure")
        })
        .unwrap()
        .unwrap();
        assert_eq!(status.code(), Some(18));
        assert_eq!(calls, 1);
    }

    #[test]
    fn all_failures_reach_diagnostic() {
        assert!(supervise(|_| fixture("fail")).unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn backends_are_exclusive() {
        use eframe::wgpu::Backends;
        assert_eq!(options("glow").renderer, eframe::Renderer::Glow);
        for (name, expected) in [("dx12", Backends::DX12), ("vulkan", Backends::VULKAN)] {
            let options = options(name);
            let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = options.wgpu_options.wgpu_setup
            else {
                panic!()
            };
            assert_eq!(setup.instance_descriptor.backends, expected);
        }
    }
}
