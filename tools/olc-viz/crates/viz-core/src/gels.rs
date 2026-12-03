//! Shared professional lighting gel swatchbook embedded from OLC's `gels_data.json`.
//!
//! Single source of truth for Lee, Rosco, E-Colour+, GAM, Apollo, and Permacolor filters.

use std::sync::OnceLock;

use serde::Deserialize;

const GELS_JSON: &str = include_str!("../../../../../src/devices/color_pick/gels_data.json");

/// Standard display order for gel manufacturers in UI pickers.
pub const GEL_MANUFACTURERS: &[&str] = &[
    "Lee",
    "Rosco",
    "E-Colour+",
    "GAM",
    "Apollo",
    "Permacolor",
];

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
}

#[derive(Deserialize)]
struct RawGelRow(String, String, String, String, String, f32, f32, f32);

#[derive(Deserialize)]
struct RawGelsFile {
    gels: Vec<RawGelRow>,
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

/// Look up a gel by code (e.g. `"L201"`, `"R80"`, `"E201"`, `"G105"`).
pub fn lookup_gel(code: &str) -> Option<&'static GelEntry> {
    let raw: String = code
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|&c| c != ' ' && c != '-')
        .collect();
    if raw.is_empty() {
        return None;
    }
    gel_library()
        .iter()
        .find(|g| g.code.eq_ignore_ascii_case(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_gel_library_loads_and_filters_all_brands() {
        let lib = gel_library();
        assert!(lib.len() >= 1000, "expected full gel catalog, got {}", lib.len());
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
