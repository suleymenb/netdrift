//! The eframe app: owns the data, runs background jobs, applies actions,
//! handles the keyboard and persistence, and lays out the shell.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{anyhow, Result};
use eframe::egui::{self, Event, Key, Modifiers, ThemePreference};

use super::history::{self, History, HistoryRun};
use super::jobs::{self, Job, JobKind, JobMsg};
use super::model::{self, now_ms, RunData};
use super::state::{
    Action, DeviceTab, DiffLayout, ExportKind, ImportForm, ImportSave, Persisted, ThemePref,
    ToastKind, UiState, View,
};
use super::theme::{self, Palette};
use super::{export, settings_io, views, widgets, GuiOptions};
use crate::engine::{Mode, RunOptions};
use crate::inventory::Device;
use crate::workspace::{self, Workspace};

const STORAGE_KEY: &str = "netdrift.ui";

/// A problem loading the inventory or the compliance rules.
#[derive(Debug, Clone)]
pub struct LoadError {
    pub message: String,
    /// `file:line` when the message names one.
    pub location: Option<String>,
}

impl LoadError {
    fn from_message(message: String) -> Self {
        // TOML errors say "TOML parse error at line 5, column 3"; our own
        // errors start with the file name.
        let line = message
            .split("line ")
            .nth(1)
            .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|d| d.parse::<usize>().ok());
        let file = message
            .split_whitespace()
            .find(|w| w.ends_with(".toml") || w.ends_with(".toml:") || w.ends_with(".toml'"))
            .map(|w| {
                w.trim_matches(|c: char| c == ':' || c == '\'' || c == '"')
                    .to_string()
            });
        let location = match (file, line) {
            (Some(f), Some(l)) => Some(format!("{f}:{l}")),
            (Some(f), None) => Some(f),
            (None, Some(l)) => Some(format!("line {l}")),
            (None, None) => None,
        };
        LoadError { message, location }
    }
}

/// Results of background imports.
pub enum ImportMsg {
    #[allow(clippy::type_complexity)]
    Preview(
        Box<(
            crate::import::SourceConfig,
            Result<crate::import::ImportReport, String>,
        )>,
    ),
    /// (files written, device count), open the new inventory?
    Saved(Result<(Vec<PathBuf>, usize), String>, bool),
}

/// Metadata of the running job, readable by views.
#[derive(Debug, Clone, Copy)]
pub struct JobInfo {
    pub kind: JobKind,
    pub started: Instant,
    pub total: usize,
}

/// Everything views read (never written while drawing).
pub struct AppData {
    pub ws: Option<Arc<Workspace>>,
    pub load_error: Option<LoadError>,
    pub run: RunData,
    pub history: History,
    pub job: Option<JobInfo>,
    pub now_ms: u64,
    pub screenshot: bool,
    /// Import dialog: the last preview (for which settings) and whether one runs.
    pub import_preview: Option<(
        crate::import::SourceConfig,
        Result<crate::import::ImportReport, String>,
    )>,
    pub import_busy: bool,
    /// Full secret checks per device (from "Check secrets"); empty until run.
    pub secret_checks: std::collections::HashMap<String, Vec<crate::logins::FieldStatus>>,
    pub secrets_checking: bool,
}

impl AppData {
    pub fn devices(&self) -> &[Device] {
        self.ws
            .as_deref()
            .map(|ws| ws.inventory.devices.as_slice())
            .unwrap_or(&[])
    }

    pub fn device(&self, name: &str) -> Option<&Device> {
        self.devices().iter().find(|d| d.name == name)
    }

    /// Folder relative import paths are resolved against: the inventory's
    /// folder, or the current folder for in-memory test data.
    pub fn import_base(&self) -> PathBuf {
        self.ws
            .as_deref()
            .and_then(|ws| ws.store.base_dir().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// The inventory file on disk (`None` for in-memory test data).
    pub fn inventory_path(&self) -> Option<PathBuf> {
        let ws = self.ws.as_deref()?;
        let base = ws.store.base_dir()?;
        let name = Path::new(&ws.inventory_label).file_name()?;
        Some(base.join(name))
    }

    /// The same check from a terminal.
    pub fn cli_command(
        &self,
        mode: Mode,
        edit: &super::state::SettingsEdit,
        device: Option<&str>,
    ) -> String {
        let mut cmd = String::from("netdrift check");
        if mode == Mode::Mock {
            cmd.push_str(" --mock");
        }
        if let Some(ws) = self.ws.as_deref() {
            if !ws.store.is_embedded() {
                let label = &ws.inventory_label;
                if label.contains(' ') {
                    cmd.push_str(&format!(" -i '{label}'"));
                } else {
                    cmd.push_str(&format!(" -i {label}"));
                }
            }
        }
        if let Some(n) = edit.concurrency {
            cmd.push_str(&format!(" -j {n}"));
        }
        if let Some(n) = edit.timeout_secs {
            cmd.push_str(&format!(" -t {n}"));
        }
        if let Some(n) = edit.context_lines {
            cmd.push_str(&format!(" -U {n}"));
        }
        if let Some(d) = device {
            cmd.push_str(&format!(" -d {d}"));
        }
        cmd
    }
}

/// Screenshot mode: what to show and when to capture.
struct Shot {
    path: PathBuf,
    started: std::time::Instant,
    frames: u32,
    idle_frames: u32,
    requested: bool,
    view: Option<String>,
    scroll_test: bool,
    frame_stats: bool,
    frame_times: Vec<f32>,
    applied_view: bool,
}

pub struct App {
    rt: tokio::runtime::Runtime,
    inventory_arg: Option<PathBuf>,
    compliance_arg: Option<PathBuf>,
    data: AppData,
    ui: UiState,
    job: Option<Job>,
    import_rx: Option<std::sync::mpsc::Receiver<ImportMsg>>,
    secret_rx: Option<
        std::sync::mpsc::Receiver<
            std::collections::HashMap<String, Vec<crate::logins::FieldStatus>>,
        >,
    >,
    shot: Option<Shot>,
    shot_error: Arc<Mutex<Option<String>>>,
    applied_theme: Option<ThemePref>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        opts: GuiOptions,
        shot_error: Arc<Mutex<Option<String>>>,
    ) -> Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| anyhow!("could not start the async runtime: {e}"))?;
        let screenshot = opts.screenshot.is_some();
        let env = |k: &str| {
            if screenshot {
                std::env::var(k).ok()
            } else {
                None
            }
        };

        let mut persisted: Persisted = if screenshot {
            // Screenshots never depend on (or change) the person's settings.
            cc.egui_ctx.memory_mut(|m| *m = egui::Memory::default());
            Persisted::default()
        } else {
            cc.storage
                .and_then(|s| eframe::get_value(s, STORAGE_KEY))
                .unwrap_or_default()
        };
        if screenshot {
            persisted.theme = env("NETDRIFT_GUI_THEME")
                .and_then(|n| ThemePref::from_name(&n))
                .unwrap_or(ThemePref::Dark);
            if env("NETDRIFT_GUI_DIFF").as_deref() == Some("split") {
                persisted.diff_layout = DiffLayout::Split;
            }
        }
        // After any memory reset: fonts and styles live in egui memory.
        theme::install(&cc.egui_ctx);
        persisted.ui_scale = persisted.ui_scale.clamp(0.6, 2.5);
        cc.egui_ctx.set_zoom_factor(persisted.ui_scale);

        let shot = opts.screenshot.map(|path| Shot {
            path,
            started: std::time::Instant::now(),
            frames: 0,
            idle_frames: 0,
            requested: false,
            view: env("NETDRIFT_GUI_VIEW"),
            scroll_test: env("NETDRIFT_GUI_SCROLL_TEST").as_deref() == Some("1"),
            frame_stats: env("NETDRIFT_GUI_FRAME_STATS").as_deref() == Some("1"),
            frame_times: Vec::new(),
            applied_view: false,
        });

        let mut app = Self {
            rt,
            // An explicit --inventory wins; otherwise reopen the last one.
            inventory_arg: opts.inventory.or_else(|| {
                persisted
                    .last_inventory
                    .clone()
                    .filter(|p| !screenshot && p.is_file())
            }),
            compliance_arg: opts.compliance,
            data: AppData {
                ws: None,
                load_error: None,
                run: RunData::default(),
                history: History::default(),
                job: None,
                now_ms: now_ms(),
                screenshot,
                secret_checks: Default::default(),
                secrets_checking: false,
                import_preview: None,
                import_busy: false,
            },
            ui: UiState {
                persisted,
                ..UiState::default()
            },
            job: None,
            secret_rx: None,
            import_rx: None,
            shot,
            shot_error,
            applied_theme: None,
        };
        app.reload();
        if let Some(shot) = &app.shot {
            if let Some(v) = shot.view.as_deref() {
                app.ui.persisted.view = match v {
                    "devices" => View::Devices,
                    "compliance" => View::Compliance,
                    "history" => View::History,
                    "settings" => View::Settings,
                    _ => View::Overview,
                };
            } else {
                app.ui.persisted.view = View::Overview;
            }
            if shot.scroll_test {
                app.ui.persisted.view = View::Devices;
            }
        }
        // Mock checks are safe to run at start; live ones wait for a click.
        if app.ui.persisted.mode() == Mode::Mock || screenshot {
            if screenshot {
                app.ui.persisted.live = false;
            }
            app.start_check(&cc.egui_ctx);
        }
        Ok(app)
    }

    fn reload(&mut self) {
        match workspace::load(
            self.inventory_arg.as_deref(),
            self.compliance_arg.as_deref(),
        ) {
            Ok(ws) => {
                let dir = ws
                    .store
                    .base_dir()
                    .map(|b| b.join(".netdrift").join("history"));
                // Keep the in-memory history of in-memory test data.
                if dir.is_some() || self.data.history.dir.is_some() {
                    self.data.history = History::load(dir);
                }
                if let Some(base) = ws.store.base_dir() {
                    if let Some(name) = Path::new(&ws.inventory_label).file_name() {
                        self.ui.persisted.last_inventory = Some(base.join(name));
                    }
                }
                self.data.ws = Some(Arc::new(ws));
                self.data.load_error = None;
                self.data.secret_checks.clear();
            }
            Err(crate::error::NetdriftError::NoInventory) => {
                // Nothing opened yet: the welcome screen takes over.
                self.data.ws = None;
                self.data.load_error = None;
            }
            Err(e) => {
                self.data.ws = None;
                self.data.load_error = Some(LoadError::from_message(e.to_string()));
            }
        }
    }

    fn run_options(&self, devices: Vec<String>) -> RunOptions {
        let s = &self.ui.settings;
        RunOptions {
            mode: self.ui.persisted.mode(),
            concurrency: s.concurrency,
            timeout_secs: s.timeout_secs,
            context_lines: s.context_lines,
            devices,
            host_key_checking: None,
        }
    }

    fn start_check(&mut self, ctx: &egui::Context) {
        let Some(ws) = self.data.ws.clone() else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        let opts = self.run_options(Vec::new());
        let total = ws.inventory.devices.len();
        self.data
            .run
            .start(&ws.inventory.devices, opts.mode, now_ms());
        let job = jobs::spawn_check(&self.rt, ws, opts, total, ctx);
        self.data.job = Some(JobInfo {
            kind: job.kind,
            started: job.started,
            total,
        });
        self.job = Some(job);
    }

    fn start_golden(&mut self, ctx: &egui::Context, names: Vec<String>) {
        let Some(ws) = self.data.ws.clone() else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        let total = if names.is_empty() {
            ws.inventory.devices.len()
        } else {
            names.len()
        };
        let opts = self.run_options(names);
        let job = jobs::spawn_golden(&self.rt, ws, opts, total, ctx);
        self.data.job = Some(JobInfo {
            kind: job.kind,
            started: job.started,
            total,
        });
        self.job = Some(job);
    }

    fn toast(&mut self, ctx: &egui::Context, kind: ToastKind, text: impl Into<String>) {
        if self.data.screenshot {
            return; // keep screenshots clean
        }
        let now = ctx.input(|i| i.time);
        self.ui.toast(now, kind, text);
    }

    /// Load another inventory file (stops a running job, clears results).
    fn switch_inventory(&mut self, path: PathBuf) {
        if let Some(job) = self.job.take() {
            job.cancel();
            self.data.job = None;
        }
        self.inventory_arg = Some(path);
        self.compliance_arg = None;
        self.data.run = RunData::default();
        self.ui.selected = None;
        self.ui.detail_open = false;
        self.reload();
    }

    fn open_inventory(&mut self, ctx: &egui::Context, path: PathBuf) {
        let path = crate::ssh::expand_path(path.to_string_lossy().trim(), None);
        if !path.is_file() {
            self.toast(
                ctx,
                ToastKind::Error,
                format!("No file at {}", crate::store::pretty_path(&path)),
            );
            return;
        }
        self.switch_inventory(path);
        if let Some(ws) = self.data.ws.clone() {
            self.toast(
                ctx,
                ToastKind::Success,
                format!(
                    "Opened {} ({} devices)",
                    ws.inventory_label,
                    ws.inventory.devices.len()
                ),
            );
        }
    }

    /// Run an import (preview or save) off the UI thread.
    fn start_import(
        &mut self,
        ctx: &egui::Context,
        cfg: crate::import::SourceConfig,
        save: Option<ImportSave>,
    ) {
        if self.import_rx.is_some() {
            return;
        }
        let base = self.data.import_base();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx2 = ctx.clone();
        self.rt.spawn_blocking(move || {
            let resolver = crate::secrets::Resolver::new(Some(base.clone()));
            let result = crate::import::run(&cfg, &base, &resolver);
            let msg = match save {
                None => ImportMsg::Preview(Box::new((cfg, result))),
                Some(s) => ImportMsg::Saved(
                    result.and_then(|report| {
                        crate::import::write(&report, &s.output, &s.golden_dir, s.overwrite)
                            .map(|files| (files, report.devices.len()))
                    }),
                    s.open_after,
                ),
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
        self.import_rx = Some(rx);
        self.data.import_busy = true;
    }

    fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.import_rx else { return };
        let msg = match rx.try_recv() {
            Ok(m) => m,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.import_rx = None;
                self.data.import_busy = false;
                return;
            }
        };
        self.import_rx = None;
        self.data.import_busy = false;
        match msg {
            ImportMsg::Preview(p) => self.data.import_preview = Some(*p),
            ImportMsg::Saved(Err(e), _) => {
                self.toast(ctx, ToastKind::Error, format!("Import failed: {e}"));
            }
            ImportMsg::Saved(Ok((files, count)), open_after) => {
                self.ui.import = None;
                self.data.import_preview = None;
                let inventory = files.first().cloned();
                self.toast(
                    ctx,
                    ToastKind::Success,
                    format!(
                        "Wrote {count} device(s) to {}",
                        inventory
                            .as_deref()
                            .map(crate::store::pretty_path)
                            .unwrap_or_default()
                    ),
                );
                if let (true, Some(path)) = (open_after, inventory) {
                    self.switch_inventory(path);
                }
            }
        }
    }

    /// Resolve every credential reference of every device in the background
    /// (Vault, keychain and 1Password lookups can take a moment).
    fn start_secret_check(&mut self, ctx: &egui::Context) {
        if self.secret_rx.is_some() {
            return;
        }
        let Some(ws) = self.data.ws.clone() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx2 = ctx.clone();
        self.rt.spawn_blocking(move || {
            let base = ws.store.base_dir().map(Path::to_path_buf);
            let resolver = crate::secrets::Resolver::new(base);
            let checks = ws
                .inventory
                .devices
                .iter()
                .map(|d| {
                    (
                        d.name.clone(),
                        crate::logins::check(&ws, d, Some(&resolver)),
                    )
                })
                .collect();
            let _ = tx.send(checks);
            ctx2.request_repaint();
        });
        self.secret_rx = Some(rx);
        self.data.secrets_checking = true;
    }

    fn poll_secrets(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.secret_rx else { return };
        match rx.try_recv() {
            Ok(checks) => {
                let problems = checks
                    .values()
                    .flatten()
                    .filter(|f: &&crate::logins::FieldStatus| f.is_problem())
                    .count();
                self.data.secret_checks = checks;
                self.data.secrets_checking = false;
                self.secret_rx = None;
                if problems == 0 {
                    self.toast(ctx, ToastKind::Success, "Every credential resolved");
                } else {
                    self.toast(
                        ctx,
                        ToastKind::Error,
                        format!("{problems} credential(s) could not be resolved"),
                    );
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.data.secrets_checking = false;
                self.secret_rx = None;
            }
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        let messages: Vec<JobMsg> = job.rx.try_iter().collect();
        let mut finished = false;
        let mut rerun = false;
        for msg in messages {
            match msg {
                JobMsg::Phase(name, phase) => self.data.run.phase(&name, phase, now_ms()),
                JobMsg::Device(report) => self.data.run.device_done(*report),
                JobMsg::CheckDone(Ok(summary)) => {
                    let now = now_ms();
                    let label = self
                        .data
                        .ws
                        .as_deref()
                        .map(|w| w.inventory_label.clone())
                        .unwrap_or_default();
                    let run = HistoryRun::from_summary(&summary, &label, now);
                    let text = format!(
                        "Check finished: {} OK, {} drift, {} compliance, {} error · {:.2} s",
                        run.counts.ok,
                        run.counts.drift,
                        run.counts.compliance,
                        run.counts.error,
                        summary.elapsed_ms as f64 / 1000.0
                    );
                    let persist = !self.data.screenshot;
                    if let Err(e) = self.data.history.record(run, persist) {
                        self.toast(ctx, ToastKind::Error, format!("History not saved: {e}"));
                    }
                    let failures = summary.failures();
                    self.data.run.finish(summary, now);
                    self.toast(
                        ctx,
                        if failures == 0 {
                            ToastKind::Success
                        } else {
                            ToastKind::Info
                        },
                        text,
                    );
                    finished = true;
                }
                JobMsg::CheckDone(Err(e)) => {
                    self.data.run.cancel();
                    self.toast(ctx, ToastKind::Error, format!("Check failed: {e}"));
                    finished = true;
                }
                JobMsg::GoldenDone(Ok(update)) => {
                    let failed = update.devices.iter().filter(|d| d.outcome.is_err()).count();
                    let saved = update.devices.len() - failed;
                    if failed == 0 {
                        self.toast(
                            ctx,
                            ToastKind::Success,
                            format!("Golden updated: {saved} file(s) saved. Re-checking…"),
                        );
                    } else {
                        self.toast(
                            ctx,
                            ToastKind::Error,
                            format!(
                                "Golden updated for {saved}, {failed} failed (unreachable devices keep their old file). Re-checking…"
                            ),
                        );
                    }
                    finished = true;
                    rerun = true;
                }
                JobMsg::GoldenDone(Err(e)) => {
                    self.toast(ctx, ToastKind::Error, format!("Update failed: {e}"));
                    finished = true;
                }
            }
        }
        if finished {
            self.job = None;
            self.data.job = None;
            if rerun {
                self.start_check(ctx);
            }
        }
    }

    // ------------------------------------------------------------ actions --

    fn apply(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::RunCheck => {
                    if self.job.is_none() {
                        self.start_check(ctx);
                    }
                }
                Action::CancelJob => {
                    if let Some(job) = self.job.take() {
                        job.cancel();
                        self.data.job = None;
                        if job.kind == JobKind::Check {
                            let done = self.data.run.done_count();
                            self.data.run.cancel();
                            self.toast(
                                ctx,
                                ToastKind::Info,
                                format!("Check cancelled after {done} of {} devices", job.total),
                            );
                        }
                    }
                }
                Action::SetMode(m) => {
                    self.ui.persisted.live = m == Mode::Live;
                    if m == Mode::Live {
                        self.toast(
                            ctx,
                            ToastKind::Info,
                            "Live mode: the next check connects to the devices over SSH",
                        );
                    }
                }
                Action::SetView(v) => {
                    self.ui.persisted.view = v;
                    if v != View::Devices {
                        self.ui.detail_open = false;
                    }
                }
                Action::OpenDevice(name) => {
                    self.ui.persisted.view = View::Devices;
                    self.ui.select(&name);
                    self.ui.detail_open = true;
                }
                Action::OpenDeviceTab(name, tab) => {
                    self.ui.persisted.view = View::Devices;
                    self.ui.select(&name);
                    self.ui.detail_open = true;
                    self.ui.tab = tab;
                }
                Action::OpenRule { device, rule } => {
                    self.ui.persisted.view = View::Devices;
                    self.ui.select(&device);
                    self.ui.detail_open = true;
                    self.ui.tab = DeviceTab::Compliance;
                    self.ui.highlight_rule = Some(rule);
                }
                Action::CloseDevice => self.ui.detail_open = false,
                Action::ShowStatus(key) => {
                    self.ui.persisted.view = View::Devices;
                    self.ui.detail_open = false;
                    self.ui.filters.clear();
                    self.ui.filters.statuses.insert(key);
                }
                Action::AskUpdateGolden(names) => self.ui.golden_confirm = Some(names),
                Action::ConfirmUpdateGolden(names) => {
                    self.ui.golden_confirm = None;
                    self.start_golden(ctx, names);
                }
                Action::Export(kind) => self.export(ctx, kind),
                Action::Reload => {
                    self.reload();
                    match &self.data.load_error {
                        None => self.toast(ctx, ToastKind::Success, "Inventory and rules reloaded"),
                        Some(_) => {
                            self.toast(ctx, ToastKind::Error, "Reload failed, see the banner")
                        }
                    }
                }
                Action::SaveSettings => self.save_settings(ctx),
                Action::CheckSecrets => self.start_secret_check(ctx),
                Action::OpenInventory(path) => self.open_inventory(ctx, path),
                Action::OpenImport => {
                    if self.ui.import.is_none() {
                        // Relative to the inventory folder (shown in the dialog).
                        self.ui.import = Some(ImportForm::new("imported/inventory.toml".into()));
                        self.data.import_preview = None;
                    }
                }
                Action::ImportPreview(cfg) => self.start_import(ctx, *cfg, None),
                Action::ImportSave(save) => {
                    let cfg = save.config.clone();
                    self.start_import(ctx, cfg, Some(*save));
                }
                Action::SetTheme(t) => self.ui.persisted.theme = t,
                Action::Zoom(z) => {
                    let new = if z == 0.0 {
                        1.0
                    } else {
                        (ctx.zoom_factor() + z).clamp(0.6, 2.5)
                    };
                    ctx.set_zoom_factor(new);
                    self.ui.persisted.ui_scale = new;
                }
                Action::Copy(text, label) => {
                    ctx.copy_text(text);
                    self.toast(ctx, ToastKind::Success, label);
                }
                Action::OpenPalette => {
                    self.ui.palette = Some(Default::default());
                }
                Action::ToggleShortcuts => self.ui.show_shortcuts = !self.ui.show_shortcuts,
                Action::ShowConfigLine(n) => {
                    self.ui.tab = DeviceTab::Config;
                    self.ui.config.highlight_line = Some(n);
                    self.ui.config.scroll_to_line = Some(n);
                }
            }
        }
    }

    fn export(&mut self, ctx: &egui::Context, kind: ExportKind) {
        let Some(summary) = self.data.run.summary.clone() else {
            self.toast(
                ctx,
                ToastKind::Error,
                "Run a check first: there is no report to export",
            );
            return;
        };
        let ws = self.data.ws.clone();
        let base = ws
            .as_deref()
            .and_then(|w| w.store.base_dir().map(Path::to_path_buf));
        let dir = export::export_dir(base.as_deref());
        let stamp = history::format_utc(now_ms())
            .replace([' ', ':'], "-")
            .trim_end_matches("-UTC")
            .to_string();
        let result = match kind {
            ExportKind::Json => export::json(&summary).and_then(|text| {
                export::write(&dir, &format!("netdrift-report-{stamp}.json"), &text)
            }),
            ExportKind::Html => {
                let (label, rules) = ws
                    .as_deref()
                    .map(|w| (w.inventory_label.clone(), w.compliance.rules.clone()))
                    .unwrap_or_default();
                let text = export::html(&summary, &label, &rules, now_ms());
                export::write(&dir, &format!("netdrift-report-{stamp}.html"), &text)
            }
        };
        match result {
            Ok(path) => self.toast(
                ctx,
                ToastKind::Success,
                format!("Export saved: {}", crate::store::pretty_path(&path)),
            ),
            Err(e) => self.toast(ctx, ToastKind::Error, format!("Export failed: {e}")),
        }
    }

    fn save_settings(&mut self, ctx: &egui::Context) {
        let Some(path) = self.data.inventory_path() else {
            self.toast(
                ctx,
                ToastKind::Error,
                "Open an inventory file first to save settings",
            );
            return;
        };
        match settings_io::save(&path, &self.ui.settings) {
            Ok(()) => {
                self.ui.settings = Default::default();
                self.reload();
                self.toast(
                    ctx,
                    ToastKind::Success,
                    format!(
                        "Saved to {} (comments and layout kept)",
                        crate::store::pretty_path(&path)
                    ),
                );
            }
            Err(e) => self.toast(ctx, ToastKind::Error, format!("Not saved: {e}")),
        }
    }

    // ----------------------------------------------------------- keyboard --

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            if self.ui.palette.is_some() {
                self.ui.palette = None;
            } else {
                actions.push(Action::OpenPalette);
            }
        }
        let question = !ctx.wants_keyboard_input()
            && ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Text(t) if t == "?"))
            });
        if question && self.ui.palette.is_none() && self.ui.golden_confirm.is_none() {
            actions.push(Action::ToggleShortcuts);
        }
        let modal =
            self.ui.palette.is_some() || self.ui.golden_confirm.is_some() || self.ui.show_shortcuts;
        if modal {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R)) {
            actions.push(Action::RunCheck);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            let detail = self.ui.persisted.view == View::Devices && self.ui.detail_open;
            match (detail, self.ui.tab) {
                (true, DeviceTab::Diff) => self.ui.diff.focus_search = true,
                (true, DeviceTab::Config) => self.ui.config.focus_search = true,
                _ => {
                    self.ui.persisted.view = View::Devices;
                    self.ui.detail_open = false;
                    self.ui.focus_search = true;
                }
            }
        }
        for (key, view) in [
            (Key::Num1, View::Overview),
            (Key::Num2, View::Devices),
            (Key::Num3, View::Compliance),
            (Key::Num4, View::History),
            (Key::Num5, View::Settings),
        ] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                actions.push(Action::SetView(view));
            }
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        if self.ui.persisted.view != View::Devices {
            return;
        }
        let down = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
        let up = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp));
        if down || up {
            let devices = self.data.devices();
            let items = model::list_items(
                devices,
                &self.data.run,
                &self.ui.filters,
                self.ui.persisted.sort,
                self.ui.persisted.sort_desc,
                self.ui.persisted.group_by,
                &self.ui.collapsed_groups,
            );
            let names = model::visible_names(devices, &items);
            if !names.is_empty() {
                let pos = self
                    .ui
                    .selected
                    .as_deref()
                    .and_then(|s| names.iter().position(|n| *n == s));
                let next = match (pos, down) {
                    (None, _) => 0,
                    (Some(p), true) => (p + 1).min(names.len() - 1),
                    (Some(p), false) => p.saturating_sub(1),
                };
                let name = names[next].to_string();
                let row = items.iter().position(|it| match it {
                    model::ListItem::Device(i) => devices[*i].name == name,
                    _ => false,
                });
                self.ui.select(&name);
                self.ui.list_scroll_to = row;
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) && !self.ui.detail_open {
            if let Some(s) = self.ui.selected.clone() {
                actions.push(Action::OpenDevice(s));
            }
        }
        if self.ui.detail_open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                actions.push(Action::CloseDevice);
            }
            if self.ui.tab == DeviceTab::Diff {
                let next = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::N));
                let prev = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P));
                views::diff::step_change(&mut self.ui.diff, next, prev);
            }
        }
    }

    // --------------------------------------------------------- screenshot --

    fn screenshot_step(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let busy = self.job.is_some() || self.import_rx.is_some();
        let Some(shot) = &mut self.shot else { return };
        shot.frames += 1;
        ctx.request_repaint();
        if shot.frames == 1 {
            if let Some(size) = super::shot_size() {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            }
        }
        if busy && shot.started.elapsed().as_secs() < 60 {
            return;
        }
        shot.idle_frames += 1;
        if !shot.applied_view {
            shot.applied_view = true;
            if let Some(name) = shot.view.as_deref().and_then(|v| v.strip_prefix("device:")) {
                let mut parts = name.splitn(2, ':');
                let device = parts.next().unwrap_or_default().to_string();
                let tab = match parts.next() {
                    Some("compliance") => DeviceTab::Compliance,
                    Some("config") => DeviceTab::Config,
                    Some("log") => DeviceTab::Log,
                    _ => DeviceTab::Diff,
                };
                self.ui.persisted.view = View::Devices;
                self.ui.select(&device);
                self.ui.detail_open = true;
                self.ui.tab = tab;
            }
            // `import:<kind>:<file>` opens the Import dialog and previews it.
            let import = shot
                .view
                .as_deref()
                .and_then(|v| v.strip_prefix("import:"))
                .map(str::to_string);
            if let Some(spec) = import {
                let (kind, file) = spec.split_once(':').unwrap_or((spec.as_str(), ""));
                let mut form = ImportForm::new("imported/inventory.toml".into());
                form.kind = match kind {
                    "nautobot" => crate::import::SourceKind::Nautobot,
                    "csv" => crate::import::SourceKind::Csv,
                    "ansible" => crate::import::SourceKind::Ansible,
                    _ => crate::import::SourceKind::Netbox,
                };
                if form.kind.is_api() {
                    form.url = file.to_string();
                } else {
                    form.file = file.to_string();
                }
                if let Ok(cfg) = form.config(&self.data.import_base()) {
                    self.start_import(ctx, cfg, None);
                }
                self.ui.import = Some(form);
                return;
            }
        }
        let mut wanted = 60;
        if shot.scroll_test {
            wanted = 300;
            let i = shot.idle_frames;
            if i < 150 {
                self.ui.list_scroll_offset = Some(i as f32 * 90.0);
            } else if i == 150 {
                self.ui.list_scroll_offset = Some(0.0);
                self.ui.filters.query = "dc2".into();
            } else if i == 200 {
                self.ui.filters.query.clear();
                self.ui.persisted.group_by = super::model::GroupBy::Tag;
            } else {
                self.ui.list_scroll_offset = Some((i - 200) as f32 * 120.0);
            }
        }
        if shot.frame_stats && shot.idle_frames > 5 {
            if let Some(cpu) = frame.info().cpu_usage {
                shot.frame_times.push(cpu * 1000.0);
            }
        }
        if !shot.requested && shot.frames >= 120 && shot.idle_frames >= wanted {
            if shot.frame_stats && !shot.frame_times.is_empty() {
                let mut t = shot.frame_times.clone();
                t.sort_by(|a, b| a.total_cmp(b));
                let mean = t.iter().sum::<f32>() / t.len() as f32;
                let p95 = t[((t.len() as f32 * 0.95) as usize).min(t.len() - 1)];
                let max = t[t.len() - 1];
                eprintln!(
                    "frame time over {} frames ({} devices): mean {mean:.2} ms, p95 {p95:.2} ms, max {max:.2} ms",
                    t.len(),
                    self.data.devices().len()
                );
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            shot.requested = true;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [w, h] = image.size;
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            let result = match image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                Some(buffer) => {
                    if let Some(parent) = shot.path.parent() {
                        if !parent.as_os_str().is_empty() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                    }
                    buffer.save(&shot.path).map_err(|e| {
                        format!("could not save screenshot {}: {e}", shot.path.display())
                    })
                }
                None => Err("screenshot buffer has an unexpected size".to_string()),
            };
            if let Err(e) = result {
                if let Ok(mut slot) = self.shot_error.lock() {
                    *slot = Some(e);
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        if self.applied_theme != Some(self.ui.persisted.theme) {
            // Base styles first; a fixed theme then replaces the one it is based on.
            ctx.set_style_of(egui::Theme::Dark, theme::style_for(&theme::DARK));
            ctx.set_style_of(egui::Theme::Light, theme::style_for(&theme::LIGHT));
            match self.ui.persisted.theme.fixed() {
                None => ctx.set_theme(ThemePreference::System),
                Some(p) => {
                    let base = if p.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    };
                    ctx.set_style_of(base, theme::style_for(p));
                    ctx.set_theme(base);
                }
            }
            self.applied_theme = Some(self.ui.persisted.theme);
        }
        // Built-in Ctrl/Cmd +/- zoom: remember whatever the person chose.
        self.ui.persisted.ui_scale = ctx.zoom_factor();
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.data.now_ms = now_ms();
        self.poll_job(ctx);
        self.poll_secrets(ctx);
        self.poll_import(ctx);
        self.apply_theme(ctx);
        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let mut actions = Vec::new();
        self.shortcuts(ctx, &mut actions);
        let pal: Palette = *self.ui.persisted.theme.palette(ctx.theme());

        views::shell::top_bar(ctx, &pal, &self.data, &mut self.ui, &mut actions);
        views::shell::status_bar(ctx, &pal, &self.data, &mut self.ui, &mut actions);
        views::shell::rail(ctx, &pal, &self.data, &mut self.ui, &mut actions);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.bg))
            .show(ctx, |ui| {
                views::central(ui, &pal, &self.data, &mut self.ui, &mut actions);
            });
        views::dialogs::golden_confirm(ctx, &pal, &self.data, &mut self.ui, &mut actions);
        views::import::show(ctx, &pal, &self.data, &mut self.ui, &mut actions);
        views::palette::show(ctx, &pal, &self.data, &mut self.ui, &mut actions);
        views::dialogs::shortcuts(ctx, &pal, &mut self.ui);
        widgets::show_toasts(ctx, &pal, &mut self.ui.toasts, 44.0);

        self.apply(ctx, actions);
        self.screenshot_step(ctx, frame);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if !self.data.screenshot {
            eframe::set_value(storage, STORAGE_KEY, &self.ui.persisted);
        }
    }

    fn persist_egui_memory(&self) -> bool {
        !self.data.screenshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_errors_point_at_file_and_line() {
        let e = LoadError::from_message(
            "could not parse network/inventory.toml: TOML parse error at line 12, column 3".into(),
        );
        assert_eq!(e.location.as_deref(), Some("network/inventory.toml:12"));
        let e = LoadError::from_message("invalid regex in compliance.toml rule 'x'".into());
        assert_eq!(e.location.as_deref(), Some("compliance.toml"));
    }
}
