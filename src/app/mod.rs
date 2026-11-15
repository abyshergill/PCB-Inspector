//! egui application shell: tabs, background-job plumbing and dialogs.

mod hardware;
mod inspection;
mod live;
mod paths;
pub mod theme;
mod training;

use crate::camera::{CameraHandle, CaptureKind, CaptureResponse};
use crate::config;
use crate::engine::InspectionEngine;
use crate::image_utils::is_image_file;
use crate::logger::InspectionLogger;
use crate::naming::{CodeScanner, OutputFileNamer};
use crate::net::{self, InboundEvent, InboundListener, OutboundEvent, OutboundTrigger, Protocol};
use crate::settings::AppSettings;
use crate::template_manager::MasterTemplateManager;
use crate::worker::{self, JobInput, WorkerMessage};
use eframe::egui;
use image::RgbImage;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SPLASH_MIN: Duration = Duration::from_millis(1500);
const SPLASH_PNG: &[u8] = include_bytes!("../../assets/splash.png");

/// Network settings gathered from the Hardware Sync tab.
#[derive(Debug, Clone)]
pub struct NetCfg {
    pub host: String,
    pub port: u16,
    pub protocol: Protocol,
    pub interval_ms: u64,
}

/// Requests raised by a tab and executed by [`PcbApp`].
pub enum Action {
    SelectTemplate(String),
    RefreshTemplates,
    TemplateSaved(String),
    StartLogging,
    StopLogging,
    StartPreview,
    StopPreview,
    ManualCapture,
    StartAuto(u64),
    StopAuto,
    ApplyOutputPaths(PathBuf, PathBuf),
    ApplyGoldenDir(PathBuf),
    ApplyLoggingPath(PathBuf),
    ApplyTesseract(String),
    UploadGolden(PathBuf),
    StartOutbound(NetCfg),
    StopOutbound,
    TestTrigger(NetCfg),
    StartInbound(NetCfg),
    StopInbound,
    SelfTestInbound(NetCfg),
    BatchImage(PathBuf),
    BatchFolder(PathBuf),
}

pub struct Notice {
    pub title: String,
    pub message: String,
}

/// What every tab gets to read/write while drawing.
pub struct Ctx<'a> {
    pub egui: &'a egui::Context,
    pub settings: &'a AppSettings,
    pub templates: &'a MasterTemplateManager,
    pub scanner: &'a CodeScanner,
    pub notices: &'a mut Vec<Notice>,
    pub actions: &'a mut Vec<Action>,
}

impl Ctx<'_> {
    pub fn notice(&mut self, title: &str, message: impl Into<String>) {
        self.notices.push(Notice { title: title.into(), message: message.into() });
    }
}

pub fn color_image(img: &RgbImage) -> egui::ColorImage {
    egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw())
}

/// A texture that is replaced whenever a new image arrives.
#[derive(Default)]
pub struct TexSlot(pub Option<egui::TextureHandle>);

impl TexSlot {
    pub fn set(&mut self, ctx: &egui::Context, name: &str, img: &RgbImage) {
        self.0 = Some(ctx.load_texture(name, color_image(img), egui::TextureOptions::LINEAR));
    }
}

/// Draws a texture scaled (aspect preserved) into at most `max`.
pub fn show_fit(ui: &mut egui::Ui, tex: &egui::TextureHandle, max: egui::Vec2) {
    let size = tex.size_vec2();
    let scale = (max.x / size.x).min(max.y / size.y).max(0.01);
    ui.add(egui::Image::new((tex.id(), size)).fit_to_exact_size(size * scale));
}

enum Job {
    Image(RgbImage),
    File(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Training,
    Inspection,
    Live,
    Paths,
    Hardware,
}

pub struct PcbApp {
    settings: AppSettings,
    templates: MasterTemplateManager,
    scanner: Arc<CodeScanner>,
    namer: Arc<OutputFileNamer>,
    logger: InspectionLogger,
    engine: Option<Arc<InspectionEngine>>,
    active_template: Option<String>,

    camera: Option<CameraHandle>,
    outbound: Option<OutboundTrigger>,
    inbound: Option<InboundListener>,

    worker_tx: Sender<WorkerMessage>,
    worker_rx: Receiver<WorkerMessage>,
    queue: VecDeque<Job>,
    running: usize,
    max_parallel: usize,
    /// queued + running + capture requests in flight
    pending: usize,
    dropped_triggers: usize,

    preview_running: bool,
    preview_in_flight: bool,
    last_preview: Instant,
    auto_interval: Option<Duration>,
    last_auto: Instant,

    tab: Tab,
    training: training::TrainingState,
    inspection: inspection::InspectionState,
    live: live::LiveState,
    paths: paths::PathsState,
    hardware: hardware::HardwareState,

    notices: Vec<Notice>,
    last_error_box: Option<Instant>,
    status: Option<(String, Instant)>,
    started: Instant,
    splash: TexSlot,
    logo: Option<egui::TextureHandle>,
    show_about: bool,
}

impl PcbApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> anyhow::Result<Self> {
        let settings = AppSettings::default();
        let templates = MasterTemplateManager::new(None)?;
        let scanner = Arc::new(CodeScanner::new(Some(&settings.tesseract_path)));
        let namer = Arc::new(OutputFileNamer::new(&settings.pass_dir, &settings.fail_dir, scanner.clone())?);
        let (worker_tx, worker_rx) = channel();
        theme::apply(&cc.egui_ctx);
        let logo = crate::assets::render_svg(crate::assets::ICON_SVG, 96).map(|px| {
            cc.egui_ctx.load_texture(
                "logo",
                egui::ColorImage::from_rgba_premultiplied([96, 96], &px),
                egui::TextureOptions::LINEAR,
            )
        });
        let mut splash = TexSlot::default();
        if let Ok(img) = image::load_from_memory(SPLASH_PNG) {
            splash.set(&cc.egui_ctx, "splash", &img.to_rgb8());
        }
        let mut app = Self {
            logger: InspectionLogger::new(&settings.logging_dir),
            paths: paths::PathsState::new(&settings),
            training: training::TrainingState::default(),
            inspection: inspection::InspectionState::default(),
            live: live::LiveState::default(),
            hardware: hardware::HardwareState::default(),
            settings,
            templates,
            scanner,
            namer,
            engine: None,
            active_template: None,
            camera: None,
            outbound: None,
            inbound: None,
            worker_tx,
            worker_rx,
            queue: VecDeque::new(),
            running: 0,
            max_parallel: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 8),
            pending: 0,
            dropped_triggers: 0,
            preview_running: false,
            preview_in_flight: false,
            last_preview: Instant::now(),
            auto_interval: None,
            last_auto: Instant::now(),
            tab: Tab::Training,
            notices: vec![],
            last_error_box: None,
            status: None,
            started: Instant::now(),
            splash,
            logo,
            show_about: false,
        };
        app.refresh_template_list();
        Ok(app)
    }

    // ------------------------------------------------------------ helpers
    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    fn notice(&mut self, title: &str, msg: impl Into<String>) {
        self.notices.push(Notice { title: title.into(), message: msg.into() });
    }

    /// At most one error dialog every few seconds: a burst of failing
    /// inspections would otherwise open a stack of dialogs.
    fn error_throttled(&mut self, title: &str, msg: String) {
        self.set_status(format!("{title}: {msg}"));
        let due = self.last_error_box.map(|t| t.elapsed() > Duration::from_secs(5)).unwrap_or(true);
        if due {
            self.last_error_box = Some(Instant::now());
            self.notice(title, msg);
        }
    }

    fn refresh_template_list(&mut self) {
        let names = self.templates.list_templates();
        self.inspection.set_templates(names, self.active_template.clone());
        self.training.set_known_templates(self.templates.list_templates());
    }

    fn select_template(&mut self, name: &str) -> bool {
        match self
            .templates
            .load(name)
            .and_then(|t| InspectionEngine::new(t, self.scanner.clone()))
        {
            Ok(engine) => {
                self.engine = Some(Arc::new(engine));
                self.active_template = Some(name.to_string());
                self.refresh_template_list();
                true
            }
            Err(e) => {
                self.engine = None;
                self.active_template = None;
                self.notice("Template Error", format!("Could not load Master Template '{name}':\n{e:#}"));
                false
            }
        }
    }

    fn ensure_engine(&mut self) -> bool {
        if self.engine.is_some() {
            return true;
        }
        let name = self.inspection.selected_template().or_else(|| self.templates.latest_template());
        match name {
            Some(n) => self.select_template(&n),
            None => {
                self.notice("No Master Template", "Register a Master Template in the Training tab first.");
                false
            }
        }
    }

    fn ensure_camera(&mut self) -> bool {
        if self.camera.is_some() {
            return true;
        }
        match CameraHandle::open_default(config::CAMERA_DEVICE_INDEX) {
            Ok(c) => {
                self.camera = Some(c);
                true
            }
            Err(e) => {
                self.notice("Camera Error", e.to_string());
                false
            }
        }
    }

    // ------------------------------------------------------ job pipeline
    fn submit(&mut self, job: Job) {
        self.pending += 1;
        self.queue.push_back(job);
    }

    fn pump_jobs(&mut self, ctx: &egui::Context) {
        while self.running < self.max_parallel {
            let Some(job) = self.queue.pop_front() else { break };
            let (Some(engine), namer) = (self.engine.clone(), self.namer.clone()) else {
                self.pending = self.pending.saturating_sub(1);
                continue;
            };
            let input = match job {
                Job::Image(i) => JobInput::Image(i),
                Job::File(p) => JobInput::File(p),
            };
            self.running += 1;
            let c = ctx.clone();
            worker::spawn_inspection(engine, namer, input, self.worker_tx.clone(), move || c.request_repaint());
        }
    }

    /// Requests a camera frame for inspection. Live triggers are dropped
    /// while too many inspections are pending. Returns false when the
    /// pipeline cannot run at all, so timer-driven callers can stop.
    fn capture_and_inspect(&mut self, live: bool) -> bool {
        if live && self.pending >= config::MAX_PENDING_LIVE_INSPECTIONS {
            self.dropped_triggers += 1;
            self.set_status(format!("Inspection busy — skipped {} trigger(s) so far", self.dropped_triggers));
            return true;
        }
        if !self.ensure_engine() || !self.ensure_camera() {
            return false;
        }
        self.pending += 1;
        self.camera.as_ref().unwrap().request(CaptureKind::Inspect { live });
        true
    }

    fn handle_worker_messages(&mut self) {
        while let Ok(msg) = self.worker_rx.try_recv() {
            match msg {
                WorkerMessage::Finished(result, path) => {
                    self.inspection.show_result(&result);
                    self.set_status(format!("Saved {}", path.display()));
                    if self.logger.is_active() {
                        if let Err(e) = self.logger.log(&result, &path) {
                            self.error_throttled("Logging Error", e.to_string());
                        }
                    }
                }
                WorkerMessage::Error(e) => self.error_throttled("Inspection Error", e),
                WorkerMessage::Done => {
                    self.running = self.running.saturating_sub(1);
                    self.pending = self.pending.saturating_sub(1);
                }
            }
        }
    }

    fn handle_camera_responses(&mut self, ctx: &egui::Context) {
        let Some(cam) = &self.camera else { return };
        let responses: Vec<CaptureResponse> = cam.responses.try_iter().collect();
        for r in responses {
            match (r.kind, r.frame) {
                (CaptureKind::Preview, frame) => {
                    self.preview_in_flight = false;
                    match frame {
                        Ok(f) => self.live.set_frame(ctx, &f),
                        Err(e) => self.set_status(format!("Preview capture failed: {e}")),
                    }
                }
                (CaptureKind::Inspect { .. }, Ok(frame)) => self.submit_captured(frame),
                (CaptureKind::Inspect { .. }, Err(e)) => {
                    self.pending = self.pending.saturating_sub(1);
                    self.set_status(format!("Capture failed: {e}"));
                }
            }
        }
    }

    /// A captured frame was already counted in `pending` when requested.
    fn submit_captured(&mut self, frame: RgbImage) {
        self.queue.push_back(Job::Image(frame));
    }

    fn handle_network_events(&mut self) {
        let mut out_events = Vec::new();
        if let Some(o) = &self.outbound {
            out_events.extend(o.events.try_iter());
        }
        let mut fire_outbound = 0;
        for e in out_events {
            let now = chrono::Local::now().format("%H:%M:%S");
            match e {
                OutboundEvent::Sent => {
                    self.hardware.out_status = format!("Status: Last trigger sent at {now}");
                    fire_outbound += 1;
                }
                OutboundEvent::Failed(m) => {
                    self.hardware.out_status = format!("Status: Send failed at {now} - {m}");
                }
            }
        }
        for _ in 0..fire_outbound {
            if !self.capture_and_inspect(true) {
                self.stop_outbound();
                break;
            }
        }

        let mut in_events = Vec::new();
        if let Some(i) = &self.inbound {
            in_events.extend(i.events.try_iter());
        }
        let mut fire_inbound = 0;
        for e in in_events {
            match e {
                InboundEvent::Listening(a) => {
                    let proto = self.hardware.in_protocol.label();
                    self.hardware.in_status = format!("Status: Listening on {a} ({proto})");
                }
                InboundEvent::Trigger(_) => {
                    self.hardware.in_status =
                        format!("Status: Signal received at {}", chrono::Local::now().format("%H:%M:%S"));
                    fire_inbound += 1;
                }
                InboundEvent::Error(m) => {
                    self.notice("Listener Error", m.clone());
                    self.hardware.in_status = format!("Status: Error - {m}");
                    self.inbound = None;
                }
            }
        }
        for _ in 0..fire_inbound {
            if !self.capture_and_inspect(true) {
                self.stop_inbound();
                break;
            }
        }
    }

    fn stop_outbound(&mut self) {
        if let Some(mut o) = self.outbound.take() {
            o.stop();
            self.hardware.out_status = "Status: Stopped".into();
        }
    }

    fn stop_inbound(&mut self) {
        if let Some(mut i) = self.inbound.take() {
            i.stop();
            self.hardware.in_status = "Status: Not Listening".into();
        }
    }

    fn tick_timers(&mut self) {
        if self.preview_running && !self.preview_in_flight && self.last_preview.elapsed() >= config::LIVE_PREVIEW_INTERVAL {
            if let Some(c) = &self.camera {
                self.preview_in_flight = true;
                self.last_preview = Instant::now();
                c.request(CaptureKind::Preview);
            }
        }
        if let Some(iv) = self.auto_interval {
            if self.last_auto.elapsed() >= iv {
                self.last_auto = Instant::now();
                if !self.capture_and_inspect(true) {
                    self.auto_interval = None;
                    self.live.auto_running = false;
                }
            }
        }
    }

    // ----------------------------------------------------------- actions
    fn run_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::SelectTemplate(n) => {
                self.select_template(&n);
            }
            Action::RefreshTemplates => self.refresh_template_list(),
            Action::TemplateSaved(n) => {
                // A re-trained template must replace any cached engine.
                self.select_template(&n);
                self.refresh_template_list();
            }
            Action::StartLogging => match self.logger.start() {
                Ok(p) => self.inspection.set_logging(Some(p.display().to_string())),
                Err(e) => self.notice("Logging Error", format!("Could not start logging:\n{e:#}")),
            },
            Action::StopLogging => {
                self.logger.stop();
                self.inspection.set_logging(None);
            }
            Action::StartPreview => {
                if self.ensure_camera() {
                    self.preview_running = true;
                    self.live.preview_running = true;
                }
            }
            Action::StopPreview => {
                self.preview_running = false;
                self.live.preview_running = false;
            }
            Action::ManualCapture => {
                self.capture_and_inspect(false);
            }
            Action::StartAuto(ms) => {
                // Checked up front: otherwise a missing template would raise a dialog every tick.
                if self.ensure_engine() && self.ensure_camera() {
                    self.auto_interval = Some(Duration::from_millis(ms));
                    self.last_auto = Instant::now();
                    self.live.auto_running = true;
                }
            }
            Action::StopAuto => {
                self.auto_interval = None;
                self.live.auto_running = false;
            }
            Action::ApplyOutputPaths(pass, fail) => {
                match OutputFileNamer::new(&pass, &fail, self.scanner.clone()) {
                    Ok(n) => {
                        self.namer = Arc::new(n);
                        self.settings.pass_dir = pass;
                        self.settings.fail_dir = fail;
                        self.notice("Paths Updated", "Pass/Fail output folders updated.");
                    }
                    Err(e) => self.notice("Invalid Output Folder", format!("Could not use these folders:\n{e}")),
                }
            }
            Action::ApplyGoldenDir(d) => {
                if let Err(e) = std::fs::create_dir_all(&d) {
                    self.notice("Invalid Folder", e.to_string());
                } else {
                    self.settings.golden_image_dir = d;
                    self.notice("Paths Updated", "Golden Image folder updated.");
                }
            }
            Action::ApplyLoggingPath(d) => {
                if self.logger.is_active() {
                    self.notice(
                        "Logging Active",
                        "Logging is active — the new folder will be used the next time logging starts.",
                    );
                }
                self.logger.set_logging_dir(&d);
                self.settings.logging_dir = d;
            }
            Action::ApplyTesseract(p) => {
                self.scanner.set_tesseract_path(Some(&p));
                self.settings.tesseract_path = p;
            }
            Action::UploadGolden(p) => {
                self.tab = Tab::Training;
                self.training.load_uploaded_golden_image(&p, ctx, &mut self.notices);
            }
            Action::StartOutbound(cfg) => {
                self.stop_outbound();
                if !self.ensure_engine() || !self.ensure_camera() {
                    return;
                }
                match OutboundTrigger::start(&cfg.host, cfg.port, cfg.protocol, cfg.interval_ms, config::NETWORK_CONNECT_TIMEOUT)
                {
                    Ok(o) => {
                        self.outbound = Some(o);
                        self.hardware.out_status = "Status: Running".into();
                    }
                    Err(e) => {
                        self.notice(
                            "Outbound Trigger",
                            format!("Could not connect to {}:{} ({}):\n{e}", cfg.host, cfg.port, cfg.protocol.label()),
                        );
                        self.hardware.out_status = "Status: Connection failed".into();
                    }
                }
            }
            Action::StopOutbound => self.stop_outbound(),
            Action::TestTrigger(cfg) => {
                match net::send_once(&cfg.host, cfg.port, cfg.protocol, config::NETWORK_CONNECT_TIMEOUT) {
                    Ok(()) => {
                        self.hardware.out_status =
                            format!("Status: Test trigger sent at {}", chrono::Local::now().format("%H:%M:%S"))
                    }
                    Err(e) => {
                        self.notice("Test Trigger Failed", e.to_string());
                        self.hardware.out_status = "Status: Test trigger failed".into();
                    }
                }
            }
            Action::StartInbound(cfg) => {
                self.stop_inbound();
                match InboundListener::start(&cfg.host, cfg.port, cfg.protocol) {
                    Ok(l) => {
                        self.inbound = Some(l);
                        self.hardware.in_status = "Status: Starting listener...".into();
                    }
                    Err(e) => {
                        self.notice("Listener Error", e.to_string());
                        self.hardware.in_status = format!("Status: Error - {e}");
                    }
                }
            }
            Action::StopInbound => self.stop_inbound(),
            Action::SelfTestInbound(cfg) => {
                if self.inbound.is_none() {
                    self.notice("Not Listening", "Press Listen first, then send the simulated signal.");
                    return;
                }
                let host = match cfg.host.trim() {
                    "" | "0.0.0.0" => "127.0.0.1".to_string(),
                    h => h.to_string(),
                };
                if let Err(e) = net::send_once(&host, cfg.port, cfg.protocol, config::NETWORK_CONNECT_TIMEOUT) {
                    self.notice("Self-Test Failed", e.to_string());
                }
            }
            Action::BatchImage(p) => {
                if self.ensure_engine() {
                    if crate::image_utils::read_image(&p).is_none() {
                        self.notice("Invalid Image", format!("Could not read {}", p.display()));
                    } else {
                        self.submit(Job::File(p));
                    }
                }
            }
            Action::BatchFolder(dir) => {
                if !self.ensure_engine() {
                    return;
                }
                let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
                    Ok(rd) => rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_image_file(p)).collect(),
                    Err(e) => {
                        self.notice("Invalid Folder", e.to_string());
                        return;
                    }
                };
                files.sort();
                let n = files.len();
                for f in files {
                    self.submit(Job::File(f));
                }
                let msg = if n == 0 {
                    format!("No images ({}) found in {}.", config::IMAGE_EXTENSIONS.join(", "), dir.display())
                } else {
                    format!("Queued {n} image(s) from {} for inspection.", dir.display())
                };
                self.notice("Batch Testing", msg);
            }
        }
    }

    fn show_about_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_about;
        egui::Window::new("About")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(l) = &self.logo {
                        ui.add(egui::Image::new((l.id(), egui::vec2(72.0, 72.0))));
                    }
                    ui.label(egui::RichText::new(crate::about::APP_NAME).size(22.0).strong().color(egui::Color32::WHITE));
                    ui.label(theme::muted(&format!("Version {}", crate::about::VERSION)));
                    ui.add_space(8.0);
                    ui.label("Automated Visual Inspection Platform");
                    ui.add_space(8.0);
                    ui.label(theme::muted("Created by"));
                    ui.label(egui::RichText::new(crate::about::CREATOR).size(18.0).strong());
                    ui.hyperlink(crate::about::CREATOR_URL);
                });
            });
        self.show_about = open;
    }

    fn show_notices(&mut self, ctx: &egui::Context) {
        if self.notices.is_empty() {
            return;
        }
        let mut close = false;
        let n = &self.notices[0];
        egui::Window::new(&n.title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(&n.message);
                ui.add_space(8.0);
                if ui.button("OK").clicked() || ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                    close = true;
                }
            });
        if close {
            self.notices.remove(0);
        }
    }
}

impl eframe::App for PcbApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.started.elapsed() < SPLASH_MIN {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    if let Some(t) = &self.splash.0 {
                        show_fit(ui, t, ui.available_size());
                    } else {
                        ui.heading("PCB Inspector");
                    }
                });
                let r = ui.max_rect();
                ui.painter().text(
                    r.center_bottom() - egui::vec2(0.0, 14.0),
                    egui::Align2::CENTER_BOTTOM,
                    format!("Created by {}  ·  {}", crate::about::CREATOR, crate::about::CREATOR_URL),
                    egui::FontId::proportional(14.0),
                    theme::MUTED,
                );
            });
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }

        self.handle_worker_messages();
        self.handle_camera_responses(ctx);
        self.handle_network_events();
        self.tick_timers();
        self.pump_jobs(ctx);

        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 8)).stroke(egui::Stroke::new(1.0_f32, theme::BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(l) = &self.logo {
                        ui.add(egui::Image::new((l.id(), egui::vec2(36.0, 36.0))));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(egui::RichText::new("PCB Inspector").size(16.0).strong().color(egui::Color32::WHITE));
                        ui.label(theme::muted("Automated Visual Inspection"));
                    });
                    ui.add_space(24.0);
                    for (tab, label) in [
                        (Tab::Training, "Training"),
                        (Tab::Inspection, "Live Inspection"),
                        (Tab::Live, "Live Capture"),
                        (Tab::Paths, "I/O Paths"),
                        (Tab::Hardware, "Hardware Sync"),
                    ] {
                        let on = self.tab == tab;
                        let text = egui::RichText::new(label)
                            .size(14.0)
                            .color(if on { egui::Color32::WHITE } else { theme::MUTED });
                        let r = ui.add(
                            egui::Button::new(text)
                                .fill(egui::Color32::TRANSPARENT)
                                .stroke(egui::Stroke::NONE)
                                .min_size(egui::vec2(0.0, 34.0)),
                        );
                        if on {
                            let y = r.rect.bottom() + 6.0;
                            ui.painter().line_segment(
                                [egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)],
                                egui::Stroke::new(2.0_f32, theme::ACCENT),
                            );
                        }
                        if r.clicked() {
                            self.tab = tab;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("About").clicked() {
                            self.show_about = true;
                        }
                    });
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 6)).stroke(egui::Stroke::new(1.0_f32, theme::BORDER)))
            .show(ctx, |ui| {
                let text = match &self.status {
                    Some((m, t)) if t.elapsed() < Duration::from_secs(8) => m.as_str(),
                    _ => "Ready",
                };
                ui.horizontal(|ui| {
                    ui.label(theme::muted(text));
                    if self.pending > 0 {
                        ui.separator();
                        ui.spinner();
                        ui.label(format!("{} inspection(s) pending", self.pending));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.hyperlink_to(
                            egui::RichText::new(format!("Created by {}", crate::about::CREATOR)).size(13.0),
                            crate::about::CREATOR_URL,
                        );
                    });
                });
            });

        let mut actions = Vec::new();
        let mut notices = std::mem::take(&mut self.notices);
        {
            let mut cx = Ctx {
                egui: ctx,
                settings: &self.settings,
                templates: &self.templates,
                scanner: &self.scanner,
                notices: &mut notices,
                actions: &mut actions,
            };
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(14)))
                .show(ctx, |ui| match self.tab {
                Tab::Training => self.training.ui(ui, &mut cx),
                Tab::Inspection => self.inspection.ui(ui, &mut cx),
                Tab::Live => self.live.ui(ui, &mut cx),
                Tab::Paths => self.paths.ui(ui, &mut cx),
                Tab::Hardware => self.hardware.ui(ui, &mut cx),
            });
        }
        self.notices = notices;
        for a in actions {
            self.run_action(ctx, a);
        }
        self.show_about_window(ctx);
        self.show_notices(ctx);
        // Keep polling background channels and timers.
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_outbound();
        self.stop_inbound();
        self.logger.stop();
        self.camera = None;
    }
}

/// Window icon rasterized from the embedded SVG.
pub fn window_icon() -> Option<egui::IconData> {
    let rgba = crate::assets::render_svg_straight(crate::assets::ICON_SVG, 256)?;
    Some(egui::IconData { width: 256, height: 256, rgba })
}

pub fn run() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1400.0, 900.0]).with_title("PCB Inspector");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    eframe::run_native(
        "PCB Inspector",
        eframe::NativeOptions { viewport, ..Default::default() },
        Box::new(|cc| {
            let app = PcbApp::new(cc).map_err(|e| format!("startup failed: {e:#}"))?;
            Ok(Box::new(app))
        }),
    )
}
