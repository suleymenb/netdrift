//! Devices × rules matrix with PASS / FAIL / not-applicable cells. A click
//! opens that device on the rule.

use eframe::egui::{
    self, epaint::TextShape, pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, RichText,
    Sense, Stroke, Ui,
};

use super::{page, page_title, plural};
use crate::compliance::Rule;
use crate::gui::app::AppData;
use crate::gui::icons::ph;
use crate::gui::model::{self, Cell, StatusKey};
use crate::gui::state::{Action, UiState};
use crate::gui::theme::{body, medium, size, space, Palette};
use crate::gui::widgets;
use crate::inventory::Device;

fn cell_style(pal: &Palette, c: Cell) -> (&'static str, egui::Color32, &'static str) {
    match c {
        Cell::Pass => (ph::CHECK, pal.ok, "PASS"),
        Cell::Fail => (ph::X, pal.key(StatusKey::Compliance), "FAIL"),
        Cell::NotApplicable => (ph::MINUS, pal.faint, "not applicable"),
        Cell::Unknown => (ph::CIRCLE_DASHED, pal.faint, "not evaluated"),
    }
}

fn paint_cell(ui: &Ui, pal: &Palette, rect: Rect, c: Cell, hovered: bool) {
    let (icon, color, _) = cell_style(pal, c);
    let p = ui.painter();
    let inner = rect.shrink(2.0);
    let fill = match c {
        Cell::Pass => pal.tinted(pal.ok, pal.surface),
        Cell::Fail => Palette::mix(pal.key(StatusKey::Compliance), pal.surface, 0.28),
        _ => pal.surface,
    };
    p.rect_filled(inner, CornerRadius::same(4), fill);
    if hovered {
        p.rect_stroke(
            inner,
            CornerRadius::same(4),
            Stroke::new(1.5_f32, pal.accent_text),
            egui::StrokeKind::Inside,
        );
    }
    p.text(
        inner.center(),
        Align2::CENTER_CENTER,
        icon,
        body((rect.height() * 0.55).min(15.0)),
        color,
    );
}

/// Device rows sorted worst first (most failing rules), then by name.
fn rows<'a>(
    data: &'a AppData,
    rules: &[Rule],
    query: &str,
    only_failing: bool,
) -> Vec<(&'a Device, usize)> {
    let q = query.trim().to_lowercase();
    let mut v: Vec<(&Device, usize)> = data
        .devices()
        .iter()
        .filter(|d| {
            q.is_empty()
                || d.name.to_lowercase().contains(&q)
                || model::vendor_name(d).to_lowercase().contains(&q)
        })
        .map(|d| {
            let r = data.run.reports.get(&d.name);
            let fails = rules
                .iter()
                .filter(|rule| model::cell(d, r, rule) == Cell::Fail)
                .count();
            (d, fails)
        })
        .filter(|(_, f)| !only_failing || *f > 0)
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
    v
}

fn tooltip(ui: &mut Ui, pal: &Palette, data: &AppData, d: &Device, rule: &Rule, c: Cell) {
    let (icon, color, text) = cell_style(pal, c);
    ui.label(
        RichText::new(format!("{} · {}", d.name, rule.name))
            .font(medium(size::BODY))
            .color(pal.text),
    );
    ui.label(RichText::new(format!("{icon} {text}")).color(color));
    if let Some(res) = data
        .run
        .reports
        .get(&d.name)
        .and_then(|r| r.rules.iter().find(|x| x.name == rule.name))
    {
        if !res.passed {
            ui.label(
                RichText::new(&res.detail)
                    .font(body(size::SMALL))
                    .color(pal.muted),
            );
        }
    }
    if c == Cell::NotApplicable && !rule.vendors.is_empty() {
        ui.label(
            RichText::new(format!("Rule applies to: {}", rule.vendors.join(", ")))
                .font(body(size::SMALL))
                .color(pal.muted),
        );
    }
}

pub fn show(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let rules: &[Rule] = data
        .ws
        .as_deref()
        .map(|w| w.compliance.rules.as_slice())
        .unwrap_or(&[]);
    let list = rows(data, rules, &st.matrix_query, st.matrix_only_failing);
    page(ui, |ui| {
        let fails: usize = list.iter().map(|(_, f)| *f).sum();
        page_title(
            ui,
            pal,
            "Compliance",
            &format!(
                "{} × {} · {} failing checks",
                plural(rules.len(), "rule", "rules"),
                plural(data.devices().len(), "device", "devices"),
                fails
            ),
        );
        ui.add_space(space::M);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            let mut focus = false;
            widgets::search_field(
                ui,
                pal,
                &mut st.matrix_query,
                "Filter devices or vendors",
                None,
                260.0,
                &mut focus,
            );
            if widgets::chip(
                ui,
                pal,
                Some((ph::FUNNEL, pal.muted)),
                "Only failing devices",
                None,
                st.matrix_only_failing,
            )
            .clicked()
            {
                st.matrix_only_failing = !st.matrix_only_failing;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::M;
                for c in [Cell::Unknown, Cell::NotApplicable, Cell::Fail, Cell::Pass] {
                    let (icon, color, text) = cell_style(pal, c);
                    ui.label(
                        RichText::new(format!("{icon} {text}"))
                            .font(body(size::SMALL))
                            .color(if c == Cell::NotApplicable || c == Cell::Unknown {
                                pal.muted
                            } else {
                                color
                            }),
                    );
                }
            });
        });
    });

    egui::Frame::new()
        .inner_margin(egui::Margin { left: space::XL as i8, right: space::XL as i8, top: 0, bottom: space::M as i8 })
        .show(ui, |ui| {
            if rules.is_empty() {
                widgets::empty_state(ui, pal, ph::SHIELD, pal.muted, "No compliance rules", "Add [[rule]] entries to the compliance file (or pass --compliance) to see a matrix here.", None);
                return;
            }
            if list.is_empty() {
                let text = if st.matrix_only_failing { "No device fails a rule. Nice." } else { "No device matches the filter." };
                widgets::empty_state(ui, pal, ph::SHIELD_CHECK, pal.ok, "Nothing to show", text, None);
                return;
            }
            widgets::card_frame(pal).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                grid(ui, pal, data, rules, &list, actions, 30.0, None);
            });
        });
}

/// Compact version for the overview.
pub fn mini(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    actions: &mut Vec<Action>,
    max_rows: usize,
) {
    let rules: &[Rule] = data
        .ws
        .as_deref()
        .map(|w| w.compliance.rules.as_slice())
        .unwrap_or(&[]);
    if rules.is_empty() {
        ui.label(RichText::new("No compliance rules defined.").color(pal.muted));
        return;
    }
    let list = rows(data, rules, "", false);
    grid(ui, pal, data, rules, &list, actions, 22.0, Some(max_rows));
}

#[allow(clippy::too_many_arguments)]
fn grid(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    rules: &[Rule],
    list: &[(&Device, usize)],
    actions: &mut Vec<Action>,
    cell: f32,
    max_rows: Option<usize>,
) {
    let name_w = if cell > 24.0 { 220.0 } else { 160.0 };
    let header_h = if cell > 24.0 { 130.0 } else { 96.0 };
    let total_w = name_w + cell * rules.len() as f32 + 60.0;
    let label_font = body(if cell > 24.0 {
        size::SMALL
    } else {
        size::CAPTION
    });
    egui::ScrollArea::horizontal()
        .id_salt(("matrix_h", cell as i32))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_min_width(total_w.min(ui.available_width().max(total_w)));
            // Rotated rule names.
            let (hrect, _) = ui.allocate_exact_size(vec2(total_w, header_h), Sense::hover());
            for (j, rule) in rules.iter().enumerate() {
                let x = hrect.left() + name_w + cell * j as f32 + cell / 2.0;
                // At 45 degrees a label rises by (width + height) / sqrt 2; keep it
                // inside the header so it never reaches the card title above.
                let room = (header_h - 8.0) * std::f32::consts::SQRT_2 - label_font.size * 1.4;
                let galley = widgets::elided(
                    ui.painter(),
                    rule.name.clone(),
                    label_font.clone(),
                    pal.muted,
                    room,
                );
                let angle = -std::f32::consts::FRAC_PI_4;
                let pos = pos2(x - 4.0, hrect.bottom() - 4.0);
                ui.painter()
                    .add(TextShape::new(pos, galley, pal.muted).with_angle(angle));
                // Failing count under the label.
                let fails = list
                    .iter()
                    .filter(|(d, _)| {
                        model::cell(d, data.run.reports.get(&d.name), rule) == Cell::Fail
                    })
                    .count();
                let r = Rect::from_center_size(pos2(x, hrect.bottom() - 4.0), vec2(cell, 8.0));
                let hover = ui.interact(
                    r.expand2(vec2(0.0, 30.0)).translate(vec2(0.0, -30.0)),
                    ui.id().with(("rule_h", j, cell as i32)),
                    Sense::hover(),
                );
                hover.on_hover_ui(|ui| {
                    ui.label(RichText::new(&rule.name).font(medium(size::BODY)));
                    if let Some(d) = &rule.description {
                        ui.label(d);
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} {} /{}/",
                            rule.mode.label(),
                            ph::DOT,
                            rule.pattern
                        ))
                        .color(pal.muted),
                    );
                    ui.label(format!("{fails} failing"));
                });
            }
            if cell > 24.0 {
                // A row of failure counts per rule.
                let (crect, _) = ui.allocate_exact_size(vec2(total_w, 20.0), Sense::hover());
                ui.painter().text(
                    crect.left_center() + vec2(4.0, 0.0),
                    Align2::LEFT_CENTER,
                    "FAILING",
                    medium(size::CAPTION),
                    pal.muted,
                );
                for (j, rule) in rules.iter().enumerate() {
                    let fails = list
                        .iter()
                        .filter(|(d, _)| {
                            model::cell(d, data.run.reports.get(&d.name), rule) == Cell::Fail
                        })
                        .count();
                    let x = crect.left() + name_w + cell * j as f32 + cell / 2.0;
                    let color = if fails > 0 {
                        pal.key(StatusKey::Compliance)
                    } else {
                        pal.faint
                    };
                    ui.painter().text(
                        pos2(x, crect.center().y),
                        Align2::CENTER_CENTER,
                        fails.to_string(),
                        medium(size::CAPTION),
                        color,
                    );
                }
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let shown = max_rows.map_or(list.len(), |m| m.min(list.len()));
            let mut body_rows = |ui: &mut Ui, range: std::ops::Range<usize>| {
                for i in range {
                    let (d, fails) = list[i];
                    let (row, _) = ui.allocate_exact_size(vec2(total_w, cell), Sense::hover());
                    if i % 2 == 1 {
                        ui.painter().rect_filled(
                            Rect::from_min_size(
                                row.min,
                                vec2(name_w + cell * rules.len() as f32, cell),
                            ),
                            0,
                            Palette::mix(pal.hover, pal.surface, 0.5),
                        );
                    }
                    let name_rect = Rect::from_min_size(row.min, vec2(name_w - 8.0, cell));
                    let key = data.run.key_of(&d.name);
                    let nresp = ui.interact(
                        name_rect,
                        ui.id().with(("mrow", i, cell as i32)),
                        Sense::click(),
                    );
                    let p = ui.painter().with_clip_rect(name_rect);
                    widgets::paint_status_icon(
                        &p,
                        pos2(row.left() + 10.0, row.center().y),
                        key,
                        pal,
                    );
                    let color = if nresp.hovered() {
                        pal.accent_text
                    } else {
                        pal.text
                    };
                    let g = widgets::elided(
                        &p,
                        d.name.clone(),
                        label_font.clone(),
                        color,
                        name_w - 34.0,
                    );
                    p.galley(
                        pos2(row.left() + 24.0, row.center().y - g.size().y / 2.0),
                        g,
                        color,
                    );
                    if nresp
                        .on_hover_text(format!("{} · {} failing rules", d.name, fails))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        actions.push(Action::OpenDeviceTab(
                            d.name.clone(),
                            crate::gui::state::DeviceTab::Compliance,
                        ));
                    }
                    let report = data.run.reports.get(&d.name);
                    for (j, rule) in rules.iter().enumerate() {
                        let r = Rect::from_min_size(
                            pos2(row.left() + name_w + cell * j as f32, row.top()),
                            vec2(cell, cell),
                        );
                        if !ui.is_rect_visible(r) {
                            continue;
                        }
                        let c = model::cell(d, report, rule);
                        let resp = ui.interact(
                            r,
                            ui.id().with(("mcell", i, j, cell as i32)),
                            Sense::click(),
                        );
                        paint_cell(ui, pal, r, c, resp.hovered());
                        let resp = resp.on_hover_ui(|ui| tooltip(ui, pal, data, d, rule, c));
                        if resp.clicked() && c != Cell::NotApplicable {
                            actions.push(Action::OpenRule {
                                device: d.name.clone(),
                                rule: rule.name.clone(),
                            });
                        }
                    }
                    if fails > 0 {
                        let x = row.left() + name_w + cell * rules.len() as f32 + 10.0;
                        ui.painter().text(
                            pos2(x, row.center().y),
                            Align2::LEFT_CENTER,
                            format!("{fails}"),
                            medium(size::SMALL),
                            pal.key(StatusKey::Compliance),
                        );
                    }
                }
            };
            if max_rows.is_some() {
                body_rows(ui, 0..shown);
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("matrix_v")
                    .auto_shrink([false, false])
                    .show_rows(ui, cell, list.len(), |ui, range| body_rows(ui, range));
            }
            if max_rows.is_some() && list.len() > shown {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("+ {} more devices", list.len() - shown))
                        .font(body(size::SMALL))
                        .color(pal.muted),
                );
            }
        });
}
