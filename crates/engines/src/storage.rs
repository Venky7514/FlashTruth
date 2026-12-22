#[cfg(windows)]
mod iocp;
#[cfg(target_os = "linux")]
mod uring;
use flashtruth_core::*;
use hdrhistogram::Histogram;
use std::{
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Atomic reservation is performed before every write, including preparation.
#[derive(Debug)]
pub struct WriteBudget {
    limit: u64,
    used: AtomicU64,
    phase_limit: AtomicU64,
}
impl WriteBudget {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            used: AtomicU64::new(0),
            phase_limit: AtomicU64::new(limit),
        }
    }
    pub fn reserve(&self, bytes: u64) -> Result<()> {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes)
                    .filter(|&v| v <= self.phase_limit.load(Ordering::Acquire))
            })
            .map(|_| ())
            .map_err(|_| Error::Safety("host write budget exhausted".into()))
    }
    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.used())
    }
    pub fn allowance(&self, bytes: u64) {
        self.phase_limit.store(
            self.used().saturating_add(bytes).min(self.limit),
            Ordering::Release,
        );
    }
    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Acquire)
    }
}
/// Allocation and deallocation use the same layout. The pointer is uniquely owned,
/// initialized, and never escapes the allocation's lifetime. No borrowed slice is
/// retained across mutation. 4096-byte alignment covers common direct-I/O sectors.
struct Aligned {
    ptr: std::ptr::NonNull<u8>,
    layout: std::alloc::Layout,
}
impl Aligned {
    fn new(len: usize) -> Result<Self> {
        let layout = std::alloc::Layout::from_size_align(len, 4096)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let ptr = std::ptr::NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) })
            .ok_or_else(|| Error::Safety("aligned allocation failed".into()))?;
        Ok(Self { ptr, layout })
    }
    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.layout.size()) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.layout.size()) }
    }
}
impl Drop for Aligned {
    fn drop(&mut self) {
        unsafe { std::alloc::dealloc(self.ptr.as_ptr(), self.layout) }
    }
}
fn options(direct: bool) -> OpenOptions {
    let mut o = OpenOptions::new();
    o.read(true).write(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if direct {
            o.custom_flags(libc::O_DIRECT);
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if direct {
            o.custom_flags(0x20000000);
        }
    }
    o
}
pub fn run(
    job: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
) -> Result<BenchmarkResult> {
    let p = prepare(job, cancel, emit)?;
    let origin = Instant::now();
    let mut results = vec![];
    let stages: Vec<(Test, String)> = match job.test {
        Test::CacheRecovery => vec![
            (Test::SustainedWrite, "Before recovery".into()),
            (Test::SustainedWrite, "After recovery".into()),
        ],
        Test::IoInterference => vec![
            (Test::RandomRead, "Isolated read baseline".into()),
            (Test::RandomWrite, "Isolated write baseline".into()),
            (Test::MixedIo, "Concurrent read/write".into()),
        ],
        _ => (0..job.config.iterations)
            .map(|i| {
                (
                    job.test,
                    format!("Iteration {}/{}", i + 1, job.config.iterations),
                )
            })
            .collect(),
    };
    if matches!(job.test, Test::CacheRecovery | Test::IoInterference)
        && p.budget.remaining() < (job.config.block_kib * 1024 * 2) as u64
    {
        return Err(Error::Invalid(
            "write budget must cover preparation and both write phases".into(),
        ));
    }
    for (index, (test, label)) in stages.iter().enumerate() {
        cancel.check()?;
        if job.test == Test::CacheRecovery && index == 1 {
            emit(Event::Phase(format!(
                "Recovery idle · {} seconds",
                job.config.recovery_seconds
            )));
            let wait = Instant::now();
            let mut monitor = crate::Monitor::new(job.config.thermal_limit_c);
            let mut heartbeat = Instant::now();
            while wait.elapsed() < Duration::from_secs(job.config.recovery_seconds) {
                cancel.check()?;
                monitor.check()?;
                if heartbeat.elapsed() >= Duration::from_secs(1) {
                    emit(Event::Phase(format!(
                        "Recovery idle · {} seconds remaining",
                        job.config
                            .recovery_seconds
                            .saturating_sub(wait.elapsed().as_secs())
                    )));
                    heartbeat = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if job.test == Test::CacheRecovery {
            p.budget.allowance(if index == 0 {
                p.budget.remaining() / 2
            } else {
                p.budget.remaining()
            });
        } else if job.test == Test::IoInterference {
            p.budget.allowance(if index == 1 {
                p.budget.remaining() / 2
            } else {
                p.budget.remaining()
            });
        } else {
            p.budget
                .allowance(p.budget.remaining() / (stages.len() - index) as u64);
        }
        emit(Event::Phase(label.clone()));
        let mut spec = job.clone();
        spec.test = *test;
        spec.config.iterations = 1;
        if job.test == Test::IoInterference {
            spec.config.queue_depth = if index == 2 {
                job.config.queue_depth.max(2)
            } else {
                1
            };
        }
        let offset = origin.elapsed().as_secs_f64();
        let mut observe = |event| match event {
            Event::Sample(mut sample) => {
                sample.elapsed_s += offset;
                emit(Event::Sample(sample));
            }
            Event::Phase(_) => {}
            other => emit(other),
        };
        let mut r = run_one(&spec, cancel, &mut observe, &p)?;
        if r.samples.is_empty() {
            return Err(Error::Safety(format!(
                "No completed I/O in {label}; the budget must cover preparation and at least one block per write phase"
            )));
        }
        for sample in &mut r.samples {
            sample.elapsed_s += offset;
        }
        results.push(r);
    }
    let mut all = vec![];
    for r in &results {
        all.extend(r.samples.iter().cloned());
    }
    let mut r = BenchmarkResult::new(
        job.test,
        job.config.clone(),
        results.first().map_or("MB/s", |r| r.unit.as_str()),
        job.test == Test::SyncLatency,
        all,
    );
    r.host_write_bytes = p.budget.used();
    r.implementation = results
        .first()
        .map(|r| r.implementation.clone())
        .unwrap_or_default();
    r.limitations = results.iter().flat_map(|r| r.limitations.clone()).collect();
    if job.test == Test::MixedIo {
        record_mix(&mut r);
    }
    r.limitations.sort();
    r.limitations.dedup();
    let total_duration: f64 = results.iter().map(|r| r.duration_s).sum();
    r.achieved_queue_depth = if total_duration > 0. {
        Some(
            results
                .iter()
                .map(|r| r.achieved_queue_depth.unwrap_or(0.) * r.duration_s)
                .sum::<f64>()
                / total_duration,
        )
    } else {
        None
    };
    let mut histogram = Histogram::<u64>::new(3).map_err(|e| Error::Invalid(e.to_string()))?;
    for result in &results {
        if let Some(l) = &result.latency {
            for &(us, count) in &l.histogram {
                let _ = histogram.record_n((us * 1000.).round().max(1.) as u64, count);
            }
        }
    }
    if !histogram.is_empty() {
        r.latency = Some(latency(&histogram));
    }
    for (i, result) in results.iter().enumerate() {
        r.metadata.insert(
            format!("Phase {} · {}", i + 1, stages[i].1),
            format!(
                "{}; mean {:.3} {}; {} read bytes; {} write bytes",
                result.implementation,
                result.summary.mean,
                result.unit,
                result
                    .metadata
                    .get("Read bytes")
                    .map_or("0", String::as_str),
                result
                    .metadata
                    .get("Write bytes")
                    .map_or("0", String::as_str)
            ),
        );
    }
    if job.test == Test::CacheRecovery {
        let before = results[0].summary.sustained;
        let after = results[1].summary.initial;
        r.metadata.insert("Recovery comparison".into(),format!("Before-idle sustained {before:.3} MB/s; after-idle initial {after:.3} MB/s; idle {} s",job.config.recovery_seconds));
        r.limitations.push("Recovery phases reuse the same prepared file and shared write budget. Recovery is an observed throughput change, not proof of SLC cache regeneration; prior allocations and preparation writes can alter device cache state.".into());
    }
    if job.test == Test::IoInterference {
        let mixed = &results[2];
        for (key, baseline) in [("Read bytes", &results[0]), ("Write bytes", &results[1])] {
            let bytes = mixed
                .metadata
                .get(key)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let rate = crate::rate(bytes, mixed.duration_s);
            let base = crate::rate(baseline.bytes, baseline.duration_s);
            if base > 0. {
                r.metadata.insert(
                    format!("{key} · interference retention (%)"),
                    format!("{:.2}", rate / base * 100.),
                );
            }
        }
        r.limitations.push("Read/write interference compares isolated QD1 baselines with the configured mixed ratio at QD>=2. Shared device work and changed effective read/write depth are both part of the interference condition.".into());
    }
    p.owned.close()?;
    Ok(r)
}
// Count completed blocks, excluding preparation writes and uncompleted requests.
fn record_mix(result: &mut BenchmarkResult) {
    let block = result.config.block_kib as u64 * 1024;
    let written: u64 = result.samples.iter().filter_map(|s| s.write_bytes).sum();
    let read: u64 = result.samples.iter().map(|s| s.bytes).sum::<u64>() - written;
    for (direction, bytes) in [("Read", read), ("Write", written)] {
        result
            .metadata
            .insert(format!("{direction} bytes"), bytes.to_string());
        result.metadata.insert(
            format!("{direction} operations"),
            (bytes / block).to_string(),
        );
    }
    if (1..100).contains(&result.config.read_percent) && (read == 0 || written == 0) {
        result.limitations.push("Incomplete mix. Only one I/O direction completed. This sample cannot represent the requested read/write mix.".into());
    }
}

fn latency(h: &Histogram<u64>) -> Latency {
    Latency {
        min_us: h.min() as f64 / 1000.,
        mean_us: h.mean() / 1000.,
        p50_us: h.value_at_quantile(0.5) as f64 / 1000.,
        p95_us: h.value_at_quantile(0.95) as f64 / 1000.,
        p99_us: h.value_at_quantile(0.99) as f64 / 1000.,
        p999_us: h.value_at_quantile(0.999) as f64 / 1000.,
        max_us: h.max() as f64 / 1000.,
        histogram: h
            .iter_recorded()
            .map(|v| {
                (
                    v.value_iterated_to() as f64 / 1000.,
                    v.count_since_last_iteration(),
                )
            })
            .collect(),
    }
}
struct Prepared {
    owned: tempfile::TempDir,
    path: std::path::PathBuf,
    expected: Aligned,
    budget: Arc<WriteBudget>,
    direct: bool,
    limitations: Vec<String>,
}
fn prepare(job: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<Prepared> {
    let c = &job.config;
    let file_size = c.file_mib * MIB;
    let block = c.block_kib * 1024;
    let blocks = file_size / block as u64;
    let file_size = blocks * block as u64;
    let free = hardware::space_for(&job.directory)
        .ok_or_else(|| Error::Safety("cannot determine free space on target filesystem".into()))?;
    if free < file_size + 1024 * MIB {
        return Err(Error::Safety(
            "test must preserve at least 1 GiB free space".into(),
        ));
    }
    let owned = tempfile::Builder::new()
        .prefix("flashtruth-")
        .tempdir_in(&job.directory)?;
    let path = owned.path().join("owned-benchmark.bin");
    let budget = Arc::new(WriteBudget::new(c.write_budget_mib * MIB));
    let mut expected = Aligned::new(block)?;
    let mut seed = c.seed;
    for chunk in expected.bytes_mut().chunks_mut(8) {
        let r = random(&mut seed).to_le_bytes();
        chunk.copy_from_slice(&r[..chunk.len()]);
    }
    emit(Event::Phase(format!(
        "Preparing {:.1} MiB; included in write budget",
        file_size as f64 / MIB as f64
    )));
    let mut prep = OpenOptions::new()
        .write(true)
        .read(true)
        .create_new(true)
        .open(&path)?;
    let mut preparation_monitor = crate::Monitor::new(c.thermal_limit_c);
    for _ in 0..blocks {
        cancel.check()?;
        preparation_monitor.check()?;
        budget.reserve(block as u64)?;
        prep.write_all(expected.bytes())?;
    }
    prep.sync_all()?;
    drop(prep);
    let mut direct = c.direct;
    let mut limitations=vec!["Queue depth uses concurrent blocking OS file operations on dedicated threads; it is not native io_uring/IOCP. Achieved depth is summed I/O residence time divided by measured wall time.".into(),"Direct I/O bypasses the OS data cache when supported, but does not bypass device caches. Throughput excludes preparation; reported host-write budget includes it.".into()];
    let mut probe = match options(direct).open(&path) {
        Ok(f) => f,
        Err(e) if direct => {
            direct = false;
            limitations.push(format!(
                "Direct I/O open unavailable ({:?}); buffered fallback.",
                e.kind()
            ));
            options(false).open(&path)?
        }
        Err(e) => return Err(e.into()),
    };
    let mut probe_buf = Aligned::new(block)?;
    if let Err(e) = probe.read_exact(probe_buf.bytes_mut()) {
        if direct {
            direct = false;
            limitations.push(format!(
                "Direct I/O rejected by filesystem ({:?}); buffered fallback.",
                e.kind()
            ));
        } else {
            return Err(e.into());
        }
    }
    drop(probe);
    if !direct {
        limitations.push("BUFFERED I/O: reads may be served from RAM; these measurements are not physical drive bandwidth.".into());
    }
    if platform::memory_filesystem(&job.directory) {
        limitations.push("MEMORY-BACKED FILESYSTEM: this target measures RAM-backed file I/O, not physical storage; accepting a direct-I/O flag does not change the backing medium.".into());
    }
    Ok(Prepared {
        owned,
        path,
        expected,
        budget,
        direct,
        limitations,
    })
}
// A single outstanding read needs neither a separate completion thread nor
// a channel wakeup for each cached block. Keep all elapsed time in the rate.
#[cfg(target_os = "linux")]
fn synchronous_reads(
    job: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    p: &Prepared,
) -> Result<Measurements> {
    use std::os::unix::fs::FileExt;

    let c = &job.config;
    let block = c.block_kib * 1024;
    let blocks = c.file_mib * MIB / block as u64;
    let file = options(p.direct).open(&p.path)?;
    let mut data = Aligned::new(block)?;
    let mut histogram = Histogram::<u64>::new(3).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut monitor = crate::Monitor::new(c.thermal_limit_c);
    monitor.check()?;
    let mut samples = Vec::new();
    let mut rng = c.seed.wrapping_add(1);
    let mut sequence = 0;
    let mut total_latency = 0u128;
    let mut last = Duration::ZERO;
    let duration = Duration::from_secs(c.seconds);
    let start = Instant::now();
    loop {
        let mut ops = 0;
        let mut latency = 0u128;
        let end = loop {
            cancel.check()?;
            monitor.check()?;
            let index = if job.test == Test::RandomRead {
                random(&mut rng) % blocks
            } else {
                sequence % blocks
            };
            let timer = Instant::now();
            file.read_exact_at(data.bytes_mut(), index * block as u64)?;
            let busy = timer.elapsed();
            let ns = busy.as_nanos().max(1) as u64;
            if c.verify && data.bytes() != p.expected.bytes() {
                return Err(Error::Validation("storage data mismatch".into()));
            }
            histogram
                .record(ns)
                .map_err(|e| Error::Invalid(e.to_string()))?;
            latency += u128::from(ns);
            ops += 1;
            sequence += 1;
            if c.intensity < 100 {
                crate::monitoring::pause(
                    cancel,
                    busy,
                    c.intensity,
                    duration.saturating_sub(start.elapsed()),
                )?;
            }
            let now = start.elapsed();
            if now >= duration || now - last >= Duration::from_millis(250) {
                break now;
            }
        };
        total_latency += latency;
        let reading = sample(
            job,
            end.as_secs_f64(),
            (end - last).as_secs_f64(),
            (ops * block as u64, 0),
            ops,
            latency,
            &monitor,
        );
        emit(Event::Sample(reading.clone()));
        samples.push(reading);
        last = end;
        if end >= duration {
            break;
        }
    }
    cancel.check()?;
    let bytes = sequence * block as u64;
    Ok(Measurements {
        samples,
        histogram,
        bytes,
        total_latency,
        elapsed: last.as_secs_f64(),
        read_bytes: bytes,
        write_bytes: 0,
    })
}

fn run_one(
    job: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    p: &Prepared,
) -> Result<BenchmarkResult> {
    let c = &job.config;
    let block = c.block_kib * 1024;
    let blocks = c.file_mib * MIB / block as u64;
    let path = &p.path;
    let expected = &p.expected;
    let budget = &p.budget;
    let direct = p.direct;
    let mut limitations = p.limitations.clone();
    cancel.check()?;
    emit(Event::Phase("Measuring completed I/O".into()));
    #[cfg(target_os = "linux")]
    if c.queue_depth == 1 && matches!(job.test, Test::SequentialRead | Test::RandomRead) {
        let measurements = synchronous_reads(job, cancel, emit, p)?;
        limitations.retain(|s| !s.starts_with("Queue depth uses"));
        return Ok(finish(
            job,
            measurements,
            budget,
            direct,
            limitations,
            "synchronous pread",
        ));
    }
    #[cfg(target_os = "linux")]
    if c.queue_depth > 1 && job.test != Test::SyncLatency {
        match io_uring::IoUring::new(c.queue_depth as u32) {
            Ok(ring) => {
                let measurements = uring::run(
                    ring,
                    job,
                    cancel,
                    emit,
                    path,
                    expected.bytes(),
                    budget,
                    direct,
                )?;
                limitations.retain(|s| !s.starts_with("Queue depth uses"));
                limitations.push("Native Linux io_uring; completion latency includes kernel queue residence through CQ observation. Outstanding buffers remain live until all requests drain.".into());
                let r = finish(job, measurements, budget, direct, limitations, "io_uring");
                return Ok(r);
            }
            Err(e) => limitations.push(format!(
                "io_uring unavailable ({:?}); using bounded blocking-thread fallback.",
                e.kind()
            )),
        }
    }
    #[cfg(windows)]
    if job.test != Test::SyncLatency {
        let m = iocp::run(job, cancel, emit, path, expected.bytes(), budget, direct)?;
        limitations.retain(|s| !s.starts_with("Queue depth uses"));
        limitations.push("Native Windows overlapped I/O with IOCP; cancellation uses CancelIoEx and drains completion packets before releasing buffers.".into());
        return Ok(finish(job, m, budget, direct, limitations, "IOCP"));
    }
    let start = Instant::now();
    let duration = Duration::from_secs(c.seconds * c.iterations as u64);
    let stop = Cancellation::default();
    let (tx, rx) = mpsc::sync_channel::<Result<(u64, u64, bool)>>(c.queue_depth * 4);
    let mut histogram = Histogram::<u64>::new(3).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut samples = vec![];
    let mut total_latency = 0u128;
    let mut measured_bytes = 0;
    let (mut read_bytes, mut write_bytes) = (0u64, 0u64);
    let mut monitor = crate::Monitor::new(c.thermal_limit_c);
    let mut failure = None;
    std::thread::scope(|scope| {
        for worker in 0..c.queue_depth {
            let tx = tx.clone();
            let path = &path;
            let expected = expected.bytes();
            let budget = &budget;
            let stop = &stop;
            scope.spawn(move || {
                let work = || -> Result<()> {
                    let mut f = options(direct).open(path)?;
                    let mut buffer = Aligned::new(block)?;
                    buffer.bytes_mut().copy_from_slice(expected);
                    let mut rng = c.seed.wrapping_add(worker as u64 + 1);
                    let mut sequence = worker as u64;
                    while start.elapsed() < duration {
                        cancel.check()?;
                        stop.check()?;
                        let random_access = matches!(
                            job.test,
                            Test::RandomRead | Test::RandomWrite | Test::MixedIo
                        );
                        let index = if random_access {
                            random(&mut rng) % blocks
                        } else {
                            let i = sequence % blocks;
                            sequence += c.queue_depth as u64;
                            i
                        };
                        let write = match job.test {
                            Test::SequentialWrite
                            | Test::RandomWrite
                            | Test::SustainedWrite
                            | Test::SyncLatency => true,
                            Test::MixedIo => random(&mut rng) % 100 >= c.read_percent as u64,
                            _ => false,
                        };
                        if write && budget.reserve(block as u64).is_err() {
                            break;
                        }
                        let timer = Instant::now();
                        f.seek(SeekFrom::Start(index * block as u64))?;
                        if write {
                            f.write_all(buffer.bytes())?;
                            if job.test == Test::SyncLatency {
                                f.sync_data()?;
                            }
                        } else {
                            f.read_exact(buffer.bytes_mut())?;
                        }
                        let nanos = timer.elapsed().as_nanos().max(1).min(u64::MAX as u128) as u64;
                        if !write && c.verify && buffer.bytes() != expected {
                            return Err(Error::Validation("storage data mismatch".into()));
                        }
                        if tx.send(Ok((nanos, block as u64, write))).is_err() {
                            break;
                        }
                        crate::monitoring::pause(
                            cancel,
                            Duration::from_nanos(nanos),
                            c.intensity,
                            duration.saturating_sub(start.elapsed()),
                        )?;
                    }
                    if c.verify {
                        f.seek(SeekFrom::Start(0))?;
                        f.read_exact(buffer.bytes_mut())?;
                        if buffer.bytes() != expected {
                            return Err(Error::Validation("post-run storage data mismatch".into()));
                        }
                    }
                    Ok(())
                };
                if let Err(e) = work() {
                    let _ = tx.send(Err(e));
                }
            });
        }
        drop(tx);
        let mut previous_writes = 0;
        let mut window = Instant::now();
        let mut bytes = 0;
        let mut ops = 0;
        let mut latency = 0u128;
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok((ns, n, write))) => {
                    if write {
                        write_bytes += n;
                    } else {
                        read_bytes += n;
                    }
                    let _ = histogram.record(ns);
                    bytes += n;
                    measured_bytes += n;
                    ops += 1;
                    latency += ns as u128;
                    total_latency += ns as u128;
                }
                Ok(Err(e)) => {
                    if failure.is_none() {
                        failure = Some(e);
                    }
                    stop.cancel();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if let Err(e) = monitor.check() {
                if failure.is_none() {
                    failure = Some(e);
                }
                stop.cancel();
            }
            if window.elapsed() >= Duration::from_millis(250) && ops > 0 {
                let s = sample(
                    job,
                    start.elapsed().as_secs_f64(),
                    window.elapsed().as_secs_f64(),
                    (bytes, write_bytes - previous_writes),
                    ops,
                    latency,
                    &monitor,
                );
                emit(Event::Sample(s.clone()));
                samples.push(s);
                previous_writes = write_bytes;
                bytes = 0;
                ops = 0;
                latency = 0;
                window = Instant::now();
            }
        }
        if ops > 0 {
            let s = sample(
                job,
                start.elapsed().as_secs_f64(),
                window.elapsed().as_secs_f64(),
                (bytes, write_bytes - previous_writes),
                ops,
                latency,
                &monitor,
            );
            emit(Event::Sample(s.clone()));
            samples.push(s);
        }
    });
    cancel.check()?;
    if let Some(e) = failure {
        return Err(e);
    }
    let elapsed = start.elapsed().as_secs_f64();
    options(false).open(path)?.sync_data()?;
    let r = finish(
        job,
        Measurements {
            samples,
            histogram,
            bytes: measured_bytes,
            total_latency,
            elapsed,
            read_bytes,
            write_bytes,
        },
        budget,
        direct,
        limitations,
        "blocking threads",
    );
    Ok(r)
}
struct Measurements {
    samples: Vec<Sample>,
    histogram: Histogram<u64>,
    bytes: u64,
    total_latency: u128,
    elapsed: f64,
    read_bytes: u64,
    write_bytes: u64,
}
fn finish(
    job: &Job,
    m: Measurements,
    budget: &WriteBudget,
    direct: bool,
    mut limitations: Vec<String>,
    backend: &str,
) -> BenchmarkResult {
    let c = &job.config;
    let Measurements {
        samples,
        histogram,
        bytes: measured_bytes,
        total_latency,
        elapsed,
        read_bytes,
        write_bytes,
    } = m;
    let block = c.block_kib * 1024;
    let lower = job.test == Test::SyncLatency;
    let mut r = BenchmarkResult::new(
        job.test,
        c.clone(),
        if lower { "µs" } else { "MB/s" },
        lower,
        samples,
    );
    r.metadata
        .insert("Read bytes".into(), read_bytes.to_string());
    r.metadata
        .insert("Write bytes".into(), write_bytes.to_string());
    r.bytes = measured_bytes;
    r.host_write_bytes = budget.used();
    r.achieved_queue_depth = Some(total_latency as f64 / 1e9 / elapsed);
    r.implementation = format!(
        "{} file I/O; {backend}; QD{}; {} KiB blocks",
        if direct { "Direct" } else { "Buffered" },
        c.queue_depth,
        c.block_kib
    );
    r.latency = Some(latency(&histogram));
    if !matches!(job.test, Test::SequentialRead | Test::RandomRead)
        && budget.used() + block as u64 > c.write_budget_mib * MIB
    {
        limitations
            .push("Write budget reached; execution stopped before the requested duration.".into());
    }
    if job.test == Test::SustainedWrite && r.summary.drop_index.is_none() {
        limitations.push("Cache boundary was not observed within the tested range. The file is reused cyclically; this is not a full-device cache-capacity measurement.".into());
    }
    r.limitations = limitations;
    r
}
fn sample(
    job: &Job,
    elapsed: f64,
    window: f64,
    (bytes, written): (u64, u64),
    ops: u64,
    latency: u128,
    monitor: &crate::Monitor,
) -> Sample {
    let us = latency as f64 / ops.max(1) as f64 / 1000.;
    Sample {
        elapsed_s: elapsed,
        value: if job.test == Test::SyncLatency {
            us
        } else {
            rate(bytes, window) / 1e6
        },
        bytes,
        operations: ops,
        write_bytes: Some(written),
        latency_us: Some(us),
        temperature_c: monitor.max_temperature,
        clock_mhz: monitor.clock,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_direction_counts_exclude_preparation_and_flag_one_sided_runs() {
        for (ratio, written, incomplete) in [
            (50, 0, true),
            (50, 8192, true),
            (50, 4096, false),
            (0, 8192, false),
            (100, 0, false),
        ] {
            let config = Config {
                block_kib: 4,
                read_percent: ratio,
                ..Default::default()
            };
            let sample = Sample {
                elapsed_s: 1.,
                value: 0.008192,
                bytes: 8192,
                operations: 2,
                write_bytes: Some(written),
                latency_us: None,
                temperature_c: None,
                clock_mhz: None,
            };
            let mut r = BenchmarkResult::new(Test::MixedIo, config, "MB/s", false, vec![sample]);
            r.host_write_bytes = MIB + written;
            record_mix(&mut r);
            assert_eq!(
                r.metadata["Read operations"],
                ((8192 - written) / 4096).to_string()
            );
            assert_eq!(r.metadata["Write operations"], (written / 4096).to_string());
            assert_eq!(
                r.limitations
                    .iter()
                    .any(|s| s.starts_with("Incomplete mix")),
                incomplete
            );
        }
    }

    #[test]
    fn budget_never_exceeds() {
        let b = WriteBudget::new(10);
        b.reserve(6).unwrap();
        assert!(b.reserve(5).is_err());
        b.reserve(4).unwrap();
        assert_eq!(b.used(), 10);
        assert!(b.reserve(u64::MAX).is_err());
    }
    #[test]
    fn concurrent_budget() {
        let b = WriteBudget::new(100);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..100 {
                        let _ = b.reserve(1);
                    }
                });
            }
        });
        assert_eq!(b.used(), 100);
    }
    #[test]
    fn phase_allowance_cannot_reset_total_budget() {
        let b = WriteBudget::new(100);
        b.reserve(20).unwrap();
        b.allowance(30);
        b.reserve(30).unwrap();
        assert!(b.reserve(1).is_err());
        assert_eq!(b.remaining(), 50);
        b.allowance(1000);
        b.reserve(50).unwrap();
        assert!(b.reserve(1).is_err());
        assert_eq!(b.used(), 100);
    }
    #[test]
    fn aligned() {
        let mut a = Aligned::new(8192).unwrap();
        assert_eq!(a.ptr.as_ptr() as usize % 4096, 0);
        a.bytes_mut()[8191] = 7;
        assert_eq!(a.bytes()[8191], 7);
    }
    #[test]
    fn bounded_storage_cleanup() {
        let d = tempfile::tempdir().unwrap();
        let user = d.path().join("keep.txt");
        std::fs::write(&user, "untouched").unwrap();
        let j = Job {
            test: Test::SequentialWrite,
            config: Config {
                seconds: 1,
                file_mib: 1,
                write_budget_mib: 2,
                block_kib: 4,
                direct: false,
                queue_depth: 2,
                ..Default::default()
            },
            directory: d.path().into(),
        };
        match run(&j, &Cancellation::default(), &mut |_| {}) {
            Ok(r) => {
                assert!(r.host_write_bytes <= 2 * MIB);
                assert_eq!(
                    r.samples
                        .iter()
                        .map(|s| s.write_bytes.unwrap())
                        .sum::<u64>(),
                    r.bytes
                );
                assert_eq!(r.host_write_bytes, r.bytes + MIB);
            }
            Err(Error::Safety(reason)) if reason.contains("thermal ceiling") => {
                eprintln!("Thermal safeguard stopped bounded storage test; verifying cleanup")
            }
            Err(e) => panic!("{e}"),
        }
        assert_eq!(std::fs::read_to_string(&user).unwrap(), "untouched");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
