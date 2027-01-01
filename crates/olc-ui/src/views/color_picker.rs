//! Vector HSV color wheel (smooth mesh), CIE 1931 spectral locus & gamut diagram,
//! CCT Kelvin + Tint (Duv) strips, editable #Hex, dynamic physical emitter faders,
//! Color Wheel slots, and full-catalog gel swatchbooks.

use eframe::egui::{self, Color32, CornerRadius, Mesh, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_devices::{
    ChannelType, CieXyY, CieXyz, EmitterProfile, FixtureColorProfile, Hsv, Srgb, cct_to_srgb,
    cie_gamut_polygon, solve_multi_emitter_xy,
};
use olc_show::{Palette, PaletteCategory};
use viz_core::gels::{GEL_MANUFACTURERS, filter_gels};

use crate::theme::DARK;

/// Standard CIE 1931 2-degree spectral locus coordinates (380 nm .. 700 nm).
const SPECTRAL_LOCUS_XY: [[f32; 2]; 23] = [
    [0.1741, 0.0050],
    [0.1738, 0.0049],
    [0.1714, 0.0051],
    [0.1644, 0.0109],
    [0.1440, 0.0297],
    [0.1096, 0.0868],
    [0.0687, 0.2007],
    [0.0235, 0.4127],
    [0.0082, 0.5384],
    [0.0139, 0.7502],
    [0.0743, 0.8338],
    [0.1547, 0.8059],
    [0.2296, 0.7543],
    [0.3016, 0.6923],
    [0.3731, 0.6245],
    [0.4441, 0.5547],
    [0.5125, 0.4866],
    [0.5752, 0.4242],
    [0.6270, 0.3725],
    [0.6658, 0.3340],
    [0.6915, 0.3083],
    [0.7140, 0.2859],
    [0.7347, 0.2653],
];

const CANONICAL_EMITTERS: [ChannelType; 10] = [
    ChannelType::Red,
    ChannelType::Green,
    ChannelType::Blue,
    ChannelType::White,
    ChannelType::Amber,
    ChannelType::Lime,
    ChannelType::Cyan,
    ChannelType::Magenta,
    ChannelType::Yellow,
    ChannelType::ColorTemp,
];

const QUICK_GEL_CODES: [&str; 18] = [
    "L201", "L202", "L203", "L204", "L205", "L206", "L106", "L119", "L120", "L126", "L132", "L158",
    "L181", "L195", "R02", "R26", "R54", "R80",
];

/// Multi-emitter color mixing strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MixingStrategy {
    #[default]
    Spectral,
    MaxPunch,
    RgbOnly,
}

impl MixingStrategy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Spectral => "Spectral",
            Self::MaxPunch => "Max Punch",
            Self::RgbOnly => "RGB Only",
        }
    }
}

/// Gel swatchbook sort order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GelSortMode {
    #[default]
    ByCode,
    ByHue,
}

/// Transient state for the Color Picker view.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorPickerState {
    pub hsv: Hsv,
    pub cct_kelvin: f32,
    pub tint_duv: f32,
    pub hex_buf: String,
    pub strategy: MixingStrategy,
    pub gel_manufacturer: String,
    pub gel_query: String,
    pub gel_sort: GelSortMode,
    pub last_gel_label: Option<String>,
    pub status_msg: Option<String>,
}

impl Default for ColorPickerState {
    fn default() -> Self {
        let hsv = Hsv {
            h: 200.0,
            s: 0.75,
            v: 1.0,
        };
        let u = hsv.to_srgb().to_u8();
        Self {
            hsv,
            cct_kelvin: 3200.0,
            tint_duv: 0.0,
            hex_buf: format!("#{:02X}{:02X}{:02X}", u[0], u[1], u[2]),
            strategy: MixingStrategy::Spectral,
            gel_manufacturer: "All".into(),
            gel_query: String::new(),
            gel_sort: GelSortMode::ByCode,
            last_gel_label: None,
            status_msg: None,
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

/// Parse `"#RRGGBB"` or `"RRGGBB"` into [`Srgb`].
pub fn parse_hex_srgb(raw: &str) -> Option<Srgb> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Srgb::from_u8(r, g, b))
}

/// Compute sRGB from CCT Kelvin (`2000..=10000`) and Tint `duv` (`-0.05..=0.05`).
pub fn cct_duv_to_srgb(kelvin: f32, duv: f32) -> Srgb {
    let base = cct_to_srgb(kelvin);
    if duv.abs() < 1e-5 {
        return base;
    }
    let mut xyy = base.to_xyz().to_xyy();
    xyy.x = (xyy.x - duv * 0.4).clamp(0.05, 0.78);
    xyy.y = (xyy.y + duv * 1.5).clamp(0.05, 0.82);
    Srgb::from_xyz(xyy.to_xyz())
}

/// Ray-casting point-in-polygon check for CIE `(x, y)` gamut membership.
pub fn point_in_gamut(pt: [f32; 2], poly: &[[f32; 2]]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let xi = poly[i][0];
        let yi = poly[i][1];
        let xj = poly[j][0];
        let yj = poly[j][1];
        let intersect = ((yi > pt[1]) != (yj > pt[1]))
            && (pt[0] < (xj - xi) * (pt[1] - yi) / ((yj - yi) + 1e-9) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn emitter_attr_spec(ct: ChannelType) -> Option<(&'static str, &'static str)> {
    match ct {
        ChannelType::Red => Some(("red", "R")),
        ChannelType::Green => Some(("green", "G")),
        ChannelType::Blue => Some(("blue", "B")),
        ChannelType::White => Some(("white", "W")),
        ChannelType::Amber => Some(("amber", "A")),
        ChannelType::Lime => Some(("lime", "L")),
        ChannelType::Cyan => Some(("cyan", "C")),
        ChannelType::Magenta => Some(("magenta", "M")),
        ChannelType::Yellow => Some(("yellow", "Y")),
        ChannelType::ColorTemp => Some(("color_temp", "CTO")),
        _ => None,
    }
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

/// Compute perceptual CIE 1976 (u', v') match error (approx ΔE scale) between `target_xy`
/// and the chromaticity reproduced by `profile`.
pub fn compute_color_match_delta_e(target_xy: [f32; 2], profile: &FixtureColorProfile) -> f32 {
    let solved = solve_multi_emitter_xy(target_xy, profile);
    let mut sum_x = 0.0f32;
    let mut sum_y = 0.0f32;
    let mut sum_z = 0.0f32;
    for em in &profile.emitters {
        let w = solved.get(&em.channel_type).copied().unwrap_or(0.0) * em.relative_lumen.max(0.01);
        if w > 0.0 {
            let xyz = em.xy.to_xyz();
            sum_x += xyz.x * w;
            sum_y += xyz.y * w;
            sum_z += xyz.z * w;
        }
    }
    let out_xy = CieXyz {
        x: sum_x,
        y: sum_y,
        z: sum_z,
    }
    .to_xyy();

    let to_uv = |x: f32, y: f32| -> (f32, f32) {
        let denom = (-2.0 * x + 12.0 * y + 3.0).max(1e-4);
        ((4.0 * x) / denom, (9.0 * y) / denom)
    };
    let (u1, v1) = to_uv(target_xy[0], target_xy[1]);
    let (u2, v2) = to_uv(out_xy.x, out_xy.y);
    ((u1 - u2).powi(2) + (v1 - v2).powi(2)).sqrt() * 1000.0
}

/// Apply `rgb` to selected channels using `strategy` (`Spectral`, `MaxPunch`, or `RgbOnly`).
pub fn apply_color_to_selection(
    core: &mut CoreApp,
    rgb: Srgb,
    profile: &FixtureColorProfile,
    strategy: MixingStrategy,
) {
    let xyy = rgb.to_xyz().to_xyy();
    let solved = solve_multi_emitter_xy([xyy.x, xyy.y], profile);
    let punch_scale = if strategy == MixingStrategy::MaxPunch {
        let max_em = solved
            .values()
            .copied()
            .fold(rgb.r.max(rgb.g).max(rgb.b), f32::max);
        if max_em > 1e-4 {
            (1.0 / max_em).min(2.0)
        } else {
            1.0
        }
    } else {
        1.0
    };

    let targets: Vec<u32> = core.selection.as_slice().to_vec();
    for ch in targets {
        core.live
            .set_attr(ch, "red", (rgb.r * punch_scale).clamp(0.0, 1.0));
        core.live
            .set_attr(ch, "green", (rgb.g * punch_scale).clamp(0.0, 1.0));
        core.live
            .set_attr(ch, "blue", (rgb.b * punch_scale).clamp(0.0, 1.0));
        if let Some(dev) = core.show.patch.get(ch) {
            for dev_ch in &dev.channels {
                if matches!(
                    dev_ch.channel_type,
                    ChannelType::White
                        | ChannelType::Amber
                        | ChannelType::Lime
                        | ChannelType::Cyan
                        | ChannelType::Magenta
                        | ChannelType::Yellow
                ) && let Some((attr, _)) = emitter_attr_spec(dev_ch.channel_type)
                {
                    let val = if strategy == MixingStrategy::RgbOnly {
                        0.0
                    } else {
                        (solved.get(&dev_ch.channel_type).copied().unwrap_or(0.0) * punch_scale)
                            .clamp(0.0, 1.0)
                    };
                    core.live.set_attr(ch, attr, val);
                }
            }
        }
    }
}

/// Record the current color picker state into the next free Color Palette and return its number.
pub fn record_color_palette_from_picker(core: &mut CoreApp, rgb: Srgb, label: Option<&str>) -> u32 {
    let next_num = core
        .show
        .palettes
        .list_category(PaletteCategory::Color)
        .into_iter()
        .map(|p| p.number)
        .max()
        .map_or(1, |m| m + 1);
    let u = rgb.to_u8();
    let pal_label = label.filter(|s| !s.trim().is_empty()).map_or_else(
        || format!("#{:02X}{:02X}{:02X}", u[0], u[1], u[2]),
        str::to_string,
    );
    let mut palette = Palette::new(PaletteCategory::Color, next_num, pal_label);

    if core.selection.is_empty() {
        palette.universal_values.insert("red".into(), rgb.r);
        palette.universal_values.insert("green".into(), rgb.g);
        palette.universal_values.insert("blue".into(), rgb.b);
    } else {
        for &ch in core.selection.as_slice() {
            let mut attrs = std::collections::BTreeMap::new();
            attrs.insert("red".into(), core.live.attr(ch, "red").unwrap_or(rgb.r));
            attrs.insert("green".into(), core.live.attr(ch, "green").unwrap_or(rgb.g));
            attrs.insert("blue".into(), core.live.attr(ch, "blue").unwrap_or(rgb.b));
            for extra in ["white", "amber", "lime", "cyan", "magenta", "yellow"] {
                if let Some(v) = core.live.attr(ch, extra) {
                    attrs.insert(extra.into(), v);
                }
            }
            palette.device_values.insert(ch, attrs);
        }
    }
    core.show.palettes.insert(palette);
    next_num
}

fn selected_emitter_types(core: &CoreApp) -> Vec<ChannelType> {
    let mut found = Vec::new();
    for &ch in core.selection.as_slice() {
        if let Some(dev) = core.show.patch.get(ch) {
            for dev_ch in &dev.channels {
                if emitter_attr_spec(dev_ch.channel_type).is_some()
                    && !found.contains(&dev_ch.channel_type)
                {
                    found.push(dev_ch.channel_type);
                }
            }
        }
    }
    if found.is_empty() {
        return vec![ChannelType::Red, ChannelType::Green, ChannelType::Blue];
    }
    CANONICAL_EMITTERS
        .into_iter()
        .filter(|ct| found.contains(ct))
        .collect()
}

fn selected_color_wheel_slots(core: &CoreApp) -> Vec<(String, f32)> {
    let Some(primary) = core.selection.as_slice().first().copied() else {
        return Vec::new();
    };
    let Some(dev) = core.show.patch.get(primary) else {
        return Vec::new();
    };
    let Some(cw) = dev
        .channels
        .iter()
        .find(|c| c.channel_type == ChannelType::ColorWheel)
    else {
        return Vec::new();
    };
    cw.ranges
        .iter()
        .map(|r| {
            let mid = ((f32::from(r.dmx_from) + f32::from(r.dmx_to)) * 0.5) / 255.0;
            (r.name.clone(), mid.clamp(0.0, 1.0))
        })
        .collect()
}

fn sync_hex_from_hsv(state: &mut ColorPickerState) {
    let u = state.hsv.to_srgb().to_u8();
    state.hex_buf = format!("#{:02X}{:02X}{:02X}", u[0], u[1], u[2]);
}

/// Render the Color Picker view with smooth HS wheel, CIE 1931 locus, CCT + Tint,
/// dynamic emitter faders, Color Wheel slots, and full gel swatchbooks.
pub fn show_color_picker(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut ColorPickerState) {
    let mut changed = false;
    let (profile, profile_label) = fixture_color_profile_for_selected(core);
    let emitters = selected_emitter_types(core);
    let wheel_slots = selected_color_wheel_slots(core);

    let fixture_srgbs: Vec<Srgb> = core
        .selection
        .as_slice()
        .iter()
        .filter_map(|&ch| {
            let r = core.live.attr(ch, "red")?;
            let g = core.live.attr(ch, "green")?;
            let b = core.live.attr(ch, "blue")?;
            Some(Srgb::new(r, g, b))
        })
        .collect();

    ui.horizontal_top(|ui| {
        // Left: smooth mesh vector HSV wheel + multi-fixture points
        ui.vertical(|ui| {
            let wheel_size = 196.0;
            let radius = wheel_size * 0.5 - 6.0;
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::splat(wheel_size), Sense::click_and_drag());
            let center = rect.center();

            if (resp.clicked() || resp.dragged())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let (h, s) = wheel_offset_to_hs(pos - center, radius);
                state.hsv.h = h;
                state.hsv.s = s;
                state.last_gel_label = None;
                changed = true;
            }

            draw_hs_wheel_mesh(ui.painter(), center, radius, state.hsv.v);

            for &f_rgb in &fixture_srgbs {
                let f_pt = center + hsv_to_wheel_offset(Hsv::from_srgb(f_rgb), radius);
                ui.painter().circle(
                    f_pt,
                    3.0,
                    Color32::from_rgb(64, 230, 250),
                    Stroke::new(1.0, Color32::WHITE),
                );
            }

            let reticle = center + hsv_to_wheel_offset(state.hsv, radius);
            ui.painter()
                .circle_stroke(reticle, 6.0, Stroke::new(2.0, Color32::WHITE));
            ui.painter()
                .circle_stroke(reticle, 4.0, Stroke::new(1.0, Color32::BLACK));
        });

        ui.add_space(10.0);

        // Middle: Swatch, editable #Hex, Value, CCT, Tint, dynamic emitter faders, presets, wheel slots
        ui.vertical(|ui| {
            ui.set_min_width(270.0);
            let rgb = state.hsv.to_srgb();
            let u8_rgb = rgb.to_u8();
            let xyy = rgb.to_xyz().to_xyy();
            let poly = cie_gamut_polygon(&profile);
            let in_gamut = point_in_gamut([xyy.x, xyy.y], &poly);
            let delta_e = compute_color_match_delta_e([xyy.x, xyy.y], &profile);
            let (match_lbl, match_col) = if !in_gamut {
                ("Out of Gamut", Color32::from_rgb(235, 160, 48))
            } else if delta_e < 1.5 {
                ("Exact", DARK.success)
            } else if delta_e < 4.0 {
                ("Close", DARK.success)
            } else {
                ("Approx", Color32::from_rgb(235, 195, 64))
            };

            ui.horizontal(|ui| {
                let (swatch_rect, _) =
                    ui.allocate_exact_size(Vec2::new(54.0, 40.0), Sense::hover());
                ui.painter().rect(
                    swatch_rect,
                    CornerRadius::same(5),
                    Color32::from_rgb(u8_rgb[0], u8_rgb[1], u8_rgb[2]),
                    Stroke::new(1.0, DARK.border_hover),
                    egui::StrokeKind::Inside,
                );
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let hex_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.hex_buf)
                                .desired_width(68.0)
                                .font(egui::TextStyle::Monospace),
                        );
                        if (hex_resp.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            && let Some(parsed) = parse_hex_srgb(&state.hex_buf)
                        {
                            state.hsv = Hsv::from_srgb(parsed);
                            state.last_gel_label = None;
                            changed = true;
                        }
                        if !hex_resp.has_focus() && !changed {
                            let expected =
                                format!("#{:02X}{:02X}{:02X}", u8_rgb[0], u8_rgb[1], u8_rgb[2]);
                            if state.hex_buf != expected {
                                state.hex_buf = expected;
                            }
                        }
                        ui.label(RichText::new(match_lbl).small().strong().color(match_col))
                            .on_hover_text(format!("ΔE ≈ {delta_e:.1}"));
                    });
                    ui.label(
                        RichText::new(format!(
                            "RGB({},{},{})  HSV({:.0}°,{:.0}%,{:.0}%)  xy({:.3},{:.3})",
                            u8_rgb[0],
                            u8_rgb[1],
                            u8_rgb[2],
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

            ui.add_space(4.0);
            if ui
                .add(egui::Slider::new(&mut state.hsv.v, 0.0..=1.0).text("Value"))
                .changed()
            {
                changed = true;
            }

            // CCT Kelvin gradient strip + slider
            let (cct_rect, cct_resp) =
                ui.allocate_exact_size(Vec2::new(240.0, 14.0), Sense::click_and_drag());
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
                state.hsv = Hsv::from_srgb(cct_duv_to_srgb(state.cct_kelvin, state.tint_duv));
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
                state.hsv = Hsv::from_srgb(cct_duv_to_srgb(state.cct_kelvin, state.tint_duv));
                changed = true;
            }

            // Tint (Δuv) green <-> magenta strip + slider
            let (tint_rect, tint_resp) =
                ui.allocate_exact_size(Vec2::new(240.0, 12.0), Sense::click_and_drag());
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let duv = -0.05 + t0 * 0.10;
                let c = cct_duv_to_srgb(state.cct_kelvin, duv).to_u8();
                let seg = egui::Rect::from_min_max(
                    egui::pos2(tint_rect.left() + t0 * tint_rect.width(), tint_rect.top()),
                    egui::pos2(
                        tint_rect.left() + t1 * tint_rect.width(),
                        tint_rect.bottom(),
                    ),
                );
                ui.painter()
                    .rect_filled(seg, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
            }
            ui.painter().rect_stroke(
                tint_rect,
                CornerRadius::same(2),
                Stroke::new(1.0, DARK.border_control),
                egui::StrokeKind::Inside,
            );
            if (tint_resp.clicked() || tint_resp.dragged())
                && let Some(pos) = tint_resp.interact_pointer_pos()
            {
                let frac = ((pos.x - tint_rect.left()) / tint_rect.width()).clamp(0.0, 1.0);
                state.tint_duv = -0.05 + frac * 0.10;
                state.hsv = Hsv::from_srgb(cct_duv_to_srgb(state.cct_kelvin, state.tint_duv));
                changed = true;
            }
            if ui
                .add(
                    egui::Slider::new(&mut state.tint_duv, -0.05..=0.05)
                        .text("Tint Δuv")
                        .fixed_decimals(3),
                )
                .changed()
            {
                state.hsv = Hsv::from_srgb(cct_duv_to_srgb(state.cct_kelvin, state.tint_duv));
                changed = true;
            }

            // Dynamic physical emitter faders matching selected fixture(s)
            ui.add_space(4.0);
            let mut rgb_edit = rgb;
            let mut rgb_slider_changed = false;
            let primary = core.selection.as_slice().first().copied();
            for ct in emitters {
                let Some((attr_key, short_lbl)) = emitter_attr_spec(ct) else {
                    continue;
                };
                let fallback = match ct {
                    ChannelType::Red => rgb_edit.r,
                    ChannelType::Green => rgb_edit.g,
                    ChannelType::Blue => rgb_edit.b,
                    ChannelType::Cyan => 1.0 - rgb_edit.r,
                    ChannelType::Magenta => 1.0 - rgb_edit.g,
                    ChannelType::Yellow => 1.0 - rgb_edit.b,
                    _ => 0.0,
                };
                let mut val = primary
                    .and_then(|ch| core.live.attr(ch, attr_key))
                    .unwrap_or(fallback);
                if ui
                    .add(egui::Slider::new(&mut val, 0.0..=1.0).text(short_lbl))
                    .changed()
                {
                    for &ch in core.selection.as_slice() {
                        core.live.set_attr(ch, attr_key, val);
                    }
                    match ct {
                        ChannelType::Red => {
                            rgb_edit.r = val;
                            rgb_slider_changed = true;
                        }
                        ChannelType::Green => {
                            rgb_edit.g = val;
                            rgb_slider_changed = true;
                        }
                        ChannelType::Blue => {
                            rgb_edit.b = val;
                            rgb_slider_changed = true;
                        }
                        ChannelType::Cyan => {
                            rgb_edit.r = 1.0 - val;
                            rgb_slider_changed = true;
                        }
                        ChannelType::Magenta => {
                            rgb_edit.g = 1.0 - val;
                            rgb_slider_changed = true;
                        }
                        ChannelType::Yellow => {
                            rgb_edit.b = 1.0 - val;
                            rgb_slider_changed = true;
                        }
                        _ => {}
                    }
                }
            }
            if rgb_slider_changed {
                state.hsv = Hsv::from_srgb(rgb_edit);
                sync_hex_from_hsv(state);
            }

            ui.add_space(4.0);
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

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Mix:").small().color(DARK.text_secondary));
                let prev_strat = state.strategy;
                egui::ComboBox::from_id_salt("color_mix_strategy")
                    .selected_text(state.strategy.label())
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for st in [
                            MixingStrategy::Spectral,
                            MixingStrategy::MaxPunch,
                            MixingStrategy::RgbOnly,
                        ] {
                            ui.selectable_value(&mut state.strategy, st, st.label());
                        }
                    });
                if state.strategy != prev_strat {
                    changed = true;
                }
                if ui.small_button("Home Color").clicked() {
                    state.hsv = Hsv {
                        h: 0.0,
                        s: 0.0,
                        v: 1.0,
                    };
                    state.cct_kelvin = 5600.0;
                    state.tint_duv = 0.0;
                    state.last_gel_label = None;
                    changed = true;
                }
                if ui.small_button("+ Palette").clicked() {
                    let cp_id = record_color_palette_from_picker(
                        core,
                        state.hsv.to_srgb(),
                        state.last_gel_label.as_deref(),
                    );
                    state.status_msg = Some(format!("Saved CP {cp_id}"));
                }
                if let Some(msg) = &state.status_msg {
                    ui.label(RichText::new(msg).small().color(DARK.accent));
                }
            });

            if !wheel_slots.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Wheel:").small().color(DARK.text_secondary));
                    for (slot_name, mid_val) in wheel_slots {
                        if ui.small_button(&slot_name).clicked() {
                            for &ch in core.selection.as_slice() {
                                core.live.set_attr(ch, "color_wheel", mid_val);
                            }
                        }
                    }
                });
            }

            let sel_count = core.selection.len();
            ui.label(
                RichText::new(if sel_count == 0 {
                    "Select channels to apply color attributes live.".to_string()
                } else {
                    format!("Applying live color to {sel_count} selected channel(s).")
                })
                .small()
                .color(DARK.text_muted),
            );
        });

        ui.add_space(10.0);

        // Right: interactive CIE 1931 (x, y) Spectral Locus & Gamut Diagram
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("CIE 1931 Gamut — {profile_label}"))
                    .small()
                    .strong(),
            );
            let cie_size = 186.0;
            let (cie_rect, cie_resp) =
                ui.allocate_exact_size(Vec2::splat(cie_size), Sense::click_and_drag());
            let painter = ui.painter();
            painter.rect(
                cie_rect,
                CornerRadius::same(4),
                DARK.bg_input,
                Stroke::new(1.0, DARK.border_control),
                egui::StrokeKind::Inside,
            );

            let to_screen = |xy: [f32; 2]| -> egui::Pos2 {
                egui::pos2(
                    cie_rect.left() + (xy[0] / 0.85).clamp(0.0, 1.0) * cie_rect.width(),
                    cie_rect.bottom() - (xy[1] / 0.85).clamp(0.0, 1.0) * cie_rect.height(),
                )
            };

            // Colored CIE 1931 spectral locus horseshoe mesh
            draw_cie_locus_mesh(painter, &to_screen);

            // Planckian blackbody curve (2000 K .. 10000 K)
            let mut planck_pts = Vec::with_capacity(17);
            for i in 0..=16 {
                let k = 2000.0 + (i as f32 / 16.0) * 8000.0;
                let k_xy = cct_to_srgb(k).to_xyz().to_xyy();
                planck_pts.push(to_screen([k_xy.x, k_xy.y]));
            }
            painter.add(egui::Shape::line(
                planck_pts,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 220, 175, 160)),
            ));

            // Fixture gamut polygon
            let poly = cie_gamut_polygon(&profile);
            if poly.len() >= 3 {
                let pts: Vec<egui::Pos2> = poly.iter().map(|&p| to_screen(p)).collect();
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    Color32::from_rgba_unmultiplied(65, 130, 210, 40),
                    Stroke::new(1.4, DARK.accent),
                ));
            }

            // D65 white crosshair
            let d65 = to_screen([0.3127, 0.3290]);
            painter.circle_stroke(d65, 3.5, Stroke::new(1.0, DARK.text_muted));

            if (cie_resp.clicked() || cie_resp.dragged())
                && let Some(pos) = cie_resp.interact_pointer_pos()
            {
                let tx = ((pos.x - cie_rect.left()) / cie_rect.width() * 0.85).clamp(0.05, 0.80);
                let ty = ((cie_rect.bottom() - pos.y) / cie_rect.height() * 0.85).clamp(0.05, 0.80);
                let srgb = Srgb::from_xyz(
                    CieXyY {
                        x: tx,
                        y: ty,
                        big_y: 1.0,
                    }
                    .to_xyz(),
                );
                state.hsv = Hsv::from_srgb(srgb);
                state.last_gel_label = None;
                changed = true;
            }

            // Multi-fixture live chromaticity points
            for &f_rgb in &fixture_srgbs {
                let f_xy = f_rgb.to_xyz().to_xyy();
                painter.circle(
                    to_screen([f_xy.x, f_xy.y]),
                    3.0,
                    Color32::from_rgb(64, 230, 250),
                    Stroke::new(1.0, Color32::WHITE),
                );
            }

            let cur_xy = state.hsv.to_srgb().to_xyz().to_xyy();
            let cur_pt = to_screen([cur_xy.x, cur_xy.y]);
            painter.circle_filled(cur_pt, 4.5, Color32::WHITE);
            painter.circle_stroke(cur_pt, 5.5, Stroke::new(1.5, Color32::BLACK));
        });
    });

    if changed {
        sync_hex_from_hsv(state);
        apply_color_to_selection(core, state.hsv.to_srgb(), &profile, state.strategy);
    }

    ui.separator();
    let mut gels = if state.gel_manufacturer == "Quick" {
        let mut quick: Vec<_> = filter_gels(&state.gel_query, "All")
            .into_iter()
            .filter(|g| {
                QUICK_GEL_CODES
                    .iter()
                    .any(|&code| g.code.eq_ignore_ascii_case(code))
            })
            .collect();
        if quick.is_empty() {
            quick = filter_gels(&state.gel_query, "All")
                .into_iter()
                .take(20)
                .collect();
        }
        quick
    } else {
        filter_gels(&state.gel_query, &state.gel_manufacturer)
    };
    if state.gel_sort == GelSortMode::ByHue {
        gels.sort_by(|a, b| {
            let ha = Hsv::from_srgb(Srgb::from_u8(a.rgb[0], a.rgb[1], a.rgb[2])).h;
            let hb = Hsv::from_srgb(Srgb::from_u8(b.rgb[0], b.rgb[1], b.rgb[2])).h;
            ha.total_cmp(&hb)
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!(
            "Gel Swatchbooks (Lee / Rosco / GAM / Apollo) — {} gels",
            gels.len()
        ));
    });
    ui.horizontal_wrapped(|ui| {
        for mfg in ["Quick", "All"]
            .into_iter()
            .chain(GEL_MANUFACTURERS.iter().copied())
        {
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
        ui.separator();
        ui.selectable_value(&mut state.gel_sort, GelSortMode::ByCode, "By Code");
        ui.selectable_value(&mut state.gel_sort, GelSortMode::ByHue, "By Hue");
        ui.add(
            egui::TextEdit::singleline(&mut state.gel_query)
                .hint_text("Filter code or name (e.g. L201, R02, Congo)")
                .desired_width(180.0),
        );
    });

    let poly_for_gels = cie_gamut_polygon(&profile);
    let mut gel_picked: Option<(Srgb, String)> = None;
    egui::ScrollArea::vertical()
        .id_salt("gel_swatch_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for gel in gels {
                    let srgb_g = Srgb::from_u8(gel.rgb[0], gel.rgb[1], gel.rgb[2]);
                    let chip_color = Color32::from_rgb(gel.rgb[0], gel.rgb[1], gel.rgb[2]);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(112.0, 26.0), Sense::click());
                    if resp.clicked() {
                        gel_picked = Some((srgb_g, format!("{} {}", gel.code, gel.name)));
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
                    let g_xy = srgb_g.to_xyz().to_xyy();
                    let g_ok = point_in_gamut([g_xy.x, g_xy.y], &poly_for_gels);
                    painter.circle_filled(
                        egui::pos2(rect.right() - 5.0, rect.top() + 5.0),
                        2.5,
                        if g_ok {
                            DARK.success
                        } else {
                            Color32::from_rgb(235, 160, 48)
                        },
                    );
                    resp.on_hover_text(format!(
                        "{} — {} ({})",
                        gel.manufacturer, gel.name, gel.code
                    ));
                }
            });
        });

    if let Some((gel_rgb, gel_label)) = gel_picked {
        state.hsv = Hsv::from_srgb(gel_rgb);
        state.last_gel_label = Some(gel_label);
        sync_hex_from_hsv(state);
        apply_color_to_selection(core, gel_rgb, &profile, state.strategy);
    }
}

fn draw_cie_locus_mesh(painter: &egui::Painter, to_screen: &dyn Fn([f32; 2]) -> egui::Pos2) {
    let mut mesh = Mesh::default();
    let d65_pos = to_screen([0.3127, 0.3290]);
    mesh.colored_vertex(d65_pos, Color32::from_rgba_unmultiplied(230, 230, 230, 170));

    let mut locus_pts = Vec::with_capacity(SPECTRAL_LOCUS_XY.len());
    for &xy in &SPECTRAL_LOCUS_XY {
        let p = to_screen(xy);
        locus_pts.push(p);
        let c = Srgb::from_xyz(
            CieXyY {
                x: xy[0],
                y: xy[1],
                big_y: 1.0,
            }
            .to_xyz(),
        )
        .to_u8();
        mesh.colored_vertex(p, Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 185));
    }

    let n = SPECTRAL_LOCUS_XY.len() as u32;
    for i in 1..=n {
        let next = if i == n { 1 } else { i + 1 };
        mesh.add_triangle(0, i, next);
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.add(egui::Shape::line(
        locus_pts.clone(),
        Stroke::new(1.0, DARK.border_control),
    ));
    if let (Some(&first), Some(&last)) = (locus_pts.first(), locus_pts.last()) {
        painter.line_segment(
            [last, first],
            Stroke::new(1.0, Color32::from_rgb(135, 75, 165)),
        );
    }
}

fn draw_hs_wheel_mesh(painter: &egui::Painter, center: egui::Pos2, radius: f32, value: f32) {
    painter.circle_filled(center, radius + 4.0, DARK.bg_input);
    painter.circle_stroke(center, radius + 4.0, Stroke::new(1.5, DARK.border_control));

    let sectors = 72usize;
    let rings = 10usize;
    let mut mesh = Mesh::default();

    let center_rgb = Hsv {
        h: 0.0,
        s: 0.0,
        v: value,
    }
    .to_srgb()
    .to_u8();
    mesh.colored_vertex(
        center,
        Color32::from_rgb(center_rgb[0], center_rgb[1], center_rgb[2]),
    );

    for ring in 1..=rings {
        let sat = ring as f32 / rings as f32;
        let r = radius * sat;
        for sec in 0..sectors {
            let angle = (sec as f32 / sectors as f32) * std::f32::consts::TAU;
            let hue = (sec as f32 / sectors as f32) * 360.0;
            let c = Hsv {
                h: hue,
                s: sat,
                v: value,
            }
            .to_srgb()
            .to_u8();
            let pos = center + Vec2::new(r * angle.cos(), r * angle.sin());
            mesh.colored_vertex(pos, Color32::from_rgb(c[0], c[1], c[2]));
        }
    }

    // Innermost ring fan from center vertex 0
    for sec in 0..sectors {
        let next = (sec + 1) % sectors;
        mesh.add_triangle(0, 1 + sec as u32, 1 + next as u32);
    }

    // Outer rings quads
    for ring in 1..rings {
        let base0 = 1 + (ring - 1) * sectors;
        let base1 = 1 + ring * sectors;
        for sec in 0..sectors {
            let next = (sec + 1) % sectors;
            let i00 = (base0 + sec) as u32;
            let i01 = (base0 + next) as u32;
            let i10 = (base1 + sec) as u32;
            let i11 = (base1 + next) as u32;
            mesh.add_triangle(i00, i10, i11);
            mesh.add_triangle(i00, i11, i01);
        }
    }

    painter.add(egui::Shape::mesh(mesh));
}

/// Build a dynamic [`FixtureColorProfile`] from the primary selected fixture's color channels.
///
/// Falls back to [`FixtureColorProfile::default_rgbw`] when no fixture is selected or fewer than
/// 3 color emitters are present on the patched device.
pub fn fixture_color_profile_for_selected(core: &CoreApp) -> (FixtureColorProfile, String) {
    let Some(primary) = core.selection.as_slice().first().copied() else {
        return (
            FixtureColorProfile::default_rgbw(),
            "Default RGBW".to_string(),
        );
    };
    let Some(dev) = core.show.patch.get(primary) else {
        return (
            FixtureColorProfile::default_rgbw(),
            "Default RGBW".to_string(),
        );
    };

    let base = FixtureColorProfile::default_rgbw();
    let mut emitters = Vec::new();
    for ch in &dev.channels {
        if emitters
            .iter()
            .any(|e: &EmitterProfile| e.channel_type == ch.channel_type)
        {
            continue;
        }
        if let Some(found) = base
            .emitters
            .iter()
            .find(|e| e.channel_type == ch.channel_type)
        {
            emitters.push(found.clone());
            continue;
        }
        let extra = match ch.channel_type {
            ChannelType::Amber => Some(EmitterProfile {
                channel_type: ChannelType::Amber,
                xy: CieXyY {
                    x: 0.575,
                    y: 0.415,
                    big_y: 0.25,
                },
                relative_lumen: 0.35,
            }),
            ChannelType::Lime => Some(EmitterProfile {
                channel_type: ChannelType::Lime,
                xy: CieXyY {
                    x: 0.38,
                    y: 0.57,
                    big_y: 0.65,
                },
                relative_lumen: 0.65,
            }),
            ChannelType::Cyan => Some(EmitterProfile {
                channel_type: ChannelType::Cyan,
                xy: CieXyY {
                    x: 0.15,
                    y: 0.34,
                    big_y: 0.28,
                },
                relative_lumen: 0.40,
            }),
            ChannelType::Magenta => Some(EmitterProfile {
                channel_type: ChannelType::Magenta,
                xy: CieXyY {
                    x: 0.38,
                    y: 0.18,
                    big_y: 0.18,
                },
                relative_lumen: 0.25,
            }),
            ChannelType::Yellow => Some(EmitterProfile {
                channel_type: ChannelType::Yellow,
                xy: CieXyY {
                    x: 0.44,
                    y: 0.51,
                    big_y: 0.35,
                },
                relative_lumen: 0.50,
            }),
            _ => None,
        };
        if let Some(ep) = extra {
            emitters.push(ep);
        }
    }

    if emitters.len() < 3 {
        return (
            FixtureColorProfile::default_rgbw(),
            "Default RGBW".to_string(),
        );
    }

    let model = if dev.model.trim().is_empty() {
        dev.name.as_str()
    } else {
        dev.model.as_str()
    };
    let label = format!("{model} ({} ch)", emitters.len());
    (FixtureColorProfile { emitters }, label)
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

    #[test]
    fn hex_parsing_tint_duv_and_gamut_check_work() {
        assert_eq!(parse_hex_srgb("#FF8000"), Some(Srgb::from_u8(255, 128, 0)));
        assert_eq!(parse_hex_srgb("00ff80"), Some(Srgb::from_u8(0, 255, 128)));
        assert_eq!(parse_hex_srgb("#XYZ"), None);
        assert_eq!(parse_hex_srgb("123"), None);

        let pos = cct_duv_to_srgb(5600.0, 0.04);
        let neg = cct_duv_to_srgb(5600.0, -0.04);
        assert!(pos.g > neg.g);

        let poly = cie_gamut_polygon(&FixtureColorProfile::default_rgbw());
        assert!(point_in_gamut([0.3127, 0.3290], &poly));
        assert!(!point_in_gamut([0.01, 0.01], &poly));
    }

    #[test]
    fn dynamic_fixture_color_profile_and_multi_emitter_apply() {
        use olc_devices::{
            ChannelDefinition, DmxAddress, DmxModeDefinition, FixtureDefinition, FixtureType,
            LightingDevice,
        };

        let mut core = CoreApp::default();
        let (_, fallback_label) = fixture_color_profile_for_selected(&core);
        assert_eq!(fallback_label, "Default RGBW");

        let def = FixtureDefinition {
            manufacturer: "OLC".to_string(),
            model: "LedWash 5ch".to_string(),
            fixture_type: FixtureType::LedPar,
            dmx_modes: vec![DmxModeDefinition {
                name: "5ch".to_string(),
                description: String::new(),
                channels: [
                    ChannelType::Red,
                    ChannelType::Green,
                    ChannelType::Blue,
                    ChannelType::Amber,
                    ChannelType::White,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, ct)| ChannelDefinition::fine16(ct, i as u16 * 2, "Color", 0.0, 1.0))
                .collect(),
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 25.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        };
        let dev = LightingDevice::from_definition(
            10,
            "Wash RGBAW",
            &def,
            Some("5ch"),
            Some(DmxAddress::new(1, 1).expect("valid DMX address")),
        )
        .expect("valid device");
        core.show.patch.add_device(dev).expect("patch device");
        core.selection.select([10]);

        let (profile, label) = fixture_color_profile_for_selected(&core);
        assert_eq!(profile.emitters.len(), 5);
        assert_eq!(label, "LedWash 5ch (5 ch)");

        apply_color_to_selection(
            &mut core,
            Srgb::new(1.0, 0.7, 0.2),
            &profile,
            MixingStrategy::Spectral,
        );
        assert!(core.live.attr(10, "white").is_some());
        assert!(core.live.attr(10, "amber").is_some());

        apply_color_to_selection(
            &mut core,
            Srgb::new(1.0, 0.7, 0.2),
            &profile,
            MixingStrategy::RgbOnly,
        );
        assert_eq!(core.live.attr(10, "white"), Some(0.0));
        assert_eq!(core.live.attr(10, "amber"), Some(0.0));

        let cp_num =
            record_color_palette_from_picker(&mut core, Srgb::new(1.0, 0.5, 0.0), Some("Amber"));
        assert_eq!(cp_num, 1);
        let pal = core
            .show
            .palettes
            .get(PaletteCategory::Color, 1)
            .expect("color palette recorded");
        assert_eq!(pal.text, "Amber");

        let de_d65 =
            compute_color_match_delta_e([0.3127, 0.3290], &FixtureColorProfile::default_rgbw());
        let de_out =
            compute_color_match_delta_e([0.01, 0.01], &FixtureColorProfile::default_rgbw());
        assert!(de_d65 < de_out);
    }
}
