//! Reusable, theme-aware widgets. Drawing only: no data access.

mod badge;
mod controls;
mod surfaces;
mod toast;

pub use badge::{paint_status_icon, phase_label, status_badge};
pub use controls::{
    chip, danger_button, ghost_button, icon_button, kbd, link_button, primary_button, search_field,
    secondary_button, segmented,
};
pub use surfaces::{
    banner, card_frame, empty_state, progress_bar, section_title, stat_card, BannerKind,
};
pub use toast::show_toasts;

use eframe::egui;

/// Platform name of the command key, for hints.
pub fn cmd_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

/// Lays out `text` on one line, cut with "…" so it is at most `max_width`
/// wide. Use for any text that shares a row with something else, so long
/// names and messages end cleanly instead of running under the neighbour.
pub fn elided(
    painter: &egui::Painter,
    text: impl Into<String>,
    font: egui::FontId,
    color: egui::Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(0.0));
    painter.layout_job(job)
}
