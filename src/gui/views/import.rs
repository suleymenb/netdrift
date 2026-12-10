//! The Import dialog: build an inventory from NetBox, Nautobot, a CSV file
//! or an Ansible inventory. Preview first; nothing is written until Save.

use eframe::egui::{self, vec2, Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};

use super::dialogs::{backdrop, modal_frame};
use crate::gui::app::AppData;
use crate::gui::icons::ph;
use crate::gui::state::{Action, ImportSave, UiState};
use crate::gui::theme::{body, medium, mono, radius, size, space, strong, Palette};
use crate::gui::widgets;
use crate::import::{ImportReport, SourceKind};

const LABEL_W: f32 = 120.0;

fn field(ui: &mut Ui, pal: &Palette, label: &str, value: &mut String, hint: &str, monospace: bool) {
    ui.horizontal(|ui| {
        ui.add_sized(
            vec2(LABEL_W, 24.0),
            egui::Label::new(
                RichText::new(label)
                    .font(medium(size::SMALL))
                    .color(pal.text),
            ),
        );
        let font = if monospace {
            mono(size::SMALL)
        } else {
            body(size::SMALL)
        };
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(RichText::new(hint).color(pal.faint))
                .font(font)
                .desired_width(ui.available_width()),
        );
    });
}

fn preview_list(ui: &mut Ui, pal: &Palette, report: &ImportReport) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{} {} device(s)",
                ph::CHECK_CIRCLE,
                report.devices.len()
            ))
            .font(medium(size::SMALL))
            .color(if report.devices.is_empty() {
                pal.muted
            } else {
                pal.ok
            }),
        );
        if !report.skipped.is_empty() {
            ui.label(
                RichText::new(format!(
                    "{} {} skipped",
                    ph::WARNING_CIRCLE,
                    report.skipped.len()
                ))
                .font(medium(size::SMALL))
                .color(pal.drift),
            );
        }
    });
    ui.add_space(space::XS);
    Frame::new()
        .fill(pal.sunken)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("import_preview")
                .max_height(190.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("import_devices")
                        .num_columns(4)
                        .spacing(vec2(14.0, 3.0))
                        .show(ui, |ui| {
                            for d in &report.devices {
                                ui.label(
                                    RichText::new(&d.name)
                                        .font(medium(size::SMALL))
                                        .color(pal.text),
                                );
                                let host = match d.port {
                                    Some(p) => crate::inventory::address(&d.host, p),
                                    None => d.host.clone(),
                                };
                                ui.label(
                                    RichText::new(host).font(mono(size::SMALL)).color(pal.muted),
                                );
                                ui.label(
                                    RichText::new(
                                        crate::vendor::lookup(&d.vendor)
                                            .map(|v| v.display_name())
                                            .unwrap_or(&d.vendor),
                                    )
                                    .font(body(size::SMALL))
                                    .color(pal.text),
                                );
                                ui.label(
                                    RichText::new(d.tags.join(", "))
                                        .font(body(size::CAPTION))
                                        .color(pal.muted),
                                );
                                ui.end_row();
                            }
                        });
                    if !report.skipped.is_empty() {
                        ui.add_space(space::S);
                        for s in &report.skipped {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{} {}: {}",
                                        ph::MINUS_CIRCLE,
                                        s.name,
                                        s.reason
                                    ))
                                    .font(body(size::SMALL))
                                    .color(pal.drift),
                                )
                                .wrap(),
                            );
                        }
                    }
                    for n in &report.notes {
                        ui.label(
                            RichText::new(format!("{} {n}", ph::INFO))
                                .font(body(size::SMALL))
                                .color(pal.muted),
                        );
                    }
                });
        });
}

pub fn show(
    ctx: &egui::Context,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let Some(mut form) = st.import.take() else {
        return;
    };
    let base = data.import_base();
    let mut close = false;
    let resp = egui::Modal::new(egui::Id::new("import_dialog"))
        .frame(modal_frame(pal))
        .backdrop_color(backdrop(pal))
        .show(ctx, |ui| {
            ui.set_width(680.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(ph::DOWNLOAD_SIMPLE).font(body(22.0)).color(pal.accent));
                ui.label(RichText::new("Import devices").font(strong(size::H2)).color(pal.text));
            });
            ui.add_space(space::XS);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Build an inventory from NetBox, Nautobot, a CSV file or an Ansible inventory. \
                         Preview first: nothing is written until you save.",
                    )
                    .font(body(size::SMALL))
                    .color(pal.muted),
                )
                .wrap(),
            );
            ui.add_space(space::M);

            let options: Vec<(&str, &str)> = SourceKind::ALL
                .iter()
                .map(|k| {
                    (
                        match k {
                            SourceKind::Netbox | SourceKind::Nautobot => ph::DATABASE,
                            SourceKind::Csv => ph::TABLE,
                            SourceKind::Ansible => ph::FILE_TEXT,
                        },
                        match k {
                            SourceKind::Ansible => "Ansible",
                            other => other.label(),
                        },
                    )
                })
                .collect();
            let current = SourceKind::ALL.iter().position(|k| *k == form.kind).unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, pal, "import_kind", &options, current) {
                form.kind = SourceKind::ALL[i];
            }
            ui.add_space(space::M);
            ui.spacing_mut().item_spacing.y = space::XS;
            if form.kind.is_api() {
                let token_hint = match form.kind {
                    SourceKind::Nautobot => "env:NAUTOBOT_TOKEN (default) · vault:… · keychain:… · op://…",
                    _ => "env:NETBOX_TOKEN (default) · vault:… · keychain:… · op://…",
                };
                field(ui, pal, "URL", &mut form.url, "https://netbox.example.net", true);
                field(ui, pal, "Token from", &mut form.token, token_hint, true);
                ui.horizontal(|ui| {
                    ui.add_space(LABEL_W + space::S);
                    ui.label(
                        RichText::new("Where the token is stored, never the token itself.")
                            .font(body(size::CAPTION))
                            .color(pal.muted),
                    );
                });
                field(
                    ui,
                    pal,
                    if form.kind == SourceKind::Nautobot { "Location" } else { "Site" },
                    &mut form.site,
                    "any",
                    false,
                );
                field(ui, pal, "Role", &mut form.role, "any", false);
                field(ui, pal, "Tags", &mut form.tags, "any (comma separated)", false);
                field(ui, pal, "Status", &mut form.status, "active (empty = any)", false);
            } else {
                let hint = if form.kind == SourceKind::Csv {
                    "devices.csv (columns: name, host, vendor, port, tags, …)"
                } else {
                    "hosts.yml or hosts.ini"
                };
                field(ui, pal, "File", &mut form.file, hint, true);
            }
            field(
                ui,
                pal,
                "Platform map",
                &mut form.platform_map,
                "optional TOML file: [platforms] \"slug\" = \"vendor_id\"",
                true,
            );
            ui.horizontal(|ui| {
                ui.add_space(LABEL_W + space::S);
                ui.label(
                    RichText::new(format!("Relative paths start at {}", crate::store::pretty_path(&base)))
                        .font(body(size::CAPTION))
                        .color(pal.muted),
                );
            });

            ui.add_space(space::M);
            let config = form.config(&base);
            ui.horizontal(|ui| {
                let busy = data.import_busy;
                let r = ui
                    .add_enabled_ui(!busy && config.is_ok(), |ui| {
                        widgets::secondary_button(ui, pal, ph::EYE, if busy { "Importing…" } else { "Preview" })
                    })
                    .inner;
                if r.clicked() {
                    if let Ok(cfg) = &config {
                        actions.push(Action::ImportPreview(Box::new(cfg.clone())));
                    }
                }
                if busy {
                    ui.add(egui::Spinner::new().size(16.0).color(pal.accent));
                }
                if let Err(e) = &config {
                    ui.label(RichText::new(e).font(body(size::SMALL)).color(pal.muted));
                }
            });

            // Preview (only if it belongs to what the form says now).
            let preview = match (&data.import_preview, &config) {
                (Some((cfg, result)), Ok(now)) if cfg == now => Some(result),
                _ => None,
            };
            let mut can_save = false;
            if let Some(result) = preview {
                ui.add_space(space::S);
                match result {
                    Err(e) => {
                        widgets::banner(ui, pal, widgets::BannerKind::Error, "Import failed", e, None);
                    }
                    Ok(report) => {
                        preview_list(ui, pal, report);
                        can_save = !report.devices.is_empty();
                    }
                }
            } else if data.import_preview.is_some() && config.is_ok() && !data.import_busy {
                ui.add_space(space::XS);
                ui.label(
                    RichText::new("Settings changed: preview again before saving.")
                        .font(body(size::SMALL))
                        .color(pal.muted),
                );
            }

            ui.add_space(space::M);
            ui.separator();
            ui.add_space(space::S);
            field(ui, pal, "Save as", &mut form.output, "imported/inventory.toml", true);
            field(ui, pal, "Golden folder", &mut form.golden_dir, "golden", true);
            ui.horizontal(|ui| {
                ui.add_space(LABEL_W + space::S);
                ui.checkbox(&mut form.overwrite, RichText::new("Overwrite if it exists").font(body(size::SMALL)));
                ui.checkbox(&mut form.open_after, RichText::new("Open it after saving").font(body(size::SMALL)));
            });
            let output = crate::ssh::expand_path(form.output.trim(), Some(&base));
            let exists = !form.output.trim().is_empty() && output.exists();
            if exists && !form.overwrite {
                ui.horizontal(|ui| {
                    ui.add_space(LABEL_W + space::S);
                    ui.label(
                        RichText::new(format!("{} {} already exists", ph::WARNING, crate::store::pretty_path(&output)))
                            .font(body(size::SMALL))
                            .color(pal.drift),
                    );
                });
            }

            ui.add_space(space::L);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                let ready = can_save && !data.import_busy && !form.output.trim().is_empty() && (!exists || form.overwrite);
                let save = ui
                    .add_enabled_ui(ready, |ui| widgets::primary_button(ui, pal, ph::FLOPPY_DISK, "Save inventory", None))
                    .inner
                    .on_disabled_hover_text("Preview an import with at least one device first");
                if save.clicked() {
                    if let Ok(cfg) = &config {
                        let golden_dir = match form.golden_dir.trim() {
                            "" => "golden".to_string(),
                            g => g.to_string(),
                        };
                        actions.push(Action::ImportSave(Box::new(ImportSave {
                            config: cfg.clone(),
                            output: output.clone(),
                            golden_dir,
                            overwrite: form.overwrite,
                            open_after: form.open_after,
                        })));
                    }
                }
                if widgets::secondary_button(ui, pal, "", "Cancel").clicked() {
                    close = true;
                }
            });
        });
    if !(close || resp.should_close()) {
        st.import = Some(form);
    }
}
