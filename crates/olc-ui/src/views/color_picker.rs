//! Vector HSV color wheel, CCT Kelvin strip, CIE xy readout, and pro gel presets.

use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_devices::{Hsv, Srgb, cct_to_srgb};
use viz_core::gels::{GEL_MANUFACTURERS, filter_gels};

use crate::theme::DARK;

/// Transient state for the Color Picker view.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorPickerState {
    pub hsv: Hsv,
    pub cct_kelvin: f32,
    pub gel_manufacturer: String,
    pub gel_query: String,
}

impl Default for ColorPickerState {
    fn default() -> Self {
        Self {
            hsv: Hsv {
                h: 200.0,
                s: 0.75,
                v: 1.0,
            },
            cct_kelvin: 3200.0,
            gel_manufacturer: "All".into(),
            gel_query: String::new(),
        }
    }
}

/// Convert [`Hsv`] `(h, s)` to a 2D offset within a wheel of `radius`.
pub fn hsv_to_wheel_offset(hsv: Hsv, radius: f32) -> Vec2 {
    let angle = hsv.h.to_radians();
    let r = hsv.s.clamp(0.0, 1.0) * radius;
    Vec2::new(r * angle.cos(), r * angle.sin())
}

/// Convert a 2D offset inside a wheel of `radius` to `(hue_deg, saturation)`.
pub fn wheel_offset_to_hs(offset: Vec2, radius: f32) -> (f32, f32) {
    let dist = offset.length();
    let sat = if radius > 0.0 {
        (dist / radius).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hue = offset.y.atan2(offset.x).to_degrees().rem_euclid(360.0);
    (hue, sat)
}

/// Apply `rgb` to all currently selected channels' `red`, `green`, and `blue` attributes.
pub fn apply_srgb_to_selection(core: &mut CoreApp, rgb: Srgb) {
    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        core.live.set_attr(ch, "red", rgb.r);
        core.live.set_attr(ch, "green", rgb.g);
        core.live.set_attr(ch, "blue", rgb.b);
    }
}

/// Render the Color Picker view with custom vector HSV wheel and CCT bar.
pub fn show_color_picker(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut ColorPickerState) {
    let mut changed = false;

    ui.horizontal_top(|ui| {
        // Left: custom vector HSV wheel
        let wheel_size = 190.0;
        let radius = wheel_size * 0.5 - 6.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(wheel_size), Sense::click_and_drag());
        let center = rect.center();

        if (resp.clicked() || resp.dragged())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (h, s) = wheel_offset_to_hs(pos - center, radius);
            state.hsv.h = h;
            state.hsv.s = s;
            changed = true;
        }

        let painter = ui.painter();
        painter.circle_filled(center, radius + 4.0, DARK.bg_input);
        painter.circle_stroke(center, radius + 4.0, Stroke::new(1.5, DARK.border_control));

        // Smooth ring/sector approximation in vector painter
        let rings = 6usize;
        let sectors = 36usize;
        for ring in (0..rings).rev() {
            let s = (ring as f32 + 0.5) / (rings as f32);
            let r_outer = radius * ((ring as f32 + 1.0) / (rings as f32));
            for sec in 0..sectors {
                let a0 = (sec as f32 / sectors as f32) * std::f32::consts::TAU;
                let a1 = ((sec + 1) as f32 / sectors as f32) * std::f32::consts::TAU;
                let hue = (sec as f32 / sectors as f32) * 360.0;
                let c = Hsv {
                    h: hue,
                    s,
                    v: state.hsv.v,
                }
                .to_srgb()
                .to_u8();
                let color = Color32::from_rgb(c[0], c[1], c[2]);
                let p0 = center + Vec2::new(r_outer * a0.cos(), r_outer * a0.sin());
                let p1 = center + Vec2::new(r_outer * a1.cos(), r_outer * a1.sin());
                painter.add(egui::Shape::convex_polygon(
                    vec![center, p0, p1],
                    color,
                    Stroke::NONE,
                ));
            }
        }

        // Crosshair reticle
        let reticle = center + hsv_to_wheel_offset(state.hsv, radius);
        painter.circle_stroke(reticle, 6.0, Stroke::new(2.0, Color32::WHITE));
        painter.circle_stroke(reticle, 4.0, Stroke::new(1.0, Color32::BLACK));

        ui.add_space(12.0);

        // Right: Swatch, CIE xy readout, Value/CCT/RGB sliders, and presets
        ui.vertical(|ui| {
            let mut rgb = state.hsv.to_srgb();
            let u8_rgb = rgb.to_u8();
            let xyy = rgb.to_xyz().to_xyy();

            ui.horizontal(|ui| {
                let (swatch_rect, _) =
                    ui.allocate_exact_size(Vec2::new(64.0, 44.0), Sense::hover());
                ui.painter().rect(
                    swatch_rect,
                    CornerRadius::same(5),
                    Color32::from_rgb(u8_rgb[0], u8_rgb[1], u8_rgb[2]),
                    Stroke::new(1.0, DARK.border_hover),
                    egui::StrokeKind::Inside,
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "RGB: {}, {}, {}   (#{:02X}{:02X}{:02X})",
                            u8_rgb[0], u8_rgb[1], u8_rgb[2], u8_rgb[0], u8_rgb[1], u8_rgb[2]
                        ))
                        .monospace(),
                    );
                    ui.label(
                        RichText::new(format!(
                            "HSV: {:.0} deg, {:.0}%, {:.0}%   CIE xy: ({:.3}, {:.3})",
                            state.hsv.h,
                            state.hsv.s * 100.0,
                            state.hsv.v * 100.0,
                            xyy.x,
                            xyy.y
                        ))
                        .monospace()
                        .small()
                        .color(DARK.text_secondary),
                    );
                });
            });

            ui.add_space(6.0);
            if ui
                .add(egui::Slider::new(&mut state.hsv.v, 0.0..=1.0).text("Value"))
                .changed()
            {
                changed = true;
            }

            // Custom painted CCT Kelvin strip (2000 K .. 10000 K)
            let (cct_rect, cct_resp) =
                ui.allocate_exact_size(Vec2::new(240.0, 16.0), Sense::click_and_drag());
            let steps = 24usize;
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let k = 2000.0 + t0 * 8000.0;
                let c = cct_to_srgb(k).to_u8();
                let seg = egui::Rect::from_min_max(
                    egui::pos2(cct_rect.left() + t0 * cct_rect.width(), cct_rect.top()),
                    egui::pos2(cct_rect.left() + t1 * cct_rect.width(), cct_rect.bottom()),
                );
                ui.painter()
                    .rect_filled(seg, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
            }
            ui.painter().rect_stroke(
                cct_rect,
                CornerRadius::same(2),
                Stroke::new(1.0, DARK.border_control),
                egui::StrokeKind::Inside,
            );
            if (cct_resp.clicked() || cct_resp.dragged())
                && let Some(pos) = cct_resp.interact_pointer_pos()
            {
                let frac = ((pos.x - cct_rect.left()) / cct_rect.width()).clamp(0.0, 1.0);
                state.cct_kelvin = 2000.0 + frac * 8000.0;
                let cct_rgb = cct_to_srgb(state.cct_kelvin);
                state.hsv = Hsv::from_srgb(cct_rgb);
                changed = true;
            }

            if ui
                .add(
                    egui::Slider::new(&mut state.cct_kelvin, 2000.0..=10_000.0)
                        .text("CCT")
                        .suffix(" K")
                        .fixed_decimals(0),
                )
                .changed()
            {
                let cct_rgb = cct_to_srgb(state.cct_kelvin);
                state.hsv = Hsv::from_srgb(cct_rgb);
                changed = true;
            }

            let mut rgb_changed = false;
            rgb_changed |= ui
                .add(egui::Slider::new(&mut rgb.r, 0.0..=1.0).text("Red"))
                .changed();
            rgb_changed |= ui
                .add(egui::Slider::new(&mut rgb.g, 0.0..=1.0).text("Green"))
                .changed();
            rgb_changed |= ui
                .add(egui::Slider::new(&mut rgb.b, 0.0..=1.0).text("Blue"))
                .changed();
            if rgb_changed {
                state.hsv = Hsv::from_srgb(rgb);
                changed = true;
            }

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                const PRESETS: [(&str, [u8; 3]); 8] = [
                    ("3200K", [255, 187, 120]),
                    ("5600K", [255, 243, 239]),
                    ("Red", [255, 0, 0]),
                    ("Green", [0, 255, 0]),
                    ("Blue", [0, 0, 255]),
                    ("Congo", [48, 0, 210]),
                    ("Amber", [255, 150, 0]),
                    ("Cyan", [0, 220, 255]),
                ];
                for (name, [r, g, b]) in PRESETS {
                    let btn = egui::Button::new(RichText::new(name).small()).fill(DARK.bg_control);
                    if ui.add(btn).clicked() {
                        state.hsv = Hsv::from_srgb(Srgb::from_u8(r, g, b));
                        changed = true;
                    }
                }
            });

            let sel_count = core.selection.len();
            ui.label(
                RichText::new(if sel_count == 0 {
                    "Select channels to apply color attributes live.".to_string()
                } else {
                    format!("Applying live RGB to {sel_count} selected channel(s).")
                })
                .small()
                .color(DARK.text_muted),
            );
        });
    });

    ui.separator();
    ui.strong("Gel Swatchbooks (Lee / Rosco / GAM / Apollo)");
    ui.horizontal_wrapped(|ui| {
        for mfg in std::iter::once("All").chain(GEL_MANUFACTURERS.iter().copied()) {
            let active = state.gel_manufacturer == mfg;
            let btn = egui::Button::new(RichText::new(mfg).small()).fill(if active {
                DARK.accent_fill
            } else {
                DARK.bg_control
            });
            if ui.add(btn).clicked() {
                state.gel_manufacturer = mfg.to_string();
            }
        }
        ui.add(
            egui::TextEdit::singleline(&mut state.gel_query)
                .hint_text("Filter code or name (e.g. L201, R02, Congo)")
                .desired_width(180.0),
        );
    });

    let gels = filter_gels(&state.gel_query, &state.gel_manufacturer);
    ui.horizontal_wrapped(|ui| {
        for gel in gels.into_iter().take(48) {
            let chip_color = Color32::from_rgb(gel.rgb[0], gel.rgb[1], gel.rgb[2]);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(108.0, 26.0), Sense::click());
            if resp.clicked() {
                state.hsv = Hsv::from_srgb(Srgb::from_u8(gel.rgb[0], gel.rgb[1], gel.rgb[2]));
                changed = true;
            }
            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(4),
                DARK.bg_card,
                Stroke::new(
                    1.0,
                    if resp.hovered() {
                        DARK.accent
                    } else {
                        DARK.border_subtle
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let swatch = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 4.0, rect.top() + 4.0),
                Vec2::new(14.0, 18.0),
            );
            painter.rect_filled(swatch, 2.0, chip_color);
            painter.text(
                egui::pos2(rect.left() + 23.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} {}", gel.code, gel.name),
                egui::FontId::proportional(10.5),
                DARK.text_primary,
            );
            resp.on_hover_text(format!(
                "{} — {} ({})",
                gel.manufacturer, gel.name, gel.code
            ));
        }
    });

    if changed {
        apply_srgb_to_selection(core, state.hsv.to_srgb());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_wheel_polar_conversion_and_selection_application() {
        let hsv = Hsv {
            h: 120.0,
            s: 0.6,
            v: 1.0,
        };
        let offset = hsv_to_wheel_offset(hsv, 100.0);
        let (h, s) = wheel_offset_to_hs(offset, 100.0);
        assert!((h - 120.0).abs() < 1e-3);
        assert!((s - 0.6).abs() < 1e-4);

        let mut core = CoreApp::default();
        core.selection.select([3]);
        apply_srgb_to_selection(&mut core, Srgb::new(1.0, 0.25, 0.5));
        assert_eq!(core.live.attr(3, "red"), Some(1.0));
        assert_eq!(core.live.attr(3, "green"), Some(0.25));
        assert_eq!(core.live.attr(3, "blue"), Some(0.5));
    }
}
