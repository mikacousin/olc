//! Pure-Rust Autodesk `.3ds` binary mesh decoder for MVR scenery & trusses.

use std::collections::HashMap;

use crate::error::FileError;

use super::glb::{MvrMesh, compute_smooth_normals};

const CHUNK_MAIN: u16 = 0x4D4D;
const CHUNK_EDITOR: u16 = 0x3D3D;
const CHUNK_MATERIAL: u16 = 0xAFFF;
const CHUNK_MAT_NAME: u16 = 0xA000;
const CHUNK_MAT_DIFFUSE: u16 = 0xA020;
const CHUNK_RGB_F: u16 = 0x0010;
const CHUNK_RGB_24: u16 = 0x0011;
const CHUNK_RGB_24_LIN: u16 = 0x0012;
const CHUNK_RGB_F_LIN: u16 = 0x0013;
const CHUNK_OBJECT: u16 = 0x4000;
const CHUNK_TRIMESH: u16 = 0x4100;
const CHUNK_VERTICES: u16 = 0x4110;
const CHUNK_FACES: u16 = 0x4120;
const CHUNK_MAT_GROUP: u16 = 0x4130;

const DEFAULT_COLOR: [f32; 3] = [0.48, 0.48, 0.52];

fn read_u16(bytes: &[u8], pos: usize) -> Option<u16> {
    bytes
        .get(pos..pos + 2)
        .and_then(|s| s.try_into().ok())
        .map(u16::from_le_bytes)
}

fn read_u32(bytes: &[u8], pos: usize) -> Option<u32> {
    bytes
        .get(pos..pos + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
}

fn read_f32(bytes: &[u8], pos: usize) -> Option<f32> {
    bytes
        .get(pos..pos + 4)
        .and_then(|s| s.try_into().ok())
        .map(f32::from_le_bytes)
}

fn read_cstr(bytes: &[u8], pos: usize, end: usize) -> (String, usize) {
    let slice = &bytes[pos..end];
    if let Some(nul) = slice.iter().position(|&b| b == 0) {
        let s = String::from_utf8_lossy(&slice[..nul]).into_owned();
        (s, pos + nul + 1)
    } else {
        (String::from_utf8_lossy(slice).into_owned(), end)
    }
}

fn parse_color_chunk(bytes: &[u8], start: usize, end: usize) -> Option<[f32; 3]> {
    let mut pos = start;
    while pos + 6 <= end {
        let cid = read_u16(bytes, pos)?;
        let clen = read_u32(bytes, pos + 2)? as usize;
        if clen < 6 || pos + clen > end {
            break;
        }
        let body = pos + 6;
        if (cid == CHUNK_RGB_24 || cid == CHUNK_RGB_24_LIN) && body + 3 <= pos + clen {
            return Some([
                f32::from(bytes[body]) / 255.0,
                f32::from(bytes[body + 1]) / 255.0,
                f32::from(bytes[body + 2]) / 255.0,
            ]);
        }
        if (cid == CHUNK_RGB_F || cid == CHUNK_RGB_F_LIN) && body + 12 <= pos + clen {
            let r = read_f32(bytes, body)?.clamp(0.0, 1.0);
            let g = read_f32(bytes, body + 4)?.clamp(0.0, 1.0);
            let b = read_f32(bytes, body + 8)?.clamp(0.0, 1.0);
            return Some([r, g, b]);
        }
        pos += clen;
    }
    None
}

fn parse_material(bytes: &[u8], start: usize, end: usize) -> Option<(String, [f32; 3])> {
    let mut name = String::new();
    let mut color = DEFAULT_COLOR;
    let mut pos = start;
    while pos + 6 <= end {
        let cid = read_u16(bytes, pos)?;
        let clen = read_u32(bytes, pos + 2)? as usize;
        if clen < 6 || pos + clen > end {
            break;
        }
        let body = pos + 6;
        let sub_end = pos + clen;
        if cid == CHUNK_MAT_NAME {
            name = read_cstr(bytes, body, sub_end).0;
        } else if cid == CHUNK_MAT_DIFFUSE
            && let Some(c) = parse_color_chunk(bytes, body, sub_end)
        {
            color = c;
        }
        pos = sub_end;
    }
    if name.is_empty() {
        None
    } else {
        Some((name, color))
    }
}

/// Decode a `.3ds` binary mesh into Z-up meter [`MvrMesh`] primitives.
pub fn decode_3ds(bytes: &[u8]) -> Result<Vec<MvrMesh>, FileError> {
    if bytes.len() < 6 || read_u16(bytes, 0) != Some(CHUNK_MAIN) {
        return Err(FileError::InvalidFormat("Not a valid .3ds file".into()));
    }

    let mut materials: HashMap<String, [f32; 3]> = HashMap::new();
    let mut meshes = Vec::new();

    let mut pos = 6usize;
    let total = bytes.len();
    while pos + 6 <= total {
        let Some(cid) = read_u16(bytes, pos) else {
            break;
        };
        let Some(clen) = read_u32(bytes, pos + 2).map(|v| v as usize) else {
            break;
        };
        if clen < 6 || pos + clen > total {
            break;
        }
        let body = pos + 6;
        let end = pos + clen;

        if cid == CHUNK_EDITOR {
            let mut epos = body;
            while epos + 6 <= end {
                let Some(ecid) = read_u16(bytes, epos) else {
                    break;
                };
                let Some(eclen) = read_u32(bytes, epos + 2).map(|v| v as usize) else {
                    break;
                };
                if eclen < 6 || epos + eclen > end {
                    break;
                }
                let ebody = epos + 6;
                let eend = epos + eclen;

                if ecid == CHUNK_MATERIAL {
                    if let Some((mname, mcol)) = parse_material(bytes, ebody, eend) {
                        materials.insert(mname, mcol);
                    }
                } else if ecid == CHUNK_OBJECT {
                    let (obj_name, after_name) = read_cstr(bytes, ebody, eend);
                    let mut opos = after_name;
                    while opos + 6 <= eend {
                        let Some(ocid) = read_u16(bytes, opos) else {
                            break;
                        };
                        let Some(oclen) = read_u32(bytes, opos + 2).map(|v| v as usize) else {
                            break;
                        };
                        if oclen < 6 || opos + oclen > eend {
                            break;
                        }
                        if ocid == CHUNK_TRIMESH {
                            if let Some(mesh) =
                                parse_trimesh(bytes, opos + 6, opos + oclen, &obj_name, &materials)
                            {
                                meshes.push(mesh);
                            }
                        }
                        opos += oclen;
                    }
                }
                epos = eend;
            }
        }

        pos = end;
    }

    Ok(meshes)
}

fn parse_trimesh(
    bytes: &[u8],
    start: usize,
    end: usize,
    obj_name: &str,
    materials: &HashMap<String, [f32; 3]>,
) -> Option<MvrMesh> {
    let mut vertices: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut mat_name: Option<String> = None;

    let mut pos = start;
    while pos + 6 <= end {
        let cid = read_u16(bytes, pos)?;
        let clen = read_u32(bytes, pos + 2)? as usize;
        if clen < 6 || pos + clen > end {
            break;
        }
        let body = pos + 6;
        let sub_end = pos + clen;

        if cid == CHUNK_VERTICES && body + 2 <= sub_end {
            let count = usize::from(read_u16(bytes, body)?);
            let mut vpos = body + 2;
            vertices.reserve(count);
            for _ in 0..count {
                if vpos + 12 > sub_end {
                    break;
                }
                let x = read_f32(bytes, vpos)? / 1000.0;
                let y = read_f32(bytes, vpos + 4)? / 1000.0;
                let z = read_f32(bytes, vpos + 8)? / 1000.0;
                vertices.push([x, y, z]);
                vpos += 12;
            }
        } else if cid == CHUNK_FACES && body + 2 <= sub_end {
            let count = usize::from(read_u16(bytes, body)?);
            let mut fpos = body + 2;
            indices.reserve(count * 3);
            for _ in 0..count {
                if fpos + 8 > sub_end {
                    break;
                }
                let a = u32::from(read_u16(bytes, fpos)?);
                let b = u32::from(read_u16(bytes, fpos + 2)?);
                let c = u32::from(read_u16(bytes, fpos + 4)?);
                indices.push(a);
                indices.push(b);
                indices.push(c);
                fpos += 8;
            }
            // Subchunks (e.g. 0x4130 TRI_MATERIAL) inside CHUNK_FACES
            while fpos + 6 <= sub_end {
                let scid = read_u16(bytes, fpos)?;
                let sclen = read_u32(bytes, fpos + 2)? as usize;
                if sclen < 6 || fpos + sclen > sub_end {
                    break;
                }
                if scid == CHUNK_MAT_GROUP {
                    let (mname, _) = read_cstr(bytes, fpos + 6, fpos + sclen);
                    if !mname.is_empty() {
                        mat_name = Some(mname);
                    }
                }
                fpos += sclen;
            }
        }

        pos = sub_end;
    }

    if vertices.is_empty() || indices.len() < 3 {
        return None;
    }

    let normals = compute_smooth_normals(&vertices, &indices);
    let color = mat_name
        .as_deref()
        .and_then(|n| materials.get(n).copied())
        .unwrap_or(DEFAULT_COLOR);

    Some(MvrMesh {
        name: if obj_name.is_empty() {
            "3DS Mesh".into()
        } else {
            obj_name.to_string()
        },
        layer: String::new(),
        color,
        vertices,
        normals,
        indices,
    })
}
