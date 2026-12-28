//! 2D plan geometry, projections, snapping, alignment, and pipe clustering.

use super::*;

pub(super) fn extract_all_scenery_edges(scenery: &[SceneryMesh]) -> LayeredSceneryEdges {
    let mut by_layer: BTreeMap<String, Vec<Edge3D>> = BTreeMap::new();
    for mesh in scenery {
        let edges = mesh.feature_edges(0.94);
        if !edges.is_empty() {
            by_layer
                .entry(mesh.effective_layer().to_string())
                .or_default()
                .extend(edges);
        }
    }
    by_layer.into_iter().collect()
}

pub(super) fn project_scenery_edges_2d(
    edges_by_layer: &[(String, Vec<Edge3D>)],
    proj: PlanProjection,
    base_color: egui::Color32,
    patch: &Patch,
    active_layer: &str,
    layer_options: viz_core::LayerOptions,
) -> Vec<viz_render::PlanLineVertex> {
    let total_edges: usize = edges_by_layer.iter().map(|(_, e)| e.len()).sum();
    let mut sverts = Vec::with_capacity(total_edges * 2);
    for (layer_id, edges) in edges_by_layer {
        let st = patch.resolve_layer(layer_id, active_layer, layer_options);
        if !st.visible {
            continue;
        }
        // `scenery_st.alpha` is applied uniformly on `PlanLinesScene`; only bake the
        // per-layer alpha for non-default scenery layers to avoid double-dimming.
        let layer_alpha = if layer_id == viz_core::LAYER_SCENERY {
            1.0
        } else {
            st.alpha
        };
        let rgba = base_color.gamma_multiply(layer_alpha).to_array();
        for &(a, b) in edges {
            let pa = proj.project(a);
            let pb = proj.project(b);
            if (pa[0] - pb[0]).hypot(pa[1] - pb[1]) < 1e-4 {
                continue;
            }
            sverts.push(viz_render::PlanLineVertex::from_rgba_u8(pa, rgba));
            sverts.push(viz_render::PlanLineVertex::from_rgba_u8(pb, rgba));
        }
    }
    sverts
}

/// Compute `(p0, p1)` for a fixed-length horizontal pipe centered on `world_pos` at `angle_deg`.
/// `0°` = left-to-right (X+), `90°` = front-to-back (Y+).
pub fn compute_pipe_fixed(
    world_pos: [f32; 3],
    length: f32,
    angle_deg: f32,
) -> ([f32; 3], [f32; 3]) {
    let half = (length.clamp(0.5, 60.0) * 0.5).max(0.25);
    let rad = angle_deg.to_radians();
    let dx = half * rad.cos();
    let dy = half * rad.sin();
    let z = world_pos[2].max(0.0);
    (
        [world_pos[0] - dx, world_pos[1] - dy, z],
        [world_pos[0] + dx, world_pos[1] + dy, z],
    )
}

/// Snap a 2D vector `(dx, dy)` to the nearest 45° increment (`0°, 45°, 90°, ...`).
pub fn snap_angle_45(dx: f32, dy: f32) -> (f32, f32) {
    let len = dx.hypot(dy);
    if len < 1e-5 {
        return (0.0, 0.0);
    }
    let step = std::f32::consts::FRAC_PI_4;
    let snapped_ang = (dy.atan2(dx) / step).round() * step;
    (len * snapped_ang.cos(), len * snapped_ang.sin())
}

/// Compute `(p0, p1)` for a 2-click pipe between `anchor` and `cursor_world`.
/// When `constrain_45` is true, snaps XY angle to 45° increments (0° cour-jardin, 90° face-lointain, 45°).
pub fn compute_pipe_span(
    anchor: [f32; 3],
    cursor_world: [f32; 3],
    constrain_45: bool,
) -> ([f32; 3], [f32; 3]) {
    let p0 = [anchor[0], anchor[1], anchor[2].max(0.0)];
    let mut dx = cursor_world[0] - p0[0];
    let mut dy = cursor_world[1] - p0[1];
    let dz = cursor_world[2].max(0.0) - p0[2];
    if constrain_45 {
        (dx, dy) = snap_angle_45(dx, dy);
    }
    let len3 = (dx * dx + dy * dy + dz * dz).sqrt();
    if len3 < 0.5 {
        return ([p0[0] - 0.25, p0[1], p0[2]], [p0[0] + 0.25, p0[1], p0[2]]);
    }
    (p0, [p0[0] + dx, p0[1] + dy, (p0[2] + dz).max(0.0)])
}

/// Snap a single world coordinate (meters) to the configured grid increment.
pub fn snap_coord(v: f32, step: SnapStep) -> f32 {
    match step.step_m() {
        Some(s) if s > 0.0 => (v / s).round() * s,
        _ => v,
    }
}

/// Snap a 2D world point unless `alt_held` temporarily bypasses snapping.
pub fn snap_world_point(pt: [f32; 2], step: SnapStep, alt_held: bool) -> [f32; 2] {
    snap_world_point_with_origin(pt, [0.0, 0.0], step, alt_held)
}

/// Project a 2D stage `user_origin` `[ox, oy]` into the active 2D plan axes `[u0, v0]`.
/// Z remains absolute (`0.0`) in Front and Side views.
#[inline]
pub fn proj_user_origin(proj: PlanProjection, user_origin: [f32; 2]) -> [f32; 2] {
    match proj {
        PlanProjection::Top => user_origin,
        PlanProjection::Front => [user_origin[0], 0.0],
        PlanProjection::Side => [user_origin[1], 0.0],
    }
}

/// Snap a 2D world point to the metric grid anchored at `origin` (unless `alt_held`).
pub fn snap_world_point_with_origin(
    pt: [f32; 2],
    origin: [f32; 2],
    step: SnapStep,
    alt_held: bool,
) -> [f32; 2] {
    if alt_held {
        pt
    } else {
        [
            origin[0] + snap_coord(pt[0] - origin[0], step),
            origin[1] + snap_coord(pt[1] - origin[1], step),
        ]
    }
}

/// Snap an underlay drag anchor point against world axes (`X=0`, `Y=0`), stage edges,
/// and the active metric grid. Returns `(snapped_point, snapped_x_guide, snapped_y_guide)`.
pub fn snap_underlay_anchor(
    target: [f32; 2],
    stage: &Stage,
    step: SnapStep,
    pixels_per_meter: f32,
    alt_held: bool,
) -> ([f32; 2], Option<f32>, Option<f32>) {
    if alt_held {
        return (target, None, None);
    }
    let tol_m = 12.0 / pixels_per_meter.max(1.0);
    let mut x_guides = vec![0.0f32];
    let mut y_guides = vec![0.0f32];
    if stage.enabled {
        let hw = stage.width * 0.5;
        let hd = stage.depth * 0.5;
        x_guides.push(-hw);
        x_guides.push(hw);
        y_guides.push(-hd);
        y_guides.push(hd);
    }

    let best_x = x_guides
        .into_iter()
        .map(|g| (g, (target[0] - g).abs()))
        .filter(|&(_, d)| d <= tol_m)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(g, _)| g);
    let best_y = y_guides
        .into_iter()
        .map(|g| (g, (target[1] - g).abs()))
        .filter(|&(_, d)| d <= tol_m)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(g, _)| g);

    let sx = best_x.unwrap_or_else(|| snap_coord(target[0], step));
    let sy = best_y.unwrap_or_else(|| snap_coord(target[1], step));
    ([sx, sy], best_x, best_y)
}

/// Align all selected fixtures to the first selected fixture's coordinate on `axis`.
pub fn align_positions(items: &[(String, [f32; 3])], axis: AlignAxis) -> Vec<(String, [f32; 3])> {
    if items.len() < 2 {
        return Vec::new();
    }
    let idx = match axis {
        AlignAxis::X => 0,
        AlignAxis::Y => 1,
        AlignAxis::Z => 2,
    };
    let target = items[0].1[idx];
    items
        .iter()
        .map(|(id, p)| {
            let mut next = *p;
            next[idx] = target;
            (id.clone(), next)
        })
        .collect()
}

/// Uniformly distribute 3+ fixtures along `axis` between their min and max endpoints.
pub fn distribute_positions(
    items: &[(String, [f32; 3])],
    axis: DistributeAxis,
) -> Vec<(String, [f32; 3])> {
    if items.len() < 3 {
        return Vec::new();
    }
    let idx = match axis {
        DistributeAxis::X => 0,
        DistributeAxis::Y => 1,
    };
    let mut sorted: Vec<(String, [f32; 3])> = items.to_vec();
    sorted.sort_by(|a, b| a.1[idx].total_cmp(&b.1[idx]));
    let start = sorted[0].1[idx];
    let end = sorted[sorted.len() - 1].1[idx];
    let n = (sorted.len() - 1) as f32;
    for (i, (_, p)) in sorted.iter_mut().enumerate() {
        p[idx] = start + (end - start) * (i as f32 / n);
    }
    sorted
}

/// Mirror a fixture's 3D position, focus point, Euler orientation, and lamp rotation across `X = 0`.
pub fn mirror_x_transform(
    pos: [f32; 3],
    focus: [f32; 3],
    ori: [f32; 3],
    beam_rot: f32,
) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
    (
        [-pos[0], pos[1], pos[2]],
        [-focus[0], focus[1], focus[2]],
        [-ori[0], ori[1], -ori[2]],
        -beam_rot,
    )
}

/// Sort fixture IDs according to the chosen Spotlight auto-numbering sweep direction.
pub fn sort_for_numbering(items: &[(String, [f32; 3])], order: AutoNumberOrder) -> Vec<String> {
    let mut list = items.to_vec();
    match order {
        AutoNumberOrder::SelectionOrder => {}
        AutoNumberOrder::LeftToRight => {
            list.sort_by(|a, b| {
                a.1[0]
                    .total_cmp(&b.1[0])
                    .then_with(|| a.1[1].total_cmp(&b.1[1]))
            });
        }
        AutoNumberOrder::RightToLeft => {
            list.sort_by(|a, b| {
                b.1[0]
                    .total_cmp(&a.1[0])
                    .then_with(|| a.1[1].total_cmp(&b.1[1]))
            });
        }
        AutoNumberOrder::FrontToBack => {
            list.sort_by(|a, b| {
                a.1[1]
                    .total_cmp(&b.1[1])
                    .then_with(|| a.1[0].total_cmp(&b.1[0]))
            });
        }
    }
    list.into_iter().map(|(id, _)| id).collect()
}

/// Collect all fixture IDs whose projected 2D center falls inside `marquee_rect`.
pub fn pick_fixtures_in_rect(
    marquee_rect: egui::Rect,
    camera: &PlanCamera,
    canvas_rect: egui::Rect,
    fixtures: &[Fixture],
    proj: PlanProjection,
) -> Vec<String> {
    let mut out = Vec::new();
    for f in fixtures {
        let sp = camera.world_to_screen(
            proj.project([f.position.x, f.position.y, f.position.z]),
            canvas_rect,
        );
        if marquee_rect.contains(sp) {
            out.push(f.id.clone());
        }
    }
    out
}

/// Softly align a dragged fixture's projected `(u, v)` to stage axes or other fixtures.
pub fn find_alignment_guides(
    moving_id: &str,
    pt: [f32; 2],
    fixtures: &[Fixture],
    proj: PlanProjection,
    tolerance_m: f32,
) -> ([f32; 2], Option<f32>, Option<f32>) {
    let mut best_u: Option<(f32, f32)> = None;
    let mut best_v: Option<(f32, f32)> = None;

    let mut check_u = |cand: f32| {
        let d = (pt[0] - cand).abs();
        if d <= tolerance_m && best_u.is_none_or(|(_, bd)| d < bd) {
            best_u = Some((cand, d));
        }
    };
    let mut check_v = |cand: f32| {
        let d = (pt[1] - cand).abs();
        if d <= tolerance_m && best_v.is_none_or(|(_, bd)| d < bd) {
            best_v = Some((cand, d));
        }
    };

    check_u(0.0);
    check_v(0.0);
    for f in fixtures {
        if !moving_id.is_empty() && f.id == moving_id {
            continue;
        }
        let uv = proj.project([f.position.x, f.position.y, f.position.z]);
        check_u(uv[0]);
        check_v(uv[1]);
    }

    let gu = best_u.map(|(v, _)| v);
    let gv = best_v.map(|(v, _)| v);
    ([gu.unwrap_or(pt[0]), gv.unwrap_or(pt[1])], gu, gv)
}

/// Auto-detected horizontal hanging pipe / truss inferred from fixture positions.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedPipe {
    pub y: f32,
    pub z: f32,
    pub x_min: f32,
    pub x_max: f32,
    pub count: usize,
}

/// Cluster elevated fixtures (`z > 1.0 m`) sharing the same Y (±0.15 m) and Z (±0.25 m)
/// into horizontal lighting pipes for Vectorworks-style drafting lines.
pub fn detect_lighting_pipes(fixtures: &[Fixture]) -> Vec<DetectedPipe> {
    struct Cluster {
        sum_y: f32,
        sum_z: f32,
        x_min: f32,
        x_max: f32,
        count: usize,
    }

    let mut clusters: Vec<Cluster> = Vec::new();
    for f in fixtures {
        if f.position.z <= 1.0 {
            continue;
        }
        let mut matched = false;
        for c in &mut clusters {
            let avg_y = c.sum_y / c.count as f32;
            let avg_z = c.sum_z / c.count as f32;
            if (f.position.y - avg_y).abs() <= 0.15 && (f.position.z - avg_z).abs() <= 0.25 {
                c.sum_y += f.position.y;
                c.sum_z += f.position.z;
                c.x_min = c.x_min.min(f.position.x);
                c.x_max = c.x_max.max(f.position.x);
                c.count += 1;
                matched = true;
                break;
            }
        }
        if !matched {
            clusters.push(Cluster {
                sum_y: f.position.y,
                sum_z: f.position.z,
                x_min: f.position.x,
                x_max: f.position.x,
                count: 1,
            });
        }
    }

    let mut pipes: Vec<DetectedPipe> = clusters
        .into_iter()
        .filter(|c| c.count >= 2 && (c.x_max - c.x_min) >= 0.2)
        .map(|c| DetectedPipe {
            y: c.sum_y / c.count as f32,
            z: c.sum_z / c.count as f32,
            x_min: c.x_min - 0.45,
            x_max: c.x_max + 0.45,
            count: c.count,
        })
        .collect();
    pipes.sort_by(|a, b| a.y.total_cmp(&b.y));
    pipes
}

/// Return auto-detected pipes not already covered by an explicit `patch.pipes` entry.
/// Fixtures attached to any explicit rigging element (pipe, truss, cerce, ladder, boom)
/// are excluded before clustering so they never generate phantom horizontal pipes.
pub fn uncovered_auto_pipes(patch: &Patch) -> Vec<DetectedPipe> {
    let free_fixtures: Vec<Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| {
            if !f.placed {
                return false;
            }
            let pos = [f.position.x, f.position.y, f.position.z];
            !patch
                .pipes
                .iter()
                .any(|p| p.contains_fixture(pos, 0.35, 0.50))
        })
        .cloned()
        .collect();
    detect_lighting_pipes(&free_fixtures)
}

/// Return the IDs of fixtures hanging on the given auto-detected pipe.
pub fn fixtures_on_detected_pipe(patch: &Patch, pipe: &DetectedPipe) -> Vec<String> {
    patch
        .fixtures
        .iter()
        .filter(|f| {
            f.placed
                && f.position.z > 1.0
                && (f.position.y - pipe.y).abs() <= 0.25
                && (f.position.z - pipe.z).abs() <= 0.35
                && f.position.x >= pipe.x_min - 0.1
                && f.position.x <= pipe.x_max + 0.1
        })
        .map(|f| f.id.clone())
        .collect()
}

/// Merge explicit `patch.pipes` with auto-detected pipes (skipping auto pipes already covered
/// by an explicit pipe) so 3D rendering shows tubes for all overhead rigging positions.
pub fn all_3d_pipes(patch: &Patch) -> Vec<viz_core::LightingPipe> {
    let mut out: Vec<viz_core::LightingPipe> = patch.pipes.clone();
    for dp in uncovered_auto_pipes(patch) {
        out.push(viz_core::LightingPipe {
            uid: String::new(),
            name: String::new(),
            x_min: dp.x_min,
            x_max: dp.x_max,
            y: dp.y,
            z: dp.z,
            y2: None,
            z2: None,
            diameter: 0.05,
            layer: String::new(),
            ..Default::default()
        });
    }
    out
}

/// Snap a 2D Top-view point `[x, y]` onto the nearest explicit lighting pipe within `tol_m`.
/// Returns `(pipe_idx, snapped_xy, z_at_t)`.
pub fn snap_to_explicit_pipe(
    pt: [f32; 2],
    pipes: &[viz_core::LightingPipe],
    tol_m: f32,
) -> Option<(usize, [f32; 2], f32)> {
    let mut best: Option<(usize, [f32; 2], f32, f32)> = None;
    let mut consider = |idx: usize, closest: [f32; 2], z: f32, dist: f32| {
        if dist <= tol_m && best.is_none_or(|b| dist < b.3) {
            best = Some((idx, closest, z, dist));
        }
    };
    for (idx, pipe) in pipes.iter().enumerate() {
        match pipe.kind {
            viz_core::PipeKind::CurvedPipe | viz_core::PipeKind::CurvedTruss => {
                let c = pipe.arc_center();
                let dx = pt[0] - c[0];
                let dy = pt[1] - c[1];
                let ang_deg = dy.atan2(dx).to_degrees();
                // Clamp angle to [arc_start_deg, arc_start_deg + arc_sweep_deg]
                let sw = pipe.arc_sweep_deg;
                let a0 = pipe.arc_start_deg;
                let mut rel = (ang_deg - a0).rem_euclid(360.0);
                let clamped_deg = if sw.abs() >= 359.5 {
                    ang_deg
                } else if sw >= 0.0 {
                    if rel <= sw {
                        a0 + rel
                    } else if rel - sw < 360.0 - rel {
                        a0 + sw
                    } else {
                        a0
                    }
                } else {
                    rel -= 360.0;
                    if rel >= sw {
                        a0 + rel
                    } else if (sw - rel).abs() < rel.abs() {
                        a0 + sw
                    } else {
                        a0
                    }
                };
                let rad = clamped_deg.to_radians();
                let radii: Vec<f32> = if pipe.kind == viz_core::PipeKind::CurvedTruss {
                    let hw = pipe.truss_width * 0.5;
                    vec![
                        pipe.arc_radius,
                        (pipe.arc_radius - hw).max(0.1),
                        pipe.arc_radius + hw,
                    ]
                } else {
                    vec![pipe.arc_radius]
                };
                for r in radii {
                    let closest = [c[0] + r * rad.cos(), c[1] + r * rad.sin()];
                    let dist = (pt[0] - closest[0]).hypot(pt[1] - closest[1]);
                    consider(idx, closest, c[2], dist);
                }
            }
            viz_core::PipeKind::Ladder | viz_core::PipeKind::Boom => {
                let c = if pipe.kind == viz_core::PipeKind::Boom {
                    [pipe.x_min, pipe.y]
                } else {
                    let p0 = pipe.p0();
                    let p1 = pipe.p1();
                    [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])]
                };
                let dist = (pt[0] - c[0]).hypot(pt[1] - c[1]);
                let z = pipe
                    .ladder_rung_z_levels()
                    .last()
                    .copied()
                    .unwrap_or(pipe.z);
                consider(idx, c, z, dist);
            }
            viz_core::PipeKind::TrussBox
            | viz_core::PipeKind::TrussTri
            | viz_core::PipeKind::TrussFlat => {
                let (closest, z, dist, _) = pipe.project_point_2d(pt);
                consider(idx, closest, z, dist);
                let p0 = pipe.p0();
                let p1 = pipe.p1();
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let len = dx.hypot(dy);
                if len > 1e-4 {
                    let nx = -dy / len;
                    let ny = dx / len;
                    let hw = pipe.truss_width * 0.5;
                    for sign in [-1.0_f32, 1.0] {
                        let off_pt = [pt[0] - nx * hw * sign, pt[1] - ny * hw * sign];
                        let (cl, cz, cd, _) = pipe.project_point_2d(off_pt);
                        consider(
                            idx,
                            [cl[0] + nx * hw * sign, cl[1] + ny * hw * sign],
                            cz,
                            cd,
                        );
                    }
                }
            }
            viz_core::PipeKind::Pipe => {
                let (closest, z, dist, _) = pipe.project_point_2d(pt);
                consider(idx, closest, z, dist);
            }
        }
    }
    best.map(|(idx, xy, z, _)| (idx, xy, z))
}

/// Evenly distribute `count` 3D positions from `start` to `end` (inclusive).
pub fn distribute_line_positions(start: [f32; 3], end: [f32; 3], count: usize) -> Vec<[f32; 3]> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![start];
    }
    let denom = (count - 1) as f32;
    (0..count)
        .map(|i| {
            let t = i as f32 / denom;
            [
                start[0] + (end[0] - start[0]) * t,
                start[1] + (end[1] - start[1]) * t,
                start[2] + (end[2] - start[2]) * t,
            ]
        })
        .collect()
}

/// Snap a 2D Top-view point `[x, y]` onto the nearest detected lighting pipe within `tol_m`.
/// Returns `(pipe_idx, pipe_y, pipe_z)` when within tolerance and within the pipe's X span (+0.8 m margin).
pub fn snap_to_detected_pipe(
    pt: [f32; 2],
    pipes: &[DetectedPipe],
    tol_m: f32,
) -> Option<(usize, f32, f32)> {
    let mut best: Option<(usize, f32, f32, f32)> = None;
    for (idx, pipe) in pipes.iter().enumerate() {
        if pt[0] < pipe.x_min - 0.8 || pt[0] > pipe.x_max + 0.8 {
            continue;
        }
        let dy = (pt[1] - pipe.y).abs();
        if dy <= tol_m && best.is_none_or(|b| dy < b.3) {
            best = Some((idx, pipe.y, pipe.z, dy));
        }
    }
    best.map(|(idx, y, z, _)| (idx, y, z))
}

/// Compute focus targets for one or more selected fixtures according to `FocusMode`.
///
/// - `Point`: all fixtures converge on `target_a`.
/// - `Parallel`: preserves each fixture's XY offset from the group centroid while aiming at `target_a`.
/// - `Spread`: sorts selected fixtures along the `target_a -> target_b` direction (to prevent beam
///   crossing) and distributes their focus points evenly from `target_a` to `target_b`.
pub fn compute_multi_focus_targets(
    selected: &[(String, [f32; 3])],
    mode: FocusMode,
    target_a: [f32; 3],
    target_b: Option<[f32; 3]>,
) -> Vec<(String, [f32; 3])> {
    if selected.is_empty() {
        return Vec::new();
    }
    match mode {
        FocusMode::Point => selected
            .iter()
            .map(|(id, _)| (id.clone(), target_a))
            .collect(),
        FocusMode::Parallel => {
            let n = selected.len() as f32;
            let cx = selected.iter().map(|(_, p)| p[0]).sum::<f32>() / n;
            let cy = selected.iter().map(|(_, p)| p[1]).sum::<f32>() / n;
            let dx = target_a[0] - cx;
            let dy = target_a[1] - cy;
            selected
                .iter()
                .map(|(id, p)| (id.clone(), [p[0] + dx, p[1] + dy, target_a[2]]))
                .collect()
        }
        FocusMode::Spread => {
            let end = target_b.unwrap_or(target_a);
            let vx = end[0] - target_a[0];
            let vy = end[1] - target_a[1];
            let (dir_x, dir_y) = if vx.hypot(vy) > 1e-3 {
                (vx, vy)
            } else {
                (1.0, 0.0)
            };
            let mut ordered: Vec<(String, [f32; 3])> = selected.to_vec();
            ordered.sort_by(|(_, a), (_, b)| {
                let pa = a[0] * dir_x + a[1] * dir_y;
                let pb = b[0] * dir_x + b[1] * dir_y;
                pa.total_cmp(&pb)
            });
            let pts = distribute_line_positions(target_a, end, ordered.len());
            ordered
                .into_iter()
                .zip(pts)
                .map(|((id, _), tgt)| (id, tgt))
                .collect()
        }
    }
}

/// Aggregated row in the Instrument Summary legend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentSummaryRow {
    pub shape: FixtureShape,
    pub name: String,
    pub footprint: Option<u16>,
    pub gdtf: Option<String>,
    pub count: usize,
}

/// Group patch fixtures into an Instrument Summary table sorted by name.
pub fn build_instrument_summary(fixtures: &[Fixture]) -> Vec<InstrumentSummaryRow> {
    struct Acc {
        shape: FixtureShape,
        footprint: Option<u16>,
        gdtf: Option<String>,
        count: usize,
    }
    let mut grouped: BTreeMap<(String, u16), Acc> = BTreeMap::new();
    for f in fixtures {
        let label = if f.name.trim().is_empty() {
            format!("{:?}", f.fixture_type)
        } else {
            f.name.trim().to_string()
        };
        let fp_key = f.footprint.unwrap_or(0);
        let entry = grouped.entry((label, fp_key)).or_insert(Acc {
            shape: f.shape(),
            footprint: f.footprint,
            gdtf: f.gdtf.clone(),
            count: 0,
        });
        if entry.gdtf.is_none() && f.gdtf.is_some() {
            entry.gdtf.clone_from(&f.gdtf);
        }
        entry.count += 1;
    }
    grouped
        .into_iter()
        .map(|((name, _), acc)| InstrumentSummaryRow {
            shape: acc.shape,
            name,
            footprint: acc.footprint,
            gdtf: acc.gdtf,
            count: acc.count,
        })
        .collect()
}
