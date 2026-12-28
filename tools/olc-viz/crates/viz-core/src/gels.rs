//! Shared professional lighting gel swatchbook embedded from OLC's `gels_data.json`.
//!
//! Single source of truth for Lee, Rosco, E-Colour+, GAM, Apollo, and Permacolor filters.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

const GELS_JSON: &str = include_str!("../../../../../src/devices/color_pick/gels_data.json");

/// Standard display order for gel manufacturers in UI pickers.
pub const GEL_MANUFACTURERS: &[&str] =
    &["Lee", "Rosco", "E-Colour+", "GAM", "Apollo", "Permacolor"];

/// Optical properties of a diffusion / frost / silk gel filter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffusionSpec {
    /// Additional beam spread added to the fixture's beam angle (degrees).
    pub spread_deg: f32,
    /// Edge softening factor in `0.0..=1.0` (`0.0` = sharp, `1.0` = very soft wrap).
    pub softness: f32,
    /// Extra gobo blur LOD added when a frost is placed in front of a gobo (`0.0..=4.0`).
    pub gobo_blur: f32,
    /// Directional ovalization ratio (`1.0` = isotropic frost, `~2.0` = Brushed/Tough Silk).
    pub anisotropic: f32,
}

/// Combined optical effect of a gel string (single filter or color + diffuser stack).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResolvedGelStack {
    /// Combined subtractive sRGB chromaticity `[r, g, b]` of color gel(s), if any.
    pub color_rgb: Option<[u8; 3]>,
    /// Combined transmission Y (%) of all color gel(s) in the stack, if any.
    pub color_transmission_y: Option<f32>,
    /// Combined transmission Y (%) of any diffusion filter(s) in the stack.
    pub diffusion_transmission_y: Option<f32>,
    /// Combined optical diffusion parameters if at least one diffuser is present.
    pub diffusion: Option<DiffusionSpec>,
}

impl ResolvedGelStack {
    /// Effective combined transmission Y (%) across color + diffusion filters.
    pub fn combined_transmission_y(&self) -> Option<f32> {
        match (self.color_transmission_y, self.diffusion_transmission_y) {
            (Some(c), Some(d)) => Some((c * d / 100.0).clamp(0.1, 100.0)),
            (Some(c), None) => Some(c),
            (None, Some(d)) => Some(d),
            (None, None) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GelEntry {
    pub code: String,
    pub manufacturer: String,
    pub number: String,
    pub name: String,
    pub category: String,
    pub cie_x: f32,
    pub cie_y: f32,
    pub transmission_y: f32,
    /// Approximate sRGB color `[r, g, b]` in `0..=255`.
    pub rgb: [u8; 3],
    /// Optical diffusion parameters if this gel is a frost / diffuser / silk.
    pub diffusion: Option<DiffusionSpec>,
}

#[derive(Deserialize)]
struct RawGelRow(String, String, String, String, String, f32, f32, f32);

#[derive(Deserialize)]
struct RawGelsFile {
    gels: Vec<RawGelRow>,
    #[serde(default)]
    diffusion: HashMap<String, [f32; 4]>,
}

/// Convert CIE 1931 `(x, y)` chromaticity to approximate sRGB `[0..255]` (max-normalized).
fn xy_to_srgb_u8(x: f32, y: f32) -> [u8; 3] {
    if y <= 1e-5 {
        return [255, 255, 255];
    }
    let cap_y = 1.0f32;
    let cap_x = (cap_y / y) * x;
    let cap_z = (cap_y / y) * (1.0 - x - y).max(0.0);

    // CIE XYZ (D65) -> linear sRGB
    let mut r = 3.2406 * cap_x - 1.5372 * cap_y - 0.4986 * cap_z;
    let mut g = -0.9689 * cap_x + 1.8758 * cap_y + 0.0415 * cap_z;
    let mut b = 0.0557 * cap_x - 0.2040 * cap_y + 1.0570 * cap_z;

    r = r.max(0.0);
    g = g.max(0.0);
    b = b.max(0.0);
    let max_c = r.max(g).max(b);
    if max_c > 1e-6 {
        r /= max_c;
        g /= max_c;
        b /= max_c;
    }

    let gamma = |u: f32| -> u8 {
        let s = if u <= 0.0031308 {
            12.92 * u
        } else {
            1.055 * u.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [gamma(r), gamma(g), gamma(b)]
}

/// Return the full embedded gel catalog (parsed once on first access).
pub fn gel_library() -> &'static [GelEntry] {
    static LIB: OnceLock<Vec<GelEntry>> = OnceLock::new();
    LIB.get_or_init(|| {
        let parsed: RawGelsFile =
            serde_json::from_str(GELS_JSON).expect("embedded gels_data.json must be valid JSON");
        let diff_map = parsed.diffusion;
        parsed
            .gels
            .into_iter()
            .map(
                |RawGelRow(
                    code,
                    manufacturer,
                    number,
                    name,
                    category,
                    cie_x,
                    cie_y,
                    transmission_y,
                )| {
                    let rgb = xy_to_srgb_u8(cie_x, cie_y);
                    let diffusion = diff_map.get(&code).map(|d| DiffusionSpec {
                        spread_deg: d[0],
                        softness: d[1],
                        gobo_blur: d[2],
                        anisotropic: d[3],
                    });
                    GelEntry {
                        code,
                        manufacturer,
                        number,
                        name,
                        category,
                        cie_x,
                        cie_y,
                        transmission_y,
                        rgb,
                        diffusion,
                    }
                },
            )
            .collect()
    })
}

fn mfg_priority(mfg: &str) -> usize {
    GEL_MANUFACTURERS
        .iter()
        .position(|&m| m.eq_ignore_ascii_case(mfg))
        .unwrap_or(99)
}

/// Filter the gel catalog by manufacturer (`"All"` or brand name) and search query.
pub fn filter_gels(query: &str, manufacturer: &str) -> Vec<&'static GelEntry> {
    let mfg = manufacturer.trim();
    let all_mfg = mfg.is_empty() || mfg.eq_ignore_ascii_case("all");
    let q = query.trim().to_ascii_lowercase();

    if q.is_empty() {
        return gel_library()
            .iter()
            .filter(|g| all_mfg || g.manufacturer.eq_ignore_ascii_case(mfg))
            .collect();
    }

    let q_num = q.trim_start_matches(['l', 'r', 'e', 'g', 'a', 'p', '0']);
    let q_starts_digit = q.chars().next().is_some_and(|c| c.is_ascii_digit());

    let mut scored: Vec<(u8, usize, usize, &'static GelEntry)> = Vec::new();
    for (idx, g) in gel_library().iter().enumerate() {
        if !all_mfg && !g.manufacturer.eq_ignore_ascii_case(mfg) {
            continue;
        }
        let code_low = g.code.to_ascii_lowercase();
        let num_low = g.number.to_ascii_lowercase();
        let num_trim = num_low.trim_start_matches('0');
        let num_trim = if num_trim.is_empty() { "0" } else { num_trim };
        let name_low = g.name.to_ascii_lowercase();
        let cat_low = g.category.to_ascii_lowercase();

        let score = if q == code_low
            || q == num_low
            || (!q_num.is_empty() && q_num == num_trim && q_starts_digit)
        {
            0
        } else if code_low.starts_with(&q) || num_low.starts_with(&q) {
            1
        } else if code_low.contains(&q) || name_low.contains(&q) || cat_low.contains(&q) {
            2
        } else {
            continue;
        };
        scored.push((score, mfg_priority(&g.manufacturer), idx, g));
    }

    scored.sort_by_key(|&(score, prio, idx, _)| (score, prio, idx));
    scored.into_iter().map(|(_, _, _, g)| g).collect()
}

fn gel_index() -> &'static HashMap<String, &'static GelEntry> {
    static IDX: OnceLock<HashMap<String, &'static GelEntry>> = OnceLock::new();
    IDX.get_or_init(|| {
        let lib = gel_library();
        let mut map = HashMap::with_capacity(lib.len());
        for g in lib {
            map.insert(g.code.to_ascii_lowercase(), g);
        }
        map
    })
}

/// Look up a gel by code (e.g. `"L201"`, `"R80"`, `"E201"`, `"G105"`) in `O(1)`.
pub fn lookup_gel(code: &str) -> Option<&'static GelEntry> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    let idx = gel_index();
    if !trimmed.contains([' ', '-']) && trimmed.bytes().all(|b| !b.is_ascii_uppercase()) {
        return idx.get(trimmed).copied();
    }
    let raw: String = trimmed
        .chars()
        .filter(|&c| c != ' ' && c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if raw.is_empty() {
        return None;
    }
    idx.get(&raw).copied()
}

fn srgb_u8_to_linear(v: u8) -> f32 {
    let c = v as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn resolve_single_gel_token(tok: &str) -> Option<&'static GelEntry> {
    // Only leading-hash codes (`#114`, `#132`, `#228`) resolve as diffuser-preferred;
    // personal free-text notes like `dents#228` or `dents228` are left uninterpreted.
    if let Some(after_hash) = tok.strip_prefix('#') {
        let num = after_hash.trim();
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
            let r_entry = lookup_gel(&format!("R{num}"));
            let l_entry = lookup_gel(&format!("L{num}"));
            return r_entry
                .filter(|e| e.diffusion.is_some())
                .or_else(|| l_entry.filter(|e| e.diffusion.is_some()))
                .or(l_entry)
                .or(r_entry);
        }
        return None;
    }
    if let Some(entry) = lookup_gel(tok) {
        return Some(entry);
    }
    // Bare numeric code (e.g. "712", "228", "154") -> Lee first, then Rosco
    if (2..=4).contains(&tok.len()) && tok.chars().all(|c| c.is_ascii_digit()) {
        return lookup_gel(&format!("L{tok}")).or_else(|| lookup_gel(&format!("R{tok}")));
    }
    None
}

/// Split a gel expression into `(display_token, resolved_entry)` slots for UI chips.
pub fn parse_gel_stack_entries(gel_expr: &str) -> Vec<(String, Option<&'static GelEntry>)> {
    let trimmed = gel_expr.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Some(exact) = lookup_gel(trimmed) {
        return vec![(exact.code.clone(), Some(exact))];
    }
    let mut out = Vec::new();
    for raw_tok in trimmed.split(|c: char| c.is_whitespace() || matches!(c, '+' | '/' | ',' | ';'))
    {
        let tok = raw_tok.trim();
        if tok.is_empty() {
            continue;
        }
        let entry = resolve_single_gel_token(tok);
        let label = entry.map_or_else(|| tok.to_string(), |e| e.code.clone());
        out.push((label, entry));
    }
    out
}

/// Append `code` to an existing gel expression using the canonical `" + "` separator.
pub fn append_gel_code(current: &str, code: &str) -> String {
    let cur = current.trim();
    let add = code.trim();
    if add.is_empty() {
        return cur.to_string();
    }
    if cur.is_empty() {
        return add.to_string();
    }
    format!("{cur} + {add}")
}

/// Remove the filter at `index` from a gel stack expression and rejoin with `" + "`.
pub fn remove_gel_at(gel_expr: &str, index: usize) -> String {
    let entries = parse_gel_stack_entries(gel_expr);
    if index >= entries.len() {
        return gel_expr.trim().to_string();
    }
    entries
        .into_iter()
        .enumerate()
        .filter_map(|(i, (lbl, _))| (i != index).then_some(lbl))
        .collect::<Vec<_>>()
        .join(" + ")
}

/// One aggregated row in a Gel Cut List (one entry per unique gel filter, counting each sheet).
#[derive(Debug, Clone, PartialEq)]
pub struct GelCutListRow {
    pub code: String,
    pub name: String,
    pub manufacturer: String,
    pub rgb: Option<[u8; 3]>,
    pub transmission_y: Option<f32>,
    pub is_diffusion: bool,
    pub count: usize,
    /// Per-fixture-model sheet counts sorted by descending count then fixture name.
    pub by_fixture: Vec<(String, usize)>,
}

/// Aggregate individual gel sheets across `(fixture_name, gel_expr)` pairs,
/// expanding stacked gels (e.g. `"L201 + R119"`, `"L201 + L201"`) and tracking
/// per-fixture-model breakdown for frame sizing.
pub fn build_gel_cut_list_by_fixture<'a>(
    items: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<GelCutListRow> {
    struct Acc {
        code: String,
        name: String,
        manufacturer: String,
        rgb: Option<[u8; 3]>,
        transmission_y: Option<f32>,
        is_diffusion: bool,
        count: usize,
        by_fixture: HashMap<String, usize>,
    }
    let mut map: HashMap<String, Acc> = HashMap::new();
    for (fixture_name, expr) in items {
        let fname = fixture_name.trim();
        for (code, entry_opt) in parse_gel_stack_entries(expr) {
            // Skip unrecognized free-text annotations (e.g. "dents", "dents228", "dents#228")
            let Some(entry) = entry_opt else {
                continue;
            };
            let acc = map.entry(code.clone()).or_insert_with(|| Acc {
                code,
                name: entry.name.clone(),
                manufacturer: entry.manufacturer.clone(),
                rgb: Some(entry.rgb),
                transmission_y: Some(entry.transmission_y),
                is_diffusion: entry.diffusion.is_some(),
                count: 0,
                by_fixture: HashMap::new(),
            });
            acc.count += 1;
            if !fname.is_empty() {
                *acc.by_fixture.entry(fname.to_string()).or_insert(0) += 1;
            }
        }
    }
    let mut rows: Vec<GelCutListRow> = map
        .into_values()
        .map(|acc| {
            let mut by_fixture: Vec<(String, usize)> = acc.by_fixture.into_iter().collect();
            by_fixture.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            GelCutListRow {
                code: acc.code,
                name: acc.name,
                manufacturer: acc.manufacturer,
                rgb: acc.rgb,
                transmission_y: acc.transmission_y,
                is_diffusion: acc.is_diffusion,
                count: acc.count,
                by_fixture,
            }
        })
        .collect();
    rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.code.cmp(&b.code)));
    rows
}

/// Aggregate individual gel sheets across fixtures (expanding stacked gels like
/// `"L201 + R119"` or `"L201 + L201"`), sorted by descending count then code.
pub fn build_gel_cut_list<'a>(gels: impl IntoIterator<Item = &'a str>) -> Vec<GelCutListRow> {
    build_gel_cut_list_by_fixture(gels.into_iter().map(|g| ("", g)))
}

/// Resolve a single filter or combined theatrical gel stack (e.g. `"L216"`, `"712 #114"`,
/// `"712 #228"`, `"L201 + R119"`, `"L201 + L250"`) into its
/// combined subtractive color, transmission, and optical diffusion parameters.
pub fn resolve_gel_stack(gel_expr: &str) -> ResolvedGelStack {
    let trimmed = gel_expr.trim();
    if trimmed.is_empty() {
        return ResolvedGelStack::default();
    }

    let mut stack = ResolvedGelStack::default();
    let mut lin_rgb = [1.0f32; 3];
    let mut color_count = 0usize;

    for (_lbl, entry_opt) in parse_gel_stack_entries(trimmed) {
        let Some(entry) = entry_opt else {
            continue;
        };
        if let Some(d) = entry.diffusion {
            stack.diffusion = Some(match stack.diffusion {
                Some(prev) => DiffusionSpec {
                    spread_deg: (prev.spread_deg + d.spread_deg).min(45.0),
                    softness: prev.softness.max(d.softness),
                    gobo_blur: prev.gobo_blur.max(d.gobo_blur),
                    anisotropic: prev.anisotropic.max(d.anisotropic),
                },
                None => d,
            });
            stack.diffusion_transmission_y = Some(match stack.diffusion_transmission_y {
                Some(prev_y) => (prev_y * entry.transmission_y / 100.0).clamp(0.1, 100.0),
                None => entry.transmission_y,
            });
        } else {
            stack.color_transmission_y = Some(match stack.color_transmission_y {
                Some(prev_y) => (prev_y * entry.transmission_y / 100.0).clamp(0.1, 100.0),
                None => entry.transmission_y,
            });
            for (acc, &ch) in lin_rgb.iter_mut().zip(entry.rgb.iter()) {
                *acc *= srgb_u8_to_linear(ch);
            }
            color_count += 1;
        }
    }

    if color_count > 0 {
        let peak = lin_rgb[0].max(lin_rgb[1]).max(lin_rgb[2]);
        let norm = if peak > 1e-6 {
            [lin_rgb[0] / peak, lin_rgb[1] / peak, lin_rgb[2] / peak]
        } else {
            lin_rgb
        };
        stack.color_rgb = Some([
            linear_to_srgb_u8(norm[0]),
            linear_to_srgb_u8(norm[1]),
            linear_to_srgb_u8(norm[2]),
        ]);
    }
    stack
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffusion_catalog_and_stack_resolution() {
        // Newly added Rosco theatrical diffusers & corrected transmissions
        let r114 = lookup_gel("R114").expect("R114 Hamburg Frost");
        assert!(r114.diffusion.is_some());
        assert!(r114.transmission_y >= 60.0);

        let r132 = lookup_gel("R132").expect("R132 Quarter Hamburg Frost");
        assert!(r132.diffusion.is_some());

        let r104 = lookup_gel("R104").expect("R104 Tough Silk");
        assert!(r104.diffusion.unwrap().anisotropic >= 2.0);

        // Single diffuser
        let l216 = resolve_gel_stack("L216");
        let d216 = l216.diffusion.expect("L216 diffusion");
        assert!(d216.spread_deg >= 20.0);
        assert!(d216.softness >= 0.85);

        // Color + Rosco frost stack ("712 #114")
        let s1 = resolve_gel_stack("712 #114");
        assert!(s1.color_transmission_y.is_some());
        assert!(s1.diffusion.is_some());
        assert!(s1.combined_transmission_y().unwrap() < s1.color_transmission_y.unwrap());

        // Color + Rosco #132 (must pick R132 frost, not L132 Medium Blue) + Lee #228 Brushed Silk
        let s2 = resolve_gel_stack("711 #132 #228");
        let d2 = s2.diffusion.expect("stacked frost + silk");
        assert!(d2.anisotropic >= 2.0);
        assert!(d2.spread_deg > lookup_gel("L228").unwrap().diffusion.unwrap().spread_deg);

        // Personal free-text annotations ("dents228", "dents#228") must NOT be interpreted as L228
        let s_note_hash = resolve_gel_stack("712 #114 dents#228");
        let d_nh = s_note_hash.diffusion.expect("only R114 frost");
        assert!(
            d_nh.anisotropic < 1.5,
            "dents#228 must not trigger L228 silk"
        );

        // Double CTB ("L201 + L201"): subtractive saturation + multiplicative transmission
        let l201 = lookup_gel("L201").expect("L201");
        let dbl = resolve_gel_stack("L201 + L201");
        assert!(dbl.color_transmission_y.unwrap() < l201.transmission_y * 0.5);
        let dbl_rgb = dbl.color_rgb.expect("double CTB color_rgb");
        assert!(
            dbl_rgb[0] < l201.rgb[0],
            "double CTB should attenuate red more than single CTB: {:?} vs {:?}",
            dbl_rgb,
            l201.rgb
        );

        // Color + Frost ("L201 + R119"): preserves L201 hue, reduces transmission, adds diffusion
        let l201_frost = resolve_gel_stack("L201 + R119");
        assert_eq!(l201_frost.color_rgb, Some(l201.rgb));
        assert!(l201_frost.diffusion.is_some());
        assert!(l201_frost.combined_transmission_y().unwrap() < l201.transmission_y);

        // Two color gels + personal note ("154 269 dents228"): note is ignored optically
        let s3 = resolve_gel_stack("154 269 dents228");
        assert!(s3.color_rgb.is_some());
        assert!(s3.color_transmission_y.unwrap() < lookup_gel("L154").unwrap().transmission_y);
        assert!(
            s3.diffusion.is_none(),
            "dents228 must not trigger L228 diffusion"
        );

        // Stack edit helpers (append / remove / split preserving raw note tokens for UI)
        assert_eq!(append_gel_code("", "L201"), "L201");
        assert_eq!(append_gel_code("L201", "R119"), "L201 + R119");
        let slots = parse_gel_stack_entries("154 269 dents228");
        assert_eq!(slots.len(), 3);
        assert_eq!(slots[0].0, "L154");
        assert_eq!(slots[1].0, "L269");
        assert_eq!(slots[2].0, "dents228");
        assert!(slots[2].1.is_none());
        assert_eq!(remove_gel_at("154 269 dents228", 1), "L154 + dents228");
        assert_eq!(remove_gel_at("L201 + R119", 0), "R119");
        assert_eq!(remove_gel_at("R119", 0), "");

        // Gel Cut List: expands multi-gel stacks, skips unrecognized personal notes
        let cut = build_gel_cut_list([
            "L201 + R119",
            "L201 + L201",
            "154 269 dents228",
            "",
            "dents#228",
        ]);
        assert_eq!(cut[0].code, "L201");
        assert_eq!(cut[0].count, 3);
        assert!(!cut[0].is_diffusion);
        let find = |c: &str| cut.iter().find(|r| r.code == c).expect(c);
        assert_eq!(find("R119").count, 1);
        assert!(find("R119").is_diffusion);
        assert_eq!(find("L154").count, 1);
        assert_eq!(find("L269").count, 1);
        assert!(
            cut.iter()
                .all(|r| r.code != "L228" && r.code != "dents228" && r.code != "dents#228")
        );

        // Per-fixture breakdown for frame sizing
        let by_fix = build_gel_cut_list_by_fixture([
            ("PC 1kW", "L201 + R119"),
            ("PC 1kW", "L201"),
            ("Fresnel 5kW", "L201"),
        ]);
        assert_eq!(by_fix[0].code, "L201");
        assert_eq!(by_fix[0].manufacturer, "Lee");
        assert!(by_fix[0].transmission_y.unwrap() > 20.0);
        assert_eq!(
            by_fix[0].by_fixture,
            vec![("PC 1kW".to_string(), 2), ("Fresnel 5kW".to_string(), 1)]
        );
    }

    #[test]
    fn gel_catalog_integrity_checks() {
        let mut seen = std::collections::HashSet::new();
        for g in gel_library() {
            assert!(
                seen.insert(g.code.as_str()),
                "duplicate gel code: {}",
                g.code
            );
            assert!(
                g.cie_x > 0.0 && g.cie_y > 0.0 && g.cie_x + g.cie_y <= 1.0,
                "invalid CIE xy for {} ({}): ({}, {})",
                g.code,
                g.name,
                g.cie_x,
                g.cie_y
            );
            assert!(
                (0.0..=100.0).contains(&g.transmission_y),
                "out-of-range transmission_y for {}: {}",
                g.code,
                g.transmission_y
            );
            if g.category == "Diffusion" {
                assert!(
                    g.diffusion.is_some(),
                    "Diffusion gel {} missing optical diffusion spec",
                    g.code
                );
                assert!(
                    g.transmission_y >= 1.0,
                    "Diffusion gel {} has bogus low transmission {}",
                    g.code,
                    g.transmission_y
                );
            }
        }
    }

    #[test]
    fn embedded_gel_library_loads_and_filters_all_brands() {
        let lib = gel_library();
        assert!(
            lib.len() >= 1000,
            "expected full gel catalog, got {}",
            lib.len()
        );
        let l201 = lookup_gel("L201").expect("L201 present");
        assert_eq!(l201.manufacturer, "Lee");
        assert!(l201.rgb[2] > l201.rgb[0], "L201 CTB should be blue-tinted");

        // Bare number search prioritizes Lee over E-Colour+
        let m201 = filter_gels("201", "All");
        assert!(!m201.is_empty());
        assert_eq!(m201[0].code, "L201");

        // Manufacturer filter
        let lee = filter_gels("", "Lee");
        assert!(lee.len() > 250 && lee.iter().all(|g| g.manufacturer == "Lee"));
    }
}
