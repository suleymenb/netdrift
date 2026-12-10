//! Saved runs: trend chart, timeline with per-device status changes, and a
//! comparison of an earlier run with the latest one.

use eframe::egui::{self, vec2, Align, CornerRadius, Layout, Margin, RichText, Stroke, Ui};
use egui_plot::{Line, Plot, PlotPoints};

use super::{fmt_ms, page, page_title, plural};
use crate::engine::Status;
use crate::gui::app::AppData;
use crate::gui::history::{self, HistoryRun};
use crate::gui::icons::{self, ph};
use crate::gui::model::StatusKey;
use crate::gui::state::{Action, UiState};
use crate::gui::theme::{body, medium, mono, radius, size, space, strong, Palette};
use crate::gui::widgets;

pub fn show(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::ScrollArea::vertical()
        .id_salt("history_scroll")
        .auto_shrink(false)
        .show(ui, |ui| page(ui, |ui| body_ui(ui, pal, data, st, actions)));
}

fn status_text(pal: &Palette, s: Option<Status>) -> RichText {
    match s {
        Some(s) => {
            let k = StatusKey::from(s);
            RichText::new(format!("{} {}", icons::status(k), k.badge()))
                .font(medium(size::SMALL))
                .color(pal.key(k))
        }
        None => RichText::new("— not in run")
            .font(body(size::SMALL))
            .color(pal.muted),
    }
}

fn body_ui(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let h = &data.history;
    let location = match &h.dir {
        Some(d) => format!(
            "Saved in {} (last {} runs)",
            crate::store::pretty_path(d),
            history::LIMIT
        ),
        None => "Built-in samples: history is kept in memory only".to_string(),
    };
    page_title(ui, pal, "History", &location);
    ui.add_space(space::L);
    for e in &h.load_errors {
        widgets::banner(
            ui,
            pal,
            widgets::BannerKind::Warning,
            "A history file could not be read",
            e,
            None,
        );
        ui.add_space(space::S);
    }
    if h.runs.is_empty() {
        if widgets::empty_state(
            ui,
            pal,
            ph::CLOCK_COUNTER_CLOCKWISE,
            pal.accent_text,
            "No history yet",
            "Every finished check is saved as JSON in .netdrift/history/ next to the inventory, so you can see trends and compare runs.",
            data.job.is_none().then_some((ph::PLAY, "Run check", None)),
        ) {
            actions.push(Action::RunCheck);
        }
        return;
    }

    // ---- trend
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_title(
            ui,
            pal,
            "Trend",
            Some(&format!(
                "{} · devices per status",
                plural(h.runs.len(), "run", "runs")
            )),
        );
        ui.add_space(space::S);
        let runs = &h.runs;
        let series = |key: StatusKey| -> PlotPoints {
            runs.iter()
                .enumerate()
                .map(|(i, r)| [i as f64, r.counts.get(key) as f64])
                .collect()
        };
        let ids: Vec<u64> = runs.iter().map(|r| r.id).collect();
        let fmt_ids = ids.clone();
        // Legend above the chart, so it never covers a line.
        let keys = [
            StatusKey::Ok,
            StatusKey::Drift,
            StatusKey::Compliance,
            StatusKey::Error,
        ];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::L;
            for key in keys {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        crate::gui::icons::status(key),
                        key.label()
                    ))
                    .font(body(size::SMALL))
                    .color(pal.key(key)),
                );
            }
        });
        ui.add_space(space::S);
        // One date label per ~110 px, so neighbours never touch.
        let fit = (ui.available_width() / 110.0).floor().max(1.0);
        let step = (runs.len() as f32 / fit).ceil().max(1.0) as usize;
        let count = runs.len();
        Plot::new("trend")
            .height(220.0)
            .allow_drag(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .include_y(0.0)
            .show_background(false)
            .x_grid_spacer(move |_| {
                (0..count)
                    .step_by(step)
                    .map(|i| egui_plot::GridMark {
                        value: i as f64,
                        step_size: step as f64,
                    })
                    .collect()
            })
            .x_axis_formatter(move |mark, _| {
                let i = mark.value.round();
                if (mark.value - i).abs() > 0.01 || i < 0.0 {
                    return String::new();
                }
                fmt_ids
                    .get(i as usize)
                    .map(|id| history::format_utc(*id)[5..16].to_string())
                    .unwrap_or_default()
            })
            .label_formatter(move |name, v| {
                let i = v.x.round().max(0.0) as usize;
                let when = ids
                    .get(i)
                    .map(|id| history::format_utc(*id))
                    .unwrap_or_default();
                if name.is_empty() {
                    when
                } else {
                    format!("{name}: {:.0}\n{when}", v.y)
                }
            })
            .show(ui, |plot| {
                for key in keys {
                    plot.line(
                        Line::new(series(key))
                            .name(key.label())
                            .color(pal.key(key))
                            .width(2.0_f32),
                    );
                }
            });
    });
    ui.add_space(space::L);

    // ---- compare
    let latest = h.latest();
    if let (Some(id), Some(latest)) = (st.history_compare, latest) {
        if let Some(before) = h.get(id) {
            compare_card(ui, pal, st, actions, before, latest);
            ui.add_space(space::L);
        } else {
            st.history_compare = None;
        }
    }

    // ---- timeline
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_title(ui, pal, "Timeline", Some("newest first"));
        ui.add_space(space::S);
        let runs: Vec<&HistoryRun> = h.runs.iter().rev().collect();
        for (k, run) in runs.iter().enumerate() {
            let prev = runs.get(k + 1).copied();
            let changes = prev.map(|p| history::changes(p, run)).unwrap_or_default();
            let expanded = st.history_expanded.contains(&run.id);
            egui::Frame::new()
                .inner_margin(Margin::symmetric(4, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::M;
                        // Dot on the line.
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
                        let c = if run.counts.failures() == 0 {
                            pal.ok
                        } else {
                            pal.drift
                        };
                        ui.painter().circle_filled(r.center(), 5.0, c);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(
                                RichText::new(history::format_utc(run.id))
                                    .font(medium(size::BODY))
                                    .color(pal.text),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {}",
                                    history::relative(run.id, data.now_ms),
                                    run.mode.label(),
                                    fmt_ms(run.elapsed_ms)
                                ))
                                .font(body(size::CAPTION))
                                .color(pal.muted),
                            );
                        });
                        ui.add_space(space::M);
                        for key in [
                            StatusKey::Ok,
                            StatusKey::Drift,
                            StatusKey::Compliance,
                            StatusKey::Error,
                        ] {
                            let n = run.counts.get(key);
                            let color = if n == 0 { pal.faint } else { pal.key(key) };
                            ui.label(
                                RichText::new(format!("{} {n}", icons::status(key)))
                                    .font(medium(size::SMALL))
                                    .color(color),
                            )
                            .on_hover_text(key.label());
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if k > 0
                                && widgets::ghost_button(
                                    ui,
                                    pal,
                                    ph::ARROWS_LEFT_RIGHT,
                                    "Compare with latest",
                                )
                                .clicked()
                            {
                                st.history_compare = Some(run.id);
                            }
                            if !changes.is_empty() {
                                let label = format!(
                                    "{} {}",
                                    if expanded {
                                        ph::CARET_DOWN
                                    } else {
                                        ph::CARET_RIGHT
                                    },
                                    plural(changes.len(), "change", "changes")
                                );
                                if widgets::link_button(ui, pal, &label).clicked() {
                                    if expanded {
                                        st.history_expanded.remove(&run.id);
                                    } else {
                                        st.history_expanded.insert(run.id);
                                    }
                                }
                            } else if prev.is_some() {
                                ui.label(
                                    RichText::new("no status changes")
                                        .font(body(size::SMALL))
                                        .color(pal.faint),
                                );
                            }
                        });
                    });
                    if expanded {
                        egui::Frame::new()
                            .fill(pal.sunken)
                            .corner_radius(CornerRadius::same(radius::MD))
                            .inner_margin(Margin::symmetric(12, 8))
                            .outer_margin(Margin {
                                left: 24,
                                right: 0,
                                top: 6,
                                bottom: 0,
                            })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for c in changes.iter().take(40) {
                                    ui.horizontal(|ui| {
                                        let resp = widgets::link_button(ui, pal, &c.device);
                                        if resp.clicked() {
                                            actions.push(Action::OpenDevice(c.device.clone()));
                                        }
                                        ui.label(status_text(pal, c.before));
                                        ui.label(RichText::new(ph::ARROW_RIGHT).color(pal.muted));
                                        ui.label(status_text(pal, c.after));
                                    });
                                }
                                if changes.len() > 40 {
                                    ui.label(
                                        RichText::new(format!("+ {} more", changes.len() - 40))
                                            .color(pal.muted),
                                    );
                                }
                            });
                    }
                });
            let r = ui.min_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(r.left(), ui.cursor().top()),
                    egui::pos2(r.right(), ui.cursor().top()),
                ],
                Stroke::new(1.0_f32, pal.border),
            );
        }
    });
    ui.add_space(space::XL);
}

fn compare_card(
    ui: &mut Ui,
    pal: &Palette,
    st: &mut UiState,
    actions: &mut Vec<Action>,
    before: &HistoryRun,
    latest: &HistoryRun,
) {
    let rows = history::compare(before, latest);
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            widgets::section_title(
                ui,
                pal,
                "Compare",
                Some(&format!(
                    "{}  →  latest ({})",
                    history::format_utc(before.id),
                    history::format_utc(latest.id)
                )),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, pal, ph::X, "Close comparison", false).clicked() {
                    st.history_compare = None;
                }
            });
        });
        ui.add_space(space::S);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XL;
            for key in [
                StatusKey::Ok,
                StatusKey::Drift,
                StatusKey::Compliance,
                StatusKey::Error,
            ] {
                let (a, b) = (before.counts.get(key), latest.counts.get(key));
                let delta = b as i64 - a as i64;
                let d = match delta {
                    0 => "±0".to_string(),
                    d if d > 0 => format!("+{d}"),
                    d => format!("{d}"),
                };
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("{} {}", icons::status(key), key.label()))
                            .font(medium(size::CAPTION))
                            .color(pal.key(key)),
                    );
                    ui.label(
                        RichText::new(format!("{a} → {b}  ({d})"))
                            .font(strong(size::BODY))
                            .color(pal.text),
                    );
                });
            }
        });
        ui.add_space(space::M);
        if rows.is_empty() {
            ui.label(
                RichText::new(format!("{} Nothing changed between these runs.", ph::CHECK))
                    .color(pal.ok),
            );
            return;
        }
        egui::Grid::new("compare_grid")
            .num_columns(5)
            .spacing(vec2(24.0, 6.0))
            .striped(true)
            .show(ui, |ui| {
                for t in [
                    "DEVICE",
                    "BEFORE",
                    "NOW",
                    "NEWLY FAILING RULES",
                    "FIXED RULES",
                ] {
                    ui.label(
                        RichText::new(t)
                            .font(medium(size::CAPTION))
                            .color(pal.muted),
                    );
                }
                ui.end_row();
                for c in &rows {
                    if widgets::link_button(ui, pal, &c.device).clicked() {
                        actions.push(Action::OpenDevice(c.device.clone()));
                    }
                    ui.label(status_text(pal, c.before.as_ref().map(|d| d.status)));
                    ui.label(status_text(pal, c.after.as_ref().map(|d| d.status)));
                    let drift = |d: &Option<history::HistoryDevice>| {
                        d.as_ref().map_or((0, 0), |d| (d.added, d.removed))
                    };
                    let nf = if c.new_failures.is_empty() {
                        let (a, r) = drift(&c.after);
                        if a + r > 0 {
                            format!("drift +{a} −{r}")
                        } else {
                            "—".into()
                        }
                    } else {
                        c.new_failures.join(", ")
                    };
                    ui.label(RichText::new(nf).font(body(size::SMALL)).color(
                        if c.new_failures.is_empty() {
                            pal.muted
                        } else {
                            pal.key(StatusKey::Compliance)
                        },
                    ));
                    let fx = if c.fixed.is_empty() {
                        "—".to_string()
                    } else {
                        c.fixed.join(", ")
                    };
                    ui.label(RichText::new(fx).font(mono(size::SMALL)).color(
                        if c.fixed.is_empty() {
                            pal.muted
                        } else {
                            pal.ok
                        },
                    ));
                    ui.end_row();
                }
            });
    });
}
