//! Diff tab: unified or side by side, folded unchanged blocks, search,
//! n / p to jump between changes, copy, and light syntax highlighting.

use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke,
    Ui,
};

use crate::engine::DeviceReport;
use crate::gui::app::AppData;
use crate::gui::diffmodel::{self, DisplayRow, FullDiff, Kind};
use crate::gui::highlight;
use crate::gui::icons::ph;
use crate::gui::model::StatusKey;
use crate::gui::state::{Action, DiffLayout, DiffState, UiState};
use crate::gui::theme::{body, medium, mono, radius, size, space, Palette};
use crate::gui::widgets::{self, cmd_key};
use crate::inventory::Device;
use crate::vendor;

const ROW_H: f32 = 19.0;

/// n / p: move to the next / previous change block.
pub fn step_change(diff: &mut DiffState, next: bool, prev: bool) {
    let n = diff.change_rows.len();
    if n == 0 || (!next && !prev) {
        return;
    }
    if next {
        diff.current_change = (diff.current_change + 1) % n;
    } else {
        diff.current_change = (diff.current_change + n - 1) % n;
    }
    diff.scroll_to_row = Some(diff.change_rows[diff.current_change]);
}

/// Full-file diff for the device, cached per (device, run generation).
fn ensure(data: &AppData, st: &mut DiffState, device: &Device, report: &DeviceReport) {
    let key = (device.name.clone(), data.run.generation);
    if st.key.as_ref() == Some(&key) {
        return;
    }
    st.key = Some(key);
    st.note = None;
    st.current_change = 0;
    st.expanded.clear();
    st.scroll_to_row = Some(0);
    let context = data
        .ws
        .as_deref()
        .map_or(3, |w| w.inventory.settings.context_lines);
    let built = (|| {
        let ws = data.ws.as_deref()?;
        if report.running.is_empty() {
            return None;
        }
        let text = ws.store.read(&device.golden).ok()??;
        let driver = vendor::lookup(&device.vendor).ok()?;
        let golden = ws.compliance.sanitize_for(driver, &text).text;
        Some(FullDiff::build(&golden, &report.running, context))
    })();
    st.diff = match built {
        Some(d) => Some(Arc::new(d)),
        None => report.diff.as_ref().map(|d| {
            st.note = Some(
                "Showing the changed sections only (the golden file could not be read again)."
                    .into(),
            );
            Arc::new(FullDiff::from_report(d))
        }),
    };
}

pub fn show(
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
            "No diff",
            "The device could not be reached, so nothing was compared.",
            None,
        );
        return;
    }
    if report.golden_missing {
        let clicked = widgets::empty_state(
            ui,
            pal,
            ph::FILE_PLUS,
            pal.drift,
            "No golden config yet",
            "This device has no approved config to compare against. Save its current config as the golden file to start tracking drift.",
            data.job.is_none().then_some((ph::FLOPPY_DISK, "Create golden…", None)),
        );
        if clicked {
            actions.push(Action::AskUpdateGolden(vec![device.name.clone()]));
        }
        return;
    }
    ensure(data, &mut st.diff, device, report);
    let Some(diff) = st.diff.diff.clone() else {
        widgets::empty_state(
            ui,
            pal,
            ph::GIT_DIFF,
            pal.muted,
            "No diff",
            "Nothing was compared for this device.",
            None,
        );
        return;
    };
    if !diff.has_changes() {
        widgets::empty_state(
            ui,
            pal,
            ph::CHECK_CIRCLE,
            pal.ok,
            "No drift",
            &format!(
                "The running config matches the golden file ({} lines compared, {} dynamic lines ignored).",
                diff.rows.len(),
                report.ignored_lines.len()
            ),
            None,
        );
        return;
    }

    let split = st.persisted.diff_layout == DiffLayout::Split;
    let rows = if split {
        diff.split(&st.diff.expanded)
    } else {
        diff.unified(&st.diff.expanded)
    };
    st.diff.change_rows = diffmodel::change_starts(&diff, &rows);
    if st.diff.current_change >= st.diff.change_rows.len() {
        st.diff.current_change = 0;
    }
    let needle = st.diff.search.to_lowercase();
    let hits: Vec<usize> = if needle.is_empty() {
        Vec::new()
    } else {
        rows.iter()
            .enumerate()
            .filter(|(_, r)| diff.contains(r, &needle))
            .map(|(i, _)| i)
            .collect()
    };

    // Toolbar. In a narrow window the change navigation gets its own row
    // so nothing overlaps the search box.
    let narrow = ui.available_width() < 880.0;
    let nav = |ui: &mut Ui, st: &mut UiState, actions: &mut Vec<Action>| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::ghost_button(ui, pal, ph::COPY, "Copy diff").clicked() {
                let text = report
                    .diff
                    .as_ref()
                    .map(|d| d.unified.clone())
                    .unwrap_or_default();
                actions.push(Action::Copy(text, "Diff copied (unified format)".into()));
            }
            if !diff.folds.is_empty() {
                let all = st.diff.expanded.len() == diff.folds.len();
                if widgets::ghost_button(
                    ui,
                    pal,
                    if all {
                        ph::ARROWS_IN_LINE_VERTICAL
                    } else {
                        ph::ARROWS_OUT_LINE_VERTICAL
                    },
                    if all { "Fold unchanged" } else { "Expand all" },
                )
                .clicked()
                {
                    st.diff.expanded = if all {
                        HashSet::new()
                    } else {
                        (0..diff.folds.len()).collect()
                    };
                }
            }
            let n = st.diff.change_rows.len();
            if widgets::icon_button(ui, pal, ph::ARROW_DOWN, "Next change (n)", false).clicked() {
                step_change(&mut st.diff, true, false);
            }
            if widgets::icon_button(ui, pal, ph::ARROW_UP, "Previous change (p)", false).clicked() {
                step_change(&mut st.diff, false, true);
            }
            ui.label(
                RichText::new(format!(
                    "change {} of {n}",
                    (st.diff.current_change + 1).min(n)
                ))
                .font(medium(size::SMALL))
                .color(pal.muted),
            );
            ui.label(
                RichText::new(format!("+{}", diff.added))
                    .font(mono(size::SMALL))
                    .color(pal.ok),
            );
            ui.label(
                RichText::new(format!("−{}", diff.removed))
                    .font(mono(size::SMALL))
                    .color(pal.fail),
            );
        });
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        let sel = usize::from(split);
        if let Some(i) = widgets::segmented(
            ui,
            pal,
            "diff_layout",
            &[(ph::ROWS, "Unified"), (ph::COLUMNS, "Side by side")],
            sel,
        ) {
            st.persisted.diff_layout = if i == 1 {
                DiffLayout::Split
            } else {
                DiffLayout::Unified
            };
        }
        let mut focus = std::mem::take(&mut st.diff.focus_search);
        let resp = widgets::search_field(
            ui,
            pal,
            &mut st.diff.search,
            "Search diff",
            Some(&format!("{}F", cmd_key())),
            220.0,
            &mut focus,
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !hits.is_empty() {
            st.diff.search_index = (st.diff.search_index + 1) % hits.len();
            st.diff.scroll_to_row = Some(hits[st.diff.search_index]);
            resp.request_focus();
        }
        if !needle.is_empty() {
            ui.label(
                RichText::new(if hits.is_empty() {
                    "no matches".to_string()
                } else {
                    format!("{} matches · Enter for next", hits.len())
                })
                .font(body(size::SMALL))
                .color(pal.muted),
            );
        }
        if !narrow {
            nav(ui, st, actions);
        }
    });
    if narrow {
        ui.add_space(space::XS);
        ui.horizontal(|ui| nav(ui, st, actions));
    }
    if let Some(note) = &st.diff.note {
        ui.label(
            RichText::new(format!("{} {note}", ph::INFO))
                .font(body(size::SMALL))
                .color(pal.muted),
        );
    }
    ui.add_space(space::S);

    let current_row = st.diff.change_rows.get(st.diff.current_change).copied();
    let scroll_to = st.diff.scroll_to_row.take();
    let font = mono(size::MONO);
    let hit_set: HashSet<usize> = hits.into_iter().collect();
    egui::Frame::new()
        .fill(pal.sunken)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius::LG))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            if split {
                // Column titles.
                let (h, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
                let p = ui.painter();
                p.text(
                    h.left_center() + vec2(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!("{} GOLDEN", ph::FILE_TEXT),
                    medium(size::CAPTION),
                    pal.muted,
                );
                p.text(
                    pos2(h.center().x + 12.0, h.center().y),
                    Align2::LEFT_CENTER,
                    format!("{} RUNNING", ph::HARD_DRIVES),
                    medium(size::CAPTION),
                    pal.muted,
                );
                p.line_segment(
                    [h.left_bottom(), h.right_bottom()],
                    Stroke::new(1.0_f32, pal.border),
                );
            }
            let area = if split {
                egui::ScrollArea::vertical()
            } else {
                egui::ScrollArea::both()
            };
            area.id_salt(("diff", split)).auto_shrink(false).show_rows(
                ui,
                ROW_H,
                rows.len(),
                |ui, range| {
                    if let Some(target) = scroll_to {
                        let top =
                            ui.max_rect().top() + (target as f32 - range.start as f32) * ROW_H;
                        let r =
                            Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(10.0, ROW_H));
                        ui.scroll_to_rect(r, Some(Align::Center));
                    }
                    for i in range {
                        let row = rows[i];
                        let in_current = current_row.is_some_and(|c| {
                            c <= i && rows[c..=i].iter().all(|r| diff.is_change(r))
                        });
                        match row {
                            DisplayRow::Fold { fold, count } => {
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
                                let p = ui.painter();
                                p.rect_filled(
                                    rect,
                                    0,
                                    if resp.hovered() {
                                        pal.hover
                                    } else {
                                        Palette::mix(pal.accent, pal.sunken, 0.07)
                                    },
                                );
                                p.text(
                                    rect.left_center() + vec2(62.0, 0.0),
                                    Align2::LEFT_CENTER,
                                    format!(
                                        "{}  Show {count} unchanged lines",
                                        ph::ARROWS_OUT_LINE_VERTICAL
                                    ),
                                    body(size::SMALL),
                                    pal.accent_text,
                                );
                                if resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    st.diff.expanded.insert(fold);
                                }
                            }
                            DisplayRow::Line(idx) => {
                                let r = &diff.rows[idx];
                                let job = highlight::line_job(&r.text, pal, &font, pal.text);
                                let galley = ui.fonts(|f| f.layout_job(job));
                                let w = (galley.size().x + 110.0).max(width);
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
                                let p = ui.painter();
                                let (bg, sign, sc) = kind_style(pal, r.kind);
                                if let Some(bg) = bg {
                                    p.rect_filled(rect, 0, bg);
                                }
                                if hit_set.contains(&i) {
                                    p.rect_filled(rect, 0, pal.hit_bg);
                                }
                                if in_current {
                                    p.rect_filled(
                                        Rect::from_min_size(rect.min, vec2(3.0, ROW_H)),
                                        0,
                                        pal.accent_text,
                                    );
                                }
                                let cy = rect.center().y;
                                let num =
                                    |n: Option<usize>| n.map(|n| n.to_string()).unwrap_or_default();
                                p.text(
                                    pos2(rect.left() + 38.0, cy),
                                    Align2::RIGHT_CENTER,
                                    num(r.old_no),
                                    font.clone(),
                                    pal.faint,
                                );
                                p.text(
                                    pos2(rect.left() + 76.0, cy),
                                    Align2::RIGHT_CENTER,
                                    num(r.new_no),
                                    font.clone(),
                                    pal.faint,
                                );
                                p.text(
                                    pos2(rect.left() + 88.0, cy),
                                    Align2::CENTER_CENTER,
                                    sign,
                                    font.clone(),
                                    sc,
                                );
                                p.galley(
                                    pos2(rect.left() + 100.0, cy - galley.size().y / 2.0),
                                    galley,
                                    pal.text,
                                );
                            }
                            DisplayRow::Pair { left, right } => {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                                let half = width / 2.0;
                                for (side, idx) in [(0, left), (1, right)] {
                                    let x0 = rect.left() + half * side as f32;
                                    let cell = Rect::from_min_size(
                                        pos2(x0, rect.top()),
                                        vec2(half, ROW_H),
                                    );
                                    let p =
                                        ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                                    let Some(idx) = idx else {
                                        p.rect_filled(
                                            cell,
                                            0,
                                            Palette::mix(pal.border, pal.sunken, 0.35),
                                        );
                                        continue;
                                    };
                                    let r = &diff.rows[idx];
                                    let (bg, sign, sc) = kind_style(pal, r.kind);
                                    if let Some(bg) = bg {
                                        p.rect_filled(cell, 0, bg);
                                    }
                                    if hit_set.contains(&i)
                                        && r.text.to_lowercase().contains(&needle)
                                    {
                                        p.rect_filled(cell, 0, pal.hit_bg);
                                    }
                                    if in_current && side == 0 {
                                        p.rect_filled(
                                            Rect::from_min_size(cell.min, vec2(3.0, ROW_H)),
                                            0,
                                            pal.accent_text,
                                        );
                                    }
                                    let cy = cell.center().y;
                                    let no = if side == 0 { r.old_no } else { r.new_no };
                                    p.text(
                                        pos2(x0 + 40.0, cy),
                                        Align2::RIGHT_CENTER,
                                        no.map(|n| n.to_string()).unwrap_or_default(),
                                        font.clone(),
                                        pal.faint,
                                    );
                                    p.text(
                                        pos2(x0 + 52.0, cy),
                                        Align2::CENTER_CENTER,
                                        sign,
                                        font.clone(),
                                        sc,
                                    );
                                    let job = highlight::line_job(&r.text, pal, &font, pal.text);
                                    let galley = ui.fonts(|f| f.layout_job(job));
                                    let clipped = galley.size().x > half - 70.0;
                                    p.galley(
                                        pos2(x0 + 64.0, cy - galley.size().y / 2.0),
                                        galley,
                                        pal.text,
                                    );
                                    if clipped {
                                        p.text(
                                            pos2(cell.right() - 6.0, cy),
                                            Align2::RIGHT_CENTER,
                                            "…",
                                            font.clone(),
                                            pal.muted,
                                        );
                                    }
                                }
                                ui.painter().line_segment(
                                    [
                                        pos2(rect.left() + half, rect.top()),
                                        pos2(rect.left() + half, rect.bottom()),
                                    ],
                                    Stroke::new(1.0_f32, pal.border),
                                );
                            }
                        }
                    }
                },
            );
        });
}

fn kind_style(pal: &Palette, kind: Kind) -> (Option<Color32>, &'static str, Color32) {
    match kind {
        Kind::Added => (Some(pal.add_bg), "+", pal.ok),
        Kind::Removed => (Some(pal.del_bg), "−", pal.fail),
        Kind::Context => (None, " ", pal.faint),
    }
}
