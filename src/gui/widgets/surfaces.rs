//! Cards, stat tiles, empty states, banners, section titles, progress bars.

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, Ui,
};

use super::controls::primary_button;
use crate::gui::icons::ph;
use crate::gui::theme::{body, medium, mono, radius, size, space, strong, Palette};

pub fn card_frame(pal: &Palette) -> Frame {
    Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius::LG))
        .inner_margin(Margin::same(space::L as i8))
        .shadow(pal.card_shadow())
}

/// A clickable summary tile: label, big number, sub line.
#[allow(clippy::too_many_arguments)]
pub fn stat_card(
    ui: &mut Ui,
    pal: &Palette,
    width: f32,
    icon: &str,
    label: &str,
    value: &str,
    sub: &str,
    color: Color32,
    selected: bool,
    clickable: bool,
) -> Response {
    let height = 104.0;
    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), sense);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, clickable && resp.hovered(), 0.12);
    let p = ui.painter();
    let shadow = pal
        .card_shadow()
        .as_shape(rect, CornerRadius::same(radius::LG));
    p.add(shadow);
    let border = if selected {
        pal.accent_text
    } else {
        Palette::mix(pal.border_strong, pal.border, hover)
    };
    p.rect(
        rect,
        CornerRadius::same(radius::LG),
        Palette::mix(pal.raised, pal.surface, hover),
        Stroke::new(if selected { 1.5_f32 } else { 1.0 }, border),
        StrokeKind::Inside,
    );
    // Thin status stripe on the left.
    let stripe = Rect::from_min_size(rect.min + vec2(0.0, 14.0), vec2(3.0, height - 28.0));
    p.rect_filled(stripe, CornerRadius::same(2), color);
    let x = rect.left() + space::L;
    p.text(
        pos2(x, rect.top() + 16.0),
        Align2::LEFT_TOP,
        icon,
        body(15.0),
        color,
    );
    p.text(
        pos2(x + 22.0, rect.top() + 17.0),
        Align2::LEFT_TOP,
        label.to_uppercase(),
        medium(size::CAPTION),
        pal.muted,
    );
    p.text(
        pos2(x, rect.top() + 38.0),
        Align2::LEFT_TOP,
        value,
        strong(size::DISPLAY),
        pal.text,
    );
    p.text(
        pos2(x, rect.bottom() - 14.0),
        Align2::LEFT_BOTTOM,
        sub,
        body(size::SMALL),
        pal.muted,
    );
    if clickable {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Centered icon, title, text and an optional call to action. Returns true
/// when the action was clicked.
pub fn empty_state(
    ui: &mut Ui,
    pal: &Palette,
    icon: &str,
    icon_color: Color32,
    title: &str,
    text: &str,
    action: Option<(&str, &str, Option<&str>)>,
) -> bool {
    let mut clicked = false;
    ui.add_space(space::XXL);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 28.0, pal.tinted(icon_color, pal.bg));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            body(26.0),
            icon_color,
        );
        ui.add_space(space::M);
        ui.label(RichText::new(title).font(strong(size::H2)).color(pal.text));
        ui.add_space(space::XS);
        ui.add(
            egui::Label::new(RichText::new(text).font(body(size::BODY)).color(pal.muted)).wrap(),
        );
        if let Some((icon, label, hint)) = action {
            ui.add_space(space::L);
            clicked = primary_button(ui, pal, icon, label, hint).clicked();
        }
    });
    clicked
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Error,
    Warning,
    Info,
}

/// A full-width message with an optional action button. Returns true when
/// the action was clicked.
pub fn banner(
    ui: &mut Ui,
    pal: &Palette,
    kind: BannerKind,
    title: &str,
    detail: &str,
    action: Option<&str>,
) -> bool {
    let (color, icon) = match kind {
        BannerKind::Error => (pal.fail, ph::WARNING_OCTAGON),
        BannerKind::Warning => (pal.drift, ph::WARNING),
        BannerKind::Info => (pal.accent_text, ph::INFO),
    };
    let mut clicked = false;
    Frame::new()
        .fill(pal.tinted(color, pal.bg))
        .stroke(Stroke::new(1.0_f32, Palette::mix(color, pal.bg, 0.45)))
        .corner_radius(CornerRadius::same(radius::LG))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon).font(body(18.0)).color(color));
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(strong(size::BODY))
                            .color(pal.text),
                    );
                    if !detail.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(detail)
                                    .font(if kind == BannerKind::Error {
                                        mono(size::SMALL)
                                    } else {
                                        body(size::SMALL)
                                    })
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                    }
                });
                if let Some(a) = action {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        clicked =
                            super::controls::secondary_button(ui, pal, ph::ARROW_CLOCKWISE, a)
                                .clicked();
                    });
                }
            });
        });
    clicked
}

/// Section heading with an optional muted subtitle.
pub fn section_title(ui: &mut Ui, pal: &Palette, title: &str, sub: Option<&str>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(strong(size::TITLE))
                .color(pal.text),
        );
        if let Some(s) = sub {
            ui.label(RichText::new(s).font(body(size::SMALL)).color(pal.muted));
        }
    });
}

/// Rounded progress bar with an optional label on the right.
pub fn progress_bar(ui: &mut Ui, pal: &Palette, fraction: f32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let cr = CornerRadius::same((height / 2.0) as u8);
    ui.painter().rect_filled(rect, cr, pal.hover);
    let f =
        ui.ctx()
            .animate_value_with_time(ui.id().with("progress"), fraction.clamp(0.0, 1.0), 0.2);
    if f > 0.0 {
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * f, height));
        ui.painter().rect_filled(fill, cr, pal.accent_text);
    }
}
