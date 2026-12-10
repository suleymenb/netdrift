//! Screens. Each view reads [`AppData`], changes [`UiState`] and pushes
//! [`Action`]s; nothing here talks to the engine directly.

pub mod compliance_matrix;
pub mod device;
pub mod devices;
pub mod dialogs;
pub mod diff;
pub mod history;
pub mod import;
pub mod overview;
pub mod palette;
pub mod settings;
pub mod shell;

use eframe::egui::{self, Color32, Margin, RichText, Ui};

use super::app::AppData;
use super::icons::ph;
use super::model::{Counts, StatusKey};
use super::state::{Action, UiState, View};
use super::theme::{body, size, space, strong, Palette};
use super::widgets::{self, BannerKind};
use crate::inventory::Device;
use crate::logins::{self, FieldStatus};
use crate::secrets::CheckState;
use crate::workspace::Workspace;

/// The main area: load errors on top, then the selected view.
pub fn central(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    if let Some(err) = &data.load_error {
        egui::Frame::new()
            .inner_margin(Margin::same(space::XL as i8))
            .show(ui, |ui| {
                let title = match &err.location {
                    Some(loc) => format!("Could not load {loc}"),
                    None => "Could not load the inventory".to_string(),
                };
                if widgets::banner(ui, pal, BannerKind::Error, &title, &err.message, Some("Reload")) {
                    actions.push(Action::Reload);
                }
                if data.ws.is_none() {
                    widgets::empty_state(
                        ui,
                        pal,
                        ph::FILE_X,
                        pal.fail,
                        "Nothing to show yet",
                        "Fix the file named above and press Reload. The dashboard keeps running; nothing was checked.",
                        None,
                    );
                }
            });
        if data.ws.is_none() {
            return;
        }
    }
    if data.ws.is_none() {
        welcome(ui, pal, data, st, actions);
        return;
    }
    match st.persisted.view {
        View::Overview => overview::show(ui, pal, data, st, actions),
        View::Devices => {
            let open = st.detail_open
                && st
                    .selected
                    .as_deref()
                    .is_some_and(|s| data.device(s).is_some());
            if open {
                device::show(ui, pal, data, st, actions);
            } else {
                st.detail_open = false;
                devices::show(ui, pal, data, st, actions);
            }
        }
        View::Compliance => compliance_matrix::show(ui, pal, data, st, actions),
        View::History => history::show(ui, pal, data, st, actions),
        View::Settings => settings::show(ui, pal, data, st, actions),
    }
}

/// Standard page padding.
pub fn page(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .inner_margin(Margin {
            left: space::XL as i8,
            right: space::XL as i8,
            top: space::L as i8 + 4,
            bottom: space::S as i8,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// Page title with a muted subtitle underneath.
pub fn page_title(ui: &mut Ui, pal: &Palette, title: &str, sub: &str) {
    ui.label(RichText::new(title).font(strong(size::H1)).color(pal.text));
    if !sub.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new(sub).font(body(size::BODY)).color(pal.muted));
    }
}

pub fn fmt_ms(ms: u64) -> String {
    if ms >= 10_000 {
        format!("{:.0} s", ms as f64 / 1000.0)
    } else if ms >= 1000 {
        format!("{:.2} s", ms as f64 / 1000.0)
    } else {
        format!("{ms} ms")
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Stacked status bar (OK / drift / compliance / error / pending).
pub fn stacked_bar(
    ui: &mut Ui,
    pal: &Palette,
    counts: &Counts,
    width: f32,
    height: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let total = counts.total().max(1) as f32;
    let cr = egui::CornerRadius::same((height / 2.0) as u8);
    ui.painter().rect_filled(rect, cr, pal.hover);
    let mut x = rect.left();
    let order = [
        StatusKey::Ok,
        StatusKey::Drift,
        StatusKey::Compliance,
        StatusKey::Error,
        StatusKey::Pending,
    ];
    for key in order {
        let n = counts.get(key);
        if n == 0 {
            continue;
        }
        let w = rect.width() * n as f32 / total;
        let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, height));
        let color = if key == StatusKey::Pending {
            pal.border_strong
        } else {
            pal.key(key)
        };
        ui.painter()
            .with_clip_rect(rect)
            .rect_filled(seg.shrink2(egui::vec2(0.5, 0.0)), 1, color);
        x += w;
    }
    // Round the ends.
    ui.painter().rect_stroke(
        rect,
        cr,
        egui::Stroke::new(1.0_f32, pal.surface),
        egui::StrokeKind::Outside,
    );
    resp.on_hover_ui(|ui| {
        for key in order {
            let n = counts.get(key);
            if n > 0 {
                ui.label(
                    RichText::new(format!(
                        "{}  {} {}",
                        super::icons::status(key),
                        n,
                        key.label()
                    ))
                    .color(pal.key(key)),
                );
            }
        }
    })
}

/// Where each credential of a device (and its jump hosts) comes from and
/// whether it resolved. The full result of "Check secrets" when available,
/// otherwise a quick local check (environment variables, key files).
/// Values are never part of this.
pub fn credentials(data: &AppData, ws: &Workspace, d: &Device) -> Vec<FieldStatus> {
    match data.secret_checks.get(&d.name) {
        Some(checked) => checked.clone(),
        None => logins::check(ws, d, None),
    }
}

/// Icon, short text and colour for one credential's state.
pub fn cred_view(f: &FieldStatus, pal: &Palette) -> (&'static str, String, Color32) {
    match &f.state {
        CheckState::Resolved => (ph::CHECK_CIRCLE, "resolved".into(), pal.ok),
        CheckState::NotChecked => (
            ph::MINUS_CIRCLE,
            "not checked yet (use Check secrets)".into(),
            pal.muted,
        ),
        CheckState::Missing(why) | CheckState::Failed(why) if f.optional => (
            ph::MINUS_CIRCLE,
            format!("not available (optional): {why}"),
            pal.muted,
        ),
        CheckState::Missing(why) => (ph::WARNING_CIRCLE, format!("missing: {why}"), pal.drift),
        CheckState::Failed(why) => (ph::WARNING_CIRCLE, format!("failed: {why}"), pal.error),
    }
}

/// `jump bastion · password · vault:secret/net#password`
pub fn cred_label(f: &FieldStatus) -> String {
    let kind = f
        .kind
        .map(|k| format!(" [{}]", k.label()))
        .unwrap_or_default();
    if f.owner == "device" {
        format!("{} · {}{kind}", f.field, f.source)
    } else {
        format!("{} · {} · {}{kind}", f.owner, f.field, f.source)
    }
}

/// Nothing open yet: open an inventory file or import devices.
fn welcome(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    use super::theme::{medium, mono, radius};
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(space::XXL * 2.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(560.0);
            ui.label(
                RichText::new(ph::FOLDER_OPEN)
                    .font(body(44.0))
                    .color(pal.accent_text),
            );
            ui.add_space(space::M);
            ui.label(
                RichText::new("No inventory open")
                    .font(strong(super::theme::size::H1))
                    .color(pal.text),
            );
            ui.add_space(space::S);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "netdrift checks the devices listed in an inventory.toml. Open one you \
                         already have, or build one from NetBox, Nautobot, a CSV file or an \
                         Ansible inventory.",
                    )
                    .font(body(size::BODY))
                    .color(pal.muted),
                )
                .wrap(),
            );
        });
        ui.add_space(space::XL);
        ui.vertical_centered(|ui| {
            ui.set_max_width(560.0);
            widgets::card_frame(pal).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Open an inventory file")
                        .font(medium(size::TITLE))
                        .color(pal.text),
                );
                ui.add_space(space::S);
                let mut open = false;
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut st.open_path)
                            .hint_text(RichText::new("/path/to/inventory.toml").color(pal.faint))
                            .font(mono(size::SMALL))
                            .desired_width(ui.available_width() - 90.0),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        open = true;
                    }
                    let ready = !st.open_path.trim().is_empty();
                    if ui
                        .add_enabled_ui(ready, |ui| {
                            widgets::secondary_button(ui, pal, ph::FOLDER_OPEN, "Open")
                        })
                        .inner
                        .clicked()
                    {
                        open = true;
                    }
                });
                if open && !st.open_path.trim().is_empty() {
                    actions.push(Action::OpenInventory(st.open_path.trim().into()));
                }
                ui.add_space(space::L);
                ui.separator();
                ui.add_space(space::L);
                ui.label(
                    RichText::new("Or create one")
                        .font(medium(size::TITLE))
                        .color(pal.text),
                );
                ui.add_space(space::S);
                if widgets::primary_button(ui, pal, ph::DOWNLOAD_SIMPLE, "Import devices…", None)
                    .clicked()
                {
                    actions.push(Action::OpenImport);
                }
                ui.add_space(space::XS);
                ui.label(
                    RichText::new("From NetBox, Nautobot, a CSV file or an Ansible inventory.")
                        .font(body(size::SMALL))
                        .color(pal.muted),
                );
            });
            ui.add_space(space::L);
            egui::Frame::new()
                .corner_radius(egui::CornerRadius::same(radius::MD))
                .show(ui, |ui| {
                    widgets::banner(
                        ui,
                        pal,
                        BannerKind::Info,
                        "From a terminal",
                        "netdrift gui -i /path/to/inventory.toml opens a file directly. The last \
                         inventory you opened is reopened next time.",
                        None,
                    );
                });
            let _ = data;
        });
    });
}
