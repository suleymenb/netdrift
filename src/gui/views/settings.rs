//! Settings: run options (edited in memory, optionally saved to the
//! inventory), appearance, where each login comes from and whether it
//! resolves (never the values), files, and licences.

use eframe::egui::{self, vec2, Align, Layout, RichText, Ui};

use super::{cred_label, cred_view, credentials, page, page_title};
use crate::gui::app::AppData;
use crate::gui::export;
use crate::gui::icons::ph;
use crate::gui::state::{Action, ThemePref, UiState};
use crate::gui::theme::{body, medium, mono, size, space, Palette};
use crate::gui::widgets::{self, cmd_key};

pub fn show(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    egui::ScrollArea::vertical()
        .id_salt("settings_scroll")
        .auto_shrink(false)
        .show(ui, |ui| page(ui, |ui| body_ui(ui, pal, data, st, actions)));
}

fn body_ui(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    page_title(
        ui,
        pal,
        "Settings",
        "Run options apply to the next check. Appearance is remembered on this computer.",
    );
    ui.add_space(space::L);
    let Some(ws) = data.ws.as_deref() else { return };
    let col_w = ((ui.available_width() - space::L) / 2.0).floor();

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::L;
        ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(col_w);
            run_card(ui, pal, data, st, actions);
            ui.add_space(space::L);
            appearance_card(ui, pal, st, actions);
        });
        ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(col_w);
            files_card(ui, pal, data, actions);
            ui.add_space(space::L);
            about_card(ui, pal);
        });
    });
    ui.add_space(space::L);

    // Credentials table.
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            widgets::section_title(
                ui,
                pal,
                "Live credentials",
                Some("source of each login and jump host login · values are never shown"),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = data.secrets_checking;
                let text = if busy { "Checking…" } else { "Check secrets" };
                let resp = ui
                    .add_enabled_ui(!busy, |ui| {
                        widgets::secondary_button(ui, pal, ph::KEY, text)
                    })
                    .inner
                    .on_hover_text(
                        "Fetch every secret reference now (env, file, keychain, Vault, 1Password) \
                         to see whether it resolves. Values stay in memory and are never shown.",
                    );
                if resp.clicked() {
                    actions.push(Action::CheckSecrets);
                }
            });
        });
        ui.add_space(space::S);
        let devices = data.devices();
        if devices.is_empty() {
            ui.label(RichText::new("No devices.").color(pal.muted));
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let row_h = 28.0;
        egui::ScrollArea::vertical()
            .id_salt("creds")
            .max_height(340.0)
            .auto_shrink([false, true])
            .show_rows(ui, row_h, devices.len(), |ui, range| {
                for i in range {
                    let d = &devices[i];
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), row_h),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_height(row_h);
                            ui.spacing_mut().item_spacing.x = space::L;
                            let (r, _) =
                                ui.allocate_exact_size(vec2(200.0, row_h), egui::Sense::hover());
                            ui.painter().with_clip_rect(r).text(
                                r.left_center(),
                                egui::Align2::LEFT_CENTER,
                                &d.name,
                                medium(size::SMALL),
                                pal.text,
                            );
                            let fields = credentials(data, ws, d);
                            let via = crate::logins::via(ws, d);
                            let count = |pred: &dyn Fn(&crate::logins::FieldStatus) -> bool| {
                                fields.iter().filter(|f| pred(f)).count()
                            };
                            let problems = count(&|f| f.is_problem());
                            let unchecked =
                                count(&|f| f.state == crate::secrets::CheckState::NotChecked);
                            let resolved =
                                count(&|f| f.state == crate::secrets::CheckState::Resolved);
                            let mut chips =
                                vec![(ph::CHECK_CIRCLE, format!("{resolved} resolved"), pal.ok)];
                            if unchecked > 0 {
                                chips.push((
                                    ph::MINUS_CIRCLE,
                                    format!("{unchecked} not checked"),
                                    pal.muted,
                                ));
                            }
                            if problems > 0 {
                                chips.push((
                                    ph::WARNING_CIRCLE,
                                    format!("{problems} missing"),
                                    pal.drift,
                                ));
                            }
                            let mut resp = None;
                            for (icon, text, color) in chips {
                                let r = ui.label(
                                    RichText::new(format!("{icon} {text}"))
                                        .font(mono(size::SMALL))
                                        .color(color),
                                );
                                resp = Some(resp.map_or(r.clone(), |p: egui::Response| p.union(r)));
                            }
                            if !via.is_empty() {
                                ui.label(
                                    RichText::new(format!("{} via {via}", ph::ARROWS_LEFT_RIGHT))
                                        .font(body(size::SMALL))
                                        .color(pal.muted),
                                );
                            }
                            if let Some(resp) = resp {
                                resp.on_hover_ui(|ui| {
                                    for f in &fields {
                                        let (icon, text, c) = cred_view(f, pal);
                                        ui.label(
                                            RichText::new(format!(
                                                "{icon} {}: {text}",
                                                cred_label(f)
                                            ))
                                            .color(c),
                                        );
                                    }
                                });
                            }
                        },
                    );
                }
            });
    });
    ui.add_space(space::XL);
}

#[allow(clippy::too_many_arguments)]
fn number_row<T: egui::emath::Numeric + std::fmt::Display>(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    help: &str,
    value: &mut Option<T>,
    saved: T,
    range: std::ops::RangeInclusive<T>,
    suffix: &str,
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(220.0);
            ui.label(
                RichText::new(label)
                    .font(medium(size::BODY))
                    .color(pal.text),
            );
            ui.label(
                RichText::new(help)
                    .font(body(size::CAPTION))
                    .color(pal.muted),
            );
        });
        let mut v = value.unwrap_or(saved);
        let resp = ui.add(
            egui::DragValue::new(&mut v)
                .range(range)
                .suffix(suffix)
                .speed(0.2),
        );
        if resp.changed() {
            *value = if v == saved { None } else { Some(v) };
        }
        if value.is_some() {
            ui.label(
                RichText::new(format!("was {saved}"))
                    .font(body(size::CAPTION))
                    .color(pal.drift),
            );
        }
    });
    ui.add_space(space::S);
}

fn run_card(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let Some(ws) = data.ws.as_deref() else { return };
    let s = &ws.inventory.settings;
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_title(ui, pal, "Run options", None);
        ui.add_space(space::M);
        number_row(
            ui,
            pal,
            "Concurrency",
            "devices checked at the same time",
            &mut st.settings.concurrency,
            s.concurrency,
            1..=256,
            "",
        );
        number_row(
            ui,
            pal,
            "Timeout",
            "per device, for connecting and fetching",
            &mut st.settings.timeout_secs,
            s.timeout_secs,
            1..=600,
            " s",
        );
        number_row(
            ui,
            pal,
            "Context lines",
            "unchanged lines shown around each change",
            &mut st.settings.context_lines,
            s.context_lines,
            0..=50,
            "",
        );
        ui.label(
            RichText::new(format!(
                "Host key checking: {} (set in the inventory or with --host-key-checking)",
                s.host_key_checking.label()
            ))
            .font(body(size::CAPTION))
            .color(pal.muted),
        );
        ui.add_space(space::S);
        let path = data.inventory_path();
        ui.horizontal(|ui| {
            let dirty = st.settings.is_dirty();
            let can_save = dirty && path.is_some() && data.job.is_none();
            if ui
                .add_enabled_ui(can_save, |ui| {
                    widgets::primary_button(
                        ui,
                        pal,
                        ph::FLOPPY_DISK,
                        "Save to inventory.toml",
                        None,
                    )
                })
                .inner
                .clicked()
            {
                actions.push(Action::SaveSettings);
            }
            if ui
                .add_enabled_ui(dirty, |ui| {
                    widgets::secondary_button(ui, pal, ph::ARROW_COUNTER_CLOCKWISE, "Reset")
                })
                .inner
                .clicked()
            {
                st.settings = Default::default();
            }
        });
        ui.add_space(space::XS);
        let note = match path {
            Some(p) => format!(
                "Saving edits only the [settings] values in {}; comments and formatting are kept.",
                crate::store::pretty_path(&p)
            ),
            None => "No inventory file is open. Changes still apply to checks in this window."
                .to_string(),
        };
        ui.add(
            egui::Label::new(
                RichText::new(note)
                    .font(body(size::CAPTION))
                    .color(pal.muted),
            )
            .wrap(),
        );
    });
}

fn appearance_card(ui: &mut Ui, pal: &Palette, st: &mut UiState, actions: &mut Vec<Action>) {
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_title(ui, pal, "Appearance", None);
        ui.add_space(space::M);
        ui.label(
            RichText::new("Theme")
                .font(medium(size::BODY))
                .color(pal.text),
        );
        ui.add_space(space::S);
        theme_picker(ui, pal, st.persisted.theme, actions);
        ui.add_space(space::M);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("UI scale")
                    .font(medium(size::BODY))
                    .color(pal.text),
            );
            ui.add_space(space::L);
            if widgets::icon_button(
                ui,
                pal,
                ph::MINUS,
                &format!("Smaller ({}−)", cmd_key()),
                false,
            )
            .clicked()
            {
                actions.push(Action::Zoom(-0.1));
            }
            let pct = (ui.ctx().zoom_factor() * 100.0).round();
            ui.label(
                RichText::new(format!("{pct:.0}%"))
                    .font(mono(size::BODY))
                    .color(pal.text),
            );
            if widgets::icon_button(
                ui,
                pal,
                ph::PLUS,
                &format!("Larger ({}+)", cmd_key()),
                false,
            )
            .clicked()
            {
                actions.push(Action::Zoom(0.1));
            }
            if widgets::link_button(ui, pal, "Reset").clicked() {
                actions.push(Action::Zoom(0.0));
            }
        });
        ui.label(
            RichText::new(format!(
                "Shortcut: {}+ and {}− anywhere, {}0 to reset.",
                cmd_key(),
                cmd_key(),
                cmd_key()
            ))
            .font(body(size::CAPTION))
            .color(pal.muted),
        );
    });
}

fn files_card(ui: &mut Ui, pal: &Palette, data: &AppData, actions: &mut Vec<Action>) {
    let Some(ws) = data.ws.as_deref() else { return };
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            widgets::section_title(ui, pal, "Files", None);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(data.job.is_none(), |ui| {
                        widgets::secondary_button(ui, pal, ph::ARROW_CLOCKWISE, "Reload")
                    })
                    .inner
                    .clicked()
                {
                    actions.push(Action::Reload);
                }
            });
        });
        ui.add_space(space::S);
        let base = ws.store.base_dir().map(std::path::Path::to_path_buf);
        let rows = [
            ("Inventory", ws.inventory_label.clone()),
            ("Compliance rules", ws.compliance_label.clone()),
            (
                "Mock configs",
                ws.store.display(&ws.inventory.settings.mock_dir),
            ),
            (
                "History",
                data.history
                    .dir
                    .as_deref()
                    .map(crate::store::pretty_path)
                    .unwrap_or_else(|| "in memory only".into()),
            ),
            (
                "Exports",
                crate::store::pretty_path(&export::export_dir(base.as_deref())),
            ),
        ];
        egui::Grid::new("files")
            .num_columns(2)
            .spacing(vec2(16.0, 6.0))
            .show(ui, |ui| {
                for (k, v) in rows {
                    ui.label(RichText::new(k).font(body(size::SMALL)).color(pal.muted));
                    ui.add(
                        egui::Label::new(RichText::new(v).font(mono(size::SMALL)).color(pal.text))
                            .truncate(),
                    );
                    ui.end_row();
                }
                if let Some(src) = &ws.source {
                    ui.label(
                        RichText::new("Device source")
                            .font(body(size::SMALL))
                            .color(pal.muted),
                    );
                    let mut text = format!("{}: {} added", src.description, src.added);
                    if src.overridden > 0 {
                        text.push_str(&format!(", {} pinned by [[device]]", src.overridden));
                    }
                    if !src.skipped.is_empty() {
                        text.push_str(&format!(", {} skipped", src.skipped.len()));
                    }
                    let color = if src.skipped.is_empty() {
                        pal.text
                    } else {
                        pal.drift
                    };
                    let r = ui.add(
                        egui::Label::new(RichText::new(text).font(body(size::SMALL)).color(color))
                            .wrap(),
                    );
                    if !src.skipped.is_empty() {
                        r.on_hover_ui(|ui| {
                            for s in &src.skipped {
                                ui.label(format!("{}: {}", s.name, s.reason));
                            }
                        });
                    }
                    ui.end_row();
                }
            });
    });
}

fn about_card(ui: &mut Ui, pal: &Palette) {
    widgets::card_frame(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_title(
            ui,
            pal,
            "About",
            Some(&format!("netdrift {}", env!("CARGO_PKG_VERSION"))),
        );
        ui.add_space(space::S);
        for line in [
            "Inter by Rasmus Andersson, SIL Open Font License 1.1",
            "JetBrains Mono by JetBrains, SIL Open Font License 1.1",
            "Phosphor Icons, MIT License",
            "Licence texts are in assets/fonts/.",
        ] {
            ui.label(RichText::new(line).font(body(size::SMALL)).color(pal.muted));
        }
    });
}

/// One small preview per theme; click to use it.
fn theme_picker(ui: &mut Ui, pal: &Palette, current: ThemePref, actions: &mut Vec<Action>) {
    use crate::gui::theme::{radius, DARK, LIGHT};
    use eframe::egui::{pos2, CornerRadius, Rect, Sense, Stroke};

    // A mini dashboard in the theme's colours.
    fn paint_preview(painter: &egui::Painter, rect: Rect, p: &Palette) {
        painter.rect_filled(rect, CornerRadius::same(radius::MD), p.bg);
        let card = Rect::from_min_max(rect.min + vec2(8.0, 8.0), rect.max - vec2(8.0, 8.0));
        painter.rect_filled(card, CornerRadius::same(radius::SM), p.surface);
        painter.rect_stroke(
            card,
            CornerRadius::same(radius::SM),
            Stroke::new(1.0_f32, p.border),
            egui::StrokeKind::Inside,
        );
        let x = card.min.x + 8.0;
        let bar = |y: f32, w: f32, c| {
            painter.rect_filled(
                Rect::from_min_size(pos2(x, y), vec2(w, 4.0)),
                CornerRadius::same(2),
                c,
            )
        };
        bar(card.min.y + 8.0, card.width() * 0.55, p.text);
        bar(card.min.y + 17.0, card.width() * 0.75, p.muted);
        for (i, c) in [p.ok, p.drift, p.fail].into_iter().enumerate() {
            painter.circle_filled(pos2(x + 3.0 + i as f32 * 11.0, card.max.y - 9.0), 3.5, c);
        }
        painter.rect_filled(
            Rect::from_min_size(pos2(card.max.x - 30.0, card.max.y - 13.0), vec2(22.0, 8.0)),
            CornerRadius::same(4),
            p.accent,
        );
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(space::S, space::S);
        for t in ThemePref::ALL {
            let size = vec2(112.0, 92.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let preview = Rect::from_min_size(rect.min, vec2(size.x, 64.0));
            if ui.is_rect_visible(rect) {
                let painter = ui.painter_at(preview);
                match t.fixed() {
                    Some(p) => paint_preview(&painter, preview, p),
                    None => {
                        // System: half dark, half light.
                        let half = preview.center().x;
                        paint_preview(
                            &ui.painter_at(Rect::from_min_max(
                                preview.min,
                                pos2(half, preview.max.y),
                            )),
                            preview,
                            &DARK,
                        );
                        paint_preview(
                            &ui.painter_at(Rect::from_min_max(
                                pos2(half, preview.min.y),
                                preview.max,
                            )),
                            preview,
                            &LIGHT,
                        );
                    }
                }
                let selected = t == current;
                let stroke = if selected {
                    Stroke::new(2.0_f32, pal.accent_text)
                } else if resp.hovered() {
                    Stroke::new(1.0_f32, pal.border_strong)
                } else {
                    Stroke::new(1.0_f32, pal.border)
                };
                ui.painter().rect_stroke(
                    preview,
                    CornerRadius::same(radius::MD),
                    stroke,
                    egui::StrokeKind::Outside,
                );
                let label = format!(
                    "{} {}",
                    if selected { ph::CHECK } else { t.icon() },
                    t.label()
                );
                ui.painter().text(
                    pos2(rect.min.x + 2.0, preview.max.y + 8.0),
                    egui::Align2::LEFT_TOP,
                    label,
                    if selected {
                        medium(size::SMALL)
                    } else {
                        body(size::SMALL)
                    },
                    if selected { pal.text } else { pal.muted },
                );
            }
            let resp = resp.on_hover_text(format!("Use the {} theme", t.label()));
            if resp.clicked() && t != current {
                actions.push(Action::SetTheme(t));
            }
        }
    });
}
