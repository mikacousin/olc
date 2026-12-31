//! Dockable Virtual Console physical desk surface (no separate OS window, no fader pages).

use std::collections::BTreeSet;

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::{CoreApp, EditMode, ExpectedTokenKind, RunnerStatus, expected_tokens_for_input};
use olc_i18n::tr;

use crate::command_bar::{CommandBarState, CommandStatus};
use crate::theme::DARK;

const DIGIT_BG: Color32 = Color32::from_rgb(44, 48, 56);
const CROSSFADE_A_COLOR: Color32 = Color32::from_rgb(76, 120, 210);
const CROSSFADE_B_COLOR: Color32 = Color32::from_rgb(205, 76, 76);

type VcKeySpec<'a> = (
    &'a str,
    &'a str,
    &'a str,
    Color32,
    Option<ExpectedTokenKind>,
);

/// Render the Virtual Console panel inside the workspace split/tab tree.
pub fn show_virtual_console(ui: &mut egui::Ui, core: &mut CoreApp, cmd: &mut CommandBarState) {
    let sc_id = ui.make_persistent_id("vc_show_shortcuts");
    let mut toggle_sc = ui.data_mut(|d| d.get_temp::<bool>(sc_id).unwrap_or(false));
    let f1_held = ui.input(|i| i.key_down(egui::Key::F1));

    // Compact top status & [F1] Shortcuts strip
    ui.horizontal(|ui| {
        let is_blind = core.edit_context.is_blind();
        let mode_lbl = match &core.edit_context.mode {
            EditMode::Live => "LIVE",
            EditMode::BlindCue { .. } => "BLIND CUE",
            EditMode::BlindPalette { .. } => "BLIND PAL",
        };
        let mode_btn = egui::Button::new(
            RichText::new(mode_lbl)
                .small()
                .strong()
                .color(DARK.bg_window),
        )
        .min_size(Vec2::new(78.0, 20.0))
        .fill(if is_blind { DARK.warning } else { DARK.success });
        if ui.add(mode_btn).clicked() {
            let target = if is_blind { "LIVE" } else { "BLIND" };
            run_cmd(core, cmd, target);
        }

        let bo = core.blackout;
        let bo_btn = egui::Button::new(RichText::new("BLACKOUT").small().strong().color(if bo {
            DARK.bg_window
        } else {
            DARK.danger
        }))
        .min_size(Vec2::new(84.0, 20.0))
        .fill(if bo { DARK.danger } else { DARK.bg_card });
        if ui.add(bo_btn).clicked() {
            core.set_blackout(!bo);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let active_sc = toggle_sc || f1_held;
            let sc_btn =
                egui::Button::new(RichText::new("[F1] Shortcuts").small().color(if active_sc {
                    DARK.bg_window
                } else {
                    DARK.text_secondary
                }))
                .min_size(Vec2::new(96.0, 20.0))
                .fill(if active_sc { DARK.accent } else { DARK.bg_card });
            if ui.add(sc_btn).clicked() {
                toggle_sc = !toggle_sc;
                ui.data_mut(|d| d.insert_temp(sc_id, toggle_sc));
            }
        });
    });

    let show_sc = toggle_sc || f1_held;
    let wide = ui.available_width() >= 1120.0;
    let expected = expected_tokens_for_input(&cmd.buffer);
    let has_input = !cmd.buffer.trim().is_empty();

    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            if wide {
                ui.horizontal_top(|ui| {
                    render_section(ui, tr("PLAYBACK"), |ui| {
                        render_playback(ui, core, show_sc);
                    });
                    render_section(ui, tr("CUE & SYSTEM"), |ui| {
                        render_cue_system(ui, core, cmd, &expected, show_sc);
                    });
                    render_section(ui, tr("KEYPAD & INTENSITY"), |ui| {
                        render_keypad(ui, core, cmd, &expected, has_input, show_sc);
                    });
                    render_section(ui, tr("LEVEL & NAV"), |ui| {
                        render_level_nav(ui, core, cmd, &expected, show_sc);
                    });
                    render_section(ui, tr("ATTRIBUTES & PALETTES"), |ui| {
                        render_attributes_palettes(ui, core, cmd, &expected, show_sc);
                    });
                });
            } else {
                // 2-tier Pro Desk layout: Upper Deck (System & Attributes) over Main Deck (Playback | Keypad | Level)
                ui.vertical(|ui| {
                    ui.horizontal_top(|ui| {
                        render_section(ui, tr("CUE & SYSTEM"), |ui| {
                            render_cue_system(ui, core, cmd, &expected, show_sc);
                        });
                        render_section(ui, tr("ATTRIBUTES & PALETTES"), |ui| {
                            render_attributes_palettes(ui, core, cmd, &expected, show_sc);
                        });
                    });
                    ui.horizontal_top(|ui| {
                        render_section(ui, tr("PLAYBACK"), |ui| {
                            render_playback(ui, core, show_sc);
                        });
                        render_section(ui, tr("KEYPAD & INTENSITY"), |ui| {
                            render_keypad(ui, core, cmd, &expected, has_input, show_sc);
                        });
                        render_section(ui, tr("LEVEL & NAV"), |ui| {
                            render_level_nav(ui, core, cmd, &expected, show_sc);
                        });
                    });
                });
            }
        });
}

fn render_section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(DARK.bg_panel)
        .stroke(Stroke::new(1.0, DARK.border_subtle))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                ui.label(RichText::new(title).small().strong().color(DARK.accent));
                body(ui);
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn vc_key(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: &str,
    size: Vec2,
    fill: Color32,
    fg: Color32,
    enabled: bool,
    show_sc: bool,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let bg = if !enabled {
        DARK.bg_window
    } else if resp.is_pointer_button_down_on() {
        fill.linear_multiply(1.25)
    } else if resp.hovered() {
        fill.linear_multiply(1.12)
    } else {
        fill
    };
    let text_color = if enabled { fg } else { DARK.text_muted };
    let border_color = if !enabled {
        DARK.border_subtle
    } else if resp.hovered() {
        DARK.accent
    } else {
        DARK.border_control
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, border_color),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.0),
        text_color,
    );
    if show_sc && !shortcut.is_empty() {
        painter.text(
            Pos2::new(rect.right() - 3.0, rect.bottom() - 2.0),
            egui::Align2::RIGHT_BOTTOM,
            shortcut,
            egui::FontId::proportional(8.5),
            DARK.text_muted,
        );
    }
    resp
}

fn draw_crossfade_fader(ui: &mut egui::Ui, label: &str, value: f32, color: Color32) -> Option<f32> {
    let mut updated = None;
    let val = value.clamp(0.0, 1.0);
    ui.vertical(|ui| {
        ui.label(RichText::new(label).small().strong().color(color));
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 118.0), Sense::click_and_drag());
        if (resp.dragged() || resp.clicked())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let t = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            updated = Some(t);
        }
        let painter = ui.painter_at(rect);
        let track = Rect::from_center_size(rect.center(), Vec2::new(6.0, rect.height() - 8.0));
        painter.rect_filled(track, CornerRadius::same(3), DARK.bg_card);
        let fill_h = track.height() * val;
        let fill_rect =
            Rect::from_min_max(Pos2::new(track.left(), track.bottom() - fill_h), track.max);
        painter.rect_filled(fill_rect, CornerRadius::same(3), color);
        let knob_y = track.bottom() - fill_h;
        let knob = Rect::from_center_size(Pos2::new(rect.center().x, knob_y), Vec2::new(22.0, 8.0));
        painter.rect_filled(knob, CornerRadius::same(2), DARK.text_primary);
    });
    updated
}

fn render_playback(ui: &mut egui::Ui, core: &mut CoreApp, show_sc: bool) {
    let (progress, status_txt) = if let Some(r) = core.runners.get(&core.active_sequence) {
        let p = r.transition_progress();
        let s = match r.status() {
            RunnerStatus::Idle => "Idle",
            RunnerStatus::Running => "Running",
            RunnerStatus::Paused => "Paused",
            RunnerStatus::Complete => "Complete",
        };
        (p, s)
    } else {
        (0.0, "Idle")
    };

    let preview_id = ui.make_persistent_id("vc_manual_xfade");
    let manual_p = ui.data_mut(|d| d.get_temp::<Option<f32>>(preview_id).unwrap_or(None));
    let shown_p = manual_p.unwrap_or(progress);

    ui.horizontal_top(|ui| {
        if let Some(new_a) = draw_crossfade_fader(ui, "A", 1.0 - shown_p, CROSSFADE_A_COLOR) {
            ui.data_mut(|d| d.insert_temp(preview_id, Some(1.0 - new_a)));
        }
        if let Some(new_b) = draw_crossfade_fader(ui, "B", shown_p, CROSSFADE_B_COLOR) {
            ui.data_mut(|d| d.insert_temp(preview_id, Some(new_b)));
        }

        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                if vc_key(
                    ui,
                    "Prev",
                    "Alt+↑",
                    Vec2::new(50.0, 26.0),
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    core.back(None);
                    ui.data_mut(|d| d.insert_temp::<Option<f32>>(preview_id, None));
                }
                if vc_key(
                    ui,
                    "Next",
                    "Alt+↓",
                    Vec2::new(50.0, 26.0),
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    core.go(None);
                    ui.data_mut(|d| d.insert_temp::<Option<f32>>(preview_id, None));
                }
            });
            ui.horizontal(|ui| {
                if vc_key(
                    ui,
                    "||",
                    "^Spc",
                    Vec2::new(50.0, 26.0),
                    DARK.bg_card,
                    DARK.warning,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    core.pause(None);
                }
                if vc_key(
                    ui,
                    "BACK",
                    "^B",
                    Vec2::new(50.0, 26.0),
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    core.back(None);
                    ui.data_mut(|d| d.insert_temp::<Option<f32>>(preview_id, None));
                }
            });
            if vc_key(
                ui,
                "MAIN GO",
                "Space",
                Vec2::new(103.0, 42.0),
                DARK.success,
                DARK.bg_window,
                true,
                show_sc,
            )
            .clicked()
            {
                core.go(None);
                ui.data_mut(|d| d.insert_temp::<Option<f32>>(preview_id, None));
            }
            ui.add(
                egui::ProgressBar::new(shown_p)
                    .desired_width(103.0)
                    .text(status_txt),
            );
        });
    });
}

fn render_cue_system(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    cmd: &mut CommandBarState,
    expected: &BTreeSet<ExpectedTokenKind>,
    show_sc: bool,
) {
    use ExpectedTokenKind as E;
    let sz = Vec2::new(58.0, 24.0);
    let rows: [&[VcKeySpec<'_>]; 7] = [
        &[
            ("CUE", "CUE", "Q", DARK.accent, Some(E::Cue)),
            ("PART", "PART", "Alt+Q", DARK.accent, Some(E::Part)),
            ("SEQ", "SEQUENCE", "S", DARK.accent, Some(E::Sequence)),
            (
                "INDE",
                "INDEPENDENT",
                "Alt+N",
                DARK.accent,
                Some(E::Independent),
            ),
        ],
        &[
            ("RECORD", "RECORD", "R", DARK.danger, Some(E::Record)),
            ("UPDATE", "UPDATE", "U", DARK.warning, Some(E::Update)),
            ("GOTO", "GOTO", "⇧Q", DARK.text_primary, Some(E::Goto)),
            ("DELETE", "DELETE", "D", DARK.danger, Some(E::Delete)),
        ],
        &[
            ("TIME", "TIME", "I", DARK.accent, Some(E::Time)),
            ("DELAY", "DELAY", "Y", DARK.accent, Some(E::Delay)),
            ("WAIT", "WAIT", "Alt+W", DARK.accent, Some(E::Wait)),
            ("SNEAK", "SNEAK", "N", DARK.text_primary, Some(E::Sneak)),
        ],
        &[
            ("BLOCK", "BLOCK", "B", DARK.text_primary, Some(E::Block)),
            (
                "UNBLOCK",
                "UNBLOCK",
                "",
                DARK.text_primary,
                Some(E::Unblock),
            ),
            ("ASSERT", "ASSERT", "", DARK.text_primary, Some(E::Assert)),
            (
                "RELEASE",
                "RELEASE",
                "",
                DARK.text_primary,
                Some(E::Release),
            ),
        ],
        &[
            ("PARK", "PARK", "⇧P", DARK.warning, Some(E::Park)),
            ("UNPARK", "UNPARK", "", DARK.text_primary, Some(E::Unpark)),
            ("PATCH", "PATCH", "P", DARK.text_primary, Some(E::Patch)),
            ("CHECK", "CHECK", "⇧K", DARK.text_primary, Some(E::Check)),
        ],
        &[
            ("FOLLOW", "FOLLOW", "", DARK.accent, Some(E::Follow)),
            ("LINK", "LINK", "", DARK.text_primary, Some(E::Link)),
            ("MIB", "MIB", "", DARK.text_primary, Some(E::Mib)),
            ("QONLY", "QONLY", "", DARK.text_primary, Some(E::CueOnly)),
        ],
        &[
            ("STOP", "STOP", "Alt+S", DARK.danger, Some(E::Stop)),
            ("LABEL", "LABEL", "^L", DARK.text_primary, Some(E::Label)),
            ("UNDO", "__UNDO__", "^Z", DARK.text_secondary, None),
            ("REDO", "__REDO__", "⇧^Z", DARK.text_secondary, None),
        ],
    ];

    for row in rows {
        ui.horizontal(|ui| {
            for &(label, token, sc, color, kind_opt) in row {
                let enabled = match token {
                    "__UNDO__" => core.can_undo(),
                    "__REDO__" => core.can_redo(),
                    _ => kind_opt.is_none_or(|k| expected.contains(&k)),
                };
                let active = label == "CHECK" && core.check.active.is_some();
                let fill = if active { color } else { DARK.bg_card };
                let fg = if active { DARK.bg_window } else { color };
                if vc_key(ui, label, sc, sz, fill, fg, enabled, show_sc).clicked() {
                    match token {
                        "__UNDO__" => {
                            if let Some(d) = core.undo() {
                                cmd.status = CommandStatus::Info(format!("Undo: {d}"));
                            }
                        }
                        "__REDO__" => {
                            if let Some(d) = core.redo() {
                                cmd.status = CommandStatus::Info(format!("Redo: {d}"));
                            }
                        }
                        "MIB" => run_cmd(core, cmd, token),
                        "UPDATE" => {
                            cmd.update_popover_open = !cmd.update_popover_open;
                        }
                        _ => cmd.append_token(token, true),
                    }
                }
            }
        });
    }
}

fn render_keypad(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    cmd: &mut CommandBarState,
    expected: &BTreeSet<ExpectedTokenKind>,
    has_input: bool,
    show_sc: bool,
) {
    use ExpectedTokenKind as E;
    let sz = Vec2::new(46.0, 24.0);
    let dbl_w = sz.x * 2.0 + 3.0;
    let dbl = Vec2::new(dbl_w, sz.y);

    let rows: [&[(&str, &str, Option<E>)]; 5] = [
        &[
            ("CHAN", "C", Some(E::Channel)),
            ("GROUP", "G", Some(E::Group)),
            ("ADDR", "⇧D", Some(E::Address)),
            ("THRU", "T", Some(E::Thru)),
        ],
        &[
            ("7", "7", Some(E::Number)),
            ("8", "8", Some(E::Number)),
            ("9", "9", Some(E::Number)),
            ("+", "+", Some(E::Plus)),
        ],
        &[
            ("4", "4", Some(E::Number)),
            ("5", "5", Some(E::Number)),
            ("6", "6", Some(E::Number)),
            ("-", "-", Some(E::Minus)),
        ],
        &[
            ("1", "1", Some(E::Number)),
            ("2", "2", Some(E::Number)),
            ("3", "3", Some(E::Number)),
            ("@", "A", Some(E::At)),
        ],
        &[
            ("CLEAR", "Esc", None),
            ("0", "0", Some(E::Number)),
            (".", ".", Some(E::Number)),
            ("/", "/", Some(E::Slash)),
        ],
    ];

    for row in rows {
        ui.horizontal(|ui| {
            for &(lbl, sc, kind_opt) in row {
                let is_digit = matches!(
                    lbl,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
                );
                let enabled = kind_opt.is_none_or(|k| expected.contains(&k));
                let fill = if is_digit { DIGIT_BG } else { DARK.bg_card };
                let fg = match lbl {
                    "CLEAR" => DARK.danger,
                    "CHAN" | "GROUP" | "ADDR" => DARK.accent,
                    _ => DARK.text_primary,
                };
                if vc_key(ui, lbl, sc, sz, fill, fg, enabled, show_sc).clicked() {
                    handle_keypad_token(core, cmd, lbl);
                }
            }
        });
    }

    // Row 6: Backspace | FULL | ENTER (double width)
    ui.horizontal(|ui| {
        if vc_key(
            ui,
            "⌫",
            "⌫",
            sz,
            DARK.bg_card,
            DARK.danger,
            has_input,
            show_sc,
        )
        .clicked()
        {
            cmd.buffer.pop();
        }
        if vc_key(
            ui,
            "FULL",
            "F",
            sz,
            DARK.success,
            DARK.bg_window,
            expected.contains(&E::Full),
            show_sc,
        )
        .clicked()
        {
            handle_keypad_token(core, cmd, "FULL");
        }
        if vc_key(
            ui,
            "ENTER",
            "↵",
            dbl,
            DARK.accent,
            DARK.bg_window,
            has_input,
            show_sc,
        )
        .clicked()
        {
            handle_keypad_token(core, cmd, "ENTER");
        }
    });

    // Row 7: OUT (double width, red) | +% | -%
    let can_at = expected.contains(&E::At);
    ui.horizontal(|ui| {
        if vc_key(
            ui,
            "OUT",
            "O",
            dbl,
            DARK.danger,
            DARK.bg_window,
            expected.contains(&E::Out),
            show_sc,
        )
        .clicked()
        {
            handle_keypad_token(core, cmd, "OUT");
        }
        if vc_key(
            ui,
            "+%",
            "^↑",
            sz,
            DARK.bg_card,
            DARK.text_primary,
            can_at,
            show_sc,
        )
        .clicked()
        {
            nudge_selected_intensity(core, 0.10);
        }
        if vc_key(
            ui,
            "-%",
            "^↓",
            sz,
            DARK.bg_card,
            DARK.text_primary,
            can_at,
            show_sc,
        )
        .clicked()
        {
            nudge_selected_intensity(core, -0.10);
        }
    });
}

fn handle_keypad_token(core: &mut CoreApp, cmd: &mut CommandBarState, lbl: &str) {
    match lbl {
        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "." | "/" => {
            cmd.buffer.push_str(lbl);
        }
        "CLEAR" => run_cmd(core, cmd, "CLEAR"),
        "FULL" => {
            cmd.append_token("AT 100", false);
            let line = cmd.buffer.trim().to_string();
            run_cmd(core, cmd, &line);
            cmd.buffer.clear();
        }
        "OUT" => {
            cmd.append_token("AT 0", false);
            let line = cmd.buffer.trim().to_string();
            run_cmd(core, cmd, &line);
            cmd.buffer.clear();
        }
        "ENTER" => {
            let line = cmd.buffer.trim().to_string();
            if !line.is_empty() {
                run_cmd(core, cmd, &line);
                cmd.buffer.clear();
            }
        }
        "ADDR" => cmd.append_token("ADDRESS", true),
        tok => cmd.append_token(tok, true),
    }
}

fn render_level_nav(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    cmd: &mut CommandBarState,
    expected: &BTreeSet<ExpectedTokenKind>,
    show_sc: bool,
) {
    use ExpectedTokenKind as E;
    ui.horizontal_top(|ui| {
        // Custom vector Level Wheel
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 146.0), Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(5), DARK.bg_card);
        painter.rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0, DARK.border_subtle),
            egui::StrokeKind::Inside,
        );
        let mut y = rect.top() + 8.0;
        while y < rect.bottom() - 8.0 {
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 6.0, y),
                    Pos2::new(rect.right() - 6.0, y),
                ],
                Stroke::new(1.5, DARK.border_control),
            );
            y += 9.0;
        }
        if resp.dragged() {
            let delta = -resp.drag_delta().y * 0.004;
            nudge_selected_intensity(core, delta);
        } else if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                nudge_selected_intensity(core, scroll * 0.0015);
            }
        }
        resp.on_hover_text("Drag or scroll to adjust selected channels");

        ui.vertical(|ui| {
            let nav_sz = Vec2::new(32.0, 24.0);
            // Directional cross
            ui.horizontal(|ui| {
                ui.add_space(nav_sz.x + 3.0);
                if vc_key(
                    ui,
                    "↑",
                    "↑",
                    nav_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    nudge_selected_intensity(core, 0.05);
                }
            });
            ui.horizontal(|ui| {
                if vc_key(
                    ui,
                    "←",
                    "←",
                    nav_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    run_cmd(core, cmd, "LAST");
                }
                if vc_key(
                    ui,
                    "↓",
                    "↓",
                    nav_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    nudge_selected_intensity(core, -0.05);
                }
                if vc_key(
                    ui,
                    "→",
                    "→",
                    nav_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    true,
                    show_sc,
                )
                .clicked()
                {
                    run_cmd(core, cmd, "NEXT");
                }
            });

            ui.add_space(4.0);
            let sel_sz = Vec2::new(49.0, 24.0);
            ui.horizontal(|ui| {
                if vc_key(
                    ui,
                    "ALL",
                    "M",
                    sel_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    expected.contains(&E::All),
                    show_sc,
                )
                .clicked()
                {
                    select_all_channels(core);
                }
                if vc_key(
                    ui,
                    "INVERT",
                    "",
                    sel_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    expected.contains(&E::Invert),
                    show_sc,
                )
                .clicked()
                {
                    run_cmd(core, cmd, "INVERT");
                }
            });
            ui.horizontal(|ui| {
                if vc_key(
                    ui,
                    "ODD",
                    "J",
                    sel_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    expected.contains(&E::Odd),
                    show_sc,
                )
                .clicked()
                {
                    run_cmd(core, cmd, "ODD");
                }
                if vc_key(
                    ui,
                    "EVEN",
                    "E",
                    sel_sz,
                    DARK.bg_card,
                    DARK.text_primary,
                    expected.contains(&E::Even),
                    show_sc,
                )
                .clicked()
                {
                    run_cmd(core, cmd, "EVEN");
                }
            });
        });
    });
}

fn render_attributes_palettes(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    cmd: &mut CommandBarState,
    expected: &BTreeSet<ExpectedTokenKind>,
    show_sc: bool,
) {
    use ExpectedTokenKind as E;
    let sz = Vec2::new(58.0, 24.0);
    let rows: [&[VcKeySpec<'_>]; 6] = [
        &[
            (
                "INT",
                "INTENSITY",
                "Alt+I",
                DARK.text_primary,
                Some(E::Intensity),
            ),
            (
                "POS",
                "POSITION",
                "⇧Alt+P",
                DARK.text_primary,
                Some(E::Position),
            ),
            ("FOC", "FOCUS", "Alt+F", DARK.text_primary, Some(E::Focus)),
            ("COL", "COLOR", "Alt+C", DARK.text_primary, Some(E::Color)),
        ],
        &[
            ("BEAM", "BEAM", "Alt+M", DARK.text_primary, Some(E::Beam)),
            (
                "EFFECT",
                "EFFECT",
                "Alt+E",
                DARK.text_primary,
                Some(E::Effect),
            ),
            ("SUB", "SUB", "", DARK.accent, Some(E::Sub)),
            ("CURVE", "CURVE", "", DARK.accent, Some(E::Curve)),
        ],
        &[
            ("IP", "IP", "", DARK.accent, Some(E::Ip)),
            ("FP", "FP", "", DARK.accent, Some(E::Fp)),
            ("CP", "CP", "", DARK.accent, Some(E::Cp)),
            ("BP", "BP", "", DARK.accent, Some(E::Bp)),
        ],
        &[
            ("PRESET", "PRESET", "Alt+R", DARK.accent, Some(E::Preset)),
            ("PALETTE", "PALETTE", "Alt+L", DARK.accent, Some(E::Palette)),
            ("COPY TO", "COPY TO", "", DARK.text_primary, Some(E::Copy)),
            ("MOVE TO", "MOVE TO", "", DARK.text_primary, Some(E::Move)),
        ],
        &[
            ("HOME", "__HOME__", "H", DARK.warning, Some(E::Home)),
            ("LOCATE", "__LOCATE__", "L", DARK.success, Some(E::Locate)),
            ("HIGHLIGHT", "__HL__", "H", DARK.warning, Some(E::Highlight)),
            (
                "REMDIM",
                "__REMDIM__",
                "",
                DARK.text_primary,
                Some(E::RemDim),
            ),
        ],
        &[
            ("LAST", "__LAST__", "←", DARK.text_primary, None),
            ("NEXT", "__NEXT__", "→", DARK.text_primary, None),
        ],
    ];

    for row in rows {
        ui.horizontal(|ui| {
            for &(label, token, sc, color, kind_opt) in row {
                let enabled = kind_opt.is_none_or(|k| expected.contains(&k));
                let active = token == "__HL__" && core.highlight;
                let fill = if active { color } else { DARK.bg_card };
                let fg = if active { DARK.bg_window } else { color };
                if vc_key(ui, label, sc, sz, fill, fg, enabled, show_sc).clicked() {
                    match token {
                        "__HOME__" => home_selected(core),
                        "__LOCATE__" => locate_selected(core),
                        "__HL__" => run_cmd(core, cmd, "HIGHLIGHT"),
                        "__REMDIM__" => run_cmd(core, cmd, "REMDIM"),
                        "__LAST__" => run_cmd(core, cmd, "LAST"),
                        "__NEXT__" => run_cmd(core, cmd, "NEXT"),
                        _ => cmd.append_token(token, true),
                    }
                }
            }
        });
    }
}

/// Reset all channels of selected patched devices to home defaults and clear manual overrides.
pub(crate) fn home_selected(core: &mut CoreApp) {
    let sel: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in sel {
        core.live.set_intensity(ch, 0.0);
        if let Some(dev) = core.show.patch.get_mut(ch) {
            dev.home_all();
            for c in &dev.channels {
                core.live
                    .set_attr(ch, c.label.to_ascii_lowercase(), c.default_value);
            }
        }
    }
}

/// Highlight all channels of selected patched devices and bring intensity to 100%.
pub(crate) fn locate_selected(core: &mut CoreApp) {
    let sel: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in sel {
        core.live.set_intensity(ch, 1.0);
        if let Some(dev) = core.show.patch.get_mut(ch) {
            dev.highlight_all();
            for c in &dev.channels {
                core.live
                    .set_attr(ch, c.label.to_ascii_lowercase(), c.highlight_value);
            }
        }
    }
}

/// Select all available channels in the current show.
pub(crate) fn select_all_channels(core: &mut CoreApp) {
    let all = core.available_channels();
    core.selection.select(all);
}

fn nudge_selected_intensity(core: &mut CoreApp, delta: f32) {
    let sel: Vec<u32> = core.selection.as_slice().to_vec();
    if sel.is_empty() {
        return;
    }
    let arb = core.arbitrate();
    for ch in sel {
        let cur = core
            .live
            .intensity(ch)
            .or_else(|| arb.channels.get(&ch).copied())
            .unwrap_or(0.0);
        core.live.set_intensity(ch, (cur + delta).clamp(0.0, 1.0));
    }
}

fn run_cmd(core: &mut CoreApp, cmd: &mut CommandBarState, line: &str) {
    match core.execute(line) {
        Ok(outcome) => {
            cmd.status = CommandStatus::Success(outcome.status_message);
        }
        Err(err) => {
            cmd.status = CommandStatus::Error(err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use olc_devices::{DmxAddress, LightingDevice, builtin_library};

    use super::*;

    #[test]
    fn virtual_console_home_locate_all_and_nudge_work() {
        let mut core = CoreApp::default();
        let lib = builtin_library();
        let spot = lib.get("Generic", "Moving Head Spot").expect("spot");
        let dev = LightingDevice::from_definition(
            1,
            "Spot 1",
            spot,
            None,
            Some(DmxAddress::new(1, 1).expect("addr")),
        )
        .expect("dev");
        core.show.patch.add_device(dev).expect("patch");

        select_all_channels(&mut core);
        assert_eq!(core.selection.as_slice(), &[1]);

        locate_selected(&mut core);
        assert_eq!(core.live.intensity(1), Some(1.0));

        nudge_selected_intensity(&mut core, -0.25);
        assert!((core.live.intensity(1).unwrap_or(0.0) - 0.75).abs() < 1e-5);

        home_selected(&mut core);
        assert_eq!(core.live.intensity(1), Some(0.0));
    }
}
