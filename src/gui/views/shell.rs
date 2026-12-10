//! The frame around every view: top bar, navigation rail, status bar.

use eframe::egui::{
    self, pos2, vec2, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke,
};

use super::{fmt_ms, plural};
use crate::engine::Mode;
use crate::gui::app::AppData;
use crate::gui::icons::{self, ph};
use crate::gui::jobs::JobKind;
use crate::gui::model::StatusKey;
use crate::gui::state::{Action, ExportKind, UiState, View};
use crate::gui::theme::{body, medium, mono, radius, size, space, strong, Palette};
use crate::gui::widgets::{self, cmd_key};

pub fn top_bar(
    ctx: &egui::Context,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::TopBottomPanel::top("top_bar")
        .exact_height(54.0)
        .frame(
            Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(space::L as i8, 0)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Brand.
                let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(radius::MD), pal.accent);
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    ph::PULSE,
                    body(17.0),
                    pal.on_accent,
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new("netdrift")
                        .font(strong(size::TITLE))
                        .color(pal.text),
                );
                ui.add_space(space::M);
                let (sep, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
                ui.painter().rect_filled(sep, 0, pal.border);
                ui.add_space(space::M);

                // Inventory.
                match data.ws.as_deref() {
                    Some(ws) => {
                        let name = std::path::Path::new(&ws.inventory_label)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| ws.inventory_label.clone());
                        ui.label(
                            RichText::new(ph::FOLDER_SIMPLE)
                                .font(body(15.0))
                                .color(pal.muted),
                        );
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add_space(9.0);
                            ui.label(RichText::new(name).font(medium(size::BODY)).color(pal.text));
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    ws.inventory_label,
                                    plural(ws.inventory.devices.len(), "device", "devices")
                                ))
                                .font(body(size::CAPTION))
                                .color(pal.muted),
                            );
                        })
                        .response
                        .on_hover_text(format!(
                            "Inventory: {}\nCompliance rules: {}",
                            ws.inventory_label, ws.compliance_label
                        ));
                    }
                    None => {
                        ui.label(
                            RichText::new(format!("{} No inventory loaded", ph::WARNING))
                                .color(pal.drift),
                        );
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    more_menu(ui, pal, data, st, actions);
                    let running = data.job.is_some();
                    if running {
                        if widgets::secondary_button(ui, pal, ph::STOP, "Cancel").clicked() {
                            actions.push(Action::CancelJob);
                        }
                        let done = data.run.done_count();
                        let total = data.job.map_or(0, |j| j.total).max(1);
                        let label = match data.job.map(|j| j.kind) {
                            Some(JobKind::Golden) => "Updating golden…".to_string(),
                            _ => format!("{done} / {total}"),
                        };
                        ui.label(
                            RichText::new(label)
                                .font(medium(size::SMALL))
                                .color(pal.muted),
                        );
                        let frac = if data.job.map(|j| j.kind) == Some(JobKind::Golden) {
                            0.5
                        } else {
                            done as f32 / total as f32
                        };
                        widgets::progress_bar(ui, pal, frac, 120.0, 6.0);
                        ui.add(egui::Spinner::new().size(16.0).color(pal.accent_text));
                    } else {
                        let enabled = data.ws.is_some();
                        let hint = format!("{}R", cmd_key());
                        let resp = ui
                            .add_enabled_ui(enabled, |ui| {
                                widgets::primary_button(ui, pal, ph::PLAY, "Run check", Some(&hint))
                            })
                            .inner;
                        if resp
                            .on_hover_text(match st.persisted.mode() {
                                Mode::Mock => {
                                    "Check every device against its golden config (mock data)"
                                }
                                Mode::Live => "Connect to every device over SSH and check it",
                            })
                            .clicked()
                        {
                            actions.push(Action::RunCheck);
                        }
                    }
                    ui.add_space(space::S);
                    let sel = usize::from(st.persisted.live);
                    let changed = ui
                        .add_enabled_ui(!running, |ui| {
                            widgets::segmented(
                                ui,
                                pal,
                                "mode",
                                &[(ph::FLASK, "Mock"), (ph::BROADCAST, "Live")],
                                sel,
                            )
                        })
                        .inner;
                    if let Some(i) = changed {
                        actions.push(Action::SetMode(if i == 1 {
                            Mode::Live
                        } else {
                            Mode::Mock
                        }));
                    }
                    if widgets::icon_button(
                        ui,
                        pal,
                        ph::MAGNIFYING_GLASS,
                        &format!("Command palette ({}K)", cmd_key()),
                        false,
                    )
                    .clicked()
                    {
                        actions.push(Action::OpenPalette);
                    }
                });
            });
        });
}

fn more_menu(
    ui: &mut egui::Ui,
    pal: &Palette,
    data: &AppData,
    st: &UiState,
    actions: &mut Vec<Action>,
) {
    let idle = data.job.is_none() && data.ws.is_some();
    let has_report = data.run.summary.is_some();
    ui.menu_button(
        RichText::new(ph::DOTS_THREE)
            .font(body(20.0))
            .color(pal.muted),
        |ui| {
            ui.set_min_width(250.0);
            let item = |ui: &mut egui::Ui, icon: &str, text: &str, enabled: bool| {
                ui.add_enabled(
                    enabled,
                    egui::Button::new(
                        RichText::new(format!("{icon}   {text}")).font(body(size::BODY)),
                    )
                    .frame(false),
                )
                .clicked()
            };
            if item(ui, ph::FILE_CODE, "Export JSON report", has_report) {
                actions.push(Action::Export(ExportKind::Json));
                ui.close_menu();
            }
            if item(ui, ph::FILE_HTML, "Export HTML report", has_report) {
                actions.push(Action::Export(ExportKind::Html));
                ui.close_menu();
            }
            ui.separator();
            let selected = st.selected.clone().filter(|_| st.detail_open);
            if let Some(name) = selected {
                if item(
                    ui,
                    ph::FLOPPY_DISK,
                    &format!("Update golden for {name}…"),
                    idle,
                ) {
                    actions.push(Action::AskUpdateGolden(vec![name]));
                    ui.close_menu();
                }
            }
            if item(
                ui,
                ph::FLOPPY_DISK_BACK,
                "Update golden for all devices…",
                idle,
            ) {
                actions.push(Action::AskUpdateGolden(Vec::new()));
                ui.close_menu();
            }
            ui.separator();
            if item(
                ui,
                ph::DOWNLOAD_SIMPLE,
                "Import devices (NetBox, Nautobot, CSV, Ansible)…",
                true,
            ) {
                actions.push(Action::OpenImport);
                ui.close_menu();
            }
            if item(
                ui,
                ph::ARROW_CLOCKWISE,
                "Reload inventory and rules",
                data.job.is_none(),
            ) {
                actions.push(Action::Reload);
                ui.close_menu();
            }
            if item(
                ui,
                ph::COMMAND,
                &format!("Command palette   {}K", cmd_key()),
                true,
            ) {
                actions.push(Action::OpenPalette);
                ui.close_menu();
            }
            if item(ui, ph::KEYBOARD, "Keyboard shortcuts   ?", true) {
                actions.push(Action::ToggleShortcuts);
                ui.close_menu();
            }
        },
    )
    .response
    .on_hover_text("More actions");
}

pub fn rail(
    ctx: &egui::Context,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::SidePanel::left("rail")
        .exact_width(72.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(8, 12)),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let counts = data.run.counts(data.devices());
            for view in View::ALL {
                let active = st.persisted.view == view;
                let (rect, resp) = ui.allocate_exact_size(vec2(56.0, 54.0), Sense::click());
                let hover =
                    ui.ctx()
                        .animate_bool_with_time(resp.id, resp.hovered() || active, 0.12);
                let p = ui.painter();
                if hover > 0.0 {
                    let fill = if active {
                        Palette::mix(pal.accent, pal.surface, 0.16)
                    } else {
                        Palette::mix(pal.hover, pal.surface, hover)
                    };
                    p.rect_filled(rect, CornerRadius::same(radius::LG), fill);
                }
                if active {
                    let bar = egui::Rect::from_min_size(
                        pos2(rect.left() - 8.0, rect.top() + 14.0),
                        vec2(3.0, 26.0),
                    );
                    p.rect_filled(bar, CornerRadius::same(2), pal.accent_text);
                }
                let color = if active { pal.accent_text } else { pal.muted };
                p.text(
                    rect.center() - vec2(0.0, 8.0),
                    Align2::CENTER_CENTER,
                    icons::view(view),
                    body(21.0),
                    color,
                );
                p.text(
                    rect.center() + vec2(0.0, 14.0),
                    Align2::CENTER_CENTER,
                    view.label(),
                    medium(10.5),
                    if active { pal.text } else { pal.muted },
                );
                // Attention dot on Devices / Compliance.
                let badge = match view {
                    View::Devices => counts.failures(),
                    View::Compliance => counts.compliance,
                    _ => 0,
                };
                if badge > 0 {
                    let c = pos2(rect.center().x + 13.0, rect.top() + 9.0);
                    let color = if view == View::Compliance {
                        pal.key(StatusKey::Compliance)
                    } else {
                        pal.drift
                    };
                    p.circle_filled(c, 4.0, color);
                }
                let shortcut = View::ALL.iter().position(|v| *v == view).unwrap_or(0) + 1;
                if resp
                    .on_hover_text(format!("{}  ({}{shortcut})", view.label(), cmd_key()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(Action::SetView(view));
                }
            }
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                if widgets::icon_button(
                    ui,
                    pal,
                    ph::QUESTION,
                    "Keyboard shortcuts (?)",
                    st.show_shortcuts,
                )
                .clicked()
                {
                    actions.push(Action::ToggleShortcuts);
                }
                let current = st.persisted.theme;
                let next = current.next();
                let tip = format!(
                    "Theme: {} (click for {}; all themes are in Settings)",
                    current.label(),
                    next.label()
                );
                if widgets::icon_button(ui, pal, current.icon(), &tip, false).clicked() {
                    actions.push(Action::SetTheme(next));
                }
            });
        });
}

pub fn status_bar(
    ctx: &egui::Context,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::TopBottomPanel::bottom("status_bar")
        .exact_height(30.0)
        .frame(
            Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(space::M as i8, 0)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = space::M;
                let small = body(size::SMALL);
                let sep = |ui: &mut egui::Ui| {
                    ui.label(RichText::new("·").font(body(size::SMALL)).color(pal.faint));
                };
                if let Some(job) = data.job {
                    ui.add(egui::Spinner::new().size(12.0).color(pal.accent_text));
                    let text = match job.kind {
                        JobKind::Check => format!(
                            "Checking {} of {} devices…",
                            data.run.done_count(),
                            job.total
                        ),
                        JobKind::Golden => format!("Saving golden configs for {}…", plural(job.total, "device", "devices")),
                    };
                    ui.label(RichText::new(text).font(small.clone()).color(pal.text));
                    sep(ui);
                    ui.label(
                        RichText::new(format!("{:.1} s", job.started.elapsed().as_secs_f32()))
                            .font(small.clone())
                            .color(pal.muted),
                    );
                } else if let Some(summary) = &data.run.summary {
                    let failures = summary.failures();
                    let (icon, color, text) = if failures == 0 {
                        (ph::CHECK_CIRCLE, pal.ok, format!("All {} devices OK", summary.devices.len()))
                    } else {
                        (
                            ph::WARNING_CIRCLE,
                            pal.drift,
                            format!("{} of {} need attention", failures, plural(summary.devices.len(), "device", "devices")),
                        )
                    };
                    ui.label(RichText::new(format!("{icon} {text}")).font(medium(size::SMALL)).color(color));
                    sep(ui);
                    ui.label(
                        RichText::new(format!("exit {}", summary.exit_code()))
                            .font(mono(size::SMALL))
                            .color(pal.muted),
                    )
                    .on_hover_text("Exit code `netdrift check` returns for this result (0 = all OK, 1 = something needs attention)");
                    sep(ui);
                    ui.label(RichText::new(fmt_ms(summary.elapsed_ms)).font(small.clone()).color(pal.muted));
                    sep(ui);
                    ui.label(RichText::new(summary.mode.label()).font(small.clone()).color(pal.muted));
                    if data.run.cancelled {
                        sep(ui);
                        ui.label(RichText::new("last check cancelled").font(small.clone()).color(pal.drift));
                    }
                } else if data.run.cancelled {
                    ui.label(RichText::new(format!("{} Check cancelled", ph::STOP_CIRCLE)).font(small.clone()).color(pal.muted));
                } else {
                    ui.label(RichText::new(format!("{} Ready", ph::CIRCLE)).font(small.clone()).color(pal.muted));
                    sep(ui);
                    ui.label(RichText::new(st.persisted.mode().label()).font(small.clone()).color(pal.muted));
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    let device = st.selected.as_deref().filter(|_| st.detail_open);
                    let cmd = data.cli_command(st.persisted.mode(), &st.settings, device);
                    if widgets::icon_button(ui, pal, ph::COPY, "Copy the command", false).clicked() {
                        actions.push(Action::Copy(cmd.clone(), "Command copied".into()));
                    }
                    let zoom = ui.ctx().zoom_factor();
                    if (zoom - 1.0).abs() > 0.01 {
                        ui.label(RichText::new(format!("{:.0}%", zoom * 100.0)).font(small).color(pal.faint))
                            .on_hover_text(format!("UI scale ({}+ / {}−, {}0 to reset)", cmd_key(), cmd_key(), cmd_key()));
                    }
                    // Whatever room the status text on the left leaves; a long
                    // command ends in "…" and is shown in full on hover.
                    let room = (ui.available_width() - space::L).max(0.0);
                    let g = widgets::elided(ui.painter(), format!("$ {cmd}"), mono(size::SMALL), pal.muted, room);
                    if room > 40.0 {
                        ui.add(egui::Label::new(g).selectable(false))
                            .on_hover_text(format!("The same check from a terminal:\n$ {cmd}"));
                    }
                });
            });
        });
}
