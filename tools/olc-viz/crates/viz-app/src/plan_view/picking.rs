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
        if pipe.is_curved() {
            let pts: Vec<egui::Pos2> = pipe
                .sample_arc_points(24, 0.0)
                .iter()
                .map(|&p| camera.world_to_screen(proj.project(p), rect))
                .collect();
            let center_sp = camera.world_to_screen(proj.project(pipe.arc_center()), rect);
            if pos.distance(center_sp) <= 10.0 {
                return Some((idx, PipeDragHandle::Body));
            }
            for w in pts.windows(2) {
                if dist_point_to_segment(pos, w[0], w[1]) <= 12.0 {
                    return Some((idx, PipeDragHandle::Body));
                }
            }
            continue;
        }
        if pipe.is_vertical_rig() {
            let c = if pipe.kind == viz_core::PipeKind::Boom {
                [pipe.x_min, pipe.y, pipe.ladder_height * 0.5]
            } else {
                [
                    0.5 * (pipe.x_min + pipe.x_max),
                    pipe.y,
                    pipe.z - pipe.ladder_height * 0.5,
                ]
            };
            let sp = camera.world_to_screen(proj.project(c), rect);
            if pos.distance(sp) <= 14.0 {
                return Some((idx, PipeDragHandle::Body));
            }
            continue;
        }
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
        let tol = if pipe.is_truss() { 15.0 } else { 11.0 };
        if dist_point_to_segment(pos, p0, p1) <= tol {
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

pub(super) fn pick_scene_object_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    objects: &[&viz_core::SceneObject],
    scene_assets: &HashMap<String, viz_core::SceneAsset>,
    proj: PlanProjection,
) -> Option<String> {
    let mut best: Option<(String, f32)> = None;
    for obj in objects {
        let corners =
            crate::ui_views::scene_object_world_bbox_corners(obj, scene_assets.get(&obj.asset_id));
        let mut smin = egui::pos2(f32::INFINITY, f32::INFINITY);
        let mut smax = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for c in &corners {
            let sp = camera.world_to_screen(proj.project(*c), rect);
            smin.x = smin.x.min(sp.x);
            smin.y = smin.y.min(sp.y);
            smax.x = smax.x.max(sp.x);
            smax.y = smax.y.max(sp.y);
        }
        let r = egui::Rect::from_min_max(smin, smax).expand(5.0);
        if r.contains(pos) {
            let area = r.width() * r.height();
            if best.as_ref().is_none_or(|(_, ba)| area < *ba) {
                best = Some((obj.uid.clone(), area));
            }
        }
    }
    best.map(|(uid, _)| uid)
}

/// Screen-space distance (px) under which two fixtures count as equally close
/// to the cursor. Within that tolerance a selected fixture wins the pick.
const PICK_TIE_PX: f32 = 3.0;

pub(super) fn pick_fixture_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    fixtures: &[Fixture],
    proj: PlanProjection,
    max_dist_px: f32,
) -> Option<(String, [f32; 3])> {
    pick_fixture_at_preferring(pos, camera, rect, fixtures, proj, max_dist_px, &[])
}

/// Like [`pick_fixture_at`], but resolves ambiguity between overlapping fixtures.
///
/// Among the fixtures within `max_dist_px`, those no farther than `PICK_TIE_PX`
/// from the closest one are considered equally under the cursor. The pick then
/// prefers a fixture listed in `preferred` (the current selection), and finally
/// the last one in `fixtures`, which is drawn on top. A selected fixture that is
/// clearly farther than another one is not picked.
pub(super) fn pick_fixture_at_preferring(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    fixtures: &[Fixture],
    proj: PlanProjection,
    max_dist_px: f32,
    preferred: &[String],
) -> Option<(String, [f32; 3])> {
    let hits: Vec<(&Fixture, [f32; 3], f32)> = fixtures
        .iter()
        .filter_map(|f| {
            let p3 = [f.position.x, f.position.y, f.position.z];
            let d = camera.world_to_screen(proj.project(p3), rect).distance(pos);
            (d < max_dist_px).then_some((f, p3, d))
        })
        .collect();
    let nearest = hits
        .iter()
        .map(|(_, _, d)| *d)
        .fold(f32::INFINITY, f32::min);

    let mut best: Option<(&Fixture, [f32; 3], bool)> = None;
    for (f, p3, d) in &hits {
        if *d > nearest + PICK_TIE_PX {
            continue;
        }
        let is_preferred = preferred.iter().any(|id| id == &f.id);
        // Later fixtures replace earlier ones at equal rank (drawn on top).
        if best.is_none_or(|(_, _, best_pref)| is_preferred || !best_pref) {
            best = Some((f, *p3, is_preferred));
        }
    }
    best.map(|(f, p3, _)| (f.id.clone(), p3))
}
