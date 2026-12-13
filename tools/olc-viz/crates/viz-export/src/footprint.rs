//! Real-scale 2D technical footprints extracted from GDTF 3D models (`FixtureModel3D`).
//!
//! Computes convex-hull outer silhouettes (`Base + Yoke + Head`) and inner head/lens
//! contours in world meters for `Top`, `Front`, and `Side` orthographic projections.

use viz_core::{FixtureModel3D, PartRole, SvgPolyline2D};

use crate::PlanProjection;

/// Real-scale 2D footprint of a GDTF fixture in meters (local `+u` right, `+v` up).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFootprint2D {
    /// Outer convex hull of the full fixture body (`Base + Yoke + Head` or SVG bounds), in meters.
    pub outline: Vec<[f32; 2]>,
    /// Inner convex hull of the optical head / lens (`Head + Lens`), if distinct (Niveau 2).
    pub head_outline: Vec<[f32; 2]>,
    /// Official GDTF 1.2 `models/svg/` or vector `thumbnail.svg` polylines in meters (Niveau 1).
    pub svg_strokes: Vec<SvgPolyline2D>,
    /// Pre-decimated structural SVG polylines (<=180 segments) for fast, accurate thumbnails.
    pub thumb_strokes: Vec<SvgPolyline2D>,
    pub min_u: f32,
    pub max_u: f32,
    pub min_v: f32,
    pub max_v: f32,
}

impl ModelFootprint2D {
    /// Maximum half-extent in meters from the fixture origin (for label clearance).
    pub fn max_extent_m(&self) -> f32 {
        self.min_u
            .abs()
            .max(self.max_u.abs())
            .max(self.min_v.abs())
            .max(self.max_v.abs())
            .max(0.12)
    }
}

fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = a[0][r] * b[c][0]
                + a[1][r] * b[c][1]
                + a[2][r] * b[c][2]
                + a[3][r] * b[c][3];
        }
    }
    out
}

fn transform_pt(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Compute the counter-clockwise 2D convex hull of `points` using Andrew's monotone chain.
pub fn convex_hull_2d(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut pts: Vec<[f32; 2]> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    if pts.len() < 3 {
        return pts;
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
    if pts.len() < 3 {
        return pts;
    }

    let mut lower: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-6 {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-6 {
            upper.pop();
        }
        upper.push(p);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Build a compact structural subset (<=180 segments) of `svg_list` for fast,
/// accurate 2D thumbnails (keeps longest structural contours, drops sub-pixel hatches).
fn decimate_svg_strokes_for_thumb(
    svg_list: &[SvgPolyline2D],
    max_ext_m: f32,
) -> Vec<SvgPolyline2D> {
    const MAX_THUMB_SEGMENTS: usize = 180;
    let min_step = (max_ext_m * 0.035).max(0.008);
    let min_step_sq = min_step * min_step;
    let min_poly_len = max_ext_m * 0.05;

    let mut candidates: Vec<(f32, SvgPolyline2D)> = Vec::with_capacity(svg_list.len());
    for poly in svg_list {
        if poly.points.len() < 2 {
            continue;
        }
        let mut simp: Vec<[f32; 2]> = Vec::with_capacity(poly.points.len().min(32));
        simp.push(poly.points[0]);
        for &pt in &poly.points[1..poly.points.len() - 1] {
            let last = *simp.last().unwrap();
            let dx = pt[0] - last[0];
            let dy = pt[1] - last[1];
            if dx * dx + dy * dy >= min_step_sq {
                simp.push(pt);
            }
        }
        let end_pt = *poly.points.last().unwrap();
        let last = *simp.last().unwrap();
        if (end_pt[0] - last[0]).hypot(end_pt[1] - last[1]) >= min_step * 0.25 || simp.len() == 1 {
            simp.push(end_pt);
        }
        if simp.len() < 2 {
            continue;
        }
        let mut total_len: f32 = simp
            .windows(2)
            .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
            .sum();
        if poly.closed && simp.len() >= 3 {
            let a = simp[simp.len() - 1];
            let b = simp[0];
            total_len += (b[0] - a[0]).hypot(b[1] - a[1]);
        }
        if total_len < min_poly_len {
            continue;
        }
        candidates.push((
            total_len,
            SvgPolyline2D {
                points: simp,
                closed: poly.closed,
            },
        ));
    }

    if candidates.is_empty() && !svg_list.is_empty() {
        let mut fallback = Vec::new();
        let mut used = 0usize;
        for poly in svg_list {
            let segs = poly.points.len().saturating_sub(1) + usize::from(poly.closed);
            if segs == 0 {
                continue;
            }
            if used + segs > MAX_THUMB_SEGMENTS && !fallback.is_empty() {
                break;
            }
            used += segs;
            fallback.push(poly.clone());
        }
        return fallback;
    }

    let total_segs: usize = candidates
        .iter()
        .map(|(_, p)| p.points.len().saturating_sub(1) + usize::from(p.closed))
        .sum();
    if total_segs <= MAX_THUMB_SEGMENTS {
        return candidates.into_iter().map(|(_, p)| p).collect();
    }

    // Keep longest structural contours first (body, yoke, lens, barn doors) within budget
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = Vec::new();
    let mut used = 0usize;
    for (_, p) in candidates {
        let segs = p.points.len().saturating_sub(1) + usize::from(p.closed);
        if used + segs > MAX_THUMB_SEGMENTS && !out.is_empty() {
            continue;
        }
        used += segs;
        out.push(p);
        if used >= MAX_THUMB_SEGMENTS {
            break;
        }
    }
    out
}

/// Extract a real-scale 2D footprint (in meters) from a `FixtureModel3D` for `proj`.
///
/// Priority:
/// 1. Niveau 1: Official GDTF 1.2 `models/svg/` or vector `thumbnail.svg` (`model.svg_symbols`)
/// 2. Niveau 2: 2D convex-hull footprint projected from the 3D GDTF mesh (`model.parts`)
///
/// Returns `None` if neither is available.
pub fn compute_model_footprint(
    model: &FixtureModel3D,
    proj: PlanProjection,
) -> Option<ModelFootprint2D> {
    // Niveau 1: Prefer official 2D vector SVG symbol when present for this projection
    let svg_list = match proj {
        PlanProjection::Top => &model.svg_symbols.top,
        PlanProjection::Front => &model.svg_symbols.front,
        PlanProjection::Side => &model.svg_symbols.side,
    };
    if !svg_list.is_empty() {
        let mut all_pts: Vec<[f32; 2]> = Vec::new();
        for poly in svg_list {
            all_pts.extend_from_slice(&poly.points);
        }
        let outline = convex_hull_2d(&all_pts);
        if outline.len() >= 3 {
            let mut min_u = f32::INFINITY;
            let mut max_u = f32::NEG_INFINITY;
            let mut min_v = f32::INFINITY;
            let mut max_v = f32::NEG_INFINITY;
            for &[u, v] in &outline {
                min_u = min_u.min(u);
                max_u = max_u.max(u);
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
            if (max_u - min_u) >= 0.02 && (max_v - min_v) >= 0.02 {
                let max_ext = min_u
                    .abs()
                    .max(max_u.abs())
                    .max(min_v.abs())
                    .max(max_v.abs())
                    .max(0.12);
                let thumb_strokes = decimate_svg_strokes_for_thumb(svg_list, max_ext);
                return Some(ModelFootprint2D {
                    outline,
                    head_outline: Vec::new(),
                    svg_strokes: svg_list.clone(),
                    thumb_strokes,
                    min_u,
                    max_u,
                    min_v,
                    max_v,
                });
            }
        }
    }

    if model.parts.is_empty() || model.primitive_only {
        return None;
    }
    let head_root = mat4_mul(model.yoke_pivot, model.head_pivot);
    let mut all_pts: Vec<[f32; 2]> = Vec::new();
    let mut head_pts: Vec<[f32; 2]> = Vec::new();
    let mut has_base_or_yoke = false;

    for part in &model.parts {
        let part_m = match part.role {
            PartRole::Base => {
                has_base_or_yoke = true;
                part.local_matrix
            }
            PartRole::Yoke => {
                has_base_or_yoke = true;
                mat4_mul(model.yoke_pivot, part.local_matrix)
            }
            PartRole::Head | PartRole::Lens => mat4_mul(head_root, part.local_matrix),
        };
        for &v in &part.vertices {
            let p3 = transform_pt(&part_m, v);
            let uv = proj.project(p3);
            if uv[0].is_finite() && uv[1].is_finite() {
                all_pts.push(uv);
                if matches!(part.role, PartRole::Head | PartRole::Lens) {
                    head_pts.push(uv);
                }
            }
        }
    }

    let outline = convex_hull_2d(&all_pts);
    if outline.len() < 3 {
        return None;
    }
    let mut min_u = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &[u, v] in &outline {
        min_u = min_u.min(u);
        max_u = max_u.max(u);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    // Reject degenerate zero-area footprints
    if (max_u - min_u) < 0.02 || (max_v - min_v) < 0.02 {
        return None;
    }

    let head_outline = if has_base_or_yoke && head_pts.len() >= 3 {
        let h = convex_hull_2d(&head_pts);
        if h.len() >= 3 { h } else { Vec::new() }
    } else {
        Vec::new()
    };

    Some(ModelFootprint2D {
        outline,
        head_outline,
        svg_strokes: Vec::new(),
        thumb_strokes: Vec::new(),
        min_u,
        max_u,
        min_v,
        max_v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::FixturePartMesh;

    fn identity() -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn convex_hull_removes_interior_and_collinear_points() {
        let pts = vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [0.5, 0.0], // collinear
            [1.0, 1.0],
            [0.0, 1.0],
            [0.5, 0.5], // interior
            [0.2, 0.3], // interior
        ];
        let hull = convex_hull_2d(&pts);
        assert_eq!(hull.len(), 4);
    }

    #[test]
    fn compute_model_footprint_preserves_real_meters_across_projections() {
        // 1.0 m wide (X) × 0.12 m deep (Y) × 0.20 m tall (Z) LED bar
        let bar_verts = vec![
            [-0.5, -0.06, 0.0],
            [0.5, -0.06, 0.0],
            [0.5, 0.06, 0.0],
            [-0.5, 0.06, 0.0],
            [-0.5, -0.06, -0.20],
            [0.5, -0.06, -0.20],
            [0.5, 0.06, -0.20],
            [-0.5, 0.06, -0.20],
        ];
        let model = FixtureModel3D {
            parts: vec![FixturePartMesh {
                role: PartRole::Base,
                local_matrix: identity(),
                vertices: bar_verts,
                normals: Vec::new(),
                indices: Vec::new(),
            }],
            ..Default::default()
        };

        let top = compute_model_footprint(&model, PlanProjection::Top).expect("top");
        assert!(((top.max_u - top.min_u) - 1.0).abs() < 1e-4);
        assert!(((top.max_v - top.min_v) - 0.12).abs() < 1e-4);

        let front = compute_model_footprint(&model, PlanProjection::Front).expect("front");
        assert!(((front.max_u - front.min_u) - 1.0).abs() < 1e-4);
        assert!(((front.max_v - front.min_v) - 0.20).abs() < 1e-4);

        let side = compute_model_footprint(&model, PlanProjection::Side).expect("side");
        assert!(((side.max_u - side.min_u) - 0.12).abs() < 1e-4);
        assert!(((side.max_v - side.min_v) - 0.20).abs() < 1e-4);
    }

    #[test]
    fn svg_symbol_takes_precedence_over_3d_mesh_with_projection_fallback() {
        use viz_core::GdtfSvgSymbols;
        let model = FixtureModel3D {
            parts: vec![FixturePartMesh {
                role: PartRole::Base,
                local_matrix: identity(),
                vertices: vec![
                    [-0.2, -0.2, 0.0],
                    [0.2, -0.2, 0.0],
                    [0.2, 0.2, 0.0],
                    [-0.2, 0.2, 0.0],
                    [-0.2, -0.2, -0.3],
                    [0.2, -0.2, -0.3],
                    [0.2, 0.2, -0.3],
                    [-0.2, 0.2, -0.3],
                ],
                normals: Vec::new(),
                indices: Vec::new(),
            }],
            svg_symbols: GdtfSvgSymbols {
                top: vec![SvgPolyline2D {
                    points: vec![[-0.18, -0.11], [0.18, -0.11], [0.18, 0.11], [-0.18, 0.11]],
                    closed: true,
                }],
                front: Vec::new(),
                side: Vec::new(),
            },
            ..Default::default()
        };

        // Top uses Niveau 1 SVG symbol
        let top = compute_model_footprint(&model, PlanProjection::Top).expect("top");
        assert_eq!(top.svg_strokes.len(), 1);
        assert!(((top.max_u - top.min_u) - 0.36).abs() < 1e-4);

        // Front has no SVG -> falls back cleanly to Niveau 2 (3D mesh: 0.40 m × 0.30 m)
        let front = compute_model_footprint(&model, PlanProjection::Front).expect("front");
        assert!(front.svg_strokes.is_empty());
        assert!(((front.max_u - front.min_u) - 0.40).abs() < 1e-4);
        assert!(((front.max_v - front.min_v) - 0.30).abs() < 1e-4);
    }

    #[test]
    fn thumb_strokes_decimation_keeps_longest_contours_within_budget() {
        // Outer body rectangle (large structural contour) + 250 tiny hatch/bolt segments
        let mut strokes = vec![SvgPolyline2D {
            points: vec![[-0.25, -0.20], [0.25, -0.20], [0.25, 0.20], [-0.25, 0.20]],
            closed: true,
        }];
        // Medium structural contour (yoke / lens)
        strokes.push(SvgPolyline2D {
            points: vec![[-0.18, 0.0], [0.18, 0.0]],
            closed: false,
        });
        // 250 small detail segments that would blow past the thumbnail budget
        for i in 0..250 {
            let x = -0.20 + (i as f32) * 0.0016;
            strokes.push(SvgPolyline2D {
                points: vec![[x, -0.05], [x + 0.02, -0.03]],
                closed: false,
            });
        }

        let thumb = decimate_svg_strokes_for_thumb(&strokes, 0.25);
        assert!(!thumb.is_empty());
        let seg_count: usize = thumb
            .iter()
            .map(|p| p.points.len().saturating_sub(1) + usize::from(p.closed))
            .sum();
        assert!(
            seg_count <= 180,
            "thumb_strokes should stay within 180 segments, got {seg_count}"
        );
        // The longest structural outer body rectangle must be preserved first
        assert!(thumb[0].closed && thumb[0].points.len() == 4);
    }
}
