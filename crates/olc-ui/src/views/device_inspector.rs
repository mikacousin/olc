//! Moving-light Device Inspector with vector 2D Pan/Tilt pad, Home/Locate, and IFCB controls.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_devices::ChannelType;

use crate::theme::DARK;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum InspectorTab {
    #[default]
    All,
    Focus,
    Color,
    Beam,
    Control,
}

fn draw_rotary_encoder(ui: &mut egui::Ui, label: &str, value: f32, accent: Color32) -> (f32, bool) {
    let mut out = value.clamp(0.0, 1.0);
    let mut changed = false;
    ui.vertical_centered(|ui| {
        ui.set_width(72.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::drag());
        if resp.dragged() {
            out = (out - resp.drag_delta().y * 0.005).clamp(0.0, 1.0);
            changed = true;
        }
        let painter = ui.painter_at(rect);
        let c = rect.center();
        let r = 18.0;
        painter.circle_filled(c, r, DARK.bg_card);
        painter.circle_stroke(c, r, Stroke::new(1.2, DARK.border_control));
        let start_ang = -std::f32::consts::FRAC_PI_4 * 5.0;
        let sweep = std::f32::consts::FRAC_PI_2 * 3.0;
        let steps = 20;
        let active_steps = ((steps as f32) * out).round() as usize;
        if active_steps > 0 {
            let pts: Vec<Pos2> = (0..=active_steps)
                .map(|i| {
                    let a = start_ang + sweep * (i as f32 / steps as f32);
                    Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(pts, Stroke::new(2.5, accent)));
        }
        let ang = start_ang + sweep * out;
        painter.line_segment(
            [
                c,
                Pos2::new(c.x + (r - 4.0) * ang.cos(), c.y + (r - 4.0) * ang.sin()),
            ],
            Stroke::new(2.0, DARK.text_primary),
        );
        ui.label(
            RichText::new(format!("{:.0}%", out * 100.0))
                .monospace()
                .small()
                .color(accent),
        );
        ui.label(RichText::new(label).small().color(DARK.text_secondary));
    });
    (out, changed)
}

/// Reset moving-light attributes (`pan`, `tilt`, `zoom`, `focus`, `iris`, `strobe`, `gobo`)
/// on all currently selected channels.
pub fn apply_home(core: &mut CoreApp) {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        core.live.set_attr(ch, "pan", 0.5);
        core.live.set_attr(ch, "tilt", 0.5);
        core.live.set_attr(ch, "zoom", 0.5);
        core.live.set_attr(ch, "focus", 0.5);
        core.live.set_attr(ch, "iris", 1.0);
        core.live.set_attr(ch, "strobe", 0.0);
        core.live.set_attr(ch, "gobo", 0.0);
    }
}

/// Home all attributes and bring selected channels to full open white (`intensity=1.0`, RGB=`1.0`).
pub fn apply_locate(core: &mut CoreApp) {
    apply_home(core);
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        core.live.set_intensity(ch, 1.0);
        core.live.set_attr(ch, "red", 1.0);
        core.live.set_attr(ch, "green", 1.0);
        core.live.set_attr(ch, "blue", 1.0);
    }
}

/// Draw a custom 2D Pan/Tilt vector pad (`180x180`), returning `true` if modified.
pub fn draw_pan_tilt_pad(ui: &mut egui::Ui, pan: &mut f32, tilt: &mut f32) -> bool {
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(180.0), Sense::click_and_drag());

    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        *pan = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        *tilt = ((rect.bottom() - pos.y) / rect.height()).clamp(0.0, 1.0);
        changed = true;
    }

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(5),
        DARK.bg_input,
        Stroke::new(1.0, DARK.border_control),
        egui::StrokeKind::Inside,
    );

    // 4x4 grid + center axes
    for i in 1..4 {
        let frac = i as f32 * 0.25;
        let stroke = Stroke::new(
            1.0,
            if i == 2 {
                DARK.border_hover
            } else {
                DARK.border_subtle
            },
        );
        let x = rect.left() + frac * rect.width();
        let y = rect.top() + frac * rect.height();
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            stroke,
        );
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            stroke,
        );
    }

    let target = Pos2::new(
        rect.left() + pan.clamp(0.0, 1.0) * rect.width(),
        rect.bottom() - tilt.clamp(0.0, 1.0) * rect.height(),
    );
    painter.line_segment(
        [
            Pos2::new(target.x, rect.top()),
            Pos2::new(target.x, rect.bottom()),
        ],
        Stroke::new(1.0, DARK.accent_fill),
    );
    painter.line_segment(
        [
            Pos2::new(rect.left(), target.y),
            Pos2::new(rect.right(), target.y),
        ],
        Stroke::new(1.0, DARK.accent_fill),
    );
    painter.circle_filled(target, 6.5, DARK.bg_window);
    painter.circle_stroke(target, 6.5, Stroke::new(2.0, DARK.selected));
    painter.circle_filled(target, 2.5, DARK.tracking_up);

    // Label at top-left corner inside pad
    let _ = Rect::NOTHING;
    painter.text(
        egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        format!("Pan {:.0}%  Tilt {:.0}%", *pan * 100.0, *tilt * 100.0),
        egui::FontId::monospace(10.0),
        DARK.text_secondary,
    );

    changed
}

/// Render the IFCB Device Inspector view for the current channel selection.
pub fn show_device_inspector(ui: &mut egui::Ui, core: &mut CoreApp) {
    let targets = core.selection.as_slice().to_vec();

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(if targets.is_empty() {
                "No channels selected".to_string()
            } else {
                format!("Inspecting {} channel(s)", targets.len())
            })
            .strong()
            .color(if targets.is_empty() {
                DARK.text_muted
            } else {
                DARK.accent
            }),
        );
        ui.separator();
        if ui.button("Home").clicked() {
            apply_home(core);
        }
        if ui.button("Locate").clicked() {
            apply_locate(core);
        }
    });

    ui.separator();

    if targets.is_empty() {
        ui.label(
            RichText::new("Select one or more fixtures to edit Pan/Tilt, Beam, and Gobos.")
                .color(DARK.text_muted),
        );
        return;
    }

    let primary = targets[0];
    let out = core.arbitrate();
    let mut intensity = out.channels.get(&primary).copied().unwrap_or(0.0);
    let attrs = out.attributes.get(&primary);
    let mut pan = attrs.and_then(|m| m.get("pan").copied()).unwrap_or(0.5);
    let mut tilt = attrs.and_then(|m| m.get("tilt").copied()).unwrap_or(0.5);
    let mut zoom = attrs.and_then(|m| m.get("zoom").copied()).unwrap_or(0.5);
    let mut focus = attrs.and_then(|m| m.get("focus").copied()).unwrap_or(0.5);
    let mut iris = attrs.and_then(|m| m.get("iris").copied()).unwrap_or(1.0);
    let mut strobe = attrs.and_then(|m| m.get("strobe").copied()).unwrap_or(0.0);
    let mut gobo = attrs.and_then(|m| m.get("gobo").copied()).unwrap_or(0.0);

    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.strong("Position (Pan / Tilt)");
            if draw_pan_tilt_pad(ui, &mut pan, &mut tilt) {
                for &ch in &targets {
                    core.live.set_attr(ch, "pan", pan);
                    core.live.set_attr(ch, "tilt", tilt);
                }
            }
        });

        ui.add_space(12.0);

        ui.vertical(|ui| {
            ui.strong("Beam & Intensity");
            if ui
                .add(egui::Slider::new(&mut intensity, 0.0..=1.0).text("Intensity"))
                .changed()
            {
                for &ch in &targets {
                    core.live.set_intensity(ch, intensity);
                }
            }
            for (name, key, val) in [
                ("Zoom", "zoom", &mut zoom),
                ("Focus", "focus", &mut focus),
                ("Iris", "iris", &mut iris),
                ("Strobe", "strobe", &mut strobe),
            ] {
                if ui
                    .add(egui::Slider::new(val, 0.0..=1.0).text(name))
                    .changed()
                {
                    for &ch in &targets {
                        core.live.set_attr(ch, key, *val);
                    }
                }
            }

            ui.add_space(6.0);
            ui.strong("Gobo Wheel");
            ui.horizontal_wrapped(|ui| {
                const GOBO_SLOTS: [(&str, f32); 6] = [
                    ("Open", 0.0),
                    ("Breakup", 0.2),
                    ("Dots", 0.4),
                    ("Lines", 0.6),
                    ("Star", 0.8),
                    ("Radial", 1.0),
                ];
                for (label, slot_val) in GOBO_SLOTS {
                    let active = (gobo - slot_val).abs() < 0.08;
                    let btn = egui::Button::new(RichText::new(label).small()).fill(if active {
                        DARK.accent_fill
                    } else {
                        DARK.bg_control
                    });
                    if ui.add(btn).clicked() {
                        gobo = slot_val;
                        for &ch in &targets {
                            core.live.set_attr(ch, "gobo", gobo);
                        }
                    }
                }
            });
        });
    });

    // Dynamic IFCB rotary encoder bank for arbitrary patched/GDTF channels
    if let Some(dev) = core.show.patch.get(primary)
        && !dev.channels.is_empty()
    {
        let dev_channels: Vec<(String, ChannelType)> = dev
            .channels
            .iter()
            .map(|c| (c.label.clone(), c.channel_type))
            .collect();
        ui.separator();
        let tab_id = ui.make_persistent_id("dev_insp_ifcb_tab");
        let mut tab = ui.data_mut(|d| d.get_temp::<InspectorTab>(tab_id).unwrap_or_default());
        ui.horizontal(|ui| {
            ui.strong("IFCB Encoders:");
            for (t, lbl) in [
                (InspectorTab::All, "All"),
                (InspectorTab::Focus, "Focus"),
                (InspectorTab::Color, "Color"),
                (InspectorTab::Beam, "Beam"),
                (InspectorTab::Control, "Control"),
            ] {
                ui.selectable_value(&mut tab, t, lbl);
            }
        });
        ui.data_mut(|d| d.insert_temp(tab_id, tab));

        ui.horizontal_wrapped(|ui| {
            for (lbl, ctype) in dev_channels {
                let belongs = match tab {
                    InspectorTab::All => true,
                    InspectorTab::Focus => matches!(
                        ctype,
                        ChannelType::Pan | ChannelType::Tilt | ChannelType::Intensity
                    ),
                    InspectorTab::Color => matches!(
                        ctype,
                        ChannelType::Red
                            | ChannelType::Green
                            | ChannelType::Blue
                            | ChannelType::White
                            | ChannelType::Amber
                            | ChannelType::Lime
                            | ChannelType::Cyan
                            | ChannelType::Indigo
                            | ChannelType::Magenta
                            | ChannelType::Yellow
                            | ChannelType::ColorTemp
                            | ChannelType::ColorWheel
                    ),
                    InspectorTab::Beam => matches!(
                        ctype,
                        ChannelType::Zoom
                            | ChannelType::Focus
                            | ChannelType::Iris
                            | ChannelType::Strobe
                            | ChannelType::StrobeDuration
                            | ChannelType::GoboWheel
                            | ChannelType::Prism
                            | ChannelType::Frost
                    ),
                    InspectorTab::Control => {
                        matches!(
                            ctype,
                            ChannelType::Macro | ChannelType::Reset | ChannelType::Generic
                        )
                    }
                };
                if !belongs {
                    continue;
                }
                let key = lbl.to_ascii_lowercase();
                let cur = if ctype == ChannelType::Intensity {
                    intensity
                } else {
                    attrs.and_then(|m| m.get(&key).copied()).unwrap_or(0.0)
                };
                let (next, changed) = draw_rotary_encoder(ui, &lbl, cur, DARK.accent);
                if changed {
                    for &ch in &targets {
                        if ctype == ChannelType::Intensity {
                            core.live.set_intensity(ch, next);
                        } else {
                            core.live.set_attr(ch, &key, next);
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_and_locate_set_expected_attributes_on_selection() {
        let mut core = CoreApp::default();
        core.selection.select([1, 2]);
        apply_locate(&mut core);
        assert_eq!(core.live.intensity(1), Some(1.0));
        assert_eq!(core.live.attr(1, "pan"), Some(0.5));
        assert_eq!(core.live.attr(2, "red"), Some(1.0));

        core.live.set_attr(1, "pan", 0.9);
        apply_home(&mut core);
        assert_eq!(core.live.attr(1, "pan"), Some(0.5));
    }
}
