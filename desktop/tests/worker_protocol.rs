use flashtruth_core::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};
#[derive(Clone, Copy, PartialEq)]
enum Abort {
    Never,
    Immediately,
    AfterSample,
    EofAfterSample,
}
fn invoke(test: Test, config: Config, cancel: bool) -> Vec<Event> {
    invoke_mode(
        test,
        config,
        if cancel {
            Abort::Immediately
        } else {
            Abort::Never
        },
    )
}
fn invoke_mode(test: Test, config: Config, abort: Abort) -> Vec<Event> {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let job = Job {
        test,
        config,
        directory: dir.path().into(),
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_flashtruth"))
        .arg("--internal-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    serde_json::to_writer(&mut input, &job).unwrap();
    writeln!(input).unwrap();
    if abort == Abort::Immediately {
        writeln!(input, "cancel").unwrap();
    }
    input.flush().unwrap();
    let mut input = Some(input);
    let (tx, rx) = std::sync::mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let event: Event = serde_json::from_str(&line.unwrap()).unwrap();
            if tx.send(event).is_err() {
                break;
            }
        }
    });
    let start = Instant::now();
    let mut events = vec![];
    loop {
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{test:?}: worker exceeded bounded test deadline");
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => {
                if matches!(event, Event::Sample(_))
                    && matches!(abort, Abort::AfterSample | Abort::EofAfterSample)
                    && let Some(mut pipe) = input.take()
                    && abort == Abort::AfterSample
                {
                    writeln!(pipe, "cancel").unwrap();
                    pipe.flush().unwrap();
                }
                events.push(event);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "worker must clean owned files"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(
                e,
                Event::Complete(_) | Event::Failed(_) | Event::Skipped(_) | Event::Cancelled
            ))
            .count(),
        1,
        "exactly one terminal event"
    );
    events
}
fn cool() {
    let start = std::time::Instant::now();
    while hardware::sensors()
        .iter()
        .filter_map(|s| s.celsius)
        .any(|t| t >= 78.)
    {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "Allow machine to cool before hardware tests"
        );
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
fn tiny() -> Config {
    Config {
        seconds: 1,
        iterations: 1,
        threads: 1,
        memory_mib: 8,
        file_mib: 1,
        write_budget_mib: 4,
        block_kib: 4,
        queue_depth: 2,
        intensity: 20,
        recovery_seconds: 1,
        vram_mib: Some(8),
        ..Default::default()
    }
}
#[test]
fn invalid_configuration_isolated() {
    let events = invoke(
        Test::IntegerSingle,
        Config {
            seconds: 0,
            ..Default::default()
        },
        false,
    );
    assert!(events.iter().any(|e| matches!(e, Event::Failed(_))));
}
#[test]
fn cancellation_protocol() {
    let events = invoke(Test::IntegerSingle, Config::default(), true);
    // A thermal stop can win the race before the command-reader is scheduled.
    // In either case no work may be reported as successfully completed.
    assert!(!events.iter().any(|e| matches!(e, Event::Complete(_))));
    assert!(events.iter().any(|e| matches!(e, Event::Cancelled)
        || matches!(e,Event::Failed(reason) if reason.contains("thermal ceiling"))));
}
#[test]
#[ignore = "Explicit bounded hardware smoke: 1 s per test, at most 4 MiB writes/test; do not run during compilation"]
fn all_real_workloads() {
    for test in Test::ALL {
        let cooling = std::time::Instant::now();
        while flashtruth_core::hardware::sensors()
            .iter()
            .filter_map(|s| s.celsius)
            .any(|t| t >= 78.)
        {
            assert!(
                cooling.elapsed() < std::time::Duration::from_secs(30),
                "Machine is too hot for bounded smoke tests; allow it to cool and retry"
            );
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let mut c = Config {
            seconds: 1,
            iterations: 1,
            threads: 1,
            memory_mib: 8,
            file_mib: 1,
            write_budget_mib: 4,
            block_kib: 4,
            queue_depth: 2,
            intensity: 20,
            recovery_seconds: 1,
            vram_mib: Some(8),
            ..Default::default()
        };
        if test == Test::MixedIo {
            // Exercise both directions even if the short run completes only one pair.
            c.read_percent = 50;
            c.seed = 2;
        }
        let events = invoke(test, c, false);
        let complete = events.iter().find_map(|e| {
            if let Event::Complete(r) = e {
                Some(r)
            } else {
                None
            }
        });
        if let Some(r) = complete {
            assert_eq!(r.unit, test.unit(), "{test:?} live unit mismatch");
            if test == Test::GpuGraphics {
                assert!(
                    r.samples
                        .iter()
                        .all(|s| s.latency_us.is_some_and(|v| v > 0.))
                );
            }
            assert!(!r.samples.is_empty(), "{test:?} no samples");
            assert!(
                r.samples
                    .iter()
                    .all(|s| s.value.is_finite() && s.value >= 0.)
            );
            assert!(r.host_write_bytes <= 4 * MIB);
            let export_dir = tempfile::tempdir().unwrap();
            let path = export_dir.path().join("smoke.json");
            let mut report = reports::Report::new(hardware::Hardware::default());
            report.results.push((**r).clone());
            reports::export(&report, &path).unwrap();
            let restored = reports::Report::read(&path).unwrap();
            assert_eq!(restored.results[0].samples.len(), r.samples.len());
            assert!(
                restored.results[0]
                    .samples
                    .iter()
                    .zip(&r.samples)
                    .all(|(a, b)| a.write_bytes == b.write_bytes)
            );
            assert!(!r.incomplete_mix(), "one sided mixed I/O smoke result");
            assert!(matches!(reports::compare(&report, &restored).as_slice(), [c] if c.compatible));
            println!(
                "{:?}: {:.3} {} · {} samples",
                test,
                r.summary.mean,
                r.unit,
                r.samples.len()
            );
        } else if events.iter().any(|e| matches!(e, Event::Skipped(_))) {
            println!("{test:?}: unsupported capability, explicitly skipped");
        } else {
            panic!("{test:?} did not complete: {:?}", events.last());
        }
    }
}

#[test]
#[ignore = "Explicit short I/O configuration/cancellation checks, at most 4 MiB writes per case"]
fn bounded_edge_cases() {
    for (test, block, depth, direct, ratio, iterations) in [
        (Test::SequentialRead, 64, 1, false, 70, 2),
        (Test::SequentialRead, 64, 1, true, 70, 1),
        (Test::RandomRead, 8, 1, false, 70, 1),
        (Test::RandomRead, 16, 64, true, 70, 1),
        (Test::RandomWrite, 8, 2, false, 70, 2),
        (Test::RandomWrite, 16, 64, true, 70, 1),
        (Test::MixedIo, 4, 2, true, 0, 1),
        (Test::MixedIo, 4, 2, true, 100, 1),
        (Test::MixedIo, 4, 2, true, 50, 1),
        (Test::SequentialRead, 4, 2, false, 70, 2),
        (Test::FileCopy, 4, 1, false, 70, 1),
        (Test::SmallFiles, 4, 1, false, 70, 1),
    ] {
        cool();
        let mut config = tiny();
        config.block_kib = block;
        config.queue_depth = depth;
        config.direct = direct;
        config.read_percent = ratio;
        if test == Test::MixedIo && ratio == 50 {
            // First IOCP/io_uring submission pair is a read and a write.
            config.seed = 2;
        }
        config.iterations = iterations;
        let single_read = depth == 1 && matches!(test, Test::SequentialRead | Test::RandomRead);
        if single_read {
            config.verify = true;
            config.write_budget_mib = config.file_mib;
        }
        let events = invoke(test, config, false);
        let r = events
            .iter()
            .find_map(|e| {
                if let Event::Complete(r) = e {
                    Some(r)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| panic!("{test:?}: {:?}", events.last()));
        assert!(r.host_write_bytes <= 4 * MIB);
        assert_eq!(r.bytes, r.samples.iter().map(|s| s.bytes).sum::<u64>());
        assert!(
            r.samples
                .windows(2)
                .all(|w| w[1].elapsed_s > w[0].elapsed_s)
        );
        if test.category() == Category::Storage {
            let written = r
                .samples
                .iter()
                .map(|s| s.write_bytes.unwrap())
                .sum::<u64>();
            assert_eq!(written + MIB, r.host_write_bytes);
            if single_read {
                #[cfg(target_os = "linux")]
                assert!(r.implementation.contains("synchronous pread"));
                assert_eq!(written, 0);
                assert!(r.bytes > 0);
                assert!(
                    r.samples
                        .iter()
                        .all(|s| s.bytes == s.operations * block as u64 * 1024)
                );
                assert!(
                    !r.limitations
                        .iter()
                        .any(|s| s.starts_with("Write budget reached"))
                );
            }
            if test == Test::MixedIo {
                if ratio == 50 {
                    assert!(written > 0 && written < r.bytes);
                } else {
                    assert_eq!(written, if ratio == 100 { 0 } else { r.bytes });
                }
                assert_eq!(r.metadata["Write operations"], (written / 4096).to_string());
                assert_eq!(
                    r.metadata["Read operations"],
                    ((r.bytes - written) / 4096).to_string()
                );
            }
            assert!(r.achieved_queue_depth.unwrap() <= depth as f64 + 0.01);
            let latency = r.latency.as_ref().unwrap();
            assert!(
                latency.p50_us <= latency.p95_us
                    && latency.p95_us <= latency.p99_us
                    && latency.p99_us <= latency.p999_us
            );
            assert_eq!(
                latency.histogram.iter().map(|(_, n)| n).sum::<u64>(),
                r.samples.iter().map(|s| s.operations).sum::<u64>()
            );
        }
        if iterations == 2 {
            assert_eq!(r.analysis.repeat_means.len(), 2);
            assert!(r.analysis.repeat_ci95.is_some());
        }
        println!(
            "passed {test:?}: block {block}, QD{depth}, direct {direct}, read {ratio}%, repeats {iterations}"
        );
    }
    for (test, abort, depth) in [
        (Test::SequentialRead, Abort::AfterSample, 1),
        (Test::SequentialRead, Abort::AfterSample, 2),
        (Test::SequentialRead, Abort::EofAfterSample, 2),
        (Test::IntegerSingle, Abort::AfterSample, 2),
    ] {
        cool();
        let mut c = tiny();
        c.queue_depth = depth;
        c.seconds = 30;
        let start = std::time::Instant::now();
        let events = invoke_mode(test, c, abort);
        assert!(events.iter().any(|e| matches!(e, Event::Sample(_))));
        assert!(events.iter().any(|e| matches!(e, Event::Cancelled)));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        println!("passed active cancellation/EOF: {test:?}");
    }
    cool();
    let mut c = tiny();
    c.write_budget_mib = 1;
    let events = invoke(Test::SequentialWrite, c, false);
    assert!(
        events
            .iter()
            .any(|e| matches!(e,Event::Failed(reason) if reason.contains("No completed I/O")))
    );
    println!("passed preparation only budget rejection");
}
