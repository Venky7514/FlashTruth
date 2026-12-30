use crate::{BenchmarkResult, hardware::Hardware};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub title: String,
    pub severity: String,
    pub evidence: String,
    pub confidence: String,
    pub explanation: String,
    pub action: String,
}
fn finding(title: &str, evidence: String, explanation: &str, action: &str) -> Finding {
    Finding {
        title: title.into(),
        severity: "Warning".into(),
        evidence,
        confidence: "Medium".into(),
        explanation: explanation.into(),
        action: action.into(),
    }
}
pub fn analyze(r: &BenchmarkResult) -> Vec<Finding> {
    let mut f = vec![];
    let s = &r.summary;
    // Different experimental phases deliberately change workload conditions.
    let comparable = !matches!(
        r.test,
        crate::Test::IoInterference | crate::Test::CacheRecovery
    );
    if comparable && s.count >= 6 && s.retention_percent.is_some_and(|v| v < 70.0) {
        f.push(finding("Sustained performance degradation",format!("Initial {:.2}; sustained {:.2} {}; retention {:.1}%",s.initial,s.sustained,r.unit,s.retention_percent.unwrap_or_default()),"The last 20% of samples are slower than the first 20%. Temperature, background activity, power management and storage caching can contribute. This does not identify a cause.","Repeat under the same conditions and inspect the temperature curve."));
    }
    if comparable && s.mean > 0.0 && s.stddev / s.mean > 0.2 {
        f.push(finding(
            "Variable measurements",
            format!("Coefficient of variation {:.1}%", s.stddev / s.mean * 100.0),
            "Measurements vary substantially; a single average hides this variation.",
            "Close competing workloads and increase measurement duration.",
        ));
    }
    if comparable && let Some(i) = s.drop_index {
        f.push(finding("Sustained throughput drop",format!("Drop near {:.1} seconds, after {} measured bytes",r.samples[i].elapsed_s,r.samples[..i].iter().map(|s|s.bytes).sum::<u64>()),"Three consecutive samples fell below 70% of the previous three sample mean. A storage write cache boundary is one possible cause, not a confirmed diagnosis.","Compare temperature, buffered/direct mode, free space and repeat runs."));
    }
    if comparable && let Some(correlation) = r.analysis.temperature_correlation {
        let adverse = if r.lower_is_better {
            correlation > 0.65
        } else {
            correlation < -0.65
        };
        if adverse {
            let mut item = finding(
                "Performance correlates with measured temperature",
                format!("Pearson r={correlation:.3}; {} samples", r.samples.len()),
                "The available sensor is correlated with performance, but may not belong to the tested component. Correlation does not establish thermal throttling.",
                "Inspect component specific thermal limits, clocks and repeat under controlled background load.",
            );
            item.confidence = "Low".into();
            f.push(item);
        }
    }
    if let Some(load) = r.analysis.background_cpu_mean
        && load > 20.
        && !r.config.combined
    {
        f.push(finding("Background CPU activity",format!("Mean {:.1}% of total CPU capacity outside the worker and its helper processes",load),"Other processes were using CPU capacity during measurement, which can affect repeatability.","Close competing workloads and repeat the benchmark."));
    }
    if let Some(drop) = &r.analysis.cache_drop {
        f.push(finding("Write cache boundary candidate",format!("After {} measured write bytes; post drop {:.2} {}; post drop CV {:.1}%",drop.measured_write_boundary_bytes,drop.post_drop_mean,r.unit,drop.post_drop_cv*100.),"This is an effective boundary candidate within a cyclic file workload, not a physical SLC capacity measurement. Temperature, write amplification and firmware housekeeping may also explain the drop.","Compare the recovery experiment, thermal correlation and repeated runs. Increase the budget only after explicitly considering endurance."));
    }
    f
}
fn link_description(speed: Option<f64>, lanes: Option<u32>) -> String {
    let rate = speed
        .filter(|v| v.is_finite() && *v > 0.)
        .map_or_else(|| "speed unavailable".into(), |v| format!("{v} GT/s"));
    let width = lanes
        .filter(|v| *v > 0)
        .map_or_else(|| "lane count unavailable".into(), |n| format!("×{n}"));
    format!("{rate} · {width}")
}

pub fn health(h: &Hardware) -> Vec<Finding> {
    let mut f = vec![];
    for p in &h.pcie_links {
        if p.current_lanes
            .zip(p.maximum_lanes)
            .is_some_and(|(a, b)| a > 0 && a < b)
            || p.current_gt_s
                .zip(p.maximum_gt_s)
                .is_some_and(|(a, b)| a > 0. && a < b)
        {
            f.push(finding("PCIe link below reported capability",format!("{} · Current {} · Maximum {}", p.device, link_description(p.current_gt_s,p.current_lanes),link_description(p.maximum_gt_s,p.maximum_lanes)),"The observed negotiated link is below the device reported capability. Idle power saving, motherboard wiring and link training can affect this reading.","Check again under load and consult the motherboard slot specification before changing hardware."));
        }
    }
    let speeds: Vec<_> = h
        .memory_modules
        .iter()
        .filter_map(|m| m.configured_mt_s)
        .collect();
    if let (Some(min), Some(max)) = (speeds.iter().min(), speeds.iter().max())
        && min != max
    {
        f.push(finding("Different reported RAM module speeds",format!("Configured rates range from {min} to {max} MT/s"),"Firmware reports different configured rates. Firmware data can be incomplete and this alone does not establish an incorrect configuration.","Check the memory configuration in firmware and compare bandwidth measurements."));
    }
    for v in &h.volumes {
        if v.total > 0 && v.available as f64 / (v.total as f64) < 0.1 {
            f.push(finding(
                "Low available storage",
                format!(
                    "{:.1}% free on {} filesystem",
                    v.available as f64 / v.total as f64 * 100.,
                    v.filesystem
                ),
                "Low free space may restrict benchmark preparation and drive housekeeping.",
                "Free space before storage testing.",
            ));
        }
    }
    for (key, value) in &h.health {
        let warning = (key.ends_with("NVMe critical warnings") && value != "0x00")
            || (key.ends_with("NVMe media errors") && value.parse::<u128>().is_ok_and(|v| v > 0))
            || (key.ends_with("ue_count") && value.parse::<u64>().is_ok_and(|v| v > 0))
            || (key.ends_with("ErrorInfo") && value.parse::<u32>().is_ok_and(|v| v > 3))
            || ((key.ends_with("ReadErrorsUncorrected")
                || key.ends_with("WriteErrorsUncorrected"))
                && value.parse::<u64>().is_ok_and(|v| v > 0))
            || (key.contains("ATA SMART") && value.contains("NORMALIZED THRESHOLD FAILED"));
        if warning {
            let mut item = finding(
                "Hardware reported health warning",
                format!("{key}: {value}"),
                "A standardized health log or OS error counter reports an adverse condition. Historical counters do not alone establish a current failure.",
                "Back up important data and review the device manufacturer's diagnostic guidance.",
            );
            item.confidence = "High".into();
            f.push(item);
        }
    }
    if h.power_profile.as_deref() == Some("powersave") {
        f.push(finding("Power saving governor reported","CPU governor: powersave".into(),"Governor name alone does not prove reduced performance; behavior depends on the active driver.","Record the power policy when comparing sessions."));
    }
    f
}
pub fn outcome(o: &crate::reports::Outcome) -> Option<Finding> {
    if o.status != "Failed" {
        return None;
    }
    Some(Finding{title:format!("{} did not pass",o.test.name()),severity:"Error".into(),evidence:format!("{} reported error event(s), {:.2}s observed: {}",o.error_count,o.wall_seconds,o.message),confidence:"High for the reported failure; cause undetermined".into(),explanation:"A worker reported an error. Computation mismatches, device/driver faults, unavailable resources and software faults must be distinguished before attributing this to hardware instability.".into(),action:"Review the exact error and partial observations. Repeat only after resolving resource or thermal limits; investigate repeatable integrity mismatches.".into()})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pcie_observations_explain_partial_readings() {
        let h = Hardware {
            pcie_links: vec![crate::hardware::PcieLink {
                device: "GPU".into(),
                current_gt_s: Some(2.5),
                maximum_gt_s: Some(16.),
                current_lanes: None,
                maximum_lanes: Some(8),
            }],
            ..Default::default()
        };
        assert_eq!(
            health(&h)[0].evidence,
            "GPU · Current 2.5 GT/s · lane count unavailable · Maximum 16 GT/s · ×8"
        );
        assert_eq!(link_description(None, Some(4)), "speed unavailable · ×4");
    }
    #[test]
    fn deliberate_phase_changes_are_not_diagnosed_as_instability() {
        let samples = (0..12)
            .map(|i| crate::Sample {
                elapsed_s: i as f64 + 1.,
                value: if i < 6 { 100. } else { 10. },
                bytes: 0,
                operations: 0,
                write_bytes: None,
                latency_us: None,
                temperature_c: None,
                clock_mhz: None,
            })
            .collect();
        let mut r = BenchmarkResult::new(
            crate::Test::IoInterference,
            Default::default(),
            "MB/s",
            false,
            samples,
        );
        assert!(analyze(&r).is_empty());
        r.test = crate::Test::SustainedWrite;
        assert!(!analyze(&r).is_empty());
    }
    #[test]
    fn low_space() {
        let mut h = Hardware::default();
        h.volumes.push(crate::hardware::Volume {
            total: 100,
            available: 9,
            ..Default::default()
        });
        assert_eq!(health(&h).len(), 1);
    }
}
