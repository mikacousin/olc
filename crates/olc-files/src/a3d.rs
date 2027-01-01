//! Augment3d (`working.a3d`) 3D stage and scenery/GLB extractor for ETC Eos `.esf3d` archives.

use olc_show::{Lightshow, ShowDrapery, ShowMesh};
use serde_json::Value;

use crate::mvr::glb::{compute_smooth_normals, decode_glb};
use crate::zip_reader::ZipArchive;

/// Convert Eos Augment3d Z-X-Y Euler degrees `(rx, ry, rz)` to OLC Z-Y-X `(yaw, pitch, roll)` degrees.
pub fn eos_euler_to_olc(rx: f32, ry: f32, rz: f32) -> [f32; 3] {
    let rx_r = f64::from(rx).to_radians();
    let ry_r = f64::from(ry).to_radians();
    let rz_r = f64::from(rz).to_radians();
    let (sx, cx) = rx_r.sin_cos();
    let (sy, cy) = ry_r.sin_cos();
    let (sz, cz) = rz_r.sin_cos();

    let a00 = cy;
    let a01 = 0.0;
    let a10 = sx * sy;
    let a11 = cx;
    let a20 = -cx * sy;
    let a21 = sx;
    let a22 = cx * cy;

    let r00 = cz * a00 - sz * a10;
    let r01 = cz * a01 - sz * a11;
    let r10 = sz * a00 + cz * a10;
    let r11 = sz * a01 + cz * a11;
    let r20 = a20;
    let r21 = a21;
    let r22 = a22;

    let pitch = (-r20).clamp(-1.0, 1.0).asin();
    let (yaw, roll) = if pitch.cos().abs() > 1e-6 {
        (r10.atan2(r00), r21.atan2(r22))
    } else {
        ((-r01).atan2(r11), 0.0)
    };
    [
        yaw.to_degrees() as f32,
        pitch.to_degrees() as f32,
        roll.to_degrees() as f32,
    ]
}

fn json_vec3(val: Option<&Value>, default: [f32; 3]) -> [f32; 3] {
    let Some(obj) = val.and_then(Value::as_object) else {
        return default;
    };
    [
        obj.get("x")
            .and_then(Value::as_f64)
            .unwrap_or(f64::from(default[0])) as f32,
        obj.get("y")
            .and_then(Value::as_f64)
            .unwrap_or(f64::from(default[1])) as f32,
        obj.get("z")
            .and_then(Value::as_f64)
            .unwrap_or(f64::from(default[2])) as f32,
    ]
}

fn is_horizontal_ground(name: &str, world: &Value, lb_size: Option<&Value>) -> bool {
    let lower = name.to_ascii_lowercase();
    let pos = json_vec3(world.get("pos").or_else(|| world.get("position")), [0.0; 3]);
    let scale = json_vec3(world.get("scale"), [1.0, 1.0, 1.0]);
    let sz = json_vec3(lb_size, [0.0, 0.0, 0.0]);
    let wx = (sz[0] * scale[0]).abs();
    let wy = (sz[1] * scale[1]).abs();
    let wz = (sz[2] * scale[2]).abs();
    let flat_floor = wx >= 4.0 && wy >= 4.0 && wz <= 0.6 && pos[2].abs() <= 0.5;
    let named_floor = wx >= 4.0
        && wy >= 4.0
        && (lower.contains("stage") || lower.contains("floor") || lower.contains("ground"));
    flat_floor || named_floor
}

fn parse_argb_hex(hex: &str) -> [f32; 3] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 8
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
            u8::from_str_radix(&clean[6..8], 16),
        )
    {
        return [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ];
    }
    if clean.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        )
    {
        return [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ];
    }
    [0.45, 0.48, 0.52]
}

fn build_box_mesh(
    name: String,
    layer: String,
    center: [f32; 3],
    size: [f32; 3],
    color: [f32; 3],
) -> ShowMesh {
    let hx = (size[0].abs() * 0.5).max(0.05);
    let hy = (size[1].abs() * 0.5).max(0.05);
    let hz = (size[2].abs() * 0.5).max(0.05);
    let [cx, cy, cz] = center;

    let raw_verts = [
        [cx - hx, cy - hy, cz - hz],
        [cx + hx, cy - hy, cz - hz],
        [cx + hx, cy + hy, cz - hz],
        [cx - hx, cy + hy, cz - hz],
        [cx - hx, cy - hy, cz + hz],
        [cx + hx, cy - hy, cz + hz],
        [cx + hx, cy + hy, cz + hz],
        [cx - hx, cy + hy, cz + hz],
    ];
    let tris: [[usize; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mut vertices = Vec::with_capacity(36);
    let mut indices = Vec::with_capacity(36);
    for (idx, tri) in tris.iter().enumerate() {
        let base = (idx * 3) as u32;
        vertices.push(raw_verts[tri[0]]);
        vertices.push(raw_verts[tri[1]]);
        vertices.push(raw_verts[tri[2]]);
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    let normals = compute_smooth_normals(&vertices, &indices);
    ShowMesh {
        name,
        layer,
        color,
        vertices,
        normals,
        indices,
        ..Default::default()
    }
}

fn json_channel_id(val: Option<&Value>) -> Option<u32> {
    let v = val?;
    if let Some(n) = v.as_u64() {
        u32::try_from(n).ok().filter(|&c| c > 0)
    } else if let Some(f) = v.as_f64() {
        (f >= 1.0 && f <= f64::from(u32::MAX)).then_some(f.round() as u32)
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<u32>().ok().filter(|&c| c > 0)
    } else {
        None
    }
}

/// Return the set of channel IDs present in `working.a3d`'s `Scene/Patch.json`.
pub fn working_a3d_patch_channels(a3d_bytes: &[u8]) -> std::collections::HashSet<u32> {
    let mut set = std::collections::HashSet::new();
    let Ok(azip) = ZipArchive::from_bytes(a3d_bytes) else {
        return set;
    };
    let Ok(json_bytes) = azip.read_entry("Scene/Patch.json") else {
        return set;
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&json_bytes) else {
        return set;
    };
    let Some(items) = payload
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| payload.as_array())
    else {
        return set;
    };
    for entry in items {
        if let Some(ch) = json_channel_id(entry.get("obj").and_then(|o| o.get("console_data"))) {
            set.insert(ch);
        }
    }
    set
}

/// Extract Augment3d fixture positions and orientations from `Scene/Patch.json`.
pub fn parse_working_a3d_patch(azip: &ZipArchive, show: &mut Lightshow) {
    let Ok(json_bytes) = azip.read_entry("Scene/Patch.json") else {
        return;
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&json_bytes) else {
        return;
    };
    let Some(items) = payload
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| payload.as_array())
    else {
        return;
    };
    for entry in items {
        let Some(obj) = entry.get("obj").and_then(Value::as_object) else {
            continue;
        };
        let Some(ch) = json_channel_id(obj.get("console_data")) else {
            continue;
        };
        let Some(dev) = show.patch.get_mut(ch) else {
            continue;
        };
        let Some(loc) = obj.get("local").or_else(|| obj.get("world")) else {
            continue;
        };
        dev.position = json_vec3(loc.get("pos").or_else(|| loc.get("position")), dev.position);
        if let Some(eulers) = loc.get("eulers") {
            let rot = json_vec3(Some(eulers), [0.0; 3]);
            dev.orientation = eos_euler_to_olc(rot[0], rot[1], rot[2]);
        }
    }
}

fn parse_working_a3d_scene_info(azip: &ZipArchive, show: &mut Lightshow) -> bool {
    let Ok(json_bytes) = azip.read_entry("Scene/Scene Info.json") else {
        return false;
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&json_bytes) else {
        return false;
    };
    let obj = payload
        .get("items")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|entry| entry.get("obj"))
        .and_then(Value::as_object)
        .or_else(|| payload.as_object());
    let Some(obj) = obj else {
        return false;
    };
    let mut detected = false;
    if let Some(w) = obj.get("width").and_then(Value::as_f64)
        && w > 0.5
    {
        show.stage.width = (w as f32).clamp(1.0, 100.0);
        detected = true;
    }
    if let Some(d) = obj.get("depth").and_then(Value::as_f64)
        && d > 0.5
    {
        show.stage.depth = (d as f32).clamp(1.0, 100.0);
        detected = true;
    }
    if let Some(h) = obj.get("height").and_then(Value::as_f64)
        && h > 0.5
    {
        show.stage.height = (h as f32).clamp(1.0, 40.0);
        detected = true;
    }
    detected
}

fn extract_pbr_color(obj: &serde_json::Map<String, Value>) -> [f32; 3] {
    if let Some(hex) = obj.get("color").and_then(Value::as_str) {
        return parse_argb_hex(hex);
    }
    if let Some(hex) = obj.get("baseColor").and_then(Value::as_str) {
        return parse_argb_hex(hex);
    }
    if let Some(mat) = obj.get("material").and_then(Value::as_object) {
        if let Some(hex) = mat.get("color").and_then(Value::as_str) {
            return parse_argb_hex(hex);
        }
        if let Some(arr) = mat.get("baseColorFactor").and_then(Value::as_array)
            && arr.len() >= 3
            && let (Some(r), Some(g), Some(b)) = (arr[0].as_f64(), arr[1].as_f64(), arr[2].as_f64())
        {
            return [
                r.clamp(0.0, 1.0) as f32,
                g.clamp(0.0, 1.0) as f32,
                b.clamp(0.0, 1.0) as f32,
            ];
        }
    }
    [0.45, 0.48, 0.52]
}

#[derive(Debug, Clone, Copy)]
struct PbrMaterial {
    color: [f32; 3],
    roughness: f32,
    metallic: f32,
    opacity: f32,
    emissive: [f32; 3],
}

fn extract_pbr_material(obj: &serde_json::Map<String, Value>) -> PbrMaterial {
    let color = extract_pbr_color(obj);
    let mat = obj.get("material").and_then(Value::as_object);
    let roughness = mat
        .and_then(|m| m.get("roughness").or_else(|| m.get("roughnessFactor")))
        .or_else(|| obj.get("roughness"))
        .and_then(Value::as_f64)
        .map_or(0.75, |v| (v as f32).clamp(0.0, 1.0));
    let metallic = mat
        .and_then(|m| m.get("metallic").or_else(|| m.get("metallicFactor")))
        .or_else(|| obj.get("metallic"))
        .and_then(Value::as_f64)
        .map_or(0.0, |v| (v as f32).clamp(0.0, 1.0));
    let opacity = mat
        .and_then(|m| m.get("opacity").or_else(|| m.get("alpha")))
        .or_else(|| obj.get("opacity"))
        .and_then(Value::as_f64)
        .map_or(1.0, |v| (v as f32).clamp(0.0, 1.0));
    let emissive = mat
        .and_then(|m| m.get("emissive").or_else(|| m.get("emissiveFactor")))
        .or_else(|| obj.get("emissive"))
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .and_then(|a| {
            Some([
                a[0].as_f64()?.clamp(0.0, 1.0) as f32,
                a[1].as_f64()?.clamp(0.0, 1.0) as f32,
                a[2].as_f64()?.clamp(0.0, 1.0) as f32,
            ])
        })
        .unwrap_or([0.0; 3]);
    PbrMaterial {
        color,
        roughness,
        metallic,
        opacity,
        emissive,
    }
}

fn is_drapery_primitive(name: &str, size: [f32; 3], color: [f32; 3]) -> bool {
    let lower = name.to_ascii_lowercase();
    let name_hint = lower.contains("drape")
        || lower.contains("curtain")
        || lower.contains("leg")
        || lower.contains("border")
        || lower.contains("backdrop")
        || lower.contains("cyc")
        || lower.contains("pendrillon")
        || lower.contains("rideau");
    let thin_xy = size[0].min(size[1]) <= 0.45 && size[0].max(size[1]) >= 1.2;
    let tall = size[2] >= 2.0;
    let dark = (color[0] + color[1] + color[2]) / 3.0 <= 0.25;
    name_hint || (thin_xy && tall && dark)
}

/// Extract Augment3d stage bounds and scenery meshes from `working.a3d` into `show`.
pub fn parse_working_a3d(a3d_bytes: &[u8], show: &mut Lightshow, max_triangles: usize) {
    let Ok(azip) = ZipArchive::from_bytes(a3d_bytes) else {
        return;
    };
    parse_working_a3d_patch(&azip, show);
    let mut tri_budget = 0usize;
    let mut stage_detected = parse_working_a3d_scene_info(&azip, show);

    for json_name in ["Scene/Primitive.json", "Scene/Procedural Primitive.json"] {
        let Ok(json_bytes) = azip.read_entry(json_name) else {
            continue;
        };
        let Ok(payload) = serde_json::from_slice::<Value>(&json_bytes) else {
            continue;
        };
        let Some(items) = payload.get("items").and_then(Value::as_array) else {
            continue;
        };
        for entry in items {
            if tri_budget >= max_triangles {
                break;
            }
            let Some(obj) = entry.get("obj").and_then(Value::as_object) else {
                continue;
            };
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Scenery")
                .trim()
                .to_string();
            let Some(world) = obj.get("world").or_else(|| obj.get("local")) else {
                continue;
            };
            let lb_size = obj.get("local_bounds").and_then(|lb| lb.get("size"));

            let pos = json_vec3(world.get("pos").or_else(|| world.get("position")), [0.0; 3]);
            let scale = json_vec3(world.get("scale"), [1.0, 1.0, 1.0]);
            let base_sz = json_vec3(lb_size.or_else(|| obj.get("size")), [1.0, 1.0, 1.0]);
            let size = [
                (base_sz[0] * scale[0]).abs(),
                (base_sz[1] * scale[1]).abs(),
                (base_sz[2] * scale[2]).abs(),
            ];

            if !stage_detected && is_horizontal_ground(&name, world, lb_size) {
                show.stage.width = size[0].clamp(1.0, 100.0);
                show.stage.depth = size[1].clamp(1.0, 100.0);
                stage_detected = true;
            }

            let pbr = extract_pbr_material(obj);
            if is_drapery_primitive(&name, size, pbr.color) {
                show.draperies.push(ShowDrapery {
                    name: name.clone(),
                    layer: "Augment3d".to_string(),
                    kind: "Curtain".to_string(),
                    position: pos,
                    size,
                    color: pbr.color,
                });
            }
            let mut mesh = build_box_mesh(name, "Augment3d".to_string(), pos, size, pbr.color);
            mesh.roughness = pbr.roughness;
            mesh.metallic = pbr.metallic;
            mesh.opacity = pbr.opacity;
            mesh.emissive = pbr.emissive;
            tri_budget += mesh.indices.len() / 3;
            show.scenery.push(mesh);
        }
    }

    // Decode any embedded `.glb` resources from `working.a3d`
    let glb_names: Vec<String> = azip
        .entry_names()
        .into_iter()
        .filter(|n| n.to_ascii_lowercase().ends_with(".glb"))
        .map(str::to_string)
        .collect();
    for glb_name in glb_names {
        if tri_budget >= max_triangles {
            break;
        }
        let Ok(glb_bytes) = azip.read_entry(&glb_name) else {
            continue;
        };
        let Ok(meshes) = decode_glb(&glb_bytes) else {
            continue;
        };
        for m in meshes {
            let tris = m.indices.len() / 3;
            if tri_budget + tris > max_triangles {
                break;
            }
            tri_budget += tris;
            show.scenery.push(ShowMesh {
                name: m.name,
                layer: "Augment3d".to_string(),
                color: m.color,
                vertices: m.vertices,
                normals: m.normals,
                indices: m.indices,
                ..Default::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_reader::build_test_zip;

    #[test]
    fn converts_eos_zxy_euler_to_olc_zyx() {
        let out = eos_euler_to_olc(0.0, 0.0, 90.0);
        assert!((out[0] - 90.0).abs() < 1e-3);
        assert!(out[1].abs() < 1e-3);
        assert!(out[2].abs() < 1e-3);
    }

    #[test]
    fn parses_working_a3d_stage_and_primitive_scenery() {
        let prim_json = serde_json::json!({
            "items": [
                {
                    "obj": {
                        "name": "Main Stage Floor",
                        "color": "#FF334455",
                        "local_bounds": { "size": { "x": 14.0, "y": 9.0, "z": 0.2 } },
                        "world": {
                            "pos": { "x": 0.0, "y": 0.0, "z": 0.0 },
                            "scale": { "x": 1.0, "y": 1.0, "z": 1.0 }
                        }
                    }
                },
                {
                    "obj": {
                        "name": "Back Wall",
                        "color": "#FFAA5500",
                        "size": { "x": 10.0, "y": 0.5, "z": 5.0 },
                        "world": {
                            "pos": { "x": 0.0, "y": 4.0, "z": 2.5 },
                            "scale": { "x": 1.0, "y": 1.0, "z": 1.0 }
                        }
                    }
                }
            ]
        });
        let a3d_zip = build_test_zip(&[(
            "Scene/Primitive.json",
            serde_json::to_vec(&prim_json).expect("json").as_slice(),
        )]);

        let mut show = Lightshow::new("A3D Test");
        parse_working_a3d(&a3d_zip, &mut show, 80_000);
        assert!((show.stage.width - 14.0).abs() < 1e-3);
        assert!((show.stage.depth - 9.0).abs() < 1e-3);
        assert_eq!(show.scenery.len(), 2);
        assert_eq!(show.scenery[1].name, "Back Wall");
    }

    #[test]
    fn parses_working_a3d_patch_positions_and_orientations() {
        use olc_devices::builtin::dimmer_definition;
        use olc_devices::{DmxAddress, LightingDevice};

        let patch_json = serde_json::json!({
            "items": [
                {
                    "obj": {
                        "console_data": 1,
                        "local": {
                            "pos": { "x": 1.5, "y": 4.2, "z": -2.0 },
                            "eulers": { "x": 0.0, "y": 0.0, "z": 90.0 }
                        }
                    }
                },
                {
                    "obj": {
                        "console_data": 99,
                        "local": {
                            "pos": { "x": 9.0, "y": 9.0, "z": 9.0 }
                        }
                    }
                }
            ]
        })
        .to_string();
        let a3d = build_test_zip(&[("Scene/Patch.json", patch_json.as_bytes())]);
        let mut show = Lightshow::default();
        let def = dimmer_definition();
        let dev = LightingDevice::from_definition(
            1,
            "Ch 1",
            &def,
            None,
            Some(DmxAddress::new(1, 1).expect("addr")),
        )
        .expect("device");
        show.patch.add_device(dev).expect("add device");

        parse_working_a3d(&a3d, &mut show, 10_000);

        let updated = show.patch.get(1).expect("ch 1");
        assert!((updated.position[0] - 1.5).abs() < 1e-4);
        assert!((updated.position[1] - 4.2).abs() < 1e-4);
        assert!((updated.position[2] + 2.0).abs() < 1e-4);
        assert!((updated.orientation[0] - 90.0).abs() < 1e-3);
        assert!(updated.orientation[1].abs() < 1e-3);
        assert!(updated.orientation[2].abs() < 1e-3);
    }

    #[test]
    fn extracts_pbr_material_properties_into_show_mesh() {
        let prim_json = serde_json::json!({
            "items": [{
                "obj": {
                    "name": "ChromePanel",
                    "world": { "pos": { "x": 0.0, "y": 0.0, "z": 1.0 } },
                    "material": {
                        "baseColorFactor": [0.8, 0.2, 0.1],
                        "roughnessFactor": 0.25,
                        "metallicFactor": 0.9,
                        "opacity": 0.6,
                        "emissiveFactor": [0.1, 0.2, 0.3]
                    }
                }
            }]
        });
        let a3d_zip = build_test_zip(&[(
            "Scene/Primitive.json",
            serde_json::to_vec(&prim_json).expect("json").as_slice(),
        )]);
        let mut show = Lightshow::new("PBR");
        parse_working_a3d(&a3d_zip, &mut show, 10_000);
        assert_eq!(show.scenery.len(), 1);
        let mesh = &show.scenery[0];
        assert!((mesh.roughness - 0.25).abs() < 1e-4);
        assert!((mesh.metallic - 0.9).abs() < 1e-4);
        assert!((mesh.opacity - 0.6).abs() < 1e-4);
        assert!((mesh.emissive[2] - 0.3).abs() < 1e-4);
    }
}
