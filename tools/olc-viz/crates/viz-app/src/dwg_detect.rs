//! DWG/DXF fixture discovery (`INSERT` + `ATTRIB` + nearby `TEXT`/`MTEXT`),
//! exploded-geometry shape-by-example matching, and 3D cross-view `(X, Y, Z)` reconstruction
//! using calibrated `Top` + `Side` / `Front` underlays.

use std::collections::{BTreeMap, HashMap};

use viz_core::{CatalogEntry, LightingPipe, Patch, PlanUnderlay, UnderlayPlane};

use crate::dxf_loader::{dxf_point_to_world, world_to_dxf_point, DxfBlockInstance, LoadedDxfPlan, Seg2D};
use crate::underlay::{is_cad_vector_path, wrap_deg_180, UnderlayRuntime};

/// Origin of the reconstructed Z coordinate for a discovered fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZSource {
    /// Explicitly marked on floor (`SOL="Sol"`).
    Floor,
    /// Unambiguously matched against a `Side` / `Front` section underlay.
    SectionExact,
    /// Multiple Z levels matched in section; user can pick from `z_alternatives`.
    SectionAmbiguous,
    /// Matched a pipe/truss/circle/elevation label in a `Side` or `Front` section.
    SectionPipe,
    /// Snapped to an existing `LightingPipe` in the show.
    ExistingPipe,
    /// Fallback to the dialog's default Z height.
    DefaultZ,
}

/// Normalized lighting metadata extracted from block attributes and nearby text labels.
#[derive(Debug, Clone, Default)]
pub struct FixtureMeta {
    pub type_name: String,
    pub circuit: Option<String>,
    pub gel: Option<String>,
    pub dmx_address: Option<String>,
    pub is_floor: bool,
}

/// One candidate 3D fixture reconstructed from DWG geometry.
#[derive(Debug, Clone)]
pub struct DetectedFixture3D {
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub circuit: Option<String>,
    pub gel: Option<String>,
    pub dmx_address: Option<String>,
    pub z_source: ZSource,
    pub z_alternatives: Vec<f32>,
    pub selected_z_idx: usize,
}

impl DetectedFixture3D {
    pub fn effective_z(&self) -> f32 {
        self.z_alternatives
            .get(self.selected_z_idx)
            .copied()
            .unwrap_or(self.pos[2])
    }
}

/// A discovered group of fixtures sharing the same CAD type / block / symbol.
#[derive(Debug, Clone)]
pub struct DetectedFixtureGroup {
    pub display_name: String,
    pub block_name: String,
    pub layer: String,
    pub size_m: [f32; 2],
    pub sample_attrs: Vec<(String, String)>,
    pub preview_segments: Vec<Seg2D>,
    pub enabled: bool,
    pub catalog_idx: usize,
    pub fixtures: Vec<DetectedFixture3D>,
}

/// One candidate 3D lighting pipe reconstructed from `Top` + `Side` section heights.
#[derive(Debug, Clone)]
pub struct DetectedPipe3D {
    pub name: String,
    pub x_min: f32,
    pub x_max: f32,
    pub y: f32,
    pub z: f32,
    pub z_from_section: bool,
    pub enabled: bool,
}

/// Dialog state for DWG fixture discovery & 3D cross-view reconstruction.
#[derive(Debug, Clone)]
pub struct DwgDiscoveryState {
    pub views_summary: String,
    pub tol_m: f32,
    pub default_z: f32,
    pub include_all_layers: bool,
    pub import_gel: bool,
    pub import_circuit: bool,
    pub create_pipes: bool,
    pub target_layer: String,
    pub groups: Vec<DetectedFixtureGroup>,
    pub pipes: Vec<DetectedPipe3D>,
    pub status_msg: String,
    pub inspected_group_idx: Option<usize>,
    pub inspector_zoom: f32,
    pub inspector_pan: [f32; 2],
}

/// Intermediate 2D candidate in world coordinates prior to 3D Z reconstruction.
#[derive(Debug, Clone)]
pub struct TopCandidate {
    pub group_key: String,
    pub display_name: String,
    pub block_name: String,
    pub layer: String,
    pub size_m: [f32; 2],
    pub sample_attrs: Vec<(String, String)>,
    pub world_xy: [f32; 2],
    pub yaw_deg: f32,
    pub meta: FixtureMeta,
    pub preview_segments: Vec<Seg2D>,
}

#[derive(Debug, Clone)]
struct SectionCandidate {
    /// Shared horizontal coordinate in meters (`Y` for `Side`, `X` for `Front`).
    shared_coord: f32,
    /// Vertical height `Z` in meters.
    z: f32,
    layer: String,
    meta: FixtureMeta,
    tilt_deg: Option<f32>,
}

const IGNORED_LAYER_KEYWORDS: &[&str] = &[
    "légende",
    "legende",
    "legend",
    "cartouche",
    "fauteuil",
    "batiment",
    "bâtiment",
    "porte",
    "axe",
    "graduation",
    "echelle gradu",
];

const NON_FIXTURE_BLOCK_KEYWORDS: &[&str] = &[
    "pendrillon",
    "sieco",
    "porte",
    "ecrou",
    "palan",
    "praticable",
    "ventilo",
    "alim_",
    "hom2",
    "ks28",
    "x12",
    "x15",
    "sub_",
    "c12-",
    "pmx8",
    "diva ",
    "amadeus",
    "pt_moteur",
    "accroche",
    "collier",
    "ponts_300",
    "onde",
    "patte",
    "b14x",
    "180809-porteuse",
    "180801_",
    "200ridp",
    "fumee",
];

fn is_ignored_layer(layer: &str) -> bool {
    let low = layer.to_lowercase();
    IGNORED_LAYER_KEYWORDS.iter().any(|kw| low.contains(kw))
}

fn is_non_fixture_block(block_name: &str) -> bool {
    let low = block_name.to_lowercase();
    NON_FIXTURE_BLOCK_KEYWORDS.iter().any(|kw| low.contains(kw))
}

fn is_anonymous_block(name: &str) -> bool {
    name.starts_with("*U") || name.starts_with("*u") || name.starts_with("A$C") || name.starts_with("a$c")
}

fn point_in_crop(pt: [f32; 2], crop: Option<[f32; 4]>) -> bool {
    let Some(c) = crop else {
        return true;
    };
    let min_x = c[0].min(c[2]);
    let max_x = c[0].max(c[2]);
    let min_y = c[1].min(c[3]);
    let max_y = c[1].max(c[3]);
    pt[0] >= min_x && pt[0] <= max_x && pt[1] >= min_y && pt[1] <= max_y
}

fn point_allowed(pt: [f32; 2], crop: Option<[f32; 4]>, exclude_crops: &[[f32; 4]]) -> bool {
    point_in_crop(pt, crop) && !exclude_crops.iter().any(|ex| point_in_crop(pt, Some(*ex)))
}

fn clean_gel_value(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let low = t.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "o_w" | "ow" | "open" | "open white" | "xx" | "#" | "grada cie" | "dmx vent"
    ) {
        return None;
    }
    Some(t.to_string())
}

fn clean_circuit_value(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let low = t.to_ascii_lowercase();
    if matches!(low.as_str(), "xx" | "#" | "-" | "?") {
        return None;
    }
    Some(t.to_string())
}

/// Normalize attributes on a `DxfBlockInstance` into structured `FixtureMeta`.
pub fn extract_fixture_meta(ins: &DxfBlockInstance) -> FixtureMeta {
    let attrs = &ins.attributes;
    let get_any = |keys: &[&str]| -> Option<String> {
        for k in keys {
            if let Some(v) = attrs.get(*k) {
                let tv = v.trim();
                if !tv.is_empty() {
                    return Some(tv.to_string());
                }
            }
        }
        None
    };

    let mut type_name = get_any(&["TYPE", "MODEL", "FIXTURE", "INSTRUMENT", "APPAREIL", "DIABLO_SI"])
        .unwrap_or_default();
    if type_name.is_empty() {
        if let Some(lamp) = get_any(&["LAMPE", "LAMP"]) {
            if matches!(lamp.as_str(), "60" | "61" | "62") {
                type_name = format!("PAR 64 CP{lamp}");
            } else {
                type_name = lamp;
            }
        }
    }

    let circuit = get_any(&["CIRCUIT", "N°CIRCUIT", "CHANNEL", "CH"])
        .and_then(|v| clean_circuit_value(&v));

    let gel = get_any(&["GELATINE", "GELAT", "GELATINE1", "GEL_1", "GEL", "COLOR"])
        .and_then(|v| clean_gel_value(&v));

    let dmx_address = get_any(&["ADRESSE", "ADRESSE-1_0", "ADRESSE_1-0", "ADRESSE-1-0", "DMX"])
        .filter(|v| !v.eq_ignore_ascii_case("xx"));

    let is_floor = get_any(&["SOL"])
        .is_some_and(|v| v.eq_ignore_ascii_case("sol") || v.eq_ignore_ascii_case("floor"));

    FixtureMeta {
        type_name,
        circuit,
        gel,
        dmx_address,
        is_floor,
    }
}

fn looks_like_gel_token(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 2 || t.len() > 8 {
        return false;
    }
    let bytes = t.as_bytes();
    let first = bytes[0];
    if matches!(first, b'L' | b'R' | b'G' | b'#') {
        return bytes[1..].iter().any(|b| b.is_ascii_digit());
    }
    false
}

fn looks_like_circuit_token(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 4 {
        return false;
    }
    if let Ok(n) = t.parse::<u32>() {
        return (1..=999).contains(&n);
    }
    false
}

fn enrich_meta_from_nearby_texts(
    meta: &mut FixtureMeta,
    world_xy: [f32; 2],
    ul: &PlanUnderlay,
    dxf: &LoadedDxfPlan,
    radius_m: f32,
) {
    if meta.circuit.is_some() && meta.gel.is_some() {
        return;
    }
    let r2 = radius_m * radius_m;
    let mut best_circ: Option<(f32, String)> = None;
    let mut best_gel: Option<(f32, String)> = None;

    for txt in &dxf.texts {
        if ul.hidden_dxf_layers.iter().any(|h| h == &txt.layer) {
            continue;
        }
        if !point_allowed(txt.pos_native, ul.crop, &ul.exclude_crops) {
            continue;
        }
        let w = dxf_point_to_world(txt.pos_native, ul);
        let d2 = (w[0] - world_xy[0]).powi(2) + (w[1] - world_xy[1]).powi(2);
        if d2 > r2 {
            continue;
        }
        for tok in txt.text.split_whitespace() {
            if meta.circuit.is_none() && looks_like_circuit_token(tok) {
                if best_circ.as_ref().is_none_or(|(bd, _)| d2 < *bd) {
                    best_circ = Some((d2, tok.to_string()));
                }
            }
            if meta.gel.is_none() && looks_like_gel_token(tok) {
                if best_gel.as_ref().is_none_or(|(bd, _)| d2 < *bd) {
                    best_gel = Some((d2, tok.to_string()));
                }
            }
        }
    }
    if meta.circuit.is_none() {
        meta.circuit = best_circ.map(|(_, s)| s);
    }
    if meta.gel.is_none() {
        meta.gel = best_gel.map(|(_, s)| s);
    }
}

/// Fuzzy-match a discovered DWG fixture type/block name against `patch.catalog`.
pub fn best_catalog_match(hint: &str, catalog: &[CatalogEntry]) -> usize {
    if catalog.is_empty() {
        return 0;
    }
    let low = hint.to_ascii_lowercase();
    let tokens: Vec<&str> = low
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .collect();
    if tokens.is_empty() {
        return 0;
    }

    let mut best_idx = 0usize;
    let mut best_score = 0i32;
    for (idx, entry) in catalog.iter().enumerate() {
        let hay = format!("{} {}", entry.manufacturer, entry.model).to_ascii_lowercase();
        let mut score = 0i32;
        if hay.contains(&low) {
            score += 20;
        }
        for tok in &tokens {
            if hay.contains(tok) {
                score += tok.len() as i32 * 2;
            }
        }
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    best_idx
}

fn clean_layer_display(layer: &str) -> String {
    let trimmed = layer.trim();
    // Strip common leading prefixes like "01_", "0.01-"
    if let Some(rest) = trimmed.strip_prefix("01_") {
        return rest.replace('_', " ");
    }
    if let Some(rest) = trimmed.strip_prefix("0.01-") {
        return rest.trim().to_string();
    }
    trimmed.to_string()
}

/// Discover `Top` fixture candidates from `INSERT` blocks on `top_ul`.
pub fn discover_top_inserts(
    top_ul: &PlanUnderlay,
    dxf: &LoadedDxfPlan,
    include_all_layers: bool,
) -> Vec<TopCandidate> {
    let scale = 0.5 * (top_ul.scale_x.abs() + top_ul.scale_y.abs()).max(1e-6);
    let mut out = Vec::new();

    for ins in &dxf.inserts {
        if top_ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
            continue;
        }
        if !point_allowed(ins.pos_native, top_ul.crop, &top_ul.exclude_crops) {
            continue;
        }
        if !include_all_layers && (is_ignored_layer(&ins.layer) || is_non_fixture_block(&ins.block_name)) {
            continue;
        }
        let max_dim_m = ins.size_native[0].max(ins.size_native[1]) * scale;
        if !(0.12..=1.8).contains(&max_dim_m) {
            continue;
        }

        let mut meta = extract_fixture_meta(ins);
        let world_xy = dxf_point_to_world(ins.pos_native, top_ul);
        enrich_meta_from_nearby_texts(&mut meta, world_xy, top_ul, dxf, 0.85);

        let (group_key, display_name) = if !meta.type_name.is_empty() {
            (
                format!("type:{}", meta.type_name.to_ascii_lowercase()),
                meta.type_name.clone(),
            )
        } else if !is_anonymous_block(&ins.block_name) {
            (
                format!("blk:{}", ins.block_name.to_ascii_lowercase()),
                ins.block_name.clone(),
            )
        } else {
            let w_cm = (ins.size_native[0] * scale * 20.0).round() as i32 * 5;
            let h_cm = (ins.size_native[1] * scale * 20.0).round() as i32 * 5;
            let clayer = clean_layer_display(&ins.layer);
            (
                format!("layer:{}:{w_cm}x{h_cm}", clayer.to_ascii_lowercase()),
                format!("{clayer} ({w_cm}×{h_cm} cm)"),
            )
        };

        let raw_yaw = if ins.rotation_deg.abs() > 0.1 {
            ins.rotation_deg
        } else {
            ins.principal_axis_deg
        };
        let yaw_deg = wrap_deg_180(raw_yaw + top_ul.rotation_deg);

        let mut sample_attrs: Vec<(String, String)> = ins
            .attributes
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        sample_attrs.sort_by(|a, b| a.0.cmp(&b.0));
        sample_attrs.truncate(6);

        out.push(TopCandidate {
            group_key,
            display_name,
            block_name: ins.block_name.clone(),
            layer: ins.layer.clone(),
            size_m: [ins.size_native[0] * scale, ins.size_native[1] * scale],
            sample_attrs,
            world_xy,
            yaw_deg,
            meta,
            preview_segments: ins.preview_segments.clone(),
        });
    }
    out
}

/// Parse an altitude / trim height expression from CAD `TEXT`/`MTEXT`, e.g.
/// `"h= 6.50m"`, `"h=3m50"`, `"H: 7,20"`, `"+7.50m"`, `"z=6.2"`.
/// Returns `Some(z_m)` when the parsed value is within `[1.5, 25.0]` meters.
pub fn parse_elevation_text(text: &str) -> Option<f32> {
    let low = text.to_ascii_lowercase();
    let bytes = low.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let is_prefix = match bytes[i] {
            b'h' | b'z' => {
                let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                prev_ok && j < bytes.len() && matches!(bytes[j], b'=' | b':' | b'0'..=b'9')
            }
            b'+' => i == 0 || !bytes[i - 1].is_ascii_alphanumeric(),
            _ => false,
        };
        if !is_prefix {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() && matches!(bytes[j], b' ' | b'=' | b':') {
            j += 1;
        }
        if j >= bytes.len() || !bytes[j].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        let int_part = &low[start..j];
        let val = if j < bytes.len() && matches!(bytes[j], b'.' | b',' | b'm') {
            let sep = bytes[j];
            j += 1;
            let f_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let frac_part = &low[f_start..j];
            if frac_part.is_empty() && sep == b'm' {
                int_part.parse::<f32>().ok()
            } else if !frac_part.is_empty() {
                format!("{int_part}.{frac_part}").parse::<f32>().ok()
            } else {
                None
            }
        } else {
            int_part.parse::<f32>().ok()
        };
        if let Some(z) = val {
            if (1.5..=25.0).contains(&z) {
                return Some((z * 100.0).round() / 100.0);
            }
        }
        i = j.max(i + 1);
    }
    None
}

fn is_rigging_keyword(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    [
        "perche",
        "pont",
        "porteuse",
        "truss",
        "pipe",
        "cerce",
        "rigg",
        "accroche",
        "lx",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

fn extract_section_tilt(ins: &DxfBlockInstance) -> Option<f32> {
    let raw = if ins.rotation_deg.abs() > 2.0 {
        ins.rotation_deg
    } else {
        let a = wrap_deg_180(ins.principal_axis_deg);
        if a.abs() <= 2.0 || (a.abs() - 90.0).abs() <= 2.0 || (a.abs() - 180.0).abs() <= 2.0 {
            return None;
        }
        a
    };
    Some(raw.clamp(-75.0, 75.0))
}

fn collect_section_pipe_heights(
    patch: &Patch,
    rt: &UnderlayRuntime,
) -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
    let mut side_yz = Vec::new();
    let mut front_xz = Vec::new();

    for ul in &patch.underlays {
        if !ul.visible || !is_cad_vector_path(&ul.path) {
            continue;
        }
        if !matches!(ul.plane, UnderlayPlane::Side | UnderlayPlane::Front) {
            continue;
        }
        let Some(dxf) = rt.dxf_plan_for(&ul.path) else {
            continue;
        };
        let scale = 0.5 * (ul.scale_x.abs() + ul.scale_y.abs()).max(1e-6);

        // 1. End-on pipe circles (3..14 cm diameter)
        for c in &dxf.circles {
            if ul.hidden_dxf_layers.iter().any(|h| h == &c.layer) {
                continue;
            }
            if !point_allowed(c.center_native, ul.crop, &ul.exclude_crops) {
                continue;
            }
            let diam_m = 2.0 * c.radius_native * scale;
            if !(0.03..=0.14).contains(&diam_m) {
                continue;
            }
            let w = dxf_point_to_world(c.center_native, ul);
            if !(1.5..=25.0).contains(&w[1]) {
                continue;
            }
            match ul.plane {
                UnderlayPlane::Side => side_yz.push((w[0], w[1])),
                UnderlayPlane::Front => front_xz.push((w[0], w[1])),
                UnderlayPlane::Top => {}
            }
        }

        // 2. Rigging / truss / pipe blocks in section
        for ins in &dxf.inserts {
            if ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
                continue;
            }
            if !point_allowed(ins.pos_native, ul.crop, &ul.exclude_crops) {
                continue;
            }
            let has_num = ins.attributes.contains_key("NUMERO") || ins.attributes.contains_key("N°");
            if !has_num && !is_rigging_keyword(&ins.block_name) && !is_rigging_keyword(&ins.layer) {
                continue;
            }
            let w = dxf_point_to_world(ins.pos_native, ul);
            if !(1.5..=25.0).contains(&w[1]) {
                continue;
            }
            match ul.plane {
                UnderlayPlane::Side => side_yz.push((w[0], w[1])),
                UnderlayPlane::Front => front_xz.push((w[0], w[1])),
                UnderlayPlane::Top => {}
            }
        }

        // 3. Elevation text labels ("h= 6.50m", etc.)
        for txt in &dxf.texts {
            if ul.hidden_dxf_layers.iter().any(|h| h == &txt.layer) {
                continue;
            }
            if !point_allowed(txt.pos_native, ul.crop, &ul.exclude_crops) {
                continue;
            }
            if let Some(parsed_z) = parse_elevation_text(&txt.text) {
                let w = dxf_point_to_world(txt.pos_native, ul);
                match ul.plane {
                    UnderlayPlane::Side => side_yz.push((w[0], parsed_z)),
                    UnderlayPlane::Front => front_xz.push((w[0], parsed_z)),
                    UnderlayPlane::Top => {}
                }
            }
        }
    }

    (side_yz, front_xz)
}

fn collect_section_candidates(
    patch: &Patch,
    rt: &UnderlayRuntime,
) -> (Vec<SectionCandidate>, Vec<SectionCandidate>) {
    let mut side_cands = Vec::new();
    let mut front_cands = Vec::new();

    for ul in &patch.underlays {
        if !ul.visible || !is_cad_vector_path(&ul.path) {
            continue;
        }
        if !matches!(ul.plane, UnderlayPlane::Side | UnderlayPlane::Front) {
            continue;
        }
        let Some(dxf) = rt.dxf_plan_for(&ul.path) else {
            continue;
        };
        let scale = 0.5 * (ul.scale_x.abs() + ul.scale_y.abs()).max(1e-6);
        for ins in &dxf.inserts {
            if ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
                continue;
            }
            if !point_allowed(ins.pos_native, ul.crop, &ul.exclude_crops) {
                continue;
            }
            if is_ignored_layer(&ins.layer) || is_non_fixture_block(&ins.block_name) {
                continue;
            }
            let max_dim_m = ins.size_native[0].max(ins.size_native[1]) * scale;
            if !(0.08..=2.0).contains(&max_dim_m) {
                continue;
            }
            let w = dxf_point_to_world(ins.pos_native, ul);
            let cand = SectionCandidate {
                shared_coord: w[0],
                z: w[1],
                layer: ins.layer.clone(),
                meta: extract_fixture_meta(ins),
                tilt_deg: extract_section_tilt(ins),
            };
            match ul.plane {
                UnderlayPlane::Side => side_cands.push(cand),
                UnderlayPlane::Front => front_cands.push(cand),
                UnderlayPlane::Top => {}
            }
        }
    }
    (side_cands, front_cands)
}

fn score_section_match(top: &TopCandidate, sec: &SectionCandidate) -> i32 {
    let mut score = 1i32;
    if let (Some(c1), Some(c2)) = (&top.meta.circuit, &sec.meta.circuit) {
        if c1.eq_ignore_ascii_case(c2) {
            score += 10;
        }
    }
    if !top.meta.type_name.is_empty()
        && !sec.meta.type_name.is_empty()
        && top.meta.type_name.eq_ignore_ascii_case(&sec.meta.type_name)
    {
        score += 5;
    }
    if let (Some(g1), Some(g2)) = (&top.meta.gel, &sec.meta.gel) {
        if g1.eq_ignore_ascii_case(g2) {
            score += 3;
        }
    }
    let tl = top.layer.to_ascii_lowercase();
    let sl = sec.layer.to_ascii_lowercase();
    if tl.split(['_', '-', ' ']).any(|w| w.len() >= 3 && sl.contains(w)) {
        score += 2;
    }
    score
}

fn dist_xy_to_pipe(xy: [f32; 2], p: &LightingPipe) -> f32 {
    let ax = p.x_min;
    let ay = p.y;
    let bx = p.x_max;
    let by = p.y2.unwrap_or(p.y);
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-6 {
        return (xy[0] - ax).hypot(xy[1] - ay);
    }
    let t = (((xy[0] - ax) * dx + (xy[1] - ay) * dy) / len2).clamp(0.0, 1.0);
    let px = ax + t * dx;
    let py = ay + t * dy;
    (xy[0] - px).hypot(xy[1] - py)
}

/// Reconstruct 3D `(X, Y, Z)` positions for `TopCandidate`s by crossing with `Side` / `Front`
/// section underlays (fixture blocks + pipe circles/blocks/elevation labels), existing `LightingPipe`s,
/// and `default_z`, then group by `group_key`.
pub fn reconstruct_3d_fixtures(
    top_candidates: Vec<TopCandidate>,
    patch: &Patch,
    rt: &UnderlayRuntime,
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedFixtureGroup> {
    let (side_cands, front_cands) = collect_section_candidates(patch, rt);
    let (side_pipes, front_pipes) = collect_section_pipe_heights(patch, rt);
    reconstruct_3d_with_sections(
        top_candidates,
        &side_cands,
        &front_cands,
        &side_pipes,
        &front_pipes,
        &patch.pipes,
        &patch.catalog,
        tol_m,
        default_z,
    )
}

#[allow(clippy::too_many_arguments)]
fn reconstruct_3d_with_sections(
    top_candidates: Vec<TopCandidate>,
    side_cands: &[SectionCandidate],
    front_cands: &[SectionCandidate],
    side_pipe_yz: &[(f32, f32)],
    front_pipe_xz: &[(f32, f32)],
    pipes: &[LightingPipe],
    catalog: &[CatalogEntry],
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedFixtureGroup> {
    let mut grouped: BTreeMap<String, DetectedFixtureGroup> = BTreeMap::new();

    for top in top_candidates {
        let [x, y] = top.world_xy;
        let mut pitch_deg = 0.0f32;
        let (z, z_source, z_alternatives) = if top.meta.is_floor {
            (0.0, ZSource::Floor, vec![0.0])
        } else {
            let mut scored: Vec<(f32, i32, Option<f32>)> = Vec::new();
            for sc in side_cands {
                if (y - sc.shared_coord).abs() <= tol_m {
                    let mut s = score_section_match(&top, sc);
                    if front_cands
                        .iter()
                        .any(|fc| (x - fc.shared_coord).abs() <= tol_m && (fc.z - sc.z).abs() <= 0.25)
                    {
                        s += 6;
                    }
                    scored.push((sc.z, s, sc.tilt_deg));
                }
            }
            for fc in front_cands {
                if (x - fc.shared_coord).abs() <= tol_m {
                    let s = score_section_match(&top, fc);
                    if !scored.iter().any(|(ez, _, _)| (*ez - fc.z).abs() <= 0.20) {
                        scored.push((fc.z, s, fc.tilt_deg));
                    }
                }
            }

            if !scored.is_empty() {
                scored.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut clusters: Vec<(f32, i32, Option<f32>)> = Vec::new();
                for (cz, cs, ctilt) in scored {
                    if let Some(last) = clusters.last_mut() {
                        if (cz - last.0).abs() <= 0.20 {
                            if cs > last.1 {
                                last.0 = cz;
                                last.1 = cs;
                                last.2 = ctilt;
                            }
                            continue;
                        }
                    }
                    clusters.push((cz, cs, ctilt));
                }
                clusters.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.total_cmp(&b.0)));
                let best_score = clusters[0].1;
                let alts: Vec<f32> = clusters
                    .iter()
                    .map(|(cz, _, _)| (*cz * 100.0).round() / 100.0)
                    .collect();
                let tied = clusters.iter().filter(|(_, s, _)| *s == best_score).count();
                if alts.len() == 1 || tied == 1 && best_score > clusters.get(1).map(|c| c.1).unwrap_or(0) {
                    if let Some(t) = clusters[0].2 {
                        pitch_deg = t;
                    }
                    (alts[0], ZSource::SectionExact, alts)
                } else {
                    (alts[0], ZSource::SectionAmbiguous, alts)
                }
            } else if let Some((_, pz)) = side_pipe_yz
                .iter()
                .filter(|(py, _)| (y - *py).abs() <= tol_m)
                .min_by(|a, b| (y - a.0).abs().total_cmp(&(y - b.0).abs()))
                .or_else(|| {
                    front_pipe_xz
                        .iter()
                        .filter(|(px, _)| (x - *px).abs() <= tol_m)
                        .min_by(|a, b| (x - a.0).abs().total_cmp(&(x - b.0).abs()))
                })
            {
                ((*pz * 100.0).round() / 100.0, ZSource::SectionPipe, vec![(*pz * 100.0).round() / 100.0])
            } else if let Some((best_p, _)) = pipes
                .iter()
                .map(|p| (p, dist_xy_to_pipe([x, y], p)))
                .filter(|(_, d)| *d <= tol_m.max(0.30))
                .min_by(|a, b| a.1.total_cmp(&b.1))
            {
                (best_p.z, ZSource::ExistingPipe, vec![best_p.z])
            } else {
                (default_z, ZSource::DefaultZ, vec![default_z])
            }
        };

        let f3d = DetectedFixture3D {
            pos: [x, y, z],
            yaw_deg: top.yaw_deg,
            pitch_deg,
            circuit: top.meta.circuit.clone(),
            gel: top.meta.gel.clone(),
            dmx_address: top.meta.dmx_address.clone(),
            z_source,
            z_alternatives,
            selected_z_idx: 0,
        };

        grouped
            .entry(top.group_key.clone())
            .or_insert_with(|| DetectedFixtureGroup {
                display_name: top.display_name.clone(),
                block_name: top.block_name.clone(),
                layer: top.layer.clone(),
                size_m: top.size_m,
                sample_attrs: top.sample_attrs,
                preview_segments: top.preview_segments,
                enabled: true,
                catalog_idx: best_catalog_match(&top.display_name, catalog),
                fixtures: Vec::new(),
            })
            .fixtures
            .push(f3d);
    }

    let mut out: Vec<DetectedFixtureGroup> = grouped.into_values().collect();
    out.sort_by(|a, b| b.fixtures.len().cmp(&a.fixtures.len()).then_with(|| a.display_name.cmp(&b.display_name)));
    out
}

/// Discover 3D lighting pipes by crossing `Top` rigging lines/blocks with `Side` section heights.
pub fn discover_pipes_3d(
    patch: &Patch,
    rt: &UnderlayRuntime,
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedPipe3D> {
    let (side_pipes, _) = collect_section_pipe_heights(patch, rt);
    let mut rows: Vec<(f32, f32, f32, Option<String>)> = Vec::new(); // (y, x_min, x_max, name)

    for ul in &patch.underlays {
        if !ul.visible || ul.plane != UnderlayPlane::Top || !is_cad_vector_path(&ul.path) {
            continue;
        }
        let Some(dxf) = rt.dxf_plan_for(&ul.path) else {
            continue;
        };

        // 1. Long horizontal rigging segments (>= 3.0 m) on rigging layers
        for grp in &dxf.layers {
            if ul.hidden_dxf_layers.iter().any(|h| h == &grp.name) || !is_rigging_keyword(&grp.name) {
                continue;
            }
            for &(a, b) in &grp.segments {
                if !point_allowed(a, ul.crop, &ul.exclude_crops)
                    && !point_allowed(b, ul.crop, &ul.exclude_crops)
                {
                    continue;
                }
                let wa = dxf_point_to_world(a, ul);
                let wb = dxf_point_to_world(b, ul);
                let dx = (wb[0] - wa[0]).abs();
                let dy = (wb[1] - wa[1]).abs();
                if dx >= 3.0 && dy <= 0.15 {
                    let y_mid = 0.5 * (wa[1] + wb[1]);
                    let x0 = wa[0].min(wb[0]);
                    let x1 = wa[0].max(wb[0]);
                    if let Some(existing) = rows.iter_mut().find(|r| (r.0 - y_mid).abs() <= 0.15) {
                        existing.1 = existing.1.min(x0);
                        existing.2 = existing.2.max(x1);
                    } else {
                        rows.push((y_mid, x0, x1, None));
                    }
                }
            }
        }

        // 2. Named rigging inserts (`NUMERO`/`N°` or rigging block name)
        for ins in &dxf.inserts {
            if ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
                continue;
            }
            if !point_allowed(ins.pos_native, ul.crop, &ul.exclude_crops) {
                continue;
            }
            let num = ins
                .attributes
                .get("NUMERO")
                .or_else(|| ins.attributes.get("N°"))
                .cloned();
            if num.is_none() && !is_rigging_keyword(&ins.block_name) && !is_rigging_keyword(&ins.layer) {
                continue;
            }
            let w = dxf_point_to_world(ins.pos_native, ul);
            if let Some(existing) = rows.iter_mut().find(|r| (r.0 - w[1]).abs() <= 0.25) {
                if existing.3.is_none() {
                    existing.3 = num;
                }
            } else if num.is_some() {
                let hw = (patch.stage.width * 0.45).max(4.0);
                rows.push((w[1], -hw, hw, num));
            }
        }
    }

    let mut out = Vec::new();
    for (idx, (y, x_min, x_max, name_opt)) in rows.into_iter().enumerate() {
        // Deduplicate against existing show pipes
        if patch.pipes.iter().any(|p| (p.y - y).abs() < 0.25) {
            continue;
        }
        let (z, z_from_section) = if let Some((_, pz)) = side_pipes
            .iter()
            .filter(|(py, _)| (y - *py).abs() <= tol_m)
            .min_by(|a, b| (y - a.0).abs().total_cmp(&(y - b.0).abs()))
        {
            ((*pz * 100.0).round() / 100.0, true)
        } else {
            (default_z, false)
        };
        let name = name_opt
            .map(|n| format!("LX {n}"))
            .unwrap_or_else(|| format!("LX {}", idx + 1));
        out.push(DetectedPipe3D {
            name,
            x_min,
            x_max,
            y: (y * 100.0).round() / 100.0,
            z,
            z_from_section,
            enabled: true,
        });
    }
    out.sort_by(|a, b| b.y.total_cmp(&a.y));
    out
}

/// Discover fixtures across all visible `Top` vector underlays, reconstruct 3D `(X, Y, Z)` from
/// visible `Side`/`Front` sections, and discover `Top` pipes.
pub fn discover_all_top_and_reconstruct(
    patch: &Patch,
    rt: &UnderlayRuntime,
    tol_m: f32,
    default_z: f32,
    include_all_layers: bool,
) -> (Vec<DetectedFixtureGroup>, Vec<DetectedPipe3D>, String) {
    let mut top_cands = Vec::new();
    let mut top_names = Vec::new();
    let mut sec_names = Vec::new();

    for ul in &patch.underlays {
        if !ul.visible || !is_cad_vector_path(&ul.path) {
            continue;
        }
        let lbl = if ul.name.trim().is_empty() {
            ul.plane.label().to_string()
        } else {
            ul.name.clone()
        };
        match ul.plane {
            UnderlayPlane::Top => {
                if let Some(dxf) = rt.dxf_plan_for(&ul.path) {
                    top_names.push(lbl);
                    top_cands.extend(discover_top_inserts(ul, dxf, include_all_layers));
                }
            }
            UnderlayPlane::Side | UnderlayPlane::Front => {
                if rt.dxf_plan_for(&ul.path).is_some() {
                    sec_names.push(lbl);
                }
            }
        }
    }

    let groups = reconstruct_3d_fixtures(top_cands, patch, rt, tol_m, default_z);
    let pipes = discover_pipes_3d(patch, rt, tol_m, default_z);
    let summary = if sec_names.is_empty() {
        format!("Top: {} · No Side/Front section loaded", top_names.join(", "))
    } else {
        format!(
            "Top: {} · 3D Z ref: {}",
            top_names.join(", "),
            sec_names.join(", ")
        )
    };
    (groups, pipes, summary)
}

/// Rotation-invariant 2D shape descriptor for exploded-geometry matching.
#[derive(Debug, Clone)]
struct ShapeDescriptor {
    obb_major: f32,
    obb_minor: f32,
    seg_count: usize,
    radial_hist: [f32; 8],
}

fn build_shape_descriptor(segs: &[Seg2D]) -> Option<(ShapeDescriptor, [f32; 2], f32, Vec<Seg2D>)> {
    if segs.len() < 2 {
        return None;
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
    let mut max_r = 0.0f64;
    for &(a, b) in segs {
        for p in [a, b] {
            let dx = p[0] as f64 - mx;
            let dy = p[1] as f64 - my;
            cxx += dx * dx;
            cyy += dy * dy;
            cxy += dx * dy;
            max_r = max_r.max(dx.hypot(dy));
        }
    }
    if max_r < 1e-5 {
        return None;
    }
    let angle = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
    let (s, c) = angle.sin_cos();
    let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut hist = [0.0f32; 8];
    for &(a, b) in segs {
        let mid_x = 0.5 * (a[0] as f64 + b[0] as f64) - mx;
        let mid_y = 0.5 * (a[1] as f64 + b[1] as f64) - my;
        let r_norm = (mid_x.hypot(mid_y) / max_r).clamp(0.0, 0.999);
        let bin = (r_norm * 8.0) as usize;
        hist[bin] += 1.0;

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
    let inv = 1.0 / segs.len() as f32;
    for h in &mut hist {
        *h *= inv;
    }

    let half = max_r.max(1e-5);
    let preview: Vec<Seg2D> = segs
        .iter()
        .take(64)
        .map(|&(a, b)| {
            (
                [((a[0] as f64 - mx) / half) as f32, ((a[1] as f64 - my) / half) as f32],
                [((b[0] as f64 - mx) / half) as f32, ((b[1] as f64 - my) / half) as f32],
            )
        })
        .collect();

    Some((
        ShapeDescriptor {
            obb_major: (u_max - u_min) as f32,
            obb_minor: (v_max - v_min) as f32,
            seg_count: segs.len(),
            radial_hist: hist,
        },
        [mx as f32, my as f32],
        angle.to_degrees() as f32,
        preview,
    ))
}

/// Detect all exploded-geometry shapes matching the example inside world rectangle `[p1, p2]`.
pub fn detect_by_shape_example(
    top_ul: &PlanUnderlay,
    dxf: &LoadedDxfPlan,
    p1_world: [f32; 2],
    p2_world: [f32; 2],
) -> Vec<TopCandidate> {
    let n1 = world_to_dxf_point(p1_world, top_ul);
    let n2 = world_to_dxf_point(p2_world, top_ul);
    let sel_rect = [
        n1[0].min(n2[0]),
        n1[1].min(n2[1]),
        n1[0].max(n2[0]),
        n1[1].max(n2[1]),
    ];

    let mut visible_segs: Vec<(Seg2D, String)> = Vec::new();
    let mut example_segs: Vec<Seg2D> = Vec::new();
    for grp in &dxf.layers {
        if top_ul.hidden_dxf_layers.iter().any(|h| h == &grp.name) {
            continue;
        }
        for &(a, b) in &grp.segments {
            if !point_allowed(a, top_ul.crop, &top_ul.exclude_crops)
                && !point_allowed(b, top_ul.crop, &top_ul.exclude_crops)
            {
                continue;
            }
            visible_segs.push(((a, b), grp.name.clone()));
            if point_in_crop(a, Some(sel_rect)) && point_in_crop(b, Some(sel_rect)) {
                example_segs.push((a, b));
            }
        }
    }

    let Some((ex_desc, _, _, ex_preview)) = build_shape_descriptor(&example_segs) else {
        return Vec::new();
    };
    if visible_segs.is_empty() || ex_desc.obb_major < 1e-5 {
        return Vec::new();
    }

    // Spatial union-find clustering with ~2.5 cm endpoint merge tolerance
    let scale = 0.5 * (top_ul.scale_x.abs() + top_ul.scale_y.abs()).max(1e-6);
    let cell_native = (0.025 / scale).max(1e-4);
    let inv_cell = 1.0 / cell_native;

    let n = visible_segs.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    fn unite(p: &mut [usize], a: usize, b: usize) {
        let ra = find(p, a);
        let rb = find(p, b);
        if ra != rb {
            p[rb] = ra;
        }
    }

    let mut grid: HashMap<(i32, i32), usize> = HashMap::with_capacity(n * 2);
    for (idx, &((a, b), _)) in visible_segs.iter().enumerate() {
        for pt in [a, b] {
            let cx = (pt[0] * inv_cell).round() as i32;
            let cy = (pt[1] * inv_cell).round() as i32;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(&other) = grid.get(&(cx + dx, cy + dy)) {
                        unite(&mut parent, idx, other);
                    }
                }
            }
            grid.entry((cx, cy)).or_insert(idx);
        }
    }

    let mut clusters: HashMap<usize, (Vec<Seg2D>, String)> = HashMap::new();
    for (idx, (seg, layer)) in visible_segs.into_iter().enumerate() {
        let root = find(&mut parent, idx);
        let entry = clusters.entry(root).or_insert_with(|| (Vec::new(), layer));
        entry.0.push(seg);
    }

    let mut out = Vec::new();
    for (_, (segs, layer)) in clusters {
        if segs.len() < (ex_desc.seg_count / 2).max(2) || segs.len() > ex_desc.seg_count * 2 {
            continue;
        }
        let Some((desc, center_native, pca_deg, _)) = build_shape_descriptor(&segs) else {
            continue;
        };
        let maj_ratio = (desc.obb_major / ex_desc.obb_major.max(1e-5) - 1.0).abs();
        let min_ratio = (desc.obb_minor / ex_desc.obb_minor.max(1e-5) - 1.0).abs();
        if maj_ratio > 0.25 || min_ratio > 0.35 {
            continue;
        }
        let hist_l1: f32 = desc
            .radial_hist
            .iter()
            .zip(ex_desc.radial_hist.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        if hist_l1 > 0.55 {
            continue;
        }

        let world_xy = dxf_point_to_world(center_native, top_ul);
        let yaw_deg = wrap_deg_180(pca_deg + top_ul.rotation_deg);
        out.push(TopCandidate {
            group_key: "shape:example".to_string(),
            display_name: "Matched Shape".to_string(),
            block_name: String::new(),
            layer,
            size_m: [desc.obb_major * scale, desc.obb_minor * scale],
            sample_attrs: Vec::new(),
            world_xy,
            yaw_deg,
            meta: FixtureMeta::default(),
            preview_segments: ex_preview.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Arc;
    use crate::dxf_loader::{load_dxf_or_dwg, DxfLayerGroup, DxfSpatialGrid};

    fn make_ins(
        block_name: &str,
        layer: &str,
        pos: [f32; 2],
        rot_deg: f32,
        pca_deg: f32,
        attrs: &[(&str, &str)],
    ) -> DxfBlockInstance {
        let mut map = HashMap::new();
        for (k, v) in attrs {
            map.insert((*k).to_string(), (*v).to_string());
        }
        DxfBlockInstance {
            block_name: block_name.to_string(),
            layer: layer.to_string(),
            pos_native: pos,
            rotation_deg: rot_deg,
            principal_axis_deg: pca_deg,
            size_native: [0.5, 0.3],
            attributes: map,
            preview_segments: Vec::new(),
        }
    }

    #[test]
    fn dynamic_u_blocks_merge_by_type_and_use_pca_yaw() {
        let dxf = LoadedDxfPlan {
            path: "test.dwg".into(),
            layers: vec![DxfLayerGroup {
                name: "0.01-projots FACE".into(),
                color_rgb: None,
                initially_hidden: false,
                locked: false,
                segments: Vec::new(),
            }],
            total_segments: 0,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [20.0, 20.0],
            skipped_entities: Vec::new(),
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            inserts: vec![
                make_ins("*U218", "0.01-projots FACE", [-2.0, -4.0], 0.0, 35.0, &[("TYPE", "ADB DS104"), ("CIRCUIT", "12")]),
                make_ins("*U219", "0.01-projots FACE", [2.0, -4.0], 0.0, -35.0, &[("TYPE", "ADB DS104"), ("CIRCUIT", "13")]),
            ],
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let ul = PlanUnderlay {
            path: "test.dwg".into(),
            scale_x: 1.0,
            scale_y: 1.0,
            ..Default::default()
        };
        let cands = discover_top_inserts(&ul, &dxf, false);
        assert_eq!(cands.len(), 2);
        assert_eq!(cands[0].group_key, cands[1].group_key);
        assert_eq!(cands[0].display_name, "ADB DS104");
        assert!((cands[0].yaw_deg - 35.0).abs() < 1e-3);
        assert!((cands[1].yaw_deg - (-35.0)).abs() < 1e-3);
    }

    #[test]
    fn cross_view_reconstructs_z_disambiguates_and_handles_floor() {
        let top = vec![
            TopCandidate {
                group_key: "type:711sx".into(),
                display_name: "711sx".into(),
                block_name: "*U17".into(),
                layer: "Passerelle 1".into(),
                size_m: [0.6, 0.3],
                sample_attrs: Vec::new(),
                world_xy: [1.0, -5.0],
                yaw_deg: 0.0,
                meta: FixtureMeta {
                    type_name: "711sx".into(),
                    circuit: Some("14".into()),
                    ..Default::default()
                },
                preview_segments: Vec::new(),
            },
            TopCandidate {
                group_key: "type:par".into(),
                display_name: "PAR".into(),
                block_name: "PAR64".into(),
                layer: "Sol".into(),
                size_m: [0.4, 0.3],
                sample_attrs: Vec::new(),
                world_xy: [2.0, 1.0],
                yaw_deg: 0.0,
                meta: FixtureMeta {
                    type_name: "PAR".into(),
                    is_floor: true,
                    ..Default::default()
                },
                preview_segments: Vec::new(),
            },
        ];
        // Two section levels at Y = -5.0: Z = 4.5 (circuit 14) and Z = 8.5 (circuit 99)
        let side = vec![
            SectionCandidate {
                shared_coord: -5.0,
                z: 4.5,
                layer: "Passerelle 1".into(),
                meta: FixtureMeta {
                    type_name: "711sx".into(),
                    circuit: Some("14".into()),
                    ..Default::default()
                },
                tilt_deg: Some(28.0),
            },
            SectionCandidate {
                shared_coord: -5.0,
                z: 8.5,
                layer: "Passerelle 2".into(),
                meta: FixtureMeta {
                    type_name: "711sx".into(),
                    circuit: Some("99".into()),
                    ..Default::default()
                },
                tilt_deg: None,
            },
        ];
        let groups = reconstruct_3d_with_sections(top, &side, &[], &[], &[], &[], &[], 0.25, 6.5);
        let f_711 = groups.iter().find(|g| g.display_name == "711sx").unwrap();
        assert_eq!(f_711.fixtures[0].z_source, ZSource::SectionExact);
        assert!((f_711.fixtures[0].pos[2] - 4.5).abs() < 1e-3);
        assert!((f_711.fixtures[0].pitch_deg - 28.0).abs() < 1e-3);

        let f_par = groups.iter().find(|g| g.display_name == "PAR").unwrap();
        assert_eq!(f_par.fixtures[0].z_source, ZSource::Floor);
        assert!((f_par.fixtures[0].pos[2] - 0.0).abs() < 1e-3);
    }

    #[test]
    fn shape_by_example_finds_rotated_exploded_symbols() {
        let mut segs = Vec::new();
        // Symbol 1 centered at (0, 0)
        segs.push(([-0.2, -0.1], [0.2, -0.1]));
        segs.push(([0.2, -0.1], [0.2, 0.1]));
        segs.push(([0.2, 0.1], [-0.2, 0.1]));
        segs.push(([-0.2, 0.1], [-0.2, -0.1]));
        // Symbol 2 rotated 90° centered at (5, 2)
        segs.push(([4.9, 1.8], [5.1, 1.8]));
        segs.push(([5.1, 1.8], [5.1, 2.2]));
        segs.push(([5.1, 2.2], [4.9, 2.2]));
        segs.push(([4.9, 2.2], [4.9, 1.8]));

        let layers = vec![DxfLayerGroup {
            name: "LX".into(),
            color_rgb: None,
            initially_hidden: false,
            locked: false,
            segments: segs,
        }];
        let dxf = LoadedDxfPlan {
            path: "exp.dwg".into(),
            layers,
            total_segments: 8,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [10.0, 10.0],
            skipped_entities: Vec::new(),
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            inserts: Vec::new(),
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let ul = PlanUnderlay {
            path: "exp.dwg".into(),
            scale_x: 1.0,
            scale_y: 1.0,
            ..Default::default()
        };
        let found = detect_by_shape_example(&ul, &dxf, [-0.5, -0.5], [0.5, 0.5]);
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn elevation_text_parser_and_section_pipe_height_work() {
        assert_eq!(parse_elevation_text("COULISSE COUR h= 6.50m"), Some(6.5));
        assert_eq!(parse_elevation_text("COULISSE JARDIN h=3m50"), Some(3.5));
        assert_eq!(parse_elevation_text("Pont 1 +7,25m"), Some(7.25));
        assert_eq!(parse_elevation_text("Fauteuils rang 12"), None);

        let top = vec![TopCandidate {
            group_key: "type:pc".into(),
            display_name: "PC".into(),
            block_name: "PC".into(),
            layer: "LX".into(),
            size_m: [0.4, 0.3],
            sample_attrs: Vec::new(),
            world_xy: [0.0, -2.0],
            yaw_deg: 0.0,
            meta: FixtureMeta::default(),
            preview_segments: Vec::new(),
        }];
        let groups = reconstruct_3d_with_sections(
            top,
            &[],
            &[],
            &[(-2.05, 7.20)],
            &[],
            &[],
            &[],
            0.25,
            6.5,
        );
        assert_eq!(groups[0].fixtures[0].z_source, ZSource::SectionPipe);
        assert!((groups[0].fixtures[0].pos[2] - 7.20).abs() < 1e-3);
    }

    #[test]
    fn real_dwg_files_in_work_dwg_discover_fixtures() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../work/dwg");
        let moliere = base.join("theatre_moliere_technique.dwg");
        if moliere.exists() {
            let dxf = load_dxf_or_dwg(&moliere).expect("load moliere");
            let ul = PlanUnderlay {
                path: moliere.to_string_lossy().into_owned(),
                scale_x: dxf.meters_per_unit,
                scale_y: dxf.meters_per_unit,
                ..Default::default()
            };
            let cands = discover_top_inserts(&ul, &dxf, false);
            assert!(cands.iter().any(|c| c.display_name.contains("ADB DS104")));
            assert!(cands.iter().any(|c| c.display_name.contains("711sx")));
        }

        let inuk = base.join("Plan de Feu - Inuk.dwg");
        if inuk.exists() {
            let dxf = load_dxf_or_dwg(&inuk).expect("load inuk");
            let ul = PlanUnderlay {
                path: inuk.to_string_lossy().into_owned(),
                scale_x: dxf.meters_per_unit,
                scale_y: dxf.meters_per_unit,
                ..Default::default()
            };
            let cands = discover_top_inserts(&ul, &dxf, false);
            assert!(cands.iter().any(|c| c.display_name == "PAR64"));
            assert!(cands.iter().any(|c| c.display_name == "DEC613"));
        }
    }
}
