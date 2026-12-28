//! CAD rulers, page frame computation, and live cursor HUD.

use super::*;

pub(super) const RULER_TOP_H: f32 = 22.0;
pub(super) const RULER_LEFT_W: f32 = 28.0;

/// Choose a clean meter tick interval for CAD rulers based on current zoom (`pixels_per_meter`).
pub fn ruler_step_meters(ppm: f32) -> f32 {
    let target_m = 64.0 / ppm.max(1.0);
    for &step in &[0.25f32, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0] {
        if step >= target_m {
            return step;
        }
    }
    20.0
}

/// Approximate architectural scale denominator (`1:N`) for display in the CAD status bar.
pub fn approx_scale_denominator(ppm: f32) -> u32 {
    // At 96 DPI, 1 real meter = 3779.5 px -> scale = 3779.5 / ppm
    let raw = (3779.5 / ppm.max(1.0)).round() as u32;
    let standards = [10u32, 20, 25, 33, 50, 75, 100, 125, 150, 200, 250, 300, 500];
    standards
        .iter()
        .copied()
        .min_by_key(|&s| s.abs_diff(raw))
        .unwrap_or(raw.max(1))
}

pub(super) struct RulerView<'a> {
    pub outer_rect: egui::Rect,
    pub canvas_rect: egui::Rect,
    pub camera: &'a PlanCamera,
    pub proj: PlanProjection,
    pub user_origin: [f32; 2],
    pub hover_world: Option<[f32; 2]>,
}

pub(super) fn draw_plan_rulers(painter: &egui::Painter, view: &RulerView<'_>, pal: &PlanPalette) {
    let RulerView {
        outer_rect,
        canvas_rect,
        camera,
        proj,
        user_origin,
        hover_world,
    } = *view;
    let top_rect = egui::Rect::from_min_max(
        egui::pos2(canvas_rect.left(), outer_rect.top()),
        egui::pos2(outer_rect.right(), canvas_rect.top()),
    );
    let left_rect = egui::Rect::from_min_max(
        egui::pos2(outer_rect.left(), canvas_rect.top()),
        egui::pos2(canvas_rect.left(), outer_rect.bottom()),
    );
    let corner_rect = egui::Rect::from_min_max(outer_rect.min, canvas_rect.min);

    let bg = pal.badge_bg;
    let border = egui::Stroke::new(1.0, pal.grid_minor);
    let tick_stroke = egui::Stroke::new(1.0, pal.text_muted);
    let sub_stroke = egui::Stroke::new(0.8, pal.grid_minor);
    let cyan = egui::Color32::from_rgb(50, 145, 165);
    let [u_orig, v_orig] = super::geometry::proj_user_origin(proj, user_origin);
    let custom_origin = u_orig.abs() > 1e-4 || v_orig.abs() > 1e-4;

    painter.rect_filled(top_rect, 0.0, bg);
    painter.rect_filled(left_rect, 0.0, bg);
    painter.rect_filled(corner_rect, 0.0, bg);

    let step = ruler_step_meters(camera.pixels_per_meter);
    let sub_step = step * 0.5;
    let w_tl = camera.screen_to_world(canvas_rect.left_top(), canvas_rect);
    let w_br = camera.screen_to_world(canvas_rect.right_bottom(), canvas_rect);

    // Top horizontal ruler (U axis, relative to User Origin u_orig)
    let top_p = painter.with_clip_rect(top_rect);
    let u_start = ((w_tl[0].min(w_br[0]) - u_orig) / sub_step).floor() as i32;
    let u_end = ((w_tl[0].max(w_br[0]) - u_orig) / sub_step).ceil() as i32;
    for k in u_start..=u_end {
        let u_rel = k as f32 * sub_step;
        let u_world = u_orig + u_rel;
        let sx = camera.world_to_screen([u_world, 0.0], canvas_rect).x;
        let is_major = k % 2 == 0;
        let is_zero = k == 0;
        let tick_h = if is_major { 8.0 } else { 4.5 };
        let st = if is_zero {
            egui::Stroke::new(1.4, pal.axis_x)
        } else if is_major {
            tick_stroke
        } else {
            sub_stroke
        };
        top_p.line_segment(
            [
                egui::pos2(sx, top_rect.bottom() - tick_h),
                egui::pos2(sx, top_rect.bottom()),
            ],
            st,
        );
        if is_major {
            let lbl = if (u_rel.fract()).abs() < 1e-3 {
                format!("{u_rel:.0}")
            } else {
                format!("{u_rel:.1}")
            };
            top_p.text(
                egui::pos2(sx + 2.0, top_rect.top() + 2.0),
                egui::Align2::LEFT_TOP,
                lbl,
                egui::FontId::monospace(8.5),
                if is_zero { pal.axis_x } else { pal.text_muted },
            );
        }
    }
    if let Some(hw) = hover_world {
        let sx = camera.world_to_screen([hw[0], 0.0], canvas_rect).x;
        top_p.line_segment(
            [
                egui::pos2(sx, top_rect.top()),
                egui::pos2(sx, top_rect.bottom()),
            ],
            egui::Stroke::new(1.5, cyan),
        );
    }

    // Left vertical ruler (V axis, relative to User Origin v_orig)
    let left_p = painter.with_clip_rect(left_rect);
    let v_start = ((w_tl[1].min(w_br[1]) - v_orig) / sub_step).floor() as i32;
    let v_end = ((w_tl[1].max(w_br[1]) - v_orig) / sub_step).ceil() as i32;
    for k in v_start..=v_end {
        let v_rel = k as f32 * sub_step;
        let v_world = v_orig + v_rel;
        let sy = camera.world_to_screen([0.0, v_world], canvas_rect).y;
        let is_major = k % 2 == 0;
        let is_zero = k == 0;
        let tick_w = if is_major { 7.0 } else { 4.0 };
        let st = if is_zero {
            egui::Stroke::new(1.4, pal.axis_y)
        } else if is_major {
            tick_stroke
        } else {
            sub_stroke
        };
        left_p.line_segment(
            [
                egui::pos2(left_rect.right() - tick_w, sy),
                egui::pos2(left_rect.right(), sy),
            ],
            st,
        );
        if is_major {
            let lbl = if (v_rel.fract()).abs() < 1e-3 {
                format!("{v_rel:.0}")
            } else {
                format!("{v_rel:.1}")
            };
            left_p.text(
                egui::pos2(left_rect.left() + 2.0, sy - 1.0),
                egui::Align2::LEFT_BOTTOM,
                lbl,
                egui::FontId::monospace(8.0),
                if is_zero { pal.axis_y } else { pal.text_muted },
            );
        }
    }
    if let Some(hw) = hover_world {
        let sy = camera.world_to_screen([0.0, hw[1]], canvas_rect).y;
        left_p.line_segment(
            [
                egui::pos2(left_rect.left(), sy),
                egui::pos2(left_rect.right(), sy),
            ],
            egui::Stroke::new(1.5, cyan),
        );
    }

    // Corner axis badge & ruler separator borders
    let axes_lbl = match proj {
        PlanProjection::Top => "X/Y",
        PlanProjection::Front => "X/Z",
        PlanProjection::Side => "Y/Z",
    };
    painter.text(
        corner_rect.center(),
        egui::Align2::CENTER_CENTER,
        axes_lbl,
        egui::FontId::monospace(8.5),
        if custom_origin { cyan } else { pal.text_muted },
    );
    painter.line_segment(
        [
            egui::pos2(outer_rect.left(), canvas_rect.top()),
            egui::pos2(outer_rect.right(), canvas_rect.top()),
        ],
        border,
    );
    painter.line_segment(
        [
            egui::pos2(canvas_rect.left(), outer_rect.top()),
            egui::pos2(canvas_rect.left(), outer_rect.bottom()),
        ],
        border,
    );
}

pub(super) fn paper_label(paper: Paper) -> &'static str {
    match paper {
        Paper::A4 => "A4",
        Paper::A3 => "A3",
        Paper::A2 => "A2",
        Paper::A1 => "A1",
        Paper::A0 => "A0",
    }
}

/// Compute the 2D export Page Boundary `(center_2d, [sheet_w_m, sheet_h_m], resolved_denom)`
/// matching `viz-export`'s landscape paper sheet and auto-scale rules.
pub fn compute_page_frame_meters(
    paper: Paper,
    scale_denom: Option<u32>,
    stage: &Stage,
    fixtures: &[Fixture],
    proj: PlanProjection,
) -> ([f32; 2], [f32; 2], u32) {
    let (w_mm, h_mm) = paper.size_mm();
    let (mut u_min, mut u_max, mut v_min, mut v_max) = match proj {
        PlanProjection::Top => (
            -stage.width * 0.5,
            stage.width * 0.5,
            -stage.depth * 0.5,
            stage.depth * 0.5,
        ),
        PlanProjection::Front => (-stage.width * 0.5, stage.width * 0.5, 0.0, 7.0),
        PlanProjection::Side => (-stage.depth * 0.5, stage.depth * 0.5, 0.0, 7.0),
    };
    for f in fixtures {
        let p = proj.project([f.position.x, f.position.y, f.position.z]);
        u_min = u_min.min(p[0] - 0.8);
        u_max = u_max.max(p[0] + 0.8);
        v_min = v_min.min(p[1] - 0.8);
        v_max = v_max.max(p[1] + 0.8);
    }
    let center = [(u_min + u_max) * 0.5, (v_min + v_max) * 0.5];
    let denom = match scale_denom {
        Some(d) => d.max(1),
        None => {
            let span_u = (u_max - u_min).max(2.0);
            let span_v = (v_max - v_min).max(2.0);
            let usable_w_mm = (w_mm - 24.0).max(50.0);
            let usable_h_mm = (h_mm - 38.0).max(50.0);
            let needed = (span_u * 1000.0 / usable_w_mm)
                .max(span_v * 1000.0 / usable_h_mm)
                .ceil() as u32;
            let standards = [25u32, 50, 75, 100, 125, 150, 200, 250, 500];
            standards
                .iter()
                .copied()
                .find(|&s| s >= needed)
                .unwrap_or(needed.max(50))
        }
    };
    let sheet_w_m = (w_mm / 1000.0) * denom as f32;
    let sheet_h_m = (h_mm / 1000.0) * denom as f32;
    (center, [sheet_w_m, sheet_h_m], denom)
}

/// Paint a crisp CAD Floating Data Bar (rounded badge with subtle border) near a cursor anchor.
pub(super) fn draw_cursor_hud(
    painter: &egui::Painter,
    anchor: egui::Pos2,
    text: String,
    accent: egui::Color32,
    pal: &PlanPalette,
) {
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(10.0), accent);
    let pad = egui::vec2(6.0, 3.0);
    let size = galley.size() + pad * 2.0;
    let rect = egui::Rect::from_min_size(egui::pos2(anchor.x, anchor.y - size.y), size);
    painter.rect_filled(rect, 3.0, pal.badge_bg.gamma_multiply(0.95));
    painter.rect_stroke(
        rect,
        3.0,
        egui::Stroke::new(1.0, accent.gamma_multiply(0.85)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, accent);
}
