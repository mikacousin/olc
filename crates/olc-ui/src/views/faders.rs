//! Tactile vector fader bank view with page switching, pinning (`FIX`), and Flash.

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_show::{Fader, FaderFlags, FaderType};

use crate::theme::DARK;

/// Draw a custom vertical console fader with graduated track and beveled cap.
pub fn draw_pro_fader(ui: &mut egui::Ui, level: &mut f32, accent: Color32) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(46.0, 164.0), Sense::click_and_drag());
    let track_top = rect.top() + 12.0;
    let track_bottom = rect.bottom() - 12.0;
    let track_h = (track_bottom - track_top).max(1.0);

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let next = ((track_bottom - pos.y) / track_h).clamp(0.0, 1.0);
            if (next - *level).abs() > 1e-4 {
                *level = next;
                resp.mark_changed();
            }
        }
    } else if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            *level = (*level + scroll / 400.0).clamp(0.0, 1.0);
            resp.mark_changed();
        }
    }

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), DARK.bg_surface);

    // Recessed center slot
    let groove_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, (track_top + track_bottom) * 0.5),
        Vec2::new(8.0, track_h),
    );
    painter.rect_filled(groove_rect, 3.0, DARK.bg_input);

    // Tick marks at 0%, 25%, 50%, 75%, 100%
    for frac in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let y = track_bottom - frac * track_h;
        painter.line_segment(
            [
                egui::pos2(rect.left() + 6.0, y),
                egui::pos2(groove_rect.left() - 3.0, y),
            ],
            Stroke::new(1.0, DARK.border_control),
        );
        painter.line_segment(
            [
                egui::pos2(groove_rect.right() + 3.0, y),
                egui::pos2(rect.right() - 6.0, y),
            ],
            Stroke::new(1.0, DARK.border_control),
        );
    }

    // Active level fill inside groove
    let clamped = level.clamp(0.0, 1.0);
    let cap_y = track_bottom - clamped * track_h;
    if clamped > 0.0 {
        let fill_rect = egui::Rect::from_min_max(
            egui::pos2(groove_rect.left() + 1.0, cap_y),
            egui::pos2(groove_rect.right() - 1.0, groove_rect.bottom()),
        );
        painter.rect_filled(fill_rect, 2.0, accent);
    }

    // Tactile fader cap
    let cap_rect =
        egui::Rect::from_center_size(egui::pos2(rect.center().x, cap_y), Vec2::new(34.0, 16.0));
    let cap_border = if resp.hovered() || resp.dragged() {
        accent
    } else {
        DARK.border_hover
    };
    painter.rect(
        cap_rect,
        CornerRadius::same(3),
        DARK.bg_control_active,
        Stroke::new(1.2, cap_border),
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [
            egui::pos2(cap_rect.left() + 4.0, cap_y),
            egui::pos2(cap_rect.right() - 4.0, cap_y),
        ],
        Stroke::new(1.5, accent),
    );

    resp
}

/// Pin or unpin `slot` across all pages in `core.show.faders`.
pub fn toggle_fix_fader(core: &mut CoreApp, slot: u16) -> bool {
    if core.show.faders.fixed_faders.contains_key(&slot) {
        core.show.faders.unfix_fader(slot);
        false
    } else {
        let page = core.show.faders.active_page;
        let current = core
            .show
            .faders
            .get_effective(page, slot)
            .cloned()
            .unwrap_or_else(|| default_slot_fader(slot));
        core.show.faders.fix_fader(slot, current);
        true
    }
}

fn default_slot_fader(slot: u16) -> Fader {
    Fader {
        index: slot,
        fader_type: if slot == 0 {
            FaderType::Sequence
        } else {
            FaderType::None
        },
        target_id: if slot == 0 { Some(1) } else { None },
        text: if slot == 0 {
            "Seq 1".into()
        } else {
            format!("Fader {}", slot + 1)
        },
        level: if slot == 0 { 1.0 } else { 0.0 },
        flags: FaderFlags::default(),
    }
}

fn cycle_fader_type(fader: &mut Fader) {
    match fader.fader_type {
        FaderType::None => {
            fader.fader_type = FaderType::Sequence;
            fader.target_id = Some(1);
            fader.text = "Seq 1".into();
        }
        FaderType::Sequence => {
            fader.fader_type = FaderType::Preset;
            fader.target_id = Some(1);
            fader.text = "Preset 1".into();
        }
        FaderType::Preset => {
            fader.fader_type = FaderType::Effect;
            fader.target_id = Some(1);
            fader.text = "FX 1".into();
        }
        FaderType::Effect => {
            fader.fader_type = FaderType::Main;
            fader.target_id = None;
            fader.text = "Main".into();
        }
        _ => {
            fader.fader_type = FaderType::None;
            fader.target_id = None;
            fader.text = format!("Fader {}", fader.index + 1);
        }
    }
}

/// Render the multi-page Fader Bank view.
pub fn show_faders(ui: &mut egui::Ui, core: &mut CoreApp) {
    let max_pages = core.show.faders.max_pages.max(1);
    ui.horizontal_wrapped(|ui| {
        if ui.button("<").clicked() && core.show.faders.active_page > 1 {
            core.show.faders.active_page -= 1;
        }
        ui.label(
            RichText::new(format!(
                "Page {} / {}",
                core.show.faders.active_page, max_pages
            ))
            .monospace()
            .strong(),
        );
        if ui.button(">").clicked() && core.show.faders.active_page < max_pages {
            core.show.faders.active_page += 1;
        }
        ui.separator();
        for p in 1..=max_pages.min(5) {
            let active = core.show.faders.active_page == p;
            let btn = egui::Button::new(format!("P{p}")).fill(if active {
                DARK.accent_fill
            } else {
                DARK.bg_control
            });
            if ui.add(btn).clicked() {
                core.show.faders.active_page = p;
            }
        }
    });

    ui.separator();

    const FADER_STRIP_W: f32 = 88.0;
    let count = core.show.faders.faders_per_page.clamp(1, 12);
    let page = core.show.faders.active_page;

    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.horizontal(|ui| {
                for slot in 0..count {
                    let is_fixed = core.show.faders.fixed_faders.contains_key(&slot);
                    let mut fader = core
                        .show
                        .faders
                        .get_effective(page, slot)
                        .cloned()
                        .unwrap_or_else(|| default_slot_fader(slot));

                    let accent = if is_fixed {
                        DARK.parked
                    } else if fader.fader_type == FaderType::Sequence {
                        DARK.tracking_up
                    } else if fader.fader_type == FaderType::Main {
                        DARK.selected
                    } else {
                        DARK.accent
                    };

                    let mut changed = false;
                    egui::Frame::new()
                        .fill(DARK.bg_card)
                        .stroke(Stroke::new(1.0, DARK.border_control))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 6))
                        .show(ui, |ui| {
                            ui.set_width(FADER_STRIP_W);
                            ui.set_max_width(FADER_STRIP_W);
                            ui.vertical_centered(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("#{}", slot + 1))
                                            .monospace()
                                            .small()
                                            .color(DARK.text_muted),
                                    );
                                    let fix_btn = egui::Button::new(
                                        RichText::new("FIX").small().color(if is_fixed {
                                            DARK.parked
                                        } else {
                                            DARK.text_muted
                                        }),
                                    );
                                    if ui.add(fix_btn).clicked() {
                                        toggle_fix_fader(core, slot);
                                    }
                                });

                                if ui
                                    .add_sized(
                                        [FADER_STRIP_W, 20.0],
                                        egui::Button::new(
                                            RichText::new(&fader.text).small().color(accent),
                                        )
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    cycle_fader_type(&mut fader);
                                    changed = true;
                                }

                                if matches!(
                                    fader.fader_type,
                                    FaderType::Sequence | FaderType::Preset | FaderType::Effect
                                ) {
                                    ui.horizontal(|ui| {
                                        let mut tid = fader.target_id.unwrap_or(1);
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut tid)
                                                    .range(1..=999)
                                                    .prefix("#"),
                                            )
                                            .changed()
                                        {
                                            fader.target_id = Some(tid);
                                            changed = true;
                                        }
                                        if fader.fader_type == FaderType::Sequence {
                                            if ui.small_button("GO").clicked() {
                                                core.go(Some(tid));
                                            }
                                            if ui.small_button("||").clicked() {
                                                core.pause(Some(tid));
                                            }
                                        }
                                    });
                                }

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (lbl, flag) in [
                                        ("INH", &mut fader.flags.inhibitive),
                                        ("SOLO", &mut fader.flags.solo_mode),
                                        ("LOCK", &mut fader.flags.locked),
                                    ] {
                                        if ui
                                            .selectable_label(*flag, RichText::new(lbl).small())
                                            .clicked()
                                        {
                                            *flag = !*flag;
                                            changed = true;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (lbl, flag) in [
                                        ("EXCL", &mut fader.flags.exclude_record),
                                        ("GM", &mut fader.flags.exempt_grand_master),
                                        ("SWOP", &mut fader.flags.swop_protect),
                                    ] {
                                        if ui
                                            .selectable_label(*flag, RichText::new(lbl).small())
                                            .clicked()
                                        {
                                            *flag = !*flag;
                                            changed = true;
                                        }
                                    }
                                });

                                if draw_pro_fader(ui, &mut fader.level, accent).changed() {
                                    changed = true;
                                }

                                let pct = (fader.level * 100.0).round() as u32;
                                ui.label(RichText::new(format!("{pct}%")).monospace().small());

                                let flash_resp = ui.add_sized(
                                    [FADER_STRIP_W, 20.0],
                                    egui::Button::new(RichText::new("FLASH").small())
                                        .sense(Sense::click_and_drag()),
                                );
                                if flash_resp.is_pointer_button_down_on() {
                                    fader.level = 1.0;
                                    changed = true;
                                }
                            });
                        });

                    if changed {
                        if fader.fader_type == FaderType::Main {
                            core.set_grand_master(fader.level);
                        }
                        if is_fixed {
                            core.show.faders.fix_fader(slot, fader);
                        } else {
                            core.show.faders.set_fader(page, fader);
                        }
                    }
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_fix_pins_and_unpins_fader_across_pages() {
        let mut core = CoreApp::default();
        core.show.faders.set_fader(1, default_slot_fader(0));
        assert!(toggle_fix_fader(&mut core, 0));
        assert!(core.show.faders.fixed_faders.contains_key(&0));
        assert_eq!(
            core.show
                .faders
                .get_effective(4, 0)
                .map(|f| f.text.as_str()),
            Some("Seq 1")
        );
        assert!(!toggle_fix_fader(&mut core, 0));
        assert!(!core.show.faders.fixed_faders.contains_key(&0));
    }
}
