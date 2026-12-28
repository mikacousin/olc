//! Lightweight procedural meshes representing fixtures without MVR.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use viz_core::{
    FixtureModel3D, FixtureModelQuality, FixtureShape, FixtureType, Orientation, PartRole,
};

use crate::dmx_eval::{GoboWheelState, ResolvedFixture};
use crate::math::{
    Mat4, cross3, dot3, mat4_mul, mat4_mul_vec4, mat4_rot_x, mat4_rot_z, mat4_translation,
    normalize3, orientation_matrix, sub3,
};

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct StaticMeshVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct FixtureInstance {
    pub model_c0: [f32; 4],
    pub model_c1: [f32; 4],
    pub model_c2: [f32; 4],
    pub model_c3: [f32; 4],
    pub color: [f32; 3],
    pub emissive: f32,
}

impl FixtureInstance {
    pub fn from_mat4(m: Mat4, color: [f32; 3], emissive: f32) -> Self {
        Self {
            model_c0: m[0],
            model_c1: m[1],
            model_c2: m[2],
            model_c3: m[3],
            color,
            emissive,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct FixtureVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub emissive: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct BeamVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub alpha: f32,
    pub gobo_uv: [f32; 3],  // cos(theta1), sin(theta1), gobo1_layer
    pub gobo2_uv: [f32; 3], // cos(theta2), sin(theta2), gobo2_layer
    pub light_idx: f32,     // shadow map array layer (0..63), or -1.0 if unshadowed
}

fn mat4_scale(sx: f32, sy: f32, sz: f32) -> Mat4 {
    [
        [sx, 0.0, 0.0, 0.0],
        [0.0, sy, 0.0, 0.0],
        [0.0, 0.0, sz, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn push_tri(
    out: &mut Vec<FixtureVertex>,
    m: Mat4,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    color: [f32; 3],
    emissive: f32,
) {
    let ta = xform_point(m, a);
    let tb = xform_point(m, b);
    let tc = xform_point(m, c);
    let n = normalize3(cross3(sub3(tb, ta), sub3(tc, ta)));
    out.push(FixtureVertex {
        pos: ta,
        normal: n,
        color,
        emissive,
    });
    out.push(FixtureVertex {
        pos: tb,
        normal: n,
        color,
        emissive,
    });
    out.push(FixtureVertex {
        pos: tc,
        normal: n,
        color,
        emissive,
    });
}

fn push_quad(
    out: &mut Vec<FixtureVertex>,
    m: Mat4,
    quad: [[f32; 3]; 4],
    color: [f32; 3],
    emissive: f32,
) {
    let [a, b, c, d] = quad;
    push_tri(out, m, a, b, c, color, emissive);
    push_tri(out, m, a, c, d, color, emissive);
}

fn xform_point(m: Mat4, p: [f32; 3]) -> [f32; 3] {
    let v = mat4_mul_vec4(m, [p[0], p[1], p[2], 1.0]);
    [v[0], v[1], v[2]]
}

fn push_box(
    out: &mut Vec<FixtureVertex>,
    m: Mat4,
    half: [f32; 3],
    center: [f32; 3],
    color: [f32; 3],
    emissive: f32,
) {
    let (hx, hy, hz) = (half[0], half[1], half[2]);
    let (cx, cy, cz) = (center[0], center[1], center[2]);
    let p = |sx: f32, sy: f32, sz: f32| [cx + sx * hx, cy + sy * hy, cz + sz * hz];
    // +Z, -Z, +X, -X, +Y, -Y
    push_quad(
        out,
        m,
        [
            p(-1., -1., 1.),
            p(1., -1., 1.),
            p(1., 1., 1.),
            p(-1., 1., 1.),
        ],
        color,
        emissive,
    );
    push_quad(
        out,
        m,
        [
            p(-1., 1., -1.),
            p(1., 1., -1.),
            p(1., -1., -1.),
            p(-1., -1., -1.),
        ],
        color,
        emissive,
    );
    push_quad(
        out,
        m,
        [
            p(1., -1., -1.),
            p(1., 1., -1.),
            p(1., 1., 1.),
            p(1., -1., 1.),
        ],
        color,
        emissive,
    );
    push_quad(
        out,
        m,
        [
            p(-1., 1., -1.),
            p(-1., -1., -1.),
            p(-1., -1., 1.),
            p(-1., 1., 1.),
        ],
        color,
        emissive,
    );
    push_quad(
        out,
        m,
        [
            p(1., 1., -1.),
            p(-1., 1., -1.),
            p(-1., 1., 1.),
            p(1., 1., 1.),
        ],
        color,
        emissive,
    );
    push_quad(
        out,
        m,
        [
            p(-1., -1., -1.),
            p(1., -1., -1.),
            p(1., -1., 1.),
            p(-1., -1., 1.),
        ],
        color,
        emissive,
    );
}

/// Cylinder along local Z axis, from `z0` to `z1` (emissive lens at `z0`).
#[allow(clippy::too_many_arguments)]
fn push_cylinder_z(
    out: &mut Vec<FixtureVertex>,
    m: Mat4,
    z0: f32,
    z1: f32,
    r0: f32,
    r1: f32,
    sides: usize,
    body_color: [f32; 3],
    lens_color: [f32; 3],
    lens_emissive: f32,
) {
    let step = std::f32::consts::TAU / sides as f32;
    for i in 0..sides {
        let a0 = i as f32 * step;
        let a1 = (i + 1) as f32 * step;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p00 = [c0 * r0, s0 * r0, z0];
        let p10 = [c1 * r0, s1 * r0, z0];
        let p01 = [c0 * r1, s0 * r1, z1];
        let p11 = [c1 * r1, s1 * r1, z1];
        // Side wall
        push_quad(out, m, [p00, p01, p11, p10], body_color, 0.0);
        // Fond (z1)
        push_tri(out, m, [0.0, 0.0, z1], p01, p11, body_color, 0.0);
        // Lentille frontale (z0)
        push_tri(out, m, [0.0, 0.0, z0], p10, p00, lens_color, lens_emissive);
    }
}

/// Matrice qui aligne l'axe `-Z` local sur `dir`, en préservant le roulis / retournement
/// (ex. projecteur posé au sol avec `ry=180°`) issu de `orient`.
fn aim_matrix_oriented(pos: [f32; 3], dir: [f32; 3], orient: Orientation) -> Mat4 {
    let f = normalize3(dir);
    let back = [-f[0], -f[1], -f[2]];
    let rot = orientation_matrix(orient);
    let orient_y = [rot[1][0], rot[1][1], rot[1][2]];
    let mut right = cross3(orient_y, back);
    let r_len = (right[0] * right[0] + right[1] * right[1] + right[2] * right[2]).sqrt();
    if r_len < 1e-4 {
        let fallback_up = if f[2].abs() > 0.98 {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        right = cross3(fallback_up, back);
    }
    let right = normalize3(right);
    let up = cross3(back, right);
    [
        [right[0], right[1], right[2], 0.0],
        [up[0], up[1], up[2], 0.0],
        [back[0], back[1], back[2], 0.0],
        [pos[0], pos[1], pos[2], 1.0],
    ]
}

/// Compute body color, lens color, and lens emissive strength for a fixture.
pub fn fixture_colors(
    f: &ResolvedFixture,
    selected_channel: Option<u32>,
) -> ([f32; 3], [f32; 3], f32) {
    let is_selected = selected_channel.is_some() && f.channel_id == selected_channel;
    let body_color = if is_selected {
        [0.35, 0.45, 0.65]
    } else {
        [0.18, 0.19, 0.22]
    };
    let lens_color = if f.intensity > 0.01 {
        [
            (f.color[0] * f.intensity).max(0.05),
            (f.color[1] * f.intensity).max(0.05),
            (f.color[2] * f.intensity).max(0.05),
        ]
    } else {
        [0.08, 0.08, 0.10]
    };
    let lens_emissive = if f.intensity > 0.01 {
        (0.3 + f.intensity * 1.4) * f.strobe_boost.max(1.0)
    } else {
        0.0
    };
    (body_color, lens_color, lens_emissive)
}

/// Compute `(yoke_m, head_m)` for a conventional fixture on a pipe or floor:
/// - `yoke_m` stays strictly vertical (`+Z` toward the pipe when hung, or `-Z` toward the floor
///   when inverted `roll/pitch ≈ 180°`) and rotates in Pan around world Z to face `dir`.
/// - `head_m` tilts around the yoke's horizontal `X` axis so local `-Z` aligns with `dir`.
fn conventional_yoke_and_head_matrices(
    pos: [f32; 3],
    dir: [f32; 3],
    orient: Orientation,
) -> (Mat4, Mat4) {
    let f = normalize3(dir);
    let rot = orientation_matrix(orient);
    let z_axis = if rot[2][2] < 0.0 {
        [0.0, 0.0, -1.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let h_len = (f[0] * f[0] + f[1] * f[1]).sqrt();
    let y_axis = if h_len > 1e-4 {
        [f[0] / h_len, f[1] / h_len, 0.0]
    } else {
        let (sy, cy) = orient.yaw.to_radians().sin_cos();
        [-sy, cy, 0.0]
    };
    let x_axis = normalize3(cross3(y_axis, z_axis));
    let yoke_m: Mat4 = [
        [x_axis[0], x_axis[1], x_axis[2], 0.0],
        [y_axis[0], y_axis[1], y_axis[2], 0.0],
        [z_axis[0], z_axis[1], z_axis[2], 0.0],
        [pos[0], pos[1], pos[2], 1.0],
    ];
    let local_y = dot3(f, y_axis);
    let local_z = dot3(f, z_axis);
    let tilt_rad = local_y.atan2(-local_z);
    let head_m = mat4_mul(yoke_m, mat4_rot_x(tilt_rad));
    (yoke_m, head_m)
}

/// Compute the world-space transform for one articulated sub-part of a GDTF model.
pub fn compute_part_world_matrix(
    f: &ResolvedFixture,
    model: &FixtureModel3D,
    role: PartRole,
    local_matrix: Mat4,
) -> Mat4 {
    let pivot = match f.fixture_type {
        FixtureType::MovingHead => {
            let base_m = mat4_mul(
                mat4_translation(f.position),
                orientation_matrix(f.orientation),
            );
            match role {
                PartRole::Base => base_m,
                PartRole::Yoke => mat4_mul(
                    mat4_mul(base_m, model.yoke_pivot),
                    mat4_rot_z(-f.pan_deg.to_radians()),
                ),
                PartRole::Head | PartRole::Lens => {
                    let yoke_m = mat4_mul(
                        mat4_mul(base_m, model.yoke_pivot),
                        mat4_rot_z(-f.pan_deg.to_radians()),
                    );
                    mat4_mul(
                        mat4_mul(yoke_m, model.head_pivot),
                        mat4_rot_x(f.tilt_deg.to_radians()),
                    )
                }
            }
        }
        _ => {
            let (yoke_m, head_m) =
                conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
            let has_head = model
                .parts
                .iter()
                .any(|p| matches!(p.role, PartRole::Head | PartRole::Lens));
            if has_head && matches!(role, PartRole::Base | PartRole::Yoke) {
                yoke_m
            } else {
                head_m
            }
        }
    };
    mat4_mul(pivot, local_matrix)
}

/// Partition fixtures into GPU-instanced GDTF batches and procedural fallback fixtures.
#[allow(clippy::type_complexity)]
pub fn build_fixture_instances(
    fixtures: &[ResolvedFixture],
    models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    quality: FixtureModelQuality,
    selected_channel: Option<u32>,
) -> (
    Vec<usize>,
    HashMap<((String, FixtureModelQuality), usize), Vec<FixtureInstance>>,
) {
    let mut procedural_indices = Vec::new();
    let mut batches: HashMap<((String, FixtureModelQuality), usize), Vec<FixtureInstance>> =
        HashMap::new();

    for (idx, f) in fixtures.iter().enumerate() {
        if quality == FixtureModelQuality::Procedural {
            procedural_indices.push(idx);
            continue;
        }
        let Some(gdtf_id) = f.gdtf.as_ref().filter(|s| !s.is_empty()) else {
            procedural_indices.push(idx);
            continue;
        };
        let key = (gdtf_id.clone(), quality);
        let Some(model) = models.get(&key) else {
            procedural_indices.push(idx);
            continue;
        };
        if model.parts.is_empty() {
            procedural_indices.push(idx);
            continue;
        }
        let (body_color, lens_color, lens_emissive) = fixture_colors(f, selected_channel);
        for (part_idx, part) in model.parts.iter().enumerate() {
            let world_m = compute_part_world_matrix(f, model, part.role, part.local_matrix);
            let (color, emissive) = if part.role == PartRole::Lens {
                (lens_color, lens_emissive)
            } else {
                (body_color, 0.0)
            };
            batches
                .entry((key.clone(), part_idx))
                .or_default()
                .push(FixtureInstance::from_mat4(world_m, color, emissive));
        }
    }
    (procedural_indices, batches)
}

/// Construit les triangles de tous les projecteurs pour la frame courante.
pub fn build_fixtures_mesh(
    fixtures: &[ResolvedFixture],
    selected_channel: Option<u32>,
) -> Vec<FixtureVertex> {
    let all: Vec<usize> = (0..fixtures.len()).collect();
    build_fixtures_mesh_subset(fixtures, &all, selected_channel)
}

/// Append 3D metallic aluminum/black tubes for lighting pipes, trusses, cerces, ladders & booms.
pub fn append_pipes_mesh(out: &mut Vec<FixtureVertex>, pipes: &[viz_core::LightingPipe]) {
    const SIDES: usize = 6;
    let ident = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let push_tube = |out: &mut Vec<FixtureVertex>,
                     c0: [f32; 3],
                     c1: [f32; 3],
                     r: f32,
                     body_color: [f32; 3],
                     cap_color: [f32; 3]| {
        let dir = [c1[0] - c0[0], c1[1] - c0[1], c1[2] - c0[2]];
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len < 0.02 {
            return;
        }
        let d = [dir[0] / len, dir[1] / len, dir[2] / len];
        let up_ref = if d[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let ux = d[1] * up_ref[2] - d[2] * up_ref[1];
        let uy = d[2] * up_ref[0] - d[0] * up_ref[2];
        let uz = d[0] * up_ref[1] - d[1] * up_ref[0];
        let ulen = (ux * ux + uy * uy + uz * uz).sqrt().max(1e-6);
        let u = [ux / ulen, uy / ulen, uz / ulen];
        let v = [
            u[1] * d[2] - u[2] * d[1],
            u[2] * d[0] - u[0] * d[2],
            u[0] * d[1] - u[1] * d[0],
        ];
        let ring = |center: [f32; 3], i: usize| -> [f32; 3] {
            let a = (i as f32 / SIDES as f32) * std::f32::consts::TAU;
            let ca = a.cos() * r;
            let sa = a.sin() * r;
            [
                center[0] + u[0] * ca + v[0] * sa,
                center[1] + u[1] * ca + v[1] * sa,
                center[2] + u[2] * ca + v[2] * sa,
            ]
        };
        for i in 0..SIDES {
            let j = (i + 1) % SIDES;
            push_quad(
                out,
                ident,
                [ring(c0, i), ring(c1, i), ring(c1, j), ring(c0, j)],
                body_color,
                0.0,
            );
        }
        for i in 0..SIDES {
            let j = (i + 1) % SIDES;
            push_tri(out, ident, c0, ring(c0, j), ring(c0, i), cap_color, 0.0);
            push_tri(out, ident, c1, ring(c1, i), ring(c1, j), cap_color, 0.0);
        }
    };

    for pipe in pipes {
        let is_black = pipe.color.eq_ignore_ascii_case("#1c1d22")
            || pipe.color.to_ascii_lowercase().contains("black");
        let body_color = if is_black {
            [0.11, 0.12, 0.14]
        } else {
            [0.60, 0.63, 0.68]
        };
        let cap_color = if is_black {
            [0.07, 0.07, 0.09]
        } else {
            [0.34, 0.36, 0.40]
        };
        let main_r = (pipe.diameter * 0.5).clamp(0.015, 0.05);
        let brace_r = (main_r * 0.55).max(0.010);
        let tw = pipe.truss_width.clamp(0.08, 2.0);
        let th = pipe.truss_height.clamp(0.08, 2.0);
        let bay = pipe.bay_length.clamp(0.20, 2.0);

        match pipe.kind {
            viz_core::PipeKind::Pipe => {
                let mut c0 = pipe.p0();
                let mut c1 = pipe.p1();
                let len =
                    ((c1[0] - c0[0]).powi(2) + (c1[1] - c0[1]).powi(2) + (c1[2] - c0[2]).powi(2))
                        .sqrt();
                if len < 0.05 {
                    continue;
                }
                if (c1[2] - c0[2]).abs() / len < 0.85 {
                    c0[2] += 0.08;
                    c1[2] += 0.08;
                }
                push_tube(
                    out,
                    c0,
                    c1,
                    (pipe.diameter * 0.5).clamp(0.015, 0.20),
                    body_color,
                    cap_color,
                );
            }
            viz_core::PipeKind::TrussBox
            | viz_core::PipeKind::TrussTri
            | viz_core::PipeKind::TrussFlat => {
                let mut c0 = pipe.p0();
                let mut c1 = pipe.p1();
                let dir = [c1[0] - c0[0], c1[1] - c0[1], c1[2] - c0[2]];
                let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
                if len < 0.05 {
                    continue;
                }
                let d = [dir[0] / len, dir[1] / len, dir[2] / len];
                if d[2].abs() < 0.85 {
                    c0[2] += 0.08;
                    c1[2] += 0.08;
                }
                let up_ref = if d[2].abs() < 0.9 {
                    [0.0, 0.0, 1.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                let ux = d[1] * up_ref[2] - d[2] * up_ref[1];
                let uy = d[2] * up_ref[0] - d[0] * up_ref[2];
                let uz = d[0] * up_ref[1] - d[1] * up_ref[0];
                let ulen = (ux * ux + uy * uy + uz * uz).sqrt().max(1e-6);
                let u = [ux / ulen, uy / ulen, uz / ulen];
                let v = [
                    u[1] * d[2] - u[2] * d[1],
                    u[2] * d[0] - u[0] * d[2],
                    u[0] * d[1] - u[1] * d[0],
                ];
                let hw = tw * 0.5;
                let hh = th * 0.5;
                let offsets: Vec<[f32; 2]> = match pipe.kind {
                    viz_core::PipeKind::TrussBox => {
                        vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
                    }
                    viz_core::PipeKind::TrussTri => vec![[-hw, -hh], [hw, -hh], [0.0, hh]],
                    _ => vec![[-hw, 0.0], [hw, 0.0]],
                };
                let pt_at = |t: f32, off: [f32; 2]| -> [f32; 3] {
                    let base = [
                        c0[0] + (c1[0] - c0[0]) * t,
                        c0[1] + (c1[1] - c0[1]) * t,
                        c0[2] + (c1[2] - c0[2]) * t,
                    ];
                    [
                        base[0] + u[0] * off[0] + v[0] * off[1],
                        base[1] + u[1] * off[0] + v[1] * off[1],
                        base[2] + u[2] * off[0] + v[2] * off[1],
                    ]
                };
                for &off in &offsets {
                    push_tube(
                        out,
                        pt_at(0.0, off),
                        pt_at(1.0, off),
                        main_r,
                        body_color,
                        cap_color,
                    );
                }
                let n_bays = ((len / bay).round() as usize).clamp(1, 40);
                for b in 0..=n_bays {
                    let t = b as f32 / n_bays as f32;
                    for ci in 0..offsets.len() {
                        let cj = (ci + 1) % offsets.len();
                        if offsets.len() == 2 && ci == 1 {
                            continue;
                        }
                        push_tube(
                            out,
                            pt_at(t, offsets[ci]),
                            pt_at(t, offsets[cj]),
                            brace_r,
                            body_color,
                            cap_color,
                        );
                    }
                    if b < n_bays {
                        let t_next = (b + 1) as f32 / n_bays as f32;
                        for ci in 0..offsets.len() {
                            let cj = (ci + 1) % offsets.len();
                            if offsets.len() == 2 && ci == 1 {
                                continue;
                            }
                            let (a, b_t) = if b % 2 == 0 { (t, t_next) } else { (t_next, t) };
                            push_tube(
                                out,
                                pt_at(a, offsets[ci]),
                                pt_at(b_t, offsets[cj]),
                                brace_r,
                                body_color,
                                cap_color,
                            );
                        }
                    }
                }
            }
            viz_core::PipeKind::CurvedPipe => {
                let segs = ((pipe.arc_sweep_deg.abs() / 10.0).ceil() as usize).clamp(8, 48);
                let pts = pipe.sample_arc_points(segs, 0.0);
                for w in pts.windows(2) {
                    push_tube(
                        out,
                        [w[0][0], w[0][1], w[0][2] + 0.08],
                        [w[1][0], w[1][1], w[1][2] + 0.08],
                        main_r,
                        body_color,
                        cap_color,
                    );
                }
            }
            viz_core::PipeKind::CurvedTruss => {
                let segs = ((pipe.arc_sweep_deg.abs() / 12.0).ceil() as usize).clamp(8, 48);
                let hw = tw * 0.5;
                let hh = th * 0.5;
                let inner_pts = pipe.sample_arc_points(segs, -hw);
                let outer_pts = pipe.sample_arc_points(segs, hw);
                for (pts, dz) in [
                    (&inner_pts, 0.08 - hh),
                    (&outer_pts, 0.08 - hh),
                    (&outer_pts, 0.08 + hh),
                    (&inner_pts, 0.08 + hh),
                ] {
                    for w in pts.windows(2) {
                        push_tube(
                            out,
                            [w[0][0], w[0][1], w[0][2] + dz],
                            [w[1][0], w[1][1], w[1][2] + dz],
                            main_r,
                            body_color,
                            cap_color,
                        );
                    }
                }
                for i in 0..=segs {
                    let ib = [
                        inner_pts[i][0],
                        inner_pts[i][1],
                        inner_pts[i][2] + 0.08 - hh,
                    ];
                    let ob = [
                        outer_pts[i][0],
                        outer_pts[i][1],
                        outer_pts[i][2] + 0.08 - hh,
                    ];
                    let ot = [
                        outer_pts[i][0],
                        outer_pts[i][1],
                        outer_pts[i][2] + 0.08 + hh,
                    ];
                    let it = [
                        inner_pts[i][0],
                        inner_pts[i][1],
                        inner_pts[i][2] + 0.08 + hh,
                    ];
                    push_tube(out, ib, ob, brace_r, body_color, cap_color);
                    push_tube(out, ob, ot, brace_r, body_color, cap_color);
                    push_tube(out, ot, it, brace_r, body_color, cap_color);
                    push_tube(out, it, ib, brace_r, body_color, cap_color);
                }
            }
            viz_core::PipeKind::Ladder => {
                let p0 = pipe.p0();
                let p1 = pipe.p1();
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let len = dx.hypot(dy);
                let (ux, uy) = if len > 0.05 {
                    (dx / len, dy / len)
                } else {
                    (1.0, 0.0)
                };
                let hw = (tw * 0.5).max(0.20);
                let cx = 0.5 * (p0[0] + p1[0]);
                let cy = 0.5 * (p0[1] + p1[1]);
                let z_top = pipe.z;
                let z_bot = (pipe.z - pipe.ladder_height).max(0.0);
                let l0 = [cx - ux * hw, cy - uy * hw];
                let l1 = [cx + ux * hw, cy + uy * hw];
                push_tube(
                    out,
                    [l0[0], l0[1], z_bot],
                    [l0[0], l0[1], z_top],
                    main_r,
                    body_color,
                    cap_color,
                );
                push_tube(
                    out,
                    [l1[0], l1[1], z_bot],
                    [l1[0], l1[1], z_top],
                    main_r,
                    body_color,
                    cap_color,
                );
                for rz in pipe.ladder_rung_z_levels() {
                    push_tube(
                        out,
                        [l0[0], l0[1], rz],
                        [l1[0], l1[1], rz],
                        brace_r,
                        body_color,
                        cap_color,
                    );
                }
            }
            viz_core::PipeKind::Boom => {
                let cx = pipe.x_min;
                let cy = pipe.y;
                let h = pipe.ladder_height.clamp(0.3, 12.0);
                // Heavy base cross/plate at Z=0..0.04
                push_tube(
                    out,
                    [cx - 0.30, cy, 0.02],
                    [cx + 0.30, cy, 0.02],
                    0.025,
                    cap_color,
                    cap_color,
                );
                push_tube(
                    out,
                    [cx, cy - 0.30, 0.02],
                    [cx, cy + 0.30, 0.02],
                    0.025,
                    cap_color,
                    cap_color,
                );
                // Vertical mast
                push_tube(
                    out,
                    [cx, cy, 0.02],
                    [cx, cy, h],
                    main_r * 1.15,
                    body_color,
                    cap_color,
                );
                let hw = (tw * 0.5).max(0.25);
                for rz in pipe.ladder_rung_z_levels() {
                    push_tube(
                        out,
                        [cx - hw, cy, rz],
                        [cx + hw, cy, rz],
                        brace_r,
                        body_color,
                        cap_color,
                    );
                }
            }
        }
    }
}

pub fn build_fixtures_mesh_subset(
    fixtures: &[ResolvedFixture],
    indices: &[usize],
    selected_channel: Option<u32>,
) -> Vec<FixtureVertex> {
    let mut verts = Vec::with_capacity(indices.len() * 140);
    for &idx in indices {
        let Some(f) = fixtures.get(idx) else {
            continue;
        };
        let (body_color, lens_color, lens_emissive) = fixture_colors(f, selected_channel);

        match f.shape {
            FixtureShape::MovingHead => {
                // Fixed base + FRONT indicator strip (+Y) + rear LCD panel (-Y) + yoke (Pan) + head (Tilt)
                let base_m = mat4_mul(
                    mat4_translation(f.position),
                    orientation_matrix(f.orientation),
                );
                push_box(
                    &mut verts,
                    base_m,
                    [0.16, 0.14, 0.06],
                    [0.0, 0.0, 0.22],
                    body_color,
                    0.0,
                );
                // Subtle FRONT orientation indicator bar on +Y face (+Tilt side)
                push_box(
                    &mut verts,
                    base_m,
                    [0.09, 0.008, 0.014],
                    [0.0, 0.144, 0.22],
                    [0.85, 0.55, 0.15],
                    0.35,
                );
                // Rear LCD / DMX connector panel on -Y face
                push_box(
                    &mut verts,
                    base_m,
                    [0.055, 0.006, 0.022],
                    [0.0, -0.143, 0.22],
                    [0.22, 0.45, 0.65],
                    0.25,
                );

                // Yoke rotating in Pan (-pan_deg around Z to match atan2(lx, ly))
                let yoke_m = mat4_mul(base_m, mat4_rot_z(-f.pan_deg.to_radians()));
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.025, 0.035, 0.14],
                    [0.14, 0.0, 0.08],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.025, 0.035, 0.14],
                    [-0.14, 0.0, 0.08],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.16, 0.04, 0.025],
                    [0.0, 0.0, 0.17],
                    body_color,
                    0.0,
                );

                // Head tilting around X
                let head_m = mat4_mul(yoke_m, mat4_rot_x(f.tilt_deg.to_radians()));
                push_cylinder_z(
                    &mut verts,
                    head_m,
                    -0.16,
                    0.16,
                    0.10,
                    0.09,
                    12,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
            }
            FixtureShape::Par64 => {
                // Pro 3D PAR 64 Long Nose (Ø220mm × L420mm) + vertical yoke + 245mm square gel frame
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.17,
                    0.17,
                    0.11,
                    0.11,
                    16,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                push_cylinder_z(
                    &mut verts, m, 0.17, 0.25, 0.11, 0.072, 14, body_color, body_color, 0.0,
                );
                let frame_r = 0.123;
                let bar_t = 0.012;
                let frame_z = -0.174;
                push_box(
                    &mut verts,
                    m,
                    [frame_r, bar_t, 0.008],
                    [0.0, frame_r - bar_t, frame_z],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [frame_r, bar_t, 0.008],
                    [0.0, -(frame_r - bar_t), frame_z],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bar_t, frame_r, 0.008],
                    [frame_r - bar_t, 0.0, frame_z],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bar_t, frame_r, 0.008],
                    [-(frame_r - bar_t), 0.0, frame_z],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.018, 0.135],
                    [0.126, 0.0, 0.13],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.018, 0.135],
                    [-0.126, 0.0, 0.13],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.136, 0.018, 0.012],
                    [0.0, 0.0, 0.27],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Pinspot => {
                // F1 (PAR 36 Pinspot, Ø110mm × L170mm) + rear 6V transformer block + vertical U-yoke
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.085,
                    0.075,
                    0.055,
                    0.055,
                    14,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                // Rear 6V transformer housing
                push_box(
                    &mut verts,
                    m,
                    [0.044, 0.044, 0.038],
                    [0.0, 0.0, 0.105],
                    body_color,
                    0.0,
                );
                // Fine vertical U-yoke
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.007, 0.012, 0.085],
                    [0.066, 0.0, 0.08],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.007, 0.012, 0.085],
                    [-0.066, 0.0, 0.08],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.073, 0.012, 0.008],
                    [0.0, 0.0, 0.165],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Beamlight => {
                // Vectorworks-style BT 250W (24V/250W parabolic beamlight):
                // wide flared parabolic dish (Ø260mm × L175mm) + central lamp-shield cap +
                // rear 24V transformer box + front square gel frame + wide vertical U-yoke
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                // Front parabolic flare (opening Ø260mm at z=-0.095 -> mid Ø205mm at z=0.015)
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.095,
                    0.015,
                    0.130,
                    0.102,
                    18,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                // Rear parabolic taper (mid Ø205mm at z=0.015 -> back Ø116mm at z=0.080)
                push_cylinder_z(
                    &mut verts, m, 0.015, 0.080, 0.102, 0.058, 16, body_color, body_color, 0.0,
                );
                // Central lamp-shield cap in front of the emissive face (dark cup that causes the center dark spot)
                let cap_color = [
                    body_color[0] * 0.65,
                    body_color[1] * 0.65,
                    body_color[2] * 0.65,
                ];
                push_cylinder_z(
                    &mut verts, m, -0.108, -0.090, 0.030, 0.034, 12, cap_color, cap_color, 0.0,
                );
                // Rear 24V transformer housing
                push_box(
                    &mut verts,
                    m,
                    [0.068, 0.064, 0.048],
                    [0.0, 0.0, 0.120],
                    body_color,
                    0.0,
                );
                // Front square gel-frame holder (270mm × 270mm)
                let fr = 0.138;
                let bt = 0.012;
                let fz = -0.100;
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.008],
                    [0.0, fr - bt, fz],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.008],
                    [0.0, -(fr - bt), fz],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.008],
                    [fr - bt, 0.0, fz],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.008],
                    [-(fr - bt), 0.0, fz],
                    body_color,
                    0.0,
                );
                // Wide vertical U-yoke
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.018, 0.145],
                    [0.146, 0.0, 0.125],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.018, 0.145],
                    [-0.146, 0.0, 0.125],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.156, 0.018, 0.012],
                    [0.0, 0.0, 0.275],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Pc => {
                // Pro 3D PC theatrical box (scaled for 500W / 1kW / 2kW) + top vent hood + vertical yoke + gel frame + convex lens
                let (bs, _) = f.physical_scale;
                let (yoke_raw, head_raw) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                let s_m = mat4_scale(bs, bs, bs);
                let yoke_m = mat4_mul(yoke_raw, s_m);
                let m = mat4_mul(head_raw, s_m);
                push_box(
                    &mut verts,
                    m,
                    [0.115, 0.115, 0.16],
                    [0.0, 0.0, 0.02],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.095, 0.022, 0.12],
                    [0.0, 0.13, 0.04],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.06, 0.014, 0.025],
                    [0.0, -0.02, 0.195],
                    body_color,
                    0.0,
                );
                let fr = 0.115;
                let bt = 0.011;
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.008],
                    [0.0, fr - bt, -0.15],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.008],
                    [0.0, -(fr - bt), -0.15],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.008],
                    [fr - bt, 0.0, -0.15],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.008],
                    [-(fr - bt), 0.0, -0.15],
                    body_color,
                    0.0,
                );
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.152,
                    -0.125,
                    0.082,
                    0.092,
                    14,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.016, 0.13],
                    [0.132, 0.0, 0.09],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.016, 0.13],
                    [-0.132, 0.0, 0.09],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.142, 0.016, 0.012],
                    [0.0, 0.0, 0.225],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Fresnel => {
                // Pro 3D Fresnel (scaled for 1kW / 5kW) + chimney + stepped concentric Fresnel lens + vertical yoke
                let (bs, _) = f.physical_scale;
                let (yoke_raw, head_raw) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                let s_m = mat4_scale(bs, bs, bs);
                let yoke_m = mat4_mul(yoke_raw, s_m);
                let m = mat4_mul(head_raw, s_m);
                push_box(
                    &mut verts,
                    m,
                    [0.128, 0.128, 0.14],
                    [0.0, 0.0, 0.01],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.105, 0.026, 0.105],
                    [0.0, 0.145, 0.02],
                    body_color,
                    0.0,
                );
                let fr = 0.128;
                let bt = 0.012;
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.009],
                    [0.0, fr - bt, -0.14],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.009],
                    [0.0, -(fr - bt), -0.14],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.009],
                    [fr - bt, 0.0, -0.14],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.009],
                    [-(fr - bt), 0.0, -0.14],
                    body_color,
                    0.0,
                );
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.142,
                    -0.125,
                    0.098,
                    0.102,
                    16,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.150,
                    -0.138,
                    0.058,
                    0.064,
                    14,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.016, 0.125],
                    [0.144, 0.0, 0.08],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.016, 0.125],
                    [-0.144, 0.0, 0.08],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.154, 0.016, 0.012],
                    [0.0, 0.0, 0.21],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Profile => {
                // Pro 3D Profile / Découpe (613SX/614SX 1kW vs 713SX/714SX 2kW; short vs long barrel) + vertical yoke
                let (bs, br) = f.physical_scale;
                let (yoke_raw, head_raw) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                let s_m = mat4_scale(bs, bs, bs);
                let yoke_m = mat4_mul(yoke_raw, s_m);
                let m = mat4_mul(head_raw, s_m);
                let barrel_len = 0.28 * br;
                let front_z = -0.02 - barrel_len;
                push_cylinder_z(
                    &mut verts, m, 0.06, 0.26, 0.092, 0.072, 14, body_color, body_color, 0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.055, 0.014, 0.025],
                    [0.0, 0.0, 0.28],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.105, 0.105, 0.05],
                    [0.0, 0.0, 0.02],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.045, 0.012, 0.008],
                    [0.135, 0.0, 0.02],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.045, 0.012, 0.008],
                    [-0.135, 0.0, 0.02],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.012, 0.045, 0.008],
                    [0.0, 0.135, 0.02],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.012, 0.045, 0.008],
                    [0.0, -0.135, 0.02],
                    body_color,
                    0.0,
                );
                push_cylinder_z(
                    &mut verts,
                    m,
                    front_z,
                    -0.02,
                    0.068,
                    0.082,
                    14,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
                let fr = 0.095;
                let bt = 0.010;
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.008],
                    [0.0, fr - bt, front_z - 0.005],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [fr, bt, 0.008],
                    [0.0, -(fr - bt), front_z - 0.005],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.008],
                    [fr - bt, 0.0, front_z - 0.005],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [bt, fr, 0.008],
                    [-(fr - bt), 0.0, front_z - 0.005],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.018, 0.14],
                    [0.125, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.010, 0.018, 0.14],
                    [-0.125, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.135, 0.018, 0.012],
                    [0.0, 0.0, 0.245],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Cyc => {
                // Pro 3D Asymmetric Cycliode (ADB ACP 1001 style: 0.44×0.30×0.24 m) + wide reflector + vertical yoke
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                // Main wide trough body
                push_box(
                    &mut verts,
                    m,
                    [0.22, 0.14, 0.085],
                    [0.0, 0.0, 0.03],
                    body_color,
                    0.0,
                );
                // Asymmetric offset rear reflector hump (+Y side)
                push_box(
                    &mut verts,
                    m,
                    [0.21, 0.085, 0.065],
                    [0.0, 0.055, 0.115],
                    body_color,
                    0.0,
                );
                // Wide glowing asymmetric reflector aperture
                push_box(
                    &mut verts,
                    m,
                    [0.195, 0.115, 0.010],
                    [0.0, 0.0, -0.056],
                    lens_color,
                    lens_emissive,
                );
                // Front safety grille bars & gel frame rails
                push_box(
                    &mut verts,
                    m,
                    [0.225, 0.010, 0.010],
                    [0.0, 0.135, -0.062],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.225, 0.010, 0.010],
                    [0.0, -0.135, -0.062],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.20, 0.004, 0.004],
                    [0.0, 0.0, -0.065],
                    body_color,
                    0.0,
                );
                // Vertical U-yoke
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.012, 0.020, 0.14],
                    [0.238, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.012, 0.020, 0.14],
                    [-0.238, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.250, 0.020, 0.014],
                    [0.0, 0.0, 0.24],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Fogger => {
                // Pro 3D Smoke / Fog machine (0.46×0.28×0.24 m, floor-oriented by yaw, no light beam)
                let m = mat4_mul(
                    mat4_translation(f.position),
                    orientation_matrix(f.orientation),
                );
                // Main metal body
                push_box(
                    &mut verts,
                    m,
                    [0.14, 0.23, 0.11],
                    [0.0, 0.0, 0.11],
                    body_color,
                    0.0,
                );
                // Translucent blue-gray fluid tank recessed at rear (-Y)
                push_box(
                    &mut verts,
                    m,
                    [0.10, 0.065, 0.095],
                    [0.0, -0.145, 0.13],
                    [0.28, 0.48, 0.68],
                    0.12,
                );
                // Top carry handle
                push_box(
                    &mut verts,
                    m,
                    [0.014, 0.11, 0.014],
                    [0.0, 0.02, 0.245],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.014, 0.014, 0.025],
                    [0.0, -0.08, 0.23],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.014, 0.014, 0.025],
                    [0.0, 0.12, 0.23],
                    body_color,
                    0.0,
                );
                // Front metallic output nozzle (+Y)
                push_box(
                    &mut verts,
                    m,
                    [0.032, 0.045, 0.032],
                    [0.0, 0.26, 0.12],
                    [0.45, 0.47, 0.50],
                    0.0,
                );
                // Status LED (amber when firing fog, subtle green when ready)
                let (led_c, led_e) = if f.fog_output > 0.05 {
                    ([0.95, 0.65, 0.15], 0.8 + f.fog_output * 0.6)
                } else {
                    ([0.20, 0.75, 0.35], 0.4)
                };
                push_box(
                    &mut verts,
                    m,
                    [0.014, 0.008, 0.014],
                    [0.09, 0.232, 0.17],
                    led_c,
                    led_e,
                );
            }
            FixtureShape::Hazer => {
                // Pro 3D Tour Hazer flight-case (0.48×0.36×0.32 m, floor-oriented by yaw, no light beam)
                let m = mat4_mul(
                    mat4_translation(f.position),
                    orientation_matrix(f.orientation),
                );
                // Flight-case body
                push_box(
                    &mut verts,
                    m,
                    [0.24, 0.18, 0.16],
                    [0.0, 0.0, 0.16],
                    body_color,
                    0.0,
                );
                // Metallic silver/gray corner rails
                let rail = [0.42, 0.44, 0.48];
                push_box(
                    &mut verts,
                    m,
                    [0.245, 0.012, 0.012],
                    [0.0, 0.18, 0.315],
                    rail,
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.245, 0.012, 0.012],
                    [0.0, -0.18, 0.315],
                    rail,
                    0.0,
                );
                // Front air deflector / vent grille (+Y)
                push_box(
                    &mut verts,
                    m,
                    [0.16, 0.018, 0.09],
                    [0.0, 0.185, 0.20],
                    [0.10, 0.11, 0.13],
                    0.0,
                );
                push_box(
                    &mut verts,
                    m,
                    [0.16, 0.04, 0.008],
                    [0.0, 0.205, 0.26],
                    rail,
                    0.0,
                );
                // Status LED (cyan when hazing, subtle green when ready)
                let (led_c, led_e) = if f.fog_output > 0.05 {
                    ([0.25, 0.85, 0.95], 0.8 + f.fog_output * 0.6)
                } else {
                    ([0.20, 0.75, 0.35], 0.4)
                };
                push_box(
                    &mut verts,
                    m,
                    [0.016, 0.008, 0.016],
                    [-0.18, 0.182, 0.26],
                    led_c,
                    led_e,
                );
            }
            FixtureShape::Blinder4 => {
                // Pro 3D 4-Lite DWE Blinder (0.44×0.44×0.14 m) with 2×2 glowing PAR 36 pods + heavy vertical yoke
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                push_box(
                    &mut verts,
                    m,
                    [0.22, 0.22, 0.055],
                    [0.0, 0.0, 0.03],
                    body_color,
                    0.0,
                );
                // 2×2 PAR 36 lamp pods
                for sx in [-0.105f32, 0.105] {
                    for sy in [-0.105f32, 0.105] {
                        let pod_m = mat4_mul(m, mat4_translation([sx, sy, 0.0]));
                        push_cylinder_z(
                            &mut verts,
                            pod_m,
                            -0.065,
                            0.01,
                            0.082,
                            0.088,
                            12,
                            body_color,
                            lens_color,
                            lens_emissive,
                        );
                    }
                }
                // Heavy U-yoke (stays vertical on pipe)
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.014, 0.022, 0.14],
                    [0.242, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.014, 0.022, 0.14],
                    [-0.242, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.256, 0.022, 0.014],
                    [0.0, 0.0, 0.24],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::LedBar => {
                // Pro 3D 1.00 m Linear RGBW LED Bar + 8 distinct LED emitter lenses + vertical end trunnions
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                // Main 1 m aluminum extrusion
                push_box(
                    &mut verts,
                    m,
                    [0.50, 0.045, 0.052],
                    [0.0, 0.0, 0.02],
                    body_color,
                    0.0,
                );
                // 8 circular LED emitter optics along X
                for i in 0..8 {
                    let x = -0.42 + (i as f32) * (0.84 / 7.0);
                    let cell_m = mat4_mul(m, mat4_translation([x, 0.0, 0.0]));
                    push_cylinder_z(
                        &mut verts,
                        cell_m,
                        -0.042,
                        -0.015,
                        0.032,
                        0.036,
                        10,
                        body_color,
                        lens_color,
                        lens_emissive,
                    );
                }
                // Dual end-trunnion brackets (stay vertical on pipe/floor)
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.012, 0.022, 0.085],
                    [0.515, 0.0, 0.07],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.012, 0.022, 0.085],
                    [-0.515, 0.0, 0.07],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::Strobe => {
                // Pro 3D Strobe (0.44×0.24×0.18 m) + heatsink + vertical yoke + central linear flash tube
                let (yoke_m, m) =
                    conventional_yoke_and_head_matrices(f.position, f.direction, f.orientation);
                push_box(
                    &mut verts,
                    m,
                    [0.22, 0.11, 0.075],
                    [0.0, 0.0, 0.055],
                    body_color,
                    0.0,
                );
                // Recessed reflector surround
                push_box(
                    &mut verts,
                    m,
                    [0.205, 0.095, 0.012],
                    [0.0, 0.0, -0.022],
                    body_color,
                    0.0,
                );
                // Bright central linear flash tube
                push_box(
                    &mut verts,
                    m,
                    [0.185, 0.032, 0.012],
                    [0.0, 0.0, -0.035],
                    lens_color,
                    lens_emissive,
                );
                // U-yoke (stays vertical on pipe)
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.012, 0.020, 0.11],
                    [0.238, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.012, 0.020, 0.11],
                    [-0.238, 0.0, 0.10],
                    body_color,
                    0.0,
                );
                push_box(
                    &mut verts,
                    yoke_m,
                    [0.250, 0.020, 0.012],
                    [0.0, 0.0, 0.21],
                    body_color,
                    0.0,
                );
            }
            FixtureShape::LedPar | FixtureShape::Laser | FixtureShape::Generic => {
                // Conventional Dimmer / LED PAR: tapered cylindrical body aimed at focus_point
                let m = aim_matrix_oriented(f.position, f.direction, f.orientation);
                push_cylinder_z(
                    &mut verts,
                    m,
                    -0.14,
                    0.18,
                    0.11,
                    0.085,
                    12,
                    body_color,
                    lens_color,
                    lens_emissive,
                );
            }
        }
    }
    verts
}

/// Resolve the world-space beam origin, forward start offset, and initial cone
/// radius for a fixture (using the articulated GDTF lens when available).
pub fn resolve_beam_origin_and_radius(
    f: &ResolvedFixture,
    models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    quality: FixtureModelQuality,
) -> ([f32; 3], f32, f32) {
    if quality != FixtureModelQuality::Procedural {
        if let Some(gdtf_id) = f.gdtf.as_ref().filter(|s| !s.is_empty()) {
            if let Some(model) = models.get(&(gdtf_id.clone(), quality)) {
                let id = [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ];
                let head_m = compute_part_world_matrix(f, model, PartRole::Lens, id);
                let origin = xform_point(head_m, model.beam_offset);
                return (origin, 0.0, model.beam_radius.max(0.02));
            }
        }
    }
    (f.position, 0.16, 0.09)
}

/// Clip a 2D convex polygon against half-plane `u * nx + v * ny <= d` (Sutherland–Hodgman).
pub fn clip_polygon_half_plane(poly: &[[f32; 2]], plane: [f32; 4]) -> Vec<[f32; 2]> {
    if poly.is_empty() || plane[3] <= 0.5 {
        return poly.to_vec();
    }
    let [nx, ny, d, _] = plane;
    let eval = |p: [f32; 2]| p[0] * nx + p[1] * ny - d;
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let da = eval(a);
        let db = eval(b);
        let in_a = da <= 1e-5;
        let in_b = db <= 1e-5;
        if in_a {
            out.push(a);
        }
        if in_a != in_b {
            let denom = da - db;
            if denom.abs() > 1e-6 {
                let t = (da / denom).clamp(0.0, 1.0);
                out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
    }
    out
}

/// If the segment `a -> b` crosses the stage floor rectangle (`z = 0`, `|x| <= w/2`, `|y| <= d/2`),
/// returns `Some((hit_pos, t))` where `t` in `(0.0, 1.0)` is the fraction along `a -> b`.
pub fn clip_segment_to_stage_floor(
    a: [f32; 3],
    b: [f32; 3],
    stage_bounds: Option<[f32; 2]>,
) -> Option<([f32; 3], f32)> {
    let [w, d] = stage_bounds?;
    if w <= 0.0 || d <= 0.0 {
        return None;
    }
    let az = a[2];
    let bz = b[2];
    if !((az > 0.0 && bz < 0.0) || (az < 0.0 && bz > 0.0)) {
        return None;
    }
    let t = az / (az - bz);
    if !(t > 0.0 && t < 1.0) {
        return None;
    }
    let hx = a[0] + (b[0] - a[0]) * t;
    let hy = a[1] + (b[1] - a[1]) * t;
    if hx.abs() <= w * 0.5 && hy.abs() <= d * 0.5 {
        Some(([hx, hy, 0.0], t))
    } else {
        None
    }
}

/// Build additive volumetric cones for atmospheric fog.
pub fn build_beams_mesh(
    fixtures: &[ResolvedFixture],
    fog_density: f32,
    stage_bounds: Option<[f32; 2]>,
    models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    quality: FixtureModelQuality,
    gobo_layer_fn: impl Fn(&GoboWheelState) -> u32,
    light_slot_fn: impl Fn(usize, usize) -> i32,
) -> Vec<BeamVertex> {
    if fog_density <= 0.005 {
        return Vec::new();
    }
    let sides = 20usize;
    let mut verts = Vec::with_capacity(fixtures.len() * sides * 6);

    for (fi, f) in fixtures.iter().enumerate() {
        if f.intensity <= 0.005 {
            continue;
        }
        let dir = normalize3(f.direction);
        if dir == [0.0, 0.0, 0.0] {
            continue;
        }
        let (beam_origin, start_offset, r0) = resolve_beam_origin_and_radius(f, models, quality);
        // Beam length to floor (z = 0) or 14 m if aimed upward
        let raw_len = if dir[2] < -0.05 && beam_origin[2] > 0.05 {
            (beam_origin[2] / -dir[2]).clamp(0.5, 22.0)
        } else {
            14.0
        };
        if raw_len <= start_offset + 0.1 {
            continue;
        }
        let cone_len = raw_len - start_offset;
        let ratio = f.beam_ratio.clamp(1.0, 4.0);
        let half_x = (f.beam_angle_deg * 0.5).clamp(1.0, 65.0).to_radians();
        let half_y = (f.beam_angle_deg * ratio * 0.5)
            .clamp(1.0, 75.0)
            .to_radians();
        let rx1 = r0 + cone_len * half_x.tan();
        let ry1 = r0 + cone_len * half_y.tan();

        let base_aim = aim_matrix_oriented(beam_origin, dir, f.orientation);
        let m = if f.beam_rotation_deg.abs() > 0.01 {
            mat4_mul(base_aim, mat4_rot_z(f.beam_rotation_deg.to_radians()))
        } else {
            base_aim
        };
        let z0 = -start_offset;
        let z1 = -(start_offset + cone_len);
        // Scale volumetric beam density gently by fixture luminous power
        let beam_gain = f.photometric_gain.max(0.1).powf(0.55);
        let alpha0 = (f.intensity * fog_density * beam_gain).clamp(0.0, 1.0);
        let alpha1 = 0.0f32;
        let gobo_layer1 = gobo_layer_fn(&f.gobos[0]) as f32;
        let (rot1_s, rot1_c) = f.gobos[0].rot_rad.sin_cos();
        let gobo_layer2 = gobo_layer_fn(&f.gobos[1]) as f32;
        let (rot2_s, rot2_c) = f.gobos[1].rot_rad.sin_cos();

        // Linear 1 m LED Bar: emit 8 individual emitter cones aligned with the 8 LED lenses
        if f.shape == FixtureShape::LedBar {
            let cell_sides = 12usize;
            let cell_r0 = 0.032f32;
            let cell_z0 = -0.042f32;
            let cell_len = (raw_len - 0.042).max(0.2);
            let cell_z1 = -(0.042 + cell_len);
            let cell_r1 = cell_r0 + cell_len * half_x.tan();
            let cell_alpha0 = (alpha0 * 0.42).clamp(0.0, 1.0);
            let cell_slope = (cell_r1 - cell_r0) / cell_len;
            let cell_step = std::f32::consts::TAU / cell_sides as f32;
            for c_idx in 0..8 {
                let cx = -0.42 + (c_idx as f32) * (0.84 / 7.0);
                for i in 0..cell_sides {
                    let a0 = i as f32 * cell_step;
                    let a1 = (i + 1) as f32 * cell_step;
                    let (s0, c0) = a0.sin_cos();
                    let (s1, c1) = a1.sin_cos();
                    let n0 = xform_dir(m, normalize3([c0, s0, cell_slope]));
                    let n1 = xform_dir(m, normalize3([c1, s1, cell_slope]));
                    let p00 = xform_point(m, [cx + c0 * cell_r0, s0 * cell_r0, cell_z0]);
                    let p10 = xform_point(m, [cx + c1 * cell_r0, s1 * cell_r0, cell_z0]);
                    let raw_p01 = xform_point(m, [cx + c0 * cell_r1, s0 * cell_r1, cell_z1]);
                    let raw_p11 = xform_point(m, [cx + c1 * cell_r1, s1 * cell_r1, cell_z1]);
                    let (p01, a01) = match clip_segment_to_stage_floor(p00, raw_p01, stage_bounds) {
                        Some((hit, t)) => (hit, cell_alpha0 + (alpha1 - cell_alpha0) * t),
                        None => (raw_p01, alpha1),
                    };
                    let (p11, a11) = match clip_segment_to_stage_floor(p10, raw_p11, stage_bounds) {
                        Some((hit, t)) => (hit, cell_alpha0 + (alpha1 - cell_alpha0) * t),
                        None => (raw_p11, alpha1),
                    };
                    let uv0 = [0.0, 0.0, 0.0];
                    let lidx = light_slot_fn(fi, c_idx / 2) as f32;
                    let v00 = BeamVertex {
                        pos: p00,
                        normal: n0,
                        color: f.color,
                        alpha: cell_alpha0,
                        gobo_uv: uv0,
                        gobo2_uv: uv0,
                        light_idx: lidx,
                    };
                    let v10 = BeamVertex {
                        pos: p10,
                        normal: n1,
                        color: f.color,
                        alpha: cell_alpha0,
                        gobo_uv: uv0,
                        gobo2_uv: uv0,
                        light_idx: lidx,
                    };
                    let v01 = BeamVertex {
                        pos: p01,
                        normal: n0,
                        color: f.color,
                        alpha: a01,
                        gobo_uv: uv0,
                        gobo2_uv: uv0,
                        light_idx: lidx,
                    };
                    let v11 = BeamVertex {
                        pos: p11,
                        normal: n1,
                        color: f.color,
                        alpha: a11,
                        gobo_uv: uv0,
                        gobo2_uv: uv0,
                        light_idx: lidx,
                    };
                    verts.push(v00);
                    verts.push(v01);
                    verts.push(v11);
                    verts.push(v00);
                    verts.push(v11);
                    verts.push(v10);
                }
            }
            continue;
        }

        // Asymmetric Cycliode (ADB ACP 1001): truncated rectangular pyramid with sharp (+Y) and soft (-Y) edges
        if f.shape == FixtureShape::Cyc {
            let (_, cyc_aim) = conventional_yoke_and_head_matrices(beam_origin, dir, f.orientation);
            let cm = if f.beam_rotation_deg.abs() > 0.01 {
                mat4_mul(cyc_aim, mat4_rot_z(f.beam_rotation_deg.to_radians()))
            } else {
                cyc_aim
            };
            let cz0 = -0.056f32;
            let clen = (raw_len - 0.056).max(0.3);
            let cz1 = -(0.056 + clen);
            // Horizontal wide spread (rx) and asymmetric vertical spread (sharp +Y, soft -Y)
            let hy_half = half_x;
            let hx_half = (hy_half.tan() * f.beam_ratio.clamp(1.0, 3.0))
                .atan()
                .min(1.38);
            let hx0 = 0.195f32;
            let hy0 = 0.115f32;
            let hx1 = hx0 + clen * hx_half.tan();
            let hy1_sharp = hy0 + clen * (hy_half * 0.65).tan();
            let hy1_soft = hy0 + clen * (hy_half * 1.15).tan();

            // 4 corners in CCW order: (+X,+Y sharp), (-X,+Y sharp), (-X,-Y soft), (+X,-Y soft)
            let near = [
                [hx0, hy0, cz0],
                [-hx0, hy0, cz0],
                [-hx0, -hy0, cz0],
                [hx0, -hy0, cz0],
            ];
            let far = [
                [hx1, hy1_sharp, cz1],
                [-hx1, hy1_sharp, cz1],
                [-hx1, -hy1_soft, cz1],
                [hx1, -hy1_soft, cz1],
            ];
            // Sharp edge (+Y) is crisp & brighter; soft edge (-Y) fades gently
            let edge_alpha = [
                (alpha0 * 0.68).clamp(0.0, 1.0),
                (alpha0 * 0.68).clamp(0.0, 1.0),
                (alpha0 * 0.28).clamp(0.0, 1.0),
                (alpha0 * 0.28).clamp(0.0, 1.0),
            ];
            let uv0 = [0.0, 0.0, 0.0];
            for i in 0..4 {
                let j = (i + 1) % 4;
                let p00 = xform_point(cm, near[i]);
                let p10 = xform_point(cm, near[j]);
                let raw_p01 = xform_point(cm, far[i]);
                let raw_p11 = xform_point(cm, far[j]);
                let (p01, a01) = match clip_segment_to_stage_floor(p00, raw_p01, stage_bounds) {
                    Some((hit, t)) => (hit, edge_alpha[i] + (alpha1 - edge_alpha[i]) * t),
                    None => (raw_p01, alpha1),
                };
                let (p11, a11) = match clip_segment_to_stage_floor(p10, raw_p11, stage_bounds) {
                    Some((hit, t)) => (hit, edge_alpha[j] + (alpha1 - edge_alpha[j]) * t),
                    None => (raw_p11, alpha1),
                };
                let n = normalize3(cross3(sub3(raw_p01, p00), sub3(p10, p00)));
                let lidx = light_slot_fn(fi, 0) as f32;
                let v00 = BeamVertex {
                    pos: p00,
                    normal: n,
                    color: f.color,
                    alpha: edge_alpha[i],
                    gobo_uv: uv0,
                    gobo2_uv: uv0,
                    light_idx: lidx,
                };
                let v10 = BeamVertex {
                    pos: p10,
                    normal: n,
                    color: f.color,
                    alpha: edge_alpha[j],
                    gobo_uv: uv0,
                    gobo2_uv: uv0,
                    light_idx: lidx,
                };
                let v01 = BeamVertex {
                    pos: p01,
                    normal: n,
                    color: f.color,
                    alpha: a01,
                    gobo_uv: uv0,
                    gobo2_uv: uv0,
                    light_idx: lidx,
                };
                let v11 = BeamVertex {
                    pos: p11,
                    normal: n,
                    color: f.color,
                    alpha: a11,
                    gobo_uv: uv0,
                    gobo2_uv: uv0,
                    light_idx: lidx,
                };
                verts.push(v00);
                verts.push(v01);
                verts.push(v11);
                verts.push(v00);
                verts.push(v11);
                verts.push(v10);
            }
            continue;
        }

        let step = std::f32::consts::TAU / sides as f32;
        let mut ring: Vec<[f32; 2]> = (0..sides)
            .map(|i| {
                let a = i as f32 * step;
                let (s, c) = a.sin_cos();
                [c, s]
            })
            .collect();
        if f.shutters.is_active() {
            for plane in f.shutters.half_planes() {
                ring = clip_polygon_half_plane(&ring, plane);
                if ring.len() < 3 {
                    break;
                }
            }
        }
        let area2: f32 = if ring.len() >= 3 {
            (0..ring.len())
                .map(|i| {
                    let a = ring[i];
                    let b = ring[(i + 1) % ring.len()];
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum::<f32>()
                .abs()
        } else {
            0.0
        };
        if ring.len() < 3 || area2 < 1e-3 {
            continue;
        }
        let slope = ((rx1 + ry1) * 0.5 - r0) / cone_len;
        let n_pts = ring.len();
        for i in 0..n_pts {
            let [c0, s0] = ring[i];
            let [c1, s1] = ring[(i + 1) % n_pts];

            let n0_local = normalize3([c0, s0, slope]);
            let n1_local = normalize3([c1, s1, slope]);
            let n0 = xform_dir(m, n0_local);
            let n1 = xform_dir(m, n1_local);

            let p00 = xform_point(m, [c0 * r0, s0 * r0, z0]);
            let p10 = xform_point(m, [c1 * r0, s1 * r0, z0]);
            let raw_p01 = xform_point(m, [c0 * rx1, s0 * ry1, z1]);
            let raw_p11 = xform_point(m, [c1 * rx1, s1 * ry1, z1]);
            let (p01, a01) = match clip_segment_to_stage_floor(p00, raw_p01, stage_bounds) {
                Some((hit, t)) => (hit, alpha0 + (alpha1 - alpha0) * t),
                None => (raw_p01, alpha1),
            };
            let (p11, a11) = match clip_segment_to_stage_floor(p10, raw_p11, stage_bounds) {
                Some((hit, t)) => (hit, alpha0 + (alpha1 - alpha0) * t),
                None => (raw_p11, alpha1),
            };

            let uv0 = [
                c0 * rot1_c - s0 * rot1_s,
                c0 * rot1_s + s0 * rot1_c,
                gobo_layer1,
            ];
            let uv1 = [
                c1 * rot1_c - s1 * rot1_s,
                c1 * rot1_s + s1 * rot1_c,
                gobo_layer1,
            ];
            let uv2_0 = [
                c0 * rot2_c - s0 * rot2_s,
                c0 * rot2_s + s0 * rot2_c,
                gobo_layer2,
            ];
            let uv2_1 = [
                c1 * rot2_c - s1 * rot2_s,
                c1 * rot2_s + s1 * rot2_c,
                gobo_layer2,
            ];
            let lidx = light_slot_fn(fi, 0) as f32;
            let v00 = BeamVertex {
                pos: p00,
                normal: n0,
                color: f.color,
                alpha: alpha0,
                gobo_uv: uv0,
                gobo2_uv: uv2_0,
                light_idx: lidx,
            };
            let v10 = BeamVertex {
                pos: p10,
                normal: n1,
                color: f.color,
                alpha: alpha0,
                gobo_uv: uv1,
                gobo2_uv: uv2_1,
                light_idx: lidx,
            };
            let v01 = BeamVertex {
                pos: p01,
                normal: n0,
                color: f.color,
                alpha: a01,
                gobo_uv: uv0,
                gobo2_uv: uv2_0,
                light_idx: lidx,
            };
            let v11 = BeamVertex {
                pos: p11,
                normal: n1,
                color: f.color,
                alpha: a11,
                gobo_uv: uv1,
                gobo2_uv: uv2_1,
                light_idx: lidx,
            };

            verts.push(v00);
            verts.push(v01);
            verts.push(v11);
            verts.push(v00);
            verts.push(v11);
            verts.push(v10);
        }
    }
    verts
}

fn xform_dir(m: Mat4, d: [f32; 3]) -> [f32; 3] {
    let v = mat4_mul_vec4(m, [d[0], d[1], d[2], 0.0]);
    normalize3([v[0], v[1], v[2]])
}

/// Build a procedural 3D `SceneryMesh` for a parametric `Drapery` (pleated or flat,
/// supporting central `opening` split, smooth pleat normals, velvet/cyc/scrim materials).
pub fn build_drapery_mesh(d: &viz_core::Drapery) -> viz_core::SceneryMesh {
    let polylines = d.top_polylines_2d();
    let z_bot = d.z_bottom();
    let z_top = d.z_top.max(z_bot + 0.05);
    let mut vertices: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    for poly in polylines {
        if poly.len() < 2 {
            continue;
        }
        let base_v = vertices.len() as u32;
        let n_pts = poly.len();
        for (i, &pt) in poly.iter().enumerate() {
            let prev = poly[i.saturating_sub(1)];
            let next = poly[(i + 1).min(n_pts - 1)];
            let tx = next[0] - prev[0];
            let ty = next[1] - prev[1];
            let tlen = tx.hypot(ty);
            let nrm = if tlen > 1e-5 {
                [-ty / tlen, tx / tlen, 0.0]
            } else {
                [0.0, -1.0, 0.0]
            };
            vertices.push([pt[0], pt[1], z_bot]);
            normals.push(nrm);
            vertices.push([pt[0], pt[1], z_top]);
            normals.push(nrm);
        }
        for i in 0..(n_pts - 1) {
            let v0 = base_v + (i as u32) * 2;
            let v1 = v0 + 1;
            let v2 = v0 + 2;
            let v3 = v0 + 3;
            indices.extend_from_slice(&[v0, v2, v3, v0, v3, v1]);
        }
    }

    let base_color = crate::math::parse_hex_color(&d.color);
    let (roughness, opacity, transparent) = match d.kind {
        viz_core::DraperyKind::Cyc => (0.88, d.opacity.clamp(0.05, 1.0), d.opacity < 0.99),
        viz_core::DraperyKind::Scrim => (0.85, d.opacity.clamp(0.05, 0.85), true),
        _ => (0.95, d.opacity.clamp(0.05, 1.0), d.opacity < 0.99),
    };

    viz_core::SceneryMesh {
        name: d.name.clone(),
        layer: d.effective_layer().to_string(),
        vertices,
        normals,
        indices,
        color: base_color,
        material: Some(viz_core::SceneryMaterial {
            base_color,
            metallic: 0.0,
            roughness,
            emissive: [0.0, 0.0, 0.0],
            opacity,
            transparent,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{FixturePartMesh, Orientation};

    fn dummy_fixture(ch: u32, gdtf: Option<&str>, pan_deg: f32, tilt_deg: f32) -> ResolvedFixture {
        ResolvedFixture {
            id: format!("olc:{ch}"),
            channel_id: Some(ch),
            name: format!("Fix {ch}"),
            fixture_type: FixtureType::MovingHead,
            shape: FixtureShape::MovingHead,
            gdtf: gdtf.map(str::to_string),
            position: [1.0, 2.0, 5.0],
            focus_point: [1.0, 2.0, 0.0],
            orientation: Orientation::default(),
            direction: [0.0, 0.0, -1.0],
            pan_deg,
            tilt_deg,
            intensity: 0.8,
            strobe_boost: 1.0,
            color: [1.0, 0.5, 0.25],
            beam_angle_deg: 25.0,
            gate_angle_deg: 25.0,
            beam_inner_ratio: 0.32,
            center_hole: [0.0, 0.0],
            beam_ratio: 1.0,
            beam_rotation_deg: 0.0,
            shutters: Default::default(),
            soft_shutters: false,
            shutter_softness: 0.0,
            gobos: Default::default(),
            gobo_blur_lod: 0.0,
            prism: None,
            physical_scale: (1.0, 1.0),
            fog_output: 0.0,
            luminous_flux: 12500.0,
            photometric_gain: 1.0,
        }
    }

    fn dummy_model() -> FixtureModel3D {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let part = |role| FixturePartMesh {
            role,
            local_matrix: id,
            vertices: vec![[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
        };
        FixtureModel3D {
            parts: vec![
                part(PartRole::Base),
                part(PartRole::Yoke),
                part(PartRole::Head),
                part(PartRole::Lens),
            ],
            yoke_pivot: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, -0.15, 1.0],
            ],
            head_pivot: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, -0.25, 1.0],
            ],
            beam_offset: [0.0, 0.0, -0.1],
            beam_radius: 0.065,
            triangle_count: 4,
            ..Default::default()
        }
    }

    #[test]
    fn instancing_batches_gdtf_fixtures_and_falls_back_to_procedural() {
        let fixtures = vec![
            dummy_fixture(1, Some("gdtf-1"), 90.0, 30.0),
            dummy_fixture(2, Some("gdtf-1"), 0.0, 0.0),
            dummy_fixture(3, None, 0.0, 0.0),
        ];
        let mut models = HashMap::new();
        models.insert(
            ("gdtf-1".into(), FixtureModelQuality::Standard),
            Arc::new(dummy_model()),
        );

        let (proc_idx, batches) =
            build_fixture_instances(&fixtures, &models, FixtureModelQuality::Standard, Some(1));
        assert_eq!(proc_idx, vec![2]);
        assert_eq!(batches.len(), 4);
        let key = ("gdtf-1".to_string(), FixtureModelQuality::Standard);
        assert_eq!(batches[&(key.clone(), 0)].len(), 2);
        // Lens (part 3) has non-zero emissive while Base (part 0) has 0
        assert!(batches[&(key.clone(), 3)][0].emissive > 0.5);
        assert_eq!(batches[&(key.clone(), 0)][0].emissive, 0.0);

        // Yoke pan 90 deg rotates X axis onto -Y axis
        let yoke_inst = batches[&(key.clone(), 1)][0];
        assert!(yoke_inst.model_c0[0].abs() < 1e-5);
        assert!((yoke_inst.model_c0[1] - (-1.0)).abs() < 1e-5);
        // Yoke translation sits at fixture.z - 0.15 = 4.85
        assert!((yoke_inst.model_c3[2] - 4.85).abs() < 1e-5);

        // Procedural quality forces all fixtures onto procedural fallback
        let (proc_all, batches_empty) =
            build_fixture_instances(&fixtures, &models, FixtureModelQuality::Procedural, None);
        assert_eq!(proc_all, vec![0, 1, 2]);
        assert!(batches_empty.is_empty());

        // Beam origin for straight-down GDTF fixture sits at z = 5.0 - 0.15 - 0.25 - 0.10 = 4.50
        let (orig_down, start_off, r0) =
            resolve_beam_origin_and_radius(&fixtures[1], &models, FixtureModelQuality::Standard);
        assert!((orig_down[0] - 1.0).abs() < 1e-5);
        assert!((orig_down[1] - 2.0).abs() < 1e-5);
        assert!((orig_down[2] - 4.5).abs() < 1e-5);
        assert_eq!(start_off, 0.0);
        assert!((r0 - 0.065).abs() < 1e-5);

        // Beam origin for procedural fallback stays at fixture position with 0.16 offset
        let (orig_proc, off_proc, r_proc) =
            resolve_beam_origin_and_radius(&fixtures[1], &models, FixtureModelQuality::Procedural);
        assert_eq!(orig_proc, [1.0, 2.0, 5.0]);
        assert_eq!(off_proc, 0.16);
        assert_eq!(r_proc, 0.09);
    }

    #[test]
    fn aim_matrix_oriented_preserves_floor_fixture_roll() {
        // Floor-mounted fixture converted from Eos (rx=40, ry=180, rz=45) -> OLC (-135, 0, 140)
        let orient = Orientation {
            yaw: -135.0,
            pitch: 0.0,
            roll: 140.0,
        };
        let rot = orientation_matrix(orient);
        let dir = [-rot[2][0], -rot[2][1], -rot[2][2]];
        let m = aim_matrix_oriented([0.0, 0.0, 0.1], dir, orient);
        // Aiming along orientation's own beam must reproduce the exact rotation matrix (not upside-down)
        for c in 0..3 {
            for r in 0..3 {
                assert!(
                    (m[c][r] - rot[c][r]).abs() < 1e-4,
                    "mismatch at [{c}][{r}]: {} vs {}",
                    m[c][r],
                    rot[c][r]
                );
            }
        }
    }

    #[test]
    fn par64_builds_detailed_3d_mesh_and_elliptical_beam() {
        let mut par = dummy_fixture(10, None, 0.0, 0.0);
        par.fixture_type = FixtureType::Dimmer;
        par.shape = FixtureShape::Par64;
        par.position = [0.0, 0.0, 5.0];
        par.focus_point = [0.0, 0.0, 0.0];
        par.direction = [0.0, 0.0, -1.0];
        par.beam_angle_deg = 11.0;
        par.beam_ratio = 2.18;
        par.beam_rotation_deg = 0.0;

        let mut generic = par.clone();
        generic.shape = FixtureShape::Generic;

        let par_verts = build_fixtures_mesh(&[par.clone()], None);
        let gen_verts = build_fixtures_mesh(&[generic], None);
        assert!(
            par_verts.len() > gen_verts.len() * 3,
            "PAR 64 3D mesh should have detailed barrel, rear cap, yoke, and gel frame"
        );

        let models = HashMap::new();
        let beam0 = build_beams_mesh(
            &[par.clone()],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |fi, _| fi as i32,
        );
        let max_x0 = beam0.iter().map(|v| v.pos[0].abs()).fold(0.0f32, f32::max);
        let max_y0 = beam0.iter().map(|v| v.pos[1].abs()).fold(0.0f32, f32::max);
        // Lens aperture r0 is circular (0.09 m), so far-end aspect ratio is ~2.01 for beam_ratio=2.18
        assert!(
            max_y0 / max_x0 > 1.95 && max_y0 / max_x0 < 2.20,
            "expected elliptical ratio ~2.01, got {}",
            max_y0 / max_x0
        );

        // Rotating lamp by 90° swaps major/minor axes
        par.beam_rotation_deg = 90.0;
        let beam90 = build_beams_mesh(
            &[par],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |fi, _| fi as i32,
        );
        let max_x90 = beam90.iter().map(|v| v.pos[0].abs()).fold(0.0f32, f32::max);
        let max_y90 = beam90.iter().map(|v| v.pos[1].abs()).fold(0.0f32, f32::max);
        assert!(
            (max_x90 / max_y90 - max_y0 / max_x0).abs() < 1e-3,
            "90° lamp rotation should swap ellipse axes: {} vs {}",
            max_x90 / max_y90,
            max_y0 / max_x0
        );
    }

    #[test]
    fn all_theatrical_and_stage_shapes_build_detailed_3d_meshes() {
        let mut generic = dummy_fixture(1, None, 0.0, 0.0);
        generic.shape = FixtureShape::Generic;
        let gen_count = build_fixtures_mesh(&[generic.clone()], None).len();

        for shape in [
            FixtureShape::Pinspot,
            FixtureShape::Beamlight,
            FixtureShape::Pc,
            FixtureShape::Fresnel,
            FixtureShape::Profile,
            FixtureShape::Cyc,
            FixtureShape::Blinder4,
            FixtureShape::LedBar,
            FixtureShape::Strobe,
            FixtureShape::Fogger,
            FixtureShape::Hazer,
        ] {
            let mut f = generic.clone();
            f.shape = shape;
            let verts = build_fixtures_mesh(&[f], None);
            assert!(
                verts.len() > gen_count,
                "{shape:?} 3D mesh should be more detailed than Generic ({} <= {gen_count})",
                verts.len()
            );
        }
    }

    #[test]
    fn shutters_clip_volumetric_beam_half_and_full() {
        let mut prof = dummy_fixture(20, None, 0.0, 0.0);
        prof.shape = FixtureShape::Profile;
        prof.position = [0.0, 0.0, 5.0];
        prof.focus_point = [0.0, 0.0, 0.0];
        prof.direction = [0.0, 0.0, -1.0];
        prof.beam_angle_deg = 22.0;

        let models = HashMap::new();
        // Top blade (index 0, normal +Y) inserted 50% -> cuts away all y > 0
        prof.shutters = viz_core::Shutters {
            blades: [[0.5, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
            rotation: 0.0,
        };
        assert!(prof.shutters.is_active());
        let half = build_beams_mesh(
            &[prof.clone()],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |_, _| 0,
        );
        assert!(!half.is_empty());
        let max_y = half
            .iter()
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_y < 0.02,
            "50% top shutter should clip +Y half of beam, got max_y={max_y}"
        );

        // Top blade inserted 100% -> beam completely blocked
        prof.shutters.blades[0][0] = 1.0;
        let blocked = build_beams_mesh(
            &[prof],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |_, _| 0,
        );
        assert!(
            blocked.is_empty(),
            "100% shutter should eliminate volumetric beam"
        );
    }

    #[test]
    fn led_bar_builds_eight_linear_emitter_beams() {
        let mut bar = dummy_fixture(30, None, 0.0, 0.0);
        bar.shape = FixtureShape::LedBar;
        bar.fixture_type = FixtureType::LedPar;
        bar.position = [0.0, 0.0, 5.0];
        bar.focus_point = [0.0, 0.0, 0.0];
        bar.direction = [0.0, 0.0, -1.0];
        bar.beam_angle_deg = 25.0;

        let models = HashMap::new();
        let verts = build_beams_mesh(
            &[bar],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |_, sub| sub as i32,
        );
        assert_eq!(std::mem::size_of::<BeamVertex>(), 68);
        assert!(verts.iter().any(|v| (v.light_idx - 3.0).abs() < 1e-4));
        // 8 cells × 12 sides × 6 verts = 576 vertices
        assert_eq!(verts.len(), 8 * 12 * 6);
        // Near-emitter vertices (z close to 5.0) should span at least ±0.42 m along X
        let near_max_x = verts
            .iter()
            .filter(|v| v.pos[2] > 4.5)
            .map(|v| v.pos[0].abs())
            .fold(0.0f32, f32::max);
        assert!(
            near_max_x > 0.42,
            "LED bar emitters should span ±0.42 m, got {near_max_x}"
        );
    }

    #[test]
    fn conventional_yoke_stays_vertical_while_head_tilts() {
        // 1. Hung on pipe, aiming 45° forward (+Y, -Z)
        let dir45 = normalize3([0.0, 1.0, -1.0]);
        let (yoke_m, head_m) =
            conventional_yoke_and_head_matrices([0.0, -4.0, 6.0], dir45, Orientation::default());
        // Yoke +Z stays strictly vertical (+Z world)
        assert!(yoke_m[2][0].abs() < 1e-5);
        assert!(yoke_m[2][1].abs() < 1e-5);
        assert!((yoke_m[2][2] - 1.0).abs() < 1e-5);
        // Head -Z aligns exactly with dir45
        let head_beam = [-head_m[2][0], -head_m[2][1], -head_m[2][2]];
        assert!((head_beam[0] - dir45[0]).abs() < 1e-4);
        assert!((head_beam[1] - dir45[1]).abs() < 1e-4);
        assert!((head_beam[2] - dir45[2]).abs() < 1e-4);

        // 2. Floor-mounted (roll=180°), aiming 45° upward (+Y, +Z)
        let dir_up = normalize3([0.0, 1.0, 1.0]);
        let floor_ori = Orientation {
            yaw: 0.0,
            pitch: 0.0,
            roll: 180.0,
        };
        let (yoke_fl, head_fl) =
            conventional_yoke_and_head_matrices([0.0, -4.0, 0.2], dir_up, floor_ori);
        assert!((yoke_fl[2][2] + 1.0).abs() < 1e-5);
        let head_fl_beam = [-head_fl[2][0], -head_fl[2][1], -head_fl[2][2]];
        assert!((head_fl_beam[1] - dir_up[1]).abs() < 1e-4);
        assert!((head_fl_beam[2] - dir_up[2]).abs() < 1e-4);
    }

    #[test]
    fn cyc_builds_rectangular_asymmetric_pyramid_beam() {
        let mut cyc = dummy_fixture(40, None, 0.0, 0.0);
        cyc.shape = FixtureShape::Cyc;
        cyc.fixture_type = FixtureType::Dimmer;
        cyc.position = [0.0, 0.0, 5.0];
        cyc.focus_point = [0.0, 0.0, 0.0];
        cyc.direction = [0.0, 0.0, -1.0];
        cyc.beam_angle_deg = 70.0;
        cyc.beam_ratio = 1.5;

        let models = HashMap::new();
        let verts = build_beams_mesh(
            &[cyc],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |_, _| 2,
        );
        assert!(verts.iter().all(|v| (v.light_idx - 2.0).abs() < 1e-4));
        // 4 rectangular pyramid faces × 6 verts = 24 vertices
        assert_eq!(verts.len(), 24);
        // Far plane (z near 0) is asymmetric along Y: |min_y| (soft edge) > max_y (sharp edge)
        let far_max_y = verts
            .iter()
            .filter(|v| v.pos[2] < 1.0)
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let far_min_y = verts
            .iter()
            .filter(|v| v.pos[2] < 1.0)
            .map(|v| v.pos[1])
            .fold(f32::INFINITY, f32::min);
        assert!(
            far_min_y.abs() > far_max_y * 1.4,
            "cyc beam should be asymmetric (soft -Y={far_min_y}, sharp +Y={far_max_y})"
        );
    }

    #[test]
    fn build_drapery_mesh_generates_pleated_panels_and_scrim_transparency() {
        let mut d = viz_core::Drapery {
            uid: "d1".into(),
            name: "Main Curtain".into(),
            kind: viz_core::DraperyKind::Curtain,
            x1: -6.0,
            y1: 2.0,
            x2: 6.0,
            y2: 2.0,
            z_top: 7.5,
            height: 7.0,
            pleated: true,
            pleat_depth: 0.14,
            opening: 0.3,
            color: "#181820".into(),
            opacity: 1.0,
            layer: String::new(),
        };
        let mesh = build_drapery_mesh(&d);
        assert_eq!(mesh.layer, viz_core::LAYER_DRAPERY);
        assert!(!mesh.vertices.is_empty());
        assert_eq!(mesh.vertices.len(), mesh.normals.len());
        assert_eq!(mesh.indices.len() % 3, 0);
        // Bounds match [z_bottom = 0.5, z_top = 7.5]
        let z_min = mesh
            .vertices
            .iter()
            .map(|v| v[2])
            .fold(f32::INFINITY, f32::min);
        let z_max = mesh
            .vertices
            .iter()
            .map(|v| v[2])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((z_min - 0.5).abs() < 1e-4);
        assert!((z_max - 7.5).abs() < 1e-4);
        // Normals are unit length
        for n in &mesh.normals {
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((l - 1.0).abs() < 1e-4);
        }
        assert!(!mesh.material.as_ref().unwrap().transparent);

        // Scrim sets transparent = true and caps opacity
        d.kind = viz_core::DraperyKind::Scrim;
        d.pleated = false;
        d.opening = 0.0;
        let scrim = build_drapery_mesh(&d);
        assert_eq!(scrim.vertices.len(), 4);
        assert_eq!(scrim.indices.len(), 6);
        assert!(scrim.material.as_ref().unwrap().transparent);
    }

    #[test]
    fn tilted_beam_clips_cleanly_at_stage_floor_and_passes_offstage() {
        // Segment hitting inside 12x10 m stage stops at z = 0
        let hit =
            clip_segment_to_stage_floor([0.0, -4.0, 4.0], [0.0, 4.0, -4.0], Some([12.0, 10.0]));
        let (pt, t) = hit.expect("segment crossing stage center must clip");
        assert!((t - 0.5).abs() < 1e-5);
        assert!(pt[2].abs() < 1e-5);
        assert!(pt[1].abs() < 1e-5);

        // Segment crossing z = 0 outside stage footprint is NOT clipped
        assert!(
            clip_segment_to_stage_floor([0.0, 0.0, 4.0], [16.0, 0.0, -4.0], Some([12.0, 10.0]))
                .is_none()
        );
        // Stage disabled (None) never clips
        assert!(clip_segment_to_stage_floor([0.0, 0.0, 4.0], [0.0, 0.0, -4.0], None).is_none());

        // Tilted wide beam aimed onto stage: without clipping it sinks below z = 0,
        // with stage bounds no vertex drops below z = 0.
        let mut tilted = dummy_fixture(50, None, 0.0, 0.0);
        tilted.position = [0.0, -3.0, 4.0];
        tilted.focus_point = [0.0, 1.0, 0.0];
        tilted.direction = normalize3([0.0, 4.0, -4.0]);
        tilted.beam_angle_deg = 40.0;

        let models = HashMap::new();
        let unclipped = build_beams_mesh(
            &[tilted.clone()],
            0.5,
            None,
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |_, _| -1,
        );
        let min_z_unclipped = unclipped
            .iter()
            .map(|v| v.pos[2])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_z_unclipped < -0.5,
            "tilted cone without stage bounds should sink below z=0, got {min_z_unclipped}"
        );

        let clipped = build_beams_mesh(
            &[tilted],
            0.5,
            Some([14.0, 12.0]),
            &models,
            FixtureModelQuality::Procedural,
            |_| 0,
            |_, _| -1,
        );
        let min_z_clipped = clipped
            .iter()
            .map(|v| v.pos[2])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_z_clipped >= -1e-4,
            "tilted cone over stage must not pierce z=0, got {min_z_clipped}"
        );
    }

    #[test]
    fn append_pipes_mesh_builds_all_rigging_kinds() {
        for kind in viz_core::PipeKind::ALL {
            let p = viz_core::LightingPipe {
                kind,
                x_min: -2.0,
                x_max: 2.0,
                y: 0.0,
                z: 5.0,
                arc_radius: 2.0,
                arc_sweep_deg: 180.0,
                ladder_height: 2.5,
                rung_count: 4,
                ..Default::default()
            };
            let mut out = Vec::new();
            append_pipes_mesh(&mut out, &[p]);
            assert!(!out.is_empty(), "empty mesh for {:?}", kind);
        }
    }
}
