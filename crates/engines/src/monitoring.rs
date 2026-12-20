use flashtruth_core::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
pub struct Sampler {
    stop: mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
    pub samples: mpsc::Receiver<Telemetry>,
}
impl Sampler {
    pub fn start() -> Self {
        let (stop, done) = mpsc::channel();
        let (tx, samples) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let Ok(mut system) = sysinfo::System::new() else {
                return;
            };
            let start = Instant::now();
            let root = sysinfo::Pid::from_u32(std::process::id());
            let refresh = |s: &mut sysinfo::System| {
                s.refresh_cpu_usage();
                s.refresh_memory();
                s.refresh_processes_specifics(
                    sysinfo::ProcessesToUpdate::All,
                    true,
                    sysinfo::ProcessRefreshKind::nothing().with_cpu(),
                );
            };
            refresh(&mut system);
            let mut interval = Duration::from_millis(250);
            loop {
                if !matches!(
                    done.recv_timeout(interval),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
                refresh(&mut system);
                let mut descendants = std::collections::HashSet::from([root]);
                loop {
                    let old = descendants.len();
                    for (pid, p) in system.processes() {
                        if p.parent()
                            .is_some_and(|parent| descendants.contains(&parent))
                        {
                            descendants.insert(*pid);
                        }
                    }
                    if descendants.len() == old {
                        break;
                    }
                }
                let own = descendants
                    .iter()
                    .filter_map(|pid| system.process(*pid))
                    .map(|p| p.cpu_usage())
                    .sum::<f32>()
                    / system.cpus().len().max(1) as f32;
                let total = system.global_cpu_usage();
                let sample = Telemetry {
                    wall_s: start.elapsed().as_secs_f64(),
                    cpu_percent: total.is_finite().then_some(total),
                    background_cpu_percent: total
                        .is_finite()
                        .then_some((total - own).clamp(0., 100.)),
                    available_memory_bytes: system.available_memory(),
                    temperatures: hardware::sensors(),
                };
                if tx.send(sample).is_err() {
                    break;
                }
                interval = Duration::from_secs(1);
            }
        });
        Self {
            stop,
            worker: Some(worker),
            samples,
        }
    }
}
impl Drop for Sampler {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
pub fn pause(
    cancel: &Cancellation,
    busy: Duration,
    intensity: u32,
    remaining: Duration,
) -> Result<()> {
    if intensity >= 100 {
        return Ok(());
    }
    let idle = busy
        .mul_f64((100 - intensity) as f64 / intensity.max(1) as f64)
        .min(remaining);
    let until = Instant::now() + idle;
    while Instant::now() < until {
        cancel.check()?;
        std::thread::sleep(
            until
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(20)),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duty_pause_honors_cancellation() {
        let c = Cancellation::default();
        let copy = c.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            copy.cancel();
        });
        let start = Instant::now();
        assert!(matches!(
            pause(&c, Duration::from_secs(1), 1, Duration::from_secs(5)),
            Err(Error::Cancelled)
        ));
        assert!(start.elapsed() < Duration::from_secs(1));
        thread.join().unwrap();
    }
}
