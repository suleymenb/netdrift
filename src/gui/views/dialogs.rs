//! Modal dialogs: confirm before overwriting golden files, and the
//! keyboard shortcut overlay.

use eframe::egui::{
    self, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke,
};

use crate::engine::Mode;
use crate::gui::app::AppData;
use crate::gui::icons::ph;
use crate::gui::state::{Action, UiState};
use crate::gui::theme::{body, medium, mono, radius, size, space, strong, Palette};
use crate::gui::widgets::{self, cmd_key};

pub(super) fn modal_frame(pal: &Palette) -> Frame {
    Frame::new()
        .fill(pal.raised)
        .stroke(Stroke::new(1.0_f32, pal.border_strong))
        .corner_radius(CornerRadius::same(radius::LG + 2))
        .shadow(egui::Shadow {
            offset: [0, 16],
            blur: 40,
            spread: 0,
            color: pal.shadow,
        })
        .inner_margin(Margin::same(space::XL as i8))
}

pub(super) fn backdrop(pal: &Palette) -> Color32 {
    Color32::from_black_alpha(if pal.dark { 130 } else { 80 })
}

pub fn golden_confirm(
    ctx: &egui::Context,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let Some(names) = st.golden_confirm.clone() else {
        return;
    };
    let Some(ws) = data.ws.as_deref() else {
        st.golden_confirm = None;
        return;
    };
    let targets: Vec<(&str, String, bool)> = ws
        .inventory
        .devices
        .iter()
        .filter(|d| names.is_empty() || names.contains(&d.name))
        .map(|d| {
            let exists = ws.store.resolve_path(&d.golden).is_file();
            (d.name.as_str(), ws.store.display(&d.golden), exists)
        })
        .collect();
    let overwrite = targets.iter().filter(|t| t.2).count();
    let create = targets.len() - overwrite;
    let mode = st.persisted.mode();
    let mut close = false;
    let resp = egui::Modal::new(egui::Id::new("golden_confirm"))
        .frame(modal_frame(pal))
        .backdrop_color(backdrop(pal))
        .show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(ph::WARNING).font(body(22.0)).color(pal.drift));
                ui.label(
                    RichText::new(if targets.len() == 1 {
                        "Update this golden config?"
                    } else {
                        "Update golden configs?"
                    })
                    .font(strong(size::H2))
                    .color(pal.text),
                );
            });
            ui.add_space(space::S);
            let mut text = format!(
                "The current config of {} will become the new approved baseline. ",
                if targets.len() == 1 {
                    "this device".to_string()
                } else {
                    format!("these {} devices", targets.len())
                }
            );
            if overwrite > 0 {
                text.push_str(&format!("{overwrite} existing file(s) will be overwritten"));
                if create > 0 {
                    text.push_str(&format!(" and {create} created"));
                }
                text.push_str(". ");
            } else {
                text.push_str(&format!("{create} new file(s) will be created. "));
            }
            text.push_str("Devices that cannot be reached keep their old file.");
            ui.add(
                egui::Label::new(RichText::new(text).font(body(size::BODY)).color(pal.text)).wrap(),
            );
            if mode == Mode::Mock {
                ui.add_space(space::XS);
                ui.label(
                    RichText::new(format!(
                        "{} Mock mode: the configs come from the mock files, not real devices.",
                        ph::FLASK
                    ))
                    .font(body(size::SMALL))
                    .color(pal.muted),
                );
            }
            ui.add_space(space::M);
            Frame::new()
                .fill(pal.sunken)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(radius::MD))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("golden_targets")
                                .num_columns(3)
                                .spacing(vec2(14.0, 4.0))
                                .show(ui, |ui| {
                                    for (name, path, exists) in &targets {
                                        ui.label(
                                            RichText::new(*name)
                                                .font(medium(size::SMALL))
                                                .color(pal.text),
                                        );
                                        ui.label(
                                            RichText::new(path)
                                                .font(mono(size::SMALL))
                                                .color(pal.muted),
                                        );
                                        let (t, c) = if *exists {
                                            ("overwrite", pal.drift)
                                        } else {
                                            ("new file", pal.ok)
                                        };
                                        ui.label(
                                            RichText::new(t).font(body(size::CAPTION)).color(c),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                });
            ui.add_space(space::L);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                let label = if overwrite > 0 {
                    format!(
                        "Overwrite {}",
                        if targets.len() == 1 {
                            "golden file".to_string()
                        } else {
                            format!("{} files", targets.len())
                        }
                    )
                } else {
                    "Save golden".to_string()
                };
                if widgets::danger_button(ui, pal, ph::FLOPPY_DISK, &label).clicked() {
                    actions.push(Action::ConfirmUpdateGolden(names.clone()));
                }
                if widgets::secondary_button(ui, pal, "", "Cancel").clicked() {
                    close = true;
                }
            });
        });
    if close || resp.should_close() {
        st.golden_confirm = None;
    }
}

pub fn shortcuts(ctx: &egui::Context, pal: &Palette, st: &mut UiState) {
    if !st.show_shortcuts {
        return;
    }
    let k = cmd_key();
    let groups: [(&str, Vec<(String, &str)>); 3] = [
        (
            "Everywhere",
            vec![
                (format!("{k}R"), "Run check"),
                (format!("{k}K"), "Command palette"),
                (format!("{k}F"), "Search"),
                (format!("{k}1 … {k}5"), "Switch view"),
                (format!("{k}+  /  {k}−  /  {k}0"), "UI scale"),
                ("?".into(), "This overlay"),
            ],
        ),
        (
            "Devices",
            vec![
                ("↑  ↓".into(), "Move through devices"),
                ("Enter".into(), "Open device"),
                ("Esc".into(), "Back to the list"),
            ],
        ),
        (
            "Diff",
            vec![
                ("n".into(), "Next change"),
                ("p".into(), "Previous change"),
                ("Enter (in search)".into(), "Next match"),
            ],
        ),
    ];
    let resp = egui::Modal::new(egui::Id::new("shortcuts"))
        .frame(modal_frame(pal))
        .backdrop_color(backdrop(pal))
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} Keyboard shortcuts", ph::KEYBOARD))
                        .font(strong(size::H2))
                        .color(pal.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, pal, ph::X, "Close (Esc)", false).clicked() {
                        st.show_shortcuts = false;
                    }
                });
            });
            for (title, rows) in &groups {
                ui.add_space(space::M);
                ui.label(
                    RichText::new(title.to_uppercase())
                        .font(medium(size::CAPTION))
                        .color(pal.muted),
                );
                ui.add_space(space::XS);
                egui::Grid::new(("sc", *title))
                    .num_columns(2)
                    .spacing(vec2(24.0, 6.0))
                    .show(ui, |ui| {
                        for (keys, what) in rows {
                            ui.horizontal(|ui| widgets::kbd(ui, pal, keys));
                            ui.label(RichText::new(*what).font(body(size::BODY)).color(pal.text));
                            ui.end_row();
                        }
                    });
            }
        });
    if resp.should_close() {
        st.show_shortcuts = false;
    }
}
