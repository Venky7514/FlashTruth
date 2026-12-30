use super::*;

#[derive(Default)]
pub(super) struct Table {
    pub open: bool,
    reveal_selected: bool,
    view: usize,
    intervals: bool,
    step_view: usize,
}

pub(super) fn peak_temp(r: &BenchmarkResult) -> Option<f32> {
    r.samples
        .iter()
        .filter_map(|s| s.temperature_c)
        .chain(
            r.telemetry
                .iter()
                .flat_map(|t| t.temperatures.iter().filter_map(|s| s.celsius)),
        )
        .reduce(f32::max)
}
pub(super) fn mean_latency(r: &BenchmarkResult) -> Option<f64> {
    if let Some(l) = &r.latency {
        return Some(l.mean_us);
    }
    if r.test == Test::PointerChase {
        return Some(r.summary.mean / 1000.);
    }
    if r.test == Test::SyncLatency {
        return Some(r.summary.mean);
    }
    let mut sum = 0.;
    let mut count = 0.;
    for s in &r.samples {
        if let Some(us) = s.latency_us {
            let weight = s.operations.max(1) as f64;
            sum += us * weight;
            count += weight;
        }
    }
    if count > 0. { Some(sum / count) } else { None }
}

pub(super) fn delay(us: f64) -> String {
    if us >= 1000. {
        format!("{:.2} ms", us / 1000.)
    } else if us < 1. {
        format!("{:.2} ns", us * 1000.)
    } else {
        format!("{us:.2} µs")
    }
}

pub(super) fn iops(r: &BenchmarkResult) -> Option<f64> {
    (r.test.category() == Category::Storage && r.duration_s > 0.)
        .then(|| r.samples.iter().map(|s| s.operations as f64).sum::<f64>() / r.duration_s)
}

const VIEWS: [(&str, &str, &str); 11] = [
    ("Overview", "Average", "Peak °C"),
    ("Response", "Latency", "IOPS"),
    ("Range", "Minimum", "Maximum"),
    ("Start / end", "Start", "End"),
    ("Distribution", "Median", "P95"),
    ("Tail", "P99", "P99.9"),
    ("System", "Clock MHz", "CPU use"),
    ("Timing", "Duration", "Readings"),
    ("Data", "Total", "Writes"),
    ("Latency tail", "P95", "P99"),
    ("Storage", "Block", "Avg QD"),
];
fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0., 0usize), |(sum, n), x| (sum + x, n + 1));
    if count > 0 {
        Some(sum / count as f64)
    } else {
        None
    }
}
fn cells(r: &BenchmarkResult, view: usize) -> [String; 2] {
    let s = &r.summary;
    let absent = || "N/A".into();
    match view {
        1 => [
            mean_latency(r).map_or_else(absent, delay),
            iops(r).map_or_else(absent, number),
        ],
        2 => [number(s.min), number(s.max)],
        3 => [number(s.initial), number(s.sustained)],
        4 => [number(s.median), number(s.p95)],
        5 => [number(s.p99), number(s.p999)],
        6 => [
            mean(
                r.samples
                    .iter()
                    .filter_map(|s| s.clock_mhz.map(|v| v as f64)),
            )
            .map_or_else(absent, |v| format!("{v:.0}")),
            mean(
                r.telemetry
                    .iter()
                    .filter_map(|s| s.cpu_percent.map(f64::from)),
            )
            .map_or_else(absent, |v| format!("{v:.1}%")),
        ],
        7 => [
            format!("{:.2} s", r.duration_s),
            r.samples.len().to_string(),
        ],
        8 => [
            if r.bytes > 0 {
                measurements::size(r.bytes.into())
            } else {
                absent()
            },
            r.samples
                .iter()
                .try_fold(0u128, |sum, s| Some(sum + u128::from(s.write_bytes?)))
                .filter(|_| !r.samples.is_empty())
                .map_or_else(absent, measurements::size),
        ],
        9 => r.latency.as_ref().map_or_else(
            || [absent(), absent()],
            |l| [delay(l.p95_us), delay(l.p99_us)],
        ),
        10 => [
            if r.test.category() == Category::Storage {
                format!("{} KiB", r.config.block_kib)
            } else {
                absent()
            },
            r.achieved_queue_depth.map_or_else(absent, number),
        ],
        _ => [
            number(s.mean),
            peak_temp(r).map_or_else(absent, |t| format!("{t:.1}")),
        ],
    }
}

impl Table {
    pub(super) fn new_report(&mut self) {
        self.intervals = false;
        self.reveal_selected = true;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        results: &[BenchmarkResult],
        selected: usize,
    ) -> Option<usize> {
        let colors = palette(ui);
        let mut clicked = None;
        surface(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.intervals,
                    false,
                    format!("Tests ({})", results.len()),
                );
                ui.selectable_value(&mut self.intervals, true, "Intervals");
            });
            if self.intervals {
                let r = &results[selected];
                ui.strong(r.test.name());
                let options = [
                    ("Performance", ["Value", "Delay", "°C"]),
                    ("System", ["Value", "MHz", "°C"]),
                    ("Activity", ["Ops", "Bytes", "Written"]),
                    ("Storage", ["IOPS", "Read MB/s", "Write MB/s"]),
                ];
                if r.test.category() != Category::Storage && self.step_view == 3 {
                    self.step_view = 0;
                }
                egui::ComboBox::from_id_salt("interval-columns")
                    .width(ui.available_width())
                    .selected_text(format!("{}  ·  {}", options[self.step_view].0, r.unit))
                    .show_ui(ui, |ui| {
                        for (i, (label, _)) in options.iter().enumerate() {
                            if i != 3 || r.test.category() == Category::Storage {
                                ui.selectable_value(&mut self.step_view, i, *label);
                            }
                        }
                    });
                ui.spacing_mut().item_spacing.y = 5.;
                ui.columns(4, |cols| {
                    for (col, name) in cols
                        .iter_mut()
                        .zip(std::iter::once("Time (s)").chain(options[self.step_view].1))
                    {
                        col.add(
                            egui::Label::new(RichText::new(name).size(12.).color(colors.sky))
                                .truncate(),
                        )
                        .on_hover_text(name);
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt(("steps", selected))
                    .show_rows(ui, 18., r.samples.len(), |ui, rows| {
                        for i in rows {
                            let s = &r.samples[i];
                            let dt = s.elapsed_s
                                - i.checked_sub(1).map_or(0., |j| r.samples[j].elapsed_s);
                            let temp = s.temperature_c.map_or("N/A".into(), |t| format!("{t:.1}"));
                            let time = format!("{:.3}", s.elapsed_s);
                            let rate = |count: Option<u64>, scale: f64| {
                                count
                                    .filter(|_| dt > 0.)
                                    .map_or("N/A".into(), |n| number(n as f64 / dt / scale))
                            };
                            let values = match self.step_view {
                                1 => [
                                    time,
                                    number(s.value),
                                    s.clock_mhz.map_or("N/A".into(), |v| v.to_string()),
                                    temp,
                                ],
                                2 => [
                                    time,
                                    s.operations.to_string(),
                                    s.bytes.to_string(),
                                    s.write_bytes.map_or("N/A".into(), |v| v.to_string()),
                                ],
                                3 => [
                                    time,
                                    rate(Some(s.operations), 1.),
                                    rate(s.write_bytes.and_then(|v| s.bytes.checked_sub(v)), 1e6),
                                    rate(s.write_bytes, 1e6),
                                ],
                                _ => [
                                    time,
                                    number(s.value),
                                    s.latency_us.map_or("N/A".into(), delay),
                                    temp,
                                ],
                            };
                            ui.columns(4, |cols| {
                                for (col, v) in cols.iter_mut().zip(values) {
                                    col.set_min_height(18.);
                                    col.add(
                                        egui::Label::new(RichText::new(&v).monospace().size(12.))
                                            .truncate(),
                                    )
                                    .on_hover_text(v);
                                }
                            });
                        }
                    });
                return;
            }
            egui::ComboBox::from_id_salt("comparison-columns")
                .selected_text(VIEWS[self.view].0)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (i, (name, a, b)) in VIEWS.iter().enumerate() {
                        ui.selectable_value(&mut self.view, i, format!("{name}   ·   {a} / {b}"));
                    }
                });
            let (_, a, b) = VIEWS[self.view];
            let width = ui.available_width() - 8.;
            let header = ui.allocate_space(egui::vec2(width, 18.)).1;
            let paint = |ui: &egui::Ui, rect: egui::Rect, x: f32, text: &str, color: Color32| {
                ui.painter().text(
                    egui::pos2(rect.left() + width * x, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    text,
                    egui::FontId::monospace(12.),
                    color,
                );
            };
            ui.painter().text(
                header.left_center(),
                egui::Align2::LEFT_CENTER,
                "Test / unit",
                egui::FontId::proportional(13.),
                colors.muted,
            );
            paint(ui, header, 0.73, a, colors.sky);
            paint(ui, header, 0.99, b, colors.sky);
            ui.spacing_mut().item_spacing.y = 4.;
            let height = (ui.available_height() - 45.).max(60.);
            let mut table = egui::ScrollArea::vertical()
                .id_salt("test-rows")
                .max_height(height)
                .auto_shrink([false, true]);
            if std::mem::take(&mut self.reveal_selected) {
                table =
                    table.vertical_scroll_offset(((selected + 1) as f32 * 58. - height).max(0.));
            }
            table.show_rows(ui, 54., results.len(), |ui, rows| {
                for i in rows {
                    let r = &results[i];
                    let warning = r.mix_warning();
                    let incomplete = warning.is_some();
                    let response =
                        ui.add_sized([width, 54.], egui::Button::selectable(i == selected, ""));
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            i == selected,
                            if incomplete {
                                "Mixed random I/O · Incomplete mix"
                            } else {
                                r.test.name()
                            },
                        )
                    });
                    if response.clicked() {
                        clicked = Some(i);
                    }
                    let rect = response.rect;
                    let name = egui::Rect::from_min_size(
                        rect.min + egui::vec2(7., 4.),
                        egui::vec2(width * 0.46 - 8., 46.),
                    );
                    let p = ui.painter_at(name);
                    let color = if i == selected {
                        colors.accent
                    } else {
                        colors.text
                    };
                    let label = p.layout(
                        format!("{}  {}", i + 1, r.test.name()),
                        egui::FontId::proportional(13.),
                        color,
                        name.width(),
                    );
                    p.galley(name.left_top(), label, color);
                    p.text(
                        name.left_bottom(),
                        egui::Align2::LEFT_BOTTOM,
                        if incomplete {
                            "Incomplete mix"
                        } else {
                            &r.unit
                        },
                        egui::FontId::monospace(12.),
                        if incomplete {
                            colors.amber
                        } else {
                            colors.muted
                        },
                    );
                    if let Some(reason) = warning {
                        paint(ui, rect, 0.99, "Excluded", colors.amber);
                        response.on_hover_text(format!(
                            "{reason} Select this row to inspect the measurements."
                        ));
                        continue;
                    }
                    let [v, w] = cells(r, self.view);
                    paint(ui, rect, 0.73, &v, colors.mint);
                    paint(
                        ui,
                        rect,
                        0.99,
                        &w,
                        if self.view == 0 {
                            colors.amber
                        } else {
                            colors.sky
                        },
                    );
                    response.on_hover_text(format!(
                        "{} · {} {}\n{}",
                        r.test.name(),
                        number(r.summary.mean),
                        r.unit,
                        r.takeaway()
                    ));
                }
            });
            ui.label(
                RichText::new("Select a row to open its graph. N/A means no measurement.")
                    .small()
                    .color(colors.muted),
            );
        });
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::measurement;
    use super::*;

    #[test]
    fn missing_and_zero_are_distinct() {
        let mut r = measurement();
        assert_eq!(mean(std::iter::empty()), None);
        assert_eq!(mean([0.].into_iter()), Some(0.));
        assert_eq!(mean_latency(&r), None);
        assert_eq!(peak_temp(&r), None);
        assert_eq!(cells(&r, 1), ["N/A", "N/A"]);
        r.samples[2].temperature_c = Some(0.);
        assert_eq!(peak_temp(&r), Some(0.));
        r.telemetry.push(Telemetry {
            temperatures: vec![hardware::Sensor {
                label: "sensor".into(),
                celsius: Some(58.),
                critical: None,
            }],
            ..Default::default()
        });
        assert_eq!(peak_temp(&r), Some(58.));
        r.test = Test::PointerChase;
        assert_eq!(cells(&r, 1)[0], "20.00 ns");
    }

    #[test]
    fn weighted_latency_and_interval_totals() {
        let mut r = measurement();
        r.test = Test::MixedIo;
        r.samples[0].latency_us = Some(200.);
        r.samples[0].operations = 3;
        r.samples[1].latency_us = Some(100.);
        assert_eq!(cells(&r, 1), ["175.00 µs", "5.00"]);
        assert_eq!(cells(&r, 8)[1], "N/A");
        for sample in &mut r.samples {
            sample.write_bytes = Some(100);
        }
        assert_eq!(cells(&r, 8)[1], "800 B");
        r.latency = Some(Latency {
            mean_us: 1200.,
            ..Default::default()
        });
        assert_eq!(cells(&r, 1)[0], "1.20 ms");
    }
}
