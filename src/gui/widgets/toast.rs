//! Toast notifications in the bottom-right corner ("check finished", ...).

use eframe::egui::{self, vec2, Align2, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::gui::icons::ph;
use crate::gui::state::{Toast, ToastKind};
use crate::gui::theme::{body, radius, size, Palette};

const LIFETIME: f64 = 4.5;
const FADE: f64 = 0.25;

pub fn show_toasts(
    ctx: &egui::Context,
    pal: &Palette,
    toasts: &mut Vec<Toast>,
    bottom_offset: f32,
) {
    let now = ctx.input(|i| i.time);
    toasts.retain(|t| now - t.born < LIFETIME);
    if toasts.is_empty() {
        return;
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
    egui::Area::new(egui::Id::new("toasts"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -bottom_offset))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            for t in toasts.iter().rev() {
                let age = now - t.born;
                let alpha = (age / FADE).min((LIFETIME - age) / FADE).clamp(0.0, 1.0) as f32;
                let (icon, color) = match t.kind {
                    ToastKind::Success => (ph::CHECK_CIRCLE, pal.ok),
                    ToastKind::Info => (ph::INFO, pal.accent_text),
                    ToastKind::Error => (ph::WARNING_CIRCLE, pal.fail),
                };
                ui.scope(|ui| {
                    ui.set_opacity(alpha);
                    Frame::new()
                        .fill(pal.raised)
                        .stroke(Stroke::new(1.0_f32, pal.border_strong))
                        .corner_radius(CornerRadius::same(radius::LG))
                        .inner_margin(Margin::symmetric(14, 10))
                        .shadow(egui::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: pal.shadow,
                        })
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(icon).font(body(16.0)).color(color));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&t.text)
                                            .font(body(size::BODY))
                                            .color(pal.text),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                });
                ui.add_space(8.0);
            }
        });
}
