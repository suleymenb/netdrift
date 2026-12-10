//! Start screen: summary cards, needs attention, compliance matrix and
//! breakdowns by vendor and tag.

use eframe::egui::{self, pos2, vec2, Align, Align2, Layout, RichText, Sense, Ui};

use super::{compliance_matrix, fmt_ms, page, page_title, plural, stacked_bar};
use crate::gui::app::AppData;
use crate::gui::history;
use crate::gui::icons::{self, ph};
use crate::gui::model::{self, StatusKey};
use crate::gui::state::{Action, UiState, View};
use crate::gui::theme::{body, medium, size, space, strong, Palette};
use crate::gui::widgets::{self, cmd_key};

pub fn show(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::ScrollArea::vertical()
        .id_salt("overview_scroll")
        .auto_shrink(false)
        .show(ui, |ui| {
            page(ui, |ui| body_ui(ui, pal, data, st, actions));
        });
}

fn body_ui(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let devices = data.devices();
    let counts = data.run.counts(devices);
    let sub = match (&data.run.summary, data.run.finished_at_ms) {
        _ if data.run.running => {
            format!("Checking {} of {}…", data.run.done_count(), devices.len())
        }
        (Some(s), Some(at)) => format!(
            "Last check {} · {} mode · took {}",
            history::relative(at, data.now_ms),
            s.mode.label(),
            fmt_ms(s.elapsed_ms)
        ),
        _ => "No check has run yet".to_string(),
    };
    page_title(ui, pal, "Overview", &sub);
    ui.add_space(space::L);

    if devices.is_empty() {
        widgets::empty_state(
            ui,
            pal,
            ph::HARD_DRIVES,
            pal.muted,
            "The inventory has no devices",
            "Add [[device]] entries to the inventory file, then press Reload in the … menu.",
            None,
        );
        return;
    }

    // ---- summary cards
    let gap = space::M;
    let n = 6.0;
    let width = ((ui.available_width() - gap * (n - 1.0)) / n).max(120.0);
    let checked = counts.checked();
    let pct = |v: usize| {
        if checked == 0 {
            "—".to_string()
        } else {
            format!("{:.0}% of checked", v as f32 * 100.0 / checked as f32)
        }
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let total_sub = if counts.pending > 0 {
            format!("{} not checked", counts.pending)
        } else {
            "all checked".into()
        };
        if widgets::stat_card(
            ui,
            pal,
            width,
            ph::HARD_DRIVES,
            "Devices",
            &devices.len().to_string(),
            &total_sub,
            pal.accent_text,
            false,
            true,
        )
        .on_hover_text("Show all devices")
        .clicked()
        {
            st.filters.clear();
            actions.push(Action::SetView(View::Devices));
        }
        for key in [
            StatusKey::Ok,
            StatusKey::Drift,
            StatusKey::Compliance,
            StatusKey::Error,
        ] {
            let v = counts.get(key);
            let selected = st.filters.statuses.len() == 1 && st.filters.statuses.contains(&key);
            let label = match key {
                StatusKey::Compliance => "Compliance",
                k => k.label(),
            };
            if widgets::stat_card(
                ui,
                pal,
                width,
                icons::status(key),
                label,
                &v.to_string(),
                &pct(v),
                pal.key(key),
                selected,
                true,
            )
            .on_hover_text(format!("Show {} devices", key.label().to_lowercase()))
            .clicked()
            {
                actions.push(Action::ShowStatus(key));
            }
        }
        let (value, sub) = match (data.run.finished_at_ms, &data.run.summary) {
            (Some(at), Some(s)) => (
                format!("{} UTC", &history::format_clock(at)[..5]),
                format!(
                    "{} · {}",
                    history::relative(at, data.now_ms),
                    fmt_ms(s.elapsed_ms)
                ),
            ),
            _ if data.run.running => ("…".into(), "running now".into()),
            _ => ("—".into(), format!("{}R to run", cmd_key())),
        };
        widgets::stat_card(
            ui,
            pal,
            width,
            ph::CLOCK,
            "Last run",
            &value,
            &sub,
            pal.muted,
            false,
            false,
        );
    });
    ui.add_space(space::L);

    if data.run.running {
        widgets::card_frame(pal).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(16.0).color(pal.accent_text));
                ui.label(
                    RichText::new(format!(
                        "Checking {} of {} devices",
                        data.run.done_count(),
                        devices.len()
                    ))
                    .font(medium(size::BODY))
                    .color(pal.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::secondary_button(ui, pal, ph::STOP, "Cancel").clicked() {
                        actions.push(Action::CancelJob);
                    }
                    let w = (ui.available_width() - space::L).max(80.0);
                    widgets::progress_bar(
                        ui,
                        pal,
                        data.run.done_count() as f32 / devices.len().max(1) as f32,
                        w,
                        6.0,
                    );
                });
            });
        });
        ui.add_space(space::L);
    }

    // ---- two columns
    let total_w = ui.available_width();
    let left_w = ((total_w - space::L) * 0.6).floor();
    let right_w = total_w - space::L - left_w;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::L;
        ui.allocate_ui_with_layout(vec2(left_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(left_w);
            attention(ui, pal, data, actions);
            ui.add_space(space::L);
            widgets::card_frame(pal).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    widgets::section_title(
                        ui,
                        pal,
                        "Compliance matrix",
                        Some("worst devices first"),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::link_button(
                            ui,
                            pal,
                            &format!("Open full matrix {}", ph::ARROW_RIGHT),
                        )
                        .clicked()
                        {
                            actions.push(Action::SetView(View::Compliance));
                        }
                    });
                });
                ui.add_space(space::S);
                compliance_matrix::mini(ui, pal, data, actions, 10);
            });
        });
        ui.allocate_ui_with_layout(vec2(right_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(right_w);
            breakdown_card(ui, pal, data, st, actions, false);
            ui.add_space(space::L);
            breakdown_card(ui, pal, data, st, actions, true);
        });
    });
    ui.add_space(space::XL);
}

fn attention(ui: &mut Ui, pal: &Palette, data: &AppData, actions: &mut Vec<Action>) {
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let worst = model::needs_attention(data.run.reports.values());
        widgets::section_title(
            ui,
            pal,
            "Needs attention",
            Some(&if worst.is_empty() { String::new() } else { plural(worst.len(), "device", "devices") }),
        );
        ui.add_space(space::S);
        if data.run.reports.is_empty() {
            let clicked = widgets::empty_state(
                ui,
                pal,
                ph::PLAY_CIRCLE,
                pal.accent_text,
                if data.run.running { "Checking devices…" } else { "No results yet" },
                "Devices that drift from their golden config, fail a rule or cannot be reached show up here.",
                (!data.run.running).then_some((ph::PLAY, "Run check", None)),
            );
            if clicked {
                actions.push(Action::RunCheck);
            }
            ui.add_space(space::L);
            return;
        }
        if worst.is_empty() {
            widgets::empty_state(
                ui,
                pal,
                ph::CHECK_CIRCLE,
                pal.ok,
                "Everything matches",
                "Every checked device matches its golden config and passes all rules.",
                None,
            );
            ui.add_space(space::L);
            return;
        }
        let shown = 8;
        for r in worst.iter().take(shown) {
            let key = StatusKey::from(r.status);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 6, pal.hover);
            }
            let p = ui.painter();
            let cy = rect.center().y;
            widgets::paint_status_icon(p, pos2(rect.left() + 14.0, cy), key, pal);
            // Right side first: status word and vendor, measured so the
            // text on the left can be shortened to fit beside them.
            let status = p.layout_no_wrap(key.badge().to_string(), medium(size::CAPTION), pal.key(key));
            let vendor = widgets::elided(p, r.vendor_name.clone(), body(size::CAPTION), pal.muted, rect.width() * 0.3);
            let mut right = rect.right() - 12.0;
            right -= vendor.size().x;
            p.galley(pos2(right, cy - vendor.size().y / 2.0), vendor, pal.muted);
            right -= space::M + status.size().x;
            p.galley(pos2(right, cy - status.size().y / 2.0), status, pal.key(key));
            let left = rect.left() + 32.0;
            let text_w = (right - space::L - left).max(0.0);
            let name = widgets::elided(p, r.name.clone(), medium(size::BODY), pal.text, text_w);
            let reason = model::reason(r);
            let reason_g = widgets::elided(p, reason.clone(), body(size::SMALL), pal.muted, text_w);
            let truncated = reason_g.size().x + 1.0 < p.layout_no_wrap(reason.clone(), body(size::SMALL), pal.muted).size().x;
            let gap = 2.0;
            let top = cy - (name.size().y + gap + reason_g.size().y) / 2.0;
            let name_h = name.size().y;
            p.galley(pos2(left, top), name, pal.text);
            p.galley(pos2(left, top + name_h + gap), reason_g, pal.muted);
            let resp = if truncated { resp.on_hover_text(reason) } else { resp };
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.push(Action::OpenDevice(r.name.clone()));
            }
        }
        if worst.len() > shown {
            ui.add_space(space::XS);
            if widgets::link_button(ui, pal, &format!("Show all {} {}", worst.len(), ph::ARROW_RIGHT)).clicked() {
                actions.push(Action::SetView(View::Devices));
            }
        }
    });
}

fn breakdown_card(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
    by_tag: bool,
) {
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_title(ui, pal, if by_tag { "By tag" } else { "By vendor" }, None);
        ui.add_space(space::S);
        let rows = model::breakdown(data.devices(), &data.run, by_tag);
        if rows.is_empty() {
            ui.label(RichText::new("No tags in this inventory").color(pal.muted));
            return;
        }
        let max = 8;
        for (name, counts) in rows.iter().take(max) {
            let w = ui.available_width();
            let resp = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    let (r, _) = ui.allocate_exact_size(vec2(w * 0.42, 20.0), Sense::hover());
                    ui.painter().with_clip_rect(r).text(
                        r.left_center(),
                        Align2::LEFT_CENTER,
                        name,
                        body(size::SMALL),
                        pal.text,
                    );
                    let bar_w = (w * 0.58 - 48.0).max(40.0);
                    stacked_bar(ui, pal, counts, bar_w, 8.0);
                    ui.label(
                        RichText::new(format!("{}", counts.total()))
                            .font(strong(size::SMALL))
                            .color(pal.muted),
                    );
                })
                .response
                .interact(Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{} failing of {} — click to filter the device list",
                    counts.failures(),
                    counts.total()
                ));
            if resp.clicked() {
                st.filters.clear();
                if by_tag {
                    st.filters.tags.insert(name.clone());
                } else if let Some(d) = data
                    .devices()
                    .iter()
                    .find(|d| model::vendor_name(d) == name)
                {
                    st.filters.vendors.insert(model::vendor_id(d));
                }
                actions.push(Action::SetView(View::Devices));
            }
        }
        if rows.len() > max {
            ui.label(
                RichText::new(format!("+ {} more", rows.len() - max))
                    .font(body(size::SMALL))
                    .color(pal.muted),
            );
        }
    });
}
