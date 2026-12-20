//! Descriptive inference with explicit uncertainty; no manufacturer specifications are inferred.
use crate::{BenchmarkResult, Sample, random, statistics};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub mean_ci95: Option<[f64; 2]>,
    pub repeat_means: Vec<f64>,
    pub repeat_ci95: Option<[f64; 2]>,
    pub temperature_correlation: Option<f64>,
    pub clock_correlation: Option<f64>,
    pub cache_drop: Option<CacheDrop>,
    pub background_cpu_mean: Option<f64>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheDrop {
    pub sample_index: usize,
    pub elapsed_s: f64,
    pub measured_write_boundary_bytes: u64,
    pub post_drop_mean: f64,
    pub post_drop_cv: f64,
    pub stable_post_drop: bool,
}
/// Circular moving-block bootstrap, 512 deterministic resamples. Correlated
/// observations are resampled in blocks of ceil(sqrt(n)), not as independent points.
pub fn mean_ci(values: &[f64], seed: u64) -> Option<[f64; 2]> {
    let values: Vec<_> = values.iter().copied().filter(|x| x.is_finite()).collect();
    let n = values.len();
    if n < 4 {
        return None;
    }
    let block = (n as f64).sqrt().ceil() as usize;
    let mut rng = seed;
    let mut means = Vec::with_capacity(512);
    for _ in 0..512 {
        let mut sum = 0.;
        let mut count = 0;
        while count < n {
            let start = random(&mut rng) as usize % n;
            for j in 0..block.min(n - count) {
                sum += values[(start + j) % n];
            }
            count += block.min(n - count);
        }
        means.push(sum / n as f64);
    }
    means.sort_by(f64::total_cmp);
    Some([
        statistics::percentile(&means, 0.025),
        statistics::percentile(&means, 0.975),
    ])
}
pub fn pearson(pairs: &[(f64, f64)]) -> Option<f64> {
    let p: Vec<_> = pairs
        .iter()
        .copied()
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .collect();
    if p.len() < 6 {
        return None;
    }
    let n = p.len() as f64;
    let a = p.iter().map(|p| p.0).sum::<f64>() / n;
    let b = p.iter().map(|p| p.1).sum::<f64>() / n;
    let numerator = p.iter().map(|p| (p.0 - a) * (p.1 - b)).sum::<f64>();
    let denominator = (p.iter().map(|p| (p.0 - a).powi(2)).sum::<f64>()
        * p.iter().map(|p| (p.1 - b).powi(2)).sum::<f64>())
    .sqrt();
    if denominator > 0. {
        Some((numerator / denominator).clamp(-1., 1.))
    } else {
        None
    }
}
/// Student-t interval across independent repeat means, not within-run samples.
fn repeat_interval(v: &[f64]) -> Option<[f64; 2]> {
    if v.len() < 2 {
        return None;
    }
    let n = v.len();
    let mean = v.iter().sum::<f64>() / n as f64;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt();
    let t = [
        12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262,
    ][(n - 2).min(8)];
    let half = t * sd / (n as f64).sqrt();
    Some([mean - half, mean + half])
}
pub fn analyze(r: &BenchmarkResult) -> Analysis {
    let values: Vec<_> = r.samples.iter().map(|s| s.value).collect();
    let mut repeat_means = vec![];
    let phases: Vec<_> = r
        .phases
        .iter()
        .filter(|p| p.label.starts_with("Measurement ") || p.label.starts_with("Iteration "))
        .collect();
    for (i, p) in phases.iter().enumerate() {
        let end = phases
            .get(i + 1)
            .map_or(r.samples.len(), |p| p.sample_start);
        let start = p.sample_start.min(end);
        if end > start && end <= r.samples.len() {
            repeat_means.push(
                r.samples[start..end].iter().map(|s| s.value).sum::<f64>() / (end - start) as f64,
            );
        }
    }
    let cache_drop = if matches!(
        r.test,
        crate::Test::SustainedWrite | crate::Test::CacheRecovery
    ) {
        let end = if r.test == crate::Test::CacheRecovery {
            r.phases
                .iter()
                .find(|p| p.label.starts_with("Recovery idle"))
                .map_or(values.len(), |p| p.sample_start)
                .min(values.len())
        } else {
            values.len()
        };
        statistics::change_point(&values[..end]).and_then(|i| {
            let post = values.get(i..end)?;
            if post.len() < 3 {
                return None;
            }
            let stats = statistics::summarize(post, false);
            let cv = if stats.mean > 0. {
                stats.stddev / stats.mean
            } else {
                0.
            };
            Some(CacheDrop {
                sample_index: i,
                elapsed_s: r.samples[i].elapsed_s,
                measured_write_boundary_bytes: r.samples[..i].iter().map(|s| s.bytes).sum(),
                post_drop_mean: stats.mean,
                post_drop_cv: cv,
                stable_post_drop: post.len() >= 6 && cv < 0.15,
            })
        })
    } else {
        None
    };
    let background: Vec<_> = r
        .telemetry
        .iter()
        .filter_map(|t| t.background_cpu_percent.map(f64::from))
        .collect();
    Analysis {
        mean_ci95: mean_ci(&values, r.config.seed),
        repeat_ci95: repeat_interval(&repeat_means),
        repeat_means,
        temperature_correlation: pearson(
            &r.samples
                .iter()
                .filter_map(|s| s.temperature_c.map(|t| (t as f64, s.value)))
                .collect::<Vec<_>>(),
        ),
        clock_correlation: pearson(
            &r.samples
                .iter()
                .filter_map(|s| s.clock_mhz.map(|f| (f as f64, s.value)))
                .collect::<Vec<_>>(),
        ),
        cache_drop,
        background_cpu_mean: if background.is_empty() {
            None
        } else {
            Some(background.iter().sum::<f64>() / background.len() as f64)
        },
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheTransition {
    pub working_set_bytes: u64,
    pub before_ns: f64,
    pub after_ns: f64,
    pub likely_level: Option<String>,
    pub confidence: String,
}
/// Require a >=35% latency increase sustained for two subsequent working sets.
/// Attribute a level only if a discovered cache capacity falls between adjacent
/// working sets; TLB/page effects remain an alternative explanation.
pub fn cache_transitions(points: &[(u64, f64)], caches: &[(String, u64)]) -> Vec<CacheTransition> {
    let mut p = points.to_vec();
    p.retain(|(size, v)| *size > 0 && v.is_finite() && *v > 0.);
    p.sort_by_key(|p| p.0);
    let mut out = vec![];
    for w in p.windows(4) {
        let before = w[0].1;
        let after = (w[1].1 + w[2].1 + w[3].1) / 3.;
        if w[1..].iter().all(|p| p.1 > before * 1.35) {
            let level = caches
                .iter()
                .find(|(_, n)| *n >= w[0].0 && *n < w[1].0)
                .map(|(name, _)| name.clone());
            out.push(CacheTransition {
                working_set_bytes: w[1].0,
                before_ns: before,
                after_ns: after,
                likely_level: level,
                confidence: "Low: cache, TLB and prefetch effects can overlap".into(),
            });
        }
    }
    out
}
pub fn data_rate(samples: &[Sample]) -> Option<f64> {
    let duration = samples.last()?.elapsed_s;
    if duration > 0. {
        Some(samples.iter().map(|s| s.bytes as f64).sum::<f64>() / duration)
    } else {
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval() {
        assert_eq!(mean_ci(&[7.; 20], 42), Some([7., 7.]));
        assert_eq!(mean_ci(&[1., 2.], 42), None);
        assert_eq!(
            mean_ci(&[1., 2., 3., 4., 5.], 42),
            mean_ci(&[1., 2., 3., 4., 5.], 42)
        );
    }
    #[test]
    fn repeat_uncertainty() {
        assert_eq!(repeat_interval(&[3.]), None);
        assert_eq!(repeat_interval(&[3., 3., 3.]), Some([3., 3.]));
        let [lo, hi] = repeat_interval(&[1., 2., 3.]).unwrap();
        assert!(lo < 1. && hi > 3.);
    }
    #[test]
    fn recovery_gap_is_not_a_cache_boundary() {
        let mut r = BenchmarkResult::new(
            crate::Test::CacheRecovery,
            crate::Config::default(),
            "MB/s",
            false,
            (0..12)
                .map(|i| Sample {
                    elapsed_s: i as f64 + 1.,
                    value: if i < 6 { 100. } else { 20. },
                    bytes: 4096,
                    operations: 1,
                    write_bytes: None,
                    latency_us: None,
                    temperature_c: None,
                    clock_mhz: None,
                })
                .collect(),
        );
        r.phases.push(crate::PhaseAnnotation {
            label: "Recovery idle".into(),
            wall_s: 6.,
            sample_start: 6,
            elapsed_s: None,
        });
        assert!(analyze(&r).cache_drop.is_none());
    }
    #[test]
    fn correlation() {
        assert!(
            (pearson(
                &(0..10)
                    .map(|x| (x as f64, 2. * x as f64))
                    .collect::<Vec<_>>()
            )
            .unwrap()
                - 1.)
                .abs()
                < 1e-12
        );
        assert_eq!(pearson(&[(1., 2.); 10]), None);
    }
    #[test]
    fn transitions() {
        let p = [(16384, 1.), (32768, 3.), (65536, 3.1), (131072, 3.2)];
        let t = cache_transitions(&p, &[("L1".into(), 16384)]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].likely_level.as_deref(), Some("L1"));
    }
}
