//! Streaming filesystem workloads. RAM use is independent of dataset size.
use crate::{Monitor, storage::WriteBudget};
use flashtruth_core::*;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};
const CHUNK: usize = 64 * 1024;
fn create(path: &Path) -> Result<File> {
    Ok(File::options().write(true).create_new(true).open(path)?)
}
fn transfer(
    input: &mut impl Read,
    output: &mut impl Write,
    cancel: &Cancellation,
    monitor: &mut Monitor,
) -> Result<u64> {
    let mut buffer = [0u8; CHUNK];
    let mut total = 0;
    loop {
        cancel.check()?;
        monitor.check()?;
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n])?;
        total += n as u64;
    }
    Ok(total)
}
fn digest(path: &Path, cancel: &Cancellation, monitor: &mut Monitor) -> Result<Vec<u8>> {
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; CHUNK];
    loop {
        cancel.check()?;
        monitor.check()?;
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().to_vec())
}
pub fn run(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    let size = j.config.file_mib * MIB;
    let compressed_bound = size + size / 1000 + 65536;
    let free = hardware::space_for(&j.directory)
        .ok_or_else(|| Error::Safety("free space unavailable".into()))?;
    if free < 3 * compressed_bound + 1024 * MIB {
        return Err(Error::Safety("must preserve 1 GiB free space".into()));
    }
    let dir = tempfile::Builder::new()
        .prefix("flashtruth-files-")
        .tempdir_in(&j.directory)?;
    let source = dir.path().join("source.bin");
    let archive = dir.path().join("source.gz");
    let output = dir.path().join("output");
    let budget = WriteBudget::new(j.config.write_budget_mib * MIB);
    let mut monitor = Monitor::new(j.config.thermal_limit_c);
    monitor.check()?;
    emit(Event::Phase(
        "Preparing streaming filesystem dataset v2".into(),
    ));
    let mut rng = j.config.seed;
    let data: Vec<u8> = (0..CHUNK).map(|_| random(&mut rng) as u8).collect();
    budget.reserve(size)?;
    let mut file = create(&source)?;
    let mut remaining = size;
    while remaining > 0 {
        cancel.check()?;
        monitor.check()?;
        let n = remaining.min(CHUNK as u64) as usize;
        file.write_all(&data[..n])?;
        remaining -= n as u64;
    }
    file.sync_all()?;
    drop(file);
    let expected = digest(&source, cancel, &mut monitor)?;
    if j.test == Test::FileExtract {
        budget.reserve(compressed_bound)?;
        let mut encoder = GzEncoder::new(create(&archive)?, Compression::default());
        transfer(
            &mut File::open(&source)?,
            &mut encoder,
            cancel,
            &mut monitor,
        )?;
        encoder.finish()?.sync_all()?;
    }
    emit(Event::Phase(
        "Warm-up: 4 KiB filesystem and codec roundtrip".into(),
    ));
    budget.reserve(4096)?;
    let mut warm = create(&output)?;
    warm.write_all(&data[..4096])?;
    drop(warm);
    if std::fs::read(&output)? != data[..4096] {
        return Err(Error::Validation("file warm-up mismatch".into()));
    }
    std::fs::remove_file(&output)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&data[..4096])?;
    let encoded = encoder.finish()?;
    let mut decoded = Vec::new();
    GzDecoder::new(&encoded[..]).read_to_end(&mut decoded)?;
    if decoded != data[..4096] {
        return Err(Error::Validation("codec warm-up mismatch".into()));
    }
    let start = Instant::now();
    let mut samples = vec![];
    let mut exhausted = false;
    for iteration in 1..=j.config.iterations {
        emit(Event::Phase(format!(
            "Measurement {iteration}/{}",
            j.config.iterations
        )));
        let phase = Instant::now();
        while phase.elapsed() < Duration::from_secs(j.config.seconds) {
            cancel.check()?;
            monitor.check()?;
            let reservation = if j.test == Test::FileCompress {
                compressed_bound
            } else {
                size
            };
            if budget.reserve(reservation).is_err() {
                exhausted = true;
                break;
            }
            let busy = Instant::now();
            let timer = Instant::now();
            let mut operations = 1;
            match j.test {
                Test::FileCompress => {
                    let mut encoder = GzEncoder::new(create(&output)?, Compression::default());
                    transfer(
                        &mut File::open(&source)?,
                        &mut encoder,
                        cancel,
                        &mut monitor,
                    )?;
                    encoder.finish()?;
                }
                Test::FileExtract => {
                    transfer(
                        &mut GzDecoder::new(File::open(&archive)?),
                        &mut create(&output)?,
                        cancel,
                        &mut monitor,
                    )?;
                }
                Test::SmallFiles => {
                    operations = u64::from(j.config.file_count);
                    for i in 0..operations {
                        cancel.check()?;
                        monitor.check()?;
                        let n = size / operations + u64::from(i < size % operations);
                        let mut file = create(&dir.path().join(format!("small-{i}")))?;
                        let mut left = n;
                        while left > 0 {
                            let count = left.min(CHUNK as u64) as usize;
                            file.write_all(&data[..count])?;
                            left -= count as u64;
                            cancel.check()?;
                            monitor.check()?;
                        }
                    }
                }
                _ => {
                    transfer(
                        &mut File::open(&source)?,
                        &mut create(&output)?,
                        cancel,
                        &mut monitor,
                    )?;
                }
            }
            let elapsed = timer.elapsed().as_secs_f64();
            if j.test == Test::SmallFiles {
                for i in 0..operations {
                    let path = dir.path().join(format!("small-{i}"));
                    let expected_size = size / operations + u64::from(i < size % operations);
                    let mut file = File::open(&path)?;
                    let mut buffer = [0u8; CHUNK];
                    let mut left = expected_size;
                    while left > 0 {
                        cancel.check()?;
                        monitor.check()?;
                        let count = left.min(CHUNK as u64) as usize;
                        file.read_exact(&mut buffer[..count])?;
                        if buffer[..count] != data[..count] {
                            return Err(Error::Validation("small file mismatch".into()));
                        }
                        left -= count as u64;
                    }
                    if file.metadata()?.len() != expected_size {
                        return Err(Error::Validation("small file length mismatch".into()));
                    }
                    drop(file);
                    std::fs::remove_file(path)?;
                }
            } else {
                let check = if j.test == Test::FileCompress {
                    // Decode into a hashing sink, never another unbudgeted file.
                    let mut hash = HashWriter(Sha256::new());
                    let n = transfer(
                        &mut GzDecoder::new(File::open(&output)?),
                        &mut hash,
                        cancel,
                        &mut monitor,
                    )?;
                    if n != size {
                        return Err(Error::Validation("archive length mismatch".into()));
                    }
                    hash.0.finalize().to_vec()
                } else {
                    digest(&output, cancel, &mut monitor)?
                };
                if check != expected {
                    return Err(Error::Validation("file content mismatch".into()));
                }
                std::fs::remove_file(&output)?;
            }
            let sample = Sample {
                elapsed_s: start.elapsed().as_secs_f64(),
                value: if j.test == Test::SmallFiles {
                    operations as f64 / elapsed
                } else {
                    rate(size, elapsed) / 1e6
                },
                bytes: size,
                operations,
                write_bytes: None,
                latency_us: None,
                temperature_c: monitor.max_temperature,
                clock_mhz: monitor.clock,
            };
            emit(Event::Sample(sample.clone()));
            samples.push(sample);
            crate::monitoring::pause(
                cancel,
                busy.elapsed(),
                j.config.intensity,
                Duration::from_secs(j.config.seconds).saturating_sub(phase.elapsed()),
            )?;
        }
        if exhausted {
            break;
        }
    }
    let mut r = BenchmarkResult::new(
        j.test,
        j.config.clone(),
        if j.test == Test::SmallFiles {
            "files/s"
        } else {
            "MB/s"
        },
        false,
        samples,
    );
    r.host_write_bytes = budget.used();
    r.implementation =
        "Streaming filesystem dataset v2; gzip DEFLATE level 6; 64 KiB buffers".into();
    r.metadata.insert("Dataset bytes".into(), size.to_string());
    r.metadata.insert(
        "Files per measured batch".into(),
        if j.test == Test::SmallFiles {
            j.config.file_count
        } else {
            1
        }
        .to_string(),
    );
    r.metadata.insert("Seed".into(), j.config.seed.to_string());
    r.limitations.push("Buffered file operations, including open/close and cooperative checks; OS cache may dominate. Dataset repeats a seeded 64 KiB block. Reported MB/s uses uncompressed payload bytes. SHA-256 verification and deletion are outside timing. Preparation and 4 KiB warm-up writes count toward the cap; gzip output reserves a conservative upper bound. No physical-media bandwidth claim.".into());
    if exhausted {
        r.limitations.push(
            "Write budget ended the run before all requested time/iterations completed.".into(),
        );
    }
    dir.close()?;
    Ok(r)
}
struct HashWriter(Sha256);
impl Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streaming_transfer_has_no_64_mib_limit() {
        let mut input = std::io::repeat(0x5a).take(65 * MIB + 17);
        let mut output = std::io::sink();
        let count = transfer(
            &mut input,
            &mut output,
            &Cancellation::default(),
            &mut Monitor::new(110.),
        )
        .unwrap();
        assert_eq!(count, 65 * MIB + 17);
    }
    #[test]
    fn transfer_propagates_disconnection() {
        struct Disconnected;
        impl Read for Disconnected {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotConnected,
                    "test device removed",
                ))
            }
        }
        let result = transfer(
            &mut Disconnected,
            &mut std::io::sink(),
            &Cancellation::default(),
            &mut Monitor::new(110.),
        );
        assert!(result.is_err());
    }
    #[test]
    fn cancelled_transfer_never_writes() {
        let cancel = Cancellation::default();
        cancel.cancel();
        let mut output = vec![];
        assert!(matches!(
            transfer(
                &mut &b"input"[..],
                &mut output,
                &cancel,
                &mut Monitor::new(110.)
            ),
            Err(Error::Cancelled)
        ));
        assert!(output.is_empty());
    }
}
