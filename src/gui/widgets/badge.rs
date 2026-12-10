//! Status badges: always icon + text, never colour alone.

use eframe::egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Rect, Response, Sense, Stroke, StrokeKind,
    Ui,
};

use crate::gui::icons;
use crate::gui::model::StatusKey;
use crate::gui::theme::{body, radius, strong, Palette};
use crate::phase::Phase;

/// A pill like `✓ OK` in the status colour, on a tint of it.
pub fn status_badge(
    ui: &mut Ui,
    pal: &Palette,
    key: StatusKey,
    under: Color32,
    large: bool,
) -> Response {
    let color = pal.key(key);
    let size = if large { 12.5 } else { 11.0 };
    let text = format!("{}  {}", icons::status(key), key.badge());
    let galley = ui.painter().layout_no_wrap(text, strong(size), color);
    let pad = if large {
        vec2(10.0, 5.0)
    } else {
        vec2(7.0, 2.5)
    };
    let (rect, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(radius::PILL),
            pal.tinted(color, under),
            Stroke::new(1.0_f32, Palette::mix(color, under, 0.35)),
            StrokeKind::Inside,
        );
        p.galley(rect.min + pad, galley, color);
    }
    resp.on_hover_text(key.label())
}

/// Just the status icon, painted (fast path for long lists).
pub fn paint_status_icon(painter: &Painter, center: egui::Pos2, key: StatusKey, pal: &Palette) {
    painter.text(
        center,
        Align2::CENTER_CENTER,
        icons::status(key),
        body(15.0),
        pal.key(key),
    );
}

/// Spinner + phase text for a device that is still running.
pub fn phase_label(ui: &Ui, painter: &Painter, rect: Rect, phase: Phase, pal: &Palette) {
    let y = rect.center().y;
    if phase == Phase::Queued {
        painter.text(
            pos2(rect.left() + 7.0, y),
            Align2::CENTER_CENTER,
            icons::phase(phase),
            body(13.0),
            pal.faint,
        );
    } else {
        let r = Rect::from_center_size(pos2(rect.left() + 7.0, y), vec2(13.0, 13.0));
        egui::Spinner::new()
            .size(13.0)
            .color(pal.accent_text)
            .paint_at(ui, r);
    }
    painter.text(
        pos2(rect.left() + 20.0, y),
        Align2::LEFT_CENTER,
        format!("{}…", phase.label()),
        body(12.0),
        if phase == Phase::Queued {
            pal.faint
        } else {
            pal.accent_text
        },
    );
}

use eframe::egui;
