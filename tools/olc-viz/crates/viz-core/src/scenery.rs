//! 3D scenery meshes, PBR materials, and parametric stage objects.

use serde::{Deserialize, Serialize};

use crate::{LAYER_AV, LAYER_SCENERY, default_true};

fn default_scenery_color() -> [f32; 3] {
    [0.45, 0.45, 0.48]
}

fn default_roughness() -> f32 {
    0.5
}

fn default_opacity() -> f32 {
    1.0
}

/// Optional PBR material properties for Augment3d scenery meshes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneryMaterial {
    #[serde(default = "default_scenery_color")]
    pub base_color: [f32; 3],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub transparent: bool,
}

impl Default for SceneryMaterial {
    fn default() -> Self {
        Self {
            base_color: default_scenery_color(),
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            opacity: 1.0,
            transparent: false,
        }
    }
}

/// One 3D scenery mesh (wall, truss, prop) imported from Augment3d or MVR.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneryMesh {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub layer: String,
    #[serde(default = "default_scenery_color")]
    pub color: [f32; 3],
    #[serde(default)]
    pub material: Option<SceneryMaterial>,
    #[serde(default)]
    pub vertices: Vec<[f32; 3]>,
    #[serde(default)]
    pub normals: Vec<[f32; 3]>,
    #[serde(default)]
    pub indices: Vec<u32>,
}

impl SceneryMesh {
    /// Effective plan layer ID for this scenery mesh (defaults to built-in `"scenery"`).
    #[inline]
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_SCENERY
        } else {
            &self.layer
        }
    }
    /// Extract architectural 2D/3D feature edges (boundary edges, sharp creases, and
    /// non-manifold junctions), filtering out coplanar internal triangulation diagonals
    /// such as triangle-fan lines across flat floors, ceilings, and walls.
    ///
    /// Edges are deduplicated by millimeter-quantized 3D coordinates so meshes with
    /// duplicated per-face vertices (common in glTF/GLB exports) are handled cleanly.
    /// `crease_cos` is the cosine of the dihedral angle threshold (e.g. `0.94` ≈ 20°).
    pub fn feature_edges(&self, crease_cos: f32) -> Vec<([f32; 3], [f32; 3])> {
        type QPos = (i32, i32, i32);
        struct EdgeInfo {
            a: [f32; 3],
            b: [f32; 3],
            first_normal: [f32; 3],
            count: u32,
            is_crease: bool,
        }

        #[inline]
        fn qpos(p: [f32; 3]) -> QPos {
            (
                (p[0] * 1000.0).round() as i32,
                (p[1] * 1000.0).round() as i32,
                (p[2] * 1000.0).round() as i32,
            )
        }

        let mut edges: std::collections::HashMap<(QPos, QPos), EdgeInfo> =
            std::collections::HashMap::with_capacity(self.indices.len());
        // Deduplicate geometric triangles (ignoring winding) so double-sided
        // ESF3D / glTF meshes do not inflate coplanar internal edges to count > 2.
        let mut seen_tris: std::collections::HashSet<(QPos, QPos, QPos)> =
            std::collections::HashSet::with_capacity(self.indices.len() / 3);

        for tri in self.indices.chunks_exact(3) {
            let (Some(&a), Some(&b), Some(&c)) = (
                self.vertices.get(tri[0] as usize),
                self.vertices.get(tri[1] as usize),
                self.vertices.get(tri[2] as usize),
            ) else {
                continue;
            };
            let qa = qpos(a);
            let qb = qpos(b);
            let qc = qpos(c);
            let mut tri_key = [qa, qb, qc];
            tri_key.sort_unstable();
            if !seen_tris.insert((tri_key[0], tri_key[1], tri_key[2])) {
                continue;
            }
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let nx = u[1] * v[2] - u[2] * v[1];
            let ny = u[2] * v[0] - u[0] * v[2];
            let nz = u[0] * v[1] - u[1] * v[0];
            let mag = (nx * nx + ny * ny + nz * nz).sqrt();
            if mag <= 1e-8 {
                continue;
            }
            let n = [nx / mag, ny / mag, nz / mag];
            for (p0, p1, q0, q1) in [(a, b, qa, qb), (b, c, qb, qc), (c, a, qc, qa)] {
                if q0 == q1 {
                    continue;
                }
                let (key, va, vb) = if q0 <= q1 {
                    ((q0, q1), p0, p1)
                } else {
                    ((q1, q0), p1, p0)
                };
                edges
                    .entry(key)
                    .and_modify(|info| {
                        info.count += 1;
                        let dot = info.first_normal[0] * n[0]
                            + info.first_normal[1] * n[1]
                            + info.first_normal[2] * n[2];
                        if dot.abs() < crease_cos {
                            info.is_crease = true;
                        }
                    })
                    .or_insert(EdgeInfo {
                        a: va,
                        b: vb,
                        first_normal: n,
                        count: 1,
                        is_crease: false,
                    });
            }
        }

        edges
            .into_values()
            .filter(|e| e.count == 1 || e.is_crease || e.count > 2)
            .map(|e| (e.a, e.b))
            .collect()
    }
}

/// Reusable local-space 3D mesh asset referenced by one or more `SceneObject`s.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneAsset {
    #[serde(default)]
    pub asset_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_scenery_color")]
    pub default_color: [f32; 3],
    #[serde(default)]
    pub default_material: Option<SceneryMaterial>,
    #[serde(default)]
    pub vertices: Vec<[f32; 3]>,
    #[serde(default)]
    pub normals: Vec<[f32; 3]>,
    #[serde(default)]
    pub indices: Vec<u32>,
}

fn default_scale_one() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

/// Editable 3D stage object (parametric primitive or instanced `SceneAsset`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneObject {
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub primitive: String,
    #[serde(default)]
    pub asset_id: String,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "default_scale_one")]
    pub scale: [f32; 3],
    #[serde(default = "default_scale_one")]
    pub size: [f32; 3],
    #[serde(default = "default_scenery_color")]
    pub color: [f32; 3],
    #[serde(default)]
    pub material: Option<SceneryMaterial>,
    #[serde(default)]
    pub layer: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub skirt: bool,
    #[serde(default)]
    pub railings: String,
    #[serde(default)]
    pub step_count: u32,
}

impl Default for SceneObject {
    fn default() -> Self {
        Self {
            uid: String::new(),
            name: "Object".to_string(),
            kind: "prop".to_string(),
            primitive: String::new(),
            asset_id: String::new(),
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            size: [1.0, 1.0, 1.0],
            color: default_scenery_color(),
            material: None,
            layer: String::new(),
            group_id: String::new(),
            visible: true,
            locked: false,
            skirt: false,
            railings: String::new(),
            step_count: 0,
        }
    }
}

impl SceneObject {
    /// Effective plan layer ID (defaults to `"av"` for A/V primitives/kinds, otherwise `"scenery"`).
    #[inline]
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            if matches!(
                self.primitive.as_str(),
                "led_wall" | "video_screen" | "line_array" | "speaker" | "monitor"
            ) || matches!(self.kind.as_str(), "video" | "audio")
            {
                LAYER_AV
            } else {
                LAYER_SCENERY
            }
        } else {
            &self.layer
        }
    }

    /// Column-major 4x4 world transform `T(pos) * Rz(rot.z) * Ry(rot.y) * Rx(rot.x) * S(scale)`.
    pub fn world_matrix(&self) -> [[f32; 4]; 4] {
        let (sx_r, cx_r) = self.rotation[0].to_radians().sin_cos();
        let (sy_r, cy_r) = self.rotation[1].to_radians().sin_cos();
        let (sz_r, cz_r) = self.rotation[2].to_radians().sin_cos();
        let r00 = cz_r * cy_r;
        let r10 = sz_r * cy_r;
        let r20 = -sy_r;
        let r01 = cz_r * sy_r * sx_r - sz_r * cx_r;
        let r11 = sz_r * sy_r * sx_r + cz_r * cx_r;
        let r21 = cy_r * sx_r;
        let r02 = cz_r * sy_r * cx_r + sz_r * sx_r;
        let r12 = sz_r * sy_r * cx_r - cz_r * sx_r;
        let r22 = cy_r * cx_r;
        let [sx, sy, sz] = self.scale;
        [
            [r00 * sx, r10 * sx, r20 * sx, 0.0],
            [r01 * sy, r11 * sy, r21 * sy, 0.0],
            [r02 * sz, r12 * sz, r22 * sz, 0.0],
            [self.position[0], self.position[1], self.position[2], 1.0],
        ]
    }

    #[inline]
    pub fn transform_point_mat(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
        [
            m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
            m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
            m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
        ]
    }

    #[inline]
    pub fn transform_normal_mat(m: &[[f32; 4]; 4], n: [f32; 3]) -> [f32; 3] {
        let nx = m[0][0] * n[0] + m[1][0] * n[1] + m[2][0] * n[2];
        let ny = m[0][1] * n[0] + m[1][1] * n[1] + m[2][1] * n[2];
        let nz = m[0][2] * n[0] + m[1][2] * n[1] + m[2][2] * n[2];
        let mag = (nx * nx + ny * ny + nz * nz).sqrt();
        if mag > 1e-6 {
            [nx / mag, ny / mag, nz / mag]
        } else {
            [0.0, 0.0, 1.0]
        }
    }

    /// Generate a local-space mesh (centered XY, base at Z=0) for parametric primitives.
    pub fn build_primitive_mesh(&self) -> Option<SceneryMesh> {
        if self.primitive.is_empty() {
            return None;
        }
        let w = self.size[0].max(0.02);
        let d = self.size[1].max(0.02);
        let h = self.size[2].max(0.02);
        let mut verts: Vec<[f32; 3]> = Vec::new();
        let mut norms: Vec<[f32; 3]> = Vec::new();
        let mut idx: Vec<u32> = Vec::new();

        fn push_box(
            verts: &mut Vec<[f32; 3]>,
            norms: &mut Vec<[f32; 3]>,
            idx: &mut Vec<u32>,
            center_z0: [f32; 3],
            size: [f32; 3],
        ) {
            let [cx, cy, z0] = center_z0;
            let [bw, bd, bh] = size;
            let hx = bw * 0.5;
            let hy = bd * 0.5;
            let x0 = cx - hx;
            let x1 = cx + hx;
            let y0 = cy - hy;
            let y1 = cy + hy;
            let z1 = z0 + bh;
            let faces: [([[f32; 3]; 4], [f32; 3]); 6] = [
                (
                    [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                    [0.0, 0.0, 1.0],
                ),
                (
                    [[x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]],
                    [0.0, 0.0, -1.0],
                ),
                (
                    [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
                    [1.0, 0.0, 0.0],
                ),
                (
                    [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]],
                    [-1.0, 0.0, 0.0],
                ),
                (
                    [[x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]],
                    [0.0, 1.0, 0.0],
                ),
                (
                    [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                    [0.0, -1.0, 0.0],
                ),
            ];
            for (q, n) in faces {
                let b = verts.len() as u32;
                verts.extend_from_slice(&q);
                norms.extend_from_slice(&[n, n, n, n]);
                idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            }
        }

        fn push_cylinder(
            verts: &mut Vec<[f32; 3]>,
            norms: &mut Vec<[f32; 3]>,
            idx: &mut Vec<u32>,
            center_z0: [f32; 3],
            radii_h: [f32; 3],
            segs: usize,
        ) {
            let [cx, cy, z0] = center_z0;
            let [rx, ry, bh] = radii_h;
            let z1 = z0 + bh;
            let top_center = verts.len() as u32;
            verts.push([cx, cy, z1]);
            norms.push([0.0, 0.0, 1.0]);
            for i in 0..segs {
                let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                verts.push([cx + rx * a.cos(), cy + ry * a.sin(), z1]);
                norms.push([0.0, 0.0, 1.0]);
            }
            for i in 0..segs {
                let n = (i + 1) % segs;
                idx.extend_from_slice(&[
                    top_center,
                    top_center + 1 + i as u32,
                    top_center + 1 + n as u32,
                ]);
            }
            let bot_center = verts.len() as u32;
            verts.push([cx, cy, z0]);
            norms.push([0.0, 0.0, -1.0]);
            for i in 0..segs {
                let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                verts.push([cx + rx * a.cos(), cy + ry * a.sin(), z0]);
                norms.push([0.0, 0.0, -1.0]);
            }
            for i in 0..segs {
                let n = (i + 1) % segs;
                idx.extend_from_slice(&[
                    bot_center,
                    bot_center + 1 + n as u32,
                    bot_center + 1 + i as u32,
                ]);
            }
            let side_base = verts.len() as u32;
            for i in 0..=segs {
                let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                let (sa, ca) = a.sin_cos();
                let nx = ca / rx.max(1e-4);
                let ny = sa / ry.max(1e-4);
                let mag = nx.hypot(ny).max(1e-5);
                let n = [nx / mag, ny / mag, 0.0];
                verts.push([cx + rx * ca, cy + ry * sa, z0]);
                norms.push(n);
                verts.push([cx + rx * ca, cy + ry * sa, z1]);
                norms.push(n);
            }
            for i in 0..segs {
                let b = side_base + (i * 2) as u32;
                idx.extend_from_slice(&[b, b + 2, b + 3, b, b + 3, b + 1]);
            }
        }

        fn push_sloped_rail(
            verts: &mut Vec<[f32; 3]>,
            norms: &mut Vec<[f32; 3]>,
            idx: &mut Vec<u32>,
            x: f32,
            start_yz: [f32; 2],
            end_yz: [f32; 2],
            thick: f32,
        ) {
            let [y0, z0] = start_yz;
            let [y1, z1] = end_yz;
            let ht = thick * 0.5;
            let dy = y1 - y0;
            let dz = z1 - z0;
            let len = dy.hypot(dz).max(1e-4);
            let ny = -dz / len;
            let nz = dy / len;
            let p0b = [x - ht, y0 + ny * (-ht), z0 + nz * (-ht)];
            let p0t = [x - ht, y0 + ny * ht, z0 + nz * ht];
            let p1t = [x - ht, y1 + ny * ht, z1 + nz * ht];
            let p1b = [x - ht, y1 + ny * (-ht), z1 + nz * (-ht)];
            let q0b = [x + ht, p0b[1], p0b[2]];
            let q0t = [x + ht, p0t[1], p0t[2]];
            let q1t = [x + ht, p1t[1], p1t[2]];
            let q1b = [x + ht, p1b[1], p1b[2]];
            let faces: [([[f32; 3]; 4], [f32; 3]); 4] = [
                ([p0t, p1t, q1t, q0t], [0.0, ny, nz]),
                ([q0b, q1b, p1b, p0b], [0.0, -ny, -nz]),
                ([p0b, p1b, p1t, p0t], [-1.0, 0.0, 0.0]),
                ([q0t, q1t, q1b, q0b], [1.0, 0.0, 0.0]),
            ];
            for (q, n) in faces {
                let b = verts.len() as u32;
                verts.extend_from_slice(&q);
                norms.extend_from_slice(&[n, n, n, n]);
                idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            }
        }

        match self.primitive.as_str() {
            "box" | "wall" | "plane" => {
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w, d, h]);
            }
            "led_wall" => {
                // Solid cabinet + front bezel strips so it masks beams cleanly
                let back_d = (d * 0.80).max(0.03);
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.04 * d, 0.0],
                    [w, back_d, h],
                );
                let rim = 0.04_f32.min(w * 0.08).min(h * 0.08);
                let front_y = -0.45 * d;
                let rim_d = (d * 0.12).max(0.02);
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, front_y, h - rim],
                    [w, rim_d, rim],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, front_y, 0.0],
                    [w, rim_d, rim],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [-w * 0.5 + rim * 0.5, front_y, 0.0],
                    [rim, rim_d, h],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [w * 0.5 - rim * 0.5, front_y, 0.0],
                    [rim, rim_d, h],
                );
            }
            "video_screen" => {
                let rim = 0.08_f32.min(w * 0.1).min(h * 0.1);
                let frame_d = d.max(0.05);
                // Outer frame
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, h - rim],
                    [w, frame_d, rim],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, 0.0],
                    [w, frame_d, rim],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [-w * 0.5 + rim * 0.5, 0.0, 0.0],
                    [rim, frame_d, h],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [w * 0.5 - rim * 0.5, 0.0, 0.0],
                    [rim, frame_d, h],
                );
                // Inner screen surface
                let iw = (w - 2.0 * rim).max(0.05);
                let ih = (h - 2.0 * rim).max(0.05);
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.01, rim],
                    [iw, (frame_d * 0.35).max(0.02), ih],
                );
            }
            "line_array" => {
                let n = if self.step_count > 0 {
                    (self.step_count as usize).clamp(2, 24)
                } else {
                    ((h / 0.35).round() as usize).clamp(3, 12)
                };
                // Top bumper frame
                let bumper_h = (h * 0.06).clamp(0.05, 0.14);
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, h - bumper_h],
                    [w, d, bumper_h],
                );
                let body_h = (h - bumper_h).max(0.2);
                let box_pitch = body_h / (n as f32);
                let box_h = (box_pitch * 0.88).max(0.08);
                for i in 0..n {
                    let t = i as f32 / (n.saturating_sub(1).max(1) as f32);
                    // Progressive J-curve forward offset near the bottom
                    let y_off = -d * 0.28 * (t * t);
                    let bw = w * (1.0 - 0.06 * t);
                    let bd = d * (1.0 - 0.10 * t);
                    let bz = (h - bumper_h) - (i as f32 + 1.0) * box_pitch;
                    push_box(
                        &mut verts,
                        &mut norms,
                        &mut idx,
                        [0.0, y_off, bz.max(0.0)],
                        [bw, bd, box_h],
                    );
                }
            }
            "speaker" => {
                // Main trapezoidal-look stepped enclosure (base at Z = 0)
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.05 * d, 0.0],
                    [w * 0.78, d * 0.65, h],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, -0.18 * d, 0.0],
                    [w, d * 0.45, h],
                );
            }
            "monitor" => {
                // Low-profile angled stage wedge (base at Z = 0)
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, 0.0],
                    [w, d, h * 0.45],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, -0.12 * d, h * 0.42],
                    [w * 0.96, d * 0.72, h * 0.58],
                );
            }
            "stage_deck" => {
                let deck_t = h.min(0.10);
                let deck_z0 = (h - deck_t).max(0.0);
                if self.skirt {
                    push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w, d, h]);
                } else {
                    push_box(
                        &mut verts,
                        &mut norms,
                        &mut idx,
                        [0.0, 0.0, deck_z0],
                        [w, d, deck_t],
                    );
                    if deck_z0 > 0.01 {
                        let leg_w = 0.05_f32.min(w * 0.2).min(d * 0.2);
                        let ox = (w * 0.5 - 0.06).max(0.0);
                        let oy = (d * 0.5 - 0.06).max(0.0);
                        for (lx, ly) in [(-ox, -oy), (ox, -oy), (ox, oy), (-ox, oy)] {
                            push_box(
                                &mut verts,
                                &mut norms,
                                &mut idx,
                                [lx, ly, 0.0],
                                [leg_w, leg_w, deck_z0],
                            );
                        }
                    }
                }
                let rail_flags = self.railings.to_ascii_uppercase();
                let rh = 1.05_f32;
                let post_w = 0.04_f32;
                let inset = 0.025_f32;
                for side in ['N', 'S', 'E', 'W'] {
                    if !rail_flags.contains(side) {
                        continue;
                    }
                    let along_x = matches!(side, 'N' | 'S');
                    let span = if along_x { w } else { d };
                    let n_posts = ((span / 2.0).ceil() as usize + 1).clamp(2, 8);
                    for i in 0..n_posts {
                        let t = i as f32 / (n_posts - 1) as f32 - 0.5;
                        let (px, py) = match side {
                            'N' => (t * (w - post_w), d * 0.5 - inset),
                            'S' => (t * (w - post_w), -d * 0.5 + inset),
                            'E' => (w * 0.5 - inset, t * (d - post_w)),
                            _ => (-w * 0.5 + inset, t * (d - post_w)),
                        };
                        push_box(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            [px, py, h],
                            [post_w, post_w, rh],
                        );
                    }
                    for rz in [h + rh - 0.03, h + 0.55] {
                        let (cx, cy, bw, bd) = match side {
                            'N' => (0.0, d * 0.5 - inset, w, post_w),
                            'S' => (0.0, -d * 0.5 + inset, w, post_w),
                            'E' => (w * 0.5 - inset, 0.0, post_w, d),
                            _ => (-w * 0.5 + inset, 0.0, post_w, d),
                        };
                        push_box(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            [cx, cy, rz],
                            [bw, bd, 0.035],
                        );
                    }
                }
            }
            "cylinder" => {
                push_cylinder(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, 0.0],
                    [w * 0.5, d * 0.5, h],
                    24,
                );
            }
            "cone" => {
                let segs = 24usize;
                let rx = (w * 0.5).max(0.01);
                let ry = (d * 0.5).max(0.01);
                // Bottom cap at Z = 0
                let bot_c = verts.len() as u32;
                verts.push([0.0, 0.0, 0.0]);
                norms.push([0.0, 0.0, -1.0]);
                for i in 0..segs {
                    let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                    verts.push([rx * a.cos(), ry * a.sin(), 0.0]);
                    norms.push([0.0, 0.0, -1.0]);
                }
                for i in 0..segs {
                    let next = (i + 1) % segs;
                    idx.extend_from_slice(&[bot_c, bot_c + 1 + next as u32, bot_c + 1 + i as u32]);
                }
                // Conical side surface
                for i in 0..segs {
                    let next = (i + 1) % segs;
                    let a0 = (i as f32) * std::f32::consts::TAU / (segs as f32);
                    let a1 = (next as f32) * std::f32::consts::TAU / (segs as f32);
                    let p0 = [rx * a0.cos(), ry * a0.sin(), 0.0];
                    let p1 = [rx * a1.cos(), ry * a1.sin(), 0.0];
                    let apex = [0.0, 0.0, h];
                    let n_for = |a: f32| {
                        let nx = a.cos() / rx;
                        let ny = a.sin() / ry;
                        let nz = 1.0 / h.max(0.01);
                        let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
                        [nx / l, ny / l, nz / l]
                    };
                    let n0 = n_for(a0);
                    let n1 = n_for(a1);
                    let na = n_for(0.5 * (a0 + a1));
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&[p0, p1, apex]);
                    norms.extend_from_slice(&[n0, n1, na]);
                    idx.extend_from_slice(&[b, b + 1, b + 2]);
                }
            }
            "sphere" => {
                let rings = 12usize;
                let segs = 24usize;
                let rx = w * 0.5;
                let ry = d * 0.5;
                let rz = h * 0.5;
                let cz = rz;
                let base = verts.len() as u32;
                for r in 0..=rings {
                    let phi = -std::f32::consts::FRAC_PI_2
                        + std::f32::consts::PI * (r as f32 / rings as f32);
                    let cp = phi.cos();
                    let sp = phi.sin();
                    for s in 0..=segs {
                        let theta = std::f32::consts::TAU * (s as f32 / segs as f32);
                        let ct = theta.cos();
                        let st = theta.sin();
                        let nx = cp * ct;
                        let ny = cp * st;
                        let nz = sp;
                        verts.push([rx * nx, ry * ny, cz + rz * nz]);
                        let nl = (nx / rx.max(0.01))
                            .hypot(ny / ry.max(0.01))
                            .hypot(nz / rz.max(0.01))
                            .max(1e-5);
                        norms.push([
                            (nx / rx.max(0.01)) / nl,
                            (ny / ry.max(0.01)) / nl,
                            (nz / rz.max(0.01)) / nl,
                        ]);
                    }
                }
                let stride = (segs + 1) as u32;
                for r in 0..rings {
                    for s in 0..segs {
                        let i0 = base + (r as u32) * stride + (s as u32);
                        let i1 = i0 + 1;
                        let i2 = i0 + stride;
                        let i3 = i2 + 1;
                        idx.extend_from_slice(&[i0, i1, i3, i0, i3, i2]);
                    }
                }
            }
            "ramp" => {
                let hx = w * 0.5;
                let hy = d * 0.5;
                // Wedge rising from y=-hy (z=0) to y=+hy (z=h)
                let slope_n_mag = d.hypot(h).max(1e-5);
                let slope_n = [0.0, -h / slope_n_mag, d / slope_n_mag];
                let quads: [([[f32; 3]; 4], [f32; 3]); 3] = [
                    (
                        [[-hx, -hy, 0.0], [hx, -hy, 0.0], [hx, hy, h], [-hx, hy, h]],
                        slope_n,
                    ),
                    (
                        [
                            [-hx, hy, 0.0],
                            [hx, hy, 0.0],
                            [hx, -hy, 0.0],
                            [-hx, -hy, 0.0],
                        ],
                        [0.0, 0.0, -1.0],
                    ),
                    (
                        [[hx, hy, 0.0], [-hx, hy, 0.0], [-hx, hy, h], [hx, hy, h]],
                        [0.0, 1.0, 0.0],
                    ),
                ];
                for (q, n) in quads {
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&q);
                    norms.extend_from_slice(&[n, n, n, n]);
                    idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
                }
                let tris: [([[f32; 3]; 3], [f32; 3]); 2] = [
                    (
                        [[-hx, -hy, 0.0], [-hx, hy, h], [-hx, hy, 0.0]],
                        [-1.0, 0.0, 0.0],
                    ),
                    (
                        [[hx, -hy, 0.0], [hx, hy, 0.0], [hx, hy, h]],
                        [1.0, 0.0, 0.0],
                    ),
                ];
                for (t, n) in tris {
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&t);
                    norms.extend_from_slice(&[n, n, n]);
                    idx.extend_from_slice(&[b, b + 1, b + 2]);
                }
                let rail_flags = self.railings.to_ascii_uppercase();
                for (flag, rx) in [('L', -hx + 0.03), ('R', hx - 0.03)] {
                    if rail_flags.contains(flag) {
                        push_box(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            [rx, -hy + 0.03, 0.0],
                            [0.04, 0.04, 0.95],
                        );
                        push_box(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            [rx, hy - 0.03, h],
                            [0.04, 0.04, 0.95],
                        );
                        push_sloped_rail(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            rx,
                            [-hy + 0.03, 0.95],
                            [hy - 0.03, h + 0.95],
                            0.04,
                        );
                    }
                }
            }
            "stairs" => {
                let n_steps = if self.step_count > 0 {
                    (self.step_count as usize).clamp(2, 32)
                } else {
                    ((h / 0.20).round() as usize).clamp(2, 16)
                };
                let step_d = d / (n_steps as f32);
                let step_h = h / (n_steps as f32);
                for s in 0..n_steps {
                    let cy = -d * 0.5 + step_d * (s as f32 + 0.5);
                    let bh = step_h * ((s + 1) as f32);
                    push_box(
                        &mut verts,
                        &mut norms,
                        &mut idx,
                        [0.0, cy, 0.0],
                        [w, step_d, bh],
                    );
                }
                let rail_flags = self.railings.to_ascii_uppercase();
                for (flag, rx) in [('L', -w * 0.5 + 0.03), ('R', w * 0.5 - 0.03)] {
                    if rail_flags.contains(flag) {
                        let y0 = -d * 0.5 + 0.03;
                        let y1 = d * 0.5 - 0.03;
                        push_box(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            [rx, y0, step_h],
                            [0.04, 0.04, 0.95],
                        );
                        push_box(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            [rx, y1, h],
                            [0.04, 0.04, 0.95],
                        );
                        push_sloped_rail(
                            &mut verts,
                            &mut norms,
                            &mut idx,
                            rx,
                            [y0, step_h + 0.95],
                            [y1, h + 0.95],
                            0.04,
                        );
                    }
                }
            }
            "person_standing" => {
                let s = h / 1.75;
                // Left & right legs, torso, shoulders/arms, neck, head
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [-0.10 * s, 0.0, 0.0],
                    [0.13 * s, 0.14 * s, 0.85 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.10 * s, 0.0, 0.0],
                    [0.13 * s, 0.14 * s, 0.85 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, 0.85 * s],
                    [0.36 * s, 0.22 * s, 0.58 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [-0.24 * s, 0.0, 0.86 * s],
                    [0.10 * s, 0.12 * s, 0.54 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.24 * s, 0.0, 0.86 * s],
                    [0.10 * s, 0.12 * s, 0.54 * s],
                );
                push_cylinder(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, 1.43 * s],
                    [0.11 * s, 0.12 * s, 0.32 * s],
                    12,
                );
            }
            "person_seated" => {
                let s = h / 1.25;
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [-0.10 * s, 0.18 * s, 0.0],
                    [0.13 * s, 0.14 * s, 0.45 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.10 * s, 0.18 * s, 0.0],
                    [0.13 * s, 0.14 * s, 0.45 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, 0.38 * s],
                    [0.36 * s, 0.42 * s, 0.16 * s],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, -0.06 * s, 0.54 * s],
                    [0.36 * s, 0.22 * s, 0.44 * s],
                );
                push_cylinder(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, -0.06 * s, 0.98 * s],
                    [0.11 * s, 0.12 * s, 0.27 * s],
                    12,
                );
            }
            "chair" => {
                let seat_h = h * 0.52;
                let leg = 0.04;
                let lx = (w * 0.5 - leg * 0.5).max(0.05);
                let ly = (d * 0.5 - leg * 0.5).max(0.05);
                for (sx_sign, sy_sign) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    push_box(
                        &mut verts,
                        &mut norms,
                        &mut idx,
                        [sx_sign * lx, sy_sign * ly, 0.0],
                        [leg, leg, seat_h],
                    );
                }
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, seat_h],
                    [w, d, 0.04],
                );
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, -d * 0.5 + 0.02, seat_h + 0.04],
                    [w, 0.04, (h - seat_h - 0.04).max(0.1)],
                );
            }
            "table" => {
                let top_t = 0.04;
                let leg = 0.05;
                let leg_h = (h - top_t).max(0.1);
                let lx = (w * 0.5 - leg).max(0.05);
                let ly = (d * 0.5 - leg).max(0.05);
                for (sx_sign, sy_sign) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    push_box(
                        &mut verts,
                        &mut norms,
                        &mut idx,
                        [sx_sign * lx, sy_sign * ly, 0.0],
                        [leg, leg, leg_h],
                    );
                }
                push_box(
                    &mut verts,
                    &mut norms,
                    &mut idx,
                    [0.0, 0.0, leg_h],
                    [w, d, top_t],
                );
            }
            _ => return None,
        }

        let mut mat = self.material.clone().unwrap_or_default();
        mat.base_color = self.color;
        Some(SceneryMesh {
            name: self.name.clone(),
            layer: self.effective_layer().to_string(),
            color: self.color,
            material: Some(mat),
            vertices: verts,
            normals: norms,
            indices: idx,
        })
    }

    /// Materialize a world-space `SceneryMesh` from either `build_primitive_mesh()` or `asset`.
    pub fn materialize_world_mesh(&self, asset: Option<&SceneAsset>) -> Option<SceneryMesh> {
        let local = if let Some(prim) = self.build_primitive_mesh() {
            prim
        } else if let Some(a) = asset {
            let mut mat = self.material.clone().or_else(|| a.default_material.clone());
            if let Some(ref mut m) = mat {
                m.base_color = self.color;
            }
            SceneryMesh {
                name: self.name.clone(),
                layer: self.effective_layer().to_string(),
                color: self.color,
                material: mat,
                vertices: a.vertices.clone(),
                normals: a.normals.clone(),
                indices: a.indices.clone(),
            }
        } else {
            return None;
        };
        let m = self.world_matrix();
        let vertices = local
            .vertices
            .into_iter()
            .map(|p| Self::transform_point_mat(&m, p))
            .collect();
        let normals = local
            .normals
            .into_iter()
            .map(|n| Self::transform_normal_mat(&m, n))
            .collect();
        Some(SceneryMesh {
            name: local.name,
            layer: self.effective_layer().to_string(),
            color: self.color,
            material: local.material,
            vertices,
            normals,
            indices: local.indices,
        })
    }
}
