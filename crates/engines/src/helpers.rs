//! Optional offline tool workloads. Pipes avoid workload output writes to disk.
use flashtruth_core::*;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
fn output(mut stream: impl Read) -> std::io::Result<Vec<u8>> {
    let mut result = Vec::new();
    stream
        .by_ref()
        .take(64 * MIB + 1)
        .read_to_end(&mut result)?;
    if result.len() as u64 > 64 * MIB {
        return Err(std::io::Error::other("helper output exceeded 64 MiB"));
    }
    Ok(result)
}
pub fn invoke(
    program: &str,
    args: &[&str],
    input: Vec<u8>,
    directory: &std::path::Path,
    cancel: &Cancellation,
    thermal_limit: f32,
) -> Result<Vec<u8>> {
    cancel.check()?;
    let mut monitor = crate::Monitor::new(thermal_limit);
    monitor.check()?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(directory)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().map_err(|e| {
        Error::Unsupported(format!(
            "{program} unavailable: {e}; install locally to enable this workload"
        ))
    })?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let reader = std::thread::spawn(move || output(stdout));
    let errors = std::thread::spawn(move || output(stderr));
    let start = Instant::now();
    let mut interrupted = None;
    let status = loop {
        if cancel.check().is_err() {
            interrupted = Some(Error::Cancelled);
        } else if start.elapsed() > Duration::from_secs(60) {
            interrupted = Some(Error::Safety(
                "offline helper exceeded 60 second batch deadline".into(),
            ));
        }
        if let Err(e) = monitor.check() {
            interrupted = Some(e);
        }
        if interrupted.is_some() {
            let _ = child.kill();
            break child.wait();
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e);
            }
        }
    };
    let written = writer
        .join()
        .map_err(|_| Error::Validation("helper writer panicked".into()))?;
    let data = reader
        .join()
        .map_err(|_| Error::Validation("helper reader panicked".into()))?;
    let errors = errors
        .join()
        .map_err(|_| Error::Validation("helper error reader panicked".into()))?;
    if let Some(e) = interrupted {
        return Err(e);
    }
    if !status?.success() {
        let detail = errors.unwrap_or_default();
        return Err(Error::Unsupported(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&detail)
                .chars()
                .take(1500)
                .collect::<String>()
        )));
    }
    written?;
    Ok(data?)
}
pub fn run(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    let video = j.test == Test::VideoEncode;
    let version = invoke(
        if video { "ffmpeg" } else { "rustc" },
        if video { &["-version"] } else { &["--version"] },
        vec![],
        &j.directory,
        cancel,
        j.config.thermal_limit_c,
    )?;
    let pixels: Vec<u8> = (0..320 * 180 * 3 * 8)
        .map(|i| ((i * 17 + i / 960) % 256) as u8)
        .collect();
    let source=format!("{}\n",(0..128).map(|i|format!("#[unsafe(no_mangle)] pub extern \"C\" fn workload_{i}(mut x:u64)->u64 {{for _ in 0..64 {{x=x.wrapping_mul({}).rotate_left(7)^0xdeadbeef;}} x}}",i*2+3)).collect::<Vec<_>>().join("\n"));
    let mut r = crate::measure(
        || {
            let timer = Instant::now();
            let (amount, bytes, elapsed) = if video {
                let encoded = invoke(
                    "ffmpeg",
                    &[
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-threads",
                        "1",
                        "-f",
                        "rawvideo",
                        "-pixel_format",
                        "rgb24",
                        "-video_size",
                        "320x180",
                        "-framerate",
                        "24",
                        "-i",
                        "pipe:0",
                        "-frames:v",
                        "8",
                        "-an",
                        "-c:v",
                        "ffv1",
                        "-threads",
                        "1",
                        "-f",
                        "matroska",
                        "pipe:1",
                    ],
                    pixels.clone(),
                    &j.directory,
                    cancel,
                    j.config.thermal_limit_c,
                )?;
                let elapsed = timer.elapsed().as_secs_f64();
                let decoded = invoke(
                    "ffmpeg",
                    &[
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-threads",
                        "1",
                        "-protocol_whitelist",
                        "pipe",
                        "-i",
                        "pipe:0",
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "rgb24",
                        "pipe:1",
                    ],
                    encoded,
                    &j.directory,
                    cancel,
                    j.config.thermal_limit_c,
                )?;
                if decoded != pixels {
                    return Err(Error::Validation(
                        "FFV1 lossless round trip mismatch".into(),
                    ));
                }
                (8., pixels.len() as u64, elapsed)
            } else {
                let ir = invoke(
                    "rustc",
                    &[
                        "--crate-name",
                        "flashtruth_dataset",
                        "--crate-type",
                        "lib",
                        "--edition=2024",
                        "--emit=llvm-ir",
                        "-O",
                        "-o",
                        "-",
                        "-",
                    ],
                    source.as_bytes().to_vec(),
                    &j.directory,
                    cancel,
                    j.config.thermal_limit_c,
                )?;
                let elapsed = timer.elapsed().as_secs_f64();
                let ir = String::from_utf8_lossy(&ir);
                if !ir.contains("define")
                    || !(0..128).all(|i| ir.contains(&format!("@workload_{i}(")))
                {
                    return Err(Error::Validation(
                        "compiler output missing expected functions".into(),
                    ));
                }
                (1., source.len() as u64, elapsed)
            };
            Ok((amount / elapsed, bytes, 1, elapsed))
        },
        j,
        cancel,
        emit,
        if video { "frames/s" } else { "builds/s" },
        false,
    )?;
    r.implementation=if video{"FFV1 lossless encode; eight deterministic 320×180 RGB frames; full decoded byte validation outside encode timer"}else{"Rust 2024 optimized LLVM IR compilation of 128 arithmetic functions; all exported functions checked"}.into();
    r.metadata.insert(
        "Tool version".into(),
        String::from_utf8_lossy(&version)
            .lines()
            .next()
            .unwrap_or("unknown")
            .into(),
    );
    r.implementation.push_str(&format!(
        "; {}",
        r.metadata
            .get("Tool version")
            .map_or("unknown", String::as_str)
    ));
    r.limitations.push("Optional installed offline executable; tool startup and pipes are timed. Versions and machine specific compiler configuration affect comparability. No network or output files requested.".into());
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_reader() {
        assert_eq!(output(&b"abc"[..]).unwrap(), b"abc");
    }
    #[test]
    fn cancellation_prevents_spawn() {
        let cancel = Cancellation::default();
        cancel.cancel();
        assert!(matches!(
            invoke(
                "never-exists",
                &[],
                vec![],
                &std::env::temp_dir(),
                &cancel,
                85.
            ),
            Err(Error::Cancelled)
        ));
    }
}
