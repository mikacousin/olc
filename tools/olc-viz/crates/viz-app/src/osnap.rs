//! Object snaps (OSnaps) on vector DXF/DWG floorplan underlays (`Endpoint`,
//! `Midpoint`, `Nearest`) with CAD-style markers.

use std::collections::HashSet;

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use viz_core::PlanUnderlay;

use crate::dxf_loader::{LoadedDxfPlan, world_to_dxf_point};
use crate::plan_view::PlanCamera;
use crate::theme::DARK;

/// Default screen-space capture radius for vector OSnaps (in logical pixels).
pub const DEFAULT_OSNAP_RADIUS_PX: f32 = 12.0;

/// Kind of CAD object snap hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsnapKind {
    Endpoint,
    Midpoint,
    Nearest,
}

impl OsnapKind {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Endpoint => "END",
            Self::Midpoint => "MID",
            Self::Nearest => "NEAR",
        }
    }

    /// Lower rank wins when multiple snaps fall within the capture radius.
    fn priority_rank(self) -> u8 {
        match self {
            Self::Endpoint => 0,
            Self::Midpoint => 1,
            Self::Nearest => 2,
        }
    }
}

/// User-configurable object snap toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsnapConfig {
    pub enabled: bool,
    pub endpoint: bool,
    pub midpoint: bool,
    pub nearest: bool,
}

impl Default for OsnapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            endpoint: true,
            midpoint: true,
            nearest: false,
        }
    }
}

impl OsnapConfig {
    pub fn any_active(self) -> bool {
        self.enabled && (self.endpoint || self.midpoint || self.nearest)
    }
}

/// A resolved object snap in 2D world coordinates (meters).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OsnapHit {
    pub world: [f32; 2],
    pub kind: OsnapKind,
}

/// Find the highest-priority visible DXF/DWG object snap near `cursor_screen`.
///
/// Priority order within `radius_px`: `Endpoint` > `Midpoint` > `Nearest`.
pub fn find_dxf_osnap(
    cursor_screen: Pos2,
    plan: &LoadedDxfPlan,
    underlay: &PlanUnderlay,
    camera: &PlanCamera,
    rect: Rect,
    cfg: OsnapConfig,
    radius_px: f32,
) -> Option<OsnapHit> {
    if !cfg.any_active() || radius_px <= 0.0 {
        return None;
    }
    let max_d2 = radius_px * radius_px;
    let mut best: Option<(u8, f32, OsnapHit)> = None;

    // Precompute underlay transform once per query (avoids per-segment sin_cos)
    let sx = underlay.scale_x.max(1e-6);
    let sy = underlay.scale_y.max(1e-6);
    let flip = if underlay.flip_x { -1.0 } else { 1.0 };
    let (sin_r, cos_r) = underlay.rotation_deg.to_radians().sin_cos();
    let ox = underlay.origin[0];
    let oy = underlay.origin[1];
    let to_world = |pt: [f32; 2]| -> [f32; 2] {
        let lx = pt[0] * sx;
        let ly = pt[1] * sy;
        [
            ox + (lx * cos_r - ly * sin_r) * flip,
            oy + lx * sin_r + ly * cos_r,
        ]
    };

    let test_segment =
        |a_local: [f32; 2], b_local: [f32; 2], best: &mut Option<(u8, f32, OsnapHit)>| {
            for (sa_loc, sb_loc) in crate::underlay::filter_segment_crops(
                a_local,
                b_local,
                underlay.crop,
                &underlay.exclude_crops,
            ) {
                let wa = to_world(sa_loc);
                let wb = to_world(sb_loc);
                let sa = camera.world_to_screen(wa, rect);
                let sb = camera.world_to_screen(wb, rect);

                // Fast screen-space AABB reject
                let min_x = sa.x.min(sb.x) - radius_px;
                let max_x = sa.x.max(sb.x) + radius_px;
                if cursor_screen.x < min_x || cursor_screen.x > max_x {
                    continue;
                }
                let min_y = sa.y.min(sb.y) - radius_px;
                let max_y = sa.y.max(sb.y) + radius_px;
                if cursor_screen.y < min_y || cursor_screen.y > max_y {
                    continue;
                }

                let mut consider = |kind: OsnapKind, world: [f32; 2], screen: Pos2| {
                    let d2 = (screen - cursor_screen).length_sq();
                    if d2 > max_d2 {
                        return;
                    }
                    let rank = kind.priority_rank();
                    let replace = match *best {
                        None => true,
                        Some((best_rank, best_d2, _)) => {
                            rank < best_rank || (rank == best_rank && d2 < best_d2)
                        }
                    };
                    if replace {
                        *best = Some((rank, d2, OsnapHit { world, kind }));
                    }
                };

                if cfg.endpoint {
                    consider(OsnapKind::Endpoint, wa, sa);
                    consider(OsnapKind::Endpoint, wb, sb);
                }
                if cfg.midpoint {
                    let wm = [(wa[0] + wb[0]) * 0.5, (wa[1] + wb[1]) * 0.5];
                    let sm = Pos2::new((sa.x + sb.x) * 0.5, (sa.y + sb.y) * 0.5);
                    consider(OsnapKind::Midpoint, wm, sm);
                }
                if cfg.nearest {
                    let ab = sb - sa;
                    let len2 = ab.length_sq();
                    if len2 > 1e-6 {
                        let t = ((cursor_screen - sa).dot(ab) / len2).clamp(0.0, 1.0);
                        let wn = [wa[0] + (wb[0] - wa[0]) * t, wa[1] + (wb[1] - wa[1]) * t];
                        let sn = sa + ab * t;
                        consider(OsnapKind::Nearest, wn, sn);
                    }
                }
            }
        };

    let hidden_mask: Vec<bool> = plan
        .layers
        .iter()
        .map(|grp| underlay.hidden_dxf_layers.iter().any(|h| h == &grp.name))
        .collect();

    // Fast path: query only the local 2D spatial grid cells around cursor_local
    let grid = &plan.spatial_grid;
    if !grid.is_empty() {
        let cursor_world = camera.screen_to_world(cursor_screen, rect);
        let cursor_local = world_to_dxf_point(cursor_world, underlay);
        let world_r = radius_px / camera.pixels_per_meter.max(1e-3);
        // Conservative local-space radius covering rotated/anisotropic capture circle
        let local_rx = world_r / sx;
        let local_ry = world_r / sy;
        let (cx0, cx1, cy0, cy1) = grid.cell_range(
            [cursor_local[0] - local_rx, cursor_local[1] - local_ry],
            [cursor_local[0] + local_rx, cursor_local[1] + local_ry],
        );
        let cell_count = (cx1 as i64 - cx0 as i64 + 1) * (cy1 as i64 - cy0 as i64 + 1);
        if cell_count <= 64 {
            let mut visited: HashSet<(u32, u32)> = HashSet::new();
            for cx in cx0..=cx1 {
                for cy in cy0..=cy1 {
                    for &(li, si) in grid.cell_items(cx, cy) {
                        if hidden_mask.get(li as usize).copied().unwrap_or(true) {
                            continue;
                        }
                        if cell_count == 1 || visited.insert((li, si)) {
                            let (a, b) = plan.layers[li as usize].segments[si as usize];
                            test_segment(a, b, &mut best);
                        }
                    }
                }
            }
            for &(li, si) in grid.large_segments() {
                if hidden_mask.get(li as usize).copied().unwrap_or(true) {
                    continue;
                }
                let (a, b) = plan.layers[li as usize].segments[si as usize];
                test_segment(a, b, &mut best);
            }
            return best.map(|(_, _, hit)| hit);
        }
    }

    // Linear fallback (for hand-built plans without a grid or ultra-zoomed-out queries)
    for (li, grp) in plan.layers.iter().enumerate() {
        if hidden_mask[li] {
            continue;
        }
        for &(a_local, b_local) in &grp.segments {
            test_segment(a_local, b_local, &mut best);
        }
    }

    best.map(|(_, _, hit)| hit)
}

/// Draw a crisp CAD-style object snap glyph and compact tag at `screen_pos`.
pub fn draw_osnap_marker(
    painter: &egui::Painter,
    screen_pos: Pos2,
    kind: OsnapKind,
    paper_theme: bool,
) {
    let col = match kind {
        OsnapKind::Endpoint => {
            if paper_theme {
                Color32::from_rgb(16, 148, 76)
            } else {
                DARK.osnap_endpoint
            }
        }
        OsnapKind::Midpoint => {
            if paper_theme {
                Color32::from_rgb(196, 124, 14)
            } else {
                DARK.osnap_midpoint
            }
        }
        OsnapKind::Nearest => {
            if paper_theme {
                Color32::from_rgb(18, 132, 168)
            } else {
                DARK.osnap_nearest
            }
        }
    };
    let halo = if paper_theme {
        Color32::from_rgba_unmultiplied(255, 255, 255, 210)
    } else {
        Color32::from_rgba_unmultiplied(14, 16, 20, 220)
    };
    let stroke_halo = Stroke::new(3.2, halo);
    let stroke = Stroke::new(1.8, col);

    match kind {
        OsnapKind::Endpoint => {
            let r = Rect::from_center_size(screen_pos, Vec2::splat(9.0));
            painter.rect_stroke(r, 0.0, stroke_halo, egui::StrokeKind::Middle);
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
        }
        OsnapKind::Midpoint => {
            let pts = vec![
                screen_pos + Vec2::new(0.0, -5.8),
                screen_pos + Vec2::new(5.4, 4.2),
                screen_pos + Vec2::new(-5.4, 4.2),
            ];
            painter.add(egui::Shape::closed_line(pts.clone(), stroke_halo));
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        OsnapKind::Nearest => {
            let pts = vec![
                screen_pos + Vec2::new(0.0, -5.5),
                screen_pos + Vec2::new(5.5, 0.0),
                screen_pos + Vec2::new(0.0, 5.5),
                screen_pos + Vec2::new(-5.5, 0.0),
            ];
            painter.add(egui::Shape::closed_line(pts.clone(), stroke_halo));
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
    }

    // Compact badge next to the snap glyph
    let tag_pos = screen_pos + Vec2::new(8.0, -14.0);
    let galley =
        painter.layout_no_wrap(kind.short_label().to_string(), FontId::monospace(9.5), col);
    let bg_rect = Rect::from_min_size(
        tag_pos - Vec2::new(3.0, 1.0),
        galley.size() + Vec2::new(6.0, 2.0),
    );
    painter.rect_filled(bg_rect, 2.0, halo);
    painter.rect_stroke(
        bg_rect,
        2.0,
        Stroke::new(0.8, col),
        egui::StrokeKind::Inside,
    );
    painter.galley(tag_pos, galley, col);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dxf_loader::{DxfLayerGroup, DxfSpatialGrid, dxf_point_to_world};
    use std::sync::Arc;

    fn sample_plan() -> LoadedDxfPlan {
        let layers = vec![
            DxfLayerGroup {
                name: "WALLS".into(),
                color_rgb: None,
                initially_hidden: false,
                locked: false,
                segments: vec![([0.0, 0.0], [10.0, 0.0])],
            },
            DxfLayerGroup {
                name: "HIDDEN".into(),
                color_rgb: None,
                initially_hidden: true,
                locked: false,
                segments: vec![([0.0, 2.0], [10.0, 2.0])],
            },
        ];
        let spatial_grid = Arc::new(DxfSpatialGrid::build(&layers, [10.0, 2.0]));
        LoadedDxfPlan {
            path: "test.dxf".into(),
            layers,
            total_segments: 2,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [10.0, 2.0],
            skipped_entities: Vec::new(),
            spatial_grid,
            inserts: Vec::new(),
            texts: Vec::new(),
            circles: Vec::new(),
        }
    }

    fn unit_underlay() -> PlanUnderlay {
        PlanUnderlay {
            path: "test.dxf".into(),
            origin: [0.0, 0.0],
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            hidden_dxf_layers: vec!["HIDDEN".into()],
            ..Default::default()
        }
    }

    fn test_camera() -> (PlanCamera, Rect) {
        let cam = PlanCamera {
            center: [5.0, 0.0],
            pixels_per_meter: 50.0,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        (cam, rect)
    }

    #[test]
    fn endpoint_takes_priority_over_midpoint_and_nearest() {
        let plan = sample_plan();
        let ul = unit_underlay();
        let (cam, rect) = test_camera();
        let cfg = OsnapConfig {
            enabled: true,
            endpoint: true,
            midpoint: true,
            nearest: true,
        };
        // Hover slightly offset from (0, 0) along the segment: both Endpoint and Nearest are in range
        let sp = cam.world_to_screen([0.08, 0.0], rect);
        let hit = find_dxf_osnap(sp, &plan, &ul, &cam, rect, cfg, 12.0).expect("hit");
        assert_eq!(hit.kind, OsnapKind::Endpoint);
        assert!((hit.world[0] - 0.0).abs() < 1e-4 && hit.world[1].abs() < 1e-4);
    }

    #[test]
    fn midpoint_and_nearest_snap_accurately() {
        let plan = sample_plan();
        let ul = unit_underlay();
        let (cam, rect) = test_camera();
        let cfg = OsnapConfig {
            enabled: true,
            endpoint: true,
            midpoint: true,
            nearest: true,
        };
        // Near midpoint (5, 0)
        let sp_mid = cam.world_to_screen([5.05, 0.04], rect);
        let hit_mid = find_dxf_osnap(sp_mid, &plan, &ul, &cam, rect, cfg, 12.0).expect("mid");
        assert_eq!(hit_mid.kind, OsnapKind::Midpoint);
        assert!((hit_mid.world[0] - 5.0).abs() < 1e-4 && hit_mid.world[1].abs() < 1e-4);

        // Along segment away from endpoints & midpoint -> Nearest
        let sp_near = cam.world_to_screen([2.5, 0.1], rect);
        let hit_near = find_dxf_osnap(sp_near, &plan, &ul, &cam, rect, cfg, 12.0).expect("near");
        assert_eq!(hit_near.kind, OsnapKind::Nearest);
        assert!((hit_near.world[0] - 2.5).abs() < 1e-3 && hit_near.world[1].abs() < 1e-3);
    }

    #[test]
    fn hidden_layers_and_disabled_config_are_ignored() {
        let plan = sample_plan();
        let ul = unit_underlay();
        let (cam, rect) = test_camera();
        let cfg = OsnapConfig::default();

        // Point on HIDDEN layer should not snap
        let sp_hidden = cam.world_to_screen([0.0, 2.0], rect);
        assert!(find_dxf_osnap(sp_hidden, &plan, &ul, &cam, rect, cfg, 12.0).is_none());

        // Disabled config should never snap
        let sp_wall = cam.world_to_screen([0.0, 0.0], rect);
        let off = OsnapConfig {
            enabled: false,
            ..cfg
        };
        assert!(find_dxf_osnap(sp_wall, &plan, &ul, &cam, rect, off, 12.0).is_none());
    }

    #[test]
    fn respects_underlay_transform() {
        let plan = sample_plan();
        let mut ul = unit_underlay();
        ul.origin = [1.0, 2.0];
        ul.scale_x = 0.5;
        ul.scale_y = 0.5;
        ul.rotation_deg = 90.0;
        // Local (10, 0) scaled by 0.5 -> (5, 0), rotated +90° -> (0, 5), + origin (1, 2) = (1, 7)
        let (mut cam, rect) = test_camera();
        cam.center = [1.0, 7.0];
        let sp = cam.world_to_screen([1.0, 7.0], rect);
        let hit = find_dxf_osnap(sp, &plan, &ul, &cam, rect, OsnapConfig::default(), 12.0)
            .expect("transformed endpoint");
        assert_eq!(hit.kind, OsnapKind::Endpoint);
        assert!((hit.world[0] - 1.0).abs() < 1e-3 && (hit.world[1] - 7.0).abs() < 1e-3);
    }

    #[test]
    fn spatial_grid_matches_brute_force_under_rotation_and_scale() {
        let mut segs = Vec::with_capacity(2001);
        for i in 0..2000 {
            let x = (i % 50) as f32 * 0.8 - 20.0;
            let y = (i / 50) as f32 * 0.6 - 12.0;
            segs.push(([x, y], [x + 0.5, y + 0.2]));
        }
        // Add one huge construction line spanning > 64 cells -> stored in large_segments
        segs.push(([-20.0, 0.0], [20.0, 0.0]));

        let layers = vec![DxfLayerGroup {
            name: "ARCH".into(),
            color_rgb: None,
            initially_hidden: false,
            locked: false,
            segments: segs,
        }];
        let span = [40.0, 24.0];
        let grid = Arc::new(DxfSpatialGrid::build(&layers, span));
        assert!(!grid.is_empty());
        assert_eq!(grid.large_segments().len(), 1);

        let plan_grid = LoadedDxfPlan {
            path: "dense.dxf".into(),
            layers: layers.clone(),
            total_segments: 2001,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: span,
            skipped_entities: Vec::new(),
            spatial_grid: grid,
            inserts: Vec::new(),
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let plan_linear = LoadedDxfPlan {
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            ..plan_grid.clone()
        };

        let mut ul = unit_underlay();
        ul.origin = [1.5, -2.2];
        ul.scale_x = 0.75;
        ul.scale_y = 1.25;
        ul.rotation_deg = 37.0;

        let (mut cam, rect) = test_camera();
        cam.pixels_per_meter = 50.0;
        let cfg = OsnapConfig {
            enabled: true,
            endpoint: true,
            midpoint: true,
            nearest: true,
        };

        // Test endpoint, midpoint, and huge-segment nearest probes
        for local_probe in [[0.0, 0.0], [4.25, 3.1], [-12.0, 0.0], [7.8, -5.4]] {
            let w = dxf_point_to_world(local_probe, &ul);
            cam.center = w;
            let sp = cam.world_to_screen(w, rect) + Vec2::new(2.0, -1.5);
            let h_grid = find_dxf_osnap(sp, &plan_grid, &ul, &cam, rect, cfg, 12.0);
            let h_lin = find_dxf_osnap(sp, &plan_linear, &ul, &cam, rect, cfg, 12.0);
            assert_eq!(h_grid.map(|h| h.kind), h_lin.map(|h| h.kind));
            if let (Some(a), Some(b)) = (h_grid, h_lin) {
                assert!((a.world[0] - b.world[0]).abs() < 1e-4);
                assert!((a.world[1] - b.world[1]).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn osnap_respects_flip_x_and_crop() {
        let layers = vec![DxfLayerGroup {
            name: "0".into(),
            color_rgb: None,
            initially_hidden: false,
            locked: false,
            segments: vec![([-4.0, 0.0], [4.0, 0.0])],
        }];
        let plan = LoadedDxfPlan {
            path: "test.dxf".into(),
            spatial_grid: Arc::new(DxfSpatialGrid::build(&layers, [8.0, 1.0])),
            layers,
            total_segments: 1,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [8.0, 1.0],
            skipped_entities: Vec::new(),
            inserts: Vec::new(),
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let mut ul = unit_underlay();
        ul.flip_x = true;
        ul.crop = Some([0.0, -1.0, 2.0, 1.0]);
        let (cam, rect) = test_camera();
        let cfg = OsnapConfig {
            enabled: true,
            endpoint: true,
            midpoint: false,
            nearest: false,
        };
        // Native (2.0, 0.0) is flipped to world (-2.0, 0.0)
        let sp_in = cam.world_to_screen([-2.0, 0.0], rect);
        let hit_in = find_dxf_osnap(sp_in, &plan, &ul, &cam, rect, cfg, 10.0);
        assert!(hit_in.is_some());
        assert!((hit_in.unwrap().world[0] - (-2.0)).abs() < 1e-3);

        // Native (-4.0, 0.0) is outside crop -> world (4.0, 0.0) must not snap
        let sp_out = cam.world_to_screen([4.0, 0.0], rect);
        assert!(find_dxf_osnap(sp_out, &plan, &ul, &cam, rect, cfg, 10.0).is_none());

        // Excluding [1.5, -1.0, 2.5, 1.0] must prevent snapping on (-2.0, 0.0)
        ul.exclude_crops.push([1.5, -1.0, 2.5, 1.0]);
        assert!(find_dxf_osnap(sp_in, &plan, &ul, &cam, rect, cfg, 10.0).is_none());
    }
}
