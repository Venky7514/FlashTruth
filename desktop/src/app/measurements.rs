use super::*;

#[derive(Default)]
struct Group {
    title: &'static str,
    rows: Vec<(String, String)>,
}

impl Group {
    fn new(title: &'static str) -> Self {
        Self {
            title,
            ..Default::default()
        }
    }
    fn add(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.rows.push((label.into(), value.into()));
    }
    fn range(&mut self, label: &str, unit: &str, values: impl Iterator<Item = f64>) {
        let (mut min, mut max, mut total, mut count) =
            (f64::INFINITY, f64::NEG_INFINITY, 0., 0usize);
        for v in values.filter(|v| v.is_finite()) {
            min = min.min(v);
            max = max.max(v);
            total += v;
            count += 1;
        }
        if count > 0 {
            self.add(
                format!("{label} · average"),
                format!("{:.1} {unit}", total / count as f64),
            );
            self.add(
                format!("{label} · range"),
                format!("{min:.1} – {max:.1} {unit}"),
            );
        }
    }
}

pub(super) fn size(n: u128) -> String {
    for (scale, unit) in [(1_000_000_000, "GB"), (1_000_000, "MB"), (1000, "kB")] {
        if n >= scale {
            return format!("{:.3} {unit}", n as f64 / scale as f64);
        }
    }
    format!("{n} B")
}

fn groups(r: &BenchmarkResult) -> Vec<Group> {
    let mut groups = Vec::new();
    let s = &r.summary;
    let metric = |v: f64| {
        let text = if v.abs() < 0.01 && v != 0. {
            format!("{v:.6}")
        } else if v.abs() < 10000. {
            format!("{v:.3}")
        } else {
            number(v)
        };
        format!("{text} {}", r.unit)
    };
    let storage = r.test.category() == Category::Storage;
    let graphics = r.test == Test::GpuGraphics;
    let mut primary = Group::new(match r.unit.as_str() {
        "MB/s" | "GB/s" | "verified GB/s" => "Data throughput",
        "FPS" => "Frame rate",
        "µs" | "ns/access" => "Response time",
        "GFLOPS" => "Compute performance",
        _ => "Processing rate",
    });
    for (key, v) in [
        ("Average", s.mean),
        ("At the start", s.initial),
        ("At the end", s.sustained),
        ("Minimum", s.min),
        ("Median · P50", s.median),
        ("Maximum", s.max),
        ("P95", s.p95),
        ("P99", s.p99),
        ("P99.9", s.p999),
        ("Standard deviation", s.stddev),
    ] {
        primary.add(key, metric(v));
    }
    if !matches!(r.test, Test::IoInterference | Test::CacheRecovery)
        && s.count >= 6
        && let Some(p) = s.retention_percent
    {
        primary.add("Performance retained", format!("{p:.1}%"));
    }
    groups.push(primary);

    if storage || r.bytes > 0 || r.host_write_bytes > 0 {
        let mut data = Group::new(if storage {
            "Storage activity"
        } else {
            "Data processed"
        });
        if storage {
            let operations: u128 = r.samples.iter().map(|s| u128::from(s.operations)).sum();
            if r.duration_s > 0. && operations > 0 {
                data.add(
                    "Operations per second",
                    format!("{:.2} IOPS", operations as f64 / r.duration_s),
                );
            }
            data.add("Completed operations", operations.to_string());
            // Older reports may omit the write count. Missing counts are not zero.
            if !r.samples.is_empty()
                && let Some(writes) = r
                    .samples
                    .iter()
                    .try_fold(0u128, |v, s| Some(v + u128::from(s.write_bytes?)))
            {
                let total: u128 = r.samples.iter().map(|s| u128::from(s.bytes)).sum();
                if let Some(reads) = total.checked_sub(writes) {
                    for (key, n) in [("Read", reads), ("Written", writes)] {
                        data.add(key, size(n));
                        if r.duration_s > 0. && n > 0 {
                            data.add(
                                format!("{key} per second"),
                                format!("{:.3} MB/s", n as f64 / 1e6 / r.duration_s),
                            );
                        }
                    }
                }
            }
            if let Some(depth) = r.achieved_queue_depth {
                data.add("Average queue depth", format!("{depth:.2}"));
            }
        }
        data.add("Total processed", size(r.bytes.into()));
        if r.host_write_bytes > 0 {
            data.add(
                "Reserved writes incl. setup",
                size(r.host_write_bytes.into()),
            );
        }
        groups.push(data);
    }
    if let Some(l) = &r.latency {
        let mut time = Group::new(if graphics {
            "Frame time · lower is better"
        } else {
            "Completion latency · lower is better"
        });
        for (label, us) in [
            ("Average", l.mean_us),
            ("Minimum", l.min_us),
            ("Median · P50", l.p50_us),
            ("P95", l.p95_us),
            ("P99", l.p99_us),
            ("P99.9", l.p999_us),
            ("Maximum", l.max_us),
        ] {
            time.add(
                label,
                if graphics {
                    format!("{:.3} ms", us / 1000.)
                } else {
                    format!("{us:.3} µs")
                },
            );
        }
        if graphics {
            for (key, us) in [
                ("1% low · from P99", l.p99_us),
                ("0.1% low · from P99.9", l.p999_us),
            ] {
                if us > 0. {
                    time.add(key, format!("{:.2} FPS", 1e6 / us));
                }
            }
        }
        groups.push(time);
    }
    let mut system = Group::new("System during the test");
    system.range(
        "Hottest sensor",
        "°C",
        r.samples
            .iter()
            .filter_map(|s| s.temperature_c.map(f64::from)),
    );
    system.range(
        "CPU clock",
        "MHz",
        r.samples
            .iter()
            .filter_map(|s| s.clock_mhz.map(|n| n as f64)),
    );
    system.range(
        "CPU use",
        "%",
        r.telemetry
            .iter()
            .filter_map(|t| t.cpu_percent.map(f64::from)),
    );
    system.range(
        "Background CPU",
        "%",
        r.telemetry
            .iter()
            .filter_map(|t| t.background_cpu_percent.map(f64::from)),
    );
    if let Some(bytes) = r
        .telemetry
        .iter()
        .map(|t| t.available_memory_bytes)
        .filter(|n| *n > 0)
        .min()
    {
        system.add("Least available RAM", size(bytes.into()));
    }
    if !system.rows.is_empty() {
        groups.push(system);
    }
    let c = &r.config;
    let mut run = Group::new("Test parameters");
    run.add("Duration", format!("{:.3} s", r.duration_s));
    run.add("Readings", r.samples.len().to_string());
    run.add("Load setting", format!("{}%", c.intensity));
    run.add("Temperature limit", format!("{} °C", c.thermal_limit_c));
    if storage {
        run.add("Block size", format!("{} KiB", c.block_kib));
        run.add("Requested queue depth", c.queue_depth.to_string());
        run.add("File size", format!("{} MiB", c.file_mib));
        run.add("Write limit", format!("{} MiB", c.write_budget_mib));
        if matches!(r.test, Test::MixedIo | Test::IoInterference) {
            run.add("Requested read share", format!("{}%", c.read_percent));
        }
    }
    if r.test.category() == Category::Memory {
        run.add(
            "Working set setting",
            format!("{} KiB", c.working_set_bytes() / 1024),
        );
    }
    if r.test == Test::IntegerMulti || r.test.category() == Category::Memory {
        run.add("Thread setting", c.threads.to_string());
    } else if r.test == Test::IntegerSingle {
        run.add("Threads", "1");
    }
    if graphics {
        run.add(
            "Resolution",
            format!("{} × {}", c.resolution[0], c.resolution[1]),
        );
    }
    groups.push(run);
    if storage && !r.samples.is_empty() {
        let mut activity = Group::new("I/O per interval");
        let mut previous = 0.;
        let mut lowest = f64::INFINITY;
        let mut highest = 0_f64;
        for sample in &r.samples {
            let elapsed = sample.elapsed_s - previous;
            previous = sample.elapsed_s;
            if elapsed > 0. {
                let rate = sample.operations as f64 / elapsed;
                lowest = lowest.min(rate);
                highest = highest.max(rate);
            }
        }
        if lowest.is_finite() {
            activity.add("Lowest rate", format!("{lowest:.2} IOPS"));
            activity.add("Highest rate", format!("{highest:.2} IOPS"));
        }
        activity.range("Delay", "µs", r.samples.iter().filter_map(|s| s.latency_us));
        if !activity.rows.is_empty() {
            groups.push(activity);
        }
    }
    let mut phases = Group::new("Average by phase");
    for (i, p) in r.phases.iter().enumerate() {
        let end = r
            .phases
            .get(i + 1)
            .map_or(r.samples.len(), |p| p.sample_start);
        if let Some(samples) = r.samples.get(p.sample_start..end)
            && !samples.is_empty()
        {
            phases.add(
                &p.label,
                metric(samples.iter().map(|s| s.value).sum::<f64>() / samples.len() as f64),
            );
        }
    }
    if phases.rows.len() > 1 {
        groups.push(phases);
    }
    if let Some(drop) = &r.analysis.cache_drop {
        let mut boundary = Group::new("Observed write slowdown");
        boundary.add("Time of drop", format!("{:.2} s", drop.elapsed_s));
        boundary.add(
            "Written before drop",
            size(drop.measured_write_boundary_bytes.into()),
        );
        boundary.add("Average after drop", metric(drop.post_drop_mean));
        boundary.add(
            "Variation after drop",
            format!("{:.1}%", drop.post_drop_cv * 100.),
        );
        groups.push(boundary);
    }
    groups
}

pub(super) fn breakdown(ui: &mut egui::Ui, r: &BenchmarkResult) {
    let colors = palette(ui);
    ui.heading("Measurement breakdown");
    let cols = if ui.available_width() >= 720. { 2 } else { 1 };
    let groups = groups(r);
    for pair in groups.chunks(cols) {
        ui.columns(cols, |columns| {
            for (col, group) in columns.iter_mut().zip(pair) {
                surface(col, |ui| {
                    ui.label(RichText::new(group.title).strong().color(colors.accent));
                    ui.separator();
                    ui.spacing_mut().item_spacing.y = 6.;
                    for (label, value) in &group.rows {
                        if ui.available_width() < 300.
                            || label.chars().count() + value.chars().count() > 44
                        {
                            ui.colored_label(colors.muted, label);
                            ui.label(
                                RichText::new(value)
                                    .monospace()
                                    .size(17.)
                                    .color(colors.mint),
                            );
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(colors.muted, label);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(value)
                                                .monospace()
                                                .size(17.)
                                                .color(colors.mint),
                                        );
                                    },
                                );
                            });
                        }
                    }
                });
            }
        });
    }
    ui.colored_label(
        colors.muted,
        "P95 means 95% of readings were at or below that value. The median is the middle reading.",
    );
    if r.test.category() == Category::Storage {
        ui.colored_label(colors.muted,"IOPS and read/write rates use the full elapsed time, including pauses. Reserved writes include preparation.");
    }
    readings(ui, r);
}

fn readings(ui: &mut egui::Ui, r: &BenchmarkResult) {
    let colors = palette(ui);
    if r.samples.is_empty() {
        return;
    }
    let storage = r.test.category() == Category::Storage;
    let frame = r.test == Test::GpuGraphics;
    let columns = [
        ("Time (s)", true),
        (r.unit.as_str(), true),
        ("IOPS", storage),
        ("Operations", true),
        ("Bytes", r.samples.iter().any(|s| s.bytes > 0)),
        (
            "Write bytes",
            r.samples.iter().any(|s| s.write_bytes.is_some()),
        ),
        (
            if frame { "Frame (ms)" } else { "Delay (µs)" },
            r.samples.iter().any(|s| s.latency_us.is_some()),
        ),
        (
            "Max °C",
            r.samples.iter().any(|s| s.temperature_c.is_some()),
        ),
        ("CPU (MHz)", r.samples.iter().any(|s| s.clock_mhz.is_some())),
    ];
    surface(ui, |ui| {
        ui.label(
            RichText::new(format!("Individual readings  ·  {}", r.samples.len()))
                .strong()
                .color(colors.accent),
        );
        ui.colored_label(colors.muted,"Each row covers one interval ending at the displayed time. A dash means no reading was available.");
        egui::ScrollArea::horizontal()
            .id_salt("readings-x")
            .show(ui, |ui| {
                let line = |ui: &mut egui::Ui, row: Option<usize>| {
                    ui.horizontal(|ui| {
                        for (i, (name, _)) in
                            columns.iter().enumerate().filter(|(_, (_, show))| *show)
                        {
                            let (text, color) = if let Some(index) = row {
                                let s = &r.samples[index];
                                let delta = s.elapsed_s
                                    - index.checked_sub(1).map_or(0., |k| r.samples[k].elapsed_s);
                                let v = match i {
                                    0 => Some(format!("{:.4}", s.elapsed_s)),
                                    1 => Some(format!("{:.4}", s.value)),
                                    2 => (delta > 0.)
                                        .then(|| format!("{:.2}", s.operations as f64 / delta)),
                                    3 => Some(s.operations.to_string()),
                                    4 => Some(s.bytes.to_string()),
                                    5 => s.write_bytes.map(|v| v.to_string()),
                                    6 => s.latency_us.map(|v| {
                                        format!("{:.4}", if frame { v / 1000. } else { v })
                                    }),
                                    7 => s.temperature_c.map(|v| format!("{v:.1}")),
                                    _ => s.clock_mhz.map(|v| v.to_string()),
                                };
                                (
                                    v.unwrap_or_else(|| "—".into()),
                                    if i == 1 { colors.mint } else { colors.muted },
                                )
                            } else {
                                (name.to_string(), colors.sky)
                            };
                            let width = match i {
                                1 if !storage => 165.,
                                3..=5 => 101.,
                                _ => 90.,
                            };
                            ui.add_sized(
                                [width, 22.],
                                egui::Label::new(RichText::new(&text).monospace().color(color))
                                    .truncate(),
                            )
                            .on_hover_text(text);
                        }
                    });
                };
                ui.spacing_mut().item_spacing.y = 4.;
                ui.spacing_mut().interact_size.y = 22.;
                line(ui, None);
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("readings-y")
                    .min_scrolled_height((r.samples.len() as f32 * 26.).min(195.))
                    .max_height(195.)
                    .auto_shrink([false, true])
                    .show_rows(ui, 22., r.samples.len(), |ui, range| {
                        for i in range {
                            line(ui, Some(i));
                        }
                    });
            });
    });
}

pub(super) fn highlights(ui: &mut egui::Ui, r: &BenchmarkResult) {
    let colors = palette(ui);
    use comparison::*;
    let mut values = vec![("Average", number(r.summary.mean), r.unit.as_str())];
    let latency = mean_latency(r);
    let latency_label = if r.test == Test::GpuGraphics {
        "Frame time"
    } else {
        "Latency"
    };
    values.push((
        latency_label,
        latency.map_or_else(|| "—".into(), delay),
        if latency.is_some() {
            "Average"
        } else {
            "Not measured"
        },
    ));
    let temp = peak_temp(r);
    values.push((
        "Peak temperature",
        temp.map_or_else(|| "—".into(), |t| format!("{t:.1} °C")),
        if temp.is_some() {
            "Hottest sensor"
        } else {
            "No sensor data"
        },
    ));
    if let Some(v) = iops(r) {
        values.push(("IOPS", number(v), "Operations / s"));
    }
    if let Some(l) = &r.latency {
        values.push(("P99 latency", delay(l.p99_us), "99th percentile"));
    }
    if let Some(clock) = r.samples.iter().filter_map(|s| s.clock_mhz).max() {
        values.push(("Peak CPU clock", format!("{clock} MHz"), "Recorded maximum"));
    }
    if let Some(v) = r
        .telemetry
        .iter()
        .filter_map(|s| s.cpu_percent)
        .reduce(f32::max)
    {
        values.push(("Peak CPU use", format!("{v:.1}%"), "System-wide"));
    }
    if r.bytes > 0 {
        values.push(("Data processed", size(r.bytes.into()), "Measured total"));
    }
    values.push(("Duration", format!("{:.2} s", r.duration_s), "Elapsed time"));
    let cols = if ui.available_width() >= 480. {
        3
    } else if ui.available_width() >= 300. {
        2
    } else {
        1
    };
    for (n, chunk) in values.chunks(cols).enumerate() {
        ui.columns(cols, |columns| {
            for (j, (col, (label, value, note))) in columns.iter_mut().zip(chunk).enumerate() {
                surface(col, |ui| {
                    ui.set_min_height(76.);
                    ui.spacing_mut().item_spacing.y = 4.;
                    ui.label(RichText::new(*label).size(13.).color(colors.muted));
                    let font = (ui.available_width() / (0.61 * value.chars().count() as f32))
                        .clamp(15., 25.);
                    ui.label(RichText::new(value).monospace().size(font).color(
                        [colors.mint, colors.sky, colors.amber, colors.accent][(n * cols + j) % 4],
                    ));
                    ui.label(RichText::new(*note).size(12.).color(colors.muted));
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::measurement;
    use super::*;
    fn value(r: &BenchmarkResult, label: &str) -> Option<String> {
        groups(r)
            .into_iter()
            .flat_map(|g| g.rows)
            .find(|(k, _)| k == label)
            .map(|(_, v)| v)
    }
    #[test]
    fn storage_rates_use_elapsed_time_and_exclude_setup_writes() {
        let mut r = measurement();
        r.test = Test::MixedIo;
        r.unit = "MB/s".into();
        r.host_write_bytes = 1_000_000;
        r.achieved_queue_depth = Some(1.23);
        for s in &mut r.samples {
            s.write_bytes = Some(256);
            s.operations = 25;
        }
        assert_eq!(
            value(&r, "Operations per second").as_deref(),
            Some("100.00 IOPS")
        );
        assert_eq!(value(&r, "Highest rate").as_deref(), Some("100.00 IOPS"));
        assert_eq!(value(&r, "Written").as_deref(), Some("2.048 kB"));
        assert_eq!(value(&r, "Read").as_deref(), Some("6.144 kB"));
        assert_eq!(value(&r, "Average queue depth").as_deref(), Some("1.23"));
        r.samples[0].write_bytes = None;
        assert!(value(&r, "Read").is_none());
        assert!(value(&r, "Written").is_none());
        r.duration_s = 0.;
        assert!(value(&r, "Operations per second").is_none());
    }
    #[test]
    fn frame_times_are_milliseconds_and_lows_require_valid_times() {
        let mut r = measurement();
        r.test = Test::GpuGraphics;
        r.unit = "FPS".into();
        r.latency = Some(Latency {
            p99_us: 20000.,
            ..Default::default()
        });
        assert!(
            groups(&r)
                .iter()
                .flat_map(|g| &g.rows)
                .any(|(k, v)| k == "P99" && v == "20.000 ms")
        );
        assert_eq!(value(&r, "1% low · from P99").as_deref(), Some("50.00 FPS"));
        assert!(value(&r, "0.1% low · from P99.9").is_none());
        assert!(value(&r, "Operations per second").is_none());
    }
    #[test]
    fn phases_and_missing_sensors_do_not_create_false_zero_readings() {
        let mut r = measurement();
        r.phases.push(PhaseAnnotation {
            label: "Next".into(),
            sample_start: 4,
            ..Default::default()
        });
        r.samples[4..].iter_mut().for_each(|s| s.value = 5.);
        assert_eq!(value(&r, "Next").as_deref(), Some("5.000 GB/s"));
        assert!(value(&r, "CPU clock · average").is_none());
        r.samples[1].clock_mhz = Some(3200);
        r.samples[4].clock_mhz = Some(4100);
        assert_eq!(
            value(&r, "CPU clock · average").as_deref(),
            Some("3650.0 MHz")
        );
    }
}
