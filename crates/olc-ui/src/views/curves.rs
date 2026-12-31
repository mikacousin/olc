//! Interactive anti-aliased vector Curves editor with DMX/% grid, magnetic handles,
//! and live input/output crosshair.

use eframe::egui::{
    self, Color32, CornerRadius, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use olc_core::CoreApp;
use olc_show::{Curve, CurveKind, CurveManager};

use crate::theme::DARK;

/// Transient state for the Curves editor view.
#[derive(Debug, Clone, Copy, Default)]
pub struct CurvesEditorState {
    pub selected_curve_id: u16,
    dragged_point_idx: Option<usize>,
}

/// Convert normalized curve coordinates `(x, y)` in `[0, 1]` to screen `Pos2`.
pub fn curve_to_screen(pt: (f32, f32), rect: Rect) -> Pos2 {
    let x = rect.left() + pt.0.clamp(0.0, 1.0) * rect.width();
    let y = rect.bottom() - pt.1.clamp(0.0, 1.0) * rect.height();
    egui::pos2(x, y)
}

/// Convert a screen `Pos2` inside `rect` back to normalized `(x, y)` in `[0, 1]`.
pub fn screen_to_curve(pos: Pos2, rect: Rect) -> (f32, f32) {
    let x = if rect.width() > 0.0 {
        ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let y = if rect.height() > 0.0 {
        ((rect.bottom() - pos.y) / rect.height()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x, y)
}

/// Return mutable control points when `kind` is point-based (`Segments`, `Interpolate`, `Stepped`).
pub fn curve_points_mut(kind: &mut CurveKind) -> Option<&mut Vec<(f32, f32)>> {
    match kind {
        CurveKind::Segments { points }
        | CurveKind::Interpolate { points }
        | CurveKind::Stepped { points } => Some(points),
        CurveKind::Linear | CurveKind::SquareRoot | CurveKind::Limit { .. } => None,
    }
}

/// Insert a control point into an editable point-based curve, keeping points sorted by `x`.
pub fn add_control_point(curve: &mut Curve, pt: (f32, f32)) -> bool {
    if !curve.editable {
        return false;
    }
    let Some(points) = curve_points_mut(&mut curve.kind) else {
        return false;
    };
    points.push((pt.0.clamp(0.0, 1.0), pt.1.clamp(0.0, 1.0)));
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    true
}

/// Remove a control point by index from an editable point-based curve (retaining at least 2).
pub fn remove_control_point(curve: &mut Curve, idx: usize) -> bool {
    if !curve.editable {
        return false;
    }
    let Some(points) = curve_points_mut(&mut curve.kind) else {
        return false;
    };
    if points.len() <= 2 || idx >= points.len() {
        return false;
    }
    points.remove(idx);
    true
}

/// Move `points[idx]` to `next` (clamped to `[0, 1]`), preserve X-sorted order, and return its new index.
pub fn move_control_point(points: &mut [(f32, f32)], mut idx: usize, next: (f32, f32)) -> usize {
    if idx >= points.len() {
        return idx;
    }
    points[idx] = (next.0.clamp(0.0, 1.0), next.1.clamp(0.0, 1.0));
    while idx > 0 && points[idx].0 < points[idx - 1].0 {
        points.swap(idx, idx - 1);
        idx -= 1;
    }
    while idx + 1 < points.len() && points[idx].0 > points[idx + 1].0 {
        points.swap(idx, idx + 1);
        idx += 1;
    }
    idx
}

/// Suggest the next unused curve ID.
pub fn next_curve_id(curves: &CurveManager) -> u16 {
    curves.iter().map(|(&id, _)| id).max().map_or(1, |m| m + 1)
}

/// Generate a built-in [`CurveKind`] preset by name.
pub fn build_curve_preset(name: &str) -> CurveKind {
    match name {
        "S-Curve" => CurveKind::Interpolate {
            points: vec![(0.0, 0.0), (0.25, 0.1), (0.5, 0.5), (0.75, 0.9), (1.0, 1.0)],
        },
        "Square Root" => CurveKind::SquareRoot,
        "Pre-Heat 10%" => CurveKind::Segments {
            points: vec![(0.0, 0.1), (1.0, 1.0)],
        },
        "Non-Dim 50%" => CurveKind::Stepped {
            points: vec![(0.0, 0.0), (0.5, 1.0), (1.0, 1.0)],
        },
        "Inverted" => CurveKind::Segments {
            points: vec![(0.0, 1.0), (1.0, 0.0)],
        },
        _ => CurveKind::Linear,
    }
}

/// Render the pro Curves editor view.
pub fn show_curves_editor(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut CurvesEditorState) {
    ui.horizontal_top(|ui| {
        // Left sidebar: curve list
        ui.vertical(|ui| {
            ui.set_width(175.0);
            ui.horizontal(|ui| {
                ui.strong("Curves");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("+ New").clicked() {
                        let id = next_curve_id(&core.show.curves);
                        core.show.curves.insert(Curve {
                            id,
                            name: format!("Curve {id}"),
                            editable: true,
                            kind: CurveKind::Interpolate {
                                points: vec![(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)],
                            },
                        });
                        state.selected_curve_id = id;
                    }
                });
            });
            ui.separator();

            let entries: Vec<(u16, String, bool)> = core
                .show
                .curves
                .iter()
                .map(|(&id, c)| (id, c.name.clone(), c.editable))
                .collect();

            for (id, name, editable) in entries {
                let active = state.selected_curve_id == id;
                let label = if editable {
                    format!("{id}: {name}")
                } else {
                    format!("{id}: {name} [RO]")
                };
                let btn = egui::Button::new(RichText::new(label).color(if active {
                    DARK.text_primary
                } else {
                    DARK.text_secondary
                }))
                .fill(if active {
                    DARK.accent_fill
                } else {
                    DARK.bg_control
                })
                .min_size(Vec2::new(170.0, 24.0));
                if ui.add(btn).clicked() {
                    state.selected_curve_id = id;
                    state.dragged_point_idx = None;
                }
            }
        });

        ui.separator();

        // Right area: parameters + vector canvas
        ui.vertical(|ui| {
            let selected_id = state.selected_curve_id;
            let live_probe = core
                .selection
                .as_slice()
                .first()
                .and_then(|&ch| core.live.intensity(ch));

            let mut delete_requested = false;
            if let Some(curve) = core.show.curves.get_mut(selected_id) {
                ui.horizontal_wrapped(|ui| {
                    if curve.editable {
                        ui.add(egui::TextEdit::singleline(&mut curve.name).desired_width(140.0));
                    } else {
                        ui.label(RichText::new(&curve.name).strong());
                        ui.label(
                            RichText::new("(System Read-Only)")
                                .small()
                                .color(DARK.text_muted),
                        );
                    }

                    if curve.editable {
                        let kind_label = kind_name(&curve.kind);
                        egui::ComboBox::from_id_salt(("curve_kind", selected_id))
                            .selected_text(kind_label)
                            .show_ui(ui, |ui| {
                                let pts = curve_points_mut(&mut curve.kind)
                                    .cloned()
                                    .unwrap_or_else(|| vec![(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)]);
                                if ui
                                    .selectable_label(kind_label == "Segments", "Segments")
                                    .clicked()
                                {
                                    curve.kind = CurveKind::Segments {
                                        points: pts.clone(),
                                    };
                                }
                                if ui
                                    .selectable_label(kind_label == "Interpolate", "Interpolate")
                                    .clicked()
                                {
                                    curve.kind = CurveKind::Interpolate {
                                        points: pts.clone(),
                                    };
                                }
                                if ui
                                    .selectable_label(kind_label == "Stepped", "Stepped")
                                    .clicked()
                                {
                                    curve.kind = CurveKind::Stepped { points: pts };
                                }
                                if ui
                                    .selectable_label(kind_label == "Limit", "Limit")
                                    .clicked()
                                {
                                    curve.kind = CurveKind::Limit { limit: 0.8 };
                                }
                                if ui
                                    .selectable_label(kind_label == "Linear", "Linear")
                                    .clicked()
                                {
                                    curve.kind = CurveKind::Linear;
                                }
                                if ui
                                    .selectable_label(kind_label == "Square Root", "Square Root")
                                    .clicked()
                                {
                                    curve.kind = CurveKind::SquareRoot;
                                }
                            });

                        if let CurveKind::Limit { limit } = &mut curve.kind {
                            let mut pct = *limit * 100.0;
                            if ui
                                .add(
                                    egui::Slider::new(&mut pct, 0.0..=100.0)
                                        .text("Cap")
                                        .suffix("%")
                                        .fixed_decimals(0),
                                )
                                .changed()
                            {
                                *limit = pct / 100.0;
                            }
                        }

                        if ui.button("Delete").clicked() {
                            delete_requested = true;
                        }

                        if !core.selection.is_empty()
                            && ui.button(olc_i18n::tr("Apply to Selection")).clicked()
                        {
                            for &ch in core.selection.as_slice() {
                                if let Some(dev) = core.show.patch.get_mut(ch) {
                                    for part in &mut dev.parts {
                                        part.curve_id = selected_id;
                                    }
                                }
                            }
                        }
                    }
                });

                if curve.editable {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Presets:").small().color(DARK.text_secondary));
                        for preset in [
                            "Linear",
                            "S-Curve",
                            "Square Root",
                            "Pre-Heat 10%",
                            "Non-Dim 50%",
                            "Inverted",
                        ] {
                            if ui.small_button(preset).clicked() {
                                curve.kind = build_curve_preset(preset);
                            }
                        }
                    });
                }

                ui.add_space(6.0);
                ui.horizontal_top(|ui| {
                    draw_curve_canvas(ui, curve, state, live_probe);
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.strong("Points & Sampled Monitor");
                        if curve.editable
                            && let Some(pts) = curve_points_mut(&mut curve.kind)
                        {
                            let mut remove_idx: Option<usize> = None;
                            egui::Grid::new(("curve_pts_tbl", selected_id))
                                .striped(true)
                                .show(ui, |ui| {
                                    ui.label(RichText::new("#").small().color(DARK.accent));
                                    ui.label(RichText::new("In %").small().color(DARK.accent));
                                    ui.label(RichText::new("Out %").small().color(DARK.accent));
                                    ui.label("");
                                    ui.end_row();
                                    let pts_len = pts.len();
                                    for (i, pt) in pts.iter_mut().enumerate() {
                                        ui.label(RichText::new(format!("{i}")).monospace().small());
                                        let mut x_pct = pt.0 * 100.0;
                                        let mut y_pct = pt.1 * 100.0;
                                        let x_locked = i == 0 || i + 1 == pts_len;
                                        if ui
                                            .add_enabled(
                                                !x_locked,
                                                egui::DragValue::new(&mut x_pct)
                                                    .range(0.0..=100.0)
                                                    .speed(0.5),
                                            )
                                            .changed()
                                        {
                                            pt.0 = (x_pct / 100.0).clamp(0.0, 1.0);
                                        }
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut y_pct)
                                                    .range(0.0..=100.0)
                                                    .speed(0.5),
                                            )
                                            .changed()
                                        {
                                            pt.1 = (y_pct / 100.0).clamp(0.0, 1.0);
                                        }
                                        if !x_locked && ui.small_button("×").clicked() {
                                            remove_idx = Some(i);
                                        }
                                        ui.end_row();
                                    }
                                });
                            if let Some(i) = remove_idx {
                                pts.remove(i);
                            }
                        }
                        ui.add_space(6.0);
                        for pct in [0u8, 25, 50, 75, 100] {
                            let y = curve.evaluate_normalized(f32::from(pct) / 100.0);
                            let dmx = (y * 255.0).round() as u8;
                            ui.label(
                                RichText::new(format!(
                                    "{pct:>3}% -> {:>5.1}% (DMX {dmx:>3})",
                                    y * 100.0
                                ))
                                .monospace()
                                .small()
                                .color(DARK.text_secondary),
                            );
                        }
                    });
                });
            } else {
                ui.label("Select a curve from the list.");
            }

            if delete_requested {
                core.show.curves.remove(selected_id);
                state.selected_curve_id = 0;
            }
        });
    });
}

fn kind_name(kind: &CurveKind) -> &'static str {
    match kind {
        CurveKind::Linear => "Linear",
        CurveKind::SquareRoot => "Square Root",
        CurveKind::Limit { .. } => "Limit",
        CurveKind::Segments { .. } => "Segments",
        CurveKind::Interpolate { .. } => "Interpolate",
        CurveKind::Stepped { .. } => "Stepped",
    }
}

fn draw_curve_canvas(
    ui: &mut egui::Ui,
    curve: &mut Curve,
    state: &mut CurvesEditorState,
    live_probe: Option<f32>,
) {
    let avail = ui.available_size();
    let side = avail.x.min(avail.y).clamp(220.0, 420.0);
    let (outer_rect, resp) =
        ui.allocate_exact_size(Vec2::new(side + 44.0, side + 28.0), Sense::click_and_drag());
    let plot_rect = Rect::from_min_max(
        egui::pos2(outer_rect.left() + 34.0, outer_rect.top() + 8.0),
        egui::pos2(outer_rect.right() - 10.0, outer_rect.bottom() - 20.0),
    );

    // Handle control point interactions when editable
    if curve.editable {
        if resp.double_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let pt = screen_to_curve(pos, plot_rect);
            add_control_point(curve, pt);
        }

        if let Some(points) = curve_points_mut(&mut curve.kind) {
            if resp.secondary_clicked()
                && let Some(pos) = resp.interact_pointer_pos()
                && let Some((idx, _)) = points.iter().enumerate().min_by(|(_, a), (_, b)| {
                    let da = curve_to_screen(**a, plot_rect).distance(pos);
                    let db = curve_to_screen(**b, plot_rect).distance(pos);
                    da.total_cmp(&db)
                })
                && curve_to_screen(points[idx], plot_rect).distance(pos) < 12.0
                && points.len() > 2
            {
                points.remove(idx);
            }
            if resp.drag_started()
                && let Some(pos) = resp.interact_pointer_pos()
            {
                state.dragged_point_idx = points
                    .iter()
                    .enumerate()
                    .filter(|(_, pt)| curve_to_screen(**pt, plot_rect).distance(pos) < 16.0)
                    .min_by(|(_, a), (_, b)| {
                        curve_to_screen(**a, plot_rect)
                            .distance(pos)
                            .total_cmp(&curve_to_screen(**b, plot_rect).distance(pos))
                    })
                    .map(|(i, _)| i);
            }
            if resp.dragged()
                && let Some(idx) = state.dragged_point_idx
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let next = screen_to_curve(pos, plot_rect);
                state.dragged_point_idx = Some(move_control_point(points, idx, next));
            }
            if resp.drag_stopped() || !resp.dragged() {
                state.dragged_point_idx = None;
            }
        }
    }

    let painter = ui.painter();
    painter.rect(
        plot_rect,
        CornerRadius::same(4),
        DARK.bg_input,
        Stroke::new(1.0, DARK.border_control),
        egui::StrokeKind::Inside,
    );

    // 25% Grid + tabular labels
    for i in 0..=4 {
        let frac = i as f32 * 0.25;
        let y = plot_rect.bottom() - frac * plot_rect.height();
        let x = plot_rect.left() + frac * plot_rect.width();
        let stroke = Stroke::new(1.0, DARK.border_subtle);
        painter.line_segment(
            [
                egui::pos2(plot_rect.left(), y),
                egui::pos2(plot_rect.right(), y),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(x, plot_rect.top()),
                egui::pos2(x, plot_rect.bottom()),
            ],
            stroke,
        );
        painter.text(
            egui::pos2(plot_rect.left() - 5.0, y),
            egui::Align2::RIGHT_CENTER,
            format!("{}%", (frac * 100.0) as u32),
            egui::FontId::monospace(10.0),
            DARK.text_muted,
        );
        painter.text(
            egui::pos2(x, plot_rect.bottom() + 11.0),
            egui::Align2::CENTER_CENTER,
            format!("{}%", (frac * 100.0) as u32),
            egui::FontId::monospace(10.0),
            DARK.text_muted,
        );
    }

    // Subtle reference diagonal (y = x)
    painter.line_segment(
        [plot_rect.left_bottom(), plot_rect.right_top()],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 130, 145, 70)),
    );

    // Sample curve across 128 points for translucent fill + glowing stroke
    let samples = 128usize;
    let mut curve_pts = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let x = i as f32 / samples as f32;
        let y = curve.evaluate_normalized(x);
        curve_pts.push(curve_to_screen((x, y), plot_rect));
    }

    let fill_color = Color32::from_rgba_unmultiplied(56, 182, 255, 36);
    for win in curve_pts.windows(2) {
        let p0 = win[0];
        let p1 = win[1];
        let b0 = egui::pos2(p0.x, plot_rect.bottom());
        let b1 = egui::pos2(p1.x, plot_rect.bottom());
        painter.add(egui::Shape::convex_polygon(
            vec![b0, p0, p1, b1],
            fill_color,
            Stroke::NONE,
        ));
    }
    painter.add(egui::Shape::line(
        curve_pts,
        Stroke::new(2.5, DARK.tracking_up),
    ));

    // Control handles for point-based curves
    if let Some(points) = match &curve.kind {
        CurveKind::Segments { points }
        | CurveKind::Interpolate { points }
        | CurveKind::Stepped { points } => Some(points.as_slice()),
        _ => None,
    } {
        for (idx, &pt) in points.iter().enumerate() {
            let sp = curve_to_screen(pt, plot_rect);
            let is_dragged = state.dragged_point_idx == Some(idx);
            let ring_color = if is_dragged {
                DARK.accent
            } else {
                DARK.selected
            };
            painter.circle_filled(sp, if is_dragged { 7.5 } else { 6.0 }, DARK.bg_window);
            painter.circle_stroke(
                sp,
                if is_dragged { 7.5 } else { 6.0 },
                Stroke::new(2.0, ring_color),
            );
            painter.circle_filled(sp, 2.5, ring_color);
        }
    }

    // Live crosshair from hovered pointer or selected channel intensity
    let probe_x = resp
        .hover_pos()
        .filter(|p| plot_rect.contains(*p))
        .map(|p| screen_to_curve(p, plot_rect).0)
        .or(live_probe);

    if let Some(px) = probe_x {
        let py = curve.evaluate_normalized(px);
        let sp = curve_to_screen((px, py), plot_rect);
        let guide_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 209, 102, 130));
        painter.line_segment(
            [
                egui::pos2(sp.x, plot_rect.top()),
                egui::pos2(sp.x, plot_rect.bottom()),
            ],
            guide_stroke,
        );
        painter.line_segment(
            [
                egui::pos2(plot_rect.left(), sp.y),
                egui::pos2(plot_rect.right(), sp.y),
            ],
            guide_stroke,
        );
        painter.circle_filled(sp, 4.0, DARK.selected);

        let in_dmx = (px * 255.0).round() as u8;
        let out_dmx = (py * 255.0).round() as u8;
        let badge = format!(
            "In {:.0}% ({in_dmx}) -> Out {:.0}% ({out_dmx})",
            px * 100.0,
            py * 100.0
        );
        egui::Frame::new()
            .fill(DARK.bg_card)
            .corner_radius(3)
            .inner_margin(Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(badge)
                        .monospace()
                        .small()
                        .color(DARK.selected),
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_screen_roundtrip_and_point_editing() {
        let rect = Rect::from_min_size(egui::pos2(10.0, 20.0), Vec2::new(200.0, 100.0));
        let sp = curve_to_screen((0.25, 0.75), rect);
        let (x, y) = screen_to_curve(sp, rect);
        assert!((x - 0.25).abs() < 1e-4);
        assert!((y - 0.75).abs() < 1e-4);

        let mut ro = Curve::linear(0, "Linear", false);
        assert!(!add_control_point(&mut ro, (0.5, 0.5)));

        let mut custom = Curve {
            id: 2,
            name: "Custom".into(),
            editable: true,
            kind: CurveKind::Segments {
                points: vec![(0.0, 0.0), (1.0, 1.0)],
            },
        };
        assert!(!remove_control_point(&mut custom, 0));
        assert!(add_control_point(&mut custom, (0.4, 0.8)));
        assert!(remove_control_point(&mut custom, 1));

        let mut pts = vec![(0.0, 0.0), (0.3, 0.4), (0.7, 0.8), (1.0, 1.0)];
        let new_idx = move_control_point(&mut pts, 1, (0.85, 0.2));
        assert_eq!(new_idx, 2);
        assert_eq!(pts[2], (0.85, 0.2));

        assert!(matches!(
            build_curve_preset("S-Curve"),
            CurveKind::Interpolate { .. }
        ));
        assert!(matches!(
            build_curve_preset("Inverted"),
            CurveKind::Segments { .. }
        ));
    }
}
