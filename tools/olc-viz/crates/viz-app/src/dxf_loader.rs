//! Pure-Rust ASCII DXF vector parser (`LINE`, `LWPOLYLINE`, `POLYLINE`/`VERTEX`,
//! `CIRCLE`, `ARC`, `BLOCKS` + `INSERT`, `$INSUNITS`, `LAYER`) with optional
//! `.dwg` → `.dxf` conversion via GNU LibreDWG (`dwg2dxf`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use viz_core::PlanUnderlay;

pub type Seg2D = ([f32; 2], [f32; 2]);

/// One sub-layer of a parsed DXF/DWG floorplan.
#[derive(Debug, Clone)]
pub struct DxfLayerGroup {
    pub name: String,
    pub color_rgb: Option<[u8; 3]>,
    /// 2D line segments centered around the DXF bounding box midpoint (in native DXF units).
    pub segments: Vec<Seg2D>,
}

/// Parsed vector floorplan ready for fast 2D viewport rendering and calibration.
#[derive(Debug, Clone)]
pub struct LoadedDxfPlan {
    pub path: String,
    pub layers: Vec<DxfLayerGroup>,
    pub total_segments: usize,
    /// Recommended `meters_per_unit` from `$INSUNITS` (or heuristic if unitless).
    pub meters_per_unit: f32,
    pub units_label: String,
}

/// Transform a centered DXF point `(x, y)` into world coordinates `(X, Y)` in meters.
#[inline]
pub fn dxf_point_to_world(pt: [f32; 2], u: &PlanUnderlay) -> [f32; 2] {
    let lx = pt[0] * u.scale_x.max(1e-6);
    let ly = pt[1] * u.scale_y.max(1e-6);
    let (s, c) = u.rotation_deg.to_radians().sin_cos();
    [
        u.origin[0] + lx * c - ly * s,
        u.origin[1] + lx * s + ly * c,
    ]
}

/// Load a `.dxf` file directly, or convert a `.dwg` file via `dwg2dxf` first.
pub fn load_dxf_or_dwg(path: &Path) -> Result<LoadedDxfPlan, String> {
    if !path.exists() {
        return Err(format!("File not found: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let raw_bytes = if ext == "dwg" {
        convert_dwg_to_dxf_bytes(path)?
    } else {
        std::fs::read(path).map_err(|e| format!("Failed to read DXF: {e}"))?
    };

    // Lossy UTF-8 decoding handles legacy Latin-1/CP1252 French theatre DXFs gracefully
    let text = String::from_utf8_lossy(&raw_bytes);
    parse_dxf_str(&text, &path.to_string_lossy())
}

fn convert_dwg_to_dxf_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dxf: PathBuf = std::env::temp_dir().join(format!(
        "olc_viz_dwg_{}_{}.dxf",
        std::process::id(),
        stamp
    ));
    let out = Command::new("dwg2dxf")
        .arg("-o")
        .arg(&tmp_dxf)
        .arg(path)
        .output()
        .map_err(|_| {
            "Format .dwg: installez `libredwg` (`dwg2dxf`) pour l'import direct, ou exportez le plan en `.dxf` / `.pdf`."
                .to_string()
        })?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp_dxf);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("dwg2dxf failed: {}", stderr.trim()));
    }
    let bytes = std::fs::read(&tmp_dxf)
        .map_err(|e| format!("Failed to read converted DXF: {e}"))?;
    let _ = std::fs::remove_file(&tmp_dxf);
    Ok(bytes)
}

#[derive(Debug, Clone)]
enum RawEntity {
    Seg {
        layer: String,
        a: [f32; 2],
        b: [f32; 2],
    },
    Insert {
        layer: String,
        block: String,
        pos: [f32; 2],
        scale: [f32; 2],
        rot_deg: f32,
    },
}

#[derive(Debug, Clone, Default)]
struct RawBlock {
    base: [f32; 2],
    entities: Vec<RawEntity>,
}

/// Map standard AutoCAD ACI colors (1..=9) to RGB; returns `None` for ByLayer/default.
fn aci_to_rgb(aci: i32) -> Option<[u8; 3]> {
    match aci.abs() {
        1 => Some([225, 75, 75]),   // Red
        2 => Some([225, 200, 60]),  // Yellow
        3 => Some([75, 205, 95]),   // Green
        4 => Some([65, 205, 215]),  // Cyan
        5 => Some([90, 130, 235]),  // Blue
        6 => Some([215, 95, 215]),  // Magenta
        7 => None,                  // White / Black (theme-adaptive)
        8 => Some([130, 134, 142]), // Dark gray
        9 => Some([175, 178, 185]), // Light gray
        _ => None,
    }
}

fn insunits_to_meters(code: i32) -> Option<(f32, &'static str)> {
    match code {
        1 => Some((0.0254, "in")),
        2 => Some((0.3048, "ft")),
        4 => Some((0.001, "mm")),
        5 => Some((0.01, "cm")),
        6 => Some((1.0, "m")),
        _ => None,
    }
}

/// Parse an ASCII DXF string into centered 2D vector layers.
pub fn parse_dxf_str(text: &str, path_label: &str) -> Result<LoadedDxfPlan, String> {
    let mut pairs: Vec<(i32, &str)> = Vec::new();
    let mut lines = text.lines();
    while let Some(code_line) = lines.next() {
        let Some(val_line) = lines.next() else {
            break;
        };
        if let Ok(code) = code_line.trim().parse::<i32>() {
            pairs.push((code, val_line.trim()));
        }
    }
    if pairs.is_empty() {
        return Err("Empty or binary DXF file (only ASCII DXF is supported).".to_string());
    }

    let mut insunits: i32 = 0;
    let mut layer_colors: HashMap<String, Option<[u8; 3]>> = HashMap::new();
    let mut blocks: HashMap<String, RawBlock> = HashMap::new();
    let mut top_entities: Vec<RawEntity> = Vec::new();

    let mut i = 0usize;
    let n = pairs.len();
    let mut section = "";

    while i < n {
        let (code, val) = pairs[i];
        if code == 0 && val == "SECTION" {
            if i + 1 < n && pairs[i + 1].0 == 2 {
                section = pairs[i + 1].1;
                i += 2;
                continue;
            }
        } else if code == 0 && val == "ENDSEC" {
            section = "";
            i += 1;
            continue;
        }

        match section {
            "HEADER" => {
                if code == 9 && val == "$INSUNITS" {
                    i += 1;
                    while i < n && pairs[i].0 != 9 && pairs[i].0 != 0 {
                        if pairs[i].0 == 70 {
                            if let Ok(u) = pairs[i].1.parse::<i32>() {
                                insunits = u;
                            }
                        }
                        i += 1;
                    }
                    continue;
                }
                i += 1;
            }
            "TABLES" => {
                if code == 0 && val == "LAYER" {
                    i += 1;
                    let mut lname = String::new();
                    let mut aci: i32 = 7;
                    while i < n && pairs[i].0 != 0 {
                        match pairs[i].0 {
                            2 => lname = pairs[i].1.to_string(),
                            62 => {
                                if let Ok(c) = pairs[i].1.parse::<i32>() {
                                    aci = c;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    if !lname.is_empty() {
                        layer_colors.insert(lname, aci_to_rgb(aci));
                    }
                    continue;
                }
                i += 1;
            }
            "BLOCKS" => {
                if code == 0 && val == "BLOCK" {
                    i += 1;
                    let mut bname = String::new();
                    let mut base = [0.0f32; 2];
                    while i < n && pairs[i].0 != 0 {
                        match pairs[i].0 {
                            2 => bname = pairs[i].1.to_string(),
                            10 => base[0] = pairs[i].1.parse().unwrap_or(0.0),
                            20 => base[1] = pairs[i].1.parse().unwrap_or(0.0),
                            _ => {}
                        }
                        i += 1;
                    }
                    let mut ents = Vec::new();
                    while i < n && !(pairs[i].0 == 0 && pairs[i].1 == "ENDBLK") {
                        parse_one_entity(&pairs, &mut i, &mut ents);
                    }
                    if !bname.is_empty() {
                        blocks.insert(
                            bname,
                            RawBlock {
                                base,
                                entities: ents,
                            },
                        );
                    }
                    if i < n && pairs[i].0 == 0 && pairs[i].1 == "ENDBLK" {
                        i += 1;
                    }
                    continue;
                }
                i += 1;
            }
            "ENTITIES" => {
                parse_one_entity(&pairs, &mut i, &mut top_entities);
            }
            _ => {
                i += 1;
            }
        }
    }

    // Flatten INSERT references into final segments per layer
    let mut by_layer: HashMap<String, Vec<Seg2D>> = HashMap::new();
    let identity = |p: [f32; 2]| p;
    flatten_entities(&top_entities, &blocks, None, &identity, 0, &mut by_layer);

    // Compute bounding box to center coordinates around (0, 0)
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut total_segments = 0usize;
    for segs in by_layer.values() {
        for &(a, b) in segs {
            if !a[0].is_finite() || !a[1].is_finite() || !b[0].is_finite() || !b[1].is_finite() {
                continue;
            }
            min_x = min_x.min(a[0]).min(b[0]);
            max_x = max_x.max(a[0]).max(b[0]);
            min_y = min_y.min(a[1]).min(b[1]);
            max_y = max_y.max(a[1]).max(b[1]);
            total_segments += 1;
        }
    }
    if total_segments == 0 {
        return Err("No drawable 2D vector entities found in DXF.".to_string());
    }

    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let span_x = (max_x - min_x).max(1e-3);
    let span_y = (max_y - min_y).max(1e-3);

    let (meters_per_unit, units_label) = match insunits_to_meters(insunits) {
        Some((m, lbl)) => (m, lbl.to_string()),
        None => {
            let max_span = span_x.max(span_y);
            if max_span > 5000.0 {
                (0.001, "mm?".to_string())
            } else if max_span > 500.0 {
                (0.01, "cm?".to_string())
            } else {
                (1.0, "m?".to_string())
            }
        }
    };

    let mut layers: Vec<DxfLayerGroup> = by_layer
        .into_iter()
        .filter(|(_, segs)| !segs.is_empty())
        .map(|(name, mut segs)| {
            for (a, b) in &mut segs {
                a[0] -= cx;
                a[1] -= cy;
                b[0] -= cx;
                b[1] -= cy;
            }
            let color_rgb = layer_colors.get(&name).copied().flatten();
            DxfLayerGroup {
                name,
                color_rgb,
                segments: segs,
            }
        })
        .collect();
    layers.sort_by_key(|a| a.name.to_lowercase());

    Ok(LoadedDxfPlan {
        path: path_label.to_string(),
        layers,
        total_segments,
        meters_per_unit,
        units_label,
    })
}

fn flatten_entities(
    entities: &[RawEntity],
    blocks: &HashMap<String, RawBlock>,
    parent_layer: Option<&str>,
    xform: &dyn Fn([f32; 2]) -> [f32; 2],
    depth: u8,
    out: &mut HashMap<String, Vec<Seg2D>>,
) {
    if depth > 4 {
        return;
    }
    for ent in entities {
        match ent {
            RawEntity::Seg { layer, a, b } => {
                let eff_layer = if layer == "0" {
                    parent_layer.unwrap_or("0")
                } else {
                    layer.as_str()
                };
                out.entry(eff_layer.to_string())
                    .or_default()
                    .push((xform(*a), xform(*b)));
            }
            RawEntity::Insert {
                layer,
                block,
                pos,
                scale,
                rot_deg,
            } => {
                if let Some(blk) = blocks.get(block) {
                    let eff_parent = if layer == "0" {
                        parent_layer.unwrap_or("0")
                    } else {
                        layer.as_str()
                    };
                    let (s, c) = rot_deg.to_radians().sin_cos();
                    let base = blk.base;
                    let sx = scale[0];
                    let sy = scale[1];
                    let px = pos[0];
                    let py = pos[1];
                    let child_xform = |pt: [f32; 2]| {
                        let lx = (pt[0] - base[0]) * sx;
                        let ly = (pt[1] - base[1]) * sy;
                        let rx = lx * c - ly * s + px;
                        let ry = lx * s + ly * c + py;
                        xform([rx, ry])
                    };
                    flatten_entities(
                        &blk.entities,
                        blocks,
                        Some(eff_parent),
                        &child_xform,
                        depth + 1,
                        out,
                    );
                }
            }
        }
    }
}

fn parse_one_entity(pairs: &[(i32, &str)], i: &mut usize, out: &mut Vec<RawEntity>) {
    let n = pairs.len();
    if *i >= n || pairs[*i].0 != 0 {
        *i += 1;
        return;
    }
    let kind = pairs[*i].1;
    *i += 1;

    match kind {
        "LINE" => {
            let mut layer = "0".to_string();
            let mut a = [0.0f32; 2];
            let mut b = [0.0f32; 2];
            while *i < n && pairs[*i].0 != 0 {
                match pairs[*i].0 {
                    8 => layer = pairs[*i].1.to_string(),
                    10 => a[0] = pairs[*i].1.parse().unwrap_or(0.0),
                    20 => a[1] = pairs[*i].1.parse().unwrap_or(0.0),
                    11 => b[0] = pairs[*i].1.parse().unwrap_or(0.0),
                    21 => b[1] = pairs[*i].1.parse().unwrap_or(0.0),
                    _ => {}
                }
                *i += 1;
            }
            out.push(RawEntity::Seg { layer, a, b });
        }
        "LWPOLYLINE" => {
            let mut layer = "0".to_string();
            let mut closed = false;
            let mut pts: Vec<[f32; 2]> = Vec::new();
            let mut cur_x: Option<f32> = None;
            while *i < n && pairs[*i].0 != 0 {
                match pairs[*i].0 {
                    8 => layer = pairs[*i].1.to_string(),
                    70 => {
                        let flags: i32 = pairs[*i].1.parse().unwrap_or(0);
                        closed = (flags & 1) != 0;
                    }
                    10 => {
                        cur_x = pairs[*i].1.parse().ok();
                    }
                    20 => {
                        if let (Some(x), Ok(y)) = (cur_x.take(), pairs[*i].1.parse::<f32>()) {
                            pts.push([x, y]);
                        }
                    }
                    _ => {}
                }
                *i += 1;
            }
            push_polyline_segments(&layer, &pts, closed, out);
        }
        "POLYLINE" => {
            let mut layer = "0".to_string();
            let mut closed = false;
            while *i < n && pairs[*i].0 != 0 {
                match pairs[*i].0 {
                    8 => layer = pairs[*i].1.to_string(),
                    70 => {
                        let flags: i32 = pairs[*i].1.parse().unwrap_or(0);
                        closed = (flags & 1) != 0;
                    }
                    _ => {}
                }
                *i += 1;
            }
            let mut pts: Vec<[f32; 2]> = Vec::new();
            while *i < n && pairs[*i].0 == 0 {
                let sub = pairs[*i].1;
                *i += 1;
                if sub == "SEQEND" {
                    while *i < n && pairs[*i].0 != 0 {
                        *i += 1;
                    }
                    break;
                } else if sub == "VERTEX" {
                    let mut x = 0.0f32;
                    let mut y = 0.0f32;
                    let mut has_xy = false;
                    while *i < n && pairs[*i].0 != 0 {
                        match pairs[*i].0 {
                            10 => {
                                x = pairs[*i].1.parse().unwrap_or(0.0);
                                has_xy = true;
                            }
                            20 => y = pairs[*i].1.parse().unwrap_or(0.0),
                            _ => {}
                        }
                        *i += 1;
                    }
                    if has_xy {
                        pts.push([x, y]);
                    }
                } else {
                    while *i < n && pairs[*i].0 != 0 {
                        *i += 1;
                    }
                }
            }
            push_polyline_segments(&layer, &pts, closed, out);
        }
        "CIRCLE" => {
            let mut layer = "0".to_string();
            let mut center = [0.0f32; 2];
            let mut r = 0.0f32;
            while *i < n && pairs[*i].0 != 0 {
                match pairs[*i].0 {
                    8 => layer = pairs[*i].1.to_string(),
                    10 => center[0] = pairs[*i].1.parse().unwrap_or(0.0),
                    20 => center[1] = pairs[*i].1.parse().unwrap_or(0.0),
                    40 => r = pairs[*i].1.parse().unwrap_or(0.0),
                    _ => {}
                }
                *i += 1;
            }
            if r > 1e-5 {
                push_arc_segments(&layer, center, r, 0.0, 360.0, 28, out);
            }
        }
        "ARC" => {
            let mut layer = "0".to_string();
            let mut center = [0.0f32; 2];
            let mut r = 0.0f32;
            let mut a0 = 0.0f32;
            let mut a1 = 360.0f32;
            while *i < n && pairs[*i].0 != 0 {
                match pairs[*i].0 {
                    8 => layer = pairs[*i].1.to_string(),
                    10 => center[0] = pairs[*i].1.parse().unwrap_or(0.0),
                    20 => center[1] = pairs[*i].1.parse().unwrap_or(0.0),
                    40 => r = pairs[*i].1.parse().unwrap_or(0.0),
                    50 => a0 = pairs[*i].1.parse().unwrap_or(0.0),
                    51 => a1 = pairs[*i].1.parse().unwrap_or(360.0),
                    _ => {}
                }
                *i += 1;
            }
            if r > 1e-5 {
                let mut sweep = a1 - a0;
                if sweep <= 0.0 {
                    sweep += 360.0;
                }
                let steps = ((sweep / 12.0).ceil() as usize).clamp(4, 32);
                push_arc_segments(&layer, center, r, a0, a0 + sweep, steps, out);
            }
        }
        "INSERT" => {
            let mut layer = "0".to_string();
            let mut block = String::new();
            let mut pos = [0.0f32; 2];
            let mut scale = [1.0f32, 1.0];
            let mut rot_deg = 0.0f32;
            while *i < n && pairs[*i].0 != 0 {
                match pairs[*i].0 {
                    8 => layer = pairs[*i].1.to_string(),
                    2 => block = pairs[*i].1.to_string(),
                    10 => pos[0] = pairs[*i].1.parse().unwrap_or(0.0),
                    20 => pos[1] = pairs[*i].1.parse().unwrap_or(0.0),
                    41 => scale[0] = pairs[*i].1.parse().unwrap_or(1.0),
                    42 => scale[1] = pairs[*i].1.parse().unwrap_or(1.0),
                    50 => rot_deg = pairs[*i].1.parse().unwrap_or(0.0),
                    _ => {}
                }
                *i += 1;
            }
            if !block.is_empty() {
                out.push(RawEntity::Insert {
                    layer,
                    block,
                    pos,
                    scale,
                    rot_deg,
                });
            }
        }
        _ => {
            while *i < n && pairs[*i].0 != 0 {
                *i += 1;
            }
        }
    }
}

fn push_polyline_segments(layer: &str, pts: &[[f32; 2]], closed: bool, out: &mut Vec<RawEntity>) {
    if pts.len() < 2 {
        return;
    }
    for w in pts.windows(2) {
        out.push(RawEntity::Seg {
            layer: layer.to_string(),
            a: w[0],
            b: w[1],
        });
    }
    if closed {
        out.push(RawEntity::Seg {
            layer: layer.to_string(),
            a: *pts.last().unwrap(),
            b: pts[0],
        });
    }
}

fn push_arc_segments(
    layer: &str,
    center: [f32; 2],
    r: f32,
    start_deg: f32,
    end_deg: f32,
    steps: usize,
    out: &mut Vec<RawEntity>,
) {
    let mut prev = {
        let rad = start_deg.to_radians();
        [center[0] + r * rad.cos(), center[1] + r * rad.sin()]
    };
    for s in 1..=steps {
        let t = s as f32 / steps as f32;
        let rad = (start_deg + (end_deg - start_deg) * t).to_radians();
        let next = [center[0] + r * rad.cos(), center[1] + r * rad.sin()];
        out.push(RawEntity::Seg {
            layer: layer.to_string(),
            a: prev,
            b: next,
        });
        prev = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dxf_handles_units_layers_lines_polylines_arcs_and_blocks() {
        let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n\
0\nLAYER\n2\nMURS\n62\n1\n\
0\nLAYER\n2\nPERCHES\n62\n4\n\
0\nENDTAB\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nPIPE_BLK\n10\n0\n20\n0\n\
0\nLINE\n8\n0\n10\n-5000\n20\n0\n11\n5000\n21\n0\n\
0\nENDBLK\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\nMURS\n70\n1\n\
10\n100000\n20\n200000\n\
10\n112000\n20\n200000\n\
10\n112000\n20\n210000\n\
10\n100000\n20\n210000\n\
0\nINSERT\n8\nPERCHES\n2\nPIPE_BLK\n10\n106000\n20\n205000\n41\n1\n42\n1\n50\n0\n\
0\nCIRCLE\n8\nMURS\n10\n106000\n20\n205000\n40\n500\n\
0\nENDSEC\n0\nEOF\n";

        let plan = parse_dxf_str(dxf, "theatre.dxf").expect("parse DXF");
        assert!((plan.meters_per_unit - 0.001).abs() < 1e-6);
        assert_eq!(plan.units_label, "mm");
        assert_eq!(plan.layers.len(), 2);

        let murs = plan.layers.iter().find(|l| l.name == "MURS").unwrap();
        assert_eq!(murs.color_rgb, Some([225, 75, 75]));
        // 4 polyline walls + 28 circle segments
        assert_eq!(murs.segments.len(), 32);

        let perches = plan.layers.iter().find(|l| l.name == "PERCHES").unwrap();
        assert_eq!(perches.color_rgb, Some([65, 205, 215]));
        assert_eq!(perches.segments.len(), 1);
        // Bounding box was 12000 x 10000 centered at (106000, 205000) -> centered pipe is (-5000,0)..(5000,0)
        let (a, b) = perches.segments[0];
        assert!((a[0] - (-5000.0)).abs() < 1e-2 && a[1].abs() < 1e-2);
        assert!((b[0] - 5000.0).abs() < 1e-2 && b[1].abs() < 1e-2);
    }
}
