//! Pure-Rust binary glTF 2.0 (`.glb` / `.gltf`) mesh decoder for MVR scenery & trusses.

use serde_json::Value;

use crate::error::FileError;

/// Decoded 3D mesh primitive in Z-up meters (layout-compatible with `viz-core::SceneryMesh`).
#[derive(Debug, Clone, PartialEq)]
pub struct MvrMesh {
    pub name: String,
    pub layer: String,
    pub color: [f32; 3],
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

/// Compute smooth per-vertex normals from triangle indices.
pub fn compute_smooth_normals(vertices: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![[0.0_f32; 3]; vertices.len()];
    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= vertices.len() || i1 >= vertices.len() || i2 >= vertices.len() {
            continue;
        }
        let (v0, v1, v2) = (vertices[i0], vertices[i1], vertices[i2]);
        let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
        let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        for idx in [i0, i1, i2] {
            acc[idx][0] += n[0];
            acc[idx][1] += n[1];
            acc[idx][2] += n[2];
        }
    }
    acc.into_iter()
        .map(|n| {
            let mag = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if mag > 1e-8 {
                [n[0] / mag, n[1] / mag, n[2] / mag]
            } else {
                [0.0, 0.0, 1.0]
            }
        })
        .collect()
}

/// Decode a binary `.glb` (glTF 2.0) buffer into Z-up meter [`MvrMesh`] primitives.
pub fn decode_glb(bytes: &[u8]) -> Result<Vec<MvrMesh>, FileError> {
    if bytes.len() < 12 || &bytes[0..4] != b"glTF" {
        return Err(FileError::InvalidFormat("Not a valid GLB file".into()));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap_or([0; 4]));
    if version != 2 {
        return Err(FileError::InvalidFormat(format!(
            "Unsupported GLB version: {version}"
        )));
    }

    let mut pos = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let chunk_len =
            u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap_or([0; 4])) as usize;
        let chunk_type = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap_or([0; 4]));
        pos += 8;
        let end = pos.saturating_add(chunk_len).min(bytes.len());
        match chunk_type {
            0x4E4F_534A => json_slice = Some(&bytes[pos..end]),
            0x004E_4942 => bin_slice = Some(&bytes[pos..end]),
            _ => {}
        }
        pos = end;
    }

    let json =
        json_slice.ok_or_else(|| FileError::InvalidFormat("GLB missing JSON chunk".into()))?;
    decode_gltf(json, bin_slice)
}

/// Decode a `.gltf` JSON document and optional binary buffer into Z-up meter [`MvrMesh`] primitives.
pub fn decode_gltf(json_bytes: &[u8], bin_bytes: Option<&[u8]>) -> Result<Vec<MvrMesh>, FileError> {
    let doc: Value = serde_json::from_slice(json_bytes)
        .map_err(|e| FileError::InvalidFormat(format!("Invalid glTF JSON: {e}")))?;

    let bin = bin_bytes.unwrap_or(&[]);
    let meshes_arr = doc.get("meshes").and_then(Value::as_array);
    let Some(meshes_arr) = meshes_arr else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    let nodes = doc.get("nodes").and_then(Value::as_array);
    let scenes = doc.get("scenes").and_then(Value::as_array);

    if let (Some(nodes), Some(scenes)) = (nodes, scenes) {
        let scene_idx = doc.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
        if let Some(root_nodes) = scenes
            .get(scene_idx)
            .and_then(|s| s.get("nodes"))
            .and_then(Value::as_array)
        {
            let ident = [
                1.0_f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ];
            for rn in root_nodes {
                if let Some(ni) = rn.as_u64() {
                    walk_node(&doc, nodes, meshes_arr, bin, ni as usize, ident, &mut out);
                }
            }
            return Ok(out);
        }
    }

    // Fallback: decode meshes directly without scene graph
    let ident = [
        1.0_f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    for mesh_val in meshes_arr {
        decode_mesh_val(&doc, mesh_val, bin, ident, &mut out);
    }
    Ok(out)
}

fn walk_node(
    doc: &Value,
    nodes: &[Value],
    meshes: &[Value],
    bin: &[u8],
    node_idx: usize,
    parent_mat: [f32; 16],
    out: &mut Vec<MvrMesh>,
) {
    let Some(node) = nodes.get(node_idx) else {
        return;
    };
    let local = node_matrix(node);
    let world = mat4_mul(parent_mat, local);

    if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64)
        && let Some(mesh_val) = meshes.get(mesh_idx as usize)
    {
        decode_mesh_val(doc, mesh_val, bin, world, out);
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for c in children {
            if let Some(ci) = c.as_u64() {
                walk_node(doc, nodes, meshes, bin, ci as usize, world, out);
            }
        }
    }
}

fn node_matrix(node: &Value) -> [f32; 16] {
    if let Some(m) = node.get("matrix").and_then(Value::as_array)
        && m.len() == 16
    {
        let mut out = [0.0_f32; 16];
        for (i, v) in m.iter().enumerate() {
            out[i] = v.as_f64().unwrap_or(0.0) as f32;
        }
        return out;
    }

    let t = node
        .get("translation")
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map_or([0.0, 0.0, 0.0], |a| {
            [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
            ]
        });
    let s = node
        .get("scale")
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map_or([1.0, 1.0, 1.0], |a| {
            [
                a[0].as_f64().unwrap_or(1.0) as f32,
                a[1].as_f64().unwrap_or(1.0) as f32,
                a[2].as_f64().unwrap_or(1.0) as f32,
            ]
        });
    let q = node
        .get("rotation")
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 4)
        .map_or([0.0, 0.0, 0.0, 1.0], |a| {
            [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
                a[3].as_f64().unwrap_or(1.0) as f32,
            ]
        });

    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;

    // Column-major glTF matrix
    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        (2.0 * (xy + wz)) * s[0],
        (2.0 * (xz - wy)) * s[0],
        0.0,
        (2.0 * (xy - wz)) * s[1],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        (2.0 * (yz + wx)) * s[1],
        0.0,
        (2.0 * (xz + wy)) * s[2],
        (2.0 * (yz - wx)) * s[2],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

fn mat4_mul(a: [f32; 16], b: [f32; 16]) -> [f32; 16] {
    let mut out = [0.0_f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn transform_gltf_yup_to_zup(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    let gx = m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12];
    let gy = m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13];
    let gz = m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14];
    // glTF Y-up -> MVR Z-up: (x, -z, y)
    [gx, -gz, gy]
}

fn decode_mesh_val(
    doc: &Value,
    mesh_val: &Value,
    bin: &[u8],
    world: [f32; 16],
    out: &mut Vec<MvrMesh>,
) {
    let mesh_name = mesh_val
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Mesh")
        .to_string();
    let Some(prims) = mesh_val.get("primitives").and_then(Value::as_array) else {
        return;
    };

    for prim in prims {
        let Some(pos_acc) = prim
            .get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(Value::as_u64)
        else {
            continue;
        };
        let raw_verts = read_vec3_accessor(doc, bin, pos_acc as usize);
        if raw_verts.is_empty() {
            continue;
        }
        let vertices: Vec<[f32; 3]> = raw_verts
            .into_iter()
            .map(|v| transform_gltf_yup_to_zup(&world, v))
            .collect();

        let indices: Vec<u32> = if let Some(idx_acc) = prim.get("indices").and_then(Value::as_u64) {
            read_indices_accessor(doc, bin, idx_acc as usize)
        } else {
            (0..vertices.len() as u32).collect()
        };
        if indices.len() < 3 {
            continue;
        }

        let normals = if let Some(norm_acc) = prim
            .get("attributes")
            .and_then(|a| a.get("NORMAL"))
            .and_then(Value::as_u64)
        {
            let raw_n = read_vec3_accessor(doc, bin, norm_acc as usize);
            if raw_n.len() == vertices.len() {
                raw_n
                    .into_iter()
                    .map(|n| {
                        let gx = world[0] * n[0] + world[4] * n[1] + world[8] * n[2];
                        let gy = world[1] * n[0] + world[5] * n[1] + world[9] * n[2];
                        let gz = world[2] * n[0] + world[6] * n[1] + world[10] * n[2];
                        let zn = [gx, -gz, gy];
                        let mag = (zn[0] * zn[0] + zn[1] * zn[1] + zn[2] * zn[2]).sqrt();
                        if mag > 1e-8 {
                            [zn[0] / mag, zn[1] / mag, zn[2] / mag]
                        } else {
                            [0.0, 0.0, 1.0]
                        }
                    })
                    .collect()
            } else {
                compute_smooth_normals(&vertices, &indices)
            }
        } else {
            compute_smooth_normals(&vertices, &indices)
        };

        let color = prim
            .get("material")
            .and_then(Value::as_u64)
            .and_then(|mi| material_color(doc, mi as usize))
            .unwrap_or([0.55, 0.55, 0.58]);

        out.push(MvrMesh {
            name: mesh_name.clone(),
            layer: String::new(),
            color,
            vertices,
            normals,
            indices,
        });
    }
}

fn material_color(doc: &Value, mat_idx: usize) -> Option<[f32; 3]> {
    let mat = doc.get("materials")?.as_array()?.get(mat_idx)?;
    let arr = mat
        .get("pbrMetallicRoughness")?
        .get("baseColorFactor")?
        .as_array()?;
    if arr.len() >= 3 {
        Some([
            arr[0].as_f64()? as f32,
            arr[1].as_f64()? as f32,
            arr[2].as_f64()? as f32,
        ])
    } else {
        None
    }
}

fn accessor_slice<'a>(
    doc: &Value,
    bin: &'a [u8],
    acc_idx: usize,
) -> Option<(&'a [u8], usize, usize, u64)> {
    let acc = doc.get("accessors")?.as_array()?.get(acc_idx)?;
    let bv_idx = acc.get("bufferView")?.as_u64()? as usize;
    let bv = doc.get("bufferViews")?.as_array()?.get(bv_idx)?;
    let bv_off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let count = acc.get("count")?.as_u64()? as usize;
    let comp_type = acc.get("componentType")?.as_u64()?;
    let stride = bv.get("byteStride").and_then(Value::as_u64).unwrap_or(0) as usize;
    let start = bv_off.checked_add(acc_off)?;
    if start >= bin.len() {
        return None;
    }
    Some((&bin[start..], count, stride, comp_type))
}

fn read_vec3_accessor(doc: &Value, bin: &[u8], acc_idx: usize) -> Vec<[f32; 3]> {
    let Some((slice, count, stride, comp_type)) = accessor_slice(doc, bin, acc_idx) else {
        return Vec::new();
    };
    if comp_type != 5126 {
        return Vec::new();
    }
    let step = stride.max(12);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = i * step;
        if off + 12 > slice.len() {
            break;
        }
        let x = f32::from_le_bytes(slice[off..off + 4].try_into().unwrap_or([0; 4]));
        let y = f32::from_le_bytes(slice[off + 4..off + 8].try_into().unwrap_or([0; 4]));
        let z = f32::from_le_bytes(slice[off + 8..off + 12].try_into().unwrap_or([0; 4]));
        out.push([x, y, z]);
    }
    out
}

fn read_indices_accessor(doc: &Value, bin: &[u8], acc_idx: usize) -> Vec<u32> {
    let Some((slice, count, stride, comp_type)) = accessor_slice(doc, bin, acc_idx) else {
        return Vec::new();
    };
    let elem_size = match comp_type {
        5121 => 1usize,
        5123 => 2usize,
        5125 => 4usize,
        _ => return Vec::new(),
    };
    let step = stride.max(elem_size);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = i * step;
        if off + elem_size > slice.len() {
            break;
        }
        let val = match comp_type {
            5121 => u32::from(slice[off]),
            5123 => u32::from(u16::from_le_bytes(
                slice[off..off + 2].try_into().unwrap_or([0; 2]),
            )),
            5125 => u32::from_le_bytes(slice[off..off + 4].try_into().unwrap_or([0; 4])),
            _ => 0,
        };
        out.push(val);
    }
    out
}
