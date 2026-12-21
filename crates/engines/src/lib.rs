pub mod cpu;
mod file_workloads;
pub mod gpu;
mod helpers;
pub mod memory;
pub mod monitoring;
pub mod storage;
pub mod workloads;
use flashtruth_core::*;
use std::time::{Duration, Instant};
pub struct Engine;
impl Benchmark for Engine {
    fn run(
        &self,
        job: &Job,
        cancel: &Cancellation,
        emit: &mut dyn FnMut(Event),
    ) -> Result<BenchmarkResult> {
        job.config.validate()?;
        cancel.check()?;
        Monitor::new(job.config.thermal_limit_c).check()?;
        let available = hardware::available_memory();
        let required = job.test.resource_bytes(&job.config);
        if required > available / 2 {
            return Err(Error::Safety(format!(
                "allocation estimate {required} bytes exceeds half available memory ({available})"
            )));
        }
        let sampler = monitoring::Sampler::start();
        let origin = Instant::now();
        let mut phases: Vec<PhaseAnnotation> = vec![];
        let mut telemetry = vec![];
        let mut count = 0usize;
        let mut observe = |event: Event| {
            for sample in sampler.samples.try_iter() {
                emit(Event::Telemetry(sample.clone()));
                telemetry.push(sample);
            }
            match &event {
                Event::Phase(label) => phases.push(PhaseAnnotation {
                    label: label.clone(),
                    wall_s: origin.elapsed().as_secs_f64(),
                    sample_start: count,
                    elapsed_s: None,
                }),
                Event::Sample(sample) => {
                    if let Some(phase) = phases.last_mut()
                        && phase.elapsed_s.is_none()
                    {
                        phase.elapsed_s = Some(sample.elapsed_s);
                    }
                    count += 1;
                }
                _ => {}
            }
            emit(event);
        };
        let mut r = match job.test.category() {
            Category::Storage => storage::run(job, cancel, &mut observe),
            Category::Cpu => cpu::run(job, cancel, &mut observe),
            Category::Memory => memory::run(job, cancel, &mut observe),
            Category::Gpu => gpu::run(job, cancel, &mut observe),
            Category::Workloads => workloads::run(job, cancel, &mut observe),
        }?;
        if r.samples.is_empty() {
            return Err(Error::Safety("No measurement completed within the configured limits; increase the write budget beyond preparation when testing writes.".into()));
        }
        if cfg!(debug_assertions) {
            // Compatibility checks include this field, so preview and release runs stay separate.
            r.implementation.push_str(" · Preview build");
        }
        r.phases = phases;
        r.telemetry = telemetry;
        r.metadata.insert("Validation".into(),"Workload output checks completed without a reported mismatch; this is not proof of whole-machine stability.".into());
        r.metadata.insert(
            "Mode".into(),
            if job.config.combined {
                "Combined stress"
            } else if job.config.stress {
                "Isolated stress"
            } else {
                "Isolated benchmark"
            }
            .into(),
        );
        let mut overhead = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let now = Instant::now();
            std::hint::black_box(now);
            overhead.push(now.elapsed().as_nanos() as f64);
        }
        let timing = statistics::summarize(&overhead, true);
        r.limitations.push(format!("Observed monotonic timer-pair overhead median {:.0} ns (1,000 post-run probes, not subtracted). Batch timing overhead matters most for very small kernels.",timing.median));
        r.analysis = analysis::analyze(&r);
        r.findings.extend(diagnostics::analyze(&r));
        Ok(r)
    }
}
pub struct Monitor {
    last: Instant,
    sensors: Vec<hardware::Sensor>,
    system: Option<sysinfo::System>,
    pub max_temperature: Option<f32>,
    pub clock: Option<u64>,
    limit: f32,
}
impl Monitor {
    pub fn new(limit: f32) -> Self {
        Self {
            last: Instant::now() - Duration::from_secs(2),
            sensors: vec![],
            system: sysinfo::System::new().ok(),
            max_temperature: None,
            clock: None,
            limit,
        }
    }
    pub fn check(&mut self) -> Result<()> {
        if self.last.elapsed() >= Duration::from_secs(1) {
            self.sensors = hardware::sensors();
            self.max_temperature = self
                .sensors
                .iter()
                .filter_map(|s| s.celsius)
                .max_by(f32::total_cmp);
            if let Some(system) = self.system.as_mut() {
                system.refresh_cpu_frequency();
                self.clock = system
                    .cpus()
                    .iter()
                    .map(|c| c.frequency())
                    .filter(|&v| v > 0)
                    .max();
            }
            self.last = Instant::now();
            for s in &self.sensors {
                if s.celsius.is_some_and(|v| {
                    v >= s
                        .critical
                        .filter(|v| v.is_finite() && *v > 0.)
                        .unwrap_or(self.limit)
                        .min(self.limit)
                }) {
                    return Err(Error::Safety(format!(
                        "thermal ceiling reached at {}",
                        s.label
                    )));
                }
            }
        }
        Ok(())
    }
}
/// Setup and validation surround each timed batch; throttling sleeps are excluded.
pub fn measure(
    mut job: impl FnMut() -> Result<(f64, u64, u64, f64)>,
    spec: &Job,
    cancel: &Cancellation,
    emit: &mut dyn FnMut(Event),
    unit: &str,
    lower: bool,
) -> Result<BenchmarkResult> {
    emit(Event::Phase("Warm-up and output validation".into()));
    let mut monitor = Monitor::new(spec.config.thermal_limit_c);
    monitor.check()?;
    job()?;
    cancel.check()?;
    let mut samples = vec![];
    let global = Instant::now();
    let mut frame_histogram =
        hdrhistogram::Histogram::<u64>::new(3).map_err(|e| Error::Invalid(e.to_string()))?;
    for iteration in 0..spec.config.iterations {
        emit(Event::Phase(format!(
            "Measurement {}/{}",
            iteration + 1,
            spec.config.iterations
        )));
        let start = Instant::now();
        let mut window = Instant::now();
        let (mut amount, mut measured, mut bytes, mut ops) = (0.0, 0.0, 0u64, 0u64);
        while start.elapsed() < Duration::from_secs(spec.config.seconds) {
            cancel.check()?;
            monitor.check()?;
            let duty_start = Instant::now();
            let (value, batch_bytes, batch_ops, elapsed) = job()?;
            if !value.is_finite() || !elapsed.is_finite() || elapsed <= 0.0 {
                return Err(Error::Validation("invalid timing observation".into()));
            }
            amount += if lower {
                value * batch_ops as f64
            } else {
                value * elapsed
            };
            measured += elapsed;
            bytes += batch_bytes;
            ops += batch_ops;
            if spec.test == Test::GpuGraphics {
                let _ = frame_histogram.record((elapsed * 1e9).max(1.0) as u64);
            }
            monitoring::pause(
                cancel,
                duty_start.elapsed(),
                spec.config.intensity,
                Duration::from_secs(spec.config.seconds).saturating_sub(start.elapsed()),
            )?;
            if window.elapsed() >= Duration::from_millis(250)
                || start.elapsed() >= Duration::from_secs(spec.config.seconds)
            {
                let sample = Sample {
                    elapsed_s: global.elapsed().as_secs_f64(),
                    value: if lower {
                        amount / ops.max(1) as f64
                    } else {
                        amount / measured
                    },
                    bytes,
                    operations: ops,
                    write_bytes: None,
                    latency_us: if spec.test == Test::GpuGraphics {
                        Some(measured * 1e6 / ops.max(1) as f64)
                    } else if lower {
                        Some(amount / ops.max(1) as f64 / 1000.)
                    } else {
                        None
                    },
                    temperature_c: monitor.max_temperature,
                    clock_mhz: monitor.clock,
                };
                emit(Event::Sample(sample.clone()));
                samples.push(sample);
                (amount, measured, bytes, ops) = (0., 0., 0, 0);
                window = Instant::now();
            }
        }
    }
    let mut r = BenchmarkResult::new(spec.test, spec.config.clone(), unit, lower, samples);
    if !frame_histogram.is_empty() {
        let h = &frame_histogram;
        r.latency = Some(Latency {
            min_us: h.min() as f64 / 1000.,
            mean_us: h.mean() / 1000.,
            p50_us: h.value_at_quantile(0.5) as f64 / 1000.,
            p95_us: h.value_at_quantile(0.95) as f64 / 1000.,
            p99_us: h.value_at_quantile(0.99) as f64 / 1000.,
            p999_us: h.value_at_quantile(0.999) as f64 / 1000.,
            max_us: h.max() as f64 / 1000.,
            histogram: h
                .iter_log(1000, 2.)
                .map(|v| {
                    (
                        v.value_iterated_to() as f64 / 1000.,
                        v.count_since_last_iteration(),
                    )
                })
                .collect(),
        });
    }
    r.limitations.push("Raw samples aggregate measured batches into approximately 250 ms wall-clock windows. Throughput divides completed work by timed batch duration; setup, validation outside batches and duty-control sleeps are excluded. GPU frame percentiles use individual pass times.".into());
    r.limitations.push("Thermal readings are sampled once per second when exposed by the OS; the hottest available sensor is plotted and may belong to another component.".into());
    if monitor.max_temperature.is_none() {
        r.limitations.push(
            "Temperature monitoring unavailable; thermal protection cannot be guaranteed.".into(),
        );
    }
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_before_work() {
        let c = Cancellation::default();
        c.cancel();
        let j = Job {
            test: Test::IntegerSingle,
            config: Config::default(),
            directory: std::env::temp_dir(),
        };
        assert!(matches!(
            Engine.run(&j, &c, &mut |_| {}),
            Err(Error::Cancelled)
        ));
    }
    #[test]
    fn invalid_config() {
        let c = Config {
            queue_depth: 0,
            ..Default::default()
        };
        assert!(c.validate().is_err());
    }
    #[test]
    fn conversion() {
        assert_eq!(rate(MIB, 1.) / 1_000_000., 1.048576);
    }
}
