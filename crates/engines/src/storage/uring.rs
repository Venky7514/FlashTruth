//! Native asynchronous file I/O. Each slot owns a stable, aligned allocation.
use super::*;
use io_uring::{opcode, types};
use std::{mem::ManuallyDrop, os::fd::AsRawFd, path::Path};
struct Slot {
    buffer: Aligned,
    pending: bool,
    write: bool,
    started: Instant,
}
#[allow(clippy::too_many_arguments)] // Private backend receives the already validated, owned resources.
pub(super) fn run(
    mut ring: io_uring::IoUring,
    job: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    path: &Path,
    expected: &[u8],
    budget: &WriteBudget,
    direct: bool,
) -> Result<Measurements> {
    let c = &job.config;
    let block = expected.len();
    let blocks = c.file_mib * MIB / block as u64;
    let file = options(direct).open(path)?;
    let slots: Result<Vec<_>> = (0..c.queue_depth)
        .map(|_| {
            let mut buffer = Aligned::new(block)?;
            buffer.bytes_mut().copy_from_slice(expected);
            Ok(Slot {
                buffer,
                pending: false,
                write: false,
                started: Instant::now(),
            })
        })
        .collect();
    // On an unrecoverable ring submission error, the process-local allocations
    // deliberately remain allocated until process exit. Releasing them while a
    // kernel request may still reference them would violate the I/O API contract.
    // Ordinary completion, validation failure and cooperative cancellation drain
    // all requests and explicitly drop this container below.
    let mut slots = ManuallyDrop::new(slots?);
    let mut histogram = Histogram::new(3).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut samples = vec![];
    let mut monitor = crate::Monitor::new(c.thermal_limit_c);
    let start = Instant::now();
    let mut previous_writes = 0;
    let mut window = start;
    let mut seed = c.seed;
    let mut sequence = 0u64;
    let (mut bytes, mut ops, mut latency, mut total_bytes, mut total_latency) =
        (0, 0, 0u128, 0, 0u128);
    let (mut read_bytes, mut write_bytes) = (0u64, 0u64);
    let mut outstanding = 0usize;
    let mut stopping = false;
    let mut failure = None;
    loop {
        let duty_start = Instant::now();
        if let Err(e) = cancel.check().and_then(|_| monitor.check()) {
            if failure.is_none() {
                failure = Some(e)
            }
            stopping = true;
        }
        stopping |= start.elapsed() >= Duration::from_secs(c.seconds * c.iterations as u64);
        if !stopping {
            for (i, slot) in slots.iter_mut().enumerate() {
                if slot.pending {
                    continue;
                }
                let index = if matches!(
                    job.test,
                    Test::RandomRead | Test::RandomWrite | Test::MixedIo
                ) {
                    random(&mut seed) % blocks
                } else {
                    let n = sequence % blocks;
                    sequence += 1;
                    n
                };
                let write = match job.test {
                    Test::SequentialWrite | Test::RandomWrite | Test::SustainedWrite => true,
                    Test::MixedIo => random(&mut seed) % 100 >= c.read_percent as u64,
                    _ => false,
                };
                if write && budget.reserve(block as u64).is_err() {
                    stopping = true;
                    break;
                }
                let entry = if write {
                    opcode::Write::new(
                        types::Fd(file.as_raw_fd()),
                        slot.buffer.bytes().as_ptr(),
                        block as u32,
                    )
                    .offset(index * block as u64)
                    .build()
                } else {
                    opcode::Read::new(
                        types::Fd(file.as_raw_fd()),
                        slot.buffer.bytes_mut().as_mut_ptr(),
                        block as u32,
                    )
                    .offset(index * block as u64)
                    .build()
                }
                .user_data(i as u64);
                slot.started = Instant::now();
                slot.write = write;
                // The buffer and descriptor outlive every submitted request. A
                // slot is not touched/reused until its completion is observed.
                unsafe { ring.submission().push(&entry) }.map_err(|_| {
                    Error::Validation("io_uring submission queue unexpectedly full".into())
                })?;
                slot.pending = true;
                outstanding += 1;
            }
        }
        if outstanding == 0 {
            break;
        }
        ring.submit_and_wait(1)?;
        for completion in ring.completion() {
            let index = completion.user_data() as usize;
            let slot = slots.get_mut(index).ok_or_else(|| {
                Error::Validation("invalid io_uring completion identifier".into())
            })?;
            if !slot.pending {
                return Err(Error::Validation("duplicate io_uring completion".into()));
            }
            slot.pending = false;
            outstanding -= 1;
            let ns = slot
                .started
                .elapsed()
                .as_nanos()
                .max(1)
                .min(u64::MAX as u128) as u64;
            let result = completion.result();
            if result < 0 {
                if failure.is_none() {
                    failure = Some(Error::Io(std::io::Error::from_raw_os_error(-result)));
                }
                stopping = true;
                continue;
            }
            if result as usize != block {
                if failure.is_none() {
                    failure = Some(Error::Validation(
                        "short asynchronous I/O completion".into(),
                    ));
                }
                stopping = true;
                continue;
            }
            if !slot.write && c.verify && slot.buffer.bytes() != expected {
                if failure.is_none() {
                    failure = Some(Error::Validation(
                        "asynchronous data verification mismatch".into(),
                    ));
                }
                stopping = true;
            }
            let _ = histogram.record(ns);
            bytes += block as u64;
            total_bytes += block as u64;
            if slot.write {
                write_bytes += block as u64;
            } else {
                read_bytes += block as u64;
            }
            ops += 1;
            latency += ns as u128;
            total_latency += ns as u128;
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
            (bytes, ops, latency) = (0, 0, 0);
            window = Instant::now();
        }
        if !stopping {
            let remaining = Duration::from_secs(c.seconds * c.iterations as u64)
                .saturating_sub(start.elapsed());
            if let Err(e) =
                crate::monitoring::pause(cancel, duty_start.elapsed(), c.intensity, remaining)
            {
                failure = Some(e);
                stopping = true;
            }
        }
    }
    // All in-flight entries have completed. No kernel operation can reference
    // these buffers now, so dropping the backing allocations is safe.
    unsafe { ManuallyDrop::drop(&mut slots) };
    if let Some(e) = failure {
        return Err(e);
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
    let elapsed = start.elapsed().as_secs_f64();
    file.sync_data()?;
    if c.verify {
        let mut f = options(direct).open(path)?;
        let mut check = Aligned::new(block)?;
        f.read_exact(check.bytes_mut())?;
        if check.bytes() != expected {
            return Err(Error::Validation(
                "asynchronous post run integrity mismatch".into(),
            ));
        }
    }
    Ok(Measurements {
        samples,
        histogram,
        bytes: total_bytes,
        total_latency,
        elapsed,
        read_bytes,
        write_bytes,
    })
}
