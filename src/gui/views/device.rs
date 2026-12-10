//! Device detail: header with key numbers, and tabs for the diff, the
//! compliance results, the sanitized config and the session log.

use eframe::egui::{
    self, pos2, vec2, Align, Align2, CornerRadius, Layout, Margin, Rect, RichText, Sense, Stroke,
    Ui,
};

use super::{credentials, devices, diff, fmt_ms};
use crate::engine::DeviceReport;
use crate::gui::app::AppData;
use crate::gui::highlight;
use crate::gui::history;
use crate::gui::icons::ph;
use crate::gui::model::{self, StatusKey};
use crate::gui::state::{Action, DeviceTab, UiState};
use crate::gui::theme::{body, medium, mono, radius, size, space, strong, Palette};
use crate::gui::widgets::{self, cmd_key};
use crate::inventory::Device;
use crate::phase::Phase;

pub fn show(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let Some(name) = st.selected.clone() else {
        return;
    };
    let Some(device) = data.device(&name) else {
        return;
    };

    egui::SidePanel::left("device_sidebar")
        .resizable(true)
        .default_width(290.0)
        .width_range(220.0..=460.0)
        .frame(
            egui::Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border)),
        )
        .show_inside(ui, |ui| devices::compact_list(ui, pal, data, st, actions));

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(pal.bg).inner_margin(Margin {
            left: space::XL as i8,
            right: space::XL as i8,
            top: space::L as i8 + 4,
            bottom: space::M as i8,
        }))
        .show_inside(ui, |ui| {
            let report = data.run.reports.get(&name);
            header(ui, pal, data, st, actions, device, report);
            ui.add_space(space::L);
            tabs(ui, pal, st, report);
            ui.add_space(space::M);
            let Some(report) = report else {
                not_checked(ui, pal, data, actions, &name);
                return;
            };
            match st.tab {
                DeviceTab::Diff => diff::show(ui, pal, data, st, actions, device, report),
                DeviceTab::Compliance => compliance_tab(ui, pal, data, st, actions, device, report),
                DeviceTab::Config => config_tab(ui, pal, st, actions, report),
                DeviceTab::Log => log_tab(ui, pal, data, actions, report),
            }
        });
}

fn header(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
    device: &Device,
    report: Option<&DeviceReport>,
) {
    let key = data.run.key_of(&device.name);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::M;
        // Leave room for the status badge and the button on the right; a
        // long name ends in "…" (full name on hover) instead of pushing the
        // rest of the page off the window.
        let measure = |text: String, font: egui::FontId| {
            ui.painter().layout_no_wrap(text, font, pal.text).size().x
        };
        let badge_w = measure(
            format!("{}  {}", crate::gui::icons::status(key), key.badge()),
            strong(12.5),
        ) + 20.0;
        let button_w = measure(
            format!("{}  Update golden…", ph::FLOPPY_DISK),
            medium(size::BODY),
        ) + 40.0;
        let phase_w = data.run.active_phase(&device.name).map_or(0.0, |p| {
            measure(format!("{}…", p.label()), body(size::BODY)) + 14.0 + 2.0 * space::M
        });
        let room =
            (ui.available_width() - badge_w - button_w - phase_w - 3.0 * space::M).max(120.0);
        let title = widgets::elided(
            ui.painter(),
            device.name.clone(),
            strong(size::H1),
            pal.text,
            room,
        );
        let cut = title.size().x + 1.0
            < ui.painter()
                .layout_no_wrap(device.name.clone(), strong(size::H1), pal.text)
                .size()
                .x;
        let resp = ui.add(egui::Label::new(title).selectable(false));
        if cut {
            resp.on_hover_text(&device.name);
        }
        widgets::status_badge(ui, pal, key, pal.bg, true);
        if let Some(phase) = data.run.active_phase(&device.name) {
            ui.add(egui::Spinner::new().size(14.0).color(pal.accent_text));
            ui.label(RichText::new(format!("{}…", phase.label())).color(pal.accent_text));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            let idle = data.job.is_none();
            if ui
                .add_enabled_ui(idle, |ui| {
                    widgets::secondary_button(ui, pal, ph::FLOPPY_DISK, "Update golden…")
                })
                .inner
                .on_hover_text("Save this device's current config as its golden file (asks first)")
                .clicked()
            {
                actions.push(Action::AskUpdateGolden(vec![device.name.clone()]));
            }
        });
    });
    ui.add_space(space::XS);
    let ws = data.ws.as_deref();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::L;
        let meta = |ui: &mut Ui, icon: &str, text: String, monospace: bool| {
            let font = if monospace {
                mono(size::SMALL)
            } else {
                body(size::SMALL)
            };
            // Each item stays on one line; the row wraps between items.
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{icon} {text}"))
                        .font(font)
                        .color(pal.muted),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
        };
        meta(ui, ph::GLOBE_SIMPLE, device.address(), true);
        if let Some(w) = ws {
            let via = crate::logins::via(w, device);
            if !via.is_empty() {
                meta(ui, ph::ARROWS_LEFT_RIGHT, format!("via {via}"), false);
            }
        }
        meta(
            ui,
            ph::FACTORY,
            model::vendor_name(device).to_string(),
            false,
        );
        let golden = ws
            .map(|w| w.store.display(&device.golden))
            .unwrap_or_else(|| device.golden.clone());
        meta(ui, ph::FILE_TEXT, golden, true);
        if !device.tags.is_empty() {
            meta(ui, ph::TAG, device.tags.join(", "), false);
        }
        if let Some(ws) = ws {
            let creds = credentials(data, ws, device);
            let missing = creds.iter().filter(|f| f.is_problem()).count();
            let unchecked = creds
                .iter()
                .filter(|f| f.state == crate::secrets::CheckState::NotChecked)
                .count();
            let (text, color) = if missing > 0 {
                (format!("credentials: {missing} missing"), pal.drift)
            } else if unchecked > 0 {
                (format!("credentials: {unchecked} not checked"), pal.muted)
            } else {
                ("credentials ready".to_string(), pal.ok)
            };
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{} {text}", ph::KEY))
                        .font(body(size::SMALL))
                        .color(color),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            )
            .on_hover_ui(|ui| {
                ui.label(
                    RichText::new("Where each login comes from (values are never shown)")
                        .color(pal.muted),
                );
                for f in &creds {
                    let (icon, text, c) = super::cred_view(f, pal);
                    ui.label(
                        RichText::new(format!("{icon} {}: {text}", super::cred_label(f))).color(c),
                    );
                }
            });
        }
    });
    ui.add_space(space::M);

    // Key numbers; they move to a second row in a narrow window.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::S, space::S);
        let tile = |ui: &mut Ui, label: &str, value: String, color: egui::Color32| {
            // A frame cannot be wrapped after the fact, so measure it and
            // start a new row when it would not fit on this one.
            let need = 28.0
                + space::S
                + ui.painter()
                    .layout_no_wrap(label.to_uppercase(), medium(size::CAPTION), pal.muted)
                    .size()
                    .x
                + ui.painter()
                    .layout_no_wrap(value.clone(), strong(size::H2), color)
                    .size()
                    .x;
            if ui.available_size_before_wrap().x < need
                && ui.cursor().left() > ui.max_rect().left() + 1.0
            {
                ui.end_row();
            }
            egui::Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(radius::LG))
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(label.to_uppercase())
                                .font(medium(size::CAPTION))
                                .color(pal.muted),
                        )
                        .wrap_mode(egui::TextWrapMode::Extend),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(value).font(strong(size::H2)).color(color))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
        };
        if let Some(r) = report {
            let (drift, dc) = if r.golden_missing {
                ("no golden".to_string(), pal.drift)
            } else if let Some(d) = &r.diff {
                if d.added + d.removed == 0 {
                    ("none".to_string(), pal.ok)
                } else {
                    (format!("+{} −{}", d.added, d.removed), pal.drift)
                }
            } else {
                ("—".to_string(), pal.muted)
            };
            tile(ui, "Drift", drift, dc);
            let passed = r.rules_passed();
            let rc = if r.error.is_some() {
                pal.muted
            } else if passed < r.rules.len() {
                pal.key(StatusKey::Compliance)
            } else {
                pal.ok
            };
            let rules = if r.error.is_some() {
                "—".to_string()
            } else {
                format!("{passed} / {}", r.rules.len())
            };
            tile(ui, "Rules passed", rules, rc);
            tile(
                ui,
                "Ignored lines",
                r.ignored_lines.len().to_string(),
                pal.text,
            );
            tile(ui, "Checked in", fmt_ms(r.elapsed_ms), pal.text);
        }
    });
    if let Some(r) = report {
        if let Some(err) = &r.error {
            ui.add_space(space::M);
            widgets::banner(
                ui,
                pal,
                widgets::BannerKind::Error,
                "Could not check this device",
                err,
                None,
            );
        }
        for w in &r.warnings {
            ui.add_space(space::S);
            widgets::banner(ui, pal, widgets::BannerKind::Warning, "Warning", w, None);
        }
    }
    let _ = st;
}

fn tabs(ui: &mut Ui, pal: &Palette, st: &mut UiState, report: Option<&DeviceReport>) {
    let diff_n = report
        .and_then(|r| r.diff.as_ref())
        .map_or(0, |d| d.added + d.removed);
    let fail_n = report.map_or(0, |r| r.rules.len() - r.rules_passed());
    let list = [
        (
            DeviceTab::Diff,
            ph::GIT_DIFF,
            "Diff",
            (diff_n > 0).then(|| diff_n.to_string()),
        ),
        (
            DeviceTab::Compliance,
            ph::SHIELD_CHECK,
            "Compliance",
            (fail_n > 0).then(|| format!("{fail_n} failed")),
        ),
        (DeviceTab::Config, ph::FILE_CODE, "Config", None),
        (DeviceTab::Log, ph::TERMINAL_WINDOW, "Session log", None),
    ];
    let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    ui.painter().line_segment(
        [strip.left_bottom(), strip.right_bottom()],
        Stroke::new(1.0_f32, pal.border),
    );
    let mut x = strip.left();
    for (tab, icon, label, badge) in list {
        let text = format!("{icon}  {label}");
        let g = ui
            .painter()
            .layout_no_wrap(text, medium(size::BODY), pal.text);
        let bw = badge.as_ref().map_or(0.0, |b| {
            ui.painter()
                .layout_no_wrap(b.clone(), medium(size::CAPTION), pal.text)
                .size()
                .x
                + 16.0
        });
        let w = g.size().x + 24.0 + bw;
        let r = Rect::from_min_size(pos2(x, strip.top()), vec2(w, strip.height()));
        let resp = ui.interact(r, ui.id().with(("tab", label)), Sense::click());
        let active = st.tab == tab;
        let color = if active || resp.hovered() {
            pal.text
        } else {
            pal.muted
        };
        ui.painter().galley_with_override_text_color(
            pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0),
            g.clone(),
            color,
        );
        if let Some(b) = badge {
            let br = Rect::from_min_size(
                pos2(r.left() + 18.0 + g.size().x, r.center().y - 9.0),
                vec2(bw - 6.0, 18.0),
            );
            let c = if tab == DeviceTab::Diff {
                pal.drift
            } else {
                pal.key(StatusKey::Compliance)
            };
            ui.painter()
                .rect_filled(br, CornerRadius::same(radius::PILL), pal.tinted(c, pal.bg));
            ui.painter().text(
                br.center(),
                Align2::CENTER_CENTER,
                b,
                medium(size::CAPTION),
                c,
            );
        }
        if active {
            let line = Rect::from_min_max(
                pos2(r.left() + 8.0, r.bottom() - 2.0),
                pos2(r.right() - 8.0, r.bottom()),
            );
            ui.painter()
                .rect_filled(line, CornerRadius::same(1), pal.accent_text);
        }
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            st.tab = tab;
        }
        x += w;
    }
}

fn not_checked(ui: &mut Ui, pal: &Palette, data: &AppData, actions: &mut Vec<Action>, name: &str) {
    if let Some(phase) = data.run.active_phase(name) {
        let steps = Phase::ALL;
        ui.add_space(space::XL);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(28.0).color(pal.accent_text));
            ui.add_space(space::M);
            ui.label(
                RichText::new(format!("{}…", phase.label()))
                    .font(strong(size::H2))
                    .color(pal.text),
            );
            ui.add_space(space::S);
            let line: Vec<String> = steps
                .iter()
                .map(|s| {
                    if *s == phase {
                        format!("[{}]", s.label())
                    } else {
                        s.label().to_string()
                    }
                })
                .collect();
            ui.label(
                RichText::new(line.join("  →  "))
                    .font(body(size::SMALL))
                    .color(pal.muted),
            );
        });
        return;
    }
    if widgets::empty_state(
        ui,
        pal,
        ph::CIRCLE_DASHED,
        pal.muted,
        "Not checked yet",
        "Run a check to see this device's diff, compliance results and config.",
        data.job
            .is_none()
            .then_some((ph::PLAY, "Run check", Some(&*format!("{}R", cmd_key())))),
    ) {
        actions.push(Action::RunCheck);
    }
}

// ------------------------------------------------------------ compliance --

fn compliance_tab(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
    device: &Device,
    report: &DeviceReport,
) {
    if report.error.is_some() {
        widgets::empty_state(
            ui,
            pal,
            ph::PLUGS,
            pal.key(StatusKey::Error),
            "Rules not evaluated",
            "The device could not be reached, so its config was not checked.",
            None,
        );
        return;
    }
    let all_rules = data
        .ws
        .as_deref()
        .map(|w| w.compliance.rules.as_slice())
        .unwrap_or(&[]);
    if all_rules.is_empty() {
        widgets::empty_state(
            ui,
            pal,
            ph::SHIELD,
            pal.muted,
            "No compliance rules",
            "Add [[rule]] entries to the compliance file to check configs against policy.",
            None,
        );
        return;
    }
    let highlight = st.highlight_rule.clone();
    egui::ScrollArea::vertical()
        .id_salt("rules")
        .auto_shrink(false)
        .show(ui, |ui| {
            widgets::card_frame(pal)
                .inner_margin(Margin::same(0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut ordered: Vec<&crate::compliance::RuleResult> =
                        report.rules.iter().collect();
                    ordered.sort_by_key(|r| r.passed);
                    for r in ordered {
                        let hl = highlight.as_deref() == Some(r.name.as_str());
                        let fill = if hl {
                            Palette::mix(pal.accent, pal.surface, 0.14)
                        } else {
                            pal.surface
                        };
                        let resp = egui::Frame::new()
                            .fill(fill)
                            .inner_margin(Margin::symmetric(16, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    pass_badge(ui, pal, Some(r.passed));
                                    ui.add_space(space::S);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(&r.name)
                                                    .font(medium(size::BODY))
                                                    .color(pal.text),
                                            );
                                            ui.label(
                                                RichText::new(r.mode.label())
                                                    .font(body(size::CAPTION))
                                                    .color(pal.muted),
                                            );
                                        });
                                        if let Some(d) = &r.description {
                                            ui.label(
                                                RichText::new(d)
                                                    .font(body(size::SMALL))
                                                    .color(pal.muted),
                                            );
                                        }
                                        ui.label(
                                            RichText::new(format!("/{}/", r.pattern))
                                                .font(mono(size::SMALL))
                                                .color(pal.syn_string),
                                        );
                                        if !r.passed {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    RichText::new(&r.detail)
                                                        .font(body(size::SMALL))
                                                        .color(pal.text),
                                                );
                                                if let Some(line) = model::detail_line(&r.detail) {
                                                    if widgets::link_button(
                                                        ui,
                                                        pal,
                                                        &format!(
                                                            "Show line {line} in config {}",
                                                            ph::ARROW_RIGHT
                                                        ),
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.push(Action::ShowConfigLine(line));
                                                    }
                                                }
                                            });
                                        }
                                    });
                                });
                            });
                        if hl && st.highlight_rule.is_some() {
                            resp.response.scroll_to_me(Some(Align::Center));
                        }
                        let r = resp.response.rect;
                        ui.painter().line_segment(
                            [r.left_bottom(), r.right_bottom()],
                            Stroke::new(1.0_f32, pal.border),
                        );
                    }
                    // Rules scoped to other vendors.
                    let vid = model::vendor_id(device);
                    for rule in all_rules
                        .iter()
                        .filter(|x| !report.rules.iter().any(|r| r.name == x.name))
                    {
                        egui::Frame::new()
                            .inner_margin(Margin::symmetric(16, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    pass_badge(ui, pal, None);
                                    ui.add_space(space::S);
                                    ui.label(
                                        RichText::new(&rule.name)
                                            .font(body(size::BODY))
                                            .color(pal.muted),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "only for {} (this is {vid})",
                                            rule.vendors.join(", ")
                                        ))
                                        .font(body(size::CAPTION))
                                        .color(pal.faint),
                                    );
                                });
                            });
                    }
                });
        });
    // Scroll to the highlighted rule once.
    if st.highlight_rule.is_some() {
        st.highlight_rule = None;
    }
}

/// PASS / FAIL / N/A with icon and text.
pub fn pass_badge(ui: &mut Ui, pal: &Palette, passed: Option<bool>) {
    let (icon, text, color) = match passed {
        Some(true) => (ph::CHECK, "PASS", pal.ok),
        Some(false) => (ph::X, "FAIL", pal.key(StatusKey::Compliance)),
        None => (ph::MINUS, "N/A", pal.muted),
    };
    let g = ui
        .painter()
        .layout_no_wrap(format!("{icon} {text}"), strong(11.0), color);
    let (rect, _) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(radius::PILL),
        pal.tinted(color, pal.surface),
        Stroke::new(1.0_f32, Palette::mix(color, pal.surface, 0.35)),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - g.size() / 2.0, g, color);
}

// ---------------------------------------------------------------- config --

fn config_tab(
    ui: &mut Ui,
    pal: &Palette,
    st: &mut UiState,
    actions: &mut Vec<Action>,
    report: &DeviceReport,
) {
    if report.running.is_empty() {
        widgets::empty_state(
            ui,
            pal,
            ph::FILE_DASHED,
            pal.muted,
            "No config",
            "The device could not be reached, so there is no config to show.",
            None,
        );
        return;
    }
    let lines: Vec<&str> = report.running.lines().collect();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        let mut focus = std::mem::take(&mut st.config.focus_search);
        widgets::search_field(ui, pal, &mut st.config.search, "Search config", Some(&format!("{}F", cmd_key())), 260.0, &mut focus);
        let q = st.config.search.to_lowercase();
        if !q.is_empty() {
            let hits = lines.iter().filter(|l| l.to_lowercase().contains(&q)).count();
            ui.label(RichText::new(format!("{hits} matching lines")).font(body(size::SMALL)).color(pal.muted));
        }
        ui.checkbox(&mut st.persisted.show_ignored, format!("Show ignored dynamic lines ({})", report.ignored_lines.len()))
            .on_hover_text("Lines removed before diffing (timestamps, counters, uptime…), with their line number in the raw output");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, pal, ph::COPY, "Copy").clicked() {
                actions.push(Action::Copy(report.running.clone(), "Config copied".into()));
            }
            ui.label(RichText::new(format!("{} lines · sanitized", lines.len())).font(body(size::SMALL)).color(pal.muted));
        });
    });
    ui.add_space(space::S);
    if st.persisted.show_ignored && !report.ignored_lines.is_empty() {
        egui::Frame::new()
            .fill(pal.sunken)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(radius::MD))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("IGNORED (not compared)")
                        .font(medium(size::CAPTION))
                        .color(pal.muted),
                );
                egui::ScrollArea::vertical()
                    .id_salt("ignored")
                    .max_height(90.0)
                    .show(ui, |ui| {
                        for (no, text) in &report.ignored_lines {
                            ui.label(
                                RichText::new(format!("{no:>5}  {text}"))
                                    .font(mono(size::SMALL))
                                    .color(pal.faint),
                            );
                        }
                    });
            });
        ui.add_space(space::S);
    }
    code_view(
        ui,
        pal,
        "config_view",
        &lines,
        &st.config.search.to_lowercase(),
        st.config.highlight_line,
        st.config.scroll_to_line.take(),
    );
}

/// Line-numbered, highlighted, virtualised text.
fn code_view(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    lines: &[&str],
    query: &str,
    highlight_line: Option<usize>,
    scroll_to: Option<usize>,
) {
    let row_h = 19.0;
    let font = mono(size::MONO);
    egui::Frame::new()
        .fill(pal.sunken)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius::LG))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            egui::ScrollArea::both()
                .id_salt(id)
                .auto_shrink(false)
                .show_rows(ui, row_h, lines.len(), |ui, range| {
                    if let Some(n) = scroll_to {
                        let top = ui.max_rect().top()
                            + (n.saturating_sub(1) as f32 - range.start as f32) * row_h;
                        ui.scroll_to_rect(
                            Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(10.0, row_h)),
                            Some(Align::Center),
                        );
                    }
                    for i in range {
                        let line = lines[i];
                        let job = highlight::line_job(line, pal, &font, pal.text);
                        let galley = ui.fonts(|f| f.layout_job(job));
                        let w = (galley.size().x + 70.0).max(width);
                        let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                        let p = ui.painter();
                        let hit = !query.is_empty() && line.to_lowercase().contains(query);
                        if highlight_line == Some(i + 1) {
                            p.rect_filled(rect, 0, Palette::mix(pal.accent, pal.sunken, 0.22));
                            p.rect_filled(
                                Rect::from_min_size(rect.min, vec2(3.0, row_h)),
                                0,
                                pal.accent_text,
                            );
                        } else if hit {
                            p.rect_filled(rect, 0, pal.hit_bg);
                        }
                        p.text(
                            pos2(rect.left() + 48.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            (i + 1).to_string(),
                            font.clone(),
                            pal.faint,
                        );
                        p.galley(
                            pos2(rect.left() + 62.0, rect.center().y - galley.size().y / 2.0),
                            galley,
                            pal.text,
                        );
                    }
                });
        });
}

// ------------------------------------------------------------------- log --

fn log_phase(line: &str) -> Phase {
    let l = line.to_lowercase();
    if l.contains("sanitized") || l.starts_with("diff") || l.contains("diff:") {
        Phase::Comparing
    } else if l.contains("tcp connected")
        || l.contains("handshake")
        || l.contains("host key")
        || l.contains("replaying")
        || l.starts_with("note:")
        || l.contains("connect")
    {
        Phase::Connecting
    } else if l.contains("auth")
        || l.contains("login")
        || l.contains("password")
        || l.contains("keyboard-interactive")
        || l.contains("publickey")
    {
        Phase::Authenticating
    } else if l.contains("error") {
        Phase::Done
    } else {
        Phase::Fetching
    }
}

fn log_tab(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    actions: &mut Vec<Action>,
    report: &DeviceReport,
) {
    if report.log.is_empty() {
        widgets::empty_state(
            ui,
            pal,
            ph::TERMINAL_WINDOW,
            pal.muted,
            "No session log",
            "Nothing was recorded for this device.",
            None,
        );
        return;
    }
    let times = data.run.phase_times.get(&report.name);
    let time_of = |p: Phase| -> Option<u64> {
        let t = times?;
        t.iter()
            .rev()
            .find(|(x, _)| *x == p)
            .or_else(|| t.iter().rev().find(|(x, _)| *x <= p))
            .map(|(_, ms)| *ms)
    };
    ui.horizontal(|ui| {
        // Button first, so the caption gets only the room that is left and
        // ends in "…" instead of running under it.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, pal, ph::COPY, "Copy log").clicked() {
                actions.push(Action::Copy(
                    report.log.join("\n"),
                    "Session log copied".into(),
                ));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{} lines · times show when the dashboard saw each phase start (UTC)",
                            report.log.len()
                        ))
                        .font(body(size::SMALL))
                        .color(pal.muted),
                    )
                    .truncate(),
                );
            });
        });
    });
    ui.add_space(space::S);
    egui::Frame::new()
        .fill(pal.sunken)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius::LG))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("log")
                .auto_shrink(false)
                .show(ui, |ui| {
                    for line in &report.log {
                        let phase = log_phase(line);
                        let stamp = time_of(phase)
                            .map(history::format_clock)
                            .unwrap_or_else(|| "--:--:--.---".into());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(
                                RichText::new(stamp)
                                    .font(mono(size::SMALL))
                                    .color(pal.faint),
                            );
                            let color = if line.to_lowercase().contains("error") {
                                pal.key(StatusKey::Error)
                            } else {
                                pal.text
                            };
                            ui.label(RichText::new(line).font(mono(size::SMALL)).color(color));
                        });
                    }
                });
        });
}
