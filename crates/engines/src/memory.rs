use flashtruth_core::*;
use rayon::prelude::*;
use std::{hint::black_box, time::Instant};
/// Fisher-Yates permutation linked into a single cycle, preventing short cycles.
pub fn permutation(n: usize, seed: u64) -> Vec<usize> {
    let mut rng = seed;
    let mut order: Vec<_> = (0..n).collect();
    for i in (1..n).rev() {
        let k = random(&mut rng) as usize % (i + 1);
        order.swap(i, k);
    }
    let mut next = vec![0; n];
    for i in 0..n {
        next[order[i]] = order[(i + 1) % n];
    }
    next
}
pub fn run(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    emit(Event::Phase(
        "Allocating and faulting in bounded working set".into(),
    ));
    let n = (j.config.working_set_bytes() / 8) as usize;
    let mut rng = j.config.seed;
    let mut src: Vec<u64> = (0..n).map(|_| random(&mut rng)).collect();
    let mut dst = vec![0u64; n];
    let expected = src.iter().fold(0u64, |a, b| a.wrapping_add(*b));
    let next = if j.test == Test::PointerChase {
        permutation(n, j.config.seed)
    } else {
        vec![]
    };
    let mut chase_expected = 0usize;
    if j.test == Test::PointerChase {
        for _ in 0..1_000_000 % n {
            chase_expected = next[chase_expected];
        }
    }
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(j.config.threads)
        .build()
        .map_err(|e| Error::Invalid(e.to_string()))?;
    let lower = j.test == Test::PointerChase;
    let unit = if lower {
        "ns/access"
    } else if j.test == Test::Allocation {
        "allocations/s"
    } else {
        "GB/s"
    };
    let mut r = crate::measure(
        || {
            let timer = Instant::now();
            let (amount, bytes, ops, valid) = match j.test {
                Test::MemoryRead => {
                    let sum =
                        pool.install(|| src.par_iter().copied().reduce(|| 0, u64::wrapping_add));
                    black_box(sum);
                    (n as f64 * 8. / 1e9, n as u64 * 8, n as u64, sum == expected)
                }
                Test::MemoryWrite => {
                    pool.install(|| {
                        dst.par_iter_mut()
                            .for_each(|v| *v = black_box(0xa55aa55aa55aa55a))
                    });
                    black_box(&dst);
                    (n as f64 * 8. / 1e9, n as u64 * 8, n as u64, true)
                }
                Test::MemoryCopy => {
                    pool.install(|| {
                        dst.par_chunks_mut(65536)
                            .zip(src.par_chunks(65536))
                            .for_each(|(d, s)| d.copy_from_slice(black_box(s)))
                    });
                    black_box(&dst);
                    (n as f64 * 8. / 1e9, n as u64 * 8, n as u64, true)
                }
                Test::PointerChase => {
                    let mut index = black_box(0usize);
                    for _ in 0..1_000_000 {
                        index = next[index];
                    }
                    black_box(index);
                    (1_000_000., 0, 1_000_000, index == chase_expected)
                }
                Test::Allocation => {
                    for _ in 0..256 {
                        let v = vec![black_box(0u8); 65536];
                        black_box(v);
                    }
                    (256., 256 * 65536, 256, true)
                }
                Test::MemoryIntegrity => {
                    for (i, x) in src.iter_mut().enumerate() {
                        *x = (i as u64) ^ 0xa55a5aa5a55a5aa5;
                    }
                    black_box(&src);
                    let valid = src
                        .iter()
                        .enumerate()
                        .all(|(i, &x)| x == (i as u64) ^ 0xa55a5aa5a55a5aa5);
                    (n as f64 * 16. / 1e9, n as u64 * 16, n as u64, valid)
                }
                _ => return Err(Error::Unsupported("memory workload".into())),
            };
            let elapsed = timer.elapsed().as_secs_f64();
            if !valid {
                return Err(Error::Validation("memory mismatch".into()));
            }
            if j.test == Test::MemoryCopy && src != dst {
                return Err(Error::Validation("copy mismatch".into()));
            }
            if j.test == Test::MemoryWrite && dst.iter().any(|&v| v != 0xa55aa55aa55aa55a) {
                return Err(Error::Validation("write mismatch".into()));
            }
            Ok((
                if lower {
                    elapsed * 1e9 / amount
                } else {
                    amount / elapsed
                },
                bytes,
                ops,
                elapsed,
            ))
        },
        j,
        cancel,
        emit,
        unit,
        lower,
    )?;
    r.implementation = format!(
        "{} KiB working set; {} thread{} (pointer chase and allocation are single threaded)",
        j.config.working_set_bytes() / 1024,
        j.config.threads,
        if j.config.threads == 1 { "" } else { "s" }
    );
    r.limitations.push("Copy bandwidth counts payload bytes once; physical memory traffic may be higher. Working sets may reside in cache. Integrity testing within the OS covers only this process's allocation, not all installed RAM, ECC paths or firmware reservations.".into());
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permutation_visits_all() {
        let p = permutation(1024, 42);
        let mut seen = vec![false; 1024];
        let mut i = 0;
        for _ in 0..1024 {
            assert!(!seen[i]);
            seen[i] = true;
            i = p[i];
        }
        assert_eq!(i, 0);
        assert!(seen.into_iter().all(|v| v));
    }
}
