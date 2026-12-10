//! Command palette (Ctrl/Cmd+K): every action and every device.

use eframe::egui::{self, vec2, Align2, CornerRadius, Frame, Key, Margin, RichText, Sense, Stroke};

use crate::engine::Mode;
use crate::gui::app::AppData;
use crate::gui::icons::{self, ph};
use crate::gui::model;
use crate::gui::state::{Action, DiffLayout, ExportKind, ThemePref, UiState, View};
use crate::gui::theme::{body, medium, radius, size, space, Palette};
use crate::gui::widgets::cmd_key;

struct Entry {
    icon: &'static str,
    title: String,
    hint: String,
    action: Option<Action>,
    /// Applied directly to the UI state instead of an action.
    layout: Option<DiffLayout>,
}

fn entries(data: &AppData, st: &UiState) -> Vec<Entry> {
    let e = |icon, title: &str, hint: &str, action: Action| Entry {
        icon,
        title: title.into(),
        hint: hint.into(),
        action: Some(action),
        layout: None,
    };
    let k = cmd_key();
    let mut v = Vec::new();
    if data.job.is_some() {
        v.push(e(ph::STOP, "Cancel the running job", "", Action::CancelJob));
    } else {
        v.push(e(ph::PLAY, "Run check", &format!("{k}R"), Action::RunCheck));
    }
    v.push(if st.persisted.live {
        e(
            ph::FLASK,
            "Switch to mock mode",
            "",
            Action::SetMode(Mode::Mock),
        )
    } else {
        e(
            ph::BROADCAST,
            "Switch to live mode (SSH)",
            "",
            Action::SetMode(Mode::Live),
        )
    });
    for (i, view) in View::ALL.iter().enumerate() {
        v.push(e(
            icons::view(*view),
            &format!("Go to {}", view.label()),
            &format!("{k}{}", i + 1),
            Action::SetView(*view),
        ));
    }
    v.push(e(
        ph::FILE_CODE,
        "Export JSON report",
        "",
        Action::Export(ExportKind::Json),
    ));
    v.push(e(
        ph::FILE_HTML,
        "Export HTML report",
        "",
        Action::Export(ExportKind::Html),
    ));
    if data.job.is_none() {
        v.push(e(
            ph::FLOPPY_DISK_BACK,
            "Update golden for all devices…",
            "asks first",
            Action::AskUpdateGolden(Vec::new()),
        ));
    }
    v.push(e(
        ph::ARROW_CLOCKWISE,
        "Reload inventory and rules",
        "",
        Action::Reload,
    ));
    v.push(e(
        ph::DOWNLOAD_SIMPLE,
        "Import devices from NetBox, Nautobot, CSV or Ansible…",
        "",
        Action::OpenImport,
    ));
    for t in ThemePref::ALL {
        v.push(e(
            ph::PALETTE,
            &format!("Theme: {}", t.label()),
            "",
            Action::SetTheme(t),
        ));
    }
    v.push(e(
        ph::MAGNIFYING_GLASS_PLUS,
        "Zoom in",
        &format!("{k}+"),
        Action::Zoom(0.1),
    ));
    v.push(e(
        ph::MAGNIFYING_GLASS_MINUS,
        "Zoom out",
        &format!("{k}−"),
        Action::Zoom(-0.1),
    ));
    v.push(e(
        ph::ARROWS_IN,
        "Reset zoom",
        &format!("{k}0"),
        Action::Zoom(0.0),
    ));
    v.push(Entry {
        icon: ph::COLUMNS,
        title: "Diff: side by side".into(),
        hint: String::new(),
        action: None,
        layout: Some(DiffLayout::Split),
    });
    v.push(Entry {
        icon: ph::ROWS,
        title: "Diff: unified".into(),
        hint: String::new(),
        action: None,
        layout: Some(DiffLayout::Unified),
    });
    v.push(e(
        ph::KEYBOARD,
        "Keyboard shortcuts",
        "?",
        Action::ToggleShortcuts,
    ));
    for d in data.devices() {
        let key = data.run.key_of(&d.name);
        v.push(Entry {
            icon: icons::status(key),
            title: d.name.clone(),
            hint: format!("{} · {} · {}", d.host, model::vendor_name(d), key.label()),
            action: Some(Action::OpenDevice(d.name.clone())),
            layout: None,
        });
    }
    v
}

/// Every query word must appear in the title or hint.
fn matches(entry: &Entry, q: &str) -> bool {
    let hay = format!("{} {}", entry.title, entry.hint).to_lowercase();
    q.split_whitespace().all(|w| hay.contains(w))
}

pub fn show(
    ctx: &egui::Context,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    if st.palette.is_none() {
        return;
    }
    let all = entries(data, st);
    let Some(state) = st.palette.as_mut() else {
        return;
    };
    let q = state.query.to_lowercase();
    let list: Vec<&Entry> = all.iter().filter(|e| matches(e, &q)).collect();
    if state.index >= list.len() {
        state.index = list.len().saturating_sub(1);
    }
    let (down, up, enter, esc) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
            i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
        )
    });
    if down && !list.is_empty() {
        state.index = (state.index + 1) % list.len();
    }
    if up && !list.is_empty() {
        state.index = (state.index + list.len() - 1) % list.len();
    }
    let mut chosen: Option<usize> = enter.then_some(state.index).filter(|_| !list.is_empty());
    let mut close = esc;

    // Dim the background.
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("palette_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                r,
                0,
                egui::Color32::from_black_alpha(if pal.dark { 120 } else { 70 }),
            );
            if resp.clicked() {
                close = true;
            }
        });
    let width = 560.0_f32.min(screen.width() - 40.0);
    egui::Area::new(egui::Id::new("palette"))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
        .show(ctx, |ui| {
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
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(ph::MAGNIFYING_GLASS)
                                .font(body(18.0))
                                .color(pal.muted),
                        );
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.query)
                                .hint_text(
                                    RichText::new("Type a command or a device name…")
                                        .color(pal.faint),
                                )
                                .frame(false)
                                .font(body(size::TITLE))
                                .desired_width(width - 40.0),
                        );
                        if !state.opened {
                            resp.request_focus();
                            state.opened = true;
                        }
                        if resp.changed() {
                            state.index = 0;
                        }
                    });
                    ui.add_space(4.0);
                    let r = ui.available_rect_before_wrap();
                    ui.painter().line_segment(
                        [r.left_top(), r.right_top()],
                        Stroke::new(1.0_f32, pal.border),
                    );
                    ui.add_space(4.0);
                    if list.is_empty() {
                        ui.add_space(space::M);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No matches").color(pal.muted))
                        });
                        ui.add_space(space::M);
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .max_height(380.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (i, e) in list.iter().enumerate().take(200) {
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
                                let active = i == state.index;
                                if active {
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(radius::MD),
                                        Palette::mix(pal.accent, pal.raised, 0.2),
                                    );
                                    if down || up {
                                        resp.scroll_to_me(None);
                                    }
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(radius::MD),
                                        pal.hover,
                                    );
                                }
                                let p = ui.painter().with_clip_rect(rect);
                                p.text(
                                    rect.left_center() + vec2(18.0, 0.0),
                                    Align2::CENTER_CENTER,
                                    e.icon,
                                    body(16.0),
                                    if active { pal.accent_text } else { pal.muted },
                                );
                                p.text(
                                    rect.left_center() + vec2(38.0, 0.0),
                                    Align2::LEFT_CENTER,
                                    &e.title,
                                    medium(size::BODY),
                                    pal.text,
                                );
                                p.text(
                                    rect.right_center() - vec2(12.0, 0.0),
                                    Align2::RIGHT_CENTER,
                                    &e.hint,
                                    body(size::SMALL),
                                    pal.muted,
                                );
                                if resp.clicked() {
                                    chosen = Some(i);
                                }
                            }
                        });
                });
        });

    if let Some(i) = chosen {
        if let Some(e) = list.get(i) {
            if let Some(a) = &e.action {
                actions.push(a.clone());
            }
            if let Some(l) = e.layout {
                st.persisted.diff_layout = l;
            }
        }
        close = true;
    }
    if close {
        st.palette = None;
    }
}
