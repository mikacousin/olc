//! DWG/DXF fixture discovery (`INSERT` + `ATTRIB` + nearby `TEXT`/`MTEXT`),
//! exploded-geometry shape-by-example matching, and 3D cross-view `(X, Y, Z)` reconstruction
//! using calibrated `Top` + `Side` / `Front` underlays.

use std::collections::{BTreeMap, HashMap, HashSet};

use viz_core::{CatalogEntry, LightingPipe, Patch, PlanUnderlay, UnderlayPlane};

use crate::dwg_rules::{
    ShapeSignature, UserCatalogMappings, canonical_name_key, dwg_rules, fold_unicode_lower,
    size_qualified_key,
};
use crate::dxf_loader::{
    DxfBlockInstance, LoadedDxfPlan, Seg2D, dxf_point_to_world, world_to_dxf_point,
};
use crate::underlay::{UnderlayRuntime, is_cad_vector_path, wrap_deg_180};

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
    pub mirror_parity: f32,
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

/// Confidence level of the automatic catalog match for a discovered DWG group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchConfidence {
    /// Matched from user's saved `dwg_mappings.json` (or manually selected).
    UserSaved,
    /// Matched automatically from DWG text / attributes / layer rules.
    AutoText,
    /// Guessed from symbol geometry (`ShapeSignature`) when text had no match.
    AutoShape,
    /// No match found; fell back to catalog index `0`.
    Fallback,
}

/// Relative size rank of a sub-group when one CAD block/type appears at multiple scales.
#[derive(Debug, Clone, Copy)]
pub struct SizeClusterRank {
    pub index: usize,
    pub count: usize,
    pub min_major_m: f32,
    pub max_major_m: f32,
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
    pub match_confidence: MatchConfidence,
    pub size_split: bool,
    pub yaw_offset_deg: f32,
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

/// One candidate 3D drapery (leg, border, curtain, cyc, scrim) detected from DWG blocks or layers.
#[derive(Debug, Clone)]
pub struct DetectedDrapery3D {
    pub name: String,
    pub kind: viz_core::DraperyKind,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub z_top: f32,
    pub height: f32,
    pub pleated: bool,
    pub z_from_section: bool,
    pub enabled: bool,
}

/// Active step in the guided 4-step DWG Import Wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DwgWizardStep {
    SetupTop,
    SectionHeight,
    ReviewFixtures,
    ConfirmImport,
}

/// Diagnostic report comparing Top-view fixtures against a Side/Front section underlay.
#[derive(Debug, Clone, Default)]
pub struct SectionAlignmentReport {
    pub total_top: usize,
    pub matched_count: usize,
    pub section_anchor_count: usize,
    /// Suggested `(plane, flip_x, matched_count)` when another orientation improves matching.
    pub best_suggestion: Option<(UnderlayPlane, bool, usize)>,
    /// Detected section anchor points `([shared_coord, z], is_fixture)` for 2D overlay.
    pub section_anchors: Vec<([f32; 2], bool)>,
    /// Top-view fixture coordinates along the shared axis (`Y` for `Side`, `X` for `Front`).
    pub top_coords: Vec<f32>,
}

/// Dialog state for DWG fixture discovery & 3D cross-view reconstruction.
#[derive(Debug, Clone)]
pub struct DwgDiscoveryState {
    pub step: DwgWizardStep,
    pub show_advanced: bool,
    pub use_section_view: bool,
    pub scanned: bool,
    pub views_summary: String,
    pub tol_m: f32,
    pub default_z: f32,
    pub include_all_layers: bool,
    pub import_gel: bool,
    pub import_circuit: bool,
    pub create_pipes: bool,
    pub create_draperies: bool,
    pub patch_from_circuit: bool,
    pub remember_mappings: bool,
    pub target_layer: String,
    pub groups: Vec<DetectedFixtureGroup>,
    pub pipes: Vec<DetectedPipe3D>,
    pub draperies: Vec<DetectedDrapery3D>,
    pub status_msg: String,
    pub inspected_group_idx: Option<usize>,
    pub inspector_zoom: f32,
    pub inspector_pan: [f32; 2],
    pub section_alignment: Option<SectionAlignmentReport>,
    pub section_alignment_key: Option<(u64, String, f32, bool)>,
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
    pub mirror_parity: f32,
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

fn is_ignored_layer(layer: &str) -> bool {
    let low = fold_unicode_lower(layer);
    dwg_rules()
        .ignored_layer_keywords
        .iter()
        .any(|kw| low.contains(&fold_unicode_lower(kw)))
}

fn is_non_fixture_block(block_name: &str) -> bool {
    let low = fold_unicode_lower(block_name);
    dwg_rules()
        .non_fixture_block_keywords
        .iter()
        .any(|kw| low.contains(&fold_unicode_lower(kw)))
}

pub(crate) fn is_anonymous_block(name: &str) -> bool {
    name.starts_with("*U")
        || name.starts_with("*u")
        || name.starts_with("A$C")
        || name.starts_with("a$c")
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
    let low = fold_unicode_lower(t);
    if matches!(
        low.as_str(),
        "o_w"
            | "ow"
            | "open"
            | "open white"
            | "n/c"
            | "nc"
            | "no color"
            | "clear"
            | "ohne"
            | "sin filtro"
            | "aperto"
            | "xx"
            | "#"
            | "grada cie"
            | "dmx vent"
    ) {
        return None;
    }
    Some(t.to_string())
}

/// Parse a DWG circuit string into a positive OLC channel number (`1..=9999`),
/// rejecting non-numeric, zero, or multi-circuit expressions (`"A12"`, `"12/13"`).
pub fn parse_dwg_circuit_number(raw: &str) -> Option<u32> {
    let t = raw.trim();
    let n = t.parse::<u32>().ok()?;
    (1..=9999).contains(&n).then_some(n)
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
    let aliases = &dwg_rules().attr_aliases;
    let get_any = |keys: &[String]| -> Option<String> {
        for k in keys {
            if let Some(v) = attrs.get(k) {
                let tv = v.trim();
                if !tv.is_empty() {
                    return Some(tv.to_string());
                }
            }
        }
        None
    };

    let mut type_name = get_any(&aliases.type_keys).unwrap_or_default();
    if type_name.is_empty() {
        if let Some(lamp) = get_any(&aliases.lamp_keys) {
            if matches!(lamp.as_str(), "60" | "61" | "62") {
                type_name = format!("PAR 64 CP{lamp}");
            } else {
                type_name = lamp;
            }
        }
    }

    let circuit = get_any(&aliases.circuit_keys).and_then(|v| clean_circuit_value(&v));
    let gel = get_any(&aliases.gel_keys).and_then(|v| clean_gel_value(&v));
    let dmx_address = get_any(&aliases.address_keys).filter(|v| !v.eq_ignore_ascii_case("xx"));

    let is_floor_attr = get_any(&aliases.floor_keys).is_some_and(|v| {
        let low = fold_unicode_lower(&v);
        aliases.floor_values.contains(&low)
    });
    let is_floor_layer = fold_unicode_lower(&ins.layer)
        .split(['_', '-', ' ', '/', '.'])
        .any(|tok| matches!(tok, "sol" | "floor" | "boden" | "suelo" | "pavimento"));
    let is_floor = is_floor_attr || is_floor_layer;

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
    if t.len() < 2 || t.len() > 10 {
        return false;
    }
    let up = t.to_ascii_uppercase();
    for prefix in ["LEE", "ROS", "AP", "L", "R", "G", "E", "#"] {
        if let Some(rest) = up.strip_prefix(prefix) {
            return !rest.is_empty() && rest.bytes().any(|b| b.is_ascii_digit());
        }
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
            if meta.circuit.is_none()
                && looks_like_circuit_token(tok)
                && best_circ.as_ref().is_none_or(|(bd, _)| d2 < *bd)
            {
                best_circ = Some((d2, tok.to_string()));
            }
            if meta.gel.is_none()
                && looks_like_gel_token(tok)
                && best_gel.as_ref().is_none_or(|(bd, _)| d2 < *bd)
            {
                best_gel = Some((d2, tok.to_string()));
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

/// Split text on separators and letter/digit transitions (Unicode-aware), then append
/// normalized theatrical power, PAR lamp, and model compound tokens.
fn tokenize_fixture_text(s: &str) -> Vec<String> {
    let folded = fold_unicode_lower(s);
    let mut raw: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_kind: Option<u8> = None; // 1 = alpha, 2 = digit

    for ch in folded.chars() {
        let kind = if ch.is_alphabetic() {
            Some(1u8)
        } else if ch.is_numeric() {
            Some(2u8)
        } else {
            None
        };
        match kind {
            None => {
                if !cur.is_empty() {
                    raw.push(std::mem::take(&mut cur));
                }
                prev_kind = None;
            }
            Some(k) => {
                if let Some(pk) = prev_kind {
                    if pk != k && !cur.is_empty() {
                        raw.push(std::mem::take(&mut cur));
                    }
                }
                cur.push(ch);
                prev_kind = Some(k);
            }
        }
    }
    if !cur.is_empty() {
        raw.push(cur);
    }

    let has_par = raw.iter().any(|t| t == "par");
    let mut out = raw.clone();

    for t in &raw {
        match t.as_str() {
            "1000" => out.push("1000w".into()),
            "2000" => out.push("2000w".into()),
            "5000" => out.push("5000w".into()),
            "250" => out.push("250w".into()),
            "60" if has_par => out.push("cp60".into()),
            "61" if has_par => out.push("cp61".into()),
            "62" if has_par => out.push("cp62".into()),
            "95" if has_par => out.push("cp95".into()),
            _ => {}
        }
    }

    for pair in raw.windows(2) {
        let a = pair[0].as_str();
        let b = pair[1].as_str();
        match (a, b) {
            ("1", "kw") | ("1000", "w") => out.push("1000w".into()),
            ("2", "kw") | ("2000", "w") => out.push("2000w".into()),
            ("5", "kw") | ("5000", "w") => out.push("5000w".into()),
            ("250", "w") => out.push("250w".into()),
            ("cp", "60") | ("c", "0") => out.push("cp60".into()),
            ("cp", "61") | ("c", "1") => out.push("cp61".into()),
            ("cp", "62") | ("c", "2") => out.push("cp62".into()),
            ("cp", "95") | ("c", "95") => out.push("cp95".into()),
            ("613", "sx") => out.push("613sx".into()),
            ("614", "sx") => out.push("614sx".into()),
            ("713", "sx") => out.push("713sx".into()),
            ("714", "sx") => out.push("714sx".into()),
            ("711", "sx") => out.push("711sx".into()),
            ("6", "xxsx") => out.push("6xxsx".into()),
            ("7", "xxsx") => out.push("7xxsx".into()),
            ("ds", "104") => out.push("ds104".into()),
            ("ds", "105") => out.push("ds105".into()),
            ("ds", "205") => out.push("ds205".into()),
            ("s", "4") => out.push("s4".into()),
            ("a", "30") => out.push("a30".into()),
            ("a", "59") => out.push("a59".into()),
            ("c", "101") => out.push("c101".into()),
            ("f", "101") => out.push("f101".into()),
            ("f", "201") => out.push("f201".into()),
            ("f", "1") => out.push("f1".into()),
            ("par", "64") => out.push("par64".into()),
            ("par", "36") => out.push("par36".into()),
            ("acp", "1001") => out.push("acp1001".into()),
            _ => {}
        }
    }

    out
}

fn is_fixture_stopword(tok: &str) -> bool {
    dwg_rules().stopwords.iter().any(|sw| sw == tok)
}

fn is_generic_category_token(tok: &str) -> bool {
    matches!(
        tok,
        "par"
            | "par36"
            | "par56"
            | "par64"
            | "fresnel"
            | "profile"
            | "profil"
            | "decoupe"
            | "spot"
            | "wash"
            | "beam"
            | "led"
            | "bar"
            | "batten"
            | "strobe"
            | "blinder"
            | "moving"
            | "head"
            | "fog"
            | "haze"
            | "hazer"
            | "machine"
            | "rgb"
            | "rgbw"
            | "rgba"
            | "cmy"
            | "dimmer"
            | "flood"
            | "cycliode"
            | "cyc"
            | "zoom"
            | "pro"
            | "mini"
            | "plus"
            | "max"
            | "250w"
            | "500w"
            | "1000w"
            | "2000w"
            | "5000w"
            | "cp60"
            | "cp61"
            | "cp62"
            | "cp95"
            | "vnsp"
            | "nsp"
            | "mfl"
            | "wfl"
            | "ewfl"
    )
}

fn add_hint(weights: &mut HashMap<String, i32>, tok: &str, w: i32) {
    let e = weights.entry(tok.to_string()).or_insert(0);
    if w > *e {
        *e = w;
    }
}

/// Prudent geometric fallback when text/attributes yielded no match.
fn geometric_catalog_fallback(shape: &ShapeSignature, catalog: &[CatalogEntry]) -> Option<usize> {
    if shape.seg_count < 3 {
        return None;
    }
    if shape.major_m >= 0.80 && shape.aspect_ratio >= 4.0 {
        return catalog.iter().position(|e| {
            let low = fold_unicode_lower(&e.model);
            low.contains("bar") && low.contains("led")
        });
    }
    if (0.52..=0.85).contains(&shape.major_m)
        && (0.20..=0.36).contains(&shape.minor_m)
        && shape.aspect_ratio >= 1.8
    {
        return catalog
            .iter()
            .position(|e| fold_unicode_lower(&e.model).contains("profile"));
    }
    None
}

/// Query describing a discovered DWG fixture for catalog matching.
pub struct CatalogMatchQuery<'a> {
    pub display_name: &'a str,
    pub block_name: &'a str,
    pub layer: &'a str,
    pub sample_attrs: &'a [(String, String)],
    pub shape: Option<&'a ShapeSignature>,
    pub size_rank: Option<SizeClusterRank>,
}

/// Match a discovered DWG fixture against `patch.catalog` using:
/// 1. Persistent `UserCatalogMappings` (name or geometric signature),
/// 2. Multilingual `DwgRules` + weighted text/attribute tokens,
/// 3. Prudent geometric fallback (`ShapeSignature`).
#[cfg(test)]
pub fn best_catalog_match_with_mappings(
    query: &CatalogMatchQuery<'_>,
    mappings: Option<&UserCatalogMappings>,
    catalog: &[CatalogEntry],
) -> (usize, MatchConfidence) {
    let (idx, conf, _) = best_catalog_match_with_offset(query, mappings, catalog);
    (idx, conf)
}

/// Match a discovered DWG fixture against `patch.catalog`, also returning any saved `yaw_offset_deg`.
pub fn best_catalog_match_with_offset(
    query: &CatalogMatchQuery<'_>,
    mappings: Option<&UserCatalogMappings>,
    catalog: &[CatalogEntry],
) -> (usize, MatchConfidence, f32) {
    let CatalogMatchQuery {
        display_name,
        block_name,
        layer,
        sample_attrs,
        shape,
        size_rank,
    } = *query;
    if catalog.is_empty() {
        return (0, MatchConfidence::Fallback, 0.0);
    }

    let size_split = size_rank.is_some_and(|r| r.count > 1);
    if let Some(maps) = mappings {
        let mut keys = Vec::new();
        if size_split {
            if let Some(sig) = shape {
                let sz = [sig.major_m, sig.minor_m];
                if !block_name.trim().is_empty() && !is_anonymous_block(block_name) {
                    keys.push(size_qualified_key(block_name, sz));
                }
                if !display_name.trim().is_empty() && !is_anonymous_block(display_name) {
                    keys.push(size_qualified_key(display_name, sz));
                }
            }
        } else {
            if !block_name.trim().is_empty() && !is_anonymous_block(block_name) {
                keys.push(block_name.to_string());
            }
            if !display_name.trim().is_empty() && !is_anonymous_block(display_name) {
                keys.push(display_name.to_string());
            }
        }
        if let Some((idx, yaw_off)) = maps.find_target_in_catalog(&keys, shape, catalog) {
            return (idx, MatchConfidence::UserSaved, yaw_off);
        }
    }

    let mut weights: HashMap<String, i32> = HashMap::new();
    let mut all_tokens: HashSet<String> = HashSet::new();
    let mut raw_direct_tokens: HashSet<String> = HashSet::new();

    let mut ingest = |text: &str, weight: i32, track_direct: bool| {
        for tok in tokenize_fixture_text(text) {
            if tok.chars().count() >= 2 && !is_fixture_stopword(&tok) {
                all_tokens.insert(tok.clone());
                if track_direct && tok.chars().count() >= 3 && !is_generic_category_token(&tok) {
                    raw_direct_tokens.insert(tok.clone());
                }
                *weights.entry(tok).or_insert(0) += weight;
            }
        }
    };

    ingest(display_name, 3, true);
    ingest(block_name, 2, true);
    ingest(layer, 1, true);
    for (_, val) in sample_attrs {
        ingest(val, 2, false);
    }

    if !all_tokens.is_empty() {
        let rules = dwg_rules();
        for rule in &rules.family_rules {
            let triggered = rule.triggers.iter().any(|t| all_tokens.contains(t));
            let excluded = rule.exclude_triggers.iter().any(|t| all_tokens.contains(t));
            if triggered && !excluded {
                for (htok, hw) in &rule.hints {
                    add_hint(&mut weights, htok, *hw);
                }
                if let Some(def) = &rule.default_if_absent {
                    if !def.absent_any.iter().any(|a| all_tokens.contains(a)) {
                        add_hint(&mut weights, &def.token, def.weight);
                    }
                }
            }
        }

        // Intra-family size tie-breaking when the family is known but variant/power is omitted.
        if let Some(sig) = shape {
            let has_any = |keys: &[&str]| keys.iter().any(|k| all_tokens.contains(*k));
            let rel_ratio = size_rank.map_or(1.0, |r| r.max_major_m / r.min_major_m.max(0.01));

            // PAR without explicit size/lamp variant (36/56/64/f1/par36/par64)
            if has_any(&["par"]) && !has_any(&["36", "56", "64", "f1", "par36", "par64"]) {
                let small_par = sig.major_m < 0.22
                    || sig.minor_m < 0.16
                    || size_rank.is_some_and(|r| r.count >= 2 && r.index == 0 && rel_ratio >= 1.55);
                if small_par {
                    weights.remove("64");
                    weights.remove("cp62");
                    add_hint(&mut weights, "f1", 12);
                    add_hint(&mut weights, "36", 10);
                }
            }

            // PC without explicit wattage
            if has_any(&["pc", "a30", "a59", "c101", "pebble", "plano"])
                && !has_any(&["500w", "1000w", "2000w"])
            {
                let pwr = if let Some(r) = size_rank.filter(|r| r.count >= 2 && rel_ratio >= 1.25) {
                    if r.count >= 3 {
                        if r.index == 0 {
                            "500w"
                        } else if r.index + 1 == r.count {
                            "2000w"
                        } else {
                            "1000w"
                        }
                    } else if r.index == 0 {
                        if sig.major_m < 0.29 { "500w" } else { "1000w" }
                    } else {
                        "2000w"
                    }
                } else if sig.major_m < 0.29 {
                    "500w"
                } else if sig.major_m >= 0.44 {
                    "2000w"
                } else {
                    "1000w"
                };
                add_hint(&mut weights, pwr, 6);
            }

            // Fresnel without explicit wattage
            if has_any(&["fresnel", "stufenlinse", "stufe", "f101", "f201"])
                && !has_any(&["1000w", "2000w", "5000w"])
            {
                let pwr = if let Some(r) = size_rank.filter(|r| r.count >= 2 && rel_ratio >= 1.25) {
                    if r.count >= 3 {
                        if r.index == 0 {
                            "1000w"
                        } else if r.index + 1 == r.count {
                            "5000w"
                        } else {
                            "2000w"
                        }
                    } else if r.index == 0 {
                        "1000w"
                    } else if sig.major_m >= 0.52 {
                        "5000w"
                    } else {
                        "2000w"
                    }
                } else if sig.major_m < 0.36 {
                    "1000w"
                } else if sig.major_m >= 0.52 {
                    "5000w"
                } else {
                    "2000w"
                };
                add_hint(&mut weights, pwr, 6);
            }
        }

        let mut best_idx = 0usize;
        let mut best_score = 0i32;

        for (idx, entry) in catalog.iter().enumerate() {
            let entry_tokens: HashSet<String> =
                tokenize_fixture_text(&format!("{} {}", entry.manufacturer, entry.model))
                    .into_iter()
                    .filter(|t| t.chars().count() >= 2 && !is_fixture_stopword(t))
                    .collect();

            let mut score = 0i32;
            for (qtok, qw) in &weights {
                if entry_tokens.contains(qtok) {
                    score += *qw;
                }
            }
            if !entry.manufacturer.eq_ignore_ascii_case("Generic") {
                if raw_direct_tokens.iter().any(|t| entry_tokens.contains(t)) {
                    score += 25;
                } else {
                    let unmatched_distinctive = entry_tokens
                        .iter()
                        .filter(|t| {
                            t.chars().count() >= 3
                                && !is_generic_category_token(t)
                                && !all_tokens.contains(*t)
                        })
                        .count() as i32;
                    score -= (unmatched_distinctive * 2).min(4);
                }
            }

            if score > best_score {
                best_score = score;
                best_idx = idx;
            }
        }

        if best_score > 0 {
            return (best_idx, MatchConfidence::AutoText, 0.0);
        }
    }

    if let Some(sig) = shape {
        if let Some(idx) = geometric_catalog_fallback(sig, catalog) {
            return (idx, MatchConfidence::AutoShape, 0.0);
        }
    }

    (0, MatchConfidence::Fallback, 0.0)
}

/// Convenience wrapper for text-only catalog matching without user mappings or shape.
#[cfg(test)]
pub fn best_catalog_match(
    display_name: &str,
    block_name: &str,
    layer: &str,
    sample_attrs: &[(String, String)],
    catalog: &[CatalogEntry],
) -> (usize, bool) {
    let (idx, conf) = best_catalog_match_with_mappings(
        &CatalogMatchQuery {
            display_name,
            block_name,
            layer,
            sample_attrs,
            shape: None,
            size_rank: None,
        },
        None,
        catalog,
    );
    (idx, conf != MatchConfidence::Fallback)
}

/// Remove any saved mapping matching `grp` from `maps` (by size-qualified name, canonical name,
/// or geometric signature for anonymous blocks).
pub fn forget_group_mapping(grp: &DetectedFixtureGroup, maps: &mut UserCatalogMappings) -> bool {
    let mut removed = false;
    if grp.size_split {
        if !grp.block_name.trim().is_empty() && !is_anonymous_block(&grp.block_name) {
            removed |= maps.remove_name(&size_qualified_key(&grp.block_name, grp.size_m));
        }
        if !grp.display_name.trim().is_empty() && !is_anonymous_block(&grp.display_name) {
            removed |= maps.remove_name(&size_qualified_key(&grp.display_name, grp.size_m));
        }
    } else {
        if !grp.block_name.trim().is_empty() && !is_anonymous_block(&grp.block_name) {
            removed |= maps.remove_name(&grp.block_name);
        }
        if !grp.display_name.trim().is_empty() && !is_anonymous_block(&grp.display_name) {
            removed |= maps.remove_name(&grp.display_name);
        }
    }
    if is_anonymous_block(&grp.block_name) || !removed {
        let sig = ShapeSignature::from_group(grp.size_m, &grp.preview_segments);
        removed |= maps.remove_matching_shape(&sig);
    }
    removed
}

/// Re-evaluate `catalog_idx` and `match_confidence` for existing groups against `mappings`.
pub fn rematch_groups_with_mappings(
    groups: &mut [DetectedFixtureGroup],
    mappings: &UserCatalogMappings,
    catalog: &[CatalogEntry],
) {
    for grp in groups {
        let shape = ShapeSignature::from_group(grp.size_m, &grp.preview_segments);
        let maj = grp.size_m[0].max(grp.size_m[1]);
        let size_rank = if grp.size_split {
            Some(SizeClusterRank {
                index: 0,
                count: 2,
                min_major_m: maj,
                max_major_m: maj,
            })
        } else {
            None
        };
        let (idx, conf, saved_yaw_off) = best_catalog_match_with_offset(
            &CatalogMatchQuery {
                display_name: &grp.display_name,
                block_name: &grp.block_name,
                layer: &grp.layer,
                sample_attrs: &grp.sample_attrs,
                shape: Some(&shape),
                size_rank,
            },
            Some(mappings),
            catalog,
        );
        grp.catalog_idx = idx;
        grp.match_confidence = conf;
        if conf == MatchConfidence::UserSaved && (saved_yaw_off - grp.yaw_offset_deg).abs() > 0.1 {
            let delta = saved_yaw_off - grp.yaw_offset_deg;
            rotate_group_yaw(grp, delta);
        }
    }
}

/// Rotate a group's local Front direction by `delta_deg` (reflecting across `mirror_parity`).
pub fn rotate_group_yaw(grp: &mut DetectedFixtureGroup, delta_deg: f32) {
    grp.yaw_offset_deg = wrap_deg_180(grp.yaw_offset_deg + delta_deg);
    for fx in &mut grp.fixtures {
        fx.yaw_deg = wrap_deg_180(fx.yaw_deg + delta_deg * fx.mirror_parity);
    }
}

/// Compute world `yaw_deg` (`0° = +Y`, CCW positive) by transforming the block's local
/// `+Y` front vector through its 2D `(scale_sign, ins_rot_deg)` and `ul` underlay transform.
pub fn compute_insert_yaw_deg(
    scale_sign: [f32; 2],
    ins_rot_deg: f32,
    local_offset_deg: f32,
    ul: &PlanUnderlay,
) -> f32 {
    let off = local_offset_deg.to_radians();
    let lx = -off.sin() * scale_sign[0];
    let ly = off.cos() * scale_sign[1];
    let r = ins_rot_deg.to_radians();
    let (sr, cr) = r.sin_cos();
    let dx = lx * cr - ly * sr;
    let dy = lx * sr + ly * cr;
    let w0 = dxf_point_to_world([0.0, 0.0], ul);
    let w1 = dxf_point_to_world([dx, dy], ul);
    let wx = w1[0] - w0[0];
    let wy = w1[1] - w0[1];
    wrap_deg_180((-wx).atan2(wy).to_degrees())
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
        if !include_all_layers
            && (is_ignored_layer(&ins.layer) || is_non_fixture_block(&ins.block_name))
        {
            continue;
        }
        let max_dim_m = ins.size_native[0].max(ins.size_native[1]) * scale;
        if !(0.09..=1.8).contains(&max_dim_m) {
            continue;
        }

        let mut meta = extract_fixture_meta(ins);
        let world_xy = dxf_point_to_world(ins.pos_native, top_ul);
        enrich_meta_from_nearby_texts(&mut meta, world_xy, top_ul, dxf, 0.85);

        let (group_key, display_name) = if !meta.type_name.is_empty() {
            (
                format!("name:{}", canonical_name_key(&meta.type_name)),
                meta.type_name.clone(),
            )
        } else if !is_anonymous_block(&ins.block_name) {
            (
                format!("name:{}", canonical_name_key(&ins.block_name)),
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

        let ul_flip_sign = if top_ul.flip_x { -1.0 } else { 1.0 };
        let mirror_parity = if ins.scale_sign[0] * ins.scale_sign[1] * ul_flip_sign < 0.0 {
            -1.0
        } else {
            1.0
        };
        let yaw_deg = if is_anonymous_block(&ins.block_name)
            && ins.rotation_deg.abs() <= 0.1
            && ins.principal_axis_deg.abs() > 0.1
        {
            wrap_deg_180(ins.principal_axis_deg * ul_flip_sign + top_ul.rotation_deg)
        } else {
            compute_insert_yaw_deg(
                ins.scale_sign,
                ins.rotation_deg,
                ins.native_front_deg,
                top_ul,
            )
        };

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
            mirror_parity,
            meta,
            preview_segments: ins.preview_segments.clone(),
        });
    }
    out
}

/// Parse an altitude / trim height expression from CAD `TEXT`/`MTEXT`, e.g.
/// `"h= 6.50m"`, `"h=3m50"`, `"OK +7,25m"`, `"Trim 22'"`, `"EL. 24'-6\""`, `"22ft"`.
/// Returns `Some(z_m)` when the parsed value is within `[1.5, 25.0]` meters.
pub fn parse_elevation_text(text: &str) -> Option<f32> {
    let low = text.to_ascii_lowercase();
    let bytes = low.as_bytes();

    // 1. Imperial feet/inches patterns: `24'-6"`, `24' 6"`, `24'`, `22ft`, `18.5ft`
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphabetic()) {
            let f_start = i;
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                j += 1;
            }
            if j > f_start && j < bytes.len() {
                if bytes[j] == b'\'' {
                    if let Ok(feet) = low[f_start..j].parse::<f32>() {
                        let mut k = j + 1;
                        while k < bytes.len() && matches!(bytes[k], b' ' | b'-') {
                            k += 1;
                        }
                        let mut inches = 0.0f32;
                        if k < bytes.len() && bytes[k].is_ascii_digit() {
                            let in_start = k;
                            while k < bytes.len() && (bytes[k].is_ascii_digit() || bytes[k] == b'.')
                            {
                                k += 1;
                            }
                            if let Ok(parsed_in) = low[in_start..k].parse::<f32>() {
                                inches = parsed_in;
                            }
                        }
                        let meters = (feet + inches / 12.0) * 0.3048;
                        if (1.5..=25.0).contains(&meters) {
                            return Some((meters * 100.0).round() / 100.0);
                        }
                    }
                } else if bytes[j..].starts_with(b"ft") {
                    if let Ok(feet) = low[f_start..j].parse::<f32>() {
                        let meters = feet * 0.3048;
                        if (1.5..=25.0).contains(&meters) {
                            return Some((meters * 100.0).round() / 100.0);
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // 2. Metric patterns with international prefixes (`h=`, `z=`, `+`, `trim`, `el`, `ok`, `uk`, `alt`)
    let mut i = 0usize;
    while i < bytes.len() {
        let mut after_prefix: Option<usize> = None;
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if prev_ok {
            for kw in [b"trim".as_slice(), b"alt", b"el", b"ok", b"uk"] {
                if bytes[i..].starts_with(kw) {
                    let next = i + kw.len();
                    if next < bytes.len()
                        && matches!(bytes[next], b' ' | b'.' | b':' | b'=' | b'+' | b'0'..=b'9')
                    {
                        after_prefix = Some(next);
                        break;
                    }
                }
            }
            if after_prefix.is_none() {
                match bytes[i] {
                    b'h' | b'z' => {
                        let mut j = i + 1;
                        while j < bytes.len() && bytes[j] == b' ' {
                            j += 1;
                        }
                        if j < bytes.len() && matches!(bytes[j], b'=' | b':' | b'0'..=b'9') {
                            after_prefix = Some(j);
                        }
                    }
                    b'+' => after_prefix = Some(i + 1),
                    _ => {}
                }
            }
        }
        let Some(mut j) = after_prefix else {
            i += 1;
            continue;
        };
        while j < bytes.len() && matches!(bytes[j], b' ' | b'=' | b':' | b'.' | b'+') {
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
    let low = fold_unicode_lower(s);
    dwg_rules()
        .rigging_keywords
        .iter()
        .any(|kw| low.contains(&fold_unicode_lower(kw)))
}

fn extract_section_tilt(ins: &DxfBlockInstance, ul: &PlanUnderlay) -> Option<f32> {
    let (nx, ny) = if ins.rotation_deg.abs() <= 1.0 && ins.native_front_deg.abs() <= 1.0 {
        let a = wrap_deg_180(ins.principal_axis_deg);
        if a.abs() <= 2.0 || (a.abs() - 90.0).abs() <= 2.0 || (a.abs() - 180.0).abs() <= 2.0 {
            (0.0f32, 1.0f32)
        } else {
            let rad = a.to_radians();
            (-rad.sin(), rad.cos())
        }
    } else {
        let nf = ins.native_front_deg.to_radians();
        let dx_loc = -nf.sin() * ins.scale_sign[0];
        let dy_loc = nf.cos() * ins.scale_sign[1];
        let (sr, cr) = ins.rotation_deg.to_radians().sin_cos();
        (dx_loc * cr - dy_loc * sr, dx_loc * sr + dy_loc * cr)
    };
    let w0 = dxf_point_to_world([0.0, 0.0], ul);
    let w1 = dxf_point_to_world([nx, ny], ul);
    let dir_h = w1[0] - w0[0];
    let dir_z = w1[1] - w0[1];
    let tilt_deg = dir_h.abs().atan2(dir_z.abs()).to_degrees();
    if tilt_deg < 1.0 {
        None
    } else {
        Some(tilt_deg.clamp(0.0, 75.0))
    }
}

type SectionPipesResult = (Vec<(f32, f32)>, Vec<(f32, f32, f32)>);
type AllSectionPipes = (Vec<(f32, f32)>, Vec<(f32, f32)>, Vec<(f32, f32, f32)>);

fn collect_section_pipes_for_underlay(
    ul: &PlanUnderlay,
    dxf: &LoadedDxfPlan,
) -> SectionPipesResult {
    let mut pts = Vec::new();
    let mut front_bars = Vec::new();
    if !matches!(ul.plane, UnderlayPlane::Side | UnderlayPlane::Front) {
        return (pts, front_bars);
    }
    let scale = 0.5 * (ul.scale_x.abs() + ul.scale_y.abs()).max(1e-6);

    // 1. End-on pipe circles (3..14 cm diameter), including circles inside blocks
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
        pts.push((w[0], w[1]));
    }

    // 2. Rigging / truss / pipe blocks in section (use geometric center for dynamic blocks)
    for ins in &dxf.inserts {
        if ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
            continue;
        }
        if !point_allowed(ins.geom_center_native, ul.crop, &ul.exclude_crops) {
            continue;
        }
        let has_num = ins.attributes.contains_key("NUMERO") || ins.attributes.contains_key("N°");
        if !has_num && !is_rigging_keyword(&ins.block_name) && !is_rigging_keyword(&ins.layer) {
            continue;
        }
        let w = dxf_point_to_world(ins.geom_center_native, ul);
        if !(1.5..=25.0).contains(&w[1]) {
            continue;
        }
        pts.push((w[0], w[1]));
    }

    // 3. Elevation text labels ("h= 6.50m", etc.); skip margin labels already matching an anchor Z
    let anchor_zs: Vec<f32> = pts.iter().map(|(_, z)| *z).collect();
    for txt in &dxf.texts {
        if ul.hidden_dxf_layers.iter().any(|h| h == &txt.layer) {
            continue;
        }
        if !point_allowed(txt.pos_native, ul.crop, &ul.exclude_crops) {
            continue;
        }
        if let Some(parsed_z) = parse_elevation_text(&txt.text) {
            let w = dxf_point_to_world(txt.pos_native, ul);
            let near_existing = anchor_zs.iter().any(|az| (*az - parsed_z).abs() <= 0.35);
            if !near_existing || pts.iter().any(|(py, _)| (*py - w[0]).abs() <= 1.0) {
                pts.push((w[0], parsed_z));
            }
        }
    }

    // 4. In Front (X/Z) views, detect long horizontal pipe bars (>= 2.0 m)
    if ul.plane == UnderlayPlane::Front {
        for layer in &dxf.layers {
            if ul.hidden_dxf_layers.iter().any(|h| h == &layer.name)
                || is_ignored_layer(&layer.name)
            {
                continue;
            }
            for &(a, b) in &layer.segments {
                if !point_allowed(a, ul.crop, &ul.exclude_crops)
                    || !point_allowed(b, ul.crop, &ul.exclude_crops)
                {
                    continue;
                }
                let wa = dxf_point_to_world(a, ul);
                let wb = dxf_point_to_world(b, ul);
                if (wa[1] - wb[1]).abs() <= 0.08 && (wb[0] - wa[0]).abs() >= 2.0 {
                    let z = 0.5 * (wa[1] + wb[1]);
                    if (1.5..=25.0).contains(&z) {
                        front_bars.push((wa[0].min(wb[0]), wa[0].max(wb[0]), z));
                    }
                }
            }
        }
    }

    (pts, front_bars)
}

fn collect_section_pipe_heights(patch: &Patch, rt: &UnderlayRuntime) -> AllSectionPipes {
    let mut side_yz = Vec::new();
    let mut front_xz = Vec::new();
    let mut front_bars = Vec::new();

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
        let (pts, bars) = collect_section_pipes_for_underlay(ul, dxf);
        match ul.plane {
            UnderlayPlane::Side => side_yz.extend(pts),
            UnderlayPlane::Front => {
                front_xz.extend(pts);
                front_bars.extend(bars);
            }
            UnderlayPlane::Top => {}
        }
    }

    (side_yz, front_xz, front_bars)
}

fn collect_section_candidates_for_underlay(
    ul: &PlanUnderlay,
    dxf: &LoadedDxfPlan,
) -> Vec<SectionCandidate> {
    let mut cands = Vec::new();
    if !matches!(ul.plane, UnderlayPlane::Side | UnderlayPlane::Front) {
        return cands;
    }
    let scale = 0.5 * (ul.scale_x.abs() + ul.scale_y.abs()).max(1e-6);
    for ins in &dxf.inserts {
        if ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
            continue;
        }
        if !point_allowed(ins.geom_center_native, ul.crop, &ul.exclude_crops) {
            continue;
        }
        if is_ignored_layer(&ins.layer) || is_non_fixture_block(&ins.block_name) {
            continue;
        }
        let max_dim_m = ins.size_native[0].max(ins.size_native[1]) * scale;
        if !(0.08..=2.0).contains(&max_dim_m) {
            continue;
        }
        let w = dxf_point_to_world(ins.geom_center_native, ul);
        cands.push(SectionCandidate {
            shared_coord: w[0],
            z: w[1],
            layer: ins.layer.clone(),
            meta: extract_fixture_meta(ins),
            tilt_deg: extract_section_tilt(ins, ul),
        });
    }
    cands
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
        let cands = collect_section_candidates_for_underlay(ul, dxf);
        match ul.plane {
            UnderlayPlane::Side => side_cands.extend(cands),
            UnderlayPlane::Front => front_cands.extend(cands),
            UnderlayPlane::Top => {}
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
    if tl
        .split(['_', '-', ' '])
        .any(|w| w.len() >= 3 && sl.contains(w))
    {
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
    let (side_pipes, front_pipes, front_bars) = collect_section_pipe_heights(patch, rt);
    let user_mappings = UserCatalogMappings::load_default();
    reconstruct_3d_with_sections_with_mappings(
        top_candidates,
        &side_cands,
        &front_cands,
        &side_pipes,
        &front_pipes,
        &front_bars,
        &patch.pipes,
        &patch.catalog,
        tol_m,
        default_z,
        &user_mappings,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn reconstruct_3d_with_sections(
    top_candidates: Vec<TopCandidate>,
    side_cands: &[SectionCandidate],
    front_cands: &[SectionCandidate],
    side_pipe_yz: &[(f32, f32)],
    front_pipe_xz: &[(f32, f32)],
    front_bars: &[(f32, f32, f32)],
    pipes: &[LightingPipe],
    catalog: &[CatalogEntry],
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedFixtureGroup> {
    reconstruct_3d_with_sections_with_mappings(
        top_candidates,
        side_cands,
        front_cands,
        side_pipe_yz,
        front_pipe_xz,
        front_bars,
        pipes,
        catalog,
        tol_m,
        default_z,
        &UserCatalogMappings::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn reconstruct_3d_with_sections_with_mappings(
    top_candidates: Vec<TopCandidate>,
    side_cands: &[SectionCandidate],
    front_cands: &[SectionCandidate],
    side_pipe_yz: &[(f32, f32)],
    front_pipe_xz: &[(f32, f32)],
    front_bars: &[(f32, f32, f32)],
    pipes: &[LightingPipe],
    catalog: &[CatalogEntry],
    tol_m: f32,
    default_z: f32,
    user_mappings: &UserCatalogMappings,
) -> Vec<DetectedFixtureGroup> {
    let mut flat_items: Vec<(TopCandidate, DetectedFixture3D)> =
        Vec::with_capacity(top_candidates.len());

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
                    if front_cands.iter().any(|fc| {
                        (x - fc.shared_coord).abs() <= tol_m && (fc.z - sc.z).abs() <= 0.25
                    }) {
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
                clusters.sort_by(|a, b| {
                    b.1.cmp(&a.1)
                        .then_with(|| (b.0 >= 2.0).cmp(&(a.0 >= 2.0)))
                        .then_with(|| a.0.total_cmp(&b.0))
                });
                let best_score = clusters[0].1;
                let alts: Vec<f32> = clusters
                    .iter()
                    .map(|(cz, _, _)| (*cz * 100.0).round() / 100.0)
                    .collect();
                let tied = clusters.iter().filter(|(_, s, _)| *s == best_score).count();
                if let Some(t) = clusters[0].2 {
                    pitch_deg = t;
                }
                if alts.len() == 1 || tied == 1 && best_score > clusters.get(1).map_or(0, |c| c.1) {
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
                (
                    (*pz * 100.0).round() / 100.0,
                    ZSource::SectionPipe,
                    vec![(*pz * 100.0).round() / 100.0],
                )
            } else if let Some((_, _, bz)) = front_bars
                .iter()
                .filter(|(x0, x1, _)| x >= *x0 - tol_m && x <= *x1 + tol_m)
                .min_by(|a, b| (a.2 - default_z).abs().total_cmp(&(b.2 - default_z).abs()))
            {
                let z_r = (*bz * 100.0).round() / 100.0;
                (z_r, ZSource::SectionPipe, vec![z_r])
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
            mirror_parity: top.mirror_parity,
            pitch_deg,
            circuit: top.meta.circuit.clone(),
            gel: top.meta.gel.clone(),
            dmx_address: top.meta.dmx_address.clone(),
            z_source,
            z_alternatives,
            selected_z_idx: 0,
        };
        flat_items.push((top, f3d));
    }

    // Row/pipe Z propagation: fixtures aligned on the same Y row share the median section Z
    // when at least half of the row matched the section.
    let mut row_indices: Vec<usize> = flat_items
        .iter()
        .enumerate()
        .filter(|(_, (_, f))| f.z_source != ZSource::Floor)
        .map(|(i, _)| i)
        .collect();
    row_indices.sort_by(|&a, &b| flat_items[a].1.pos[1].total_cmp(&flat_items[b].1.pos[1]));
    let mut r_start = 0usize;
    while r_start < row_indices.len() {
        let base_y = flat_items[row_indices[r_start]].1.pos[1];
        let mut r_end = r_start + 1;
        while r_end < row_indices.len()
            && (flat_items[row_indices[r_end]].1.pos[1] - base_y).abs() <= 0.25
        {
            r_end += 1;
        }
        let slice = &row_indices[r_start..r_end];
        if slice.len() >= 2 {
            let mut matched_zs: Vec<f32> = slice
                .iter()
                .filter_map(|&idx| {
                    let f = &flat_items[idx].1;
                    matches!(f.z_source, ZSource::SectionExact | ZSource::SectionPipe)
                        .then_some(f.pos[2])
                })
                .collect();
            if matched_zs.len() * 2 >= slice.len() && matched_zs.len() < slice.len() {
                matched_zs.sort_by(|a, b| a.total_cmp(b));
                let med_z = matched_zs[matched_zs.len() / 2];
                for &idx in slice {
                    let f = &mut flat_items[idx].1;
                    if f.z_source == ZSource::DefaultZ {
                        f.pos[2] = med_z;
                        f.z_source = ZSource::SectionPipe;
                        f.z_alternatives = vec![med_z];
                    }
                }
            }
            let mut row_tilts: Vec<f32> = slice
                .iter()
                .filter_map(|&idx| {
                    let p = flat_items[idx].1.pitch_deg;
                    (p.abs() > 1.0).then_some(p)
                })
                .collect();
            if !row_tilts.is_empty() && row_tilts.len() < slice.len() {
                row_tilts.sort_by(|a, b| a.total_cmp(b));
                let med_tilt = row_tilts[row_tilts.len() / 2];
                for &idx in slice {
                    let f = &mut flat_items[idx].1;
                    if f.pitch_deg.abs() <= 1.0 {
                        f.pitch_deg = med_tilt;
                    }
                }
            }
        }
        r_start = r_end;
    }

    let mut by_base_key: BTreeMap<String, Vec<(TopCandidate, DetectedFixture3D)>> = BTreeMap::new();
    for (top, f3d) in flat_items {
        by_base_key
            .entry(top.group_key.clone())
            .or_default()
            .push((top, f3d));
    }

    let mut out: Vec<DetectedFixtureGroup> = Vec::new();
    for (_base_key, mut items) in by_base_key {
        items.sort_by(|(a, _), (b, _)| {
            let am = a.size_m[0].max(a.size_m[1]);
            let bm = b.size_m[0].max(b.size_m[1]);
            am.total_cmp(&bm)
        });

        let mut clusters: Vec<Vec<(TopCandidate, DetectedFixture3D)>> = Vec::new();
        for item in items {
            let major = item.0.size_m[0].max(item.0.size_m[1]).max(0.01);
            let same_cluster = clusters.last().is_some_and(|cl| {
                let sum: f32 = cl.iter().map(|(t, _)| t.size_m[0].max(t.size_m[1])).sum();
                let mean = (sum / cl.len() as f32).max(0.01);
                major / mean <= 1.18
            });
            if same_cluster {
                if let Some(last) = clusters.last_mut() {
                    last.push(item);
                }
            } else {
                clusters.push(vec![item]);
            }
        }

        let count = clusters.len();
        let cluster_mean_major = |cl: &[(TopCandidate, DetectedFixture3D)]| -> f32 {
            let sum: f32 = cl.iter().map(|(t, _)| t.size_m[0].max(t.size_m[1])).sum();
            (sum / cl.len().max(1) as f32).max(0.01)
        };
        let min_major_m = clusters.first().map_or(0.3, |c| cluster_mean_major(c));
        let max_major_m = clusters.last().map_or(0.3, |c| cluster_mean_major(c));
        let size_split = count > 1;

        for (c_idx, cl) in clusters.into_iter().enumerate() {
            let n = cl.len() as f32;
            let avg_w = cl.iter().map(|(t, _)| t.size_m[0]).sum::<f32>() / n;
            let avg_h = cl.iter().map(|(t, _)| t.size_m[1]).sum::<f32>() / n;
            let avg_size_m = [avg_w, avg_h];
            let first_top = &cl[0].0;
            let shape = ShapeSignature::from_group(avg_size_m, &first_top.preview_segments);
            let rank = SizeClusterRank {
                index: c_idx,
                count,
                min_major_m,
                max_major_m,
            };
            let (catalog_idx, match_confidence, saved_yaw_offset) = best_catalog_match_with_offset(
                &CatalogMatchQuery {
                    display_name: &first_top.display_name,
                    block_name: &first_top.block_name,
                    layer: &first_top.layer,
                    sample_attrs: &first_top.sample_attrs,
                    shape: Some(&shape),
                    size_rank: Some(rank),
                },
                Some(user_mappings),
                catalog,
            );
            let display_name = if size_split && !first_top.display_name.contains(" cm)") {
                let maj_cm = (avg_w.max(avg_h) * 100.0).round() as i32;
                let min_cm = (avg_w.min(avg_h) * 100.0).round() as i32;
                format!("{} ({maj_cm}×{min_cm} cm)", first_top.display_name)
            } else {
                first_top.display_name.clone()
            };
            let block_name = first_top.block_name.clone();
            let layer = first_top.layer.clone();
            let sample_attrs = first_top.sample_attrs.clone();
            let preview_segments = first_top.preview_segments.clone();
            let mut fixtures: Vec<DetectedFixture3D> = cl.into_iter().map(|(_, f)| f).collect();
            let yaw_offset_deg = if match_confidence == MatchConfidence::UserSaved {
                for fx in &mut fixtures {
                    fx.yaw_deg = wrap_deg_180(fx.yaw_deg + saved_yaw_offset * fx.mirror_parity);
                }
                saved_yaw_offset
            } else {
                0.0
            };
            out.push(DetectedFixtureGroup {
                display_name,
                block_name,
                layer,
                size_m: avg_size_m,
                sample_attrs,
                preview_segments,
                enabled: true,
                catalog_idx,
                match_confidence,
                size_split,
                yaw_offset_deg,
                fixtures,
            });
        }
    }
    out.sort_by(|a, b| {
        let a_fb = a.match_confidence == MatchConfidence::Fallback;
        let b_fb = b.match_confidence == MatchConfidence::Fallback;
        b_fb.cmp(&a_fb)
            .then_with(|| b.fixtures.len().cmp(&a.fixtures.len()))
            .then_with(|| a.display_name.cmp(&b.display_name))
    });
    out
}

/// Discover 3D lighting pipes by crossing `Top` rigging lines/blocks with `Side` section heights.
pub fn discover_pipes_3d(
    patch: &Patch,
    rt: &UnderlayRuntime,
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedPipe3D> {
    let (side_pipes, _, _) = collect_section_pipe_heights(patch, rt);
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
            if ul.hidden_dxf_layers.iter().any(|h| h == &grp.name) || !is_rigging_keyword(&grp.name)
            {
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
            if num.is_none()
                && !is_rigging_keyword(&ins.block_name)
                && !is_rigging_keyword(&ins.layer)
            {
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
        let name = name_opt.map_or_else(|| format!("LX {}", idx + 1), |n| format!("LX {n}"));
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

/// Classify drapery kind from block/layer text, falling back to chord/position geometry.
fn classify_drapery_kind(text: &str, chord_m: f32, mid_x: f32) -> Option<viz_core::DraperyKind> {
    let low = fold_unicode_lower(text);
    let dk = &dwg_rules().drapery_keywords;
    let matches_any = |list: &[String]| list.iter().any(|kw| low.contains(&fold_unicode_lower(kw)));
    if matches_any(&dk.cyc) {
        return Some(viz_core::DraperyKind::Cyc);
    }
    if matches_any(&dk.scrim) {
        return Some(viz_core::DraperyKind::Scrim);
    }
    if matches_any(&dk.border) {
        return Some(viz_core::DraperyKind::Border);
    }
    if matches_any(&dk.leg) {
        return Some(viz_core::DraperyKind::Leg);
    }
    if matches_any(&dk.curtain) {
        return Some(viz_core::DraperyKind::Curtain);
    }
    if matches_any(&dk.layer_keywords) {
        if chord_m <= 4.5 && mid_x.abs() >= 1.5 {
            return Some(viz_core::DraperyKind::Leg);
        }
        return Some(viz_core::DraperyKind::Curtain);
    }
    None
}

/// Extract principal axis endpoints and total path length for a component of world 2D segments.
fn component_chord_and_len(segs: &[Seg2D]) -> Option<([f32; 2], [f32; 2], f32, f32)> {
    if segs.is_empty() {
        return None;
    }
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let mut total_len = 0.0f64;
    let n = (segs.len() * 2) as f64;
    for &(a, b) in segs {
        sum_x += a[0] as f64 + b[0] as f64;
        sum_y += a[1] as f64 + b[1] as f64;
        total_len += ((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64);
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
    for &(a, b) in segs {
        for p in [a, b] {
            let u = (p[0] as f64 - mx) * c + (p[1] as f64 - my) * s;
            u_min = u_min.min(u);
            u_max = u_max.max(u);
        }
    }
    let chord = (u_max - u_min) as f32;
    let p1 = [(mx + u_min * c) as f32, (my + u_min * s) as f32];
    let p2 = [(mx + u_max * c) as f32, (my + u_max * s) as f32];
    Some((p1, p2, chord, total_len as f32))
}

/// Discover draperies from a single `Top` CAD underlay given pre-collected `Side` section heights.
pub fn discover_draperies_from_top_dxf(
    ul: &PlanUnderlay,
    dxf: &LoadedDxfPlan,
    side_pipes: &[(f32, f32)],
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedDrapery3D> {
    let scale = 0.5 * (ul.scale_x.abs() + ul.scale_y.abs()).max(1e-6);
    let mut out: Vec<DetectedDrapery3D> = Vec::new();
    let mut counts: [usize; 5] = [0; 5];
    let kind_idx = |k: viz_core::DraperyKind| match k {
        viz_core::DraperyKind::Curtain => 0,
        viz_core::DraperyKind::Leg => 1,
        viz_core::DraperyKind::Border => 2,
        viz_core::DraperyKind::Cyc => 3,
        viz_core::DraperyKind::Scrim => 4,
    };

    let mut push_drapery =
        |kind: viz_core::DraperyKind, p1: [f32; 2], p2: [f32; 2], pleated: bool| {
            let chord = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
            if !(0.6..=25.0).contains(&chord) {
                return;
            }
            let mx = 0.5 * (p1[0] + p2[0]);
            let my = 0.5 * (p1[1] + p2[1]);
            if out.iter().any(|d| {
                let dmx = 0.5 * (d.x1 + d.x2);
                let dmy = 0.5 * (d.y1 + d.y2);
                let dlen = (d.x2 - d.x1).hypot(d.y2 - d.y1);
                (dmx - mx).hypot(dmy - my) <= 0.25 && (dlen - chord).abs() <= 0.25
            }) {
                return;
            }
            let (z_top, z_from_section) = if let Some((_, pz)) = side_pipes
                .iter()
                .filter(|(py, _)| (my - *py).abs() <= tol_m)
                .min_by(|a, b| (my - a.0).abs().total_cmp(&(my - b.0).abs()))
            {
                (((*pz * 100.0).round() / 100.0).max(1.0), true)
            } else {
                (default_z.max(1.0), false)
            };
            let height = if kind == viz_core::DraperyKind::Border {
                1.5
            } else {
                z_top
            };
            let ki = kind_idx(kind);
            counts[ki] += 1;
            out.push(DetectedDrapery3D {
                name: format!("{} {}", kind.label(), counts[ki]),
                kind,
                x1: p1[0],
                y1: p1[1],
                x2: p2[0],
                y2: p2[1],
                z_top,
                height,
                pleated,
                z_from_section,
                enabled: true,
            });
        };

    // Source A: INSERT blocks whose block_name or layer identifies a drapery
    for ins in &dxf.inserts {
        if ul.hidden_dxf_layers.iter().any(|h| h == &ins.layer) {
            continue;
        }
        if !point_allowed(ins.pos_native, ul.crop, &ul.exclude_crops) {
            continue;
        }
        let major_m = ins.size_native[0].max(ins.size_native[1]) * scale;
        if !(0.6..=25.0).contains(&major_m) {
            continue;
        }
        let w = dxf_point_to_world(ins.pos_native, ul);
        let hint = format!("{} {}", ins.block_name, ins.layer);
        let Some(kind) = classify_drapery_kind(&hint, major_m, w[0]) else {
            continue;
        };
        let ang = (ins.principal_axis_deg + ul.rotation_deg).to_radians();
        let half = 0.5 * major_m;
        let dx = half * ang.cos();
        let dy = half * ang.sin();
        let pleated = !matches!(
            kind,
            viz_core::DraperyKind::Cyc | viz_core::DraperyKind::Scrim
        );
        push_drapery(
            kind,
            [w[0] - dx, w[1] - dy],
            [w[0] + dx, w[1] + dy],
            pleated,
        );
    }

    // Source B: connected segment components on drapery layers
    let dk = &dwg_rules().drapery_keywords;
    for grp in &dxf.layers {
        if ul.hidden_dxf_layers.iter().any(|h| h == &grp.name) {
            continue;
        }
        let low_layer = fold_unicode_lower(&grp.name);
        if !dk
            .layer_keywords
            .iter()
            .any(|kw| low_layer.contains(&fold_unicode_lower(kw)))
        {
            continue;
        }
        let mut world_segs: Vec<Seg2D> = Vec::new();
        for &(a, b) in &grp.segments {
            if !point_allowed(a, ul.crop, &ul.exclude_crops)
                && !point_allowed(b, ul.crop, &ul.exclude_crops)
            {
                continue;
            }
            let wa = dxf_point_to_world(a, ul);
            let wb = dxf_point_to_world(b, ul);
            if (wb[0] - wa[0]).hypot(wb[1] - wa[1]) > 1e-3 {
                world_segs.push((wa, wb));
            }
        }
        if world_segs.is_empty() {
            continue;
        }
        // Connected components by endpoint proximity (<= 0.18 m)
        let n = world_segs.len();
        let mut visited = vec![false; n];
        for start in 0..n {
            if visited[start] {
                continue;
            }
            visited[start] = true;
            let mut stack = vec![start];
            let mut comp = Vec::new();
            while let Some(idx) = stack.pop() {
                let s = world_segs[idx];
                comp.push(s);
                for j in 0..n {
                    if visited[j] {
                        continue;
                    }
                    let o = world_segs[j];
                    let near = (s.0[0] - o.0[0]).hypot(s.0[1] - o.0[1]) <= 0.18
                        || (s.0[0] - o.1[0]).hypot(s.0[1] - o.1[1]) <= 0.18
                        || (s.1[0] - o.0[0]).hypot(s.1[1] - o.0[1]) <= 0.18
                        || (s.1[0] - o.1[0]).hypot(s.1[1] - o.1[1]) <= 0.18;
                    if near {
                        visited[j] = true;
                        stack.push(j);
                    }
                }
            }
            let Some((p1, p2, chord, total_len)) = component_chord_and_len(&comp) else {
                continue;
            };
            if !(0.8..=25.0).contains(&chord) {
                continue;
            }
            let mx = 0.5 * (p1[0] + p2[0]);
            let Some(kind) = classify_drapery_kind(&grp.name, chord, mx) else {
                continue;
            };
            let wavy = (total_len / chord.max(0.01)) > 1.15;
            let pleated = !matches!(
                kind,
                viz_core::DraperyKind::Cyc | viz_core::DraperyKind::Scrim
            ) || wavy;
            push_drapery(kind, p1, p2, pleated);
        }
    }

    out
}

/// Discover 3D draperies across all visible `Top` CAD underlays, using `Side` section heights.
pub fn discover_draperies_3d(
    patch: &Patch,
    rt: &UnderlayRuntime,
    tol_m: f32,
    default_z: f32,
) -> Vec<DetectedDrapery3D> {
    let (side_pipes, _, _) = collect_section_pipe_heights(patch, rt);
    let mut out = Vec::new();
    for ul in &patch.underlays {
        if !ul.visible || ul.plane != UnderlayPlane::Top || !is_cad_vector_path(&ul.path) {
            continue;
        }
        if let Some(dxf) = rt.dxf_plan_for(&ul.path) {
            out.extend(discover_draperies_from_top_dxf(
                ul,
                dxf,
                &side_pipes,
                tol_m,
                default_z,
            ));
        }
    }
    out
}

/// Discover fixtures across all visible `Top` vector underlays, reconstruct 3D `(X, Y, Z)` from
/// visible `Side`/`Front` sections, and discover `Top` pipes & draperies.
pub fn discover_all_top_and_reconstruct(
    patch: &Patch,
    rt: &UnderlayRuntime,
    tol_m: f32,
    default_z: f32,
    include_all_layers: bool,
) -> (
    Vec<DetectedFixtureGroup>,
    Vec<DetectedPipe3D>,
    Vec<DetectedDrapery3D>,
    String,
) {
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
    let draperies = discover_draperies_3d(patch, rt, tol_m, default_z);
    let summary = if sec_names.is_empty() {
        format!(
            "Top: {} · No Side/Front section loaded",
            top_names.join(", ")
        )
    } else {
        format!(
            "Top: {} · 3D Z ref: {}",
            top_names.join(", "),
            sec_names.join(", ")
        )
    };
    (groups, pipes, draperies, summary)
}

/// Evaluate how well a `Side` or `Front` section underlay aligns with `Top` fixtures,
/// testing `(Side | Front) × (flip_x: false | true)` to suggest automatic orientation fixes.
pub fn analyze_section_alignment(
    patch: &Patch,
    rt: &UnderlayRuntime,
    sec_ul: &PlanUnderlay,
    tol_m: f32,
    include_all_layers: bool,
) -> SectionAlignmentReport {
    let mut top_cands = Vec::new();
    for ul in &patch.underlays {
        if ul.visible && ul.plane == UnderlayPlane::Top && is_cad_vector_path(&ul.path) {
            if let Some(dxf) = rt.dxf_plan_for(&ul.path) {
                top_cands.extend(
                    discover_top_inserts(ul, dxf, include_all_layers)
                        .into_iter()
                        .filter(|c| !c.meta.is_floor),
                );
            }
        }
    }
    let total_top = top_cands.len();
    let Some(sec_dxf) = rt.dxf_plan_for(&sec_ul.path) else {
        return SectionAlignmentReport {
            total_top,
            ..Default::default()
        };
    };

    let eval_ul = |test_ul: &PlanUnderlay| -> (usize, Vec<([f32; 2], bool)>) {
        let cands = collect_section_candidates_for_underlay(test_ul, sec_dxf);
        let (pipes, bars) = collect_section_pipes_for_underlay(test_ul, sec_dxf);
        let mut matched = 0usize;
        for tc in &top_cands {
            let coord = match test_ul.plane {
                UnderlayPlane::Side => tc.world_xy[1],
                UnderlayPlane::Front => tc.world_xy[0],
                UnderlayPlane::Top => continue,
            };
            let hit = cands
                .iter()
                .any(|sc| (coord - sc.shared_coord).abs() <= tol_m)
                || pipes.iter().any(|(pc, _)| (coord - *pc).abs() <= tol_m)
                || (test_ul.plane == UnderlayPlane::Front
                    && bars
                        .iter()
                        .any(|(x0, x1, _)| coord >= *x0 - tol_m && coord <= *x1 + tol_m));
            if hit {
                matched += 1;
            }
        }
        let mut anchors: Vec<([f32; 2], bool)> = cands
            .iter()
            .map(|c| ([c.shared_coord, c.z], true))
            .collect();
        for (pc, pz) in pipes {
            anchors.push(([pc, pz], false));
        }
        (matched, anchors)
    };

    let (matched_count, section_anchors) = eval_ul(sec_ul);
    let section_anchor_count = section_anchors.len();
    let top_coords: Vec<f32> = top_cands
        .iter()
        .map(|tc| match sec_ul.plane {
            UnderlayPlane::Front => tc.world_xy[0],
            UnderlayPlane::Side | UnderlayPlane::Top => tc.world_xy[1],
        })
        .collect();

    let mut best_alt: Option<(UnderlayPlane, bool, usize)> = None;
    for plane in [UnderlayPlane::Side, UnderlayPlane::Front] {
        for flip_x in [false, true] {
            if plane == sec_ul.plane && flip_x == sec_ul.flip_x {
                continue;
            }
            let mut test_ul = sec_ul.clone();
            test_ul.plane = plane;
            test_ul.flip_x = flip_x;
            let (alt_matched, _) = eval_ul(&test_ul);
            if best_alt.is_none_or(|(_, _, prev)| alt_matched > prev) {
                best_alt = Some((plane, flip_x, alt_matched));
            }
        }
    }
    let best_suggestion = best_alt.filter(|&(_, _, alt_matched)| {
        alt_matched >= matched_count + 2 && alt_matched * 4 >= matched_count * 5
    });

    SectionAlignmentReport {
        total_top,
        matched_count,
        section_anchor_count,
        best_suggestion,
        section_anchors,
        top_coords,
    }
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
                [
                    ((a[0] as f64 - mx) / half) as f32,
                    ((a[1] as f64 - my) / half) as f32,
                ],
                [
                    ((b[0] as f64 - mx) / half) as f32,
                    ((b[1] as f64 - my) / half) as f32,
                ],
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
        let yaw_deg = wrap_deg_180(pca_deg - 90.0 + top_ul.rotation_deg);
        out.push(TopCandidate {
            group_key: "shape:example".to_string(),
            display_name: "Matched Shape".to_string(),
            block_name: String::new(),
            layer,
            size_m: [desc.obb_major * scale, desc.obb_minor * scale],
            sample_attrs: Vec::new(),
            world_xy,
            yaw_deg,
            mirror_parity: if top_ul.flip_x { -1.0 } else { 1.0 },
            meta: FixtureMeta::default(),
            preview_segments: ex_preview.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dxf_loader::{DxfLayerGroup, DxfSpatialGrid};
    use std::sync::Arc;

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
            geom_center_native: pos,
            rotation_deg: rot_deg,
            scale_sign: [1.0, 1.0],
            native_front_deg: 0.0,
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
                make_ins(
                    "*U218",
                    "0.01-projots FACE",
                    [-2.0, -4.0],
                    0.0,
                    35.0,
                    &[("TYPE", "ADB DS104"), ("CIRCUIT", "12")],
                ),
                make_ins(
                    "*U219",
                    "0.01-projots FACE",
                    [2.0, -4.0],
                    0.0,
                    -35.0,
                    &[("TYPE", "ADB DS104"), ("CIRCUIT", "13")],
                ),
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
                mirror_parity: 1.0,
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
                mirror_parity: 1.0,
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
        let groups =
            reconstruct_3d_with_sections(top, &side, &[], &[], &[], &[], &[], &[], 0.40, 6.5);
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
        let segs = vec![
            // Symbol 1 centered at (0, 0)
            ([-0.2, -0.1], [0.2, -0.1]),
            ([0.2, -0.1], [0.2, 0.1]),
            ([0.2, 0.1], [-0.2, 0.1]),
            ([-0.2, 0.1], [-0.2, -0.1]),
            // Symbol 2 rotated 90° centered at (5, 2)
            ([4.9, 1.8], [5.1, 1.8]),
            ([5.1, 1.8], [5.1, 2.2]),
            ([5.1, 2.2], [4.9, 2.2]),
            ([4.9, 2.2], [4.9, 1.8]),
        ];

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
        assert_eq!(parse_elevation_text("éclairage h=6.50m"), Some(6.5));
        assert_eq!(parse_elevation_text("é"), None);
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
            mirror_parity: 1.0,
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
            &[],
            0.25,
            6.5,
        );
        assert_eq!(groups[0].fixtures[0].z_source, ZSource::SectionPipe);
        assert!((groups[0].fixtures[0].pos[2] - 7.20).abs() < 1e-3);
    }

    fn make_cat(manufacturer: &str, model: &str) -> CatalogEntry {
        CatalogEntry {
            manufacturer: manufacturer.into(),
            model: model.into(),
            mode: "Std".into(),
            fixture_type: viz_core::FixtureType::Dimmer,
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            gdtf: String::new(),
        }
    }

    fn sample_catalog(with_ayrton: bool) -> Vec<CatalogEntry> {
        let mut cat = vec![
            make_cat("Generic", "Dimmer"),
            make_cat("Generic", "PAR 64 CP60 (VNSP)"),
            make_cat("Generic", "PAR 64 CP61 (NSP)"),
            make_cat("Generic", "PAR 64 CP62 (MFL)"),
            make_cat("Generic", "PAR 64 CP95 (WFL)"),
            make_cat("Generic", "PC 1000W"),
            make_cat("Generic", "PC 2000W"),
            make_cat("Generic", "Fresnel 1000W"),
            make_cat("Generic", "Fresnel 5000W"),
            make_cat("Generic", "Cycliode ACP 1001"),
            make_cat("Generic", "Profile 613SX"),
            make_cat("Generic", "Profile 614SX"),
            make_cat("Generic", "Profile 713SX"),
            make_cat("Generic", "Profile 714SX"),
            make_cat("Generic", "BT 250W"),
            make_cat("Generic", "Fog Machine"),
            make_cat("Generic", "Hazer"),
            make_cat("Generic", "Moving Head Spot"),
        ];
        if with_ayrton {
            cat.push(make_cat("Ayrton", "Diablo"));
        }
        cat
    }

    #[test]
    fn best_catalog_match_recognizes_french_theatrical_dwg_names() {
        let cat = sample_catalog(false);
        let match_model = |disp: &str, blk: &str, layer: &str| {
            let (idx, ok) = best_catalog_match(disp, blk, layer, &[], &cat);
            assert!(ok, "expected match for {disp} / {blk} / {layer}");
            format!("{} {}", cat[idx].manufacturer, cat[idx].model)
        };

        assert_eq!(
            match_model("DEC613", "DEC613", "0"),
            "Generic Profile 613SX"
        );
        assert_eq!(
            match_model("DEC714", "DEC714", "0"),
            "Generic Profile 714SX"
        );
        assert_eq!(match_model("711sx", "711sx", "LX"), "Generic Profile 713SX");
        assert_eq!(
            match_model("ADB DS104", "ADB DS104", "LX"),
            "Generic Profile 714SX"
        );
        assert_eq!(
            match_model("RJ L_7XXSX", "RJ L_7XXSX", "LX"),
            "Generic Profile 714SX"
        );
        assert_eq!(
            match_model("PAR64", "PAR64", "0"),
            "Generic PAR 64 CP62 (MFL)"
        );
        assert_eq!(
            match_model("PAR", "PAR", "01_Par_C2"),
            "Generic PAR 64 CP62 (MFL)"
        );
        assert_eq!(match_model("PC_2KW", "PC_2KW", "0"), "Generic PC 2000W");
        assert_eq!(match_model("PC1000", "PC1000", "0"), "Generic PC 1000W");
        assert_eq!(match_model("PC", "PC", "01_PC1kw"), "Generic PC 1000W");
        assert_eq!(
            match_model("ADB C_A30", "ADB C_A30", "0"),
            "Generic PC 1000W"
        );
        assert_eq!(
            match_model("Fresnel 5 KW alogène", "Fresnel 5 KW alogène", "0"),
            "Generic Fresnel 5000W"
        );
        assert_eq!(match_model("BT 250", "BT 250", "0"), "Generic BT 250W");
        assert_eq!(
            match_model("Cycliode", "Cyclio", "01_Cycliodes"),
            "Generic Cycliode ACP 1001"
        );
        assert_eq!(
            match_model("Smoke", "Smoke", "01_Smoke_machine"),
            "Generic Fog Machine"
        );
        assert_eq!(
            match_model("Diablo", "Diablo_coupe", "03_Diablo_F_LT"),
            "Generic Moving Head Spot"
        );

        let cat_ayrton = sample_catalog(true);
        let (idx_ayrton, ok_ayrton) =
            best_catalog_match("Diablo", "Diablo_coupe", "03_Diablo_F_LT", &[], &cat_ayrton);
        assert!(ok_ayrton);
        assert_eq!(
            format!(
                "{} {}",
                cat_ayrton[idx_ayrton].manufacturer, cat_ayrton[idx_ayrton].model
            ),
            "Ayrton Diablo"
        );

        assert_eq!(
            best_catalog_match("XYZ_UNKNOWN_99", "XYZ_UNKNOWN_99", "0", &[], &cat),
            (0, false)
        );
    }

    #[test]
    fn international_rules_imperial_elevations_and_geometric_fallback() {
        let mut cat = sample_catalog(true);
        cat.push(make_cat("Generic", "LED Bar RGBW"));
        cat.push(make_cat("CustomRu", "Светильник"));

        // German, Spanish, Italian, and Cyrillic exact GDTF match
        let match_model = |disp: &str, blk: &str, layer: &str| {
            let (idx, ok) = best_catalog_match(disp, blk, layer, &[], &cat);
            assert!(ok, "expected match for {disp} / {blk} / {layer}");
            format!("{} {}", cat[idx].manufacturer, cat[idx].model)
        };
        assert_eq!(
            match_model("Stufenlinse 2KW", "Stufenlinse", "0"),
            "Generic Fresnel 1000W"
        );
        assert_eq!(
            match_model("Profilscheinwerfer", "Profil", "0"),
            "Generic Profile 613SX"
        );
        assert_eq!(
            match_model("Recorte", "Recorte", "Vara 2"),
            "Generic Profile 613SX"
        );
        assert_eq!(match_model("Humo", "Humo", "0"), "Generic Fog Machine");
        assert_eq!(
            match_model("Sagomatore", "Sagomatore", "Americana"),
            "Generic Profile 613SX"
        );
        assert_eq!(match_model("Fumo", "Fumo", "0"), "Generic Fog Machine");
        assert_eq!(
            match_model("Светильник", "Светильник", "0"),
            "CustomRu Светильник"
        );

        // Multilingual rigging & attributes
        assert!(is_rigging_keyword("Zug 1"));
        assert!(is_rigging_keyword("Vara 2"));
        assert!(is_rigging_keyword("Americana 3"));

        // Imperial & international elevation parsing
        assert!((parse_elevation_text("24'-6\"").unwrap() - 7.47).abs() < 0.02);
        assert!((parse_elevation_text("Trim 22'").unwrap() - 6.71).abs() < 0.02);
        assert!((parse_elevation_text("OK +7,50m").unwrap() - 7.50).abs() < 0.01);
        assert!((parse_elevation_text("EL. 18'0\"").unwrap() - 5.49).abs() < 0.02);

        // User mapping priority + anonymous *U42 shape lookup
        let mut maps = UserCatalogMappings::default();
        maps.record_name("DEC613", "Generic", "Profile 714SX");
        let (idx_ovr, conf_ovr) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "DEC613",
                block_name: "DEC613",
                layer: "0",
                sample_attrs: &[],
                shape: None,
                size_rank: None,
            },
            Some(&maps),
            &cat,
        );
        assert_eq!(conf_ovr, MatchConfidence::UserSaved);
        assert_eq!(cat[idx_ovr].model, "Profile 714SX");

        let anon_sig = ShapeSignature::from_group(
            [0.30, 0.70],
            &[
                ([-0.15, -0.35], [0.15, -0.35]),
                ([0.15, -0.35], [0.15, 0.35]),
                ([0.15, 0.35], [-0.15, 0.35]),
            ],
        );
        maps.record_shape(anon_sig.clone(), "Ayrton", "Diablo");
        let (idx_anon, conf_anon) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "*U42",
                block_name: "*U42",
                layer: "0",
                sample_attrs: &[],
                shape: Some(&anon_sig),
                size_rank: None,
            },
            Some(&maps),
            &cat,
        );
        assert_eq!(conf_anon, MatchConfidence::UserSaved);
        assert_eq!(cat[idx_anon].model, "Diablo");

        // Geometric fallback: untexted LED bar vs untexted profile vs ambiguous square
        let bar_sig = ShapeSignature::from_group(
            [1.00, 0.12],
            &[
                ([-0.5, -0.06], [0.5, -0.06]),
                ([0.5, -0.06], [0.5, 0.06]),
                ([0.5, 0.06], [-0.5, 0.06]),
            ],
        );
        let (idx_bar, conf_bar) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "SYM_99",
                block_name: "SYM_99",
                layer: "0",
                sample_attrs: &[],
                shape: Some(&bar_sig),
                size_rank: None,
            },
            None,
            &cat,
        );
        assert_eq!(conf_bar, MatchConfidence::AutoShape);
        assert_eq!(cat[idx_bar].model, "LED Bar RGBW");

        let prof_sig = ShapeSignature::from_group(
            [0.28, 0.65],
            &[
                ([-0.14, -0.32], [0.14, -0.32]),
                ([0.14, -0.32], [0.14, 0.32]),
                ([0.14, 0.32], [-0.14, 0.32]),
            ],
        );
        let (idx_prof, conf_prof) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "SYM_88",
                block_name: "SYM_88",
                layer: "0",
                sample_attrs: &[],
                shape: Some(&prof_sig),
                size_rank: None,
            },
            None,
            &cat,
        );
        assert_eq!(conf_prof, MatchConfidence::AutoShape);
        assert!(cat[idx_prof].model.contains("Profile"));

        let sq_sig = ShapeSignature::from_group(
            [0.40, 0.40],
            &[
                ([-0.2, -0.2], [0.2, -0.2]),
                ([0.2, -0.2], [0.2, 0.2]),
                ([0.2, 0.2], [-0.2, 0.2]),
            ],
        );
        let (idx_sq, conf_sq) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "SYM_77",
                block_name: "SYM_77",
                layer: "0",
                sample_attrs: &[],
                shape: Some(&sq_sig),
                size_rank: None,
            },
            None,
            &cat,
        );
        assert_eq!((idx_sq, conf_sq), (0, MatchConfidence::Fallback));
    }

    #[test]
    fn canonical_names_and_size_clustering_differentiate_variants() {
        assert_eq!(canonical_name_key("PAR64"), "par 64");
        assert_eq!(canonical_name_key("PAR 64"), "par 64");
        assert_eq!(canonical_name_key("PAR_64"), "par 64");

        let mut cat = sample_catalog(false);
        cat.push(make_cat("Generic", "F1 (PAR 36)"));
        cat.push(make_cat("Generic", "Fresnel 2000W"));

        // 1. User mapping saved as PAR64 matches PAR 64
        let mut maps = UserCatalogMappings::default();
        maps.record_name("PAR64", "Generic", "PAR 64 CP60 (VNSP)");
        let (idx_p, conf_p) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "PAR 64",
                block_name: "PAR_64",
                layer: "0",
                sample_attrs: &[],
                shape: None,
                size_rank: None,
            },
            Some(&maps),
            &cat,
        );
        assert_eq!(conf_p, MatchConfidence::UserSaved);
        assert_eq!(cat[idx_p].model, "PAR 64 CP60 (VNSP)");

        let mk_cand = |name: &str, size_m: [f32; 2]| TopCandidate {
            group_key: format!("name:{}", canonical_name_key(name)),
            display_name: name.into(),
            block_name: name.into(),
            layer: "LX".into(),
            size_m,
            sample_attrs: Vec::new(),
            world_xy: [0.0, 0.0],
            yaw_deg: 0.0,
            mirror_parity: 1.0,
            meta: FixtureMeta::default(),
            preview_segments: Vec::new(),
        };

        // 2. Same block "PAR" at 0.15x0.12 m (F1) and 0.32x0.24 m (PAR 64)
        let groups_par = reconstruct_3d_with_sections(
            vec![mk_cand("PAR", [0.15, 0.12]), mk_cand("PAR", [0.32, 0.24])],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &cat,
            0.25,
            6.5,
        );
        assert_eq!(groups_par.len(), 2);
        assert!(groups_par.iter().all(|g| g.size_split));
        let models_par: Vec<&str> = groups_par
            .iter()
            .map(|g| cat[g.catalog_idx].model.as_str())
            .collect();
        assert!(models_par.contains(&"F1 (PAR 36)"), "got {models_par:?}");
        assert!(
            models_par.contains(&"PAR 64 CP62 (MFL)"),
            "got {models_par:?}"
        );

        // 3. Same block "PC" scaled x1.3 (0.44x0.36 m and 0.62x0.49 m) -> PC 1000W & PC 2000W
        let groups_pc = reconstruct_3d_with_sections(
            vec![mk_cand("PC", [0.44, 0.36]), mk_cand("PC", [0.62, 0.49])],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &cat,
            0.25,
            6.5,
        );
        assert_eq!(groups_pc.len(), 2);
        let models_pc: Vec<&str> = groups_pc
            .iter()
            .map(|g| cat[g.catalog_idx].model.as_str())
            .collect();
        assert!(models_pc.contains(&"PC 1000W"), "got {models_pc:?}");
        assert!(models_pc.contains(&"PC 2000W"), "got {models_pc:?}");

        // 4. Same block "Fresnel" at 0.32 m, 0.44 m, 0.58 m -> 1000W / 2000W / 5000W
        let groups_fr = reconstruct_3d_with_sections(
            vec![
                mk_cand("Fresnel", [0.32, 0.25]),
                mk_cand("Fresnel", [0.44, 0.35]),
                mk_cand("Fresnel", [0.58, 0.46]),
            ],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &cat,
            0.25,
            6.5,
        );
        assert_eq!(groups_fr.len(), 3);
        let models_fr: Vec<&str> = groups_fr
            .iter()
            .map(|g| cat[g.catalog_idx].model.as_str())
            .collect();
        assert!(models_fr.contains(&"Fresnel 1000W"), "got {models_fr:?}");
        assert!(models_fr.contains(&"Fresnel 2000W"), "got {models_fr:?}");
        assert!(models_fr.contains(&"Fresnel 5000W"), "got {models_fr:?}");

        // 5. Explicit text wins over small size: "PAR64" drawn at 0.18x0.14 m stays PAR 64
        let small_par64 = ShapeSignature::from_group([0.18, 0.14], &[]);
        let (idx_explicit, _) = best_catalog_match_with_mappings(
            &CatalogMatchQuery {
                display_name: "PAR64",
                block_name: "PAR64",
                layer: "LX",
                sample_attrs: &[],
                shape: Some(&small_par64),
                size_rank: None,
            },
            None,
            &cat,
        );
        assert_eq!(cat[idx_explicit].model, "PAR 64 CP62 (MFL)");
    }

    #[test]
    fn generic_par64_beats_brand_par_like_martin_rush_par() {
        let mut cat = sample_catalog(true);
        cat.push(make_cat("Martin", "RUSH PAR"));

        let match_full = |disp: &str, blk: &str| {
            let (idx, conf) = best_catalog_match_with_mappings(
                &CatalogMatchQuery {
                    display_name: disp,
                    block_name: blk,
                    layer: "LX",
                    sample_attrs: &[],
                    shape: None,
                    size_rank: None,
                },
                None,
                &cat,
            );
            assert_ne!(conf, MatchConfidence::Fallback);
            format!("{} {}", cat[idx].manufacturer, cat[idx].model)
        };

        assert_eq!(match_full("PAR64", "PAR64"), "Generic PAR 64 CP62 (MFL)");
        assert_eq!(match_full("RUSH PAR", "RUSH PAR"), "Martin RUSH PAR");
        assert_eq!(match_full("Diablo", "Diablo_coupe"), "Ayrton Diablo");
    }

    #[test]
    fn forget_and_rematch_updates_named_size_split_and_anonymous_groups() {
        let cat = sample_catalog(true);
        let mut maps = UserCatalogMappings::default();
        maps.record_name("DEC613", "Generic", "Profile 714SX");
        maps.record_name(
            &size_qualified_key("PC", [0.48, 0.38]),
            "Generic",
            "PC 1000W",
        );
        let anon_sig = ShapeSignature::from_group([0.40, 0.40], &[]);
        maps.record_shape(anon_sig, "Ayrton", "Diablo");

        let mut groups = vec![
            DetectedFixtureGroup {
                display_name: "DEC613".into(),
                block_name: "DEC613".into(),
                layer: "LX".into(),
                size_m: [0.25, 0.65],
                sample_attrs: Vec::new(),
                preview_segments: Vec::new(),
                enabled: true,
                catalog_idx: 0,
                match_confidence: MatchConfidence::Fallback,
                size_split: false,
                yaw_offset_deg: 0.0,
                fixtures: Vec::new(),
            },
            DetectedFixtureGroup {
                display_name: "PC (48×38 cm)".into(),
                block_name: "PC".into(),
                layer: "LX".into(),
                size_m: [0.48, 0.38],
                sample_attrs: Vec::new(),
                preview_segments: Vec::new(),
                enabled: true,
                catalog_idx: 0,
                match_confidence: MatchConfidence::Fallback,
                size_split: true,
                yaw_offset_deg: 0.0,
                fixtures: Vec::new(),
            },
            DetectedFixtureGroup {
                display_name: "LX (40×40 cm)".into(),
                block_name: "*U42".into(),
                layer: "LX".into(),
                size_m: [0.40, 0.40],
                sample_attrs: Vec::new(),
                preview_segments: Vec::new(),
                enabled: true,
                catalog_idx: 0,
                match_confidence: MatchConfidence::Fallback,
                size_split: false,
                yaw_offset_deg: 0.0,
                fixtures: Vec::new(),
            },
        ];

        rematch_groups_with_mappings(&mut groups, &maps, &cat);
        assert_eq!(groups[0].match_confidence, MatchConfidence::UserSaved);
        assert_eq!(cat[groups[0].catalog_idx].model, "Profile 714SX");
        assert_eq!(groups[1].match_confidence, MatchConfidence::UserSaved);
        assert_eq!(cat[groups[1].catalog_idx].model, "PC 1000W");
        assert_eq!(groups[2].match_confidence, MatchConfidence::UserSaved);
        assert_eq!(cat[groups[2].catalog_idx].model, "Diablo");

        assert!(forget_group_mapping(&groups[0], &mut maps));
        assert!(forget_group_mapping(&groups[1], &mut maps));
        assert!(forget_group_mapping(&groups[2], &mut maps));

        rematch_groups_with_mappings(&mut groups, &maps, &cat);
        assert_eq!(groups[0].match_confidence, MatchConfidence::AutoText);
        assert_eq!(cat[groups[0].catalog_idx].model, "Profile 613SX");
        assert_eq!(groups[1].match_confidence, MatchConfidence::AutoText);
        assert_eq!(cat[groups[1].catalog_idx].model, "PC 2000W");
        assert_eq!(groups[2].match_confidence, MatchConfidence::Fallback);
    }

    #[test]
    fn parse_dwg_circuit_number_accepts_only_valid_integers() {
        assert_eq!(parse_dwg_circuit_number("12"), Some(12));
        assert_eq!(parse_dwg_circuit_number(" 42 "), Some(42));
        assert_eq!(parse_dwg_circuit_number("0"), None);
        assert_eq!(parse_dwg_circuit_number("A12"), None);
        assert_eq!(parse_dwg_circuit_number("12/13"), None);
        assert_eq!(parse_dwg_circuit_number("10000"), None);
    }

    #[test]
    fn insert_yaw_ignores_pca_for_named_blocks_and_handles_mirrors_and_offsets() {
        let ul = PlanUnderlay {
            path: "test.dwg".into(),
            scale_x: 1.0,
            scale_y: 1.0,
            ..Default::default()
        };
        let mut ins_zero = make_ins("PAR64", "LX", [0.0, 0.0], 0.0, 90.0, &[]);
        ins_zero.scale_sign = [1.0, 1.0];
        let mut ins_mir_y = make_ins("PAR64", "LX", [1.0, 0.0], 0.0, 45.0, &[]);
        ins_mir_y.scale_sign = [1.0, -1.0];
        let mut ins_mir_x_rot = make_ins("PAR64", "LX", [2.0, 0.0], 35.0, 0.0, &[]);
        ins_mir_x_rot.scale_sign = [-1.0, 1.0];

        let dxf = LoadedDxfPlan {
            path: "test.dwg".into(),
            layers: vec![DxfLayerGroup {
                name: "LX".into(),
                color_rgb: None,
                initially_hidden: false,
                locked: false,
                segments: Vec::new(),
            }],
            total_segments: 0,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [10.0, 10.0],
            skipped_entities: Vec::new(),
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            inserts: vec![ins_zero, ins_mir_y, ins_mir_x_rot],
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let cands = discover_top_inserts(&ul, &dxf, false);
        assert_eq!(cands.len(), 3);
        assert!(cands[0].yaw_deg.abs() < 1e-3, "got {}", cands[0].yaw_deg);
        assert!(
            (cands[1].yaw_deg.abs() - 180.0).abs() < 1e-3,
            "got {}",
            cands[1].yaw_deg
        );
        assert!(
            (cands[2].yaw_deg - 35.0).abs() < 1e-3,
            "got {}",
            cands[2].yaw_deg
        );
        assert!((cands[2].mirror_parity - (-1.0)).abs() < 1e-3);

        let mut ul_flip = ul.clone();
        ul_flip.flip_x = true;
        let flipped_yaw = compute_insert_yaw_deg([1.0, 1.0], 35.0, 0.0, &ul_flip);
        assert!((flipped_yaw - (-35.0)).abs() < 1e-3, "got {flipped_yaw}");

        let cat = sample_catalog(false);
        let mut maps = UserCatalogMappings::default();
        maps.record_name_with_offset("PAR64", "Generic", "PAR 64 CP62 (MFL)", 90.0);
        let mut grp = DetectedFixtureGroup {
            display_name: "PAR64".into(),
            block_name: "PAR64".into(),
            layer: "LX".into(),
            size_m: [0.3, 0.25],
            sample_attrs: Vec::new(),
            preview_segments: Vec::new(),
            enabled: true,
            catalog_idx: 0,
            match_confidence: MatchConfidence::Fallback,
            size_split: false,
            yaw_offset_deg: 0.0,
            fixtures: vec![
                DetectedFixture3D {
                    pos: [0.0, 0.0, 6.0],
                    yaw_deg: 0.0,
                    mirror_parity: 1.0,
                    pitch_deg: 0.0,
                    circuit: None,
                    gel: None,
                    dmx_address: None,
                    z_source: ZSource::DefaultZ,
                    z_alternatives: vec![6.0],
                    selected_z_idx: 0,
                },
                DetectedFixture3D {
                    pos: [2.0, 0.0, 6.0],
                    yaw_deg: 35.0,
                    mirror_parity: -1.0,
                    pitch_deg: 0.0,
                    circuit: None,
                    gel: None,
                    dmx_address: None,
                    z_source: ZSource::DefaultZ,
                    z_alternatives: vec![6.0],
                    selected_z_idx: 0,
                },
            ],
        };
        rematch_groups_with_mappings(std::slice::from_mut(&mut grp), &maps, &cat);
        assert!((grp.yaw_offset_deg - 90.0).abs() < 1e-3);
        assert!((grp.fixtures[0].yaw_deg - 90.0).abs() < 1e-3);
        assert!((grp.fixtures[1].yaw_deg - (-55.0)).abs() < 1e-3);
    }

    #[test]
    fn discover_draperies_detects_blocks_wavy_borders_and_flat_cyc() {
        let mut ins_leg = make_ins("Pendrillon_2m", "0", [-5.0, -1.0], 0.0, 0.0, &[]);
        ins_leg.size_native = [2.0, 0.2];
        let mut dxf = LoadedDxfPlan {
            path: "drap.dwg".into(),
            layers: vec![
                DxfLayerGroup {
                    name: "Frises".into(),
                    color_rgb: None,
                    initially_hidden: false,
                    locked: false,
                    segments: vec![
                        ([-4.0, 0.0], [-2.0, 0.6]),
                        ([-2.0, 0.6], [0.0, -0.6]),
                        ([0.0, -0.6], [2.0, 0.6]),
                        ([2.0, 0.6], [4.0, 0.0]),
                    ],
                },
                DxfLayerGroup {
                    name: "Cyclorama".into(),
                    color_rgb: None,
                    initially_hidden: false,
                    locked: false,
                    segments: vec![([-6.0, 5.0], [6.0, 5.0])],
                },
            ],
            total_segments: 5,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [16.0, 16.0],
            skipped_entities: Vec::new(),
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            inserts: vec![ins_leg],
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let _ = &mut dxf;
        let ul = PlanUnderlay {
            path: "drap.dwg".into(),
            scale_x: 1.0,
            scale_y: 1.0,
            ..Default::default()
        };
        let found = discover_draperies_from_top_dxf(&ul, &dxf, &[(-1.0, 7.20)], 0.25, 6.5);
        assert_eq!(found.len(), 3);

        let leg = found
            .iter()
            .find(|d| d.kind == viz_core::DraperyKind::Leg)
            .expect("leg");
        assert!(leg.z_from_section);
        assert!((leg.z_top - 7.20).abs() < 1e-3);

        let border = found
            .iter()
            .find(|d| d.kind == viz_core::DraperyKind::Border)
            .expect("border");
        assert!(border.pleated);
        assert!((border.height - 1.5).abs() < 1e-3);

        let cyc = found
            .iter()
            .find(|d| d.kind == viz_core::DraperyKind::Cyc)
            .expect("cyc");
        assert!(!cyc.pleated);
        assert!((cyc.z_top - 6.5).abs() < 1e-3);
    }

    #[test]
    fn row_propagation_and_ambiguous_aerial_tiebreak_work() {
        let mk = |y: f32, x: f32| TopCandidate {
            group_key: "type:par".into(),
            display_name: "PAR".into(),
            block_name: "PAR".into(),
            layer: "LX".into(),
            size_m: [0.3, 0.25],
            sample_attrs: Vec::new(),
            world_xy: [x, y],
            yaw_deg: 0.0,
            mirror_parity: 1.0,
            meta: FixtureMeta::default(),
            preview_segments: Vec::new(),
        };
        // Row at Y = 2.0: two fixtures, only one matches section directly (at Y=2.0),
        // the second at Y=2.18 falls inside row clustering (<= 0.25m) and inherits Z=7.5m.
        // Third fixture at Y = -3.0 has ambiguous candidates at Z=0.5m and Z=6.8m -> prefers >= 2.0m.
        let top = vec![mk(2.0, -2.0), mk(2.18, 2.0), mk(-3.0, 0.0)];
        let side = vec![
            SectionCandidate {
                shared_coord: -3.0,
                z: 0.5,
                layer: "OTHER".into(),
                meta: FixtureMeta::default(),
                tilt_deg: None,
            },
            SectionCandidate {
                shared_coord: -3.0,
                z: 6.8,
                layer: "OTHER".into(),
                meta: FixtureMeta::default(),
                tilt_deg: None,
            },
        ];
        let groups = reconstruct_3d_with_sections(
            top,
            &side,
            &[],
            &[(2.0, 7.5)],
            &[],
            &[],
            &[],
            &[],
            0.10, // tight tol so Y=2.18 misses section directly and relies on row propagation
            6.5,
        );
        let fixtures = &groups[0].fixtures;
        let row_b = fixtures
            .iter()
            .find(|f| (f.pos[0] - 2.0).abs() < 1e-3)
            .unwrap();
        assert_eq!(row_b.z_source, ZSource::SectionPipe);
        assert!((row_b.pos[2] - 7.5).abs() < 1e-3);

        let amb = fixtures
            .iter()
            .find(|f| (f.pos[1] - (-3.0)).abs() < 1e-3)
            .unwrap();
        assert_eq!(amb.z_source, ZSource::SectionAmbiguous);
        assert!((amb.pos[2] - 6.8).abs() < 1e-3);
    }

    #[test]
    fn analyze_section_alignment_suggests_flip_and_plane_fix() {
        let top_dxf = LoadedDxfPlan {
            path: "top.dwg".into(),
            layers: Vec::new(),
            total_segments: 0,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [10.0, 10.0],
            skipped_entities: Vec::new(),
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            inserts: vec![
                make_ins("PAR64", "LX", [-2.0, 3.0], 0.0, 0.0, &[]),
                make_ins("PAR64", "LX", [2.0, 5.0], 0.0, 0.0, &[]),
                make_ins("PAR64", "LX", [4.0, -4.0], 0.0, 0.0, &[]),
            ],
            texts: Vec::new(),
            circles: Vec::new(),
        };
        // Section drawn as Side with inverted Y (needs flip_x = true)
        let sec_dxf = LoadedDxfPlan {
            path: "sec.dwg".into(),
            layers: Vec::new(),
            total_segments: 0,
            meters_per_unit: 1.0,
            units_label: "m".into(),
            span_native: [10.0, 10.0],
            skipped_entities: Vec::new(),
            spatial_grid: Arc::new(DxfSpatialGrid::empty()),
            inserts: vec![
                make_ins("PAR_C", "LX", [-3.0, 6.0], 0.0, 0.0, &[]),
                make_ins("PAR_C", "LX", [-5.0, 6.0], 0.0, 0.0, &[]),
                make_ins("PAR_C", "LX", [4.0, 6.0], 0.0, 0.0, &[]),
            ],
            texts: Vec::new(),
            circles: Vec::new(),
        };
        let mut rt = UnderlayRuntime::default();
        rt.dxf_files.insert("top.dwg".into(), Arc::new(top_dxf));
        rt.dxf_files.insert("sec.dwg".into(), Arc::new(sec_dxf));

        let top_ul = PlanUnderlay {
            uid: "top".into(),
            path: "top.dwg".into(),
            plane: UnderlayPlane::Top,
            scale_x: 1.0,
            scale_y: 1.0,
            visible: true,
            ..Default::default()
        };
        let sec_ul = PlanUnderlay {
            uid: "sec".into(),
            path: "sec.dwg".into(),
            plane: UnderlayPlane::Side,
            scale_x: 1.0,
            scale_y: 1.0,
            flip_x: false,
            visible: true,
            ..Default::default()
        };
        let patch = Patch {
            underlays: vec![top_ul, sec_ul.clone()],
            ..Default::default()
        };

        let rep = analyze_section_alignment(&patch, &rt, &sec_ul, 0.40, false);
        assert_eq!(rep.total_top, 3);
        assert_eq!(rep.matched_count, 0);
        assert_eq!(rep.best_suggestion, Some((UnderlayPlane::Side, true, 3)));
    }

    #[test]
    fn extract_section_tilt_handles_rotated_section_and_floor_layer_tokens() {
        let mut sec_rot90 = PlanUnderlay {
            plane: UnderlayPlane::Side,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 90.0,
            flip_x: true,
            ..Default::default()
        };
        // 270° in a +90°-rotated section = 0° (vertical) -> None (not clamped to 75°)
        let ins_vert = make_ins("PAR", "LX", [0.0, 0.0], 270.0, 0.0, &[]);
        assert_eq!(extract_section_tilt(&ins_vert, &sec_rot90), None);

        // 254.2° in a +90°-rotated section = 15.8° from vertical
        let ins_15 = make_ins("PC", "LX", [0.0, 0.0], 254.2, 0.0, &[]);
        let t15 = extract_section_tilt(&ins_15, &sec_rot90).expect("tilt 15.8");
        assert!((t15 - 15.8).abs() < 0.2, "got {t15}");

        // 283.2° with X-mirror scale_sign=[-1, 1] = 13.2° from vertical
        let mut ins_mir = make_ins("DEC", "LX", [0.0, 0.0], 283.2, 0.0, &[]);
        ins_mir.scale_sign = [-1.0, 1.0];
        let t13 = extract_section_tilt(&ins_mir, &sec_rot90).expect("tilt 13.2");
        assert!((t13 - 13.2).abs() < 0.2, "got {t13}");

        // Upright section (rotation_deg = 0): 28° -> 28°
        sec_rot90.rotation_deg = 0.0;
        sec_rot90.flip_x = false;
        let ins_28 = make_ins("DEC", "LX", [0.0, 0.0], 28.0, 0.0, &[]);
        let t28 = extract_section_tilt(&ins_28, &sec_rot90).expect("tilt 28");
        assert!((t28 - 28.0).abs() < 0.2, "got {t28}");

        // Floor layer detection without attributes
        let meta_floor = extract_fixture_meta(&make_ins(
            "PC",
            "Lumière_Foehn_Sol",
            [0.0, 0.0],
            0.0,
            0.0,
            &[],
        ));
        assert!(meta_floor.is_floor);
        let meta_console =
            extract_fixture_meta(&make_ins("PC", "Console", [0.0, 0.0], 0.0, 0.0, &[]));
        assert!(!meta_console.is_floor);
    }
}
