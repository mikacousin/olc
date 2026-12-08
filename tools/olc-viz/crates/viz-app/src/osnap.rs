//! Object snaps (OSnaps) on vector DXF/DWG floorplan underlays (`Endpoint`,
//! `Midpoint`, `Nearest`) with CAD-style markers.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use viz_core::PlanUnderlay;

use crate::dxf_loader::{dxf_point_to_world, LoadedDxfPlan};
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

    let mut consider = |kind: OsnapKind, world: [f32; 2], screen: Pos2| {
        let d2 = (screen - cursor_screen).length_sq();
        if d2 > max_d2 {
            return;
        }
        let rank = kind.priority_rank();
        let replace = match best {
            None => true,
            Some((best_rank, best_d2, _)) => {
                rank < best_rank || (rank == best_rank && d2 < best_d2)
            }
        };
        if replace {
            best = Some((rank, d2, OsnapHit { world, kind }));
        }
    };

    for grp in &plan.layers {
        if underlay.hidden_dxf_layers.iter().any(|h| h == &grp.name) {
            continue;
        }
        for &(a_local, b_local) in &grp.segments {
            let wa = dxf_point_to_world(a_local, underlay);
            let wb = dxf_point_to_world(b_local, underlay);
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
                    let wn = [
                        wa[0] + (wb[0] - wa[0]) * t,
                        wa[1] + (wb[1] - wa[1]) * t,
                    ];
                    let sn = sa + ab * t;
                    consider(OsnapKind::Nearest, wn, sn);
                }
            }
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
    let galley = painter.layout_no_wrap(
        kind.short_label().to_string(),
        FontId::monospace(9.5),
        col,
    );
    let bg_rect = Rect::from_min_size(tag_pos - Vec2::new(3.0, 1.0), galley.size() + Vec2::new(6.0, 2.0));
    painter.rect_filled(bg_rect, 2.0, halo);
    painter.rect_stroke(bg_rect, 2.0, Stroke::new(0.8, col), egui::StrokeKind::Inside);
    painter.galley(tag_pos, galley, col);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dxf_loader::DxfLayerGroup;

    fn sample_plan() -> LoadedDxfPlan {
        LoadedDxfPlan {
            path: "test.dxf".into(),
            layers: vec![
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
            ],
            total_segments: 2,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [10.0, 2.0],
            skipped_entities: Vec::new(),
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
}
