use flashtruth_core::*;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::{
    hint::black_box,
    io::{Read, Write},
    time::Instant,
};
fn integer(mut state: u64, n: usize) -> u64 {
    for _ in 0..n {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state ^= state.rotate_left(17);
    }
    black_box(state)
}
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn dot_sse2(a: &[f64], b: &[f64]) -> f64 {
    use std::arch::x86_64::*;
    let mut sum = _mm_setzero_pd();
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 2 <= n {
        // Both unaligned loads are bounded by the checked slice lengths.
        let x = unsafe { _mm_loadu_pd(a.as_ptr().add(i)) };
        let y = unsafe { _mm_loadu_pd(b.as_ptr().add(i)) };
        sum = _mm_add_pd(sum, _mm_mul_pd(x, y));
        i += 2;
    }
    let mut out = [0.; 2];
    unsafe { _mm_storeu_pd(out.as_mut_ptr(), sum) };
    out.iter().sum::<f64>() + dot(&a[i..n], &b[i..n])
}
fn vector_dot(a: &[f64], b: &[f64]) -> f64 {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("sse2") {
        return unsafe { dot_sse2(a, b) };
    }
    dot(a, b)
}
pub fn run(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    emit(Event::Phase(
        "Generating deterministic CPU dataset v1".into(),
    ));
    let mut rng = j.config.seed;
    let source: Vec<u64> = (0..131072).map(|_| random(&mut rng)).collect();
    let data = bytemuck::cast_slice::<u64, u8>(&source);
    let a: Vec<f64> = (0..65536).map(|i| (i % 101) as f64 / 101.).collect();
    let b: Vec<f64> = (0..65536).map(|i| (i % 73) as f64 / 73.).collect();
    let dot_expected = dot(&a, &b);
    let hash_expected = Sha256::digest(data);
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data)?;
    let compressed = encoder.finish()?;
    let threads = if j.test == Test::IntegerMulti {
        j.config.threads
    } else {
        1
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| Error::Invalid(e.to_string()))?;
    let expected: Vec<u64> = (0..threads)
        .map(|i| integer(j.config.seed + i as u64, 500_000))
        .collect();
    let branch_expected = source.iter().fold(0u64, |sum, &v| {
        if v % 3 == 0 {
            sum.wrapping_add(v.rotate_left(3))
        } else if v % 5 == 0 {
            sum.wrapping_add(v.rotate_right(9))
        } else {
            sum ^ v
        }
    });
    let mut cache_expected = 0usize;
    for _ in 0..500_000 {
        cache_expected = source[cache_expected] as usize % source.len();
    }
    let mut matrix_expected = vec![0.; 128 * 128];
    if j.test == Test::Matrix {
        for i in 0..128 {
            for col in 0..128 {
                matrix_expected[i * 128 + col] =
                    (0..128).map(|k| a[i * 128 + k] * b[k * 128 + col]).sum();
            }
        }
    }
    let mut matrix = vec![0_f64; 128 * 128];
    let mut output = Vec::with_capacity(data.len());
    let unit = match j.test {
        Test::Compression | Test::Decompression | Test::Crypto => "MB/s",
        Test::Float | Test::Simd | Test::Matrix => "GFLOPS",
        Test::Sort => "elements/s",
        _ => "iterations/s",
    };
    let mut r = crate::measure(
        || {
            let mut sorted = if j.test == Test::Sort {
                source.clone()
            } else {
                vec![]
            };
            output.clear();
            matrix.fill(0.);
            let timer = Instant::now();
            let elapsed;
            let (amount, bytes, check) = match j.test {
                Test::IntegerSingle | Test::IntegerMulti => {
                    let result: Vec<_> = pool.install(|| {
                        (0..threads)
                            .into_par_iter()
                            .map(|i| integer(black_box(j.config.seed + i as u64), 500_000))
                            .collect()
                    });
                    elapsed = timer.elapsed().as_secs_f64();
                    (500_000. * threads as f64, 0, result == expected)
                }
                Test::Float => {
                    let mut x = black_box(0.25_f64);
                    for _ in 0..1_000_000 {
                        x = x.mul_add(0.999999, 0.000001);
                    }
                    let valid = black_box(x);
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        2_000_000. / 1e9,
                        0,
                        valid.is_finite()
                            && (valid - (1. - 0.75 * 0.999999_f64.powi(1_000_000))).abs() < 1e-7,
                    )
                }
                Test::Simd => {
                    let mut value = 0.;
                    for _ in 0..64 {
                        value = black_box(vector_dot(black_box(&a), black_box(&b)));
                    }
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        a.len() as f64 * 128. / 1e9,
                        0,
                        (value - dot_expected).abs() < 1e-7,
                    )
                }
                Test::Matrix => {
                    for i in 0..128 {
                        for k in 0..128 {
                            for col in 0..128 {
                                matrix[i * 128 + col] +=
                                    black_box(&a)[i * 128 + k] * black_box(&b)[k * 128 + col];
                            }
                        }
                    }
                    black_box(&matrix);
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        2. * 128_f64.powi(3) / 1e9,
                        0,
                        matrix
                            .iter()
                            .zip(&matrix_expected)
                            .all(|(x, y)| (x - y).abs() < 1e-9),
                    )
                }
                Test::Sort => {
                    sorted.sort_unstable();
                    black_box(&sorted);
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        sorted.len() as f64,
                        0,
                        sorted.windows(2).all(|w| w[0] <= w[1]),
                    )
                }
                Test::Compression => {
                    let mut e =
                        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
                    e.write_all(black_box(data))?;
                    output = e.finish()?;
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        data.len() as f64 / 1e6,
                        data.len() as u64,
                        !output.is_empty(),
                    )
                }
                Test::Decompression => {
                    let mut d = flate2::read::ZlibDecoder::new(black_box(compressed.as_slice()));
                    d.read_to_end(&mut output)?;
                    elapsed = timer.elapsed().as_secs_f64();
                    (data.len() as f64 / 1e6, data.len() as u64, output == data)
                }
                Test::Crypto => {
                    let h = Sha256::digest(black_box(data));
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        data.len() as f64 / 1e6,
                        data.len() as u64,
                        h == hash_expected,
                    )
                }
                Test::Branch => {
                    let mut count = 0u64;
                    for &v in black_box(&source) {
                        if v % 3 == 0 {
                            count = count.wrapping_add(v.rotate_left(3));
                        } else if v % 5 == 0 {
                            count = count.wrapping_add(v.rotate_right(9));
                        } else {
                            count ^= v;
                        }
                    }
                    black_box(count);
                    elapsed = timer.elapsed().as_secs_f64();
                    (source.len() as f64, 0, count == branch_expected)
                }
                Test::Cache => {
                    let mut index = 0usize;
                    for _ in 0..500_000 {
                        index = source[index] as usize % source.len();
                    }
                    black_box(index);
                    elapsed = timer.elapsed().as_secs_f64();
                    (500_000., 0, index == cache_expected)
                }
                _ => return Err(Error::Unsupported("CPU workload".into())),
            };
            if !check {
                return Err(Error::Validation("CPU output mismatch".into()));
            }
            if j.test == Test::Compression {
                let mut decoded = Vec::new();
                flate2::read::ZlibDecoder::new(output.as_slice()).read_to_end(&mut decoded)?;
                if decoded != data {
                    return Err(Error::Validation("compression round-trip mismatch".into()));
                }
            }
            Ok((amount / elapsed, bytes, 1, elapsed))
        },
        j,
        cancel,
        emit,
        unit,
        false,
    )?;
    r.implementation = format!(
        "{}; {threads} thread(s); dataset v1; {}",
        if cfg!(debug_assertions) {
            "Rust debug"
        } else {
            "Rust optimized"
        },
        if j.test == Test::Simd && cfg!(target_arch = "x86_64") {
            "SSE2 FP64"
        } else {
            "scalar/standard library"
        }
    );
    r.limitations.push("CPU batches include their required control flow and output barriers. Correctness comparisons run after the batch timer stops. Different tests have distinct native units and must not be compared as an overall score.".into());
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simd_matches_scalar() {
        let a: Vec<_> = (0..105).map(|i| i as f64 / 17.).collect();
        assert!((dot(&a, &a) - vector_dot(&a, &a)).abs() < 1e-9);
    }
    #[test]
    fn repeatable() {
        assert_eq!(integer(42, 1000), integer(42, 1000));
        assert_ne!(integer(42, 1000), integer(43, 1000));
    }
}
