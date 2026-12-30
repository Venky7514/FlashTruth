//! Windows overlapped file I/O with completion-port ownership and cancellation.
use super::*;
use std::{
    mem::ManuallyDrop,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_IO_PENDING, GetLastError, HANDLE, WAIT_TIMEOUT},
    Storage::FileSystem::{FILE_FLAG_NO_BUFFERING, FILE_FLAG_OVERLAPPED, ReadFile, WriteFile},
    System::IO::{CancelIoEx, CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED},
};
struct Port(HANDLE);
impl Drop for Port {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}
struct Slot {
    overlap: Box<OVERLAPPED>,
    buffer: Aligned,
    pending: bool,
    write: bool,
    started: Instant,
}
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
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
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_OVERLAPPED | if direct { FILE_FLAG_NO_BUFFERING } else { 0 });
    let file = options.open(path)?;
    let handle = file.as_raw_handle();
    // The port is owned here and the file remains open until all completions drain.
    let port = Port(unsafe { CreateIoCompletionPort(handle, ptr::null_mut(), 0, 1) });
    if port.0.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let slots: Result<Vec<_>> = (0..c.queue_depth)
        .map(|_| {
            let mut buffer = Aligned::new(block)?;
            buffer.bytes_mut().copy_from_slice(expected);
            Ok(Slot {
                overlap: Box::default(),
                buffer,
                pending: false,
                write: false,
                started: Instant::now(),
            })
        })
        .collect();
    // Fatal completion-port errors retain allocations until worker process exit;
    // freeing OVERLAPPED/buffers with outstanding kernel references is unsafe.
    let mut slots = ManuallyDrop::new(slots?);
    let mut histogram = Histogram::new(3).map_err(|e| Error::Invalid(e.to_string()))?;
    let mut samples = vec![];
    let mut monitor = crate::Monitor::new(c.thermal_limit_c);
    let start = Instant::now();
    let mut previous_writes = 0;
    let mut window = start;
    let mut seed = c.seed;
    let mut sequence = 0u64;
    let duration = Duration::from_secs(c.seconds * c.iterations as u64);
    let (
        mut bytes,
        mut ops,
        mut latency,
        mut total_bytes,
        mut total_latency,
        mut read_bytes,
        mut write_bytes,
    ) = (0u64, 0u64, 0u128, 0u64, 0u128, 0u64, 0u64);
    let mut outstanding = 0usize;
    let mut stopping = false;
    let mut cancelled = false;
    let mut failure = None;
    loop {
        let duty_start = Instant::now();
        if let Err(e) = cancel.check().and_then(|_| monitor.check()) {
            if failure.is_none() {
                failure = Some(e)
            }
            stopping = true;
        }
        stopping |= start.elapsed() >= duration;
        if failure.is_some() && !cancelled {
            unsafe { CancelIoEx(handle, ptr::null()) };
            cancelled = true;
        }
        if !stopping {
            for slot in slots.iter_mut() {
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
                *slot.overlap = OVERLAPPED::default();
                let offset = index * block as u64;
                slot.overlap.Anonymous.Anonymous.Offset = offset as u32;
                slot.overlap.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
                slot.started = Instant::now();
                slot.write = write;
                // Stable boxes and aligned allocations are retained until the IOCP
                // packet for this exact OVERLAPPED pointer is consumed.
                let success = unsafe {
                    if write {
                        WriteFile(
                            handle,
                            slot.buffer.bytes().as_ptr(),
                            block as u32,
                            ptr::null_mut(),
                            slot.overlap.as_mut(),
                        )
                    } else {
                        ReadFile(
                            handle,
                            slot.buffer.bytes_mut().as_mut_ptr(),
                            block as u32,
                            ptr::null_mut(),
                            slot.overlap.as_mut(),
                        )
                    }
                };
                if success == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                    failure = Some(Error::Io(std::io::Error::last_os_error()));
                    stopping = true;
                    break;
                }
                slot.pending = true;
                outstanding += 1;
            }
        }
        if outstanding == 0 {
            break;
        }
        let (mut transferred, mut key, mut pointer) = (0u32, 0usize, ptr::null_mut());
        let completed = unsafe {
            GetQueuedCompletionStatus(port.0, &mut transferred, &mut key, &mut pointer, 50)
        };
        let error = if completed == 0 {
            unsafe { GetLastError() }
        } else {
            0
        };
        if pointer.is_null() {
            if error == WAIT_TIMEOUT {
                continue;
            }
            return Err(Error::Io(std::io::Error::from_raw_os_error(error as i32)));
        }
        let slot = slots
            .iter_mut()
            .find(|s| ptr::eq(s.overlap.as_ref(), pointer))
            .ok_or_else(|| Error::Validation("unknown IOCP completion pointer".into()))?;
        if !slot.pending {
            return Err(Error::Validation("duplicate IOCP completion".into()));
        }
        slot.pending = false;
        outstanding -= 1;
        if completed == 0 {
            if failure.is_none() {
                failure = Some(Error::Io(std::io::Error::from_raw_os_error(error as i32)));
            }
            stopping = true;
            continue;
        }
        if transferred as usize != block {
            failure = Some(Error::Validation("short overlapped I/O completion".into()));
            stopping = true;
            continue;
        }
        let ns = slot
            .started
            .elapsed()
            .as_nanos()
            .max(1)
            .min(u64::MAX as u128) as u64;
        if !slot.write && c.verify && slot.buffer.bytes() != expected {
            failure = Some(Error::Validation("IOCP read verification mismatch".into()));
            stopping = true;
        }
        let _ = histogram.record(ns);
        bytes += block as u64;
        total_bytes += block as u64;
        ops += 1;
        latency += ns as u128;
        total_latency += ns as u128;
        if slot.write {
            write_bytes += block as u64
        } else {
            read_bytes += block as u64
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
    // No outstanding operations: safe to release every OVERLAPPED and buffer.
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
        let mut f = super::options(direct).open(path)?;
        let mut check = Aligned::new(block)?;
        f.read_exact(check.bytes_mut())?;
        if check.bytes() != expected {
            return Err(Error::Validation("IOCP post run data mismatch".into()));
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
