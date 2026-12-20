use eframe::egui::{self, Color32, RichText};
use egui_plot::{AxisHints, HPlacement, Legend, Line, Plot, VLine};
use flashtruth_core::{reports::Report, *};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
const ACCENT: Color32 = Color32::from_rgb(87, 216, 201);
const MUTED: Color32 = Color32::from_rgb(145, 164, 176);
const AMBER: Color32 = Color32::from_rgb(232, 184, 93);
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Overview,
    Benchmarks,
    Stress,
    Health,
    Results,
    Settings,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Preferences {
    config: Config,
    profile: Profile,
    scale: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            config: Config::default(),
            profile: Profile::Quick,
            scale: 1.0,
        }
    }
}
enum Message {
    Hardware(Box<hardware::Hardware>),
    Opened(Box<Report>, bool),
    Status(String),
    Directory(PathBuf),
}
pub struct App {
    page: Page,
    category: Category,
    prefs: Preferences,
    report: Report,
    hardware: hardware::Hardware,
    viewing_imported: bool,
    comparison: Option<Report>,
    selected: Vec<Test>,
    directory: PathBuf,
    pending: VecDeque<Job>,
    active: Vec<crate::worker::Worker>,
    live_curves: Vec<(Test, Vec<Sample>)>,
    live_test: Option<Test>,
    live_phases: Vec<(Test, PhaseAnnotation)>,
    written_axis: bool,
    status: String,
    phase: String,
    telemetry: Option<Telemetry>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    discovering: bool,
    io_busy: bool,
    confirm: Option<Vec<Job>>,
    combined: bool,
    stress_tests: Vec<Test>,
    stress_seconds: u64,
    stress_write_budget_mib: u64,
    stress_ack: bool,
    show_temperature: bool,
    bytes_axis: bool,
    result_index: usize,
    graph_mode: usize,
    live_mode: usize,
    scaling_dimension: usize,
    queue_total: usize,
    queue_finished: usize,
}
fn prefs_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("org", "FlashTruth", "FlashTruth")
        .map(|d| d.config_dir().join("preferences.toml"))
}
fn discover(tx: Sender<Message>, ctx: egui::Context) {
    std::thread::spawn(move || {
        if let Ok(path) = crate::worker::journal_path() {
            match recovery::OwnedDirectory::recover(&path) {
                Ok(summary) => {
                    if summary.removed > 0 || summary.rejected > 0 {
                        let _=tx.send(Message::Status(format!("Recovered {} abandoned workspaces; {} unverifiable entries left untouched.",summary.removed,summary.rejected)));
                    }
                }
                Err(e) => {
                    let _ = tx.send(Message::Status(e.to_string()));
                }
            }
        }
        let mut h = hardware::discover();
        match std::panic::catch_unwind(|| flashtruth_engines::gpu::adapters(&h.gpu_memory)) {
            Ok(adapters) => h.adapters = adapters,
            Err(_) => h.health.push((
                "GPU discovery".into(),
                "Unavailable: driver enumeration failed; other tests remain available.".into(),
            )),
        }
        let _ = tx.send(Message::Hardware(Box::new(h)));
        ctx.request_repaint();
    });
}
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style_of(egui::Theme::Dark)).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::from_rgb(17, 23, 29);
        style.visuals.window_fill = Color32::from_rgb(24, 33, 41);
        style.visuals.extreme_bg_color = Color32::from_rgb(12, 18, 23);
        style.visuals.selection.bg_fill = Color32::from_rgb(29, 85, 81);
        style.visuals.selection.stroke.color = ACCENT;
        style.spacing.item_spacing = egui::vec2(12., 10.);
        style.spacing.button_padding = egui::vec2(14., 9.);
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
        let prefs = prefs_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str::<Preferences>(&s).ok())
            .filter(|p| p.config.validate().is_ok() && (0.75..=2.).contains(&p.scale))
            .unwrap_or_default();
        cc.egui_ctx.set_zoom_factor(prefs.scale);
        let (tx, rx) = mpsc::channel();
        discover(tx.clone(), cc.egui_ctx.clone());
        Self::state(prefs, tx, rx)
    }
    fn state(prefs: Preferences, tx: Sender<Message>, rx: Receiver<Message>) -> Self {
        let selected = prefs.profile.tests();
        Self {
            page: Page::Overview,
            category: Category::Storage,
            prefs,
            report: Report::new(hardware::Hardware::default()),
            hardware: hardware::Hardware::default(),
            viewing_imported: false,
            comparison: None,
            selected,
            directory: directories::UserDirs::new()
                .map_or_else(std::env::temp_dir, |d| d.home_dir().to_path_buf()),
            pending: VecDeque::new(),
            active: vec![],
            live_curves: vec![],
            live_test: None,
            live_phases: vec![],
            written_axis: false,
            status: String::new(),
            phase: String::new(),
            telemetry: None,
            tx,
            rx,
            discovering: true,
            io_busy: false,
            confirm: None,
            combined: false,
            stress_tests: vec![Test::IntegerMulti],
            stress_seconds: 60,
            stress_write_budget_mib: 256,
            stress_ack: false,
            show_temperature: false,
            bytes_axis: false,
            result_index: 0,
            graph_mode: 0,
            live_mode: 0,
            scaling_dimension: 0,
            queue_total: 0,
            queue_finished: 0,
        }
    }
    fn busy(&self) -> bool {
        !self.active.is_empty() || !self.pending.is_empty()
    }
    fn jobs(&self, tests: Vec<Test>) -> Vec<Job> {
        tests
            .into_iter()
            .map(|test| {
                let mut config = self.prefs.config.clone();
                config.adapter_key = self
                    .hardware
                    .adapters
                    .get(config.adapter)
                    .map(|a| format!("{}|{}", a.backend, a.name));
                if self.prefs.profile != Profile::Custom
                    && matches!(test, Test::RandomRead | Test::RandomWrite | Test::MixedIo)
                {
                    config.block_kib = 4;
                }
                Job {
                    test,
                    config,
                    directory: self.directory.clone(),
                }
            })
            .collect()
    }
    fn request_run(&mut self, jobs: Vec<Job>) {
        if self.busy() || self.confirm.is_some() || self.io_busy {
            return;
        }
        if jobs.is_empty() {
            self.status = "Select at least one test.".into();
            return;
        }
        for j in &jobs {
            if let Err(e) = j.config.validate() {
                self.status = e.to_string();
                return;
            }
        }
        if jobs.iter().any(|j| j.config.combined) {
            let reserve: u64 = jobs.iter().map(|j| j.test.resource_bytes(&j.config)).sum();
            if reserve > self.hardware.available_memory_bytes / 2 {
                self.status="Combined resource reservations exceed half the last observed available RAM. Reduce working sets or refresh hardware readings.".into();
                return;
            }
        }
        if jobs.iter().any(|j| j.test.uses_files()) {
            self.confirm = Some(jobs);
        } else {
            self.enqueue(jobs);
        }
    }
    fn enqueue(&mut self, jobs: Vec<Job>) {
        if self.viewing_imported {
            self.comparison = Some(self.report.clone());
            self.report = Report::new(self.hardware.clone());
            self.viewing_imported = false;
        }
        self.phase.clear();
        self.live_curves.clear();
        self.live_phases.clear();
        self.telemetry = None;
        self.queue_total = jobs.len();
        self.queue_finished = 0;
        self.pending = jobs.into();
        self.status = "Scheduled. Results remain in memory until you export them.".into();
    }
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Message::Hardware(h) => {
                    self.hardware = *h;
                    if !self.viewing_imported && self.report.results.is_empty() {
                        self.report.hardware = self.hardware.clone();
                    }
                    self.discovering = false;
                }
                Message::Opened(r, compare) => {
                    if compare {
                        self.comparison = Some(*r);
                    } else {
                        self.report = *r;
                        self.viewing_imported = true;
                        self.result_index = 0;
                    }
                    self.page = Page::Results;
                    self.io_busy = false;
                }
                Message::Status(s) => {
                    self.status = s;
                    self.io_busy = false;
                }
                Message::Directory(p) => {
                    self.directory = p;
                    self.io_busy = false;
                }
            }
        }
        let mut done = vec![];
        let mut failure = false;
        for (index, w) in self.active.iter_mut().enumerate() {
            w.watchdog();
            while let Ok(event) = w.rx.try_recv() {
                match event {
                    Event::Telemetry(t) => self.telemetry = Some(t),
                    Event::Phase(s) => {
                        self.phase = format!("{} · {s}", w.test.name());
                        let sample_start = self
                            .live_curves
                            .iter()
                            .find(|(t, _)| *t == w.test)
                            .map_or(0, |(_, v)| v.len());
                        self.live_phases.push((
                            w.test,
                            PhaseAnnotation {
                                label: s,
                                sample_start,
                                wall_s: w.started.elapsed().as_secs_f64(),
                                elapsed_s: None,
                            },
                        ));
                    }
                    Event::Sample(s) => {
                        if let Some((_, curve)) = self
                            .live_curves
                            .iter_mut()
                            .find(|(test, _)| *test == w.test)
                        {
                            curve.push(s);
                        } else {
                            self.live_curves.push((w.test, vec![s]));
                        }
                    }
                    Event::Complete(r) => {
                        if w.config.stress {
                            let early = w.test.uses_files()
                                && r.duration_s < w.config.seconds as f64
                                && r.limitations
                                    .iter()
                                    .any(|l| l.contains("Write budget reached"));
                            let (status, message) = if early {
                                (
                                    "Budget reached",
                                    "The write cap ended the test early. Checks passed only for the observed interval.",
                                )
                            } else {
                                (
                                    "Completed",
                                    "Output checks passed for the observed duration. Whole-machine stability remains unverified.",
                                )
                            };
                            self.report.outcomes.push(reports::Outcome {
                                test: w.test,
                                status: status.into(),
                                message: message.into(),
                                config: Some(w.config.clone()),
                                wall_seconds: w.started.elapsed().as_secs_f64(),
                                error_count: 0,
                                partial_samples: vec![],
                            });
                        }
                        self.report.results.push(*r);
                        self.result_index = self.report.results.len() - 1;
                        self.status = format!("Completed {}", w.test.name());
                        done.push(index);
                        self.queue_finished += 1;
                    }
                    Event::Skipped(e) => {
                        self.status = format!("Skipped {}: {e}", w.test.name());
                        self.report.outcomes.push(reports::Outcome {
                            test: w.test,
                            status: "Skipped".into(),
                            config: Some(w.config.clone()),
                            wall_seconds: w.started.elapsed().as_secs_f64(),
                            error_count: 0,
                            partial_samples: self
                                .live_curves
                                .iter()
                                .find(|(test, _)| *test == w.test)
                                .map_or_else(Vec::new, |(_, s)| s.clone()),
                            message: e,
                        });
                        done.push(index);
                        self.queue_finished += 1;
                    }
                    Event::Failed(e) => {
                        self.status = format!("{}: {e}", w.test.name());
                        self.report.outcomes.push(reports::Outcome {
                            test: w.test,
                            status: "Failed".into(),
                            config: Some(w.config.clone()),
                            wall_seconds: w.started.elapsed().as_secs_f64(),
                            error_count: 1,
                            partial_samples: self
                                .live_curves
                                .iter()
                                .find(|(test, _)| *test == w.test)
                                .map_or_else(Vec::new, |(_, s)| s.clone()),
                            message: e,
                        });
                        done.push(index);
                        self.queue_finished += 1;
                        failure = true;
                    }
                    Event::Cancelled => {
                        self.report.outcomes.push(reports::Outcome {
                            test: w.test,
                            status: "Cancelled".into(),
                            config: Some(w.config.clone()),
                            wall_seconds: w.started.elapsed().as_secs_f64(),
                            error_count: 0,
                            partial_samples: self
                                .live_curves
                                .iter()
                                .find(|(test, _)| *test == w.test)
                                .map_or_else(Vec::new, |(_, s)| s.clone()),
                            message: "User or watchdog cancellation; no completed result.".into(),
                        });
                        self.status = "Cancelled. Temporary files are being cleaned up.".into();
                        done.push(index);
                        failure = true;
                    }
                }
            }
        }
        done.sort_unstable();
        done.dedup();
        for i in done.into_iter().rev() {
            self.active.remove(i);
        }
        if failure {
            self.pending.clear();
            for w in &mut self.active {
                w.cancel();
            }
        }
        let capacity = if self.active.iter().any(|w| w.config.combined)
            || self.pending.front().is_some_and(|j| j.config.combined)
        {
            self.queue_total.max(1)
        } else {
            1
        };
        while self.active.len() < capacity {
            let Some(job) = self.pending.pop_front() else {
                break;
            };
            self.live_curves.retain(|(test, _)| *test != job.test);
            self.live_phases.retain(|(test, _)| *test != job.test);
            self.live_test = Some(job.test);
            let test = job.test;
            let config = job.config.clone();
            match crate::worker::Worker::start(job, ctx.clone()) {
                Ok(w) => self.active.push(w),
                Err(e) => {
                    self.status = e.to_string();
                    self.report.outcomes.push(reports::Outcome {
                        test,
                        status: "Failed".into(),
                        message: e.to_string(),
                        config: Some(config),
                        wall_seconds: 0.,
                        error_count: 1,
                        partial_samples: vec![],
                    });
                    self.pending.clear();
                    for worker in &mut self.active {
                        worker.cancel();
                    }
                    break;
                }
            }
        }
        if self.busy() || self.discovering || self.io_busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
    fn cancel(&mut self) {
        self.confirm = None;
        self.pending.clear();
        for w in &mut self.active {
            w.cancel();
        }
        self.status =
            "Cancellation requested; blocked device calls are terminated after five seconds."
                .into();
    }
    fn title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
        ui.add_space(8.);
        ui.label(RichText::new(title).size(28.).strong());
        ui.label(RichText::new(subtitle).color(MUTED));
        ui.add_space(16.);
    }
    fn profile(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Profile");
            for p in [
                Profile::Quick,
                Profile::Standard,
                Profile::Deep,
                Profile::Custom,
            ] {
                if ui
                    .selectable_value(&mut self.prefs.profile, p, format!("{p:?}"))
                    .changed()
                    && p != Profile::Custom
                {
                    p.apply(&mut self.prefs.config);
                    self.selected = p.tests();
                }
            }
        });
    }
    fn overview(&mut self, ui: &mut egui::Ui) {
        Self::title(
            ui,
            "Know what your hardware sustains.",
            "Real workloads. Transparent measurements. Entirely offline.",
        );
        if self.discovering {
            ui.spinner();
            ui.label("Discovering hardware…");
        }
        let h = &self.hardware;
        egui::Grid::new("hardware")
            .num_columns(2)
            .spacing([30., 18.])
            .show(ui, |ui| {
                row(
                    ui,
                    "PROCESSOR",
                    &format!(
                        "{}\n{} logical threads · {} physical cores · {}",
                        h.cpu,
                        h.logical_threads,
                        h.physical_cores
                            .map_or("Unavailable".into(), |n| n.to_string()),
                        h.architecture
                    ),
                );
                row(
                    ui,
                    "GRAPHICS",
                    &if h.adapters.is_empty() {
                        "Unavailable".into()
                    } else {
                        h.adapters
                            .iter()
                            .map(|a| {
                                format!(
                                    "{} · {}\nVRAM: {}",
                                    a.name,
                                    a.device_type,
                                    a.memory_bytes.map_or("Unavailable".into(), |v| format!(
                                        "{:.1} GiB",
                                        v as f64 / (1024. * 1024. * 1024.)
                                    ))
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    },
                );
                row(
                    ui,
                    "MEMORY",
                    &format!(
                        "{:.1} GiB installed · {:.1} GiB available",
                        h.memory_bytes as f64 / (1024. * 1024. * 1024.),
                        h.available_memory_bytes as f64 / (1024. * 1024. * 1024.)
                    ),
                );
                row(ui, "SYSTEM", h.os.as_deref().unwrap_or("Unavailable"));
                row(
                    ui,
                    "MOTHERBOARD",
                    h.motherboard.as_deref().unwrap_or("Unavailable"),
                );
                row(
                    ui,
                    "STORAGE",
                    &format!("{} accessible volumes", h.volumes.len()),
                );
            });
        ui.add_space(20.);
        let findings = diagnostics::health(h);
        ui.label(
            RichText::new(if findings.is_empty() {
                "No configuration warnings in available readings"
            } else {
                "Configuration observations available in Health"
            })
            .color(if findings.is_empty() { ACCENT } else { AMBER }),
        );
        if h.sensors.is_empty() {
            ui.label(RichText::new("Temperature sensors: unavailable").color(MUTED));
        } else {
            ui.horizontal_wrapped(|ui| {
                for s in &h.sensors {
                    ui.label(format!(
                        "{}: {}",
                        s.label,
                        s.celsius
                            .map_or("Unavailable".into(), |c| format!("{c:.0} °C"))
                    ));
                }
            });
        }
        ui.add_space(20.);
        self.profile(ui);
        let estimate = self
            .selected
            .iter()
            .map(|t| t.estimated_seconds(&self.prefs.config))
            .sum::<u64>();
        ui.label(format!(
            "Estimated measurement time: {} min {} sec + preparation · {} tests",
            estimate / 60,
            estimate % 60,
            self.selected.len()
        ));
        ui.label(RichText::new("Storage read tests prepare bounded temporary data and therefore also write to the target.").small().color(MUTED));
        if ui
            .add_enabled(
                !self.busy() && !self.discovering,
                egui::Button::new(RichText::new("Run All Benchmarks").strong())
                    .fill(Color32::from_rgb(30, 94, 88)),
            )
            .clicked()
        {
            self.combined = false;
            self.request_run(self.jobs(self.selected.clone()));
        }
    }
    fn config(&mut self, ui: &mut egui::Ui) {
        let before = self.prefs.config.clone();
        let c = &mut self.prefs.config;
        egui::Grid::new("config").num_columns(2).show(ui, |ui| {
            ui.label("Seconds per iteration");
            ui.add(egui::DragValue::new(&mut c.seconds).range(1..=3600));
            ui.end_row();
            ui.label("Iterations");
            ui.add(egui::DragValue::new(&mut c.iterations).range(1..=10));
            ui.end_row();
            ui.label("Threads");
            ui.add(egui::DragValue::new(&mut c.threads).range(1..=256));
            ui.end_row();
            ui.label("Working set (MiB)");
            ui.add(egui::DragValue::new(&mut c.memory_mib).range(1..=8192));
            ui.end_row();
            ui.label("Test file (MiB)");
            ui.add(egui::DragValue::new(&mut c.file_mib).range(1..=1048576));
            ui.end_row();
            ui.label("Small-file count");
            ui.add(egui::DragValue::new(&mut c.file_count).range(1..=65536));
            ui.end_row();
            ui.label("Hard host-write budget / test (MiB)");
            ui.add(egui::DragValue::new(&mut c.write_budget_mib).range(1..=4194304));
            ui.end_row();
            ui.label("Block size (KiB)");
            ui.add(
                egui::DragValue::new(&mut c.block_kib)
                    .range(4..=4096)
                    .speed(4),
            );
            ui.end_row();
            ui.label("Queue depth");
            egui::ComboBox::from_id_salt("qd")
                .selected_text(c.queue_depth.to_string())
                .show_ui(ui, |ui| {
                    for q in [1, 2, 4, 8, 16, 32, 64] {
                        ui.selectable_value(&mut c.queue_depth, q, q.to_string());
                    }
                });
            ui.end_row();
            ui.label("Mixed I/O read percentage");
            ui.add(egui::Slider::new(&mut c.read_percent, 0..=100));
            ui.end_row();
            ui.label("Cache recovery idle (seconds)");
            ui.add(egui::DragValue::new(&mut c.recovery_seconds).range(0..=3600));
            ui.end_row();
            ui.label("VRAM integrity allocation (MiB)");
            let mut vram = c.vram_mib.unwrap_or(256);
            if ui
                .add(egui::DragValue::new(&mut vram).range(1..=32768))
                .changed()
            {
                c.vram_mib = Some(vram);
            }
            ui.end_row();
            ui.label("Seed");
            ui.add(egui::DragValue::new(&mut c.seed));
            ui.end_row();
            ui.label("Thermal stop threshold (°C)");
            ui.add(egui::Slider::new(&mut c.thermal_limit_c, 40.0..=110.0));
            ui.end_row();
        });
        ui.checkbox(
            &mut c.direct,
            "Request direct I/O (fallback is explicitly labelled)",
        );
        ui.checkbox(&mut c.verify, "Verify storage data");
        if *c != before {
            self.prefs.profile = Profile::Custom;
        }
        ui.label(
            RichText::new(
                "Random presets use 4 KiB blocks. Scaling runs override this explicitly.",
            )
            .small()
            .color(MUTED),
        );
    }
    fn benchmarks(&mut self, ui: &mut egui::Ui) {
        Self::title(ui, "Benchmarks", "Choose the question. Measure the answer.");
        ui.horizontal_wrapped(|ui| {
            for c in Category::ALL {
                ui.selectable_value(&mut self.category, c, format!("{c:?}"));
            }
        });
        ui.add_space(8.);
        self.profile(ui);
        egui::CollapsingHeader::new("Target hardware & advanced configuration").show(ui, |ui| {
            if matches!(self.category, Category::Storage | Category::Workloads) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Target: {}", self.directory.display()));
                    if ui.button("Choose directory").clicked() {
                        self.pick_directory(ui.ctx());
                    }
                });
                egui::ComboBox::from_id_salt("volume")
                    .selected_text("Select accessible volume")
                    .show_ui(ui, |ui| {
                        for v in &self.hardware.volumes {
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "{} · {:.1} GiB free · {}",
                                        v.mount,
                                        v.available as f64 / (1024. * 1024. * 1024.),
                                        v.kind
                                    ),
                                )
                                .clicked()
                            {
                                self.directory = PathBuf::from(&v.mount);
                            }
                        }
                    });
            }
            if self.category == Category::Gpu {
                egui::ComboBox::from_id_salt("adapter")
                    .selected_text(
                        self.hardware
                            .adapters
                            .get(self.prefs.config.adapter)
                            .map_or("Unavailable", |a| a.name.as_str()),
                    )
                    .show_ui(ui, |ui| {
                        for (i, a) in self.hardware.adapters.iter().enumerate() {
                            ui.selectable_value(&mut self.prefs.config.adapter, i, &a.name);
                        }
                    });
                egui::ComboBox::from_id_salt("resolution")
                    .selected_text(format!(
                        "{} × {}",
                        self.prefs.config.resolution[0], self.prefs.config.resolution[1]
                    ))
                    .show_ui(ui, |ui| {
                        for r in [[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160]] {
                            ui.selectable_value(
                                &mut self.prefs.config.resolution,
                                r,
                                format!("{} × {}", r[0], r[1]),
                            );
                        }
                    });
            }
            self.config(ui);
        });
        let tests: Vec<_> = Test::ALL
            .into_iter()
            .filter(|t| t.category() == self.category)
            .collect();
        ui.label("Select tests below; details explain each workload and its measurement units.");
        let chosen: Vec<_> = tests.iter().filter(|t| self.selected.contains(t)).collect();
        ui.label(format!("Selected: {} s measurement estimate + setup; peak sequential allocation estimate {:.0} MiB",chosen.iter().map(|t|t.estimated_seconds(&self.prefs.config)).sum::<u64>(),chosen.iter().map(|t|t.resource_bytes(&self.prefs.config)).max().unwrap_or(0) as f64/MIB as f64));
        for test in tests {
            egui::CollapsingHeader::new(format!("About {}", test.name()))
                .id_salt(format!("description_{test:?}"))
                .show(ui, |ui| {
                    ui.label(test.description());
                });
            ui.horizontal(|ui| {
                let mut on = self.selected.contains(&test);
                if ui
                    .checkbox(&mut on, test.name())
                    .on_hover_text(test.description())
                    .changed()
                {
                    if on {
                        self.selected.push(test)
                    } else {
                        self.selected.retain(|t| *t != test)
                    }
                    self.prefs.profile = Profile::Custom;
                }
                if test.intensive() {
                    ui.label(
                        RichText::new(if test == Test::VramIntegrity {
                            "INTENSIVE · explicit selection only"
                        } else {
                            "WRITE-INTENSIVE · explicit selection only"
                        })
                        .small()
                        .color(AMBER),
                    );
                }
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Run"))
                    .clicked()
                {
                    self.combined = false;
                    self.request_run(self.jobs(vec![test]));
                }
            });
        }
        ui.add_space(8.);
        if ui
            .add_enabled(
                !self.busy(),
                egui::Button::new("Run selected in category").fill(Color32::from_rgb(30, 94, 88)),
            )
            .clicked()
        {
            self.combined = false;
            self.request_run(
                self.jobs(
                    self.selected
                        .iter()
                        .copied()
                        .filter(|t| t.category() == self.category)
                        .collect(),
                ),
            );
        }
        egui::CollapsingHeader::new("Scaling experiments").show(ui, |ui| {
            ui.label("Each point is a separate sequential run with an explicit configuration.");
            let choices = match self.category {
                Category::Storage => vec![
                    "Queue-depth scaling",
                    "Block-size scaling",
                    "Buffered / direct comparison",
                ],
                Category::Cpu => vec!["Thread scaling"],
                Category::Memory => vec!["Working-set scaling"],
                _ => vec![],
            };
            for label in choices {
                if ui
                    .add_enabled(!self.busy(), egui::Button::new(label))
                    .clicked()
                {
                    let mut jobs = vec![];
                    let test = match self.category {
                        Category::Storage => Test::RandomRead,
                        Category::Cpu => Test::IntegerMulti,
                        _ => Test::PointerChase,
                    };
                    let values: Vec<u64> = match label {
                        "Queue-depth scaling" => vec![1, 2, 4, 8, 16, 32, 64],
                        "Block-size scaling" => vec![4, 8, 16, 64, 1024],
                        "Buffered / direct comparison" => vec![0, 1],
                        "Thread scaling" => vec![1, 2, 4, 8, self.prefs.config.threads as u64],
                        _ => vec![
                            4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768,
                            65536, 131072, 262144,
                        ],
                    };
                    for v in values {
                        let mut j = self.jobs(vec![test]).remove(0);
                        match label {
                            "Queue-depth scaling" => j.config.queue_depth = v as usize,
                            "Block-size scaling" => j.config.block_kib = v as usize,
                            "Buffered / direct comparison" => j.config.direct = v != 0,
                            "Thread scaling" => j.config.threads = v as usize,
                            _ => j.config.working_set_kib = Some(v),
                        }
                        jobs.push(j);
                    }
                    self.combined = false;
                    self.request_run(jobs);
                }
            }
        });
    }
    fn stress(&mut self, ui: &mut egui::Ui) {
        Self::title(
            ui,
            "Stress tests",
            "Explicit, bounded load. A completed run is evidence for its tested duration only.",
        );
        ui.colored_label(
            AMBER,
            "Stress testing generates heat and consumes power. Save your work first.",
        );
        ui.label("Unavailable or incomplete sensor coverage means the application cannot guarantee thermal protection.");
        for (test, label) in [
            (Test::IntegerMulti, "CPU"),
            (Test::GpuCompute, "GPU compute"),
            (Test::MemoryIntegrity, "RAM verification"),
            (Test::VramIntegrity, "VRAM integrity"),
            (Test::SustainedWrite, "Storage writes"),
        ] {
            let mut selected = self.stress_tests.contains(&test);
            if ui.checkbox(&mut selected, label).changed() {
                if selected {
                    self.stress_tests.push(test)
                } else {
                    self.stress_tests.retain(|&t| t != test)
                }
            }
        }
        ui.checkbox(&mut self.combined,"Combined load (all selected workers concurrently; compare only with the same combined selection)");
        ui.horizontal_wrapped(|ui| {
            for seconds in [60, 300, 600, 1800, 3600] {
                ui.selectable_value(
                    &mut self.stress_seconds,
                    seconds,
                    format!("{} min", seconds / 60),
                );
            }
            ui.add(
                egui::DragValue::new(&mut self.stress_seconds)
                    .range(1..=3600)
                    .suffix(" seconds"),
            );
        });
        ui.add(
            egui::Slider::new(&mut self.prefs.config.intensity, 1..=100)
                .text("Duty-control setting"),
        );
        ui.label("Duty control inserts idle time proportional to measured busy time. This targets a workload duty ratio, not an exact hardware utilization percentage. Storage retains its separate write budget.");
        egui::CollapsingHeader::new("Resource limits & safeguards").show(ui, |ui| self.config(ui));
        ui.horizontal(|ui| {
            ui.label("Separate storage stress write budget (MiB)");
            ui.add(egui::DragValue::new(&mut self.stress_write_budget_mib).range(1..=4194304));
        });
        ui.checkbox(
            &mut self.stress_ack,
            "I understand the load, sensor limitations and configured write budget.",
        );
        if ui
            .add_enabled(
                !self.busy() && self.stress_ack,
                egui::Button::new("Start selected stress tests"),
            )
            .clicked()
        {
            let mut jobs = self.jobs(self.stress_tests.clone());
            for j in &mut jobs {
                j.config.seconds = self.stress_seconds;
                j.config.stress = true;
                if j.test.uses_files() {
                    j.config.write_budget_mib = self.stress_write_budget_mib;
                }
                j.config.combined = self.combined;
                j.config.combined_tests = if self.combined {
                    self.stress_tests.clone()
                } else {
                    vec![]
                };
                j.config.iterations = 1;
            }
            self.stress_ack = false;
            self.request_run(jobs);
        }
    }
    fn health(&mut self, ui: &mut egui::Ui) {
        Self::title(
            ui,
            "Health & observations",
            "Read-only inspection. No firmware, power, voltage or fan settings are changed.",
        );
        if ui
            .add_enabled(
                !self.discovering && !self.busy(),
                egui::Button::new("Refresh hardware readings"),
            )
            .clicked()
        {
            self.discovering = true;
            discover(self.tx.clone(), ui.ctx().clone());
        }
        let h = &self.hardware;
        egui::Grid::new("health").striped(true).show(ui, |ui| {
            row(
                ui,
                "Power profile",
                h.power_profile.as_deref().unwrap_or("Unavailable"),
            );
            row(
                ui,
                "BIOS / UEFI",
                h.bios.as_deref().unwrap_or("Unavailable"),
            );
            row(ui, "Instruction sets", &h.instruction_sets.join(", "));
            row(ui, "CPU caches", &h.caches.join(" · "));
            row(
                ui,
                "Reported populated memory channels",
                &h.memory_channels
                    .map_or("Unavailable".into(), |v| v.to_string()),
            );
            for m in &h.memory_modules {
                row(
                    ui,
                    m.locator.as_deref().unwrap_or("Memory module"),
                    &format!(
                        "{} · {} · {}",
                        m.memory_type.as_deref().unwrap_or("Unavailable type"),
                        m.capacity_bytes
                            .map_or("Unavailable size".into(), |v| format!("{} MiB", v / MIB)),
                        m.configured_mt_s
                            .map_or("Unavailable speed".into(), |v| format!("{v} MT/s"))
                    ),
                );
            }
            for p in &h.pcie_links {
                row(
                    ui,
                    &p.device,
                    &format!(
                        "Current {} GT/s ×{} · capable {} GT/s ×{}",
                        p.current_gt_s.map_or("?".into(), |v| v.to_string()),
                        p.current_lanes.map_or("?".into(), |v| v.to_string()),
                        p.maximum_gt_s.map_or("?".into(), |v| v.to_string()),
                        p.maximum_lanes.map_or("?".into(), |v| v.to_string())
                    ),
                );
            }
            for m in &h.gpu_memory {
                row(
                    ui,
                    m.name.as_deref().unwrap_or("GPU memory"),
                    &format!(
                        "Dedicated {} · shared {} · available local budget {}",
                        m.dedicated_bytes
                            .map_or("Unavailable".into(), |v| format!("{} MiB", v / MIB)),
                        m.shared_bytes
                            .map_or("Unavailable".into(), |v| format!("{} MiB", v / MIB)),
                        m.available_local_bytes
                            .map_or("Unavailable".into(), |v| format!("{} MiB", v / MIB))
                    ),
                );
            }
            for s in &h.sensors {
                row(
                    ui,
                    &s.label,
                    &s.celsius
                        .map_or("Unavailable".into(), |v| format!("{v:.1} °C")),
                );
            }
            for (k, v) in &h.health {
                row(ui, k, v);
            }
            for v in &h.volumes {
                row(
                    ui,
                    &v.mount,
                    &format!(
                        "{} · {} · {:.1} / {:.1} GiB free",
                        v.kind,
                        v.filesystem,
                        v.available as f64 / (1024. * 1024. * 1024.),
                        v.total as f64 / (1024. * 1024. * 1024.)
                    ),
                );
            }
        });
        ui.add_space(16.);
        ui.label("NVMe standardized health and ATA SMART are queried read-only when the controller and OS permit access. ATA raw counters remain vendor-specific. Missing readings do not establish good health.");
        ui.label("RAM module speed, channel configuration, GPU VRAM capacity, PCIe link limits and throttling flags: unavailable unless reported above. No values are inferred.");
        for f in diagnostics::health(h) {
            finding(ui, &f);
        }
        for r in &self.report.results {
            for f in &r.findings {
                finding(ui, f);
            }
        }
    }
    fn results(&mut self, ui: &mut egui::Ui) {
        Self::title(
            ui,
            "Session results",
            "Native units, raw measurements and documented limitations. No overall score.",
        );
        ui.label(format!(
            "{} · {}",
            if self.viewing_imported {
                "Imported report"
            } else {
                "Current session"
            },
            self.report.hardware.cpu
        ));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.io_busy && !self.busy(),
                    egui::Button::new("Open JSON report"),
                )
                .clicked()
            {
                self.open(false, ui.ctx());
            }
            if ui
                .add_enabled(!self.io_busy, egui::Button::new("Compare JSON report"))
                .clicked()
            {
                self.open(true, ui.ctx());
            }
            for ext in ["json", "csv", "html", "png"] {
                if ui
                    .add_enabled(
                        !self.io_busy
                            && (!self.report.results.is_empty()
                                || (!self.report.outcomes.is_empty()
                                    && matches!(ext, "json" | "html"))),
                        egui::Button::new(if ext == "png" {
                            "Export selected PNG".into()
                        } else {
                            format!("Export {}", ext.to_uppercase())
                        }),
                    )
                    .clicked()
                {
                    self.export(ext, ui.ctx());
                }
            }
        });
        egui::CollapsingHeader::new("Recorded hardware").show(ui, |ui| {
            let h = &self.report.hardware;
            ui.label(format!(
                "{} · {} · {} logical threads · {:.1} GiB RAM",
                h.os.as_deref().unwrap_or("OS unavailable"),
                h.cpu,
                h.logical_threads,
                h.memory_bytes as f64 / (1024. * MIB as f64)
            ));
            for a in &h.adapters {
                ui.label(format!("{} · {} · {}", a.name, a.backend, a.driver));
            }
            for v in &h.volumes {
                ui.label(format!(
                    "{} · {} · {:.1} GiB",
                    v.kind,
                    v.filesystem,
                    v.total as f64 / (1024. * MIB as f64)
                ));
            }
            for f in diagnostics::health(h) {
                finding(ui, &f);
            }
        });
        for outcome in &self.report.outcomes {
            if let Some(f) = diagnostics::outcome(outcome) {
                finding(ui, &f);
            }
            ui.colored_label(
                AMBER,
                format!(
                    "{} / {} · {:.1}s · {} reported error events: {}",
                    outcome.test.name(),
                    outcome.status,
                    outcome.wall_seconds,
                    outcome.error_count,
                    outcome.message
                ),
            );
        }
        if self.report.results.is_empty() {
            ui.add_space(40.);
            ui.label("No measurements yet. Run a benchmark or open a saved JSON report.");
            return;
        }
        egui::ComboBox::from_id_salt("result")
            .selected_text(
                self.report
                    .results
                    .get(self.result_index)
                    .map_or("Select result", |r| r.test.name()),
            )
            .show_ui(ui, |ui| {
                for (i, r) in self.report.results.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.result_index,
                        i,
                        format!(
                            "{} · {} · {:.2} {}",
                            i + 1,
                            r.test.name(),
                            r.summary.mean,
                            r.unit
                        ),
                    );
                }
            });
        let r = &self.report.results[self.result_index.min(self.report.results.len() - 1)];
        ui.label(
            RichText::new(format!("{:.2}  {}", r.summary.mean, r.unit))
                .size(34.)
                .monospace()
                .color(ACCENT),
        );
        ui.label(&r.implementation);
        if let Some([lo, hi]) = r.analysis.mean_ci95 {
            ui.label(format!("Mean 95% moving-block bootstrap interval: {lo:.3}–{hi:.3} {} (descriptive uncertainty)",r.unit));
        }
        if let Some([lo, hi]) = r.analysis.repeat_ci95 {
            ui.label(format!(
                "Repeat-mean 95% interval: {lo:.3}–{hi:.3} {}",
                r.unit
            ));
        }
        ui.label(format!(
            "Temperature correlation: {} · clock correlation: {} · background CPU: {}",
            r.analysis
                .temperature_correlation
                .map_or("Unavailable".into(), |v| format!("r={v:.3}")),
            r.analysis
                .clock_correlation
                .map_or("Unavailable".into(), |v| format!("r={v:.3}")),
            r.analysis
                .background_cpu_mean
                .map_or("Unavailable".into(), |v| format!("{v:.1}%"))
        ));
        egui::CollapsingHeader::new("Measured phases & workload details").show(ui, |ui| {
            for p in &r.phases {
                ui.label(format!(
                    "{:.2}s wall · sample {} · {}",
                    p.wall_s, p.sample_start, p.label
                ));
            }
            for (k, v) in &r.metadata {
                ui.label(format!("{k}: {v}"));
            }
        });
        let s = &r.summary;
        egui::Grid::new("summary").num_columns(4).show(ui, |ui| {
            for (k, v) in [
                ("Initial", format!("{:.3}", s.initial)),
                ("Sustained", format!("{:.3}", s.sustained)),
                (
                    "Retention",
                    s.retention_percent
                        .map_or("Unavailable".into(), |v| format!("{v:.1}%")),
                ),
                ("Median", format!("{:.3}", s.median)),
                ("Minimum", format!("{:.3}", s.min)),
                ("Maximum", format!("{:.3}", s.max)),
                ("Std deviation", format!("{:.3}", s.stddev)),
                ("Duration", format!("{:.2} s", r.duration_s)),
            ] {
                ui.label(k);
                ui.monospace(v);
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            metric_controls(ui, &r.samples, r.test, &mut self.graph_mode);
            ui.checkbox(&mut self.show_temperature, "Temperature");
            axis_controls(ui, &r.samples, &mut self.bytes_axis, &mut self.written_axis);
        });
        curve(
            ui,
            &r.samples,
            &r.unit,
            self.graph_mode,
            s.drop_index,
            self.show_temperature,
            "result_curve",
            &r.phases,
            self.bytes_axis,
            self.written_axis,
        );
        egui::CollapsingHeader::new("Overlay compatible session measurements").show(ui, |ui| {
            Plot::new("session_overlay")
                .height(220.)
                .x_axis_label("Elapsed seconds")
                .y_axis_label(&r.unit)
                .legend(Legend::default())
                .show(ui, |plot| {
                    for (i, other) in self
                        .report
                        .results
                        .iter()
                        .enumerate()
                        .filter(|(_, other)| reports::compatible(r, other))
                    {
                        plot.line(Line::new(
                            format!("Session run {}", i + 1),
                            other
                                .samples
                                .iter()
                                .map(|s| [s.elapsed_s, s.value])
                                .collect::<Vec<_>>(),
                        ));
                    }
                    if let Some(report) = &self.comparison {
                        for (i, other) in report
                            .results
                            .iter()
                            .enumerate()
                            .filter(|(_, other)| reports::compatible(r, other))
                        {
                            plot.line(Line::new(
                                format!("Imported run {}", i + 1),
                                other
                                    .samples
                                    .iter()
                                    .map(|s| [s.elapsed_s, s.value])
                                    .collect::<Vec<_>>(),
                            ));
                        }
                    }
                });
        });
        if let Some(l) = &r.latency {
            egui::CollapsingHeader::new("Completion / frame-time distribution").show(ui, |ui| {
                Plot::new("latency_histogram")
                    .height(180.)
                    .x_axis_label("Latency (microseconds)")
                    .y_axis_label("Observed completions per recorded bin")
                    .show(ui, |plot| {
                        plot.line(Line::new(
                            "Histogram",
                            l.histogram
                                .iter()
                                .map(|(us, n)| [*us, *n as f64])
                                .collect::<Vec<_>>(),
                        ));
                    });
            });
            ui.label(format!("Completion latency (µs): min {:.2} · mean {:.2} · P50 {:.2} · P95 {:.2} · P99 {:.2} · P99.9 {:.2} · max {:.2}",l.min_us,l.mean_us,l.p50_us,l.p95_us,l.p99_us,l.p999_us,l.max_us));
            if r.test == Test::GpuGraphics {
                ui.label(format!(
                    "Frame time · P95 {:.3} ms · P99 {:.3} ms",
                    l.p95_us / 1000.,
                    l.p99_us / 1000.
                ));
                ui.label(format!(
                    "Percentile-derived lows: 1% {:.2} FPS · 0.1% {:.2} FPS",
                    1e6 / l.p99_us,
                    1e6 / l.p999_us
                ));
            }
        }
        ui.label(format!(
            "Transferred {} bytes · reserved host writes {} bytes · achieved queue depth {}",
            r.bytes,
            r.host_write_bytes,
            r.achieved_queue_depth
                .map_or("N/A".into(), |v| format!("{v:.2}"))
        ));
        for f in &r.findings {
            finding(ui, f);
        }
        egui::CollapsingHeader::new("Configuration & measurement limitations").default_open(true).show(ui,|ui|{ui.monospace(format!("{} s × {} · {} threads · {} KiB working set · QD{} · {} KiB blocks · seed {}",r.config.seconds,r.config.iterations,r.config.threads,r.config.working_set_bytes()/1024,r.config.queue_depth,r.config.block_kib,r.config.seed));for l in &r.limitations{ui.label(l);}ui.label(format!("File {} MiB · {} small files · budget {} MiB · read {}% · direct requested {} · verification {} · duty {}% · thermal ceiling {} °C · {}×{}",r.config.file_mib,r.config.file_count,r.config.write_budget_mib,r.config.read_percent,r.config.direct,r.config.verify,r.config.intensity,r.config.thermal_limit_c,r.config.resolution[0],r.config.resolution[1]));ui.label("Initial and sustained windows: first and last 20% of samples. Outliers are retained. For short runs these windows have limited statistical confidence.");});
        egui::CollapsingHeader::new("Scaling experiment view").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, label) in ["Working set", "Threads", "Queue depth", "Block size"]
                    .iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut self.scaling_dimension, i, *label);
                }
            });
            let dim = self.scaling_dimension;
            let dimension = [
                "Working set (log2 KiB)",
                "Threads",
                "Queue depth",
                "Block size (KiB)",
            ][dim];
            let normalize = |c: &Config| {
                let mut c = c.clone();
                match dim {
                    0 => {
                        c.memory_mib = 1;
                        c.working_set_kib = None;
                    }
                    1 => c.threads = 1,
                    2 => c.queue_depth = 1,
                    _ => c.block_kib = 4,
                }
                c
            };
            let mut points: Vec<_> = self
                .report
                .results
                .iter()
                .filter(|other| {
                    other.test == r.test
                        && other.version == r.version
                        && normalize(&other.config) == normalize(&r.config)
                })
                .map(|other| {
                    let x = match dim {
                        0 => (other.config.working_set_bytes() as f64 / 1024.).log2(),
                        1 => other.config.threads as f64,
                        2 => other.config.queue_depth as f64,
                        _ => other.config.block_kib as f64,
                    };
                    [x, other.summary.mean]
                })
                .collect();
            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
            if points.len() < 2 {
                ui.label("Run a scaling experiment in Benchmarks to collect multiple settings.");
                return;
            }
            Plot::new("scaling")
                .height(220.)
                .x_axis_label(dimension)
                .y_axis_label(&r.unit)
                .show(ui, |plot| {
                    plot.line(Line::new("Measured mean", points.clone()).color(ACCENT));
                });
            if dim == 1 {
                let base = points[0];
                if base[1] > 0. {
                    for p in &points {
                        ui.label(format!(
                            "{:.0} threads: relative efficiency {:.1}% (baseline {:.0} threads)",
                            p[0],
                            p[1] / base[1] * base[0] / p[0] * 100.,
                            base[0]
                        ));
                    }
                }
            }
            if r.test == Test::PointerChase && dim == 0 {
                let caches: Vec<_> = self
                    .report
                    .hardware
                    .caches
                    .iter()
                    .filter_map(|s| {
                        let (name, size) = s.split_once(": ")?;
                        let scale = if size.ends_with('K') {
                            1024
                        } else if size.ends_with('M') {
                            1024 * 1024
                        } else {
                            1
                        };
                        Some((
                            name.to_owned(),
                            size.trim_end_matches(['K', 'M']).parse::<u64>().ok()? * scale,
                        ))
                    })
                    .collect();
                let sizes: Vec<_> = points
                    .iter()
                    .map(|p| ((2_f64.powf(p[0]) * 1024.) as u64, p[1]))
                    .collect();
                for transition in analysis::cache_transitions(&sizes, &caches) {
                    ui.label(format!(
                        "Latency transition at {} KiB · {} · {}",
                        transition.working_set_bytes / 1024,
                        transition
                            .likely_level
                            .as_deref()
                            .unwrap_or("Cache/TLB/main-memory boundary candidate"),
                        transition.confidence
                    ));
                }
            }
        });
        if let Some(other) = &self.comparison {
            ui.separator();
            ui.heading("Comparison · imported minus current");
            for c in reports::compare(&self.report, other) {
                ui.label(format!(
                    "{}: {:+.3} ({}) · {}",
                    c.test.name(),
                    c.absolute,
                    c.percent
                        .map_or("undefined baseline".into(), |p| format!("{p:+.1}%")),
                    if c.compatible {
                        "compatible configuration"
                    } else {
                        "INCOMPATIBLE settings, version or implementation"
                    }
                ));
            }
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        Self::title(
            ui,
            "Settings",
            "Only preferences are saved. Benchmark history stays in memory.",
        );
        if ui
            .add(egui::Slider::new(&mut self.prefs.scale, 0.75..=2.).text("Interface scale"))
            .changed()
        {
            ui.ctx().set_zoom_factor(self.prefs.scale);
        }
        self.config(ui);
        if ui.button("Save preferences").clicked() {
            let result = toml::to_string_pretty(&self.prefs);
            let tx = self.tx.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let saved = (|| -> std::result::Result<(), String> {
                    let p = prefs_path().ok_or("configuration directory unavailable")?;
                    let parent = p.parent().ok_or("configuration directory unavailable")?;
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    std::fs::write(p, result.map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                    Ok(())
                })();
                let _ = tx.send(Message::Status(
                    saved.map_or_else(|e| e, |_| "Preferences saved.".into()),
                ));
                ctx.request_repaint();
            });
        }
        if ui
            .add_enabled(
                !self.busy() && !self.io_busy,
                egui::Button::new("Recover abandoned test directories"),
            )
            .clicked()
        {
            self.io_busy = true;
            let tx = self.tx.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result = crate::worker::journal_path()
                    .and_then(|p| recovery::OwnedDirectory::recover(&p));
                let message = match result {
                    Ok(r) => format!(
                        "Recovered {} abandoned directories; {} active leases; {} unverifiable entries left untouched",
                        r.removed, r.active, r.rejected
                    ),
                    Err(e) => e.to_string(),
                };
                let _ = tx.send(Message::Status(message));
                ctx.request_repaint();
            });
        }
        ui.add_space(20.);
        ui.label("Keyboard: Ctrl+1–6 selects a page; Escape cancels queued and active tests; Tab/Shift+Tab navigates controls. Interface scaling supports high-DPI displays.");
        ui.label("No telemetry. No account. No network requests. No persistent results database.");
        ui.label("FlashTruth 0.3.1 · MIT license");
    }
    fn pick_directory(&mut self, ctx: &egui::Context) {
        self.io_busy = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let msg = if let Some(p) = rfd::FileDialog::new().pick_folder() {
                Message::Directory(p)
            } else {
                Message::Status("Directory selection cancelled.".into())
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }
    fn open(&mut self, compare: bool, ctx: &egui::Context) {
        self.io_busy = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let msg = if let Some(p) = rfd::FileDialog::new()
                .add_filter("FlashTruth JSON", &["json"])
                .pick_file()
            {
                match Report::read(&p) {
                    Ok(r) => Message::Opened(Box::new(r), compare),
                    Err(e) => Message::Status(e.to_string()),
                }
            } else {
                Message::Status("Open cancelled.".into())
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }
    fn export(&mut self, ext: &str, ctx: &egui::Context) {
        self.io_busy = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let ext = ext.to_owned();
        let mut report = self.report.clone();
        if ext == "png" {
            report.results = report
                .results
                .get(self.result_index)
                .cloned()
                .into_iter()
                .collect();
        }
        std::thread::spawn(move || {
            let message = if let Some(p) = rfd::FileDialog::new()
                .set_file_name(format!("flashtruth.{}", ext))
                .add_filter("Report", &[&ext])
                .save_file()
            {
                let p = p.with_extension(&ext);
                match reports::export(&report, &p) {
                    Ok(()) => format!("Exported {}", p.display()),
                    Err(e) => e.to_string(),
                }
            } else {
                "Export cancelled.".into()
            };
            let _ = tx.send(Message::Status(message));
            ctx.request_repaint();
        });
    }
}
impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
            self.confirm = None;
        }
        for (key, page) in [
            (egui::Key::Num1, Page::Overview),
            (egui::Key::Num2, Page::Benchmarks),
            (egui::Key::Num3, Page::Stress),
            (egui::Key::Num4, Page::Health),
            (egui::Key::Num5, Page::Results),
            (egui::Key::Num6, Page::Settings),
        ] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, key)) {
                self.page = page;
            }
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::Panel::left("navigation")
            .exact_size(190.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(12, 18, 23))
                    .inner_margin(18),
            )
            .show(ui, |ui| {
                ui.add_space(10.);
                logo(ui);
                ui.label(RichText::new("FLASHTRUTH").strong().size(19.));
                ui.label(RichText::new("HARDWARE / MEASURED").size(9.).color(MUTED));
                ui.add_space(30.);
                for (p, label) in [
                    (Page::Overview, "01   Overview"),
                    (Page::Benchmarks, "02   Benchmarks"),
                    (Page::Stress, "03   Stress Tests"),
                    (Page::Health, "04   Health"),
                    (Page::Results, "05   Results"),
                ] {
                    ui.selectable_value(&mut self.page, p, RichText::new(label).size(15.));
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(RichText::new("v0.3.1  ·  OFFLINE").small().color(MUTED));
                    ui.selectable_value(&mut self.page, Page::Settings, "Settings");
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(17, 23, 29))
                    .inner_margin(26),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if !self.status.is_empty() {
                        ui.label(RichText::new(&self.status).color(AMBER));
                        ui.separator();
                    }
                    if self.busy() {
                        ui.horizontal_wrapped(|ui| {
                            ui.spinner();
                            ui.label(&self.phase);
                            if ui.button("Stop").clicked() {
                                self.cancel();
                            }
                        });
                        for w in &self.active {
                            ui.monospace(format!(
                                "{}: {:.1}s elapsed · {:.1}s estimated remaining · duty {}%",
                                w.test.name(),
                                w.started.elapsed().as_secs_f64(),
                                (w.test.estimated_seconds(&w.config) as f64
                                    - w.started.elapsed().as_secs_f64())
                                .max(0.),
                                w.config.intensity
                            ));
                        }
                        if let Some(t) = &self.telemetry {
                            ui.label(format!(
                                "CPU {} · other-process CPU {} · available RAM {:.0} MiB",
                                t.cpu_percent
                                    .map_or("Unavailable".into(), |v| format!("{v:.1}%")),
                                t.background_cpu_percent
                                    .map_or("Unavailable".into(), |v| format!("{v:.1}%")),
                                t.available_memory_bytes as f64 / MIB as f64
                            ));
                            for s in &t.temperatures {
                                if let Some(c) = s.celsius {
                                    ui.label(format!("{}: {c:.1} °C", s.label));
                                }
                            }
                        }
                        ui.label(format!(
                            "Reported error events this session: {}",
                            self.report
                                .outcomes
                                .iter()
                                .map(|o| o.error_count)
                                .sum::<u64>()
                        ));
                        let progress = (self.queue_finished as f32
                            + self.active.first().map_or(0., |w| {
                                (w.started.elapsed().as_secs_f32()
                                    / w.test.estimated_seconds(&w.config) as f32)
                                    .min(0.99)
                            }))
                            / self.queue_total.max(1) as f32;
                        ui.add(egui::ProgressBar::new(progress).show_percentage());
                        egui::ComboBox::from_id_salt("live_test")
                            .selected_text(self.live_test.map_or("Live curve", Test::name))
                            .show_ui(ui, |ui| {
                                for (test, _) in &self.live_curves {
                                    ui.selectable_value(
                                        &mut self.live_test,
                                        Some(*test),
                                        test.name(),
                                    );
                                }
                            });
                        let live = self
                            .live_curves
                            .iter()
                            .find(|(test, _)| Some(*test) == self.live_test)
                            .map_or(&[][..], |(_, samples)| samples.as_slice());
                        let unit = self.live_test.map_or("", Test::unit);
                        if let Some(s) = live.last() {
                            ui.monospace(format!(
                                "Current {:.3} {unit} · {:.1} s · CPU clock {}",
                                s.value,
                                s.elapsed_s,
                                s.clock_mhz
                                    .map_or("Unavailable".into(), |v| format!("{v} MHz"))
                            ));
                            ui.horizontal_wrapped(|ui| {
                                if let Some(test) = self.live_test {
                                    metric_controls(ui, live, test, &mut self.live_mode);
                                }
                                axis_controls(
                                    ui,
                                    live,
                                    &mut self.bytes_axis,
                                    &mut self.written_axis,
                                );
                                ui.checkbox(&mut self.show_temperature, "Temperature");
                            });
                        }
                        let phases: Vec<_> = self
                            .live_phases
                            .iter()
                            .filter(|(t, _)| Some(*t) == self.live_test)
                            .map(|(_, p)| p.clone())
                            .collect();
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
                        ui.separator();
                    }
                    match self.page {
                        Page::Overview => self.overview(ui),
                        Page::Benchmarks => self.benchmarks(ui),
                        Page::Stress => self.stress(ui),
                        Page::Health => self.health(ui),
                        Page::Results => self.results(ui),
                        Page::Settings => self.settings(ui),
                    }
                });
            });
        if let Some(jobs) = &self.confirm {
            let count = jobs.iter().filter(|j| j.test.uses_files()).count();
            let writes: u64 = jobs
                .iter()
                .filter(|j| j.test.uses_files())
                .map(|j| j.config.write_budget_mib)
                .sum();
            let large = writes > 1024 || jobs.iter().any(|j| j.test.intensive());
            let mut accepted = false;
            let mut declined = false;
            egui::Modal::new(egui::Id::unique("storage_confirmation")).show(ui.ctx(), |ui| {
                ui.heading("Confirm storage workload");
                ui.label(format!("{count} file-based tests · maximum total host writes {writes} MiB"));
                if let Some(job)=jobs.iter().find(|job|job.test.uses_files()) {
                    ui.label(format!("Target · {}",job.directory.display()));
                }
                ui.label("The limit includes preparation. Each test checks for 1 GiB of free space beyond its planned files. Only new files inside application-owned directories are used.");
                if large {ui.colored_label(AMBER,"Write-intensive workloads consume SSD endurance and may expose thermal or device faults.");}
                ui.horizontal(|ui| {
                    accepted=ui.button("Confirm and run").clicked();
                    declined=ui.button("Cancel").clicked();
                });
            });
            if accepted {
                if let Some(jobs) = self.confirm.take() {
                    self.enqueue(jobs)
                }
            } else if declined {
                self.confirm = None;
            }
        }
    }
}
fn row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.label(RichText::new(key).color(MUTED));
    ui.label(value);
    ui.end_row();
}
fn finding(ui: &mut egui::Ui, f: &diagnostics::Finding) {
    egui::Frame::new()
        .fill(Color32::from_rgb(36, 36, 29))
        .inner_margin(12)
        .corner_radius(5)
        .show(ui, |ui| {
            ui.label(RichText::new(&f.title).strong().color(AMBER));
            ui.label(format!(
                "{} · confidence {} · {}",
                f.severity, f.confidence, f.evidence
            ));
            ui.label(&f.explanation);
            ui.label(format!("Recommended action: {}", f.action));
        });
}
fn metric_controls(ui: &mut egui::Ui, samples: &[Sample], test: Test, mode: &mut usize) {
    let choices = [
        ("Performance", true),
        ("Cumulative GB", samples.iter().any(|s| s.bytes > 0)),
        ("IOPS", test.category() == Category::Storage),
        ("Latency", samples.iter().any(|s| s.latency_us.is_some())),
        ("CPU clock", samples.iter().any(|s| s.clock_mhz.is_some())),
    ];
    if !choices.get(*mode).is_some_and(|(_, enabled)| *enabled) {
        *mode = 0;
    }
    for (i, (name, enabled)) in choices.into_iter().enumerate() {
        if enabled {
            ui.selectable_value(mode, i, name);
        }
    }
}
fn axis_controls(ui: &mut egui::Ui, samples: &[Sample], bytes: &mut bool, writes: &mut bool) {
    if !samples.iter().any(|s| s.bytes > 0) {
        *bytes = false;
    }
    if !samples
        .iter()
        .any(|s| s.write_bytes.unwrap_or_default() > 0)
    {
        *writes = false;
    }
    ui.label("Horizontal axis");
    if ui.selectable_label(!*bytes && !*writes, "Time").clicked() {
        *bytes = false;
        *writes = false;
    }
    if samples.iter().any(|s| s.bytes > 0)
        && ui.selectable_label(*bytes, "GB transferred").clicked()
    {
        *bytes = true;
        *writes = false;
    }
    if samples
        .iter()
        .any(|s| s.write_bytes.unwrap_or_default() > 0)
        && ui.selectable_label(*writes, "GB written").clicked()
    {
        *writes = true;
        *bytes = false;
    }
}
#[allow(clippy::too_many_arguments)]
fn curve(
    ui: &mut egui::Ui,
    samples: &[Sample],
    unit: &str,
    mode: usize,
    drop: Option<usize>,
    temperature: bool,
    id: &str,
    phases: &[PhaseAnnotation],
    bytes_axis: bool,
    written_axis: bool,
) {
    if samples.is_empty() {
        return;
    }
    let written_axis = written_axis
        && samples.iter().all(|s| s.write_bytes.is_some())
        && samples
            .iter()
            .any(|s| s.write_bytes.unwrap_or_default() > 0);
    let bytes_axis = bytes_axis && samples.iter().any(|s| s.bytes > 0);
    let mut total_bytes = 0.;
    let x_values: Vec<f64> = samples
        .iter()
        .map(|s| {
            total_bytes += if written_axis {
                s.write_bytes.unwrap_or_default()
            } else {
                s.bytes
            } as f64;
            if bytes_axis || written_axis {
                total_bytes / 1e9
            } else {
                s.elapsed_s
            }
        })
        .collect();
    let x_label = if written_axis {
        "Cumulative measured writes (GB)"
    } else if bytes_axis {
        "Cumulative transferred GB"
    } else {
        "Elapsed seconds"
    };
    let mut cumulative = 0.;
    let mut previous = 0.;
    let points: Vec<[f64; 2]> = samples
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            cumulative += s.bytes as f64;
            let delta = s.elapsed_s - previous;
            previous = s.elapsed_s;
            let v = match mode {
                1 => Some(cumulative / 1e9),
                2 => Some(s.operations as f64 / delta.max(1e-9)),
                3 => s.latency_us,
                4 => s.clock_mhz.map(|v| v as f64),
                _ => Some(s.value),
            };
            v.map(|v| [x_values[i], v])
        })
        .collect();
    let axis = match mode {
        1 => "Cumulative GB",
        2 => "Operations/s",
        3 => "Latency µs",
        4 => "Clock MHz",
        _ => unit,
    };
    let scale = points
        .iter()
        .map(|p| p[1].abs())
        .fold(0.0f64, f64::max)
        .max(1.)
        / 100.;
    let temperatures: Vec<_> = if temperature {
        samples
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.temperature_c.map(|t| [x_values[i], f64::from(t) * scale]))
            .collect()
    } else {
        vec![]
    };
    let mut axes = vec![AxisHints::new_y().label(axis)];
    if !temperatures.is_empty() {
        axes.push(
            AxisHints::new_y()
                .label("Temperature °C")
                .placement(HPlacement::Right)
                .formatter(move |mark, _| format!("{:.1}", mark.value / scale)),
        );
    }
    Plot::new(id)
        .height(260.)
        .x_axis_label(x_label)
        .custom_y_axes(axes)
        .label_formatter(move |hover| {
            let egui_plot::HoverPosition::NearDataPoint {
                plot_name: name,
                position: point,
                ..
            } = hover
            else {
                return None;
            };
            Some(if *name == "Temperature °C" {
                format!(
                    "{name}: {:.1} °C at {:.3} {x_label}",
                    point.y / scale,
                    point.x
                )
            } else {
                format!("{name}: {:.3} at {:.3} {x_label}", point.y, point.x)
            })
        })
        .legend(Legend::default())
        .show(ui, |p| {
            p.line(Line::new(axis, points).color(ACCENT).width(2.));
            if !temperatures.is_empty() {
                p.line(Line::new("Temperature °C", temperatures).color(AMBER));
            }
            for phase in phases {
                if let Some(x) = x_values.get(phase.sample_start) {
                    p.vline(VLine::new(&phase.label, *x).color(MUTED));
                }
            }
            if let Some(index) = drop
                && let Some(x) = x_values.get(index)
            {
                p.vline(VLine::new("Sustained drop", *x).color(AMBER));
            }
        });
    if temperature && samples.iter().all(|s| s.temperature_c.is_none()) {
        ui.label("Temperature unavailable");
    }
}
fn logo(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(42., 36.), egui::Sense::hover());
    let origin = rect.min;
    let points: Vec<_> = [
        [22., 0.],
        [8., 20.],
        [19., 20.],
        [14., 34.],
        [34., 11.],
        [23., 11.],
    ]
    .into_iter()
    .map(|p| origin + egui::vec2(p[0], p[1]))
    .collect();
    ui.painter().add(egui::Shape::convex_polygon(
        points,
        ACCENT,
        egui::Stroke::NONE,
    ));
    ui.painter().line_segment(
        [origin + egui::vec2(0., 30.), origin + egui::vec2(9., 21.)],
        egui::Stroke::new(2., ACCENT),
    );
    ui.painter().line_segment(
        [origin + egui::vec2(28., 28.), origin + egui::vec2(41., 15.)],
        egui::Stroke::new(2., ACCENT),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screens_render_without_sensors() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        app.discovering = false;
        let mut result = BenchmarkResult::new(
            Test::MemoryRead,
            Config::default(),
            "GB/s",
            false,
            (1..=8)
                .map(|i| Sample {
                    elapsed_s: i as f64 * 0.25,
                    value: 20.,
                    bytes: 1024,
                    operations: 1,
                    write_bytes: None,
                    latency_us: None,
                    temperature_c: None,
                    clock_mhz: None,
                })
                .collect(),
        );
        result.phases.push(PhaseAnnotation {
            label: "Measurement 1/1".into(),
            wall_s: 0.,
            sample_start: 0,
            elapsed_s: Some(0.25),
        });
        result.analysis = analysis::analyze(&result);
        app.report.results.push(result);
        for scale in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            for page in [
                Page::Overview,
                Page::Benchmarks,
                Page::Stress,
                Page::Health,
                Page::Results,
                Page::Settings,
            ] {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| match page {
                    Page::Overview => app.overview(ui),
                    Page::Benchmarks => app.benchmarks(ui),
                    Page::Stress => app.stress(ui),
                    Page::Health => app.health(ui),
                    Page::Results => app.results(ui),
                    Page::Settings => app.settings(ui),
                });
                assert!(!output.shapes.is_empty());
                output.textures_delta.clear();
            }
        }
    }
    #[test]
    fn imported_hardware_never_labels_new_measurements() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        app.hardware.cpu = "Local CPU".into();
        app.report.hardware.cpu = "Imported CPU".into();
        app.viewing_imported = true;
        app.request_run(app.jobs(vec![Test::IntegerSingle]));
        assert_eq!(app.report.hardware.cpu, "Local CPU");
        assert_eq!(
            app.comparison.as_ref().unwrap().hardware.cpu,
            "Imported CPU"
        );
        assert!(!app.viewing_imported);
    }
    #[test]
    fn scheduler_preserves_order_and_write_confirmation() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        app.request_run(app.jobs(vec![Test::IntegerSingle, Test::MemoryRead]));
        assert_eq!(app.pending.pop_front().unwrap().test, Test::IntegerSingle);
        assert_eq!(app.pending.pop_front().unwrap().test, Test::MemoryRead);
        app.request_run(app.jobs(vec![Test::SequentialRead]));
        assert!(app.pending.is_empty());
        assert!(app.confirm.is_some());
        app.request_run(app.jobs(vec![Test::IntegerMulti]));
        assert!(app.pending.is_empty());
        app.request_run(app.jobs(vec![Test::SustainedWrite]));
        assert_eq!(app.confirm.as_ref().unwrap()[0].test, Test::SequentialRead);
        app.cancel();
        assert!(app.confirm.is_none());
        assert!(app.pending.is_empty());
    }
    #[test]
    fn custom_random_blocks_are_honored() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        app.prefs.profile = Profile::Custom;
        for size in [4, 8, 16, 64] {
            app.prefs.config.block_kib = size;
            for job in app.jobs(vec![Test::RandomRead, Test::RandomWrite, Test::MixedIo]) {
                assert_eq!(job.config.block_kib, size);
            }
        }
        app.prefs.profile = Profile::Quick;
        assert_eq!(app.jobs(vec![Test::RandomRead])[0].config.block_kib, 4);
    }
    #[test]
    fn invalid_combined_config_is_rejected_before_resource_arithmetic() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        let mut jobs = app.jobs(vec![Test::MemoryRead]);
        jobs[0].config.combined = true;
        jobs[0].config.memory_mib = u64::MAX;
        app.request_run(jobs);
        assert!(app.pending.is_empty());
        assert!(app.status.contains("invalid allocation"));
    }
}
