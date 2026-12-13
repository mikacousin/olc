//! Screen-space hit-testing for fixtures, pipes, draperies, and focus points.

use super::*;

/// Point-to-segment distance in screen space.
pub(super) fn dist_point_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Hit-test explicit lighting pipes in screen space (supports any angle & Top/Front/Side).
pub(super) fn pick_explicit_pipe_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    pipes: &[viz_core::LightingPipe],
    proj: PlanProjection,
) -> Option<(usize, PipeDragHandle)> {
    for (idx, pipe) in pipes.iter().enumerate() {
        let p0 = camera.world_to_screen(proj.project(pipe.p0()), rect);
        let p1 = camera.world_to_screen(proj.project(pipe.p1()), rect);
        let seg_px = p0.distance(p1);
        if seg_px < 4.0 {
            if pos.distance(p0) <= 14.0 {
                return Some((idx, PipeDragHandle::Body));
            }
            continue;
        }
        if pos.distance(p0) <= 12.0 {
            return Some((idx, PipeDragHandle::LeftEnd));
        }
        if pos.distance(p1) <= 12.0 {
            return Some((idx, PipeDragHandle::RightEnd));
        }
        if dist_point_to_segment(pos, p0, p1) <= 11.0 {
            return Some((idx, PipeDragHandle::Body));
        }
    }
    None
}

/// Hit-test parametric draperies in screen space (supports Top/Front/Side).
pub(super) fn dist_point_to_seg_px(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

pub(super) fn pick_focus_point_at(
    cursor: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    focus_points: &[viz_core::FocusPoint],
    proj: PlanProjection,
    max_px: f32,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (idx, fp) in focus_points.iter().enumerate() {
        let sp = camera.world_to_screen(proj.project(fp.pos()), rect);
        let d = (sp - cursor).length();
        if d <= max_px && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((idx, d));
        }
    }
    best.map(|(idx, _)| idx)
}

pub(super) fn pick_drapery_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    draperies: &[viz_core::Drapery],
    proj: PlanProjection,
) -> Option<(usize, PipeDragHandle)> {
    for (idx, d) in draperies.iter().enumerate() {
        match proj {
            PlanProjection::Top => {
                let p0 = camera.world_to_screen([d.x1, d.y1], rect);
                let p1 = camera.world_to_screen([d.x2, d.y2], rect);
                if p0.distance(p1) < 4.0 {
                    if pos.distance(p0) <= 14.0 {
                        return Some((idx, PipeDragHandle::Body));
                    }
                    continue;
                }
                if pos.distance(p0) <= 12.0 {
                    return Some((idx, PipeDragHandle::LeftEnd));
                }
                if pos.distance(p1) <= 12.0 {
                    return Some((idx, PipeDragHandle::RightEnd));
                }
                if dist_point_to_segment(pos, p0, p1) <= 12.0 {
                    return Some((idx, PipeDragHandle::Body));
                }
            }
            PlanProjection::Front | PlanProjection::Side => {
                let z_bot = d.z_bottom();
                let z_top = d.z_top;
                let a = camera.world_to_screen(proj.project([d.x1, d.y1, z_bot]), rect);
                let b = camera.world_to_screen(proj.project([d.x2, d.y2, z_top]), rect);
                let r = egui::Rect::from_two_pos(a, b).expand(6.0);
                if r.contains(pos) {
                    return Some((idx, PipeDragHandle::Body));
                }
            }
        }
    }
    None
}


pub(super) fn pick_fixture_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    fixtures: &[Fixture],
    proj: PlanProjection,
    max_dist_px: f32,
) -> Option<(String, [f32; 3])> {
    let mut best: Option<(String, [f32; 3], f32)> = None;
    for f in fixtures {
        let p3 = [f.position.x, f.position.y, f.position.z];
        let sp = camera.world_to_screen(proj.project(p3), rect);
        let d = sp.distance(pos);
        if d < max_dist_px && best.as_ref().is_none_or(|(_, _, bd)| d < *bd) {
            best = Some((f.id.clone(), p3, d));
        }
    }
    best.map(|(id, p, _)| (id, p))
}
