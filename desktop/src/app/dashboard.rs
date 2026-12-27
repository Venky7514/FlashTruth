use super::*;
use egui::{Frame, Stroke, vec2};

pub(super) fn theme(style: &mut egui::Style) {
    let colors = if style.visuals.dark_mode {
        &DARK
    } else {
        &LIGHT
    };
    style.visuals.panel_fill = colors.base;
    style.visuals.window_fill = colors.panel;
    style.visuals.extreme_bg_color = colors.canvas;
    style.visuals.faint_bg_color = colors.panel;
    style.visuals.override_text_color = Some(colors.text);
    style.visuals.selection.bg_fill = colors.tint;
    style.visuals.selection.stroke = Stroke::new(1.5, colors.accent);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., colors.edge);
    style.visuals.widgets.inactive.weak_bg_fill = colors.button;
    style.visuals.widgets.hovered.weak_bg_fill = colors.hover;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1., colors.accent);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.5, colors.accent);
    style.visuals.hyperlink_color = colors.sky;
    style.visuals.widgets.inactive.bg_fill = colors.edge;
    style.visuals.widgets.active.bg_fill = colors.tint;
    style.visuals.widgets.active.weak_bg_fill = colors.tint;
    style.visuals.widgets.hovered.bg_fill = colors.tint;
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.5, colors.muted);
    style.visuals.widgets.active.fg_stroke = Stroke::new(2., colors.accent);
    for state in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
    ] {
        state.corner_radius = egui::CornerRadius::same(7);
    }
    style.spacing.item_spacing = vec2(10., 10.);
    style.spacing.interact_size.y = 30.;
    style.spacing.button_padding = vec2(12., 7.);
    for (key, size) in [
        (egui::TextStyle::Body, 15.),
        (egui::TextStyle::Button, 14.),
        (egui::TextStyle::Small, 12.),
        (egui::TextStyle::Monospace, 14.),
    ] {
        if let Some(f) = style.text_styles.get_mut(&key) {
            f.size = size;
        }
    }
}
pub(super) fn surface(ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui)) {
    let colors = palette(ui);
    Frame::new()
        .fill(colors.panel)
        .stroke(Stroke::new(1., colors.edge))
        .inner_margin(15)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            draw(ui);
        });
}
pub(super) fn primary<'a>(ui: &egui::Ui, label: &'a str) -> egui::Button<'a> {
    let colors = palette(ui);
    egui::Button::new(RichText::new(label).strong().color(colors.base))
        .fill(colors.accent)
        .corner_radius(7)
        .min_size(vec2(0., 38.))
}
fn age(unix_time: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    match now.saturating_sub(unix_time) {
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86400),
    }
}
fn tag(ui: &mut egui::Ui, label: &str) {
    let colors = palette(ui);
    ui.label(RichText::new(label).size(12.).color(colors.accent).strong());
}
pub(super) fn number(n: f64) -> String {
    if n.abs() >= 1e9 {
        format!("{:.2}B", n / 1e9)
    } else if n.abs() >= 1e6 {
        format!("{:.2}M", n / 1e6)
    } else if n.abs() >= 1e4 {
        format!("{:.2}k", n / 1e3)
    } else if n > 0. && n < 0.01 {
        format!("{n:.4}")
    } else {
        format!("{n:.2}")
    }
}
fn stats(ui: &mut egui::Ui, readings: [(&str, String); 4]) {
    let colors = palette(ui);
    let cols = if ui.available_width() >= 650. {
        4
    } else if ui.available_width() >= 310. {
        2
    } else {
        1
    };
    let longest = readings
        .iter()
        .map(|(_, v)| v.chars().count())
        .max()
        .unwrap_or(1)
        .max(1);
    for (row_index, row) in readings.chunks(cols).enumerate() {
        ui.columns(cols, |uis| {
            for (i, (col, (label, value))) in uis.iter_mut().zip(row).enumerate() {
                surface(col, |ui| {
                    ui.label(RichText::new(*label).size(13.).color(colors.muted));
                    let size = (ui.available_width() / (longest as f32 * 0.63)).clamp(13., 23.);
                    ui.label(RichText::new(value).monospace().size(size).color(
                        [colors.mint, colors.sky, colors.accent, colors.amber]
                            [row_index * cols + i],
                    ));
                });
            }
        });
    }
}
// A small dusk skyline in the unused part of the navigation rail.
fn dusk(ui: &mut egui::Ui) {
    let colors = palette(ui);
    if ui.available_height() < 120. {
        return;
    }
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 98.), egui::Sense::hover());
    let p = ui.painter_at(area);
    let at = |x: f32, y: f32| area.min + vec2(x * area.width(), y * area.height());
    for (x, y) in [
        (0.1, 0.28),
        (0.24, 0.12),
        (0.39, 0.32),
        (0.53, 0.19),
        (0.91, 0.22),
        (0.85, 0.48),
    ] {
        p.circle_filled(at(x, y), 1.3, colors.text);
    }
    for (r, a) in [(27., 12), (22., 22), (18., 36)] {
        p.circle_filled(
            at(0.7, 0.35),
            r,
            Color32::from_rgba_unmultiplied(255, 174, 180, a),
        );
    }
    p.circle_filled(at(0.7, 0.35), 15., colors.amber);
    for (color, heights) in [
        (
            Color32::from_rgb(139, 111, 182),
            [0.66, 0.48, 0.62, 0.36, 0.54, 0.67, 0.46, 0.59, 0.49],
        ),
        (
            Color32::from_rgb(83, 70, 132),
            [0.57, 0.65, 0.54, 0.66, 0.78, 0.60, 0.72, 0.54, 0.68],
        ),
        (
            Color32::from_rgb(45, 40, 76),
            [0.70, 0.81, 0.72, 0.8, 0.88, 0.77, 0.72, 0.81, 0.65],
        ),
    ] {
        let mut ridge = egui::Mesh::default();
        for (i, h) in heights.into_iter().enumerate() {
            let x = i as f32 / 8.;
            ridge.colored_vertex(at(x, h), color);
            ridge.colored_vertex(at(x, 1.), color);
            if i > 0 {
                let k = (i * 2) as u32;
                ridge.add_triangle(k - 2, k - 1, k);
                ridge.add_triangle(k, k - 1, k + 1);
            }
        }
        p.add(ridge);
    }
}

fn nav(ui: &mut egui::Ui, current: &mut Page, page: Page, name: &str) {
    let colors = palette(ui);
    let selected = *current == page;
    let response = ui.add_sized(
        [ui.available_width(), 42.],
        egui::Button::new("")
            .fill(if selected {
                colors.tint
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(7),
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    if response.clicked() {
        *current = page;
    }
    let rect = response.rect;
    let p = ui.painter();
    if response.hovered() && !selected {
        p.rect_filled(rect, 7, colors.panel);
    }
    if response.has_focus() {
        p.rect_stroke(
            rect,
            7,
            Stroke::new(1., colors.accent),
            egui::StrokeKind::Inside,
        );
    }
    let color = if selected {
        colors.accent
    } else if response.hovered() {
        colors.text
    } else {
        colors.muted
    };
    let origin = rect.left_center() + vec2(22., 0.);
    let stroke = Stroke::new(1.65, color);
    let line = |a, b, c, d| {
        p.line_segment([origin + vec2(a, b), origin + vec2(c, d)], stroke);
    };
    let box_at = |x, y, w, h| {
        p.rect_stroke(
            egui::Rect::from_min_size(origin + vec2(x, y), vec2(w, h)),
            1,
            stroke,
            egui::StrokeKind::Middle,
        );
    };
    match page {
        Page::Overview => {
            for x in [-8., 2.] {
                for y in [-8., 2.] {
                    box_at(x, y, 6., 6.);
                }
            }
        }
        Page::Benchmarks => {
            for (x, h) in [(-7., 7.), (0., 15.), (7., 11.)] {
                line(x, 7., x, 7. - h);
            }
        }
        Page::Stress => {
            line(-9., 2., -4., 2.);
            line(-4., 2., -1., -8.);
            line(-1., -8., 3., 8.);
            line(3., 8., 6., 0.);
            line(6., 0., 10., 0.);
        }
        Page::Health => {
            p.circle_stroke(origin, 8., stroke);
            line(-4., 0., 4., 0.);
            line(0., -4., 0., 4.);
        }
        Page::Results => {
            box_at(-7., -9., 14., 18.);
            for y in [-4., 0., 4.] {
                line(-3., y, 3., y);
            }
        }
        Page::Settings => {
            for (y, x) in [(-6., -3.), (0., 4.), (6., -2.)] {
                line(-9., y, x - 2., y);
                line(x + 2., y, 9., y);
                p.circle_stroke(origin + vec2(x, y), 2., stroke);
            }
        }
    }
    p.text(
        origin + vec2(22., 0.),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(15.),
        color,
    );
}
impl App {
    pub(super) fn shell(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        let narrow = ui.available_width() < 760. || ui.available_height() < 490.;
        let margin = if narrow { 12 } else { 22 };
        if self.busy() {
            egui::CentralPanel::default()
                .frame(Frame::new().fill(colors.base).inner_margin(margin))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("monitor", self.run_id))
                        .show(ui, |ui| self.monitor(ui));
                });
            return;
        }
        let pages = [
            (Page::Overview, "Overview"),
            (Page::Benchmarks, "Benchmarks"),
            (Page::Stress, "Stress tests"),
            (Page::Health, "Health"),
            (Page::Results, "Results"),
        ];
        if !narrow {
            egui::Panel::left("navigation")
                .exact_size(182.)
                .resizable(false)
                .frame(Frame::new().fill(colors.canvas).inner_margin(12))
                .show(ui, |ui| {
                    ui.add_space(8.);
                    ui.horizontal(|ui| {
                        logo(ui);
                        ui.label(RichText::new("FlashTruth").size(20.).strong());
                    });
                    ui.add_space(20.);
                    for (page, name) in pages {
                        nav(ui, &mut self.page, page, name);
                    }
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.label(
                            RichText::new(format!("v{PRODUCT_VERSION}"))
                                .color(colors.muted)
                                .size(13.),
                        );
                        nav(ui, &mut self.page, Page::Settings, "Settings");
                        dusk(ui);
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(colors.base).inner_margin(margin))
            .show(ui, |ui| {
                if narrow && (ui.available_width() < 460. || ui.available_height() < 320.) {
                    let active = pages
                        .iter()
                        .find(|(page, _)| *page == self.page)
                        .map_or("Settings", |(_, name)| *name);
                    egui::ComboBox::from_id_salt("compact-navigation")
                        .selected_text(active)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for (page, name) in
                                pages.into_iter().chain([(Page::Settings, "Settings")])
                            {
                                ui.selectable_value(&mut self.page, page, name);
                            }
                        });
                } else if narrow {
                    ui.horizontal_wrapped(|ui| {
                        for (page, name) in pages.into_iter().chain([(Page::Settings, "Settings")])
                        {
                            ui.selectable_value(&mut self.page, page, name);
                        }
                    });
                    ui.separator();
                }
                if self.page == Page::Results && !self.report.results.is_empty() {
                    self.results(ui);
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(("page", self.page as u8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        self.notices(ui);
                        match self.page {
                            Page::Overview => self.overview(ui),
                            Page::Benchmarks => self.benchmarks(ui),
                            Page::Health => self.health(ui),
                            Page::Results => self.results(ui),
                            Page::Stress => surface(ui, |ui| self.stress(ui)),
                            Page::Settings => surface(ui, |ui| self.settings(ui)),
                        }
                    });
            });
    }
    pub(super) fn notices(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        if !self.cache_error.is_empty() {
            ui.colored_label(colors.amber, &self.cache_error);
        }
        if !self.status.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Dismiss").clicked() {
                    self.status.clear();
                }
                ui.colored_label(
                    if self.status.starts_with("Completed") {
                        colors.accent
                    } else {
                        colors.amber
                    },
                    &self.status,
                );
            });
        }
    }
    pub(super) fn overview(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        Self::title(ui, "Overview", "System hardware and benchmark profiles");
        if let Some(last) = &self.last_run
            && let Some(r) = last.results.last()
        {
            let mut view = false;
            surface(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    tag(ui, "LAST COMPLETED");
                    ui.strong(r.test.name());
                    ui.label(
                        RichText::new(guide::quantity(r.summary.mean, &r.unit))
                            .monospace()
                            .color(colors.accent),
                    );
                    ui.colored_label(colors.muted, age(last.unix_time));
                    view = ui.button("View results").clicked();
                });
            });
            if view {
                self.open_latest();
            }
        }
        surface(ui, |ui| {
            self.profile(ui);
            let seconds = self
                .selected
                .iter()
                .map(|t| t.estimated_seconds(&self.prefs.config))
                .sum::<u64>();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.discovering && !self.io_busy && !self.selected.is_empty(),
                        primary(ui, "Run selected tests"),
                    )
                    .clicked()
                {
                    self.combined = false;
                    self.request_run(self.jobs(self.selected.clone()));
                }
                ui.label(format!(
                    "{}   ·   ~{} min {} s + setup",
                    count_label(self.selected.len(), "test"),
                    seconds / 60,
                    seconds % 60
                ));
                if ui.button("Customize").clicked() {
                    self.page = Page::Benchmarks;
                }
            });
            ui.label(
                RichText::new(
                    "Storage tests create temporary files. Review the write limit before starting.",
                )
                .small()
                .color(colors.muted),
            );
        });
        egui::CollapsingHeader::new("First time here?  ·  Quick start").show(ui, |ui| {
            for paragraph in include_str!("../../../QUICKSTART.txt")
                .split("\n\n")
                .skip(1)
            {
                ui.label(paragraph.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        });
        if self.discovering {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading hardware…");
            });
            return;
        }
        let h = &self.hardware;
        let gib = |n: u64| format!("{:.1} GiB", n as f64 / (1024. * MIB as f64));
        let devices = graphics_summary(&h.adapters);
        let facts = [
            (
                "Processor",
                h.cpu.clone(),
                format!(
                    "{}  ·  {}  ·  {}",
                    h.physical_cores
                        .map_or("Unknown core count".into(), |n| count_label(n, "core")),
                    count_label(h.logical_threads, "thread"),
                    h.architecture
                ),
            ),
            (
                "Graphics",
                devices.first().cloned().unwrap_or("Unavailable".into()),
                devices
                    .iter()
                    .skip(1)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            (
                "Memory",
                gib(h.memory_bytes),
                format!("{} available", gib(h.available_memory_bytes)),
            ),
            (
                "Storage",
                count_label(h.volumes.len(), "volume"),
                h.volumes
                    .iter()
                    .take(3)
                    .map(|v| format!("{} {}", v.kind, gib(v.total)))
                    .collect::<Vec<_>>()
                    .join("  ·  "),
            ),
        ];
        let cols = if ui.available_width() > 540. { 2 } else { 1 };
        for row in facts.chunks(cols) {
            ui.columns(cols, |uis| {
                for (col, (title, value, detail)) in uis.iter_mut().zip(row) {
                    surface(col, |ui| {
                        ui.set_min_height(80.);
                        let color = match *title {
                            "Processor" => colors.accent,
                            "Graphics" => colors.coral,
                            "Memory" => colors.sky,
                            _ => colors.mint,
                        };
                        ui.label(RichText::new(*title).color(color).monospace().strong());
                        ui.label(RichText::new(value).size(17.).strong());
                        if !detail.is_empty() {
                            ui.colored_label(colors.muted, detail);
                        }
                    });
                }
            });
        }
        surface(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let count = diagnostics::health(h).len();
                ui.strong("System health");
                if count == 0 {
                    ui.colored_label(colors.accent, "No warnings in available readings");
                } else {
                    ui.colored_label(colors.amber, count_label(count, "observation"));
                }
                if ui.button("View health").clicked() {
                    self.page = Page::Health;
                }
            });
            ui.label(format!(
                "{}  ·  {}",
                h.os.as_deref().unwrap_or("OS unavailable"),
                h.motherboard.as_deref().unwrap_or("Board unavailable")
            ));
            let readings = h
                .sensors
                .iter()
                .filter_map(|s| s.celsius.map(|c| format!("{}  {c:.0} °C", s.label)))
                .collect::<Vec<_>>();
            if readings.is_empty() {
                ui.colored_label(colors.muted, "Temperatures unavailable");
            } else {
                ui.collapsing(format!("Temperature readings ({})", readings.len()), |ui| {
                    for s in readings {
                        ui.label(s);
                    }
                });
            }
        });
    }
    pub(super) fn open_latest(&mut self) {
        if let Some(r) = &self.last_run {
            if self.viewing_imported || self.report.results.is_empty() {
                self.show_report(r.clone(), true);
            } else {
                self.table.new_report();
                self.graph_mode = 0;
                self.bytes_axis = false;
                self.written_axis = false;
                self.result_index = self.report.results.len() - 1;
                self.results_epoch += 1;
            }
            self.page = Page::Results;
        }
    }
    fn monitor(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        ui.set_min_width(ui.available_width());
        let stopping = self.active.iter().any(|w| w.cancelling.is_some());
        ui.horizontal(|ui| {
            tag(ui, if stopping { "STOPPING" } else { "LIVE" });
            ui.label(format!(
                "{} of {} finished",
                self.queue_finished, self.queue_total
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !stopping,
                        egui::Button::new(RichText::new("Stop   Esc").color(colors.coral).strong())
                            .fill(colors.danger)
                            .min_size(vec2(108., 36.)),
                    )
                    .clicked()
                {
                    self.cancel();
                }
            });
        });
        if self.active.is_empty() {
            ui.spinner();
            return;
        }
        if !self.active.iter().any(|w| Some(w.test) == self.live_test) {
            self.live_test = Some(self.active[0].test);
        }
        if self.active.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for w in &self.active {
                    ui.selectable_value(&mut self.live_test, Some(w.test), w.test.name());
                }
            });
        }
        let w = self
            .active
            .iter()
            .find(|w| Some(w.test) == self.live_test)
            .unwrap_or(&self.active[0]);
        let test = w.test;
        let elapsed = w.started.elapsed().as_secs_f64();
        let remaining = (test.estimated_seconds(&w.config) as f64 - elapsed).max(0.);
        let progress = (self.queue_finished as f32
            + self
                .active
                .iter()
                .map(|w| {
                    (w.started.elapsed().as_secs_f32()
                        / w.test.estimated_seconds(&w.config).max(1) as f32)
                        .min(0.99)
                })
                .sum::<f32>())
            / self.queue_total.max(1) as f32;
        let live = self
            .live_curves
            .iter()
            .find(|(t, _)| *t == test)
            .map_or(&[][..], |(_, s)| s.as_slice());
        let phases: Vec<_> = self
            .live_phases
            .iter()
            .filter(|(t, _)| *t == test)
            .map(|(_, p)| p.clone())
            .collect();
        let last = live.last();
        let unit = test.unit();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(test.name()).strong().size(25.));
            ui.colored_label(
                colors.muted,
                phases.last().map_or("Preparing…", |p| p.label.as_str()),
            );
        });
        ui.add(
            egui::ProgressBar::new(progress)
                .fill(colors.accent)
                .desired_height(5.),
        );
        let peak = last.and_then(|s| s.temperature_c).or_else(|| {
            self.telemetry
                .as_ref()?
                .temperatures
                .iter()
                .filter_map(|t| t.celsius)
                .max_by(f32::total_cmp)
        });
        let current = format!("Current · {unit}");
        stats(
            ui,
            [
                (&current, last.map_or("—".into(), |s| number(s.value))),
                ("Elapsed", format!("{elapsed:.1} s")),
                ("Est. remaining", format!("{remaining:.1} s")),
                (
                    "Hottest sensor",
                    peak.map_or("Unavailable".into(), |t| format!("{t:.1} °C")),
                ),
            ],
        );
        surface(ui, |ui| {
            if live.is_empty() {
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 200.),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.add_space(65.);
                        ui.spinner();
                        ui.label("Waiting for the first measurement…");
                    },
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    metric_controls(ui, live, test, &mut self.live_mode);
                    if live.iter().any(|s| s.temperature_c.is_some()) {
                        ui.checkbox(&mut self.show_temperature, "Temperature");
                    }
                });
                ui.push_id((self.run_id, self.queue_finished, test.name()), |ui| {
                    curve(
                        ui,
                        live,
                        unit,
                        self.live_mode,
                        None,
                        self.show_temperature,
                        "live_curve",
                        &phases,
                        self.bytes_axis,
                        self.written_axis,
                    );
                });
                if live.iter().any(|s| s.bytes > 0) {
                    ui.horizontal_wrapped(|ui| {
                        axis_controls(ui, live, &mut self.bytes_axis, &mut self.written_axis)
                    });
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let c = &w.config;
            ui.label(format!(
                "Duty {}%    ·    Stop at {:.0} °C",
                c.intensity, c.thermal_limit_c
            ));
            match test.category() {
                Category::Storage => {
                    ui.label(format!(
                        "{} KiB blocks    ·    QD {}    ·    {} MiB write cap",
                        c.block_kib, c.queue_depth, c.write_budget_mib
                    ));
                }
                Category::Gpu => {
                    if let Some(a) = self.hardware.adapters.get(c.adapter) {
                        ui.label(&a.name);
                    }
                }
                Category::Memory => {
                    ui.label(format!("{} KiB working set", c.working_set_bytes() / 1024));
                }
                _ => {}
            }
            if let Some(clock) = last.and_then(|s| s.clock_mhz) {
                ui.label(format!("CPU {clock} MHz"));
            }
            if let Some(t) = &self.telemetry {
                if let Some(v) = t.cpu_percent {
                    ui.label(format!("CPU {v:.0}%"));
                }
                if let Some(v) = t.background_cpu_percent {
                    ui.label(format!("Other processes {v:.0}%"));
                }
                ui.label(format!("{} MiB free RAM", t.available_memory_bytes / MIB));
            }
            ui.label(format!(
                "{} errors",
                self.report.outcomes[self.outcome_start..]
                    .iter()
                    .map(|o| o.error_count)
                    .sum::<u64>()
            ));
        });
        if let Some(t) = &self.telemetry {
            ui.collapsing("All temperature sensors", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for s in &t.temperatures {
                        if let Some(v) = s.celsius {
                            ui.label(
                                RichText::new(format!("{}  {v:.0} °C", s.label))
                                    .size(12.)
                                    .color(colors.muted),
                            );
                        }
                    }
                });
            });
        }
    }
}

pub(super) fn count_label(n: usize, name: &str) -> String {
    if n == 1 {
        format!("{n} {name}")
    } else if let Some(stem) = name.strip_suffix('y')
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        format!("{n} {stem}ies")
    } else {
        format!("{n} {name}s")
    }
}

// Group backend views only for display. Do not change the worker's adapter index.
// Repeated entries on the same backend can represent identical physical cards.
fn graphics_summary(adapters: &[hardware::Adapter]) -> Vec<String> {
    let mut groups: Vec<(&hardware::Adapter, Vec<&str>, Option<u64>)> = Vec::new();
    // Consider native views first. OpenGL sometimes reports an unknown type
    // and a renderer suffix (e.g. /PCIe/SSE2). Never guess between two cards.
    let is_gl = |a: &&hardware::Adapter| a.backend == "Gl";
    for a in adapters
        .iter()
        .filter(|a| !is_gl(a))
        .chain(adapters.iter().filter(is_gl))
    {
        let backend = match a.backend.as_str() {
            "Dx12" => "DirectX 12",
            "Gl" => "OpenGL",
            other => other,
        };
        let gl = a.backend == "Gl";
        let name = if gl {
            a.name.strip_suffix("/PCIe/SSE2").unwrap_or(&a.name)
        } else {
            &a.name
        };
        let mut candidates = groups.iter().enumerate().filter(|(_, (first, apis, mem))| {
            first.name.trim().eq_ignore_ascii_case(name.trim())
                && (first.device_type == a.device_type || (gl && a.device_type == "Other"))
                && !apis.contains(&backend)
                && mem.zip(a.memory_bytes).is_none_or(|(x, y)| x == y)
        });
        if let Some((index, _)) = candidates.next()
            && (!gl || candidates.next().is_none())
        {
            let (_, apis, memory) = &mut groups[index];
            apis.push(backend);
            *memory = memory.or(a.memory_bytes);
        } else {
            groups.push((a, vec![backend], a.memory_bytes));
        }
    }
    groups
        .into_iter()
        .map(|(a, apis, memory)| {
            if a.backend == "Gl" && apis.len() == 1 {
                return format!("OpenGL renderer · {} (device match unavailable)", a.name);
            }
            let kind = match a.device_type.as_str() {
                "DiscreteGpu" => "Discrete",
                "IntegratedGpu" => "Integrated",
                "Cpu" => "Software",
                other => other,
            };
            let capacity = memory.map_or_else(String::new, |n| {
                format!(" · {:.1} GiB", n as f64 / (1024. * MIB as f64))
            });
            format!("{} · {kind}{capacity} · {}", a.name, apis.join(" / "))
        })
        .collect()
}

#[test]
fn overview_groups_backends_without_hiding_same_model_cards() {
    let dx = hardware::Adapter {
        name: "RTX".into(),
        backend: "Dx12".into(),
        device_type: "DiscreteGpu".into(),
        ..Default::default()
    };
    let vk = hardware::Adapter {
        backend: "Vulkan".into(),
        memory_bytes: Some(4 * 1024 * MIB),
        ..dx.clone()
    };
    let rows = graphics_summary(&[dx.clone(), vk.clone(), dx, vk]);
    assert_eq!(rows, ["RTX · Discrete · 4.0 GiB · DirectX 12 / Vulkan"; 2]);
    assert!(graphics_summary(&[]).is_empty());
}

#[test]
fn overview_matches_only_unambiguous_opengl_views() {
    let gpu = hardware::Adapter {
        name: "RTX 3050".into(),
        backend: "Vulkan".into(),
        device_type: "DiscreteGpu".into(),
        ..Default::default()
    };
    let gl = hardware::Adapter {
        name: "RTX 3050/PCIe/SSE2".into(),
        backend: "Gl".into(),
        device_type: "Other".into(),
        ..Default::default()
    };
    assert_eq!(
        graphics_summary(&[gl.clone(), gpu.clone()]),
        ["RTX 3050 · Discrete · Vulkan / OpenGL"]
    );
    let ambiguous = graphics_summary(&[gpu.clone(), gpu, gl]);
    assert_eq!(ambiguous.len(), 3);
    assert!(ambiguous[2].contains("device match unavailable"));
}

#[test]
fn overview_count_labels() {
    assert_eq!(count_label(0, "test"), "0 tests");
    assert_eq!(count_label(1, "test"), "1 test");
    assert_eq!(count_label(2, "test"), "2 tests");
    assert_eq!(count_label(1, "thread"), "1 thread");
    assert_eq!(count_label(1, "reading"), "1 reading");
    assert_eq!(count_label(2, "thread"), "2 threads");
    assert_eq!(count_label(1, "volume"), "1 volume");
    assert_eq!(count_label(1, "observation"), "1 observation");
    assert_eq!(count_label(0, "volume"), "0 volumes");
    assert_eq!(count_label(2, "observation"), "2 observations");
}
