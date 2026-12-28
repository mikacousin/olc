//! Interactive 3D ViewCube widget painted in `egui` for `Stage3D`, synchronized
//! with `OrbitCamera` (Z-up) and using international CAD face labels with
//! theatrical stage-direction tooltips.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use viz_render::camera::OrbitCamera;

use crate::theme::DARK;

/// Shortest-path angular wrap into `(-PI, PI]`.
pub fn wrap_angle_pi(mut a: f32) -> f32 {
    while a > PI {
        a -= 2.0 * PI;
    }
    while a <= -PI {
        a += 2.0 * PI;
    }
    a
}

/// Smooth shortest-angle orbital transition triggered by clicking a ViewCube face or corner.
#[derive(Debug, Clone, Copy)]
pub struct CameraTransition {
    pub target_yaw: f32,
    pub target_pitch: f32,
}

impl CameraTransition {
    pub fn new(target_yaw: f32, target_pitch: f32) -> Self {
        Self {
            target_yaw,
            target_pitch: target_pitch.clamp(-1.45, 1.54),
        }
    }

    /// Advance `camera` toward `(target_yaw, target_pitch)`. Returns `true` when finished.
    pub fn step(&self, camera: &mut OrbitCamera, dt: f32) -> bool {
        let dy = wrap_angle_pi(self.target_yaw - camera.yaw);
        let dp = self.target_pitch - camera.pitch;
        if dy.abs() < 0.004 && dp.abs() < 0.004 {
            camera.yaw = self.target_yaw;
            camera.pitch = self.target_pitch;
            return true;
        }
        let alpha = (1.0 - (-dt.clamp(0.001, 0.05) * 18.0).exp()).clamp(0.05, 1.0);
        camera.yaw = wrap_angle_pi(camera.yaw + dy * alpha);
        camera.pitch = (camera.pitch + dp * alpha).clamp(-1.45, 1.54);
        false
    }
}

/// Standard 6 orthographic faces of the ViewCube (Z-up, `-Y` = Front/Downstage).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeFace {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
}

impl CubeFace {
    pub const ALL: [Self; 6] = [
        Self::Front,
        Self::Back,
        Self::Right,
        Self::Left,
        Self::Top,
        Self::Bottom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Front => "FRONT",
            Self::Back => "BACK",
            Self::Right => "RIGHT",
            Self::Left => "LEFT",
            Self::Top => "TOP",
            Self::Bottom => "BOTTOM",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Front => "Front (Downstage / -Y)",
            Self::Back => "Back (Upstage / +Y)",
            Self::Right => "Right (Stage Left / +X)",
            Self::Left => "Left (Stage Right / -X)",
            Self::Top => "Top (+Z)",
            Self::Bottom => "Bottom (-Z)",
        }
    }

    pub fn normal(self) -> [f32; 3] {
        match self {
            Self::Front => [0.0, -1.0, 0.0],
            Self::Back => [0.0, 1.0, 0.0],
            Self::Right => [1.0, 0.0, 0.0],
            Self::Left => [-1.0, 0.0, 0.0],
            Self::Top => [0.0, 0.0, 1.0],
            Self::Bottom => [0.0, 0.0, -1.0],
        }
    }

    /// 4 corner vertices of the unit cube (`±1`) in CCW order when viewed from outside.
    pub fn corners(self) -> [[f32; 3]; 4] {
        match self {
            Self::Front => [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
            Self::Back => [
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
            ],
            Self::Right => [
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
                [1.0, -1.0, 1.0],
            ],
            Self::Left => [
                [-1.0, 1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
            Self::Top => [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
            Self::Bottom => [
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
            ],
        }
    }

    /// Target `(yaw, pitch)` in radians for `OrbitCamera`.
    pub fn target_angles(self) -> (f32, f32) {
        match self {
            Self::Front => (0.0, 0.12),
            Self::Back => (PI, 0.12),
            Self::Right => (FRAC_PI_2, 0.12),
            Self::Left => (-FRAC_PI_2, 0.12),
            Self::Top => (0.0, 1.52),
            Self::Bottom => (0.0, -1.42),
        }
    }
}

/// Top 4 isometric corners of the ViewCube.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsoCorner {
    FrontLeft,
    FrontRight,
    BackRight,
    BackLeft,
}

impl IsoCorner {
    pub const ALL: [Self; 4] = [
        Self::FrontLeft,
        Self::FrontRight,
        Self::BackRight,
        Self::BackLeft,
    ];

    pub fn pos(self) -> [f32; 3] {
        match self {
            Self::FrontLeft => [-1.0, -1.0, 1.0],
            Self::FrontRight => [1.0, -1.0, 1.0],
            Self::BackRight => [1.0, 1.0, 1.0],
            Self::BackLeft => [-1.0, 1.0, 1.0],
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Self::FrontLeft => "Iso: Front-Left",
            Self::FrontRight => "Iso: Front-Right",
            Self::BackRight => "Iso: Back-Right",
            Self::BackLeft => "Iso: Back-Left",
        }
    }

    pub fn target_angles(self) -> (f32, f32) {
        match self {
            Self::FrontLeft => (-FRAC_PI_4, 0.52),
            Self::FrontRight => (FRAC_PI_4, 0.52),
            Self::BackRight => (3.0 * FRAC_PI_4, 0.52),
            Self::BackLeft => (-3.0 * FRAC_PI_4, 0.52),
        }
    }
}

/// Camera-aligned orthonormal basis `(right, up, view_dir_to_eye)` from `(yaw, pitch)`.
fn camera_basis(yaw: f32, pitch: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let cp = pitch.cos();
    let sp = pitch.sin();
    let sy = yaw.sin();
    let cy = yaw.cos();
    // Vector from target toward eye (matches OrbitCamera::eye())
    let to_eye = [cp * sy, -cp * cy, sp];
    // Right vector in world XY plane
    let right = [cy, sy, 0.0];
    // Up vector = to_eye × right (perpendicular to both, pointing up in screen space)
    let up = [-sp * sy, sp * cy, cp];
    (right, up, to_eye)
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn project_pt(
    p: [f32; 3],
    basis: &([f32; 3], [f32; 3], [f32; 3]),
    center: Pos2,
    radius: f32,
) -> (Pos2, f32) {
    let x = dot3(p, basis.0);
    let y = dot3(p, basis.1);
    let z = dot3(p, basis.2);
    (Pos2::new(center.x + x * radius, center.y - y * radius), z)
}

/// Point-in-convex-quad test in 2D screen space (works for either winding).
pub fn point_in_quad(pt: Pos2, quad: &[Pos2; 4]) -> bool {
    let mut pos = 0;
    let mut neg = 0;
    for i in 0..4 {
        let a = quad[i];
        let b = quad[(i + 1) % 4];
        let cross = (b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x);
        if cross > 0.0 {
            pos += 1;
        } else if cross < 0.0 {
            neg += 1;
        }
    }
    pos == 0 || neg == 0
}

/// Bounding rectangle of the ViewCube + Iso button overlay inside `viewport_rect`.
pub fn viewcube_bounds(viewport_rect: Rect) -> Rect {
    let cube_size = 86.0;
    let btn_h = 18.0;
    let margin = 10.0;
    Rect::from_min_size(
        Pos2::new(
            viewport_rect.right() - cube_size - margin,
            viewport_rect.top() + margin,
        ),
        Vec2::new(cube_size, cube_size + 4.0 + btn_h),
    )
}

/// Draw the interactive 3D ViewCube overlay in the top-right corner of `viewport_rect`.
pub fn show_viewcube(
    ui: &mut egui::Ui,
    viewport_rect: Rect,
    camera: &mut OrbitCamera,
    transition: &mut Option<CameraTransition>,
) {
    let cube_size = 86.0;
    let btn_h = 18.0;
    let margin = 10.0;
    let cube_rect = Rect::from_min_size(
        Pos2::new(
            viewport_rect.right() - cube_size - margin,
            viewport_rect.top() + margin,
        ),
        Vec2::splat(cube_size),
    );
    let iso_rect = Rect::from_min_size(
        Pos2::new(cube_rect.center().x - 24.0, cube_rect.bottom() + 4.0),
        Vec2::new(48.0, btn_h),
    );

    let cube_resp = ui.interact(
        cube_rect,
        ui.scope_id().with("stage3d_viewcube"),
        egui::Sense::click_and_drag(),
    );
    let iso_resp = ui.interact(
        iso_rect,
        ui.scope_id().with("stage3d_viewcube_iso"),
        egui::Sense::click(),
    );

    // Dragging the ViewCube orbits the camera directly
    if cube_resp.dragged_by(egui::PointerButton::Primary) {
        *transition = None;
        let d = cube_resp.drag_delta();
        camera.orbit([d.x * 1.4, d.y * 1.4]);
    }

    let basis = camera_basis(camera.yaw, camera.pitch);
    let center = cube_rect.center();
    let radius = cube_size * 0.27;
    let hover_pos = cube_resp.hover_pos();

    // Project visible faces (dot(normal, to_eye) > 0.05) sorted back-to-front
    let mut visible_faces: Vec<(CubeFace, [Pos2; 4], f32)> = CubeFace::ALL
        .into_iter()
        .filter_map(|face| {
            let facing = dot3(face.normal(), basis.2);
            if facing <= 0.05 {
                return None;
            }
            let c3 = face.corners();
            let mut q = [Pos2::ZERO; 4];
            for i in 0..4 {
                q[i] = project_pt(c3[i], &basis, center, radius).0;
            }
            Some((face, q, facing))
        })
        .collect();
    visible_faces.sort_by(|a, b| a.2.total_cmp(&b.2));

    // Project visible top isometric corners
    let visible_corners: Vec<(IsoCorner, Pos2, f32)> = IsoCorner::ALL
        .into_iter()
        .filter_map(|corner| {
            let (sp, depth) = project_pt(corner.pos(), &basis, center, radius);
            if depth > 0.15 {
                Some((corner, sp, depth))
            } else {
                None
            }
        })
        .collect();

    // Hit-test corners first (higher priority), then front-most face
    let hovered_corner = hover_pos.and_then(|hp| {
        visible_corners
            .iter()
            .filter(|(_, sp, _)| (*sp - hp).length_sq() <= 7.5 * 7.5)
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(c, _, _)| *c)
    });
    let hovered_face = if hovered_corner.is_some() {
        None
    } else {
        hover_pos.and_then(|hp| {
            visible_faces
                .iter()
                .rev()
                .find(|(_, quad, _)| point_in_quad(hp, quad))
                .map(|(f, _, _)| *f)
        })
    };

    // Handle click on corner or face
    if cube_resp.clicked_by(egui::PointerButton::Primary) {
        if let Some(corner) = hovered_corner {
            let (yaw, pitch) = corner.target_angles();
            *transition = Some(CameraTransition::new(yaw, pitch));
        } else if let Some(face) = hovered_face {
            let (yaw, pitch) = face.target_angles();
            *transition = Some(CameraTransition::new(yaw, pitch));
        }
    }
    if iso_resp.clicked() {
        let iso = OrbitCamera::iso();
        *transition = Some(CameraTransition::new(iso.yaw, iso.pitch));
    }

    // Paint ViewCube backdrop (subtle translucent disc)
    let painter = ui.painter_at(viewport_rect);
    painter.circle_filled(
        center,
        cube_size * 0.48,
        Color32::from_rgba_unmultiplied(20, 23, 29, 155),
    );
    painter.circle_stroke(
        center,
        cube_size * 0.48,
        Stroke::new(1.0, DARK.border_subtle),
    );

    // Paint mini RGB axes anchored at cube center behind/around cube
    let axes = [
        ([1.45, 0.0, 0.0], Color32::from_rgb(225, 85, 85), "X"),
        ([0.0, 1.45, 0.0], Color32::from_rgb(85, 205, 115), "Y"),
        ([0.0, 0.0, 1.45], Color32::from_rgb(90, 150, 240), "Z"),
    ];
    for (dir, col, lbl) in axes {
        let (end, depth) = project_pt(dir, &basis, center, radius);
        if depth > -0.6 {
            painter.line_segment([center, end], Stroke::new(1.2, col.gamma_multiply(0.85)));
            painter.text(
                end + (end - center).normalized() * 5.0,
                egui::Align2::CENTER_CENTER,
                lbl,
                FontId::monospace(8.5),
                col,
            );
        }
    }

    // Paint cube faces
    for &(face, quad, facing) in &visible_faces {
        let is_hovered = hovered_face == Some(face);
        let shade = (0.62 + 0.38 * facing).clamp(0.55, 1.0);
        let fill = if is_hovered {
            DARK.accent_fill
        } else {
            Color32::from_rgb(
                (52.0 * shade) as u8,
                (58.0 * shade) as u8,
                (70.0 * shade) as u8,
            )
        };
        let border = if is_hovered {
            Stroke::new(1.4, DARK.accent)
        } else {
            Stroke::new(1.0, DARK.border_hover)
        };
        painter.add(egui::Shape::convex_polygon(quad.to_vec(), fill, border));

        if facing > 0.30 {
            let fc = Pos2::new(
                (quad[0].x + quad[1].x + quad[2].x + quad[3].x) * 0.25,
                (quad[0].y + quad[1].y + quad[2].y + quad[3].y) * 0.25,
            );
            let txt_col = if is_hovered {
                Color32::WHITE
            } else {
                DARK.text_primary
            };
            painter.text(
                fc,
                egui::Align2::CENTER_CENTER,
                face.label(),
                FontId::monospace(8.5),
                txt_col,
            );
        }
    }

    // Paint clickable top isometric corner dots
    for &(corner, sp, _) in &visible_corners {
        let is_hovered = hovered_corner == Some(corner);
        if is_hovered {
            painter.circle_filled(sp, 4.8, DARK.accent);
            painter.circle_stroke(sp, 4.8, Stroke::new(1.0, Color32::WHITE));
        } else {
            painter.circle_filled(sp, 2.4, DARK.text_secondary);
        }
    }

    // Paint compact "Iso" reset pill below the cube
    let iso_bg = if iso_resp.hovered() {
        DARK.bg_control_hover
    } else {
        Color32::from_rgba_unmultiplied(30, 33, 39, 210)
    };
    let iso_border = if iso_resp.hovered() {
        DARK.accent
    } else {
        DARK.border_control
    };
    painter.rect_filled(iso_rect, 3.0, iso_bg);
    painter.rect_stroke(
        iso_rect,
        3.0,
        Stroke::new(1.0, iso_border),
        egui::StrokeKind::Inside,
    );
    painter.text(
        iso_rect.center(),
        egui::Align2::CENTER_CENTER,
        "Iso",
        FontId::proportional(10.5),
        if iso_resp.hovered() {
            Color32::WHITE
        } else {
            DARK.text_primary
        },
    );

    // Contextual tooltip
    if let Some(corner) = hovered_corner {
        cube_resp.on_hover_text(corner.tooltip());
    } else if let Some(face) = hovered_face {
        cube_resp.on_hover_text(face.tooltip());
    } else if cube_resp.hovered() {
        cube_resp.on_hover_text("Click a face or corner to snap view · Drag to orbit");
    }
    iso_resp.on_hover_text("Reset to Isometric view");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_and_corner_target_angles_match_z_up_convention() {
        assert!((CubeFace::Front.target_angles().0 - 0.0).abs() < 1e-5);
        assert!((CubeFace::Back.target_angles().0 - PI).abs() < 1e-5);
        assert!((CubeFace::Right.target_angles().0 - FRAC_PI_2).abs() < 1e-5);
        assert!((CubeFace::Left.target_angles().0 - (-FRAC_PI_2)).abs() < 1e-5);
        assert!(CubeFace::Top.target_angles().1 > 1.4);
        assert!(CubeFace::Bottom.target_angles().1 < -1.3);

        // Front-Left iso corner has negative yaw (looking from -X, -Y)
        assert!(IsoCorner::FrontLeft.target_angles().0 < 0.0);
        // Front-Right iso corner has positive yaw (looking from +X, -Y)
        assert!(IsoCorner::FrontRight.target_angles().0 > 0.0);
    }

    #[test]
    fn camera_transition_takes_shortest_angular_path() {
        let mut cam = OrbitCamera::iso();
        cam.yaw = 170f32.to_radians();
        cam.pitch = 0.2;
        let tr = CameraTransition::new(-170f32.to_radians(), 0.2);

        // First step must move across +180° / -180° (positive delta), not backward across 0°
        let prev_yaw = cam.yaw;
        tr.step(&mut cam, 0.016);
        let delta = wrap_angle_pi(cam.yaw - prev_yaw);
        assert!(
            delta > 0.0,
            "expected shortest path across ±PI, got delta={delta}"
        );

        // Converges cleanly to target
        for _ in 0..80 {
            if tr.step(&mut cam, 0.016) {
                break;
            }
        }
        assert!(wrap_angle_pi(cam.yaw - tr.target_yaw).abs() < 1e-2);
    }

    #[test]
    fn point_in_quad_detects_inside_and_outside() {
        let quad = [
            Pos2::new(0.0, 0.0),
            Pos2::new(10.0, 0.0),
            Pos2::new(10.0, 10.0),
            Pos2::new(0.0, 10.0),
        ];
        assert!(point_in_quad(Pos2::new(5.0, 5.0), &quad));
        assert!(!point_in_quad(Pos2::new(12.0, 5.0), &quad));
    }
}
