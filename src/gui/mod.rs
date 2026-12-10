//! Desktop dashboard (`netdrift gui`, or just `netdrift`).
//!
//! It drives exactly the same engine as the CLI. Layout of this module:
//!
//! * `app`        the eframe app: data, background jobs, actions, keyboard
//! * `state`      UI state (selection, filters, preferences) and actions
//! * `model`      pure data helpers (filtering, sorting, grouping, summaries)
//! * `theme`      design tokens, fonts, dark and light styles
//! * `widgets/`   reusable widgets (badges, buttons, cards, toasts, ...)
//! * `views/`     overview, devices, device detail, compliance matrix,
//!   history, settings, command palette and dialogs
//! * `diffmodel`, `highlight`, `history`, `export`, `settings_io`, `jobs`
//!
//! `--screenshot <file.png>` draws the window off to the side (no focus
//! stealing), saves a PNG once the check has finished, and exits. In that
//! mode a few environment variables pick what to show (for docs/tests):
//! `NETDRIFT_GUI_VIEW` (overview, devices, compliance, history, settings,
//! `device:<name>`, `import:<csv|ansible|netbox|nautobot>:<file or url>`),
//! `NETDRIFT_GUI_THEME` (system, dark, light, midnight, forest, graphite, paper,
//! arctic, contrast), `NETDRIFT_GUI_DIFF` (unified, split), `NETDRIFT_GUI_SIZE` (window size such
//! as `980x620`; never below the minimum),
//! `NETDRIFT_GUI_SCROLL_TEST=1` (scroll + filter the device list) and
//! `NETDRIFT_GUI_FRAME_STATS=1` (print frame times).

mod app;
mod diffmodel;
mod export;
mod fontpatch;
mod highlight;
pub(crate) mod history;
mod icons;
mod jobs;
pub(crate) mod model;
#[cfg(test)]
mod scale;
mod settings_io;
pub(crate) mod state;
mod theme;
mod views;
mod widgets;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use eframe::egui;

pub struct GuiOptions {
    pub inventory: Option<PathBuf>,
    pub compliance: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
}

pub fn run(opts: GuiOptions) -> Result<()> {
    let screenshot = opts.screenshot.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("netdrift — config drift & compliance")
        .with_inner_size([1320.0, 840.0])
        .with_min_inner_size([980.0, 620.0]);
    match eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon/netdrift-256.png")) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => eprintln!("note: could not load the window icon: {e}"),
    }
    if let Some(size) = screenshot.then(shot_size).flatten() {
        viewport = viewport.with_inner_size(size);
    }
    if screenshot {
        // Never steal focus from whatever the person is doing.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    #[allow(unused_mut)]
    let mut native = eframe::NativeOptions {
        viewport,
        // Window size/position is remembered, except for screenshots.
        persist_window: !screenshot,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    if screenshot {
        native.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }

    let shot_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let shot_error_app = shot_error.clone();
    eframe::run_native(
        "netdrift",
        native,
        Box::new(move |cc| {
            let app = app::App::new(cc, opts, shot_error_app).map_err(|e| e.to_string())?;
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow!("could not open the window: {e}"))?;

    let error = shot_error.lock().ok().and_then(|mut e| e.take());
    match error {
        Some(e) => Err(anyhow!(e)),
        None => Ok(()),
    }
}

/// `NETDRIFT_GUI_SIZE=WxH` for screenshots, never below the minimum size.
fn shot_size() -> Option<egui::Vec2> {
    let s = std::env::var("NETDRIFT_GUI_SIZE").ok()?;
    let (w, h) = s.split_once('x')?;
    let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
    Some(egui::vec2(w.max(980.0), h.max(620.0)))
}
