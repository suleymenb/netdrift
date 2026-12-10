//! Background work for the dashboard: checks and golden updates run on the
//! tokio runtime and stream phases / finished devices back over a channel.
//! Cancelling aborts the task (and with it every device still running).

use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui;

use crate::engine::{self, CheckSummary, DeviceReport, RunOptions, UpdateSummary};
use crate::phase::{Phase, PhaseFn};
use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Check,
    Golden,
}

pub enum JobMsg {
    Phase(String, Phase),
    Device(Box<DeviceReport>),
    CheckDone(Result<CheckSummary, String>),
    GoldenDone(Result<UpdateSummary, String>),
}

pub struct Job {
    pub kind: JobKind,
    pub rx: Receiver<JobMsg>,
    handle: tokio::task::JoinHandle<()>,
    pub started: Instant,
    pub total: usize,
}

impl Job {
    pub fn cancel(&self) {
        self.handle.abort();
    }
}

pub fn spawn_check(
    rt: &tokio::runtime::Runtime,
    ws: Arc<Workspace>,
    opts: RunOptions,
    total: usize,
    ctx: &egui::Context,
) -> Job {
    let (tx, rx) = mpsc::channel();
    let device_tx = tx.clone();
    let device_ctx = ctx.clone();
    let progress: engine::Progress = Arc::new(move |report: &DeviceReport| {
        let _ = device_tx.send(JobMsg::Device(Box::new(report.clone())));
        device_ctx.request_repaint();
    });
    let phase_tx = tx.clone();
    let phase_ctx = ctx.clone();
    let phases: PhaseFn = Arc::new(move |name: &str, phase: Phase| {
        let _ = phase_tx.send(JobMsg::Phase(name.to_string(), phase));
        phase_ctx.request_repaint();
    });
    let done_ctx = ctx.clone();
    let handle = rt.spawn(async move {
        let result = engine::run_check_observed(ws, opts, Some(progress), Some(phases))
            .await
            .map_err(|e| e.to_string());
        let _ = tx.send(JobMsg::CheckDone(result));
        done_ctx.request_repaint();
    });
    Job {
        kind: JobKind::Check,
        rx,
        handle,
        started: Instant::now(),
        total,
    }
}

pub fn spawn_golden(
    rt: &tokio::runtime::Runtime,
    ws: Arc<Workspace>,
    opts: RunOptions,
    total: usize,
    ctx: &egui::Context,
) -> Job {
    let (tx, rx) = mpsc::channel();
    let done_ctx = ctx.clone();
    let handle = rt.spawn(async move {
        let result = engine::update_golden(ws, opts)
            .await
            .map_err(|e| e.to_string());
        let _ = tx.send(JobMsg::GoldenDone(result));
        done_ctx.request_repaint();
    });
    Job {
        kind: JobKind::Golden,
        rx,
        handle,
        started: Instant::now(),
        total,
    }
}
