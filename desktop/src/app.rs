mod comparison;
mod dashboard;
mod measurements;
mod snapshot;
use dashboard::*;
use eframe::egui::{self, Color32, RichText};
use egui_plot::{AxisHints, HPlacement, Legend, Line, Plot, VLine};
use flashtruth_core::{reports::Report, *};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
struct Palette {
    base: Color32,
    panel: Color32,
    edge: Color32,
    text: Color32,
    tint: Color32,
    coral: Color32,
    mint: Color32,
    sky: Color32,
    accent: Color32,
    muted: Color32,
    amber: Color32,
    canvas: Color32,
    button: Color32,
    hover: Color32,
    warning: Color32,
    grid: Color32,
    danger: Color32,
}
const DARK: Palette = Palette {
    base: Color32::from_rgb(35, 40, 54),
    panel: Color32::from_rgb(37, 42, 56),
    edge: Color32::from_rgb(61, 69, 89),
    text: Color32::from_rgb(233, 239, 250),
    tint: Color32::from_rgb(46, 53, 80),
    coral: Color32::from_rgb(255, 148, 170),
    mint: Color32::from_rgb(148, 226, 202),
    sky: Color32::from_rgb(145, 197, 255),
    accent: Color32::from_rgb(169, 183, 255),
    muted: Color32::from_rgb(175, 188, 212),
    amber: Color32::from_rgb(255, 190, 150),
    canvas: Color32::from_rgb(30, 35, 48),
    button: Color32::from_rgb(49, 56, 73),
    hover: Color32::from_rgb(60, 69, 91),
    warning: Color32::from_rgb(62, 46, 55),
    grid: Color32::from_rgb(79, 89, 111),
    danger: Color32::from_rgb(81, 40, 62),
};
const LIGHT: Palette = Palette {
    base: Color32::from_rgb(233, 238, 246),
    panel: Color32::from_rgb(236, 241, 248),
    edge: Color32::from_rgb(201, 211, 226),
    text: Color32::from_rgb(35, 48, 74),
    tint: Color32::from_rgb(213, 222, 248),
    coral: Color32::from_rgb(165, 33, 70),
    mint: Color32::from_rgb(0, 105, 87),
    sky: Color32::from_rgb(24, 87, 154),
    accent: Color32::from_rgb(72, 77, 181),
    muted: Color32::from_rgb(78, 95, 123),
    amber: Color32::from_rgb(148, 68, 15),
    canvas: Color32::from_rgb(225, 232, 242),
    button: Color32::from_rgb(220, 229, 241),
    hover: Color32::from_rgb(210, 220, 238),
    warning: Color32::from_rgb(255, 241, 223),
    grid: Color32::from_rgb(160, 174, 196),
    danger: Color32::from_rgb(255, 224, 232),
};

fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

const PRODUCT_VERSION: &str = env!("FLASHTRUTH_VERSION");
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
    #[serde(default)]
    dark_mode: bool,
}
impl Preferences {
    fn theme(&self) -> egui::ThemePreference {
        if self.dark_mode {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        }
    }
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            config: Config::default(),
            profile: Profile::Quick,
            scale: 1.0,
            dark_mode: false,
        }
    }
}
enum Message {
    Restored(Box<Report>),
    CacheError(String),
    Cleared,
    Hardware(Box<hardware::Hardware>),
    Opened(Box<Report>, bool),
    Status(String),
    Directory(PathBuf),
}
pub struct App {
    #[cfg(windows)]
    starting: bool,
    page: Page,
    category: Category,
    prefs: Preferences,
    report: Report,
    store: Option<snapshot::Store>,
    last_run: Option<Report>,
    restored: bool,
    cache_error: String,
    run_start: usize,
    outcome_start: usize,
    run_id: u64,
    results_epoch: u64,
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
    table: comparison::Table,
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
fn recovery_notice(summary: &recovery::RecoverySummary, manual: bool) -> String {
    let recovered = if manual {
        count_label(summary.removed, "abandoned directory")
    } else {
        count_label(summary.removed, "abandoned workspace")
    };
    let mut message = format!("Recovered {recovered}.");
    if manual {
        message.push_str(&format!(
            " {}.",
            count_label(summary.active, "active lease")
        ));
    }
    if manual || summary.rejected > 0 {
        message.push_str(&format!(
            " Left {} untouched.",
            count_label(summary.rejected, "unverifiable entry")
        ));
    }
    message
}
fn discover(tx: Sender<Message>, ctx: egui::Context) {
    std::thread::spawn(move || {
        if let Ok(path) = crate::worker::journal_path() {
            match recovery::OwnedDirectory::recover(&path) {
                Ok(summary) => {
                    if summary.removed > 0 || summary.rejected > 0 {
                        let _ = tx.send(Message::Status(recovery_notice(&summary, false)));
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
        for appearance in [egui::Theme::Light, egui::Theme::Dark] {
            let mut style = (*cc.egui_ctx.style_of(appearance)).clone();
            theme(&mut style);
            cc.egui_ctx.set_style_of(appearance, style);
        }
        let prefs = prefs_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str::<Preferences>(&s).ok())
            .filter(|p| p.config.validate().is_ok() && (0.75..=2.).contains(&p.scale))
            .unwrap_or_default();
        cc.egui_ctx.set_theme(prefs.theme());
        cc.egui_ctx.set_zoom_factor(prefs.scale);
        let (tx, rx) = mpsc::channel();
        let mut app = Self::state(prefs, tx, rx);
        #[cfg(windows)]
        {
            app.starting = true;
            if let Some(state) = &cc.wgpu_render_state {
                crate::renderer::prepare_device(state);
            }
        }
        #[cfg(not(windows))]
        app.start_services(&cc.egui_ctx);
        app
    }
    fn start_services(&mut self, ctx: &egui::Context) {
        discover(self.tx.clone(), ctx.clone());
        if let Some(dirs) = directories::ProjectDirs::from("org", "FlashTruth", "FlashTruth") {
            self.store = Some(snapshot::Store::start(
                dirs.data_local_dir().join("last-run.json"),
                self.tx.clone(),
                ctx.clone(),
            ));
        } else {
            self.cache_error = "Local storage unavailable. Export results to keep them.".into();
        }
    }
    fn state(prefs: Preferences, tx: Sender<Message>, rx: Receiver<Message>) -> Self {
        let selected = prefs.profile.tests();
        Self {
            #[cfg(windows)]
            starting: false,
            page: Page::Overview,
            category: Category::Storage,
            prefs,
            store: None,
            last_run: None,
            restored: false,
            cache_error: String::new(),
            run_start: 0,
            outcome_start: 0,
            run_id: 0,
            results_epoch: 0,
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
            table: Default::default(),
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
        if self.viewing_imported || self.restored {
            self.comparison = Some(std::mem::replace(
                &mut self.report,
                Report::new(self.hardware.clone()),
            ));
            self.viewing_imported = false;
        }
        self.restored = false;
        self.run_id += 1;
        self.run_start = self.report.results.len();
        self.outcome_start = self.report.outcomes.len();
        self.live_mode = 0;
        self.live_test = None;
        self.bytes_axis = false;
        self.written_axis = false;

        self.live_curves.clear();
        self.live_phases.clear();
        self.telemetry = None;
        self.queue_total = jobs.len();
        self.queue_finished = 0;
        self.pending = jobs.into();
        self.status.clear();
    }
    fn show_report(&mut self, report: Report, restored: bool) {
        self.comparison = None;
        self.table.new_report();
        self.report = report;
        self.result_index = self.report.results.len().saturating_sub(1);
        self.bytes_axis = false;
        self.written_axis = false;
        self.viewing_imported = !restored;
        self.restored = restored;
        self.graph_mode = 0;
        self.results_epoch += 1;
        self.status.clear();
    }
    fn snapshot(&self) -> Option<Report> {
        let completed = self.report.results.get(self.run_start..)?;
        if completed.is_empty() {
            return None;
        }
        let mut r = Report::new(self.report.hardware.clone());
        r.results = completed.to_vec();
        r.outcomes = self.report.outcomes[self.outcome_start..]
            .iter()
            .filter(|o| matches!(o.status.as_str(), "Completed" | "Budget reached"))
            .cloned()
            .collect();
        Some(r)
    }
    fn persist(&mut self, report: Option<Report>) {
        self.cache_error.clear();
        if !self.store.as_ref().is_some_and(|s| s.update(report)) {
            self.cache_error =
                "Local storage unavailable. Export your results to keep them.".into();
        }
    }
    fn finish_run(&mut self) {
        self.table.new_report();
        self.page = Page::Results;
        self.results_epoch += 1;
        self.graph_mode = 0;
        self.written_axis = false;
        self.bytes_axis = false;
        let outcomes = &self.report.outcomes[self.outcome_start..];
        if let Some(issue) = outcomes
            .iter()
            .find(|o| o.status == "Failed")
            .or_else(|| outcomes.iter().find(|o| o.status != "Completed"))
        {
            self.status = format!(
                "{} · {} · {}",
                issue.test.name(),
                issue.status,
                issue.message
            );
        } else if self.report.results.len() > self.run_start {
            self.status.clear();
        }
        if let Some(snapshot) = self.snapshot() {
            self.result_index = self.report.results.len() - 1;
            self.persist(Some(snapshot.clone()));
            self.last_run = Some(snapshot);
        } else if !self.report.results.is_empty() {
            self.status
                .push_str("  Showing an earlier completed measurement.");
        }
        self.live_curves.clear();
        self.live_phases.clear();
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let was_busy = self.busy();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Message::Restored(r) => {
                    if self.run_id == 0 && self.last_run.is_none() {
                        self.last_run = Some((*r).clone());
                        if !self.viewing_imported && self.report.results.is_empty() {
                            self.show_report(*r, true);
                        }
                    }
                }
                Message::CacheError(e) => self.cache_error = e,
                Message::Cleared => {
                    if !self.busy() && self.last_run.is_none() {
                        self.status = "Saved run cleared. Exported reports are unchanged.".into();
                    }
                }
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
                        self.show_report(*r, false);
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
                                    "Output checks passed for the observed duration. Whole machine stability remains unverified.",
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

            self.telemetry = None;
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
        if was_busy && !self.busy() {
            self.finish_run();
            ctx.request_repaint();
        }
        if self.busy() || self.discovering || self.io_busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
    fn cancel(&mut self) {
        self.confirm = None;
        if !self.busy() {
            return;
        }
        self.pending.clear();
        for w in &mut self.active {
            w.cancel();
        }
        self.status =
            "Cancellation requested; blocked device calls are terminated after five seconds."
                .into();
    }
    fn profile(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Profile").color(colors.muted));
            self.profile_options(ui);
        });
    }
    fn profile_options(&mut self, ui: &mut egui::Ui) {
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
    }
    fn config(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        let before = self.prefs.config.clone();
        let c = &mut self.prefs.config;
        let width = ui.available_width();
        egui::Grid::new("config")
            .num_columns(2)
            .max_col_width((width * 0.52).max(100.))
            .show(ui, |ui| {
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
                ui.label("Small file count");
                ui.add(egui::DragValue::new(&mut c.file_count).range(1..=65536));
                ui.end_row();
                ui.label("Hard host write budget / test (MiB)");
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
            .color(colors.muted),
        );
    }
    fn benchmarks(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        ui.label(RichText::new("Benchmarks").size(28.).strong());
        let category_name = |c| match c {
            Category::Cpu => "CPU",
            Category::Gpu => "GPU",
            Category::Storage => "Storage",
            Category::Memory => "Memory",
            Category::Workloads => "Real world",
        };
        let selected = category_name(self.category);
        let categories = |ui: &mut egui::Ui| {
            for c in Category::ALL {
                ui.selectable_value(&mut self.category, c, category_name(c));
            }
        };
        if ui.available_width() < 450. {
            egui::ComboBox::from_label("Category")
                .selected_text(selected)
                .show_ui(ui, categories);
        } else {
            ui.horizontal_wrapped(categories);
        }
        egui::CollapsingHeader::new("Profile, target & advanced settings").show(ui, |ui| {
            self.profile(ui);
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
        let chosen: Vec<_> = tests
            .iter()
            .filter(|t| self.selected.contains(t))
            .copied()
            .collect();
        surface(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let seconds = chosen
                    .iter()
                    .map(|t| t.estimated_seconds(&self.prefs.config))
                    .sum::<u64>();
                let peak = chosen
                    .iter()
                    .map(|t| t.resource_bytes(&self.prefs.config))
                    .max()
                    .unwrap_or(0);
                if ui
                    .add_enabled(
                        !chosen.is_empty() && !self.discovering && !self.io_busy,
                        primary(ui, &format!("Run selected ({})", chosen.len())),
                    )
                    .clicked()
                {
                    self.combined = false;
                    self.request_run(self.jobs(chosen));
                }
                let time = format!("~{seconds} s + setup");
                let memory = format!("{:.0} MiB peak allocation", peak as f64 / MIB as f64);
                if ui.max_rect().width() < 480. {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.;
                        ui.colored_label(colors.muted, time);
                        ui.colored_label(colors.muted, memory);
                    });
                } else {
                    ui.colored_label(colors.muted, format!("{time}   ·   {memory}"));
                }
            });
        });
        surface(ui, |ui| {
            for (i, test) in tests.into_iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    let mut on = self.selected.contains(&test);
                    if ui
                        .checkbox(&mut on, RichText::new(test.name()).strong())
                        .changed()
                    {
                        if on {
                            self.selected.push(test)
                        } else {
                            self.selected.retain(|t| *t != test)
                        }
                        self.prefs.profile = Profile::Custom;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.discovering && !self.io_busy,
                                egui::Button::new("Run").min_size(egui::vec2(66., 32.)),
                            )
                            .clicked()
                        {
                            self.combined = false;
                            self.request_run(self.jobs(vec![test]));
                        }
                        if ui.available_width() > 80. {
                            ui.colored_label(
                                colors.muted,
                                format!("~{} s", test.estimated_seconds(&self.prefs.config)),
                            );
                        }
                    });
                });
                if test.intensive() {
                    ui.colored_label(
                        colors.amber,
                        if test == Test::VramIntegrity {
                            "Intensive · explicit selection only"
                        } else {
                            "Write intensive · explicit selection only"
                        },
                    );
                }
                egui::CollapsingHeader::new(
                    RichText::new("How it works").size(13.).color(colors.muted),
                )
                .id_salt(test.name())
                .show(ui, |ui| {
                    ui.strong(format!("{}  ·  {}", test.purpose(), test.unit()));
                    ui.label(test.description());
                });
            }
        });
        if matches!(self.category, Category::Gpu | Category::Workloads) {
            return;
        }
        egui::CollapsingHeader::new("Scaling experiments").show(ui, |ui| {
            ui.label("Each point is a separate sequential run with an explicit configuration.");
            let choices = match self.category {
                Category::Storage => vec![
                    "Queue depth scaling",
                    "Block size scaling",
                    "Buffered / direct comparison",
                ],
                Category::Cpu => vec!["Thread scaling"],
                Category::Memory => vec!["Working set scaling"],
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
                        "Queue depth scaling" => vec![1, 2, 4, 8, 16, 32, 64],
                        "Block size scaling" => vec![4, 8, 16, 64, 1024],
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
                            "Queue depth scaling" => j.config.queue_depth = v as usize,
                            "Block size scaling" => j.config.block_kib = v as usize,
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
        let colors = palette(ui);
        ui.label(RichText::new("Stress tests").size(28.).strong());
        ui.colored_label(
            colors.amber,
            "Stress testing generates heat and consumes power. Save your work first.",
        );
        ui.label("Unavailable or incomplete sensor coverage means the application cannot guarantee thermal protection.");
        ui.separator();
        ui.strong("Workloads");
        ui.horizontal_wrapped(|ui| {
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
        });
        ui.checkbox(&mut self.combined, "Run selected workloads together");
        if self.combined {
            ui.colored_label(
                colors.muted,
                "Compare only runs with the same combination of workloads.",
            );
        }
        ui.separator();
        ui.strong("Duration & intensity");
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
                .suffix("%")
                .text("Duty cycle"),
        );
        ui.collapsing("How to interpret the load", |ui| {
            ui.label("Duty cycle sets the share of time spent working. Hardware utilization can differ. Storage has its own write limit.");
            ui.label("A completed run only demonstrates stability for the tested duration.");
        });
        egui::CollapsingHeader::new("Resource limits & safeguards").show(ui, |ui| self.config(ui));
        if self.stress_tests.contains(&Test::SustainedWrite) {
            ui.horizontal_wrapped(|ui| {
                ui.label("Separate storage stress write budget (MiB)");
                ui.add(egui::DragValue::new(&mut self.stress_write_budget_mib).range(1..=4194304));
            });
        }
        ui.separator();
        ui.checkbox(
            &mut self.stress_ack,
            "I understand the load, sensor limitations and configured write budget.",
        );
        if ui
            .add_enabled(
                !self.busy()
                    && !self.discovering
                    && !self.stress_tests.is_empty()
                    && self.stress_ack,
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
        let colors = palette(ui);
        ui.label(RichText::new("Health").size(28.).strong());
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
        if self.discovering {
            ui.spinner();
        }
        for f in diagnostics::health(h) {
            finding(ui, &f);
        }
        ui.collapsing("Platform & memory", |ui| {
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
        });
        ui.collapsing("Graphics & PCIe", |ui| {
            if h.pcie_links.is_empty() && h.gpu_memory.is_empty() {
                ui.colored_label(colors.muted, "No link or GPU memory readings available");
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
        });
        surface(ui, |ui| {
            ui.strong("Temperatures & device health");
            if h.sensors.is_empty() {
                ui.colored_label(colors.amber, "Temperature sensors unavailable");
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
        });
        ui.collapsing("Storage volumes", |ui| {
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
        ui.add_space(4.);
        ui.collapsing("About these readings", |ui| {
            ui.label("NVMe standardized health and ATA SMART are queried read only when the controller and OS permit access. ATA raw counters remain vendor specific. Missing readings do not establish good health.");
            ui.label("RAM module speed, channel configuration, GPU VRAM capacity, PCIe link limits and throttling flags: unavailable unless reported above. No values are inferred.");
        });
        if self.viewing_imported || self.restored {
            return;
        }
        for r in &self.report.results {
            for f in &r.findings {
                finding(ui, f);
            }
        }
    }
    fn results(&mut self, ui: &mut egui::Ui) {
        // At extreme zoom the fixed header and plot can consume the entire
        // viewport. Use one scroll region so measurements remain reachable.
        if !self.report.results.is_empty() && ui.available_height() < 360. {
            egui::ScrollArea::vertical()
                .id_salt(("compact-results", self.results_epoch, self.result_index))
                .show(ui, |ui| self.results_body(ui, true));
        } else {
            self.results_body(ui, false);
        }
    }

    fn export_menu(&mut self, ui: &mut egui::Ui) {
        if !self.report.results.is_empty() || !self.report.outcomes.is_empty() {
            let narrow = ui.ctx().content_rect().width() < 420.;
            ui.add_enabled_ui(!self.io_busy, |ui| {
                ui.menu_button("Export", |ui| {
                    for (ext, label) in [
                        ("json", "Reopen or compare later · JSON"),
                        ("html", "Readable offline report · HTML"),
                        ("csv", "Spreadsheet data · CSV"),
                        ("png", "Selected graph · PNG"),
                    ] {
                        if (matches!(ext, "json" | "html") || !self.report.results.is_empty())
                            && ui
                                .button(if narrow {
                                    ext.to_uppercase()
                                } else {
                                    label.to_owned()
                                })
                                .clicked()
                        {
                            ui.close();
                            self.export(ext, ui.ctx());
                        }
                    }
                });
            });
        }
    }

    fn results_body(&mut self, ui: &mut egui::Ui, compact: bool) {
        let colors = palette(ui);
        let stacked = ui.available_width() < 660.;
        if stacked {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Results").size(24.).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.export_menu(ui);
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if !stacked {
                ui.label(RichText::new("Results").size(27.).strong());
                ui.colored_label(
                    colors.muted,
                    if self.restored {
                        "Last saved run"
                    } else if self.viewing_imported {
                        "Imported report"
                    } else {
                        "Current session"
                    },
                );
            }
            if (self.viewing_imported || self.report.results.is_empty())
                && self.last_run.is_some()
                && ui.button("Last completed run").clicked()
            {
                self.open_latest();
            }
            if ui
                .add_enabled(!self.io_busy, egui::Button::new("Open JSON"))
                .clicked()
            {
                self.open(false, ui.ctx());
            }
            if !self.report.results.is_empty()
                && ui
                    .add_enabled(!self.io_busy, egui::Button::new("Compare"))
                    .clicked()
            {
                self.open(true, ui.ctx());
            }
            if !stacked {
                self.export_menu(ui);
            }
        });
        if self.report.results.is_empty() {
            self.run_log(ui);
            surface(ui, |ui| {
                ui.heading("No completed measurements");
                ui.label("Choose a benchmark or open a saved JSON report.");
                if ui.add(primary(ui, "Choose benchmark")).clicked() {
                    self.page = Page::Benchmarks;
                }
            });
            return;
        }
        let docked = !compact && ui.available_width() >= 850. && ui.available_height() >= 350.;
        if docked {
            let width = (ui.available_width() * 0.38).clamp(342., 520.);
            egui::Panel::right("test-table")
                .exact_size(width)
                .resizable(false)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                    left: 10,
                    ..Default::default()
                }))
                .show(ui, |ui| self.comparison_table(ui));
        }
        ui.horizontal_wrapped(|ui| {
            if !docked
                && ui
                    .button(format!("Tests ({})", self.report.results.len()))
                    .clicked()
            {
                self.table.open = true;
            }
            let r = &self.report.results[self.result_index];
            ui.label(RichText::new(r.test.name()).strong().size(19.));
            if let Some(reason) = r.mix_warning() {
                ui.colored_label(
                    colors.amber,
                    format!("Incomplete mix · {reason} Excluded from comparisons."),
                );
            } else if ui.available_width() > 120. {
                ui.colored_label(colors.mint, r.direction());
            }
        });
        if !docked && self.table.open {
            let mut open = true;
            egui::Window::new("Test comparison")
                .open(&mut open)
                .default_width(430.)
                .default_height(370.)
                .constrain(true)
                .show(ui.ctx(), |ui| self.comparison_table(ui));
            self.table.open &= open;
        }
        let r = &self.report.results[self.result_index];
        let graph_top = ui.cursor().min.y;
        ui.horizontal_wrapped(|ui| {
            let modes = [
                "Performance",
                "Cumulative GB",
                "IOPS",
                "Latency",
                "CPU clock",
            ];
            egui::ComboBox::from_id_salt("plot-measure")
                .selected_text(modes.get(self.graph_mode).unwrap_or(&modes[0]).to_string())
                .show_ui(ui, |ui| {
                    metric_controls(ui, &r.samples, r.test, &mut self.graph_mode)
                });
            if r.samples.iter().any(|s| s.bytes > 0) {
                egui::ComboBox::from_id_salt("plot-axis")
                    .selected_text(if self.bytes_axis {
                        "GB transferred"
                    } else if self.written_axis {
                        "GB written"
                    } else {
                        "Time"
                    })
                    .show_ui(ui, |ui| {
                        axis_controls(ui, &r.samples, &mut self.bytes_axis, &mut self.written_axis)
                    });
            }
            if r.samples.iter().any(|s| s.temperature_c.is_some()) {
                ui.checkbox(
                    &mut self.show_temperature,
                    RichText::new("Temperature").color(colors.amber),
                );
            }
        });
        ui.push_id((self.result_index, self.results_epoch), |ui| {
            curve(
                ui,
                &r.samples,
                &r.unit,
                self.graph_mode,
                r.summary.drop_index,
                self.show_temperature,
                "result_curve",
                &r.phases,
                self.bytes_axis,
                self.written_axis,
            );
        });
        if compact {
            self.notices(ui);
            self.result_values(ui);
            return;
        }
        let graph = egui::Rect::from_min_max(
            egui::pos2(ui.min_rect().left(), graph_top),
            egui::pos2(ui.max_rect().right(), ui.cursor().min.y),
        );
        let wheel = if ui.rect_contains_pointer(graph) {
            ui.input(|i| i.smooth_scroll_delta().y)
        } else {
            0.
        };
        egui::ScrollArea::vertical()
            .id_salt(("values", self.results_epoch, self.result_index))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.notices(ui);
                self.result_values(ui);
                // Send wheel input after nested reading tables have consumed their own events.
                if wheel != 0. {
                    ui.scroll_with_delta(egui::vec2(0., wheel));
                }
            });
    }

    fn comparison_table(&mut self, ui: &mut egui::Ui) {
        if let Some(index) = self.table.show(ui, &self.report.results, self.result_index) {
            self.result_index = index;
            self.table.open = false;
            self.graph_mode = 0;
            self.bytes_axis = false;
            self.written_axis = false;
            self.results_epoch += 1;
            ui.ctx().request_repaint();
        }
    }

    fn run_log(&self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        if !self.report.outcomes.is_empty() {
            egui::CollapsingHeader::new(format!("Run log ({})", self.report.outcomes.len()))
                .default_open(self.report.results.is_empty())
                .show(ui, |ui| {
                    for outcome in self.report.outcomes.iter().rev() {
                        if let Some(f) = diagnostics::outcome(outcome) {
                            finding(ui, &f);
                        }
                        ui.colored_label(
                            if outcome.status == "Completed" {
                                colors.accent
                            } else {
                                colors.amber
                            },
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
                });
        }
    }

    fn result_values(&mut self, ui: &mut egui::Ui) {
        let colors = palette(ui);
        let r = &self.report.results[self.result_index];
        measurements::highlights(ui, r);
        ui.strong(r.takeaway());
        egui::CollapsingHeader::new("How to read this result").show(ui, |ui| {
            ui.colored_label(colors.muted, r.test.purpose());
            ui.label(r.test.description());
            ui.label("Start and end use the first and last fifth of the readings, rounded down to at least one reading each. Compare runs with matching settings and power mode.");
            ui.label("A brief dip can come from other apps or power limits. A single run cannot establish a hardware fault.");
        });
        self.run_log(ui);
        ui.push_id((self.result_index, self.results_epoch, "breakdown"), |ui| {
            measurements::breakdown(ui, r)
        });
        if r.implementation.ends_with(" · Preview build") {
            ui.colored_label(
                colors.amber,
                "Preview measurement. Use a release build for performance comparisons.",
            );
        }
        egui::CollapsingHeader::new(format!(
            "Statistics and test details  ·  {}",
            count_label(r.samples.len(), "reading")
        ))
        .show(ui, |ui| {
            ui.colored_label(colors.muted, &r.implementation);
            statistics_panel(ui, r);
        });
        egui::CollapsingHeader::new("Recorded hardware").show(ui, |ui| {
            let h = &self.report.hardware;
            ui.label(format!(
                "{} · {} · {} · {:.1} GiB RAM",
                h.os.as_deref().unwrap_or("OS unavailable"),
                h.cpu,
                count_label(h.logical_threads, "logical thread"),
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
            egui::CollapsingHeader::new("Completion / frame time distribution").show(ui, |ui| {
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
        }
        for f in &r.findings {
            finding(ui, f);
        }
        egui::CollapsingHeader::new("Configuration & measurement limitations").show(ui,|ui|{ui.monospace(format!("{} s × {} · {} · {} KiB working set · QD{} · {} KiB blocks · seed {}",r.config.seconds,r.config.iterations,count_label(r.config.threads,"thread"),r.config.working_set_bytes()/1024,r.config.queue_depth,r.config.block_kib,r.config.seed));for l in &r.limitations{ui.label(l);}ui.label(format!("File {} MiB · {} · budget {} MiB · read {}% · direct requested {} · verification {} · duty {}% · thermal ceiling {} °C · {}×{}",r.config.file_mib,count_label(r.config.file_count as usize,"small file"),r.config.write_budget_mib,r.config.read_percent,r.config.direct,r.config.verify,r.config.intensity,r.config.thermal_limit_c,r.config.resolution[0],r.config.resolution[1]));ui.label("Initial and sustained windows: first and last 20% of samples. Outliers are retained. For short runs these windows have limited statistical confidence.");});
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
                    !r.incomplete_mix()
                        && !other.incomplete_mix()
                        && other.test == r.test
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
                    plot.line(Line::new("Measured mean", points.clone()).color(colors.accent));
                });
            if dim == 1 {
                let base = points[0];
                if base[1] > 0. {
                    for p in &points {
                        ui.label(format!(
                            "{} · relative efficiency {:.1}% (baseline {})",
                            count_label(p[0] as usize, "thread"),
                            p[1] / base[1] * base[0] / p[0] * 100.,
                            count_label(base[0] as usize, "thread")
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
                            .unwrap_or("Cache/TLB/main memory boundary candidate"),
                        transition.confidence
                    ));
                }
            }
        });
        if let Some(other) = &self.comparison {
            ui.separator();
            ui.heading("Comparison · imported minus current");
            if self
                .report
                .results
                .iter()
                .chain(&other.results)
                .any(BenchmarkResult::incomplete_mix)
            {
                ui.colored_label(
                    colors.amber,
                    "Incomplete mixed I/O runs are excluded from comparisons.",
                );
            }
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
        ui.label(RichText::new("Settings").size(28.).strong());
        ui.add_space(6.);
        if ui
            .add(egui::Slider::new(&mut self.prefs.scale, 0.75..=2.).text("Interface scale"))
            .changed()
        {
            ui.ctx().set_zoom_factor(self.prefs.scale);
        }
        ui.separator();
        let previous = self.prefs.dark_mode;
        ui.horizontal_wrapped(|ui| {
            ui.label("Appearance");
            ui.selectable_value(&mut self.prefs.dark_mode, false, "Light");
            ui.selectable_value(&mut self.prefs.dark_mode, true, "Dark");
        });
        if previous != self.prefs.dark_mode {
            ui.ctx().set_theme(self.prefs.theme());
        }
        ui.separator();
        egui::CollapsingHeader::new("Benchmark defaults").show(ui, |ui| self.config(ui));
        if ui.add(primary(ui, "Save preferences")).clicked() {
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
        ui.add_space(8.);
        ui.collapsing("Local data & recovery", |ui| {
            ui.label("The next successful run replaces the saved result. Export a report to keep a copy.");
            if ui.button("Clear saved run").clicked() {
                self.last_run = None;
                self.run_id += 1;
                self.persist(None);
                if self.restored {
                    self.report = Report::new(self.hardware.clone());
                    self.restored = false;
                    self.result_index = 0;
                }
                self.status.clear();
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
                        Ok(r) => recovery_notice(&r, true),
                        Err(e) => e.to_string(),
                    };
                    let _ = tx.send(Message::Status(message));
                    ctx.request_repaint();
                });
            }
        });
        ui.collapsing("Keyboard shortcuts & about", |ui| {
            ui.label("Keyboard: Ctrl+1 through Ctrl+6 selects a page; Escape cancels queued and active tests; Tab/Shift+Tab navigates controls. Interface scaling supports high DPI displays.");
            ui.label("Offline · No accounts or telemetry");
            ui.label(format!("FlashTruth {PRODUCT_VERSION} · MIT license"));
        });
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
impl Drop for App {
    fn drop(&mut self) {
        // Closing between tests keeps the completed part of the queue.
        if self.busy()
            && let Some(r) = self.snapshot()
        {
            self.persist(Some(r));
        }
    }
}
impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(windows)]
        if self.starting {
            return;
        }
        self.poll(ctx);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
            self.confirm = None;
        }
        if self.busy() || self.confirm.is_some() {
            return;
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
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let colors = palette(ui);
        #[cfg(windows)]
        if self.starting {
            // Render the actual overview before allowing any input or recovery work.
            // A failed first upload or swapchain can still terminate this child safely.
            if let Some(state) = _frame.wgpu_render_state() {
                crate::renderer::finish_uploads(state);
            }
            if ui.ctx().cumulative_frame_nr() < 3 {
                ui.disable();
                self.shell(ui);
                ui.ctx().request_repaint();
                return;
            }
            if crate::renderer::activate().is_err() {
                std::process::exit(3);
            }
            self.starting = false;
            self.start_services(ui.ctx());
        }
        self.shell(ui);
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
                ui.label(format!("{count} file based tests · maximum total host writes {writes} MiB"));
                if let Some(job)=jobs.iter().find(|job|job.test.uses_files()) {
                    ui.label(format!("Target · {}",job.directory.display()));
                }
                ui.label("The limit includes preparation. Each test checks for 1 GiB of free space beyond its planned files. Only new files inside application owned directories are used.");
                if large {ui.colored_label(colors.amber,"Write intensive workloads consume SSD endurance and may expose thermal or device faults.");}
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
fn statistics_panel(ui: &mut egui::Ui, r: &BenchmarkResult) {
    if let Some([lo, hi]) = r.analysis.mean_ci95 {
        ui.label(format!("Mean 95% moving block bootstrap interval: {lo:.3} to {hi:.3} {} (descriptive uncertainty)",r.unit));
    }
    if let Some([lo, hi]) = r.analysis.repeat_ci95 {
        ui.label(format!(
            "Repeat mean 95% interval: {lo:.3} to {hi:.3} {}",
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
    ui.label(format!(
        "Outlying readings retained: {}",
        r.summary.outlier_indices.len()
    ));
}

fn row(ui: &mut egui::Ui, key: &str, value: &str) {
    let colors = palette(ui);
    let width = ui.available_width();
    if width < 400. {
        ui.colored_label(colors.muted, key);
        ui.label(value);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2((width * 0.36).min(270.), 18.), |ui| {
                ui.colored_label(colors.muted, key);
            });
            ui.label(value);
        });
    }
}
fn finding(ui: &mut egui::Ui, f: &diagnostics::Finding) {
    let colors = palette(ui);
    egui::Frame::new()
        .fill(colors.warning)
        .inner_margin(12)
        .corner_radius(5)
        .show(ui, |ui| {
            ui.label(RichText::new(&f.title).strong().color(colors.amber));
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
    let colors = palette(ui);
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
    let peak = points.iter().map(|p| p[1].abs()).fold(0.0f64, f64::max);
    let scale = if peak > 0. { peak / 100. } else { 1. };
    let temperatures: Vec<_> = if temperature {
        samples
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.temperature_c.map(|t| [x_values[i], f64::from(t) * scale]))
            .collect()
    } else {
        vec![]
    };
    let main_axis = AxisHints::new_y().label(axis).formatter(|mark, _| {
        if mark.value.abs() >= 1e4 {
            number(mark.value)
        } else {
            egui::emath::format_with_decimals_in_range(mark.value, 0..=6)
        }
    });
    // Scrollable content can be wider than the visible client area at high DPI.
    // Keep the right tick labels clear of the overlay scrollbar.
    let plot_width =
        (ui.max_rect().right().min(ui.clip_rect().right()) - ui.cursor().left() - 12.).max(64.);
    let mut axes = vec![main_axis];
    if !temperatures.is_empty() {
        axes.push(
            AxisHints::new_y()
                .label(if plot_width < 440. {
                    "°C"
                } else {
                    "Temperature °C"
                })
                .min_thickness(56.)
                .placement(HPlacement::Right)
                .formatter(move |mark, _| format!("{:.1}", mark.value / scale)),
        );
    }
    let height = if id == "live_curve" {
        (ui.ctx().content_rect().height() - 405.).clamp(195., 680.)
    } else {
        (ui.available_height() * 0.43).clamp(140., 400.)
    };
    let hover_text = std::cell::Cell::new(None);
    let mut chart = Plot::new((id, mode, bytes_axis, written_axis, temperature))
        .allow_scroll(false)
        .allow_drag(false)
        .allow_boxed_zoom(false)
        .allow_zoom(false)
        .allow_axis_zoom_drag(false)
        .set_margin_fraction(egui::vec2(0.035, 0.13))
        .include_x(0.);
    if peak > 0. {
        chart = chart.include_y(peak * 0.96).include_y(peak * 1.04);
    } else {
        chart = chart.include_y(1.);
    }
    if id == "live_curve" {
        chart = chart.legend(Legend::default());
    }
    let plot = chart
        .width(plot_width)
        .height(height)
        .x_axis_label(x_label)
        .grid_color(colors.grid)
        // A base-10 grid can round a 30-point step up to nearly 300 points,
        // leaving a short plot without any ticks. Keep both y axes aligned
        // with a shared step between 24 and 48 logical points.
        .grid_spacing(24.0..=64.0)
        .y_grid_spacer(egui_plot::log_grid_spacer(2))
        .custom_y_axes(axes)
        .label_formatter(|hover| {
            let egui_plot::HoverPosition::NearDataPoint {
                plot_name: name,
                position: point,
                ..
            } = hover
            else {
                return None;
            };
            hover_text.set(Some(if *name == "Temperature °C" {
                format!(
                    "{name}: {:.1} °C at {:.3} {x_label}",
                    point.y / scale,
                    point.x
                )
            } else {
                format!("{name}: {:.3} at {:.3} {x_label}", point.y, point.x)
            }));
            // Draw inside the data area after egui_plot has finalized its axes.
            None
        })
        .show(ui, |p| {
            if points.len() == 1 {
                p.points(
                    egui_plot::Points::new(axis, points)
                        .radius(5.)
                        .color(colors.mint),
                );
            } else {
                p.line(
                    Line::new(axis, points)
                        .color(colors.mint)
                        .width(2.4)
                        .fill(0.)
                        .fill_alpha(0.09),
                );
            }
            if temperatures.len() == 1 {
                p.points(
                    egui_plot::Points::new("Temperature °C", temperatures)
                        .radius(4.)
                        .color(colors.amber),
                );
            } else if !temperatures.is_empty() {
                p.line(Line::new("Temperature °C", temperatures).color(colors.amber));
            }
            for phase in phases {
                if phase.sample_start > 0
                    && let Some(x) = x_values.get(phase.sample_start)
                {
                    p.vline(VLine::new(&phase.label, *x).color(colors.muted));
                }
            }
            if let Some(index) = drop
                && let Some(x) = x_values.get(index)
            {
                p.vline(VLine::new("Sustained drop", *x).color(colors.amber));
            }
        });
    if let (Some(text), Some(pointer)) = (hover_text.take(), plot.response.hover_pos()) {
        paint_curve_hint(ui, *plot.transform.frame(), pointer, text);
    }
    if temperature && samples.iter().all(|s| s.temperature_c.is_none()) {
        ui.label("Temperature unavailable");
    }
}
fn paint_curve_hint(ui: &egui::Ui, frame: egui::Rect, pointer: egui::Pos2, text: String) {
    let area = frame.intersect(ui.clip_rect()).shrink(4.);
    let padding = egui::vec2(6., 4.);
    if area.width() < 48. || area.height() < 24. {
        return;
    }
    let painter = ui.painter().with_clip_rect(area);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let color = ui.visuals().strong_text_color();
    let label = painter.layout(text, font, color, area.width() - 2. * padding.x);
    let size = label.size() + 2. * padding;
    // Prefer the opposite corner so the hovered point stays visible.
    let x = if pointer.x < area.center().x {
        area.right() - size.x
    } else {
        area.left()
    };
    let y = if pointer.y < area.center().y {
        area.bottom() - size.y
    } else {
        area.top()
    };
    let rect = egui::Rect::from_min_size(egui::pos2(x, y), size);
    painter.rect_filled(rect, 5., ui.visuals().extreme_bg_color);
    painter.galley(rect.min + padding, label, color);
}
fn logo(ui: &mut egui::Ui) {
    let colors = palette(ui);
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
        colors.accent,
        egui::Stroke::NONE,
    ));
    ui.painter().line_segment(
        [origin + egui::vec2(0., 30.), origin + egui::vec2(9., 21.)],
        egui::Stroke::new(2., colors.mint),
    );
    ui.painter().line_segment(
        [origin + egui::vec2(28., 28.), origin + egui::vec2(41., 15.)],
        egui::Stroke::new(2., colors.mint),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn measurement() -> BenchmarkResult {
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
        result
    }
    fn test_app() -> App {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        app.discovering = false;
        app
    }

    fn attach(app: &mut App) -> Sender<Event> {
        let (tx, rx) = mpsc::channel();
        app.active
            .push(crate::worker::Worker::test_receiver(Test::MemoryRead, rx));
        tx
    }

    #[test]
    fn completed_queue_opens_last_result_and_restores_only_this_run() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("last.json");
        let mut app = test_app();
        app.store = Some(snapshot::Store::start(
            path.clone(),
            app.tx.clone(),
            ctx.clone(),
        ));
        app.page = Page::Benchmarks;
        app.report.results.push(measurement());
        app.run_start = 1;
        app.queue_total = 2;
        let first = attach(&mut app);
        let second = attach(&mut app);
        first
            .send(Event::Complete(Box::new(measurement())))
            .unwrap();
        app.poll(&ctx);
        assert!(app.busy() && app.page == Page::Benchmarks);
        assert!(app.last_run.is_none());
        second
            .send(Event::Complete(Box::new(measurement())))
            .unwrap();
        app.poll(&ctx);
        assert!(!app.busy() && app.page == Page::Results);
        assert_eq!(app.result_index, 2);
        assert_eq!(app.report.results.len(), 3);
        drop(app);
        let mut fresh = test_app();
        let store = snapshot::Store::start(path.clone(), fresh.tx.clone(), ctx.clone());
        drop(store);
        fresh.poll(&ctx);
        assert!(fresh.restored && fresh.page == Page::Overview);
        assert_eq!(fresh.report.results.len(), 2);
        assert_eq!(fresh.result_index, 1);
        fresh.open_latest();
        assert!(fresh.page == Page::Results);
        fresh.hardware.cpu = "New device".into();
        fresh.request_run(fresh.jobs(vec![Test::MemoryRead]));
        assert_eq!(fresh.report.hardware.cpu, "New device");
        assert!(fresh.report.results.is_empty());
        fresh.pending.clear();
        let cancelled = attach(&mut fresh);
        cancelled.send(Event::Cancelled).unwrap();
        fresh.poll(&ctx);
        assert!(fresh.page == Page::Results);
        assert!(fresh.report.results.is_empty());
        fresh.open_latest();
        assert_eq!(fresh.report.results.len(), 2);
        assert_eq!(Report::read(&path).unwrap().results.len(), 2);
    }

    #[test]
    fn restored_results_do_not_override_imports_or_new_jobs() {
        let ctx = egui::Context::default();
        let mut app = test_app();
        let mut local = Report::new(hardware::Hardware::default());
        local.results.push(measurement());
        let mut external = local.clone();
        external.hardware.cpu = "Imported device".into();
        app.tx
            .send(Message::Opened(Box::new(external), false))
            .unwrap();
        app.tx
            .send(Message::Restored(Box::new(local.clone())))
            .unwrap();
        app.poll(&ctx);
        assert!(app.viewing_imported);
        assert_eq!(app.report.hardware.cpu, "Imported device");
        app.open_latest();
        assert!(app.restored && !app.viewing_imported);
        app.request_run(app.jobs(vec![Test::MemoryRead]));
        app.pending.clear();
        app.tx.send(Message::Restored(Box::new(local))).unwrap();
        app.poll(&ctx);
        assert!(!app.restored && app.report.results.is_empty());
    }

    #[test]
    fn live_and_completed_screens_render_with_one_sample() {
        let ctx = egui::Context::default();
        let mut app = test_app();
        let tx = attach(&mut app);
        let mut m = measurement();
        m.samples.truncate(1);
        tx.send(Event::Sample(m.samples[0].clone())).unwrap();
        for live in [true, false] {
            if !live {
                tx.send(Event::Complete(Box::new(m.clone()))).unwrap();
            }
            app.poll(&ctx);
            assert_eq!(app.busy(), live);
            for (w, h) in [(430., 390.), (820., 600.), (1280., 800.)] {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| app.shell(ui));
                output.textures_delta.clear();
                let labels = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) => Some(t.galley.text()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if live {
                    assert!(labels.contains(&"LIVE") && labels.contains(&"Stop   Esc"));
                    assert!(
                        !labels.contains(&"Overview") && !labels.contains(&"Run all benchmarks")
                    );
                } else {
                    assert!(labels.contains(&"Results") && labels.contains(&"Average"));
                    assert!(!labels.contains(&"Stop   Esc"));
                }
            }
        }
    }

    #[test]
    fn recovery_counts_use_singular_only_for_one() {
        for (n, workspace, directory, lease, entry) in [
            (0, "workspaces", "directories", "leases", "entries"),
            (1, "workspace", "directory", "lease", "entry"),
            (2, "workspaces", "directories", "leases", "entries"),
        ] {
            let summary = recovery::RecoverySummary {
                removed: n,
                active: n,
                rejected: n,
            };
            let tail = format!(" Left {n} unverifiable {entry} untouched.");
            assert_eq!(
                recovery_notice(&summary, false),
                format!(
                    "Recovered {n} abandoned {workspace}.{}",
                    if n == 0 { "" } else { &tail }
                )
            );
            assert_eq!(
                recovery_notice(&summary, true),
                format!("Recovered {n} abandoned {directory}. {n} active {lease}.{tail}")
            );
        }
    }

    #[test]
    fn curve_hint_stays_inside_data_area_at_every_corner() {
        let ctx = egui::Context::default();
        let frame = egui::Rect::from_min_size(egui::pos2(44., 32.), egui::vec2(176., 100.));
        for pointer in [
            frame.left_top(),
            frame.right_top(),
            frame.left_bottom(),
            frame.right_bottom(),
        ] {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                paint_curve_hint(
                    ui,
                    frame,
                    pointer,
                    "Temperature °C: 58.0 °C at 0.750 Elapsed seconds".into(),
                );
            });
            output.textures_delta.clear();
            let hint = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text().contains("58.0 °C") => {
                        let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                        assert!(frame.contains_rect(shape.clip_rect));
                        assert!(shape.clip_rect.contains_rect(rect));
                        Some(rect)
                    }
                    _ => None,
                })
                .expect("visible hover text");
            assert_ne!(
                hint.center().y < frame.center().y,
                pointer.y < frame.center().y
            );
        }
    }

    #[test]
    fn results_render_numeric_ticks_on_both_vertical_axes() {
        for zoom in [1., 2.] {
            for (width, height) in [(970., 680.), (1045., 805.), (820., 600.)] {
                let ctx = egui::Context::default();
                let mut style = (*ctx.global_style()).clone();
                theme(&mut style);
                ctx.set_global_style(style);
                let scale = 1.25 * zoom;
                ctx.set_pixels_per_point(scale);
                let size = egui::vec2(width, height) / scale;
                for peak in [6.03, 73.4, 505., 3120.] {
                    let mut samples = measurement().samples;
                    for (i, sample) in samples.iter_mut().enumerate() {
                        sample.value = peak * (0.9 + i as f64 / 70.);
                        sample.temperature_c = Some(57. + (i % 2) as f32);
                    }
                    let mut ticks = [Vec::new(), Vec::new()];
                    // Let egui measure the axis widths before checking the painted text.
                    for _ in 0..3 {
                        let input = egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            ..Default::default()
                        };
                        let mut output = ctx.run_ui(input, |ui| {
                            curve(
                                ui,
                                &samples,
                                "MB/s",
                                0,
                                None,
                                true,
                                "result_curve",
                                &[],
                                false,
                                false,
                            );
                        });
                        output.textures_delta.clear();
                        ticks = [Vec::new(), Vec::new()];
                        for shape in output.shapes {
                            if let egui::Shape::Text(t) = shape.shape {
                                let text = t.galley.text();
                                let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                                if text.parse::<f64>().is_ok()
                                    && shape.clip_rect.contains_rect(rect)
                                {
                                    if rect.center().x < size.x * 0.25 && text != "0" {
                                        ticks[0].push(text.to_owned());
                                    } else if rect.center().x > size.x * 0.75 && text.contains('.')
                                    {
                                        ticks[1].push(text.to_owned());
                                    }
                                }
                            }
                        }
                    }
                    assert!(
                        ticks.iter().all(|axis| axis.len() >= 2),
                        "{size:?} peak {peak} ticks {ticks:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn compact_results_keep_export_on_one_line() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        let mut result = measurement();
        for sample in &mut result.samples {
            sample.temperature_c = Some(58.);
        }
        app.report.results.push(result);
        app.page = Page::Results;
        app.show_temperature = true;
        let ctx = egui::Context::default();
        let mut style = (*ctx.global_style()).clone();
        theme(&mut style);
        ctx.set_global_style(style);
        // Physical client area after OS DPI and the application's 200% zoom.
        for (width, height) in [
            (300., 210.),
            (328., 240.),
            (388., 272.),
            (418., 322.),
            (495., 390.),
        ] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, height),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.shell(ui));
            output.textures_delta.clear();
            let export = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == "Export" => Some(t),
                    _ => None,
                })
                .expect("Export visible in compact results");
            assert_eq!(export.galley.rows.len(), 1);
            assert!(export.pos.x + export.galley.size().x <= width - 10.);
            assert!(export.pos.y + export.galley.size().y <= height);
        }
    }

    #[test]
    fn screens_render_without_sensors() {
        let (tx, rx) = mpsc::channel();
        let mut app = App::state(Preferences::default(), tx, rx);
        app.discovering = false;
        app.report.results.push(measurement());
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
