//! GDTF 3D geometry parser (`description.xml` + embedded glTF 2.0 `.glb` meshes).

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;
use viz_core::{FixtureModel3D, FixturePartMesh, PartRole};

/// Default upper bound on triangle count per GDTF fixture to protect frame rate.
pub const MAX_TRIANGLES_PER_FIXTURE: usize = 20_000;

type Mat4 = [[f32; 4]; 4];

const MAT4_IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[derive(Debug)]
pub enum GdtfMeshError {
    Xml(String),
    Glb(String),
    TooManyTriangles { count: usize, limit: usize },
    EmptyModel,
}

impl std::fmt::Display for GdtfMeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Xml(e) => write!(f, "GDTF XML error: {e}"),
            Self::Glb(e) => write!(f, "GLB decode error: {e}"),
            Self::TooManyTriangles { count, limit } => {
                write!(f, "GDTF model has {count} triangles (limit {limit})")
            }
            Self::EmptyModel => write!(f, "GDTF model produced no renderable geometry"),
        }
    }
}

impl std::error::Error for GdtfMeshError {}

/// Standard RFC 4648 base64 decoder (ignores ASCII whitespace).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks_exact(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

#[derive(Clone, Default)]
pub struct RawMesh {
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

fn mat4_mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] =
                a[0][r] * b[c][0] + a[1][r] * b[c][1] + a[2][r] * b[c][2] + a[3][r] * b[c][3];
        }
    }
    out
}

fn mat4_mul_point(m: Mat4, p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

fn mat4_mul_dir(m: Mat4, v: [f32; 3]) -> [f32; 3] {
    let x = m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2];
    let y = m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2];
    let z = m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2];
    let len = (x * x + y * y + z * z).sqrt();
    if len > 1e-6 {
        [x / len, y / len, z / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn gltf_yup_to_zup(v: [f32; 3]) -> [f32; 3] {
    // Rotate +90° around X: (x, y, z) -> (x, -z, y)
    [v[0], -v[2], v[1]]
}

fn quat_to_mat4(q: [f32; 4]) -> Mat4 {
    let [x, y, z, w] = q;
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;
    [
        [1.0 - 2.0 * (yy + zz), 2.0 * (xy + wz), 2.0 * (xz - wy), 0.0],
        [2.0 * (xy - wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz + wx), 0.0],
        [2.0 * (xz + wy), 2.0 * (yz - wx), 1.0 - 2.0 * (xx + yy), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(arr) = node.get("matrix").and_then(Value::as_array) {
        if arr.len() == 16 {
            let mut m = MAT4_IDENTITY;
            for c in 0..4 {
                for r in 0..4 {
                    m[c][r] = arr[c * 4 + r].as_f64().unwrap_or(0.0) as f32;
                }
            }
            return m;
        }
    }
    let t = node
        .get("translation")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .map_or([0.0, 0.0, 0.0], |a| {
            [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
            ]
        });
    let r = node
        .get("rotation")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 4)
        .map_or([0.0, 0.0, 0.0, 1.0], |a| {
            [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
                a[3].as_f64().unwrap_or(1.0) as f32,
            ]
        });
    let s = node
        .get("scale")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .map_or([1.0, 1.0, 1.0], |a| {
            [
                a[0].as_f64().unwrap_or(1.0) as f32,
                a[1].as_f64().unwrap_or(1.0) as f32,
                a[2].as_f64().unwrap_or(1.0) as f32,
            ]
        });

    let tm = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ];
    let rm = quat_to_mat4(r);
    let sm = [
        [s[0], 0.0, 0.0, 0.0],
        [0.0, s[1], 0.0, 0.0],
        [0.0, 0.0, s[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mat4_mul(mat4_mul(tm, rm), sm)
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[inline]
fn read_f32_le(buf: &[u8], off: usize) -> Option<f32> {
    let b = buf.get(off..off + 4)?;
    Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_accessor_vec3(
    gltf: &Value,
    bin: &[u8],
    accessor_idx: usize,
) -> Result<Vec<[f32; 3]>, GdtfMeshError> {
    let acc = gltf
        .get("accessors")
        .and_then(|a| a.get(accessor_idx))
        .ok_or_else(|| GdtfMeshError::Glb(format!("Missing accessor {accessor_idx}")))?;
    let count =
        acc.get("count")
            .and_then(Value::as_u64)
            .ok_or_else(|| GdtfMeshError::Glb("Accessor missing count".into()))? as usize;
    let bv_idx = acc
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| GdtfMeshError::Glb("Accessor missing bufferView".into()))?
        as usize;
    let bv = gltf
        .get("bufferViews")
        .and_then(|b| b.get(bv_idx))
        .ok_or_else(|| GdtfMeshError::Glb(format!("Missing bufferView {bv_idx}")))?;

    let bv_offset = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = bv.get("byteStride").and_then(Value::as_u64).unwrap_or(12) as usize;
    let base = bv_offset + acc_offset;

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base + i * stride;
        let (Some(x), Some(y), Some(z)) = (
            read_f32_le(bin, off),
            read_f32_le(bin, off + 4),
            read_f32_le(bin, off + 8),
        ) else {
            return Err(GdtfMeshError::Glb("Buffer overrun reading VEC3".into()));
        };
        out.push([x, y, z]);
    }
    Ok(out)
}

fn read_accessor_indices(
    gltf: &Value,
    bin: &[u8],
    accessor_idx: usize,
) -> Result<Vec<u32>, GdtfMeshError> {
    let acc = gltf
        .get("accessors")
        .and_then(|a| a.get(accessor_idx))
        .ok_or_else(|| GdtfMeshError::Glb(format!("Missing index accessor {accessor_idx}")))?;
    let count = acc
        .get("count")
        .and_then(Value::as_u64)
        .ok_or_else(|| GdtfMeshError::Glb("Index accessor missing count".into()))?
        as usize;
    let comp_type = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .unwrap_or(5123);
    let bv_idx = acc
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| GdtfMeshError::Glb("Index accessor missing bufferView".into()))?
        as usize;
    let bv = gltf
        .get("bufferViews")
        .and_then(|b| b.get(bv_idx))
        .ok_or_else(|| GdtfMeshError::Glb(format!("Missing index bufferView {bv_idx}")))?;

    let elem_size: usize = match comp_type {
        5121 => 1,
        5123 => 2,
        5125 => 4,
        other => {
            return Err(GdtfMeshError::Glb(format!(
                "Unsupported index componentType {other}"
            )));
        }
    };
    let bv_offset = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .unwrap_or(elem_size as u64) as usize;
    let base = bv_offset + acc_offset;

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base + i * stride;
        if off + elem_size > bin.len() {
            return Err(GdtfMeshError::Glb("Buffer overrun reading indices".into()));
        }
        let idx = match comp_type {
            5121 => bin[off] as u32,
            5123 => read_u16_le(bin, off)
                .ok_or_else(|| GdtfMeshError::Glb("Buffer overrun reading u16 index".into()))?
                as u32,
            5125 => read_u32_le(bin, off)
                .ok_or_else(|| GdtfMeshError::Glb("Buffer overrun reading u32 index".into()))?,
            _ => unreachable!(),
        };
        out.push(idx);
    }
    Ok(out)
}

fn compute_smooth_normals(verts: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![[0.0f32; 3]; verts.len()];
    for tri in indices.chunks_exact(3) {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if ia >= verts.len() || ib >= verts.len() || ic >= verts.len() {
            continue;
        }
        let a = verts[ia];
        let b = verts[ib];
        let c = verts[ic];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        for idx in [ia, ib, ic] {
            acc[idx][0] += n[0];
            acc[idx][1] += n[1];
            acc[idx][2] += n[2];
        }
    }
    for n in &mut acc {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-6 {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        } else {
            *n = [0.0, 0.0, 1.0];
        }
    }
    acc
}

/// Decode a glTF 2.0 binary (`.glb`) buffer into a single Z-up mesh in meters.
pub fn decode_glb(bytes: &[u8]) -> Result<RawMesh, GdtfMeshError> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err(GdtfMeshError::Glb("Invalid GLB magic header".into()));
    }
    let version =
        read_u32_le(bytes, 4).ok_or_else(|| GdtfMeshError::Glb("Invalid GLB header".into()))?;
    if version != 2 {
        return Err(GdtfMeshError::Glb(format!(
            "Unsupported GLB version {version}"
        )));
    }

    let mut offset = 12usize;
    let mut json_bytes: Option<&[u8]> = None;
    let mut bin_bytes: &[u8] = &[];
    while offset + 8 <= bytes.len() {
        let Some(chunk_len) = read_u32_le(bytes, offset).map(|v| v as usize) else {
            break;
        };
        let chunk_type = &bytes[offset + 4..offset + 8];
        offset += 8;
        if offset + chunk_len > bytes.len() {
            return Err(GdtfMeshError::Glb("Truncated GLB chunk".into()));
        }
        if chunk_type == b"JSON" {
            json_bytes = Some(&bytes[offset..offset + chunk_len]);
        } else if chunk_type == b"BIN\0" {
            bin_bytes = &bytes[offset..offset + chunk_len];
        }
        offset += chunk_len;
    }

    let json_slice = json_bytes.ok_or_else(|| GdtfMeshError::Glb("Missing JSON chunk".into()))?;
    let gltf: Value =
        serde_json::from_slice(json_slice).map_err(|e| GdtfMeshError::Glb(e.to_string()))?;

    let nodes = gltf.get("nodes").and_then(Value::as_array);
    let meshes = gltf
        .get("meshes")
        .and_then(Value::as_array)
        .ok_or_else(|| GdtfMeshError::Glb("GLB contains no meshes".into()))?;

    // Determine root nodes to traverse
    let mut roots: Vec<usize> = Vec::new();
    if let Some(scenes) = gltf.get("scenes").and_then(Value::as_array) {
        let scene_idx = gltf.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
        if let Some(scene_nodes) = scenes
            .get(scene_idx)
            .and_then(|s| s.get("nodes"))
            .and_then(Value::as_array)
        {
            for n in scene_nodes {
                if let Some(idx) = n.as_u64() {
                    roots.push(idx as usize);
                }
            }
        }
    }

    let mut out = RawMesh::default();
    let mut append_mesh = |mesh_idx: usize, world: Mat4| -> Result<(), GdtfMeshError> {
        let Some(mesh) = meshes.get(mesh_idx) else {
            return Ok(());
        };
        let Some(prims) = mesh.get("primitives").and_then(Value::as_array) else {
            return Ok(());
        };
        for prim in prims {
            let mode = prim.get("mode").and_then(Value::as_u64).unwrap_or(4);
            if mode != 4 {
                continue; // Only TRIANGLES
            }
            let Some(pos_acc) = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(Value::as_u64)
            else {
                continue;
            };
            let raw_pos = read_accessor_vec3(&gltf, bin_bytes, pos_acc as usize)?;
            let raw_norm = prim
                .get("attributes")
                .and_then(|a| a.get("NORMAL"))
                .and_then(Value::as_u64)
                .and_then(|idx| read_accessor_vec3(&gltf, bin_bytes, idx as usize).ok());
            let raw_idx = match prim.get("indices").and_then(Value::as_u64) {
                Some(idx) => read_accessor_indices(&gltf, bin_bytes, idx as usize)?,
                None => (0..raw_pos.len() as u32).collect(),
            };

            let transformed_pos: Vec<[f32; 3]> = raw_pos
                .iter()
                .map(|&p| gltf_yup_to_zup(mat4_mul_point(world, p)))
                .collect();
            let transformed_norm: Vec<[f32; 3]> = match raw_norm {
                Some(ns) if ns.len() == raw_pos.len() => ns
                    .iter()
                    .map(|&n| gltf_yup_to_zup(mat4_mul_dir(world, n)))
                    .collect(),
                _ => compute_smooth_normals(&transformed_pos, &raw_idx),
            };

            let base_v = out.vertices.len() as u32;
            out.vertices.extend_from_slice(&transformed_pos);
            out.normals.extend_from_slice(&transformed_norm);
            out.indices.extend(raw_idx.into_iter().map(|i| i + base_v));
        }
        Ok(())
    };

    if let Some(nodes_arr) = nodes {
        if roots.is_empty() {
            roots.extend(0..nodes_arr.len());
        }
        let mut stack: Vec<(usize, Mat4)> = roots.into_iter().map(|r| (r, MAT4_IDENTITY)).collect();
        while let Some((node_idx, parent_m)) = stack.pop() {
            let Some(node) = nodes_arr.get(node_idx) else {
                continue;
            };
            let world = mat4_mul(parent_m, node_local_matrix(node));
            if let Some(m_idx) = node.get("mesh").and_then(Value::as_u64) {
                append_mesh(m_idx as usize, world)?;
            }
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for ch in children {
                    if let Some(c_idx) = ch.as_u64() {
                        stack.push((c_idx as usize, world));
                    }
                }
            }
        }
    } else {
        for i in 0..meshes.len() {
            append_mesh(i, MAT4_IDENTITY)?;
        }
    }

    Ok(out)
}

/// Decode an Autodesk `.3ds` binary mesh (used by GDTF 1.0/1.1 archives) into a
/// Z-up [`RawMesh`].
pub fn decode_3ds(bytes: &[u8]) -> Result<RawMesh, GdtfMeshError> {
    if bytes.len() < 6 || u16::from_le_bytes([bytes[0], bytes[1]]) != 0x4D4D {
        return Err(GdtfMeshError::Glb("Invalid 3DS magic header".into()));
    }

    let mut out = RawMesh::default();

    fn parse_chunks(
        data: &[u8],
        mut pos: usize,
        end: usize,
        out: &mut RawMesh,
        obj_base: &mut u32,
    ) {
        while pos + 6 <= end && pos + 6 <= data.len() {
            let id = u16::from_le_bytes([data[pos], data[pos + 1]]);
            let len =
                u32::from_le_bytes([data[pos + 2], data[pos + 3], data[pos + 4], data[pos + 5]])
                    as usize;
            if len < 6 || pos + len > end || pos + len > data.len() {
                break;
            }
            let body_start = pos + 6;
            let chunk_end = pos + len;
            match id {
                0x4D4D | 0x3D3D => {
                    parse_chunks(data, body_start, chunk_end, out, obj_base);
                }
                0x4000 => {
                    // Object block starts with a null-terminated ASCII name
                    let mut p = body_start;
                    while p < chunk_end && data[p] != 0 {
                        p += 1;
                    }
                    if p < chunk_end {
                        parse_chunks(data, p + 1, chunk_end, out, obj_base);
                    }
                }
                0x4100 => {
                    *obj_base = out.vertices.len() as u32;
                    parse_chunks(data, body_start, chunk_end, out, obj_base);
                }
                0x4110 => {
                    // Vertex list: u16 count, then count * 3 * f32
                    if body_start + 2 <= chunk_end {
                        let count =
                            u16::from_le_bytes([data[body_start], data[body_start + 1]]) as usize;
                        let mut p = body_start + 2;
                        for _ in 0..count {
                            if p + 12 > chunk_end {
                                break;
                            }
                            let (Some(x), Some(y), Some(z)) = (
                                read_f32_le(data, p),
                                read_f32_le(data, p + 4),
                                read_f32_le(data, p + 8),
                            ) else {
                                break;
                            };
                            out.vertices.push([x, y, z]);
                            p += 12;
                        }
                    }
                }
                0x4120 if body_start + 2 <= chunk_end => {
                    // Face list: u16 count, then count * (3 * u16 indices + u16 flags)
                    let count =
                        u16::from_le_bytes([data[body_start], data[body_start + 1]]) as usize;
                    let mut p = body_start + 2;
                    let base = *obj_base;
                    let max_v = out.vertices.len() as u32;
                    for _ in 0..count {
                        if p + 8 > chunk_end {
                            break;
                        }
                        let a = base + u16::from_le_bytes([data[p], data[p + 1]]) as u32;
                        let b = base + u16::from_le_bytes([data[p + 2], data[p + 3]]) as u32;
                        let c = base + u16::from_le_bytes([data[p + 4], data[p + 5]]) as u32;
                        if a < max_v && b < max_v && c < max_v {
                            out.indices.extend_from_slice(&[a, b, c]);
                        }
                        p += 8;
                    }
                }
                _ => {}
            }
            pos = chunk_end;
        }
    }

    let mut obj_base = 0u32;
    parse_chunks(bytes, 0, bytes.len(), &mut out, &mut obj_base);
    if out.vertices.is_empty() || out.indices.is_empty() {
        return Err(GdtfMeshError::Glb("3DS file contains no triangles".into()));
    }
    out.normals = compute_smooth_normals(&out.vertices, &out.indices);
    Ok(out)
}

fn decode_mesh_auto(bytes: &[u8]) -> Result<RawMesh, GdtfMeshError> {
    if bytes.len() >= 4 && &bytes[0..4] == b"glTF" {
        decode_glb(bytes)
    } else if bytes.len() >= 6 && u16::from_le_bytes([bytes[0], bytes[1]]) == 0x4D4D {
        decode_3ds(bytes)
    } else {
        Err(GdtfMeshError::Glb(
            "Unsupported 3D mesh format (expected GLB or 3DS)".into(),
        ))
    }
}

#[derive(Clone, Debug)]
struct GdtfModelDef {
    file: String,
    primitive_type: String,
    length: f32,
    width: f32,
    height: f32,
    svg_offset: [f32; 2],
    svg_front_offset: [f32; 2],
    svg_side_offset: [f32; 2],
}

/// Parse GDTF `Position="{r00,r01,r02,tx}{r10,r11,r12,ty}{r20,r21,r22,tz}{0,0,0,1}"`
/// (row-major in XML) into column-major `Mat4`.
fn parse_gdtf_matrix(s: &str) -> Mat4 {
    let nums: Vec<f32> = s
        .split(|c: char| c == '{' || c == '}' || c == ',' || c.is_ascii_whitespace())
        .filter(|tok| !tok.is_empty())
        .filter_map(|tok| tok.parse::<f32>().ok())
        .collect();
    if nums.len() != 16 {
        return MAT4_IDENTITY;
    }
    // XML is row-major: row r, col c => nums[r * 4 + c]
    let mut m = MAT4_IDENTITY;
    for r in 0..4 {
        for c in 0..4 {
            m[c][r] = nums[r * 4 + c];
        }
    }
    m
}

fn build_primitive_cylinder_range(
    rx_bot: f32,
    ry_bot: f32,
    rx_top: f32,
    ry_top: f32,
    z_bot: f32,
    z_top: f32,
    sides: usize,
) -> RawMesh {
    let mut verts = Vec::new();
    let mut norms = Vec::new();
    let mut indices = Vec::new();
    let step = std::f32::consts::TAU / sides as f32;

    for i in 0..sides {
        let a0 = i as f32 * step;
        let a1 = (i + 1) as f32 * step;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let b0 = [c0 * rx_bot, s0 * ry_bot, z_bot];
        let b1 = [c1 * rx_bot, s1 * ry_bot, z_bot];
        let t0 = [c0 * rx_top, s0 * ry_top, z_top];
        let t1 = [c1 * rx_top, s1 * ry_top, z_top];

        // Bottom cap (-Z)
        let base = verts.len() as u32;
        verts.extend_from_slice(&[[0.0, 0.0, z_bot], b1, b0]);
        norms.extend_from_slice(&[[0.0, 0.0, -1.0]; 3]);
        indices.extend_from_slice(&[base, base + 1, base + 2]);

        // Top cap (+Z)
        let base = verts.len() as u32;
        verts.extend_from_slice(&[[0.0, 0.0, z_top], t0, t1]);
        norms.extend_from_slice(&[[0.0, 0.0, 1.0]; 3]);
        indices.extend_from_slice(&[base, base + 1, base + 2]);

        // Side quad
        let n0 = [c0, s0, 0.0];
        let n1 = [c1, s1, 0.0];
        let base = verts.len() as u32;
        verts.extend_from_slice(&[b0, b1, t1, t0]);
        norms.extend_from_slice(&[n0, n1, n1, n0]);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    RawMesh {
        vertices: verts,
        normals: norms,
        indices,
    }
}

fn build_primitive_cylinder(length: f32, width: f32, height: f32, sides: usize) -> RawMesh {
    let rx = (length * 0.5).max(0.01);
    let ry = (width * 0.5).max(0.01);
    let hz = (height * 0.5).max(0.002);
    build_primitive_cylinder_range(rx, ry, rx, ry, -hz, hz, sides)
}

/// Build a GDTF `Conventional` / `Conventional1_1` primitive anchored in `z ∈ [-height, 0]`
/// per GDTF 1.2 (mounting origin at `z = 0`, beam aperture at `z = -height`):
/// conical rear cap + main cylindrical barrel + U-yoke arms.
fn build_primitive_conventional(length: f32, width: f32, height: f32) -> RawMesh {
    let rx = (length * 0.5).max(0.02);
    let ry = (width * 0.5).max(0.02);
    let h = height.max(0.05);
    let cap_z = -h * 0.24;
    let mut out = build_primitive_cylinder_range(rx, ry, rx, ry, -h, cap_z, 16);
    let rear = build_primitive_cylinder_range(rx, ry, rx * 0.65, ry * 0.65, cap_z, 0.0, 16);
    let off = out.vertices.len() as u32;
    out.vertices.extend(rear.vertices);
    out.normals.extend(rear.normals);
    out.indices
        .extend(rear.indices.into_iter().map(|i| i + off));
    out
}

fn build_primitive_box(length: f32, width: f32, height: f32) -> RawMesh {
    let hx = (length * 0.5).max(0.01);
    let hy = (width * 0.5).max(0.01);
    let hz = (height * 0.5).max(0.002);
    let mut verts = Vec::with_capacity(24);
    let mut norms = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let faces: [([[f32; 3]; 4], [f32; 3]); 6] = [
        (
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
            [0.0, 0.0, 1.0],
        ),
        (
            [
                [-hx, hy, -hz],
                [hx, hy, -hz],
                [hx, -hy, -hz],
                [-hx, -hy, -hz],
            ],
            [0.0, 0.0, -1.0],
        ),
        (
            [[hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz], [hx, -hy, hz]],
            [1.0, 0.0, 0.0],
        ),
        (
            [
                [-hx, hy, -hz],
                [-hx, -hy, -hz],
                [-hx, -hy, hz],
                [-hx, hy, hz],
            ],
            [-1.0, 0.0, 0.0],
        ),
        (
            [[hx, hy, -hz], [-hx, hy, -hz], [-hx, hy, hz], [hx, hy, hz]],
            [0.0, 1.0, 0.0],
        ),
        (
            [
                [-hx, -hy, -hz],
                [hx, -hy, -hz],
                [hx, -hy, hz],
                [-hx, -hy, hz],
            ],
            [0.0, -1.0, 0.0],
        ),
    ];
    for (quad, n) in faces {
        let base = verts.len() as u32;
        verts.extend_from_slice(&quad);
        norms.extend_from_slice(&[n; 4]);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    RawMesh {
        vertices: verts,
        normals: norms,
        indices,
    }
}

/// Scale a decoded mesh around its local origin `(0, 0, 0)` so its bounding box
/// matches the GDTF `<Model Length="..." Width="..." Height="..."/>` dimensions
/// in meters (GDTF 1.2 §5.2). Handles GLBs exported in millimeters, centimeters,
/// or inches without a glTF node scale.
fn fit_mesh_to_model_dimensions(mesh: &mut RawMesh, length: f32, width: f32, height: f32) {
    if mesh.vertices.is_empty() {
        return;
    }
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for k in 0..3 {
            mn[k] = mn[k].min(v[k]);
            mx[k] = mx[k].max(v[k]);
        }
    }
    let span = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
    let target = [length, width, height];

    // Collect valid per-axis scale ratios; fall back to mean ratio for flat axes.
    let mut scales = [None; 3];
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for k in 0..3 {
        if span[k] > 1e-5 && target[k] > 1e-5 {
            let s = target[k] / span[k];
            scales[k] = Some(s);
            sum += s;
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    let fallback = sum / count as f32;
    let sx = scales[0].unwrap_or(fallback);
    let sy = scales[1].unwrap_or(fallback);
    let sz = scales[2].unwrap_or(fallback);

    if (sx - 1.0).abs() < 1e-3 && (sy - 1.0).abs() < 1e-3 && (sz - 1.0).abs() < 1e-3 {
        return;
    }

    for v in &mut mesh.vertices {
        v[0] *= sx;
        v[1] *= sy;
        v[2] *= sz;
    }
    let inv = [1.0 / sx, 1.0 / sy, 1.0 / sz];
    for n in &mut mesh.normals {
        n[0] *= inv[0];
        n[1] *= inv[1];
        n[2] *= inv[2];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-6 {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        }
    }
}

/// Parse a GDTF `description.xml` and its referenced `.glb` blobs into an
/// articulated [`FixtureModel3D`].
pub fn parse_gdtf_model(
    description_xml: &str,
    models_glb: &HashMap<String, Vec<u8>>,
) -> Result<FixtureModel3D, GdtfMeshError> {
    parse_gdtf_model_with_svg(
        description_xml,
        models_glb,
        &HashMap::new(),
        None,
        MAX_TRIANGLES_PER_FIXTURE,
    )
}

/// Same as [`parse_gdtf_model`] with an explicit triangle budget guard.
pub fn parse_gdtf_model_with_limit(
    description_xml: &str,
    models_glb: &HashMap<String, Vec<u8>>,
    max_triangles: usize,
) -> Result<FixtureModel3D, GdtfMeshError> {
    parse_gdtf_model_with_svg(
        description_xml,
        models_glb,
        &HashMap::new(),
        None,
        max_triangles,
    )
}

/// Parse a GDTF `description.xml`, its `.glb`/`.3ds` meshes, and optional 2D SVG symbols
/// (`models/svg/` and vector `thumbnail.svg`) into an articulated [`FixtureModel3D`].
pub fn parse_gdtf_model_with_svg(
    description_xml: &str,
    models_glb: &HashMap<String, Vec<u8>>,
    models_svg: &HashMap<String, String>,
    thumbnail_svg: Option<&str>,
    max_triangles: usize,
) -> Result<FixtureModel3D, GdtfMeshError> {
    let mut reader = Reader::from_str(description_xml);
    reader.config_mut().trim_text(true);

    let mut model_defs: HashMap<String, GdtfModelDef> = HashMap::new();
    let mut has_custom_mesh = false;
    let mut glb_cache: HashMap<String, RawMesh> = HashMap::new();
    let mut out = FixtureModel3D::default();

    let mut in_models = false;
    let mut in_geometries = false;
    let mut geom_depth = 0usize;

    // Stack of (role, accumulated_matrix_from_role_pivot)
    let mut stack: Vec<(PartRole, Mat4)> = Vec::new();
    let mut has_yoke = false;
    let mut has_head = false;
    let mut has_beam_offset = false;
    let mut max_beam_radius: f32 = 0.0;

    let mut buf = Vec::new();
    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| GdtfMeshError::Xml(e.to_string()))?;
        let (is_start, is_empty, tag_name, attrs_raw) = match ev {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let mut map = HashMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
                    let v = String::from_utf8_lossy(a.value.as_ref()).into_owned();
                    map.insert(k, v);
                }
                (true, false, name, map)
            }
            Event::Empty(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let mut map = HashMap::new();
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
                    let v = String::from_utf8_lossy(a.value.as_ref()).into_owned();
                    map.insert(k, v);
                }
                (false, true, name, map)
            }
            Event::End(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if name == "Models" {
                    in_models = false;
                } else if name == "Geometries" {
                    in_geometries = false;
                } else if in_geometries && geom_depth > 0 {
                    geom_depth -= 1;
                    stack.pop();
                }
                buf.clear();
                continue;
            }
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };

        if tag_name == "Models" && is_start {
            in_models = true;
            buf.clear();
            continue;
        }
        if tag_name == "Geometries" && is_start {
            in_geometries = true;
            buf.clear();
            continue;
        }

        if in_models && tag_name == "Model" {
            if let Some(name) = attrs_raw.get("Name") {
                model_defs.insert(
                    name.clone(),
                    GdtfModelDef {
                        file: attrs_raw.get("File").cloned().unwrap_or_default(),
                        primitive_type: attrs_raw.get("PrimitiveType").cloned().unwrap_or_default(),
                        length: attrs_raw
                            .get("Length")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0.2),
                        width: attrs_raw
                            .get("Width")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0.2),
                        height: attrs_raw
                            .get("Height")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0.2),
                        svg_offset: [
                            attrs_raw
                                .get("SVGOffsetX")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0.0),
                            attrs_raw
                                .get("SVGOffsetY")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0.0),
                        ],
                        svg_front_offset: [
                            attrs_raw
                                .get("SVGFrontOffsetX")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0.0),
                            attrs_raw
                                .get("SVGFrontOffsetY")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0.0),
                        ],
                        svg_side_offset: [
                            attrs_raw
                                .get("SVGSideOffsetX")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0.0),
                            attrs_raw
                                .get("SVGSideOffsetY")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0.0),
                        ],
                    },
                );
            }
        } else if in_geometries {
            let local_m = attrs_raw
                .get("Position")
                .map_or(MAT4_IDENTITY, |s| parse_gdtf_matrix(s));
            let (parent_role, parent_m) = stack
                .last()
                .copied()
                .unwrap_or((PartRole::Base, MAT4_IDENTITY));
            let accum_m = mat4_mul(parent_m, local_m);

            let node_name_low = attrs_raw
                .get("Name")
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();

            let is_optical_beam = tag_name == "Beam"
                && !node_name_low.contains("display")
                && !(has_head && parent_role == PartRole::Base);

            let (node_role, node_matrix_in_pivot) = if is_optical_beam {
                if !has_beam_offset {
                    out.beam_offset = [accum_m[3][0], accum_m[3][1], accum_m[3][2]];
                    has_beam_offset = true;
                }
                if let Some(mdef) = attrs_raw.get("Model").and_then(|m| model_defs.get(m)) {
                    let r = (mdef.length.min(mdef.width) * 0.5).clamp(0.02, 0.35);
                    if r > max_beam_radius {
                        max_beam_radius = r;
                        out.beam_radius = r;
                    }
                }
                (PartRole::Lens, accum_m)
            } else if tag_name == "Axis" {
                if !has_yoke && (parent_role == PartRole::Base || node_name_low.contains("yoke")) {
                    out.yoke_pivot = accum_m;
                    has_yoke = true;
                    (PartRole::Yoke, MAT4_IDENTITY)
                } else if !has_head
                    && (parent_role == PartRole::Yoke || node_name_low.contains("head"))
                {
                    out.head_pivot = accum_m;
                    has_head = true;
                    (PartRole::Head, MAT4_IDENTITY)
                } else {
                    (parent_role, accum_m)
                }
            } else {
                (parent_role, accum_m)
            };

            // Emit mesh if this node references a <Model>
            if let Some(model_name) = attrs_raw.get("Model") {
                if let Some(mdef) = model_defs.get(model_name) {
                    let prim_low = mdef.primitive_type.to_ascii_lowercase();
                    let raw_opt = if !mdef.file.is_empty() {
                        let base_mesh = if let Some(cached) = glb_cache.get(&mdef.file) {
                            Some(cached.clone())
                        } else if let Some(mesh_bytes) = models_glb.get(&mdef.file) {
                            let decoded = decode_mesh_auto(mesh_bytes)?;
                            glb_cache.insert(mdef.file.clone(), decoded.clone());
                            Some(decoded)
                        } else {
                            None
                        };
                        base_mesh.map(|mut m| {
                            fit_mesh_to_model_dimensions(
                                &mut m,
                                mdef.length,
                                mdef.width,
                                mdef.height,
                            );
                            has_custom_mesh = true;
                            m
                        })
                    } else if prim_low == "conventional" || prim_low == "conventional1_1" {
                        Some(build_primitive_conventional(
                            mdef.length,
                            mdef.width,
                            mdef.height,
                        ))
                    } else if prim_low == "cylinder" {
                        Some(build_primitive_cylinder(
                            mdef.length,
                            mdef.width,
                            mdef.height,
                            16,
                        ))
                    } else if prim_low == "cube"
                        || prim_low == "base"
                        || prim_low == "base1_1"
                        || prim_low == "yoke"
                        || prim_low == "head"
                        || prim_low == "scanner"
                        || prim_low == "scanner1_1"
                        || prim_low == "sphere"
                    {
                        Some(build_primitive_box(mdef.length, mdef.width, mdef.height))
                    } else {
                        None // Skip Pigtail / Undefined without file
                    };

                    if let Some(raw) = raw_opt {
                        if !raw.vertices.is_empty() && !raw.indices.is_empty() {
                            let tris = raw.indices.len() / 3;
                            out.triangle_count += tris;
                            if out.triangle_count > max_triangles {
                                return Err(GdtfMeshError::TooManyTriangles {
                                    count: out.triangle_count,
                                    limit: max_triangles,
                                });
                            }
                            out.parts.push(FixturePartMesh {
                                role: node_role,
                                local_matrix: node_matrix_in_pivot,
                                vertices: raw.vertices,
                                normals: raw.normals,
                                indices: raw.indices,
                            });
                        }
                    }
                }
            }

            if is_start && !is_empty {
                geom_depth += 1;
                stack.push((node_role, node_matrix_in_pivot));
            }
        }
        buf.clear();
    }

    // Require at least one structural body part (avoid rendering only a floating lens disk)
    let has_body = out.parts.iter().any(|p| p.role != PartRole::Lens);
    if out.parts.is_empty() || !has_body {
        return Err(GdtfMeshError::EmptyModel);
    }

    // Populate optional 2D SVG symbols (GDTF 1.2 models/svg/ first, then vector thumbnail.svg)
    let mut seen_files: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for mdef in model_defs.values() {
        if mdef.file.is_empty() || !seen_files.insert(mdef.file.as_str()) {
            continue;
        }
        if let Some(svg) = models_svg.get(&mdef.file) {
            out.svg_symbols
                .top
                .extend(crate::gdtf_svg::parse_svg_symbol(
                    svg,
                    Some(mdef.svg_offset),
                ));
        }
        if let Some(svg) = models_svg.get(&format!("{}_front", mdef.file)) {
            out.svg_symbols
                .front
                .extend(crate::gdtf_svg::parse_svg_symbol(
                    svg,
                    Some(mdef.svg_front_offset),
                ));
        }
        if let Some(svg) = models_svg.get(&format!("{}_side", mdef.file)) {
            out.svg_symbols
                .side
                .extend(crate::gdtf_svg::parse_svg_symbol(
                    svg,
                    Some(mdef.svg_side_offset),
                ));
        }
    }
    if out.svg_symbols.top.is_empty() {
        if let Some(thumb) = thumbnail_svg {
            out.svg_symbols.top = crate::gdtf_svg::parse_svg_symbol(thumb, None);
        }
    }

    out.primitive_only = !has_custom_mesh
        && out.svg_symbols.top.is_empty()
        && out.svg_symbols.front.is_empty()
        && out.svg_symbols.side.is_empty();

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid GLB containing one triangle in Y-up coordinates.
    fn make_triangle_glb() -> Vec<u8> {
        let positions: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let indices: [u16; 3] = [0, 1, 2];
        let mut bin = Vec::new();
        for p in positions {
            for f in p {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let json = format!(
            r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{{"mesh": 0, "scale": [0.5, 0.5, 0.5]}}],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1}}]}}],
              "buffers": [{{"byteLength": {}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
              ],
              "accessors": [
                {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}}
              ]
            }}"#,
            bin.len()
        );
        let mut json_bytes = json.into_bytes();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);
        glb
    }

    #[test]
    fn decode_glb_applies_node_scale_and_yup_to_zup() {
        let glb = make_triangle_glb();
        let mesh = decode_glb(&glb).expect("valid GLB");
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        // (0, 1, 0) * scale 0.5 = (0, 0.5, 0) in Y-up => (0, 0, 0.5) in Z-up
        assert!((mesh.vertices[2][2] - 0.5).abs() < 1e-5);
        assert_eq!(mesh.normals.len(), 3);
    }

    #[test]
    fn parse_gdtf_hierarchy_and_triangle_budget() {
        let xml = r#"<GDTF DataVersion="1.2"><FixtureType Name="TestSpot">
          <Models>
            <Model Name="Base" Length="0.3" Width="0.2" Height="0.1" PrimitiveType="Undefined" File="base"/>
            <Model Name="Yoke" Length="0.3" Width="0.1" Height="0.3" PrimitiveType="Undefined" File="yoke"/>
            <Model Name="Head" Length="0.2" Width="0.2" Height="0.3" PrimitiveType="Undefined" File="head"/>
            <Model Name="Beam" Length="0.1" Width="0.1" Height="0.01" PrimitiveType="Cylinder" File=""/>
            <Model Name="Display" Length="0.07" Width="0.05" Height="0.002" PrimitiveType="Cube" File=""/>
          </Models>
          <Geometries>
            <Geometry Name="Base" Model="Base">
              <Axis Name="Yoke" Model="Yoke" Position="{1,0,0,0}{0,1,0,0}{0,0,1,-0.15}{0,0,0,1}">
                <Axis Name="Head" Model="Head" Position="{1,0,0,0}{0,1,0,0}{0,0,1,-0.25}{0,0,0,1}">
                  <Beam Name="Beam" Model="Beam" Position="{1,0,0,0}{0,1,0,0}{0,0,1,-0.12}{0,0,0,1}"/>
                </Axis>
              </Axis>
              <Beam Name="Display" Model="Display" Position="{1,0,0,0}{0,1,0,0}{0,0,1,-0.04}{0,0,0,1}"/>
            </Geometry>
          </Geometries>
        </FixtureType></GDTF>"#;

        let tri_glb = make_triangle_glb();
        let mut blobs = HashMap::new();
        blobs.insert("base".into(), tri_glb.clone());
        blobs.insert("yoke".into(), tri_glb.clone());
        blobs.insert("head".into(), tri_glb);

        let model = parse_gdtf_model(xml, &blobs).expect("parsed model");
        assert_eq!(model.parts.len(), 5);
        assert_eq!(model.parts[0].role, PartRole::Base);
        assert_eq!(model.parts[1].role, PartRole::Yoke);
        assert_eq!(model.parts[2].role, PartRole::Head);
        assert_eq!(model.parts[3].role, PartRole::Lens);
        assert_eq!(model.parts[4].role, PartRole::Base); // Display stays on Base
        assert!((model.yoke_pivot[3][2] - (-0.15)).abs() < 1e-5);
        assert!((model.head_pivot[3][2] - (-0.25)).abs() < 1e-5);
        assert!((model.beam_offset[2] - (-0.12)).abs() < 1e-5);
        assert!((model.beam_radius - 0.05).abs() < 1e-5);

        // Guard rejects models exceeding triangle budget
        let err = parse_gdtf_model_with_limit(xml, &blobs, 5).unwrap_err();
        assert!(matches!(err, GdtfMeshError::TooManyTriangles { .. }));
    }

    #[test]
    fn base64_roundtrip() {
        assert_eq!(
            decode_base64("SGVsbG8=").as_deref(),
            Some(b"Hello".as_slice())
        );
        assert_eq!(decode_base64("YWJj").as_deref(), Some(b"abc".as_slice()));
    }

    #[test]
    fn fit_mesh_scales_millimeter_glb_to_xml_meters() {
        let mut mesh = RawMesh {
            vertices: vec![
                [-124.0, -114.0, -208.5],
                [124.0, 114.0, 208.5],
                [0.0, 0.0, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
        };
        fit_mesh_to_model_dimensions(&mut mesh, 0.248, 0.228, 0.417);
        assert!((mesh.vertices[0][0] - (-0.124)).abs() < 1e-5);
        assert!((mesh.vertices[1][1] - 0.114).abs() < 1e-5);
        assert!((mesh.vertices[1][2] - 0.2085).abs() < 1e-5);
        // Pivot at origin stays at (0, 0, 0)
        assert_eq!(mesh.vertices[2], [0.0, 0.0, 0.0]);
    }

    #[test]
    fn decode_3ds_parses_vertices_and_faces() {
        fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
            let mut out = Vec::with_capacity(6 + body.len());
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&((6 + body.len()) as u32).to_le_bytes());
            out.extend_from_slice(body);
            out
        }
        let mut vbody = Vec::new();
        vbody.extend_from_slice(&3u16.to_le_bytes());
        for p in [[0.0f32, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 50.0]] {
            for f in p {
                vbody.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mut fbody = Vec::new();
        fbody.extend_from_slice(&1u16.to_le_bytes());
        for i in [0u16, 1, 2, 0] {
            fbody.extend_from_slice(&i.to_le_bytes());
        }
        let mut trimesh = Vec::new();
        trimesh.extend_from_slice(&chunk(0x4110, &vbody));
        trimesh.extend_from_slice(&chunk(0x4120, &fbody));
        let mut obj_body = b"Body\0".to_vec();
        obj_body.extend_from_slice(&chunk(0x4100, &trimesh));
        let editor = chunk(0x3D3D, &chunk(0x4000, &obj_body));
        let main = chunk(0x4D4D, &editor);

        let mesh = decode_3ds(&main).expect("valid 3DS");
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert!((mesh.vertices[2][2] - 50.0).abs() < 1e-5);
    }

    #[test]
    fn lens_only_model_returns_empty_to_trigger_procedural_fallback() {
        let xml = r#"<GDTF DataVersion="1.1"><FixtureType Name="LensOnly">
          <Models>
            <Model Name="Body" Length="0.3" Width="0.2" Height="0.2" PrimitiveType="Undefined" File="missing_mesh"/>
            <Model Name="Beam" Length="0.15" Width="0.15" Height="0.01" PrimitiveType="Cylinder" File=""/>
          </Models>
          <Geometries>
            <Geometry Name="Body" Model="Body">
              <Beam Name="Beam" Model="Beam"/>
            </Geometry>
          </Geometries>
        </FixtureType></GDTF>"#;
        let err = parse_gdtf_model(xml, &HashMap::new()).unwrap_err();
        assert!(matches!(err, GdtfMeshError::EmptyModel));
    }

    #[test]
    fn conventional1_1_primitive_anchors_to_neg_z_and_sets_primitive_only() {
        let xml = r#"<GDTF DataVersion="1.2"><FixtureType Name="RushParTest">
          <Models>
            <Model Name="Body" Length="0.18" Width="0.18" Height="0.384" PrimitiveType="Conventional1_1" File=""/>
            <Model Name="Beam" Length="0.145" Width="0.145" Height="0.02" PrimitiveType="Cylinder" File=""/>
          </Models>
          <Geometries>
            <Geometry Name="Body" Model="Body" Position="{1,0,0,0}{0,1,0,0}{0,0,1,0}{0,0,0,1}">
              <Beam Name="Beam" Model="Beam" Position="{1,0,0,0}{0,1,0,0}{0,0,1,-0.36}{0,0,0,1}"/>
            </Geometry>
          </Geometries>
        </FixtureType></GDTF>"#;
        let model = parse_gdtf_model(xml, &HashMap::new()).expect("parse conventional");
        assert!(model.primitive_only);
        let body = model
            .parts
            .iter()
            .find(|p| p.role == PartRole::Base)
            .expect("body");
        let z_min = body
            .vertices
            .iter()
            .map(|v| v[2])
            .fold(f32::INFINITY, f32::min);
        let z_max = body
            .vertices
            .iter()
            .map(|v| v[2])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (z_max - 0.0).abs() < 1e-4,
            "expected rear z_max=0, got {z_max}"
        );
        assert!(
            (z_min - (-0.384)).abs() < 1e-4,
            "expected front z_min=-0.384, got {z_min}"
        );
    }
}
