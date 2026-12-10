//! Buttons, chips, the segmented switch, the search field and key hints.

use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align, Align2, Color32, CornerRadius, Id, Key, Layout,
    Margin, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextFormat, Ui,
};

use crate::gui::icons::ph;
use crate::gui::theme::{body, medium, radius, size, Palette};

fn label_job(icon: &str, text: &str, color: Color32, hint: Option<(&str, Color32)>) -> LayoutJob {
    let mut job = LayoutJob::default();
    let fmt = |c: Color32, f| TextFormat {
        font_id: f,
        color: c,
        valign: Align::Center,
        ..Default::default()
    };
    if !icon.is_empty() {
        job.append(icon, 0.0, fmt(color, body(15.0)));
        job.append(" ", 0.0, fmt(color, medium(size::BODY)));
    }
    job.append(text, 0.0, fmt(color, medium(size::BODY)));
    if let Some((hint, c)) = hint {
        job.append(hint, 10.0, fmt(c, body(size::SMALL)));
    }
    job
}

/// The one accent button on a screen (e.g. Run check), with an optional key hint.
pub fn primary_button(
    ui: &mut Ui,
    pal: &Palette,
    icon: &str,
    text: &str,
    hint: Option<&str>,
) -> Response {
    let hint_color = Palette::mix(pal.on_accent, pal.accent, 0.72);
    let job = label_job(icon, text, pal.on_accent, hint.map(|h| (h, hint_color)));
    ui.add(
        egui::Button::new(job)
            .fill(pal.accent)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(radius::MD))
            .min_size(vec2(0.0, 32.0)),
    )
}

pub fn secondary_button(ui: &mut Ui, pal: &Palette, icon: &str, text: &str) -> Response {
    let job = label_job(icon, text, pal.text, None);
    ui.add(
        egui::Button::new(job)
            .fill(pal.raised)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(radius::MD))
            .min_size(vec2(0.0, 30.0)),
    )
}

/// Destructive confirmation (overwrite files).
pub fn danger_button(ui: &mut Ui, pal: &Palette, icon: &str, text: &str) -> Response {
    let job = label_job(icon, text, pal.on_accent, None);
    let fill = if pal.dark {
        Color32::from_rgb(190, 45, 50)
    } else {
        Color32::from_rgb(180, 28, 38)
    };
    ui.add(
        egui::Button::new(job)
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(radius::MD))
            .min_size(vec2(0.0, 32.0)),
    )
}

/// Borderless button that only shows a background on hover.
pub fn ghost_button(ui: &mut Ui, pal: &Palette, icon: &str, text: &str) -> Response {
    let job = label_job(icon, text, pal.muted, None);
    ui.add(
        egui::Button::new(job)
            .frame(false)
            .min_size(vec2(0.0, 28.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Text link in the accent colour.
pub fn link_button(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .color(pal.accent_text)
                .font(medium(size::SMALL)),
        )
        .sense(Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Square icon button with a tooltip.
pub fn icon_button(
    ui: &mut Ui,
    pal: &Palette,
    icon: &str,
    tooltip: &str,
    active: bool,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let t = ui
            .ctx()
            .animate_bool_with_time(resp.id, resp.hovered() || active, 0.1);
        let p = ui.painter();
        if t > 0.0 {
            p.rect_filled(
                rect,
                CornerRadius::same(radius::MD),
                Palette::mix(pal.hover, pal.bg, t),
            );
        }
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            body(17.0),
            if active { pal.accent_text } else { pal.muted },
        );
    }
    resp.on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Filter chip: `● Drift 3`. Selected chips get the accent outline.
pub fn chip(
    ui: &mut Ui,
    pal: &Palette,
    icon: Option<(&str, Color32)>,
    text: &str,
    count: Option<usize>,
    selected: bool,
) -> Response {
    let mut job = LayoutJob::default();
    let fmt = |c: Color32, f| TextFormat {
        font_id: f,
        color: c,
        valign: Align::Center,
        ..Default::default()
    };
    if let Some((i, c)) = icon {
        job.append(i, 0.0, fmt(c, body(14.0)));
        job.append(" ", 0.0, fmt(c, body(size::SMALL)));
    }
    job.append(text, 0.0, fmt(pal.text, medium(size::SMALL)));
    if let Some(n) = count {
        job.append(&n.to_string(), 6.0, fmt(pal.muted, body(size::SMALL)));
    }
    let galley = ui.fonts(|f| f.layout_job(job));
    let pad = vec2(10.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::click());
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, selected, 0.12);
        let hover = resp.hovered();
        let fill = if t > 0.0 {
            Palette::mix(pal.accent, pal.surface, 0.18 * t)
        } else if hover {
            pal.hover
        } else {
            pal.surface
        };
        let stroke = if t > 0.0 {
            Palette::mix(pal.accent_text, pal.border, t)
        } else if hover {
            pal.border_strong
        } else {
            pal.border
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(radius::PILL),
            fill,
            Stroke::new(1.0_f32, stroke),
            StrokeKind::Inside,
        );
        ui.painter().galley(rect.min + pad, galley, pal.text);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Segmented switch (Mock | Live, Unified | Split, ...). Returns the new
/// index when the selection changed.
pub fn segmented(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    options: &[(&str, &str)],
    selected: usize,
) -> Option<usize> {
    let font = medium(size::SMALL);
    let pad = vec2(12.0, 5.0);
    let galleys: Vec<_> = options
        .iter()
        .map(|(icon, text)| {
            let label = if icon.is_empty() {
                (*text).to_string()
            } else {
                format!("{icon}  {text}")
            };
            ui.painter().layout_no_wrap(label, font.clone(), pal.text)
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + pad.x * 2.0).collect();
    let height = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + pad.y * 2.0;
    let total = widths.iter().sum::<f32>() + 4.0;
    let (outer, _) = ui.allocate_exact_size(vec2(total, height + 4.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect(
        outer,
        CornerRadius::same(radius::MD + 1),
        pal.sunken,
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );
    let mut x = outer.left() + 2.0;
    let mut rects = Vec::new();
    for w in &widths {
        rects.push(Rect::from_min_size(
            pos2(x, outer.top() + 2.0),
            vec2(*w, height),
        ));
        x += w;
    }
    // Smoothly sliding selection highlight.
    let anim_id = Id::new(("segmented", id));
    // Animated relative to the control, so it stays inside it when the
    // layout moves (window resize, panels opening).
    let target = rects.get(selected).map_or(0.0, |r| r.left() - outer.left());
    let left = outer.left() + ui.ctx().animate_value_with_time(anim_id, target, 0.14);
    let width = rects.get(selected).map_or(0.0, |r| r.width());
    let hi = Rect::from_min_size(pos2(left, outer.top() + 2.0), vec2(width, height));
    p.rect(
        hi,
        CornerRadius::same(radius::MD),
        pal.raised,
        Stroke::new(1.0_f32, pal.border_strong),
        StrokeKind::Inside,
    );
    let mut changed = None;
    for (i, (rect, galley)) in rects.iter().zip(galleys).enumerate() {
        let resp = ui
            .interact(*rect, Id::new(("segmented", id, i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() && i != selected {
            changed = Some(i);
        }
        let color = if i == selected { pal.text } else { pal.muted };
        p.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    }
    changed
}

/// Search box with an icon, a clear button and a key hint while empty.
pub fn search_field(
    ui: &mut Ui,
    pal: &Palette,
    text: &mut String,
    hint: &str,
    key_hint: Option<&str>,
    width: f32,
    focus: &mut bool,
) -> Response {
    let mut out = None;
    egui::Frame::new()
        .fill(pal.sunken)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(ph::MAGNIFYING_GLASS)
                        .font(body(14.0))
                        .color(pal.muted),
                );
                let reserve = if text.is_empty() && key_hint.is_some() {
                    34.0
                } else {
                    22.0
                };
                let edit = egui::TextEdit::singleline(text)
                    .hint_text(RichText::new(hint).color(pal.faint))
                    .frame(false)
                    .font(body(size::BODY))
                    .desired_width((ui.available_width() - reserve).max(40.0));
                let resp = ui.add(edit);
                if *focus {
                    resp.request_focus();
                    *focus = false;
                }
                if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    text.clear();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !text.is_empty() {
                        if ui
                            .add(
                                egui::Label::new(RichText::new(ph::X).color(pal.muted))
                                    .sense(Sense::click()),
                            )
                            .on_hover_text("Clear")
                            .clicked()
                        {
                            text.clear();
                        }
                    } else if let Some(k) = key_hint {
                        kbd(ui, pal, k);
                    }
                });
                out = Some(resp);
            });
        });
    match out {
        Some(r) => r,
        None => ui.label(""),
    }
}

/// A key cap like `⌘R`.
pub fn kbd(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), body(size::CAPTION), pal.muted);
    let pad = vec2(5.0, 1.5);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(radius::SM),
        pal.raised,
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );
    ui.painter().galley(rect.min + pad, galley, pal.muted);
    resp
}
