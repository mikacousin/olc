//! Optical widgets and formatting helpers for the Object Info Palette.

use crate::*;

pub(crate) fn beam_angle_bounds(f: &viz_core::Fixture) -> (f32, f32, bool) {
    if let (Some(mn), Some(mx)) = (f.beam_angle_min, f.beam_angle_max) {
        let lo = mn.min(mx).clamp(1.0, 170.0);
        let hi = mn.max(mx).clamp(1.0, 170.0);
        return (lo, hi, (hi - lo) < 0.25);
    }
    match f.shape() {
        FixtureShape::Par64
        | FixtureShape::Pinspot
        | FixtureShape::Cyc
        | FixtureShape::Blinder4
        | FixtureShape::Fogger
        | FixtureShape::Hazer => (f.beam_angle, f.beam_angle, true),
        FixtureShape::Pc => (10.0, 55.0, false),
        FixtureShape::Beamlight => (6.0, 26.0, false),
        FixtureShape::Fresnel => (12.0, 60.0, false),
        FixtureShape::Profile => (16.0, 35.0, false),
        _ => (5.0, 90.0, false),
    }
}

/// Interactive circular dial for rotating a PAR 64 elliptical lamp beam.
/// Returns `(changed, commit)`.
pub(crate) fn show_par_rotation_dial(
    ui: &mut egui::Ui,
    rot_deg: &mut f32,
    beam_ratio: f32,
) -> (bool, bool) {
    let size = 62.0f32;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let center = rect.center();
    let r = size * 0.46;

    let mut changed = false;
    let mut commit = false;
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let p = resp.interact_pointer_pos().unwrap();
        let d = p - center;
        if d.length_sq() > 9.0 {
            // Top (-Y screen) = 0°, rotating clockwise = +deg
            let deg = d.x.atan2(-d.y).to_degrees();
            *rot_deg = deg.round().clamp(-180.0, 180.0);
            changed = true;
            if resp.clicked() {
                commit = true;
            }
        }
    }
    if resp.drag_stopped() {
        commit = true;
    }

    let painter = ui.painter_at(rect);
    painter.circle_filled(center, r, egui::Color32::from_rgb(24, 26, 32));
    painter.circle_stroke(
        center,
        r,
        egui::Stroke::new(1.0, egui::Color32::from_gray(90)),
    );

    // Draw rotated beam ellipse inside the dial
    let ratio = beam_ratio.clamp(1.15, 3.0);
    let ry = r * 0.78;
    let rx = (ry / ratio).max(r * 0.22);
    let (s, c) = rot_deg.to_radians().sin_cos();
    let steps = 24usize;
    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let a = i as f32 * std::f32::consts::TAU / steps as f32;
        let lx = a.cos() * rx;
        let ly = a.sin() * ry;
        let px = center.x + lx * c + ly * s;
        let py = center.y + lx * s - ly * c;
        pts.push(egui::pos2(px, py));
    }
    painter.add(egui::Shape::convex_polygon(
        pts,
        egui::Color32::from_rgba_unmultiplied(255, 220, 130, 110),
        egui::Stroke::new(1.2, egui::Color32::from_rgb(255, 210, 95)),
    ));
    // Major-axis handle dot
    let handle = egui::pos2(center.x + ry * s, center.y - ry * c);
    painter.line_segment(
        [egui::pos2(center.x - ry * s, center.y + ry * c), handle],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 225, 135)),
    );
    painter.circle_filled(handle, 3.2, egui::Color32::from_rgb(255, 195, 60));
    (changed, commit)
}

/// Interactive 4-blade framing shutter gate visualizer for Profile / Découpe fixtures.
/// Dragging inside the gate adjusts insertion of `active_blade` in real time.
pub(crate) fn show_shutter_pad(
    ui: &mut egui::Ui,
    shutters: &mut Shutters,
    active_blade: usize,
    physical_handles: bool,
) -> (bool, bool) {
    let size = 128.0f32;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let center = rect.center();
    let r = size * 0.44;
    let bi_raw = active_blade.min(3);
    let bi = if physical_handles {
        (bi_raw + 2) % 4
    } else {
        bi_raw
    };

    let sign = if physical_handles { -1.0_f32 } else { 1.0_f32 };

    let mut changed = false;
    let mut commit = false;
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let p = resp.interact_pointer_pos().unwrap();
        let u = sign * (p.x - center.x) / r;
        let v = -sign * (p.y - center.y) / r; // +v = up (flipped 180° in Handles mode)
        let plane = shutters.half_planes()[bi];
        let proj = u * plane[0] + v * plane[1];
        // d = 1 - 2 * ins => ins = (1 - proj) / 2
        let new_ins = ((1.0 - proj) * 0.5).clamp(0.0, 1.0);
        if (new_ins - shutters.blades[bi][0]).abs() > 1e-3 {
            shutters.blades[bi][0] = new_ins;
            changed = true;
        }
        if resp.clicked() {
            commit = true;
        }
    }
    if resp.drag_stopped() {
        commit = true;
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 22, 28));
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(70)),
        egui::StrokeKind::Middle,
    );
    // Dark unlit beam disk outline
    painter.circle_filled(center, r, egui::Color32::from_rgb(36, 38, 46));
    painter.circle_stroke(
        center,
        r,
        egui::Stroke::new(1.0, egui::Color32::from_gray(100)),
    );

    // Clip unit disk by all 4 shutter half-planes to draw the lit aperture
    let steps = 28usize;
    let mut poly: Vec<[f32; 2]> = (0..steps)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / steps as f32;
            [a.cos(), a.sin()]
        })
        .collect();
    let planes = shutters.half_planes();
    for pl in planes {
        poly = clip_polygon_half_plane(&poly, pl);
        if poly.len() < 3 {
            break;
        }
    }
    if poly.len() >= 3 {
        let screen_pts: Vec<egui::Pos2> = poly
            .iter()
            .map(|&[u, v]| egui::pos2(center.x + sign * u * r, center.y - sign * v * r))
            .collect();
        painter.add(egui::Shape::convex_polygon(
            screen_pts,
            egui::Color32::from_rgba_unmultiplied(255, 230, 150, 195),
            egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 225, 130)),
        ));
    }

    // Highlight the active blade's cut line across the gate
    let [nx, ny, d, _] = planes[bi];
    let tx = -ny;
    let ty = nx;
    let a = egui::pos2(
        center.x + sign * (nx * d - tx * 1.05) * r,
        center.y - sign * (ny * d - ty * 1.05) * r,
    );
    let b = egui::pos2(
        center.x + sign * (nx * d + tx * 1.05) * r,
        center.y - sign * (ny * d + ty * 1.05) * r,
    );
    painter.line_segment(
        [a, b],
        egui::Stroke::new(1.8, egui::Color32::from_rgb(90, 185, 255)),
    );

    (changed, commit)
}

/// Format a concise optical summary (transmission Y% and diffusion spread) for a gel stack.
pub(crate) fn format_gel_optical_summary(gel_expr: &str) -> String {
    let stack = viz_core::gels::resolve_gel_stack(gel_expr);
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = stack.combined_transmission_y() {
        parts.push(format!("T={t:.0}%"));
    }
    if let Some(d) = stack.diffusion {
        let kind = if d.anisotropic >= 1.5 {
            "Silk"
        } else {
            "Frost"
        };
        parts.push(format!("+{:.0}° {kind}", d.spread_deg));
    }
    parts.join(" · ")
}

/// Draw removable chips for every filter in `gel_expr`; returns the removed chip index if clicked.
pub(crate) fn draw_gel_stack_chips(ui: &mut egui::Ui, gel_expr: &str) -> Option<usize> {
    let entries = viz_core::gels::parse_gel_stack_entries(gel_expr);
    if entries.is_empty() {
        return None;
    }
    let mut remove_idx: Option<usize> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 3.0);
        for (idx, (code, entry_opt)) in entries.iter().enumerate() {
            let is_diff = entry_opt.and_then(|e| e.diffusion).is_some();
            let chip_label = if is_diff {
                format!("░ {code} ×")
            } else {
                format!("{code} ×")
            };
            let btn = if let Some(entry) = entry_opt {
                let rgb = entry.rgb;
                let fill = egui::Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 46);
                let stroke = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                egui::Button::new(egui::RichText::new(chip_label).small())
                    .fill(fill)
                    .stroke(egui::Stroke::new(0.8, stroke))
            } else {
                egui::Button::new(egui::RichText::new(chip_label).small())
            };
            let tip = match entry_opt {
                Some(e) => format!(
                    "{} — {} ({:.0}%)\nClick to remove from holder",
                    e.code, e.name, e.transmission_y
                ),
                None => "Click to remove from holder".to_string(),
            };
            if ui.add(btn).on_hover_text(tip).clicked() {
                remove_idx = Some(idx);
            }
        }
    });
    remove_idx
}
