use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub median: f64,
    pub stddev: f64,
    pub p95: f64,
    pub p99: f64,
    pub p999: f64,
    pub initial: f64,
    pub sustained: f64,
    pub retention_percent: Option<f64>,
    pub outlier_indices: Vec<usize>,
    pub drop_index: Option<usize>,
}
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let x = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = x.floor() as usize;
    let hi = x.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * x.fract()
}
/// Two adjacent non-overlapping windows, each at least three samples.
/// A candidate drop must exceed 30% and persist throughout the second window.
pub fn change_point(values: &[f64]) -> Option<usize> {
    let w = 3;
    if values.len() < w * 2 {
        return None;
    }
    (w..=values.len() - w).find(|&i| {
        let before = values[i - w..i].iter().sum::<f64>() / w as f64;
        before > 0.0 && values[i..i + w].iter().all(|&v| v < before * 0.7)
    })
}
pub fn summarize(values: &[f64], lower: bool) -> Summary {
    let mut v: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if v.is_empty() {
        return Summary::default();
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let mean = v.iter().sum::<f64>() / n as f64;
    let stddev = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64).sqrt();
    let finite: Vec<_> = values.iter().copied().filter(|v| v.is_finite()).collect();
    let w = (n / 5).max(1);
    let initial = finite[..w].iter().sum::<f64>() / w as f64;
    let sustained = finite[n - w..].iter().sum::<f64>() / w as f64;
    let base = if lower { sustained } else { initial };
    let numerator = if lower { initial } else { sustained };
    let q1 = percentile(&v, 0.25);
    let q3 = percentile(&v, 0.75);
    let iqr = q3 - q1;
    Summary {
        count: n,
        min: v[0],
        max: v[n - 1],
        mean,
        median: percentile(&v, 0.5),
        stddev,
        p95: percentile(&v, 0.95),
        p99: percentile(&v, 0.99),
        p999: percentile(&v, 0.999),
        initial,
        sustained,
        retention_percent: if base > 0.0 {
            Some(numerator / base * 100.0)
        } else {
            None
        },
        outlier_indices: values
            .iter()
            .enumerate()
            .filter_map(|(i, &x)| {
                if x < q1 - 1.5 * iqr || x > q3 + 1.5 * iqr {
                    Some(i)
                } else {
                    None
                }
            })
            .collect(),
        drop_index: if lower { None } else { change_point(&finite) },
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statistics() {
        let s = summarize(&[1., 2., 3., 4., 5.], false);
        assert_eq!(s.mean, 3.);
        assert_eq!(s.median, 3.);
        assert!((s.stddev - 2_f64.sqrt()).abs() < 1e-9);
        assert_eq!(percentile(&[1., 2., 3.], 0.95), 2.9);
    }
    #[test]
    fn retention() {
        assert_eq!(
            summarize(&[100., 100., 50., 50., 50.], false).retention_percent,
            Some(50.)
        );
        assert_eq!(
            summarize(&[100., 100., 50., 50., 50.], true).retention_percent,
            Some(200.)
        );
        assert_eq!(summarize(&[0.], false).retention_percent, None);
    }
    #[test]
    fn sustained_drop() {
        assert_eq!(change_point(&[100., 100., 100., 60., 60., 60.]), Some(3));
        assert_eq!(change_point(&[100., 100., 100., 60., 100., 100.]), None);
    }
    #[test]
    fn empty_nonfinite() {
        assert_eq!(summarize(&[f64::NAN], false).count, 0);
        assert_eq!(percentile(&[], 0.5), 0.);
    }
}
