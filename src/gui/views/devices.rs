//! Device list: search, filter chips, grouping, sortable columns and a
//! virtualised table (only visible rows are drawn, so 500+ devices stay fast).

use std::collections::BTreeSet;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Stroke, Ui,
};

use super::{page, page_title, plural};
use crate::gui::app::AppData;
use crate::gui::icons::{self, ph};
use crate::gui::model::{self, GroupBy, ListItem, SortKey, StatusKey};
use crate::gui::state::{Action, UiState};
use crate::gui::theme::{body, medium, mono, size, space, strong, Palette};
use crate::gui::widgets::{self, cmd_key};

const ROW_H: f32 = 34.0;

struct Column {
    key: SortKey,
    title: &'static str,
    width: f32,
}

fn columns(total: f32) -> Vec<Column> {
    // Room for the 8 px inset on both sides and the vertical scrollbar, so
    // the last column never runs past the edge of the table.
    let avail = total - 28.0;
    let fixed = 150.0 + 140.0 + 150.0 + 90.0 + 90.0 + 80.0;
    // In a narrow window the other columns give up space before the name
    // column drops below 160 px.
    let k = ((avail - 36.0 - 160.0) / fixed).clamp(0.7, 1.0);
    let name = (avail - 36.0 - fixed * k).max(160.0);
    vec![
        Column {
            key: SortKey::Status,
            title: "",
            width: 36.0,
        },
        Column {
            key: SortKey::Name,
            title: "Name",
            width: name,
        },
        Column {
            key: SortKey::Host,
            title: "Host",
            width: 150.0 * k,
        },
        Column {
            key: SortKey::Vendor,
            title: "Vendor",
            width: 140.0 * k,
        },
        Column {
            key: SortKey::Tags,
            title: "Tags",
            width: 150.0 * k,
        },
        Column {
            key: SortKey::Rules,
            title: "Rules",
            width: 90.0 * k,
        },
        Column {
            key: SortKey::Drift,
            title: "+ / −",
            width: 90.0 * k,
        },
        Column {
            key: SortKey::Duration,
            title: "Time",
            width: 80.0 * k,
        },
    ]
}

fn items(data: &AppData, st: &UiState) -> Vec<ListItem> {
    model::list_items(
        data.devices(),
        &data.run,
        &st.filters,
        st.persisted.sort,
        st.persisted.sort_desc,
        st.persisted.group_by,
        &st.collapsed_groups,
    )
}

pub fn show(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let devices = data.devices();
    let items = items(data, st);
    let shown = model::visible_names(devices, &items).len();
    page(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let sub = if st.filters.is_active() {
                    format!(
                        "{shown} of {} shown",
                        plural(devices.len(), "device", "devices")
                    )
                } else {
                    plural(devices.len(), "device", "devices")
                };
                page_title(ui, pal, "Devices", &sub);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if data.run.running {
                    if widgets::secondary_button(ui, pal, ph::STOP, "Cancel").clicked() {
                        actions.push(Action::CancelJob);
                    }
                    let done = data.run.done_count();
                    ui.label(
                        RichText::new(format!("{done} / {}", devices.len()))
                            .font(medium(size::SMALL))
                            .color(pal.muted),
                    );
                    widgets::progress_bar(
                        ui,
                        pal,
                        done as f32 / devices.len().max(1) as f32,
                        160.0,
                        6.0,
                    );
                }
            });
        });
        ui.add_space(space::M);
        toolbar(ui, pal, data, st);
        ui.add_space(space::S);
        chips(ui, pal, data, st);
        ui.add_space(space::M);
    });

    let margin = space::XL;
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: margin as i8,
            right: margin as i8,
            top: 0,
            bottom: space::M as i8,
        })
        .show(ui, |ui| {
            if devices.is_empty() {
                widgets::empty_state(
                    ui,
                    pal,
                    ph::HARD_DRIVES,
                    pal.muted,
                    "The inventory has no devices",
                    "Add [[device]] entries to the inventory file, then reload.",
                    None,
                );
                return;
            }
            if items.is_empty() {
                widgets::empty_state(
                    ui,
                    pal,
                    ph::FUNNEL_X,
                    pal.muted,
                    "No devices match",
                    "Try a different search or clear the filters.",
                    None,
                );
                ui.vertical_centered(|ui| {
                    if widgets::secondary_button(ui, pal, ph::X, "Clear filters").clicked() {
                        st.filters.clear();
                    }
                });
                return;
            }
            table(ui, pal, data, st, actions, &items);
        });
}

fn toolbar(ui: &mut Ui, pal: &Palette, _data: &AppData, st: &mut UiState) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        let hint = format!("{}F", cmd_key());
        let mut focus = std::mem::take(&mut st.focus_search);
        widgets::search_field(
            ui,
            pal,
            &mut st.filters.query,
            "Search name, host, vendor, tag…",
            Some(&hint),
            320.0,
            &mut focus,
        );
        st.focus_search = focus;
        ui.add_space(space::S);
        ui.label(
            RichText::new("Group")
                .font(body(size::SMALL))
                .color(pal.muted),
        );
        let sel = match st.persisted.group_by {
            GroupBy::None => 0,
            GroupBy::Vendor => 1,
            GroupBy::Tag => 2,
        };
        if let Some(i) = widgets::segmented(
            ui,
            pal,
            "group",
            &[("", "None"), ("", "Vendor"), ("", "Tag")],
            sel,
        ) {
            st.persisted.group_by = [GroupBy::None, GroupBy::Vendor, GroupBy::Tag][i];
        }
        if st.persisted.group_by != GroupBy::None {
            if widgets::ghost_button(ui, pal, ph::ARROWS_IN_LINE_VERTICAL, "Collapse all").clicked()
            {
                st.collapsed_groups = group_keys(_data, st);
            }
            if widgets::ghost_button(ui, pal, ph::ARROWS_OUT_LINE_VERTICAL, "Expand all").clicked()
            {
                st.collapsed_groups.clear();
            }
        }
    });
}

fn group_keys(data: &AppData, st: &UiState) -> BTreeSet<String> {
    model::list_items(
        data.devices(),
        &data.run,
        &st.filters,
        st.persisted.sort,
        st.persisted.sort_desc,
        st.persisted.group_by,
        &BTreeSet::new(),
    )
    .into_iter()
    .filter_map(|i| match i {
        ListItem::Group { key, .. } => Some(key),
        _ => None,
    })
    .collect()
}

fn chips(ui: &mut Ui, pal: &Palette, data: &AppData, st: &mut UiState) {
    let devices = data.devices();
    let counts = data.run.counts(devices);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for key in StatusKey::ALL {
            let n = counts.get(key);
            let selected = st.filters.statuses.contains(&key);
            if n == 0 && !selected {
                continue;
            }
            if widgets::chip(
                ui,
                pal,
                Some((icons::status(key), pal.key(key))),
                key.label(),
                Some(n),
                selected,
            )
            .clicked()
            {
                if selected {
                    st.filters.statuses.remove(&key);
                } else {
                    st.filters.statuses.insert(key);
                }
            }
        }
        ui.add_space(space::S);
        // Vendor and tag pickers.
        let mut vendors: Vec<(String, &'static str)> = devices
            .iter()
            .map(|d| (model::vendor_id(d), model::vendor_name(d)))
            .collect();
        vendors.sort_by(|a, b| a.1.cmp(b.1));
        vendors.dedup();
        let vlabel = match st.filters.vendors.len() {
            0 => "Vendor".to_string(),
            n => format!("Vendor · {n}"),
        };
        picker(
            ui,
            pal,
            "vendor_pick",
            ph::FACTORY,
            &vlabel,
            !st.filters.vendors.is_empty(),
            |ui| {
                for (id, name) in &vendors {
                    let n = devices
                        .iter()
                        .filter(|d| model::vendor_id(d) == *id)
                        .count();
                    let mut on = st.filters.vendors.contains(id);
                    if ui.checkbox(&mut on, format!("{name}  ({n})")).changed() {
                        if on {
                            st.filters.vendors.insert(id.clone());
                        } else {
                            st.filters.vendors.remove(id);
                        }
                    }
                }
            },
        );
        let tags: BTreeSet<&String> = devices.iter().flat_map(|d| &d.tags).collect();
        if !tags.is_empty() {
            let tlabel = match st.filters.tags.len() {
                0 => "Tag".to_string(),
                n => format!("Tag · {n}"),
            };
            picker(
                ui,
                pal,
                "tag_pick",
                ph::TAG,
                &tlabel,
                !st.filters.tags.is_empty(),
                |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for t in &tags {
                                let n = devices.iter().filter(|d| d.tags.contains(t)).count();
                                let mut on = st.filters.tags.contains(*t);
                                if ui.checkbox(&mut on, format!("{t}  ({n})")).changed() {
                                    if on {
                                        st.filters.tags.insert((*t).clone());
                                    } else {
                                        st.filters.tags.remove(*t);
                                    }
                                }
                            }
                        });
                },
            );
        }
        // Removable chips for the active vendor/tag filters.
        for id in st.filters.vendors.clone() {
            let name = devices
                .iter()
                .find(|d| model::vendor_id(d) == id)
                .map(model::vendor_name)
                .unwrap_or("vendor");
            if widgets::chip(ui, pal, Some((ph::X, pal.muted)), name, None, true)
                .on_hover_text("Remove filter")
                .clicked()
            {
                st.filters.vendors.remove(&id);
            }
        }
        for t in st.filters.tags.clone() {
            if widgets::chip(
                ui,
                pal,
                Some((ph::X, pal.muted)),
                &format!("#{t}"),
                None,
                true,
            )
            .on_hover_text("Remove filter")
            .clicked()
            {
                st.filters.tags.remove(&t);
            }
        }
        if st.filters.is_active() && widgets::link_button(ui, pal, "Clear filters").clicked() {
            st.filters.clear();
        }
    });
}

fn picker(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    icon: &str,
    label: &str,
    active: bool,
    add: impl FnOnce(&mut Ui),
) {
    let resp = widgets::chip(
        ui,
        pal,
        Some((icon, pal.muted)),
        &format!("{label}  {}", ph::CARET_DOWN),
        None,
        active,
    );
    let popup_id = ui.make_persistent_id(id);
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &resp,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(220.0);
            add(ui);
        },
    );
}

fn table(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
    items: &[ListItem],
) {
    let devices = data.devices();
    let width = ui.available_width();
    let cols = columns(width);
    let frame = egui::Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(10));
    frame.show(ui, |ui| {
        ui.set_width(width);
        // Header.
        let (hrect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
        ui.painter().line_segment(
            [hrect.left_bottom(), hrect.right_bottom()],
            Stroke::new(1.0_f32, pal.border),
        );
        let mut x = hrect.left() + 8.0;
        for c in &cols {
            let r = Rect::from_min_size(pos2(x, hrect.top()), vec2(c.width, hrect.height()));
            let resp = ui.interact(
                r,
                ui.id().with(("col", c.title, c.width as i32)),
                Sense::click(),
            );
            let active = st.persisted.sort == c.key;
            let arrow = if !active {
                ""
            } else if st.persisted.sort_desc {
                ph::CARET_UP
            } else {
                ph::CARET_DOWN
            };
            let title = if c.key == SortKey::Status {
                ph::CIRCLE_HALF
            } else {
                c.title
            };
            let color = if active || resp.hovered() {
                pal.text
            } else {
                pal.muted
            };
            ui.painter().text(
                r.left_center() + vec2(4.0, 0.0),
                Align2::LEFT_CENTER,
                format!("{} {arrow}", title.to_uppercase()),
                medium(size::CAPTION),
                color,
            );
            if resp
                .on_hover_text(format!(
                    "Sort by {}",
                    if c.title.is_empty() {
                        "status"
                    } else {
                        c.title
                    }
                ))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                if active {
                    st.persisted.sort_desc = !st.persisted.sort_desc;
                } else {
                    st.persisted.sort = c.key;
                    st.persisted.sort_desc = false;
                }
            }
            x += c.width;
        }

        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("device_table")
            .auto_shrink(false);
        if let Some(off) = st.list_scroll_offset.take() {
            area = area.vertical_scroll_offset(off);
        }
        let scroll_to = st.list_scroll_to.take();
        area.show_rows(ui, ROW_H, items.len(), |ui, range| {
            if let Some(target) = scroll_to {
                let top = ui.max_rect().top() + (target as f32 - range.start as f32) * ROW_H;
                let r = Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(10.0, ROW_H));
                ui.scroll_to_rect(r, None);
            }
            for i in range {
                match &items[i] {
                    ListItem::Group {
                        key,
                        count,
                        counts,
                        collapsed,
                    } => {
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(rect, 0, pal.sunken);
                        p.line_segment(
                            [rect.left_bottom(), rect.right_bottom()],
                            Stroke::new(1.0_f32, pal.border),
                        );
                        let caret = if *collapsed {
                            ph::CARET_RIGHT
                        } else {
                            ph::CARET_DOWN
                        };
                        p.text(
                            rect.left_center() + vec2(18.0, 0.0),
                            Align2::CENTER_CENTER,
                            caret,
                            body(13.0),
                            pal.muted,
                        );
                        p.text(
                            rect.left_center() + vec2(34.0, 0.0),
                            Align2::LEFT_CENTER,
                            key,
                            strong(size::SMALL),
                            pal.text,
                        );
                        let mut summary = format!("{count}");
                        for k in [StatusKey::Drift, StatusKey::Compliance, StatusKey::Error] {
                            let n = counts.get(k);
                            if n > 0 {
                                summary.push_str(&format!("   {} {n}", icons::status(k)));
                            }
                        }
                        let kw = p
                            .layout_no_wrap(key.clone(), strong(size::SMALL), pal.text)
                            .size()
                            .x;
                        p.text(
                            rect.left_center() + vec2(44.0 + kw, 0.0),
                            Align2::LEFT_CENTER,
                            summary,
                            body(size::SMALL),
                            pal.muted,
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            if *collapsed {
                                st.collapsed_groups.remove(key);
                            } else {
                                st.collapsed_groups.insert(key.clone());
                            }
                        }
                    }
                    ListItem::Device(idx) => {
                        let d = &devices[*idx];
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let selected = st.selected.as_deref() == Some(d.name.as_str());
                        let p = ui.painter();
                        if selected {
                            p.rect_filled(rect, 0, Palette::mix(pal.accent, pal.surface, 0.14));
                            p.rect_filled(
                                Rect::from_min_size(rect.min, vec2(3.0, ROW_H)),
                                0,
                                pal.accent_text,
                            );
                        } else if resp.hovered() {
                            p.rect_filled(rect, 0, pal.hover);
                        }
                        p.line_segment(
                            [rect.left_bottom(), rect.right_bottom()],
                            Stroke::new(1.0_f32, Palette::mix(pal.border, pal.surface, 0.6)),
                        );
                        let report = data.run.reports.get(&d.name);
                        let key = data.run.key_of(&d.name);
                        let phase = data.run.active_phase(&d.name);
                        let mut x = rect.left() + 8.0;
                        let cy = rect.center().y;
                        // Status.
                        match phase {
                            Some(ph_) if ph_ != crate::phase::Phase::Queued => {
                                let r =
                                    Rect::from_center_size(pos2(x + 14.0, cy), vec2(14.0, 14.0));
                                egui::Spinner::new()
                                    .size(14.0)
                                    .color(pal.accent_text)
                                    .paint_at(ui, r);
                            }
                            _ => widgets::paint_status_icon(p, pos2(x + 14.0, cy), key, pal),
                        }
                        x += cols[0].width;
                        let cell_text =
                            |x: f32,
                             w: f32,
                             text: &str,
                             font: egui::FontId,
                             color: egui::Color32| {
                                let g = widgets::elided(p, text, font, color, w - 10.0);
                                p.galley(pos2(x + 4.0, cy - g.size().y / 2.0), g, color);
                            };
                        cell_text(x, cols[1].width, &d.name, medium(size::BODY), pal.text);
                        x += cols[1].width;
                        cell_text(x, cols[2].width, &d.host, mono(size::SMALL), pal.muted);
                        x += cols[2].width;
                        cell_text(
                            x,
                            cols[3].width,
                            model::vendor_name(d),
                            body(size::SMALL),
                            pal.text,
                        );
                        x += cols[3].width;
                        cell_text(
                            x,
                            cols[4].width,
                            &d.tags.join(", "),
                            body(size::SMALL),
                            pal.muted,
                        );
                        x += cols[4].width;
                        if let Some(phase) = phase {
                            let r = Rect::from_min_size(
                                pos2(x + 4.0, rect.top()),
                                vec2(cols[5].width + cols[6].width + cols[7].width, ROW_H),
                            );
                            widgets::phase_label(ui, p, r, phase, pal);
                        } else if let Some(r) = report {
                            if r.error.is_some() {
                                p.text(
                                    pos2(x + 4.0, cy),
                                    Align2::LEFT_CENTER,
                                    "unreachable",
                                    body(size::SMALL),
                                    pal.key(StatusKey::Error),
                                );
                            } else {
                                let passed = r.rules_passed();
                                let color = if passed < r.rules.len() {
                                    pal.key(StatusKey::Compliance)
                                } else {
                                    pal.muted
                                };
                                p.text(
                                    pos2(x + 4.0, cy),
                                    Align2::LEFT_CENTER,
                                    format!("{passed}/{}", r.rules.len()),
                                    mono(size::SMALL),
                                    color,
                                );
                            }
                            let x2 = x + cols[5].width;
                            if r.golden_missing {
                                p.text(
                                    pos2(x2 + 4.0, cy),
                                    Align2::LEFT_CENTER,
                                    "no golden",
                                    body(size::SMALL),
                                    pal.drift,
                                );
                            } else if let Some(diff) = &r.diff {
                                if diff.added + diff.removed == 0 {
                                    p.text(
                                        pos2(x2 + 4.0, cy),
                                        Align2::LEFT_CENTER,
                                        "—",
                                        mono(size::SMALL),
                                        pal.faint,
                                    );
                                } else {
                                    let g = p.layout_no_wrap(
                                        format!("+{}", diff.added),
                                        mono(size::SMALL),
                                        pal.ok,
                                    );
                                    let w = g.size().x;
                                    p.galley(pos2(x2 + 4.0, cy - g.size().y / 2.0), g, pal.ok);
                                    p.text(
                                        pos2(x2 + 10.0 + w, cy),
                                        Align2::LEFT_CENTER,
                                        format!("−{}", diff.removed),
                                        mono(size::SMALL),
                                        pal.fail,
                                    );
                                }
                            }
                            let x3 = x2 + cols[6].width;
                            p.text(
                                pos2(x3 + 4.0, cy),
                                Align2::LEFT_CENTER,
                                super::fmt_ms(r.elapsed_ms),
                                mono(size::SMALL),
                                pal.muted,
                            );
                        } else {
                            p.text(
                                pos2(x + 4.0, cy),
                                Align2::LEFT_CENTER,
                                "not checked",
                                body(size::SMALL),
                                pal.faint,
                            );
                        }
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() {
                            actions.push(Action::OpenDevice(d.name.clone()));
                        }
                    }
                }
            }
        });
    });
}

/// Narrow list next to the device detail (same filters and order).
pub fn compact_list(
    ui: &mut Ui,
    pal: &Palette,
    data: &AppData,
    st: &mut UiState,
    actions: &mut Vec<Action>,
) {
    let devices = data.devices();
    let items: Vec<ListItem> = items(data, st)
        .into_iter()
        .filter(|i| matches!(i, ListItem::Device(_)))
        .collect();
    let mut seen = BTreeSet::new();
    let items: Vec<usize> = items
        .into_iter()
        .filter_map(|i| match i {
            ListItem::Device(i) if seen.insert(i) => Some(i),
            _ => None,
        })
        .collect();
    egui::Frame::new()
        .inner_margin(egui::Margin::same(space::M as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if widgets::ghost_button(ui, pal, ph::ARROW_LEFT, "All devices")
                    .on_hover_text("Back to the table (Esc)")
                    .clicked()
                {
                    actions.push(Action::CloseDevice);
                }
            });
            ui.add_space(space::XS);
            let mut focus = std::mem::take(&mut st.focus_search);
            let w = ui.available_width() - 20.0;
            widgets::search_field(
                ui,
                pal,
                &mut st.filters.query,
                "Filter devices",
                None,
                w,
                &mut focus,
            );
            st.focus_search = focus;
            if st.filters.is_active() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} shown", items.len()))
                            .font(body(size::CAPTION))
                            .color(pal.muted),
                    );
                    if widgets::link_button(ui, pal, "Clear filters").clicked() {
                        st.filters.clear();
                    }
                });
            }
        });
    ui.spacing_mut().item_spacing.y = 0.0;
    let h = 48.0;
    let scroll_to = st.list_scroll_to.take().and(
        st.selected
            .as_deref()
            .and_then(|s| items.iter().position(|i| devices[*i].name == s)),
    );
    egui::ScrollArea::vertical()
        .id_salt("compact_list")
        .auto_shrink(false)
        .show_rows(ui, h, items.len(), |ui, range| {
            // Measured inside the scroll area (after the scrollbar), so rows
            // never make the resizable panel grow by itself.
            let width = ui.available_width();
            if let Some(target) = scroll_to {
                let top = ui.max_rect().top() + (target as f32 - range.start as f32) * h;
                ui.scroll_to_rect(
                    Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(10.0, h)),
                    None,
                );
            }
            for i in range {
                let d = &devices[items[i]];
                let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
                let selected = st.selected.as_deref() == Some(d.name.as_str());
                let p = ui.painter();
                if selected {
                    p.rect_filled(
                        rect.shrink2(vec2(6.0, 2.0)),
                        6,
                        Palette::mix(pal.accent, pal.surface, 0.16),
                    );
                } else if resp.hovered() {
                    p.rect_filled(rect.shrink2(vec2(6.0, 2.0)), 6, pal.hover);
                }
                let key = data.run.key_of(&d.name);
                let phase = data.run.active_phase(&d.name);
                let cy = rect.center().y;
                match phase {
                    Some(ph_) if ph_ != crate::phase::Phase::Queued => {
                        let r =
                            Rect::from_center_size(pos2(rect.left() + 24.0, cy), vec2(14.0, 14.0));
                        egui::Spinner::new()
                            .size(14.0)
                            .color(pal.accent_text)
                            .paint_at(ui, r);
                    }
                    _ => widgets::paint_status_icon(p, pos2(rect.left() + 24.0, cy), key, pal),
                }
                let text_w = rect.width() - 52.0;
                let g = widgets::elided(p, d.name.clone(), medium(size::BODY), pal.text, text_w);
                p.galley(
                    pos2(rect.left() + 42.0, cy - 8.0 - g.size().y / 2.0),
                    g,
                    pal.text,
                );
                let line = match (phase, data.run.reports.get(&d.name)) {
                    (Some(phase), _) => format!("{}…", phase.label()),
                    (None, Some(r)) => model::reason(r),
                    (None, None) => format!("{} · not checked", model::vendor_name(d)),
                };
                let g = widgets::elided(p, line, body(size::CAPTION), pal.muted, text_w);
                p.galley(
                    pos2(rect.left() + 42.0, cy + 9.0 - g.size().y / 2.0),
                    g,
                    pal.muted,
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(Action::OpenDevice(d.name.clone()));
                }
            }
        });
}
