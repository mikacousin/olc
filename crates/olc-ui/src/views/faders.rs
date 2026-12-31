//! Tactile vector fader bank view with Performance mode, Fader Config popover, and Edit mode.

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_show::{EffectFaderMode, Fader, FaderFlags, FaderType, fader_level_to_centered_scale};

use crate::theme::DARK;

const LIVE_STRIP_W: f32 = 92.0;
const LIVE_SCRIBBLE_H: f32 = 68.0;
const LIVE_STRIP_H: f32 = 328.0;
const EDIT_STRIP_W: f32 = 122.0;
const EDIT_CARD_H: f32 = 148.0;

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

/// Clear a fader slot (unpinning if fixed and resetting to `FaderType::None`).
pub(crate) fn clear_fader_slot(core: &mut CoreApp, page: u16, slot: u16) {
    core.show.faders.unfix_fader(slot);
    let empty = Fader {
        index: slot,
        fader_type: FaderType::None,
        target_id: None,
        text: format!("Fader {}", slot + 1),
        level: 0.0,
        flags: FaderFlags::default(),
        ..Default::default()
    };
    core.show.faders.set_fader(page, empty);
}

pub(crate) fn fader_type_label(ft: FaderType) -> &'static str {
    match ft {
        FaderType::None => "None",
        FaderType::Main => "Main Fader",
        FaderType::Sequence => "Sequence",
        FaderType::Preset => "Preset",
        FaderType::Channels => "Channels",
        FaderType::Effect => "Effect",
        FaderType::FxMaster => "FX Master",
    }
}

pub(crate) fn fader_accent(ft: FaderType, is_fixed: bool) -> Color32 {
    if is_fixed {
        return DARK.parked;
    }
    match ft {
        FaderType::Main => DARK.selected,
        FaderType::Sequence => DARK.tracking_up,
        FaderType::Preset => DARK.accent,
        FaderType::Effect | FaderType::FxMaster => Color32::from_rgb(176, 120, 230),
        FaderType::Channels => DARK.success,
        FaderType::None => DARK.text_muted,
    }
}

pub(crate) fn active_flag_badges(flags: &FaderFlags) -> String {
    let specs = [
        ("GM", flags.exempt_grand_master),
        ("NoRec", flags.exclude_record),
        ("INH", flags.inhibitive),
        ("SOLO", flags.solo_mode),
        ("SWOP", flags.swop_protect),
        ("LOCK", flags.locked),
    ];
    let active: Vec<&str> = specs
        .into_iter()
        .filter_map(|(lbl, on)| on.then_some(lbl))
        .collect();
    active.join(" · ")
}

pub(crate) fn fader_target_subtitle(core: &CoreApp, fader: &Fader) -> String {
    let tid = fader.target_id.unwrap_or(1);
    match fader.fader_type {
        FaderType::Main => "Main Fader".to_string(),
        FaderType::Sequence => match core.show.sequences.get(&tid) {
            Some(seq) if !seq.text.trim().is_empty() => format!("Seq {tid} · {}", seq.text),
            _ => format!("Seq {tid}"),
        },
        FaderType::Effect => {
            let mode_str = match fader.effect_mode {
                EffectFaderMode::Size => "Size",
                EffectFaderMode::Rate => "Rate",
                EffectFaderMode::Both => "Size+Rate",
            };
            let mod_tag = if fader.modifier_only { " (MOD)" } else { "" };
            match core.show.effects.get(tid) {
                Some(fx) if !fx.label.trim().is_empty() => {
                    format!("FX {tid} · {}{mod_tag}", fx.label)
                }
                _ => format!("FX {tid} · {mode_str}{mod_tag}"),
            }
        }
        FaderType::Preset => format!("Preset {tid}"),
        FaderType::Channels => format!("Ch {tid}"),
        FaderType::FxMaster => "FX Master".to_string(),
        FaderType::None => "—".to_string(),
    }
}

fn default_slot_fader(slot: u16) -> Fader {
    Fader {
        index: slot,
        fader_type: FaderType::None,
        target_id: None,
        text: format!("Fader {}", slot + 1),
        level: 0.0,
        flags: FaderFlags::default(),
        ..Default::default()
    }
}

fn assign_fader_type(fader: &mut Fader, next_type: FaderType, current_main_level: f32) {
    if fader.fader_type == next_type {
        return;
    }
    fader.fader_type = next_type;
    match next_type {
        FaderType::None => {
            fader.target_id = None;
            fader.text = format!("Fader {}", fader.index + 1);
        }
        FaderType::Main => {
            fader.target_id = None;
            fader.text = "Main Fader".into();
            fader.level = current_main_level.clamp(0.0, 1.0);
        }
        FaderType::FxMaster => {
            fader.target_id = None;
            fader.text = "FX Master".into();
        }
        FaderType::Sequence => {
            let tid = fader.target_id.unwrap_or(1);
            fader.target_id = Some(tid);
            fader.text = format!("Seq {tid}");
        }
        FaderType::Preset => {
            let tid = fader.target_id.unwrap_or(1);
            fader.target_id = Some(tid);
            fader.text = format!("Preset {tid}");
        }
        FaderType::Channels => {
            let tid = fader.target_id.unwrap_or(1);
            fader.target_id = Some(tid);
            fader.text = format!("Ch {tid}");
        }
        FaderType::Effect => {
            let tid = fader.target_id.unwrap_or(1);
            fader.target_id = Some(tid);
            fader.text = format!("FX {tid}");
        }
    }
}

fn has_numeric_target(ft: FaderType) -> bool {
    matches!(
        ft,
        FaderType::Sequence | FaderType::Preset | FaderType::Effect | FaderType::Channels
    )
}

fn save_fader_slot(core: &mut CoreApp, page: u16, slot: u16, is_fixed: bool, fader: Fader) {
    let is_effect = fader.fader_type == FaderType::Effect;
    if fader.fader_type == FaderType::Main {
        core.set_grand_master(fader.level);
    }
    if is_fixed {
        core.show.faders.fix_fader(slot, fader);
    } else {
        core.show.faders.set_fader(page, fader);
    }
    if is_effect {
        core.sync_effect_fader(page, slot);
    }
}

/// Render the multi-page Fader Bank view.
pub fn show_faders(ui: &mut egui::Ui, core: &mut CoreApp) {
    let edit_id = ui.make_persistent_id("faders_edit_mode");
    let cfg_id = ui.make_persistent_id("faders_config_slot");
    let mut edit_mode = ui.data_mut(|d| d.get_temp::<bool>(edit_id).unwrap_or(false));
    let mut config_slot = ui.data_mut(|d| d.get_temp::<Option<u16>>(cfg_id).unwrap_or(None));

    let max_pages = core.show.faders.max_pages.max(1);
    ui.horizontal_wrapped(|ui| {
        if ui.button("<").clicked() {
            core.show.faders.step_page(-1);
        }
        ui.label(
            RichText::new(format!(
                "Page {} / {}",
                core.show.faders.active_page, max_pages
            ))
            .monospace()
            .strong(),
        );
        if ui.button(">").clicked() {
            core.show.faders.step_page(1);
        }
        ui.separator();
        ui.checkbox(&mut core.show.faders.skip_empty_pages, "Skip Empty");
        ui.separator();
        let edit_btn = egui::Button::new(RichText::new("Edit").strong().color(if edit_mode {
            DARK.bg_window
        } else {
            DARK.text_primary
        }))
        .fill(if edit_mode {
            DARK.warning
        } else {
            DARK.bg_control
        });
        if ui.add(edit_btn).clicked() {
            edit_mode = !edit_mode;
            ui.data_mut(|d| d.insert_temp(edit_id, edit_mode));
        }
    });

    ui.separator();

    let count = core.show.faders.faders_per_page.clamp(1, 12);
    let page = core.show.faders.active_page;

    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.horizontal_top(|ui| {
                for slot in 0..count {
                    if edit_mode {
                        render_edit_card(ui, core, page, slot, &mut config_slot);
                    } else {
                        render_live_strip(ui, core, page, slot, &mut config_slot);
                    }
                }
            });
        });

    if let Some(slot) = config_slot {
        show_fader_config_window(ui.ctx(), core, page, slot, &mut config_slot);
    }

    ui.data_mut(|d| d.insert_temp(cfg_id, config_slot));
}

fn render_live_strip(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    page: u16,
    slot: u16,
    config_slot: &mut Option<u16>,
) {
    let is_fixed = core.show.faders.fixed_faders.contains_key(&slot);
    let mut fader = core
        .show
        .faders
        .get_effective(page, slot)
        .cloned()
        .unwrap_or_else(|| default_slot_fader(slot));

    if fader.fader_type == FaderType::Main {
        fader.level = core.show.grand_master;
    }

    let accent = fader_accent(fader.fader_type, is_fixed);
    let subtitle = fader_target_subtitle(core, &fader);
    let badges = active_flag_badges(&fader.flags);
    let mut changed = false;

    let frame_resp = egui::Frame::new()
        .fill(DARK.bg_card)
        .stroke(Stroke::new(
            1.0,
            if is_fixed {
                DARK.parked
            } else {
                DARK.border_control
            },
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 6))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(LIVE_STRIP_W, LIVE_STRIP_H));
            ui.set_max_size(Vec2::new(LIVE_STRIP_W, LIVE_STRIP_H));
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                // Fixed-height OLED Scribble Strip (68 px)
                egui::Frame::new()
                    .fill(DARK.bg_input)
                    .stroke(Stroke::new(1.0, accent.linear_multiply(0.55)))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(LIVE_STRIP_W - 8.0, LIVE_SCRIBBLE_H),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.set_min_size(Vec2::new(LIVE_STRIP_W - 8.0, LIVE_SCRIBBLE_H));
                                ui.set_max_size(Vec2::new(LIVE_STRIP_W - 8.0, LIVE_SCRIBBLE_H));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("#{}", slot + 1))
                                            .monospace()
                                            .small()
                                            .color(DARK.text_muted),
                                    );
                                    if is_fixed {
                                        ui.label(
                                            RichText::new("FIX")
                                                .small()
                                                .strong()
                                                .color(DARK.parked),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add_sized(
                                                    [18.0, 16.0],
                                                    egui::Button::new(RichText::new("⚙").small()),
                                                )
                                                .on_hover_text("Fader Config")
                                                .clicked()
                                            {
                                                *config_slot = Some(slot);
                                            }
                                        },
                                    );
                                });
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&fader.text).small().strong().color(accent),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&subtitle).small().color(DARK.text_secondary),
                                    )
                                    .truncate(),
                                );
                                let badge_txt = if badges.is_empty() { " " } else { &badges };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(badge_txt).small().color(DARK.accent),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    });

                ui.add_space(4.0);
                if draw_pro_fader(ui, &mut fader.level, accent).changed() {
                    changed = true;
                }

                let readout = if fader.fader_type == FaderType::Effect && fader.modifier_only {
                    let mult = fader_level_to_centered_scale(
                        fader.level,
                        fader.min_scale,
                        fader.max_scale,
                    );
                    format!("{mult:.2}x")
                } else {
                    let pct = (fader.level * 100.0).round() as u32;
                    format!("{pct}%")
                };
                ui.allocate_ui_with_layout(
                    Vec2::new(LIVE_STRIP_W, 16.0),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.set_min_size(Vec2::new(LIVE_STRIP_W, 16.0));
                        ui.label(RichText::new(readout).monospace().small());
                    },
                );

                if fader.fader_type == FaderType::Effect && fader.modifier_only {
                    if ui
                        .add_sized(
                            [LIVE_STRIP_W, 22.0],
                            egui::Button::new(RichText::new("1.0x").small()),
                        )
                        .on_hover_text("Reset modifier to 50% (1.0x)")
                        .clicked()
                    {
                        fader.level = 0.5;
                        changed = true;
                    }
                } else {
                    let flash_resp = ui.add_sized(
                        [LIVE_STRIP_W, 22.0],
                        egui::Button::new(RichText::new("FLASH").small())
                            .sense(Sense::click_and_drag()),
                    );
                    if flash_resp.is_pointer_button_down_on() {
                        fader.level = 1.0;
                        changed = true;
                    }
                }

                // Fixed-height Transport slot below FLASH (22 px) so all faders align identically
                ui.allocate_ui_with_layout(
                    Vec2::new(LIVE_STRIP_W, 22.0),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.set_min_size(Vec2::new(LIVE_STRIP_W, 22.0));
                        ui.set_max_size(Vec2::new(LIVE_STRIP_W, 22.0));
                        if fader.fader_type == FaderType::Sequence {
                            let tid = fader.target_id.unwrap_or(1);
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("GO").small())
                                        .min_size(Vec2::new(44.0, 20.0)),
                                )
                                .clicked()
                            {
                                core.go(Some(tid));
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("||").small())
                                        .min_size(Vec2::new(44.0, 20.0)),
                                )
                                .clicked()
                            {
                                core.pause(Some(tid));
                            }
                        }
                    },
                );
            });
        })
        .response;

    if frame_resp.secondary_clicked() {
        *config_slot = Some(slot);
    }

    if changed {
        save_fader_slot(core, page, slot, is_fixed, fader);
    }
}

fn render_edit_card(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    page: u16,
    slot: u16,
    config_slot: &mut Option<u16>,
) {
    let is_fixed = core.show.faders.fixed_faders.contains_key(&slot);
    let mut fader = core
        .show
        .faders
        .get_effective(page, slot)
        .cloned()
        .unwrap_or_else(|| default_slot_fader(slot));

    let accent = fader_accent(fader.fader_type, is_fixed);
    let badges = active_flag_badges(&fader.flags);
    let unlocked = !fader.flags.locked;
    let mut changed = false;

    egui::Frame::new()
        .fill(DARK.bg_card)
        .stroke(Stroke::new(
            1.0,
            if is_fixed {
                DARK.parked
            } else {
                DARK.border_control
            },
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 6))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(EDIT_STRIP_W, EDIT_CARD_H));
            ui.set_max_size(Vec2::new(EDIT_STRIP_W, EDIT_CARD_H));
            ui.vertical(|ui| {
                // Row 1: #N + FIX (20 px)
                ui.allocate_ui_with_layout(
                    Vec2::new(EDIT_STRIP_W, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(
                            RichText::new(format!("#{}", slot + 1))
                                .monospace()
                                .strong()
                                .color(accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let fix_btn = egui::Button::new(RichText::new("FIX").small().color(
                                if is_fixed {
                                    DARK.bg_window
                                } else {
                                    DARK.text_muted
                                },
                            ))
                            .fill(if is_fixed {
                                DARK.parked
                            } else {
                                DARK.bg_control
                            });
                            if ui.add(fix_btn).clicked() {
                                toggle_fix_fader(core, slot);
                            }
                        });
                    },
                );

                // Row 2: Type ComboBox (22 px)
                ui.allocate_ui_with_layout(
                    Vec2::new(EDIT_STRIP_W, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add_enabled_ui(unlocked, |ui| {
                            egui::ComboBox::from_id_salt(("fader_edit_type", page, slot))
                                .width(EDIT_STRIP_W - 8.0)
                                .selected_text(fader_type_label(fader.fader_type))
                                .show_ui(ui, |ui| {
                                    for ft in [
                                        FaderType::None,
                                        FaderType::Main,
                                        FaderType::Sequence,
                                        FaderType::Preset,
                                        FaderType::Channels,
                                        FaderType::Effect,
                                        FaderType::FxMaster,
                                    ] {
                                        if ui
                                            .selectable_label(
                                                fader.fader_type == ft,
                                                fader_type_label(ft),
                                            )
                                            .clicked()
                                        {
                                            assign_fader_type(
                                                &mut fader,
                                                ft,
                                                core.show.grand_master,
                                            );
                                            changed = true;
                                        }
                                    }
                                });
                        });
                    },
                );

                // Row 3: Target #ID or reserved 22 px spacer
                ui.allocate_ui_with_layout(
                    Vec2::new(EDIT_STRIP_W, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_size(Vec2::new(EDIT_STRIP_W, 22.0));
                        if has_numeric_target(fader.fader_type) {
                            ui.add_enabled_ui(unlocked, |ui| {
                                let mut tid = fader.target_id.unwrap_or(1);
                                ui.label(RichText::new("Target:").small());
                                if ui
                                    .add(egui::DragValue::new(&mut tid).range(1..=999).prefix("#"))
                                    .changed()
                                {
                                    fader.target_id = Some(tid);
                                    changed = true;
                                }
                            });
                        }
                    },
                );

                // Row 4: Label TextEdit (22 px)
                ui.allocate_ui_with_layout(
                    Vec2::new(EDIT_STRIP_W, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add_enabled_ui(unlocked, |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut fader.text)
                                        .desired_width(EDIT_STRIP_W - 6.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                    },
                );

                // Row 5: Active flags summary (16 px)
                ui.allocate_ui_with_layout(
                    Vec2::new(EDIT_STRIP_W, 16.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        let txt = if badges.is_empty() { "—" } else { &badges };
                        ui.add(
                            egui::Label::new(RichText::new(txt).small().color(DARK.accent))
                                .truncate(),
                        );
                    },
                );

                // Row 6: Options… + Clear (22 px)
                ui.allocate_ui_with_layout(
                    Vec2::new(EDIT_STRIP_W, 22.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if ui
                            .add_sized([66.0, 20.0], egui::Button::new("Options…"))
                            .clicked()
                        {
                            *config_slot = Some(slot);
                        }
                        if ui
                            .add_enabled(
                                unlocked,
                                egui::Button::new(RichText::new("Clear").color(DARK.danger)),
                            )
                            .clicked()
                        {
                            clear_fader_slot(core, page, slot);
                            changed = false;
                        }
                    },
                );
            });
        });

    if changed {
        save_fader_slot(core, page, slot, is_fixed, fader);
    }
}

fn show_fader_config_window(
    ctx: &egui::Context,
    core: &mut CoreApp,
    page: u16,
    slot: u16,
    config_slot: &mut Option<u16>,
) {
    let is_fixed = core.show.faders.fixed_faders.contains_key(&slot);
    let mut fader = core
        .show
        .faders
        .get_effective(page, slot)
        .cloned()
        .unwrap_or_else(|| default_slot_fader(slot));
    let unlocked = !fader.flags.locked;

    let mut keep_open = true;
    let mut changed = false;
    let mut cleared = false;

    egui::Window::new(format!("Fader #{} Config (Page {page})", slot + 1))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let mut fix_val = is_fixed;
                if ui.checkbox(&mut fix_val, "Fix across all pages").changed() {
                    toggle_fix_fader(core, slot);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            unlocked,
                            egui::Button::new(RichText::new("Clear Fader").color(DARK.danger)),
                        )
                        .clicked()
                    {
                        clear_fader_slot(core, page, slot);
                        cleared = true;
                    }
                });
            });

            ui.separator();

            ui.add_enabled_ui(unlocked, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Type:");
                    egui::ComboBox::from_id_salt(("fader_cfg_type", page, slot))
                        .selected_text(fader_type_label(fader.fader_type))
                        .show_ui(ui, |ui| {
                            for ft in [
                                FaderType::None,
                                FaderType::Main,
                                FaderType::Sequence,
                                FaderType::Preset,
                                FaderType::Channels,
                                FaderType::Effect,
                                FaderType::FxMaster,
                            ] {
                                if ui
                                    .selectable_label(fader.fader_type == ft, fader_type_label(ft))
                                    .clicked()
                                {
                                    assign_fader_type(&mut fader, ft, core.show.grand_master);
                                    changed = true;
                                }
                            }
                        });
                });

                if has_numeric_target(fader.fader_type) {
                    ui.horizontal(|ui| {
                        ui.label("Target:");
                        let mut tid = fader.target_id.unwrap_or(1);
                        if ui
                            .add(egui::DragValue::new(&mut tid).range(1..=999).prefix("#"))
                            .changed()
                        {
                            fader.target_id = Some(tid);
                            changed = true;
                        }
                        ui.label(
                            RichText::new(fader_target_subtitle(core, &fader))
                                .small()
                                .color(DARK.text_secondary),
                        );
                    });
                }

                ui.horizontal(|ui| {
                    ui.label("Label:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut fader.text).desired_width(180.0))
                        .changed()
                    {
                        changed = true;
                    }
                });
            });

            ui.separator();
            ui.label(RichText::new("Options").small().strong().color(DARK.accent));
            for (lbl, flag) in [
                ("Inhibitive", &mut fader.flags.inhibitive),
                ("Solo / Swop Mode", &mut fader.flags.solo_mode),
                ("Swop Protect", &mut fader.flags.swop_protect),
                ("Exclude from Record", &mut fader.flags.exclude_record),
                (
                    "Main Fader / Blackout Exempt",
                    &mut fader.flags.exempt_grand_master,
                ),
                ("Lock Fader", &mut fader.flags.locked),
            ] {
                if ui.checkbox(flag, lbl).changed() {
                    changed = true;
                }
            }

            if fader.fader_type == FaderType::Effect {
                ui.separator();
                ui.label(
                    RichText::new("Effect Fader Options")
                        .small()
                        .strong()
                        .color(DARK.accent),
                );
                ui.add_enabled_ui(unlocked, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Mode:");
                        let mode_lbl = match fader.effect_mode {
                            EffectFaderMode::Size => "Size",
                            EffectFaderMode::Rate => "Rate",
                            EffectFaderMode::Both => "Size + Rate",
                        };
                        egui::ComboBox::from_id_salt(("fader_fx_mode", page, slot))
                            .selected_text(mode_lbl)
                            .show_ui(ui, |ui| {
                                for (m, lbl) in [
                                    (EffectFaderMode::Size, "Size"),
                                    (EffectFaderMode::Rate, "Rate"),
                                    (EffectFaderMode::Both, "Size + Rate"),
                                ] {
                                    if ui.selectable_label(fader.effect_mode == m, lbl).clicked() {
                                        fader.effect_mode = m;
                                        changed = true;
                                    }
                                }
                            });
                    });

                    if ui
                        .checkbox(&mut fader.modifier_only, "Modifier Only (50% = 1.0x)")
                        .changed()
                    {
                        if fader.modifier_only && fader.level <= 0.0 {
                            fader.level = 0.5;
                        }
                        changed = true;
                    }

                    if fader.modifier_only {
                        ui.horizontal(|ui| {
                            ui.label("Min:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut fader.min_scale)
                                        .range(0.0..=1.0)
                                        .speed(0.05),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.label("Max:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut fader.max_scale)
                                        .range(1.0..=8.0)
                                        .speed(0.1),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.label("Base Size:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut fader.base_size_scale)
                                        .range(0.0..=4.0)
                                        .speed(0.05),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            ui.label("Rate:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut fader.base_rate_scale)
                                        .range(0.0..=4.0)
                                        .speed(0.05),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                    }

                    ui.horizontal(|ui| {
                        let ch_txt = if fader.effect_channels.is_empty() {
                            "Auto (Sel)".to_string()
                        } else {
                            format!("{} ch", fader.effect_channels.len())
                        };
                        ui.label(format!("Channels: {ch_txt}"));
                        if ui.small_button("Capture Sel").clicked() {
                            fader.effect_channels = core.selection.as_slice().to_vec();
                            changed = true;
                        }
                        if ui.small_button("Auto").clicked() {
                            fader.effect_channels.clear();
                            changed = true;
                        }
                    });
                });
            }

            if fader.fader_type == FaderType::Sequence {
                let tid = fader.target_id.unwrap_or(1);
                if let Some(seq) = core.show.sequences.get_mut(&tid) {
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Sequence #{tid} Playback Options"))
                            .small()
                            .strong()
                            .color(DARK.accent),
                    );
                    ui.checkbox(&mut seq.wrap_around, "Wrap Around");
                    ui.checkbox(&mut seq.release_on_end, "Release on End");
                }
            }
        });

    if !cleared && changed {
        save_fader_slot(core, page, slot, is_fixed, fader);
    }

    if !keep_open || cleared {
        *config_slot = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_badges_and_subtitles_format_cleanly() {
        let flags = FaderFlags {
            inhibitive: true,
            locked: true,
            ..Default::default()
        };
        assert_eq!(active_flag_badges(&flags), "INH · LOCK");

        let core = CoreApp::default();
        let mut seq_fader = default_slot_fader(0);
        assert_eq!(fader_target_subtitle(&core, &seq_fader), "—");
        assign_fader_type(&mut seq_fader, FaderType::Sequence, core.show.grand_master);
        assert_eq!(fader_target_subtitle(&core, &seq_fader), "Seq 1 · Main");

        let empty = default_slot_fader(1);
        assert_eq!(fader_target_subtitle(&core, &empty), "—");
    }

    #[test]
    fn toggle_fix_and_clear_fader_slot_work() {
        let mut core = CoreApp::default();
        assert!(toggle_fix_fader(&mut core, 0));
        assert!(core.show.faders.fixed_faders.contains_key(&0));

        clear_fader_slot(&mut core, 1, 0);
        assert!(!core.show.faders.fixed_faders.contains_key(&0));
        let reset = core
            .show
            .faders
            .get_effective(1, 0)
            .expect("slot 0 present");
        assert_eq!(reset.fader_type, FaderType::None);
        assert_eq!(reset.level, 0.0);
    }

    #[test]
    fn assigning_main_fader_preserves_100_percent_level() {
        let core = CoreApp::default();
        let mut f = default_slot_fader(2);
        assert_eq!(f.level, 0.0);
        assign_fader_type(&mut f, FaderType::Main, core.show.grand_master);
        assert_eq!(f.fader_type, FaderType::Main);
        assert_eq!(f.text, "Main Fader");
        assert_eq!(f.level, 1.0);
    }
}
