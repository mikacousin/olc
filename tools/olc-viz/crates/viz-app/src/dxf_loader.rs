//! Native pure-Rust DWG & DXF (ASCII and binary) vector floorplan loader
//! powered by `acadrust` (`R12`–`R2018+`, zero external tools).

use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use acadrust::{CadDocument, Color, DwgReader, DxfReader, EntityType};
use viz_core::PlanUnderlay;

pub type Seg2D = ([f32; 2], [f32; 2]);

/// One sub-layer of a parsed DXF/DWG floorplan.
#[derive(Debug, Clone)]
pub struct DxfLayerGroup {
    pub name: String,
    pub color_rgb: Option<[u8; 3]>,
    /// True when the CAD layer was marked `off` or `frozen` in the source DWG/DXF.
    pub initially_hidden: bool,
    /// True when the CAD layer was marked `locked` in the source DWG/DXF (informational).
    pub locked: bool,
    /// 2D line segments centered around the drawing bounding box midpoint (in native CAD units).
    pub segments: Vec<Seg2D>,
}

/// Uniform 2D spatial grid in native DXF/DWG coordinates for `O(1)` local OSnap queries.
///
/// Built once at load time so underlay pan/scale/rotation requires zero index rebuilds.
#[derive(Debug, Clone)]
pub struct DxfSpatialGrid {
    inv_cell: f32,
    cells: HashMap<(i32, i32), Vec<(u32, u32)>>,
    /// Segments whose AABB spans more than 64 cells (e.g. huge construction lines).
    large_segments: Vec<(u32, u32)>,
}

impl DxfSpatialGrid {
    #[cfg(test)]
    pub fn empty() -> Self {
        Self {
            inv_cell: 1.0,
            cells: HashMap::new(),
            large_segments: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.large_segments.is_empty()
    }

    pub fn build(layers: &[DxfLayerGroup], span_native: [f32; 2]) -> Self {
        let max_span = span_native[0].max(span_native[1]);
        let cell_size = if max_span > 1e-3 {
            (max_span / 64.0).max(1e-3)
        } else {
            1.0
        };
        let inv_cell = 1.0 / cell_size;
        let mut cells: HashMap<(i32, i32), Vec<(u32, u32)>> = HashMap::new();
        let mut large_segments = Vec::new();

        for (li, grp) in layers.iter().enumerate() {
            let li_u32 = li as u32;
            for (si, &(a, b)) in grp.segments.iter().enumerate() {
                let cx0 = Self::cell_coord(a[0].min(b[0]), inv_cell);
                let cx1 = Self::cell_coord(a[0].max(b[0]), inv_cell);
                let cy0 = Self::cell_coord(a[1].min(b[1]), inv_cell);
                let cy1 = Self::cell_coord(a[1].max(b[1]), inv_cell);
                let count = (cx1 as i64 - cx0 as i64 + 1) * (cy1 as i64 - cy0 as i64 + 1);
                let key = (li_u32, si as u32);
                if count > 64 {
                    large_segments.push(key);
                } else {
                    for cx in cx0..=cx1 {
                        for cy in cy0..=cy1 {
                            cells.entry((cx, cy)).or_default().push(key);
                        }
                    }
                }
            }
        }
        Self {
            inv_cell,
            cells,
            large_segments,
        }
    }

    #[inline]
    fn cell_coord(v: f32, inv_cell: f32) -> i32 {
        (v * inv_cell).floor().clamp(-1_000_000.0, 1_000_000.0) as i32
    }

    /// Return the native cell range `(cx0, cx1, cy0, cy1)` overlapping the given local AABB.
    #[inline]
    pub fn cell_range(&self, min_xy: [f32; 2], max_xy: [f32; 2]) -> (i32, i32, i32, i32) {
        (
            Self::cell_coord(min_xy[0], self.inv_cell),
            Self::cell_coord(max_xy[0], self.inv_cell),
            Self::cell_coord(min_xy[1], self.inv_cell),
            Self::cell_coord(max_xy[1], self.inv_cell),
        )
    }

    #[inline]
    pub fn cell_items(&self, cx: i32, cy: i32) -> &[(u32, u32)] {
        self.cells.get(&(cx, cy)).map_or(&[], Vec::as_slice)
    }

    #[inline]
    pub fn large_segments(&self) -> &[(u32, u32)] {
        &self.large_segments
    }
}

/// One root-level `INSERT` block instance extracted from a DXF/DWG drawing.
#[derive(Debug, Clone)]
pub struct DxfBlockInstance {
    pub block_name: String,
    pub layer: String,
    pub pos_native: [f32; 2],
    /// Bounding-box center of the block's geometry in native coordinates (more reliable than
    /// `pos_native` for dynamic blocks whose insertion point is anchored away from the symbol).
    pub geom_center_native: [f32; 2],
    pub rotation_deg: f32,
    pub scale_sign: [f32; 2],
    pub native_front_deg: f32,
    pub principal_axis_deg: f32,
    pub size_native: [f32; 2],
    pub attributes: HashMap<String, String>,
    pub preview_segments: Vec<Seg2D>,
}

/// One `TEXT` / `MTEXT` annotation extracted from a DXF/DWG drawing.
#[derive(Debug, Clone)]
pub struct DxfTextLabel {
    pub pos_native: [f32; 2],
    pub layer: String,
    pub text: String,
}

/// One root-level `CIRCLE` entity extracted from a DXF/DWG drawing (e.g. pipe end-on in section).
#[derive(Debug, Clone)]
pub struct DxfCircle {
    pub center_native: [f32; 2],
    pub radius_native: f32,
    pub layer: String,
}

/// Parsed vector floorplan ready for fast 2D GPU viewport rendering, calibration, and OSnaps.
#[derive(Debug, Clone)]
pub struct LoadedDxfPlan {
    pub path: String,
    pub layers: Vec<DxfLayerGroup>,
    pub total_segments: usize,
    /// Recommended `meters_per_unit` from `$INSUNITS` (or heuristic if unitless).
    pub meters_per_unit: f32,
    pub units_label: String,
    /// Native CAD bounding-box span `[span_x, span_y]` (over visible layers when available).
    pub span_native: [f32; 2],
    /// Counts of entity types present in model space that were not converted to 2D segments.
    pub skipped_entities: Vec<(String, usize)>,
    /// Pre-built 2D spatial grid in native CAD coordinates for fast OSnap lookups.
    pub spatial_grid: Arc<DxfSpatialGrid>,
    /// Root-level `INSERT` block instances (for fixture / pipe discovery).
    pub inserts: Vec<DxfBlockInstance>,
    /// Model-space `TEXT` / `MTEXT` labels (for nearby circuit / gel matching).
    pub texts: Vec<DxfTextLabel>,
    /// Root-level `CIRCLE` entities (for section pipe end-on height detection).
    pub circles: Vec<DxfCircle>,
}

impl LoadedDxfPlan {
    /// Names of layers that were `off` or `frozen` in the source DWG/DXF.
    pub fn default_hidden_layers(&self) -> Vec<String> {
        self.layers
            .iter()
            .filter(|g| g.initially_hidden)
            .map(|g| g.name.clone())
            .collect()
    }
}

/// Transform a centered CAD point `(x, y)` into world coordinates `(X, Y)` in meters.
/// `flip_x` mirrors horizontally after rotation so flipping a rotated section (`±90°`)
/// reverses its horizontal axis without inverting vertical `Z`.
#[inline]
pub fn dxf_point_to_world(pt: [f32; 2], u: &PlanUnderlay) -> [f32; 2] {
    let lx = pt[0] * u.scale_x.max(1e-6);
    let ly = pt[1] * u.scale_y.max(1e-6);
    let (s, c) = u.rotation_deg.to_radians().sin_cos();
    let flip = if u.flip_x { -1.0 } else { 1.0 };
    [
        u.origin[0] + (lx * c - ly * s) * flip,
        u.origin[1] + (lx * s + ly * c),
    ]
}

/// Inverse transform of `dxf_point_to_world`: 2D world meters -> native DXF/DWG coordinates.
#[inline]
pub fn world_to_dxf_point(world: [f32; 2], u: &PlanUnderlay) -> [f32; 2] {
    let flip = if u.flip_x { -1.0 } else { 1.0 };
    let dx = (world[0] - u.origin[0]) * flip;
    let dy = world[1] - u.origin[1];
    let (s, c) = u.rotation_deg.to_radians().sin_cos();
    let rx = dx * c + dy * s;
    let ry = -dx * s + dy * c;
    [rx / u.scale_x.max(1e-6), ry / u.scale_y.max(1e-6)]
}

/// Load a `.dwg` or `.dxf` (ASCII or binary) floorplan natively via `acadrust`.
pub fn load_dxf_or_dwg(path: &Path) -> Result<LoadedDxfPlan, String> {
    let mut visited = HashSet::new();
    load_dxf_or_dwg_with_depth(path, 0, &mut visited)
}

fn read_cad_document(path: &Path) -> Result<CadDocument, String> {
    if !path.exists() {
        return Err(format!("File not found: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "dwg" {
        let mut reader =
            DwgReader::from_file(path).map_err(|e| format!("Failed to open DWG: {e}"))?;
        reader
            .read()
            .map_err(|e| format!("Failed to decode DWG: {e}"))
    } else {
        let reader = DxfReader::from_file(path).map_err(|e| format!("Failed to open DXF: {e}"))?;
        reader
            .read()
            .map_err(|e| format!("Failed to decode DXF: {e}"))
    }
}

fn load_dxf_or_dwg_with_depth(
    path: &Path,
    depth: u8,
    visited: &mut HashSet<PathBuf>,
) -> Result<LoadedDxfPlan, String> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        visited.insert(canon);
    }
    let doc = read_cad_document(path)?;
    let raw = extract_raw_from_document(&doc, Some(path), depth, visited)?;
    finalize_raw_plan(raw, &path.to_string_lossy())
}

fn color_to_rgb(color: Color) -> Option<[u8; 3]> {
    match color {
        // ACI 7 (White/Black) stays theme-adaptive (dark ink on Paper, light ink on Dark)
        Color::Index(7) | Color::ByLayer | Color::ByBlock | Color::None => None,
        other => other.rgb().map(|(r, g, b)| [r, g, b]),
    }
}

fn insunits_to_meters(code: i16) -> Option<(f32, &'static str)> {
    match code {
        1 => Some((0.0254, "in")),
        2 => Some((0.3048, "ft")),
        4 => Some((0.001, "mm")),
        5 => Some((0.01, "cm")),
        6 => Some((1.0, "m")),
        _ => None,
    }
}

struct RawCadData {
    by_layer: HashMap<String, Vec<Seg2D>>,
    layer_colors: HashMap<String, Option<[u8; 3]>>,
    layer_flags: HashMap<String, (bool, bool)>,
    skipped_counts: HashMap<&'static str, usize>,
    inserts: Vec<DxfBlockInstance>,
    texts: Vec<DxfTextLabel>,
    circles: Vec<DxfCircle>,
    meters_per_unit: f32,
    units_label: String,
}

fn resolve_xref_path(parent_file: &Path, raw_xref: &str) -> Option<PathBuf> {
    let base_dir = parent_file.parent()?;
    let norm = raw_xref.trim().replace('\\', "/");
    let trimmed = norm.strip_prefix("./").unwrap_or(&norm);
    let direct = base_dir.join(trimmed);
    if direct.is_file() {
        return Some(direct);
    }
    let rel_path = Path::new(trimmed);
    let file_name = rel_path.file_name()?.to_string_lossy();
    let sub_dir = rel_path
        .parent()
        .map(|p| base_dir.join(p))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| base_dir.to_path_buf());
    if let Ok(entries) = std::fs::read_dir(&sub_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                    if n.eq_ignore_ascii_case(&file_name) {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// Extract centered 2D vector layers from a decoded `acadrust::CadDocument`.
#[cfg(test)]
pub fn extract_plan_from_document(
    doc: &CadDocument,
    path_label: &str,
) -> Result<LoadedDxfPlan, String> {
    let mut visited = HashSet::new();
    let raw = extract_raw_from_document(doc, None, 0, &mut visited)?;
    finalize_raw_plan(raw, path_label)
}

fn extract_raw_from_document(
    doc: &CadDocument,
    source_path: Option<&Path>,
    depth: u8,
    visited: &mut HashSet<PathBuf>,
) -> Result<RawCadData, String> {
    let mut layer_colors: HashMap<String, Option<[u8; 3]>> = HashMap::new();
    let mut layer_flags: HashMap<String, (bool, bool)> = HashMap::new();
    for layer in doc.layers.iter() {
        layer_colors.insert(layer.name.clone(), color_to_rgb(layer.color));
        layer_flags.insert(
            layer.name.clone(),
            (layer.flags.off || layer.flags.frozen, layer.flags.locked),
        );
    }

    let mut xref_blocks: HashMap<String, (String, [f64; 2])> = HashMap::new();
    for blk in doc.block_records.iter() {
        if !blk.xref_path.trim().is_empty() {
            xref_blocks.insert(
                blk.name.clone(),
                (blk.xref_path.clone(), [blk.base_point.x, blk.base_point.y]),
            );
        }
    }

    let mut by_layer: HashMap<String, Vec<Seg2D>> = HashMap::new();
    let mut skipped_counts: HashMap<&'static str, usize> = HashMap::new();
    let mut inserts: Vec<DxfBlockInstance> = Vec::new();
    let mut texts: Vec<DxfTextLabel> = Vec::new();
    let mut circles: Vec<DxfCircle> = Vec::new();
    let mut pending_xrefs: Vec<(acadrust::entities::Insert, String, [f64; 2])> = Vec::new();
    let identity = |p: [f64; 2]| p;
    for ent in doc.model_space_entities() {
        match ent {
            EntityType::Circle(c) => {
                if c.center.x.is_finite()
                    && c.center.y.is_finite()
                    && c.radius.is_finite()
                    && c.radius > 0.0
                {
                    circles.push(DxfCircle {
                        center_native: [c.center.x as f32, c.center.y as f32],
                        radius_native: c.radius as f32,
                        layer: resolve_layer(&c.common.layer, None).to_string(),
                    });
                }
            }
            EntityType::Text(t) => {
                let cleaned = t.value.trim().to_string();
                if !cleaned.is_empty()
                    && t.insertion_point.x.is_finite()
                    && t.insertion_point.y.is_finite()
                {
                    texts.push(DxfTextLabel {
                        pos_native: [t.insertion_point.x as f32, t.insertion_point.y as f32],
                        layer: resolve_layer(&t.common.layer, None).to_string(),
                        text: cleaned,
                    });
                }
            }
            EntityType::MText(t) => {
                let cleaned = clean_mtext(&t.value);
                if !cleaned.is_empty()
                    && t.insertion_point.x.is_finite()
                    && t.insertion_point.y.is_finite()
                {
                    texts.push(DxfTextLabel {
                        pos_native: [t.insertion_point.x as f32, t.insertion_point.y as f32],
                        layer: resolve_layer(&t.common.layer, None).to_string(),
                        text: cleaned,
                    });
                }
            }
            EntityType::Insert(ins) => {
                if let Some((xpath, base)) = xref_blocks.get(&ins.block_name) {
                    pending_xrefs.push((ins.clone(), xpath.clone(), *base));
                    continue;
                }
                collect_root_insert(
                    doc,
                    ins,
                    &mut by_layer,
                    &mut skipped_counts,
                    &mut inserts,
                    &mut circles,
                );
                continue;
            }
            _ => {}
        }
        emit_entity(
            doc,
            ent,
            None,
            &identity,
            0,
            &mut EmitTargets {
                out: &mut by_layer,
                skipped: &mut skipped_counts,
                circles: None,
            },
        );
    }

    // Determine parent's own units before merging external XREFs.
    let (mut p_min_x, mut p_max_x, mut p_min_y, mut p_max_y) = (
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    );
    for segs in by_layer.values() {
        for &(a, b) in segs {
            if a[0].is_finite() && a[1].is_finite() && b[0].is_finite() && b[1].is_finite() {
                p_min_x = p_min_x.min(a[0]).min(b[0]);
                p_max_x = p_max_x.max(a[0]).max(b[0]);
                p_min_y = p_min_y.min(a[1]).min(b[1]);
                p_max_y = p_max_y.max(a[1]).max(b[1]);
            }
        }
    }
    let own_span = (p_max_x - p_min_x).max(p_max_y - p_min_y).max(1.0);
    let (meters_per_unit, units_label) = match insunits_to_meters(doc.header.insertion_units) {
        Some((m, lbl)) => (m, lbl.to_string()),
        None => {
            if own_span > 5000.0 {
                (0.001, "mm?".to_string())
            } else if own_span > 500.0 {
                (0.01, "cm?".to_string())
            } else {
                (1.0, "m?".to_string())
            }
        }
    };

    if depth < 2 {
        if let Some(parent_path) = source_path {
            for (ins, raw_xpath, base) in pending_xrefs {
                let Some(resolved) = resolve_xref_path(parent_path, &raw_xpath) else {
                    continue;
                };
                let canon = std::fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
                if !visited.insert(canon.clone()) {
                    continue;
                }
                let Ok(xref_doc) = read_cad_document(&resolved) else {
                    continue;
                };
                let xref_raw =
                    extract_raw_from_document(&xref_doc, Some(&resolved), depth + 1, visited);
                visited.remove(&canon);
                let Ok(xref_raw) = xref_raw else {
                    continue;
                };
                // AutoCAD already encodes the unit conversion in the XREF INSERT scale.
                let sx = ins.x_scale();
                let sy = ins.y_scale();
                let (sin_r, cos_r) = ins.rotation.sin_cos();
                let px = ins.insert_point.x;
                let py = ins.insert_point.y;
                let xform_pt = |pt: [f32; 2]| -> [f32; 2] {
                    let lx = (pt[0] as f64 - base[0]) * sx;
                    let ly = (pt[1] as f64 - base[1]) * sy;
                    [
                        (lx * cos_r - ly * sin_r + px) as f32,
                        (lx * sin_r + ly * cos_r + py) as f32,
                    ]
                };
                let rad_scale = (0.5 * (sx.abs() + sy.abs())) as f32;
                let parent_ins_hidden = layer_flags
                    .get(&ins.common.layer)
                    .copied()
                    .is_some_and(|(h, _)| h);

                for (x_lname, segs) in xref_raw.by_layer {
                    let prefixed = format!("[XREF] {}|{x_lname}", ins.block_name);
                    let col = xref_raw.layer_colors.get(&x_lname).copied().flatten();
                    let (xh, xl) = xref_raw
                        .layer_flags
                        .get(&x_lname)
                        .copied()
                        .unwrap_or((false, false));
                    layer_colors.entry(prefixed.clone()).or_insert(col);
                    layer_flags
                        .entry(prefixed.clone())
                        .or_insert((xh || parent_ins_hidden, xl));
                    let entry = by_layer.entry(prefixed).or_default();
                    for (a, b) in segs {
                        entry.push((xform_pt(a), xform_pt(b)));
                    }
                }
                for mut xins in xref_raw.inserts {
                    xins.layer = format!("[XREF] {}|{}", ins.block_name, xins.layer);
                    xins.pos_native = xform_pt(xins.pos_native);
                    xins.geom_center_native = xform_pt(xins.geom_center_native);
                    xins.size_native = [
                        xins.size_native[0] * rad_scale,
                        xins.size_native[1] * rad_scale,
                    ];
                    xins.preview_segments = xins
                        .preview_segments
                        .into_iter()
                        .map(|(a, b)| (xform_pt(a), xform_pt(b)))
                        .collect();
                    inserts.push(xins);
                }
                for mut xtxt in xref_raw.texts {
                    xtxt.layer = format!("[XREF] {}|{}", ins.block_name, xtxt.layer);
                    xtxt.pos_native = xform_pt(xtxt.pos_native);
                    texts.push(xtxt);
                }
                for mut xcirc in xref_raw.circles {
                    xcirc.layer = format!("[XREF] {}|{}", ins.block_name, xcirc.layer);
                    xcirc.center_native = xform_pt(xcirc.center_native);
                    xcirc.radius_native *= rad_scale;
                    circles.push(xcirc);
                }
            }
        }
    }

    Ok(RawCadData {
        by_layer,
        layer_colors,
        layer_flags,
        skipped_counts,
        inserts,
        texts,
        circles,
        meters_per_unit,
        units_label,
    })
}

fn finalize_raw_plan(raw: RawCadData, path_label: &str) -> Result<LoadedDxfPlan, String> {
    let RawCadData {
        mut by_layer,
        layer_colors,
        layer_flags,
        skipped_counts,
        mut inserts,
        mut texts,
        mut circles,
        meters_per_unit,
        units_label,
    } = raw;

    // Compute bounding box over finite segments (prefer visible layers so distant frozen
    // site/construction layers do not skew centering or unit heuristics).
    let mut vis_bb = (
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    );
    let mut all_bb = (
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    );
    let mut total_segments = 0usize;
    let mut visible_segments = 0usize;
    for (lname, segs) in by_layer.iter_mut() {
        segs.retain(|(a, b)| {
            a[0].is_finite() && a[1].is_finite() && b[0].is_finite() && b[1].is_finite()
        });
        let is_hidden = layer_flags.get(lname).copied().is_some_and(|(h, _)| h);
        for &(a, b) in segs.iter() {
            all_bb.0 = all_bb.0.min(a[0]).min(b[0]);
            all_bb.1 = all_bb.1.max(a[0]).max(b[0]);
            all_bb.2 = all_bb.2.min(a[1]).min(b[1]);
            all_bb.3 = all_bb.3.max(a[1]).max(b[1]);
            total_segments += 1;
            if !is_hidden {
                vis_bb.0 = vis_bb.0.min(a[0]).min(b[0]);
                vis_bb.1 = vis_bb.1.max(a[0]).max(b[0]);
                vis_bb.2 = vis_bb.2.min(a[1]).min(b[1]);
                vis_bb.3 = vis_bb.3.max(a[1]).max(b[1]);
                visible_segments += 1;
            }
        }
    }
    if total_segments == 0 {
        return Err("No drawable 2D vector entities found in CAD file.".to_string());
    }
    let (min_x, max_x, min_y, max_y) = if visible_segments > 0 { vis_bb } else { all_bb };

    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let span_x = (max_x - min_x).max(1e-3);
    let span_y = (max_y - min_y).max(1e-3);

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
            let (initially_hidden, locked) =
                layer_flags.get(&name).copied().unwrap_or((false, false));
            DxfLayerGroup {
                name,
                color_rgb,
                initially_hidden,
                locked,
                segments: segs,
            }
        })
        .collect();
    layers.sort_by_key(|a| a.name.to_lowercase());

    let mut skipped_entities: Vec<(String, usize)> = skipped_counts
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    skipped_entities.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let spatial_grid = Arc::new(DxfSpatialGrid::build(&layers, [span_x, span_y]));

    for ins in &mut inserts {
        ins.pos_native[0] -= cx;
        ins.pos_native[1] -= cy;
        ins.geom_center_native[0] -= cx;
        ins.geom_center_native[1] -= cy;
    }
    for txt in &mut texts {
        txt.pos_native[0] -= cx;
        txt.pos_native[1] -= cy;
    }
    for circ in &mut circles {
        circ.center_native[0] -= cx;
        circ.center_native[1] -= cy;
    }

    Ok(LoadedDxfPlan {
        path: path_label.to_string(),
        layers,
        total_segments,
        meters_per_unit,
        units_label,
        span_native: [span_x, span_y],
        skipped_entities,
        spatial_grid,
        inserts,
        texts,
        circles,
    })
}

fn clean_mtext(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' || ch == '}' {
            continue;
        }
        if ch == '\\' {
            match chars.peek().copied() {
                Some('P') | Some('p') => {
                    chars.next();
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
                Some('~') => {
                    chars.next();
                    out.push(' ');
                }
                Some('f' | 'F' | 'W' | 'H' | 'C' | 'T' | 'Q' | 'A' | 'S') => {
                    chars.next();
                    for next_c in chars.by_ref() {
                        if next_c == ';' {
                            break;
                        }
                    }
                }
                Some(other) => {
                    chars.next();
                    out.push(other);
                }
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collect_root_insert(
    doc: &CadDocument,
    ins: &acadrust::entities::Insert,
    out: &mut HashMap<String, Vec<Seg2D>>,
    skipped: &mut HashMap<&'static str, usize>,
    inserts: &mut Vec<DxfBlockInstance>,
    circles: &mut Vec<DxfCircle>,
) {
    let Some(block_rec) = doc.block_records.get(&ins.block_name) else {
        return;
    };
    let eff_parent = resolve_layer(&ins.common.layer, None);
    let base = [block_rec.base_point.x, block_rec.base_point.y];
    let sx = ins.x_scale();
    let sy = ins.y_scale();
    let (sin_r, cos_r) = ins.rotation.sin_cos();
    let cols = ins.column_count.max(1) as usize;
    let rows = ins.row_count.max(1) as usize;

    let mut attrs = HashMap::new();
    for a in &ins.attributes {
        let tag = a.tag.trim().to_ascii_uppercase();
        let val = a.value.trim().to_string();
        if !tag.is_empty() && !val.is_empty() {
            attrs.insert(tag, val);
        }
    }

    for r in 0..rows {
        for c in 0..cols {
            let ox = c as f64 * ins.column_spacing;
            let oy = r as f64 * ins.row_spacing;
            let px = ins.insert_point.x + ox * cos_r - oy * sin_r;
            let py = ins.insert_point.y + ox * sin_r + oy * cos_r;
            let child_xform = |pt: [f64; 2]| {
                let lx = (pt[0] - base[0]) * sx;
                let ly = (pt[1] - base[1]) * sy;
                let rx = lx * cos_r - ly * sin_r + px;
                let ry = lx * sin_r + ly * cos_r + py;
                [rx, ry]
            };
            let mut local_by_layer: HashMap<String, Vec<Seg2D>> = HashMap::new();
            let mut local_targets = EmitTargets {
                out: &mut local_by_layer,
                skipped,
                circles: Some(circles),
            };
            for child in doc.entities_in_block(&ins.block_name) {
                emit_entity(
                    doc,
                    child,
                    Some(eff_parent),
                    &child_xform,
                    1,
                    &mut local_targets,
                );
            }
            let mut block_segs: Vec<Seg2D> = Vec::new();
            let (mut bx0, mut bx1, mut by0, mut by1) = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for (lname, segs) in local_by_layer {
                for &(a, b) in &segs {
                    if a[0].is_finite() && a[1].is_finite() && b[0].is_finite() && b[1].is_finite()
                    {
                        bx0 = bx0.min(a[0]).min(b[0]);
                        bx1 = bx1.max(a[0]).max(b[0]);
                        by0 = by0.min(a[1]).min(b[1]);
                        by1 = by1.max(a[1]).max(b[1]);
                        block_segs.push((a, b));
                    }
                }
                out.entry(lname).or_default().extend(segs);
            }
            if px.is_finite() && py.is_finite() {
                let geom_center_native = if !block_segs.is_empty() && bx0.is_finite() {
                    [0.5 * (bx0 + bx1), 0.5 * (by0 + by1)]
                } else {
                    [px as f32, py as f32]
                };
                let (principal_axis_deg, size_native, preview_segments) =
                    compute_pca_and_obb(&block_segs);
                let local_segs: Vec<Seg2D> = if sx.abs() > 1e-6 && sy.abs() > 1e-6 {
                    let unrot = |p: [f32; 2]| -> [f32; 2] {
                        let dx = p[0] as f64 - px;
                        let dy = p[1] as f64 - py;
                        let rx = dx * cos_r + dy * sin_r;
                        let ry = -dx * sin_r + dy * cos_r;
                        [(rx / sx) as f32, (ry / sy) as f32]
                    };
                    block_segs
                        .iter()
                        .map(|&(a, b)| (unrot(a), unrot(b)))
                        .collect()
                } else {
                    Vec::new()
                };
                let native_front_deg = detect_local_front_deg(&local_segs);
                inserts.push(DxfBlockInstance {
                    block_name: ins.block_name.clone(),
                    layer: eff_parent.to_string(),
                    pos_native: [px as f32, py as f32],
                    geom_center_native,
                    rotation_deg: ins.rotation.to_degrees() as f32,
                    scale_sign: [
                        if sx < 0.0 { -1.0 } else { 1.0 },
                        if sy < 0.0 { -1.0 } else { 1.0 },
                    ],
                    native_front_deg,
                    principal_axis_deg,
                    size_native,
                    attributes: attrs.clone(),
                    preview_segments,
                });
            }
        }
    }
}

/// Estimate the native Front direction (`0° = +Y`, CCW positive, snapped to `0°/±90°/180°`)
/// from unrotated local block segments using PCA + cross-sectional width asymmetry.
fn detect_local_front_deg(segs: &[Seg2D]) -> f32 {
    if segs.len() < 2 {
        return 0.0;
    }
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let n = (segs.len() * 2) as f64;
    for &(a, b) in segs {
        sum_x += a[0] as f64 + b[0] as f64;
        sum_y += a[1] as f64 + b[1] as f64;
    }
    let mx = sum_x / n;
    let my = sum_y / n;
    let (mut cxx, mut cyy, mut cxy) = (0.0f64, 0.0f64, 0.0f64);
    for &(a, b) in segs {
        for p in [a, b] {
            let dx = p[0] as f64 - mx;
            let dy = p[1] as f64 - my;
            cxx += dx * dx;
            cyy += dy * dy;
            cxy += dx * dy;
        }
    }
    let angle = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
    let (s, c) = angle.sin_cos();
    let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(a, b) in segs {
        for p in [a, b] {
            let dx = p[0] as f64 - mx;
            let dy = p[1] as f64 - my;
            let u = dx * c + dy * s;
            let v = -dx * s + dy * c;
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
    }
    let major = u_max - u_min;
    let minor = v_max - v_min;
    if major < 1e-4 || major / minor.max(1e-4) < 1.15 {
        return 0.0;
    }

    let u_pos_thresh = u_max - 0.30 * major;
    let u_neg_thresh = u_min + 0.30 * major;
    let (mut vp_min, mut vp_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut vn_min, mut vn_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(a, b) in segs {
        for p in [a, b] {
            let dx = p[0] as f64 - mx;
            let dy = p[1] as f64 - my;
            let u = dx * c + dy * s;
            let v = -dx * s + dy * c;
            if u >= u_pos_thresh {
                vp_min = vp_min.min(v);
                vp_max = vp_max.max(v);
            }
            if u <= u_neg_thresh {
                vn_min = vn_min.min(v);
                vn_max = vn_max.max(v);
            }
        }
    }
    let v_span_pos = if vp_max > vp_min {
        vp_max - vp_min
    } else {
        minor
    };
    let v_span_neg = if vn_max > vn_min {
        vn_max - vn_min
    } else {
        minor
    };

    // Front lens/snoot is typically narrower than the rear lamp house; if symmetric,
    // fall back to the end farther from the hanging base_point (0, 0).
    let sign = if (v_span_pos - v_span_neg).abs() > 0.05 * minor {
        if v_span_pos < v_span_neg { 1.0 } else { -1.0 }
    } else if u_max.abs() >= u_min.abs() {
        1.0
    } else {
        -1.0
    };

    let fx = (c * sign) as f32;
    let fy = (s * sign) as f32;
    let raw_deg = (-fx).atan2(fy).to_degrees();
    let snapped = (raw_deg / 90.0).round() * 90.0;
    if snapped <= -180.0 {
        snapped + 360.0
    } else if snapped > 180.0 {
        snapped - 360.0
    } else if snapped == -0.0 {
        0.0
    } else {
        snapped
    }
}

/// Compute 2D PCA principal axis angle (degrees), OBB `[major_len, minor_len]`,
/// and up to 64 normalized preview segments in `[-1.0, 1.0]`.
fn compute_pca_and_obb(segs: &[Seg2D]) -> (f32, [f32; 2], Vec<Seg2D>) {
    if segs.is_empty() {
        return (0.0, [0.0, 0.0], Vec::new());
    }
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let n = (segs.len() * 2) as f64;
    for &(a, b) in segs {
        sum_x += a[0] as f64 + b[0] as f64;
        sum_y += a[1] as f64 + b[1] as f64;
    }
    let mx = sum_x / n;
    let my = sum_y / n;

    let (mut cxx, mut cyy, mut cxy) = (0.0f64, 0.0f64, 0.0f64);
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(a, b) in segs {
        for p in [a, b] {
            let x = p[0] as f64;
            let y = p[1] as f64;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            let dx = x - mx;
            let dy = y - my;
            cxx += dx * dx;
            cyy += dy * dy;
            cxy += dx * dy;
        }
    }
    let angle = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
    let (s, c) = angle.sin_cos();
    let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(a, b) in segs {
        for p in [a, b] {
            let dx = p[0] as f64 - mx;
            let dy = p[1] as f64 - my;
            let u = dx * c + dy * s;
            let v = -dx * s + dy * c;
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
    }
    let major = (u_max - u_min) as f32;
    let minor = (v_max - v_min) as f32;

    let pcx = (min_x + max_x) * 0.5;
    let pcy = (min_y + max_y) * 0.5;
    let half = ((max_x - min_x).max(max_y - min_y) * 0.5).max(1e-5);
    const MAX_PREVIEW_SEGS: usize = 2048;
    let mut norm_with_len: Vec<(f32, Seg2D)> = segs
        .iter()
        .map(|&(a, b)| {
            let na = [
                ((a[0] as f64 - pcx) / half) as f32,
                ((a[1] as f64 - pcy) / half) as f32,
            ];
            let nb = [
                ((b[0] as f64 - pcx) / half) as f32,
                ((b[1] as f64 - pcy) / half) as f32,
            ];
            let dx = nb[0] - na[0];
            let dy = nb[1] - na[1];
            (dx * dx + dy * dy, (na, nb))
        })
        .collect();
    // Sort longest structural contours first so thumbnails & zoomed previews keep continuous outlines
    norm_with_len.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut preview: Vec<Seg2D> = if norm_with_len.len() > MAX_PREVIEW_SEGS {
        let min_len2 = 0.004f32 * 0.004f32;
        let filtered: Vec<Seg2D> = norm_with_len
            .iter()
            .filter(|(l2, _)| *l2 >= min_len2)
            .take(MAX_PREVIEW_SEGS)
            .map(|(_, s)| *s)
            .collect();
        if filtered.len() >= 256 {
            filtered
        } else {
            norm_with_len
                .into_iter()
                .take(MAX_PREVIEW_SEGS)
                .map(|(_, s)| s)
                .collect()
        }
    } else {
        norm_with_len.into_iter().map(|(_, s)| s).collect()
    };
    preview.shrink_to_fit();

    (angle.to_degrees() as f32, [major, minor], preview)
}

fn resolve_layer<'a>(entity_layer: &'a str, parent_layer: Option<&'a str>) -> &'a str {
    if entity_layer.is_empty() || entity_layer == "0" {
        parent_layer.unwrap_or("0")
    } else {
        entity_layer
    }
}

fn push_seg(
    layer: &str,
    a: [f64; 2],
    b: [f64; 2],
    xform: &dyn Fn([f64; 2]) -> [f64; 2],
    out: &mut HashMap<String, Vec<Seg2D>>,
) {
    let ta = xform(a);
    let tb = xform(b);
    out.entry(layer.to_string())
        .or_default()
        .push(([ta[0] as f32, ta[1] as f32], [tb[0] as f32, tb[1] as f32]));
}

fn entity_kind_label(ent: &EntityType) -> &'static str {
    match ent {
        EntityType::Point(_) => "POINT",
        EntityType::Text(_) => "TEXT",
        EntityType::MText(_) => "MTEXT",
        EntityType::Dimension(_) => "DIMENSION",
        EntityType::Hatch(_) => "HATCH",
        EntityType::Leader(_) => "LEADER",
        EntityType::MultiLeader(_) => "MULTILEADER",
        EntityType::MLine(_) => "MLINE",
        EntityType::Mesh(_) => "MESH",
        EntityType::PolyfaceMesh(_) => "POLYFACEMESH",
        EntityType::PolygonMesh(_) => "POLYGONMESH",
        EntityType::Solid3D(_) => "3DSOLID",
        EntityType::Region(_) => "REGION",
        EntityType::Body(_) => "BODY",
        EntityType::Surface(_) => "SURFACE",
        EntityType::Table(_) => "TABLE",
        EntityType::Viewport(_) => "VIEWPORT",
        EntityType::AttributeDefinition(_) | EntityType::AttributeEntity(_) => "ATTRIB",
        EntityType::Ray(_) => "RAY",
        EntityType::XLine(_) => "XLINE",
        EntityType::Wipeout(_) => "WIPEOUT",
        EntityType::RasterImage(_) | EntityType::Underlay(_) | EntityType::Ole2Frame(_) => "IMAGE",
        _ => "OTHER",
    }
}

struct EmitTargets<'a> {
    out: &'a mut HashMap<String, Vec<Seg2D>>,
    skipped: &'a mut HashMap<&'static str, usize>,
    circles: Option<&'a mut Vec<DxfCircle>>,
}

fn emit_entity(
    doc: &CadDocument,
    ent: &EntityType,
    parent_layer: Option<&str>,
    xform: &dyn Fn([f64; 2]) -> [f64; 2],
    depth: u8,
    targets: &mut EmitTargets<'_>,
) {
    if depth > 6 {
        return;
    }
    let out = &mut *targets.out;
    let skipped = &mut *targets.skipped;
    let mut circles = targets.circles.as_deref_mut();
    match ent {
        EntityType::Line(line) => {
            let layer = resolve_layer(&line.common.layer, parent_layer);
            push_seg(
                layer,
                [line.start.x, line.start.y],
                [line.end.x, line.end.y],
                xform,
                out,
            );
        }
        EntityType::LwPolyline(poly) => {
            let layer = resolve_layer(&poly.common.layer, parent_layer);
            let pts: Vec<([f64; 2], f64)> = poly
                .vertices
                .iter()
                .map(|v| ([v.location.x, v.location.y], v.bulge))
                .collect();
            emit_bulge_polyline(layer, &pts, poly.is_closed, xform, out);
        }
        EntityType::Polyline2D(poly) => {
            let layer = resolve_layer(&poly.common.layer, parent_layer);
            let pts: Vec<([f64; 2], f64)> = poly
                .vertices
                .iter()
                .map(|v| ([v.location.x, v.location.y], v.bulge))
                .collect();
            emit_bulge_polyline(layer, &pts, poly.is_closed(), xform, out);
        }
        EntityType::Polyline(poly) => {
            let layer = resolve_layer(&poly.common.layer, parent_layer);
            let pts: Vec<([f64; 2], f64)> = poly
                .vertices
                .iter()
                .map(|v| ([v.location.x, v.location.y], 0.0))
                .collect();
            emit_bulge_polyline(layer, &pts, poly.is_closed(), xform, out);
        }
        EntityType::Polyline3D(poly) => {
            let layer = resolve_layer(&poly.common.layer, parent_layer);
            let pts: Vec<([f64; 2], f64)> = poly
                .vertices
                .iter()
                .map(|v| ([v.position.x, v.position.y], 0.0))
                .collect();
            emit_bulge_polyline(layer, &pts, poly.flags.closed, xform, out);
        }
        EntityType::Circle(c) => {
            if c.radius > 1e-6 {
                let layer = resolve_layer(&c.common.layer, parent_layer);
                if depth > 0 {
                    if let Some(circs) = circles.as_deref_mut() {
                        let p0 = xform([c.center.x, c.center.y]);
                        let p1 = xform([c.center.x + c.radius, c.center.y]);
                        let r_world = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
                        if p0[0].is_finite()
                            && p0[1].is_finite()
                            && r_world.is_finite()
                            && r_world > 1e-6
                        {
                            circs.push(DxfCircle {
                                center_native: [p0[0] as f32, p0[1] as f32],
                                radius_native: r_world as f32,
                                layer: layer.to_string(),
                            });
                        }
                    }
                }
                emit_arc(
                    layer,
                    [c.center.x, c.center.y],
                    c.radius,
                    0.0,
                    TAU,
                    32,
                    xform,
                    out,
                );
            }
        }
        EntityType::Arc(a) => {
            if a.radius > 1e-6 {
                let layer = resolve_layer(&a.common.layer, parent_layer);
                let mut sweep = a.end_angle - a.start_angle;
                while sweep <= 0.0 {
                    sweep += TAU;
                }
                if sweep > TAU {
                    sweep = TAU;
                }
                let steps = ((sweep.to_degrees() / 10.0).ceil() as usize).clamp(4, 36);
                emit_arc(
                    layer,
                    [a.center.x, a.center.y],
                    a.radius,
                    a.start_angle,
                    a.start_angle + sweep,
                    steps,
                    xform,
                    out,
                );
            }
        }
        EntityType::Ellipse(e) => {
            let rx = e.major_axis.x.hypot(e.major_axis.y);
            if rx > 1e-6 {
                let layer = resolve_layer(&e.common.layer, parent_layer);
                let ratio = e.minor_axis_ratio.abs().max(1e-4);
                let mx = e.major_axis.x;
                let my = e.major_axis.y;
                // Minor axis is perpendicular to major axis scaled by ratio
                let nx = -my * ratio;
                let ny = mx * ratio;
                let mut sweep = e.end_parameter - e.start_parameter;
                while sweep <= 1e-6 {
                    sweep += TAU;
                }
                if sweep > TAU {
                    sweep = TAU;
                }
                let steps = ((sweep.to_degrees() / 10.0).ceil() as usize).clamp(8, 48);
                let eval = |t: f64| {
                    let (st, ct) = t.sin_cos();
                    [
                        e.center.x + mx * ct + nx * st,
                        e.center.y + my * ct + ny * st,
                    ]
                };
                let mut prev = eval(e.start_parameter);
                for s in 1..=steps {
                    let t = e.start_parameter + sweep * (s as f64 / steps as f64);
                    let next = eval(t);
                    push_seg(layer, prev, next, xform, out);
                    prev = next;
                }
            }
        }
        EntityType::Spline(sp) => {
            let layer = resolve_layer(&sp.common.layer, parent_layer);
            emit_spline(layer, sp, xform, out);
        }
        EntityType::Solid(s) => {
            let layer = resolve_layer(&s.common.layer, parent_layer);
            let pts = [
                [s.first_corner.x, s.first_corner.y],
                [s.second_corner.x, s.second_corner.y],
                [s.fourth_corner.x, s.fourth_corner.y],
                [s.third_corner.x, s.third_corner.y],
            ];
            for i in 0..4 {
                let a = pts[i];
                let b = pts[(i + 1) % 4];
                if (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-6 {
                    push_seg(layer, a, b, xform, out);
                }
            }
        }
        EntityType::Face3D(f) => {
            let layer = resolve_layer(&f.common.layer, parent_layer);
            let pts = [
                [f.first_corner.x, f.first_corner.y],
                [f.second_corner.x, f.second_corner.y],
                [f.third_corner.x, f.third_corner.y],
                [f.fourth_corner.x, f.fourth_corner.y],
            ];
            for i in 0..4 {
                let a = pts[i];
                let b = pts[(i + 1) % 4];
                if (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-6 {
                    push_seg(layer, a, b, xform, out);
                }
            }
        }
        EntityType::Insert(ins) => {
            let Some(block_rec) = doc.block_records.get(&ins.block_name) else {
                return;
            };
            let eff_parent = resolve_layer(&ins.common.layer, parent_layer);
            let base = [block_rec.base_point.x, block_rec.base_point.y];
            let sx = ins.x_scale();
            let sy = ins.y_scale();
            let (sin_r, cos_r) = ins.rotation.sin_cos();
            let cols = ins.column_count.max(1) as usize;
            let rows = ins.row_count.max(1) as usize;

            for r in 0..rows {
                for c in 0..cols {
                    let ox = c as f64 * ins.column_spacing;
                    let oy = r as f64 * ins.row_spacing;
                    let px = ins.insert_point.x + ox * cos_r - oy * sin_r;
                    let py = ins.insert_point.y + ox * sin_r + oy * cos_r;
                    let child_xform = |pt: [f64; 2]| {
                        let lx = (pt[0] - base[0]) * sx;
                        let ly = (pt[1] - base[1]) * sy;
                        let rx = lx * cos_r - ly * sin_r + px;
                        let ry = lx * sin_r + ly * cos_r + py;
                        xform([rx, ry])
                    };
                    for child in doc.entities_in_block(&ins.block_name) {
                        let mut child_targets = EmitTargets {
                            out,
                            skipped,
                            circles: circles.as_deref_mut(),
                        };
                        emit_entity(
                            doc,
                            child,
                            Some(eff_parent),
                            &child_xform,
                            depth + 1,
                            &mut child_targets,
                        );
                    }
                }
            }
        }
        other => {
            *skipped.entry(entity_kind_label(other)).or_insert(0) += 1;
        }
    }
}

fn emit_bulge_polyline(
    layer: &str,
    pts: &[([f64; 2], f64)],
    closed: bool,
    xform: &dyn Fn([f64; 2]) -> [f64; 2],
    out: &mut HashMap<String, Vec<Seg2D>>,
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let count = if closed { n } else { n - 1 };
    for i in 0..count {
        let (a, bulge) = pts[i];
        let (b, _) = pts[(i + 1) % n];
        if bulge.abs() < 1e-6 {
            push_seg(layer, a, b, xform, out);
        } else {
            emit_bulge_arc(layer, a, b, bulge, xform, out);
        }
    }
}

/// Tessellate a DXF/DWG polyline bulge segment (`bulge = tan(included_angle / 4)`).
fn emit_bulge_arc(
    layer: &str,
    a: [f64; 2],
    b: [f64; 2],
    bulge: f64,
    xform: &dyn Fn([f64; 2]) -> [f64; 2],
    out: &mut HashMap<String, Vec<Seg2D>>,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let chord = dx.hypot(dy);
    if chord < 1e-7 {
        return;
    }
    let theta = 4.0 * bulge.atan();
    let half_theta = 0.5 * theta;
    let sin_half = half_theta.sin();
    if sin_half.abs() < 1e-7 {
        push_seg(layer, a, b, xform, out);
        return;
    }
    let radius = (0.5 * chord / sin_half).abs();
    let sagitta_offset = (0.5 * chord) * (1.0 - bulge * bulge) / (2.0 * bulge);
    let mid_x = 0.5 * (a[0] + b[0]);
    let mid_y = 0.5 * (a[1] + b[1]);
    // Unit left normal of chord a -> b
    let nx = -dy / chord;
    let ny = dx / chord;
    let cx = mid_x + nx * sagitta_offset;
    let cy = mid_y + ny * sagitta_offset;

    let start_ang = (a[1] - cy).atan2(a[0] - cx);
    let steps = ((theta.abs().to_degrees() / 12.0).ceil() as usize).clamp(3, 32);
    emit_arc(
        layer,
        [cx, cy],
        radius,
        start_ang,
        start_ang + theta,
        steps,
        xform,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_arc(
    layer: &str,
    center: [f64; 2],
    radius: f64,
    start_rad: f64,
    end_rad: f64,
    steps: usize,
    xform: &dyn Fn([f64; 2]) -> [f64; 2],
    out: &mut HashMap<String, Vec<Seg2D>>,
) {
    let mut prev = [
        center[0] + radius * start_rad.cos(),
        center[1] + radius * start_rad.sin(),
    ];
    for s in 1..=steps {
        let t = s as f64 / steps as f64;
        let ang = start_rad + (end_rad - start_rad) * t;
        let next = [
            center[0] + radius * ang.cos(),
            center[1] + radius * ang.sin(),
        ];
        push_seg(layer, prev, next, xform, out);
        prev = next;
    }
}

fn emit_spline(
    layer: &str,
    sp: &acadrust::Spline,
    xform: &dyn Fn([f64; 2]) -> [f64; 2],
    out: &mut HashMap<String, Vec<Seg2D>>,
) {
    let n = sp.control_points.len();
    let p = sp.degree.max(1) as usize;
    if n > p && sp.knots.len() > n + p {
        let t_min = sp.knots[p];
        let t_max = sp.knots[n];
        if t_max > t_min {
            let steps = (n * 6).clamp(16, 128);
            let mut prev = eval_bspline_2d(&sp.control_points, &sp.knots, p, t_min);
            for s in 1..=steps {
                let u = if s == steps {
                    t_max
                } else {
                    t_min + (t_max - t_min) * (s as f64 / steps as f64)
                };
                let next = eval_bspline_2d(&sp.control_points, &sp.knots, p, u);
                push_seg(layer, prev, next, xform, out);
                prev = next;
            }
            return;
        }
    }
    // Fallback to fit_points or control_points polyline
    let pts = if sp.fit_points.len() >= 2 {
        &sp.fit_points
    } else {
        &sp.control_points
    };
    for w in pts.windows(2) {
        push_seg(layer, [w[0].x, w[0].y], [w[1].x, w[1].y], xform, out);
    }
}

fn eval_bspline_2d(ctrl: &[acadrust::Vector3], knots: &[f64], degree: usize, t: f64) -> [f64; 2] {
    let n = ctrl.len();
    // Find knot span k such that knots[k] <= t < knots[k + 1]
    let mut k = degree;
    if t >= knots[n] {
        k = n - 1;
    } else {
        for i in degree..n {
            if t >= knots[i] && t < knots[i + 1] {
                k = i;
                break;
            }
        }
    }
    let mut d: Vec<[f64; 2]> = (0..=degree)
        .map(|j| {
            let idx = (k + j).saturating_sub(degree).min(n - 1);
            [ctrl[idx].x, ctrl[idx].y]
        })
        .collect();

    for r in 1..=degree {
        for j in (r..=degree).rev() {
            let i = k + j - degree;
            let denom = knots[i + degree + 1 - r] - knots[i];
            let alpha = if denom.abs() > 1e-12 {
                (t - knots[i]) / denom
            } else {
                0.0
            };
            d[j][0] = (1.0 - alpha) * d[j - 1][0] + alpha * d[j][0];
            d[j][1] = (1.0 - alpha) * d[j - 1][1] + alpha * d[j][1];
        }
    }
    d[degree]
}

#[cfg(test)]
mod tests {
    use super::*;
    use acadrust::entities::LwVertex;
    use acadrust::{
        Circle, DwgWriter, DxfReader, DxfWriter, Ellipse, Layer, Line, LwPolyline, Vector2, Vector3,
    };

    fn build_sample_theatre_doc() -> CadDocument {
        let mut doc = CadDocument::new();
        doc.header.insertion_units = 4; // millimeters

        let mut murs = Layer::new("MURS");
        murs.color = Color::RED;
        let _ = doc.layers.add(murs);

        let mut perches = Layer::new("PERCHES");
        perches.color = Color::from_rgb(65, 205, 215);
        let _ = doc.layers.add(perches);

        // Closed room LWPOLYLINE (12m x 10m) with one curved bulge side
        let mut wall = LwPolyline::new();
        wall.common.layer = "MURS".to_string();
        wall.is_closed = true;
        wall.vertices = vec![
            LwVertex::new(Vector2::new(100_000.0, 200_000.0)),
            LwVertex::with_bulge(Vector2::new(112_000.0, 200_000.0), 0.5),
            LwVertex::new(Vector2::new(112_000.0, 210_000.0)),
            LwVertex::new(Vector2::new(100_000.0, 210_000.0)),
        ];
        doc.add_entity(EntityType::LwPolyline(wall)).expect("wall");

        // Pipe line on PERCHES layer
        let mut pipe = Line::from_coords(101_000.0, 205_000.0, 0.0, 111_000.0, 205_000.0, 0.0);
        pipe.common.layer = "PERCHES".to_string();
        doc.add_entity(EntityType::Line(pipe)).expect("pipe");

        // Circle + Ellipse on MURS
        let mut circle = Circle::new();
        circle.common.layer = "MURS".to_string();
        circle.center = Vector3::new(106_000.0, 205_000.0, 0.0);
        circle.radius = 500.0;
        doc.add_entity(EntityType::Circle(circle)).expect("circle");

        let mut ell = Ellipse::new();
        ell.common.layer = "MURS".to_string();
        ell.center = Vector3::new(106_000.0, 205_000.0, 0.0);
        ell.major_axis = Vector3::new(1000.0, 0.0, 0.0);
        ell.minor_axis_ratio = 0.5;
        doc.add_entity(EntityType::Ellipse(ell)).expect("ellipse");

        doc
    }

    #[test]
    fn dxf_roundtrip_extracts_units_layers_bulges_ellipses_and_blocks() {
        let doc = build_sample_theatre_doc();
        let tmp =
            std::env::temp_dir().join(format!("olc_acadrust_test_{}.dxf", std::process::id()));
        DxfWriter::new(&doc).write_to_file(&tmp).expect("write DXF");

        let plan = load_dxf_or_dwg(&tmp).expect("load DXF via acadrust");
        let _ = std::fs::remove_file(&tmp);

        assert!((plan.meters_per_unit - 0.001).abs() < 1e-6);
        assert_eq!(plan.units_label, "mm");
        assert_eq!(plan.layers.len(), 2);

        let murs = plan.layers.iter().find(|l| l.name == "MURS").unwrap();
        assert_eq!(murs.color_rgb, Some([255, 0, 0]));
        // 3 straight wall edges + bulge arc (>= 3) + 32 circle + 36 ellipse segments
        assert!(murs.segments.len() > 70, "got {} segs", murs.segments.len());

        let perches = plan.layers.iter().find(|l| l.name == "PERCHES").unwrap();
        assert_eq!(perches.color_rgb, Some([65, 205, 215]));
        assert_eq!(perches.segments.len(), 1);
    }

    #[test]
    fn dxf_blocks_and_insert_inherit_layer_and_transform() {
        let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n\
0\nLAYER\n2\nPERCHES\n62\n4\n\
0\nENDTAB\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nPIPE_BLK\n10\n0\n20\n0\n\
0\nLINE\n8\n0\n10\n-5000\n20\n0\n11\n5000\n21\n0\n\
0\nENDBLK\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nINSERT\n8\nPERCHES\n2\nPIPE_BLK\n10\n10000\n20\n20000\n41\n1\n42\n1\n50\n0\n\
0\nENDSEC\n0\nEOF\n";

        let doc = DxfReader::from_reader(std::io::Cursor::new(dxf.as_bytes()))
            .expect("open DXF")
            .read()
            .expect("read DXF");
        let plan = extract_plan_from_document(&doc, "blocks.dxf").expect("extract");
        assert_eq!(plan.units_label, "mm");
        let perches = plan.layers.iter().find(|l| l.name == "PERCHES").unwrap();
        assert_eq!(perches.segments.len(), 1);
        let (a, b) = perches.segments[0];
        assert!((a[0] - (-5000.0)).abs() < 1e-2 && a[1].abs() < 1e-2);
        assert!((b[0] - 5000.0).abs() < 1e-2 && b[1].abs() < 1e-2);
    }

    #[test]
    fn native_dwg_roundtrip_loads_without_external_tools() {
        let mut doc = CadDocument::new();
        doc.header.insertion_units = 6; // meters

        let mut layer = Layer::new("STAGE");
        layer.color = Color::CYAN;
        let _ = doc.layers.add(layer);

        let mut l1 = Line::from_coords(0.0, 0.0, 0.0, 12.0, 0.0, 0.0);
        l1.common.layer = "STAGE".to_string();
        doc.add_entity(EntityType::Line(l1)).expect("l1");

        let mut l2 = Line::from_coords(12.0, 0.0, 0.0, 12.0, 8.0, 0.0);
        l2.common.layer = "STAGE".to_string();
        doc.add_entity(EntityType::Line(l2)).expect("l2");

        let tmp =
            std::env::temp_dir().join(format!("olc_acadrust_test_{}.dwg", std::process::id()));
        DwgWriter::write_to_file(&tmp, &doc).expect("write native DWG");

        let plan = load_dxf_or_dwg(&tmp).expect("load native DWG via acadrust");
        let _ = std::fs::remove_file(&tmp);

        assert!((plan.meters_per_unit - 1.0).abs() < 1e-6);
        assert_eq!(plan.units_label, "m");
        let stage = plan.layers.iter().find(|l| l.name == "STAGE").unwrap();
        assert_eq!(stage.segments.len(), 2);
        // Bounding box [0..12] x [0..8] centered at (6, 4) -> l1 becomes (-6,-4)..(6,-4)
        let (a, b) = stage.segments[0];
        assert!((a[0] - (-6.0)).abs() < 1e-3 && (a[1] - (-4.0)).abs() < 1e-3);
        assert!((b[0] - 6.0).abs() < 1e-3 && (b[1] - (-4.0)).abs() < 1e-3);
    }

    #[test]
    fn off_frozen_and_locked_layer_flags_are_preserved_and_centering_prefers_visible() {
        let mut doc = CadDocument::new();
        doc.header.insertion_units = 6;

        let mut vis = Layer::new("VISIBLE");
        vis.flags.locked = true;
        let _ = doc.layers.add(vis);

        let mut off_l = Layer::new("OFF_LAYER");
        off_l.flags.off = true;
        let _ = doc.layers.add(off_l);

        let mut frz_l = Layer::new("FROZEN_SITE");
        frz_l.flags.frozen = true;
        let _ = doc.layers.add(frz_l);

        let mut l_vis = Line::from_coords(0.0, 0.0, 0.0, 10.0, 0.0, 0.0);
        l_vis.common.layer = "VISIBLE".into();
        doc.add_entity(EntityType::Line(l_vis)).expect("vis");

        let mut l_off = Line::from_coords(0.0, 2.0, 0.0, 10.0, 2.0, 0.0);
        l_off.common.layer = "OFF_LAYER".into();
        doc.add_entity(EntityType::Line(l_off)).expect("off");

        // Distant segment on a frozen layer should not skew centering of VISIBLE
        let mut l_frz = Line::from_coords(5000.0, 5000.0, 0.0, 5010.0, 5000.0, 0.0);
        l_frz.common.layer = "FROZEN_SITE".into();
        doc.add_entity(EntityType::Line(l_frz)).expect("frz");

        let plan = extract_plan_from_document(&doc, "flags.dwg").expect("extract");
        assert_eq!(plan.layers.len(), 3);
        let hidden = plan.default_hidden_layers();
        assert_eq!(hidden, vec!["FROZEN_SITE", "OFF_LAYER"]);

        let g_vis = plan.layers.iter().find(|l| l.name == "VISIBLE").unwrap();
        assert!(!g_vis.initially_hidden);
        assert!(g_vis.locked);
        // Centered on VISIBLE [0..10] -> [-5..+5]
        let (a, b) = g_vis.segments[0];
        assert!((a[0] - (-5.0)).abs() < 1e-3 && (b[0] - 5.0).abs() < 1e-3);
    }

    #[test]
    fn detect_local_front_deg_handles_horizontal_profile_and_flipped_pc() {
        let profile_px = [
            ([-0.30, -0.15], [0.0, -0.15]),
            ([0.0, -0.15], [0.35, -0.06]),
            ([0.35, -0.06], [0.35, 0.06]),
            ([0.35, 0.06], [0.0, 0.15]),
            ([0.0, 0.15], [-0.30, 0.15]),
            ([-0.30, 0.15], [-0.30, -0.15]),
        ];
        assert!((detect_local_front_deg(&profile_px) - (-90.0)).abs() < 1e-3);

        let pc_ny = [
            ([-0.16, 0.25], [0.16, 0.25]),
            ([0.16, 0.25], [0.10, -0.25]),
            ([0.10, -0.25], [-0.10, -0.25]),
            ([-0.10, -0.25], [-0.16, 0.25]),
        ];
        assert!((detect_local_front_deg(&pc_ny).abs() - 180.0).abs() < 1e-3);
    }

    #[test]
    fn post_rotation_flip_x_roundtrips_at_90_deg() {
        let ul = PlanUnderlay {
            origin: [1.0, 2.0],
            scale_x: 0.5,
            scale_y: 0.25,
            rotation_deg: 90.0,
            flip_x: true,
            ..Default::default()
        };
        // +X_dxf = (4, 0) -> lx = 2 -> rot +90° -> (0, 2) -> flip_x -> (0, 2) -> + origin -> (1, 4) (+Z!)
        let w_x = dxf_point_to_world([4.0, 0.0], &ul);
        assert!((w_x[0] - 1.0).abs() < 1e-4 && (w_x[1] - 4.0).abs() < 1e-4);
        // +Y_dxf = (0, 8) -> ly = 2 -> rot +90° -> (-2, 0) -> flip_x -> (+2, 0) -> + origin -> (3, 2) (+Y_side!)
        let w_y = dxf_point_to_world([0.0, 8.0], &ul);
        assert!((w_y[0] - 3.0).abs() < 1e-4 && (w_y[1] - 2.0).abs() < 1e-4);

        let rt = world_to_dxf_point([3.5, 4.5], &ul);
        let back = dxf_point_to_world(rt, &ul);
        assert!((back[0] - 3.5).abs() < 1e-4 && (back[1] - 4.5).abs() < 1e-4);
    }

    #[test]
    fn block_nested_circles_and_geom_center_are_extracted() {
        use acadrust::entities::Insert;
        use acadrust::tables::BlockRecord;
        use acadrust::types::Vector3;

        let mut doc = CadDocument::new();
        doc.header.insertion_units = 6;
        let _ = doc.layers.add(Layer::new("RIG"));

        let mut blk = BlockRecord::new("PIPE_BLK");
        let mut circ = Circle::new();
        circ.center = Vector3::new(0.0, 6.5, 0.0);
        circ.radius = 0.025;
        circ.common.layer = "RIG".into();
        let h = doc.add_entity(EntityType::Circle(circ)).expect("circle");
        if let Some(ms) = doc.block_records.get_mut("*Model_Space") {
            ms.entity_handles.retain(|x| *x != h);
        }
        blk.entity_handles.push(h);
        let _ = doc.block_records.add(blk);

        let mut ins = Insert::new("PIPE_BLK", Vector3::new(0.0, 0.0, 0.0));
        ins.common.layer = "RIG".into();
        doc.add_entity(EntityType::Insert(ins)).expect("insert");

        let plan = extract_plan_from_document(&doc, "blk_circle.dwg").expect("extract");
        assert_eq!(plan.circles.len(), 1);
        assert!((plan.circles[0].radius_native - 0.025).abs() < 1e-4);
        assert_eq!(plan.inserts.len(), 1);
        // Insertion point is at (0, 0), whereas geometry center is at (0, 6.5) before centering
        assert!(
            (plan.inserts[0].geom_center_native[1] - plan.inserts[0].pos_native[1] - 6.5).abs()
                < 1e-2
        );
    }

    #[test]
    fn external_xref_merges_layers_and_respects_insert_scale() {
        use acadrust::DxfWriter;
        use acadrust::entities::Insert;
        use acadrust::tables::BlockRecord;
        use acadrust::types::Vector3;

        let tmp = std::env::temp_dir().join(format!("olc_xref_test_{}", std::process::id()));
        let sub = tmp.join("sub");
        std::fs::create_dir_all(&sub).expect("create temp sub");

        // Child DXF in mm (insunits=4) with a 100-unit line and a 10-unit radius circle
        let mut child = CadDocument::new();
        child.header.insertion_units = 4;
        let _ = child.layers.add(Layer::new("PIPE"));
        let mut cline = Line::from_coords(0.0, 0.0, 0.0, 100.0, 0.0, 0.0);
        cline.common.layer = "PIPE".into();
        child
            .add_entity(EntityType::Line(cline))
            .expect("child line");
        let mut ccirc = Circle::new();
        ccirc.center = Vector3::new(50.0, 0.0, 0.0);
        ccirc.radius = 10.0;
        ccirc.common.layer = "PIPE".into();
        child
            .add_entity(EntityType::Circle(ccirc))
            .expect("child circle");

        let child_path = sub.join("child.dxf");
        DxfWriter::new(&child)
            .write_to_file(&child_path)
            .expect("write child dxf");

        // Parent DXF in cm (insunits=5) with a 10-unit line and XREF INSERT scaled by 0.1
        let mut parent = CadDocument::new();
        parent.header.insertion_units = 5;
        let _ = parent.layers.add(Layer::new("STAGE"));
        let mut pline = Line::from_coords(0.0, 0.0, 0.0, 10.0, 0.0, 0.0);
        pline.common.layer = "STAGE".into();
        parent
            .add_entity(EntityType::Line(pline))
            .expect("parent line");

        let mut xblk = BlockRecord::new("CHILD_XREF");
        xblk.xref_path = ".\\sub\\child.dxf".into();
        let _ = parent.block_records.add(xblk);

        let mut xins =
            Insert::new("CHILD_XREF", Vector3::new(0.0, 0.0, 0.0)).with_uniform_scale(0.1);
        xins.common.layer = "STAGE".into();
        parent
            .add_entity(EntityType::Insert(xins))
            .expect("xref insert");

        let parent_path = tmp.join("parent.dxf");
        DxfWriter::new(&parent)
            .write_to_file(&parent_path)
            .expect("write parent dxf");

        let loaded = load_dxf_or_dwg(&parent_path).expect("load parent with xref");
        let _ = std::fs::remove_dir_all(&tmp);

        let xlayer = loaded
            .layers
            .iter()
            .find(|l| l.name == "[XREF] CHILD_XREF|PIPE")
            .expect("merged xref layer");
        let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
        for &(a, b) in &xlayer.segments {
            min_x = min_x.min(a[0]).min(b[0]);
            max_x = max_x.max(a[0]).max(b[0]);
        }
        // 100 * 0.1 = 10.0 (not 1.0 from double scaling)
        assert!(
            ((max_x - min_x) - 10.0).abs() < 1e-2,
            "span was {}",
            max_x - min_x
        );
        assert_eq!(loaded.circles.len(), 1);
        assert!((loaded.circles[0].radius_native - 1.0).abs() < 1e-3);
    }
}
