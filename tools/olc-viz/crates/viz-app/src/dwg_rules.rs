//! Declarative multilingual DWG detection rules (`dwg_rules.json`) and
//! persistent user catalog mappings (`dwg_mappings.json`) with geometric
//! symbol signatures for anonymous blocks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use viz_core::CatalogEntry;

use crate::dxf_loader::Seg2D;

/// Attribute key aliases across languages (EN/FR/DE/ES/IT).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AttrAliases {
    pub type_keys: Vec<String>,
    pub lamp_keys: Vec<String>,
    pub circuit_keys: Vec<String>,
    pub gel_keys: Vec<String>,
    pub address_keys: Vec<String>,
    pub floor_keys: Vec<String>,
    pub floor_values: Vec<String>,
}

/// Conditional weak default hint added when none of `absent_any` are present.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultHint {
    pub absent_any: Vec<String>,
    pub token: String,
    pub weight: i32,
}

/// Declarative synonym/family expansion rule for catalog matching.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FamilyRule {
    pub triggers: Vec<String>,
    pub exclude_triggers: Vec<String>,
    pub hints: Vec<(String, i32)>,
    pub default_if_absent: Option<DefaultHint>,
}

/// Multilingual drapery layer & kind keywords (EN/FR/DE/ES/IT).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DraperyKeywords {
    pub layer_keywords: Vec<String>,
    pub leg: Vec<String>,
    pub border: Vec<String>,
    pub cyc: Vec<String>,
    pub scrim: Vec<String>,
    pub curtain: Vec<String>,
}

/// Multilingual DWG discovery & catalog matching ruleset.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DwgRules {
    pub drapery_keywords: DraperyKeywords,
    pub ignored_layer_keywords: Vec<String>,
    pub non_fixture_block_keywords: Vec<String>,
    pub rigging_keywords: Vec<String>,
    pub attr_aliases: AttrAliases,
    pub stopwords: Vec<String>,
    pub family_rules: Vec<FamilyRule>,
}

impl DwgRules {
    /// Merge user-supplied override rules into this ruleset (deduplicating strings).
    pub fn merge_from(&mut self, other: DwgRules) {
        fn extend_unique(dst: &mut Vec<String>, src: Vec<String>) {
            for s in src {
                if !dst.iter().any(|existing| existing == &s) {
                    dst.push(s);
                }
            }
        }
        extend_unique(
            &mut self.drapery_keywords.layer_keywords,
            other.drapery_keywords.layer_keywords,
        );
        extend_unique(&mut self.drapery_keywords.leg, other.drapery_keywords.leg);
        extend_unique(
            &mut self.drapery_keywords.border,
            other.drapery_keywords.border,
        );
        extend_unique(&mut self.drapery_keywords.cyc, other.drapery_keywords.cyc);
        extend_unique(
            &mut self.drapery_keywords.scrim,
            other.drapery_keywords.scrim,
        );
        extend_unique(
            &mut self.drapery_keywords.curtain,
            other.drapery_keywords.curtain,
        );
        extend_unique(
            &mut self.ignored_layer_keywords,
            other.ignored_layer_keywords,
        );
        extend_unique(
            &mut self.non_fixture_block_keywords,
            other.non_fixture_block_keywords,
        );
        extend_unique(&mut self.rigging_keywords, other.rigging_keywords);
        extend_unique(
            &mut self.attr_aliases.type_keys,
            other.attr_aliases.type_keys,
        );
        extend_unique(
            &mut self.attr_aliases.lamp_keys,
            other.attr_aliases.lamp_keys,
        );
        extend_unique(
            &mut self.attr_aliases.circuit_keys,
            other.attr_aliases.circuit_keys,
        );
        extend_unique(&mut self.attr_aliases.gel_keys, other.attr_aliases.gel_keys);
        extend_unique(
            &mut self.attr_aliases.address_keys,
            other.attr_aliases.address_keys,
        );
        extend_unique(
            &mut self.attr_aliases.floor_keys,
            other.attr_aliases.floor_keys,
        );
        extend_unique(
            &mut self.attr_aliases.floor_values,
            other.attr_aliases.floor_values,
        );
        extend_unique(&mut self.stopwords, other.stopwords);
        self.family_rules.extend(other.family_rules);
    }
}

fn non_empty_trimmed(val: Option<&str>) -> Option<&str> {
    val.map(str::trim).filter(|s| !s.is_empty())
}

fn resolve_config_dir(
    target_os: &str,
    xdg_config_home: Option<&str>,
    appdata: Option<&str>,
    userprofile: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    match target_os {
        "windows" => {
            if let Some(app) = non_empty_trimmed(appdata) {
                return Some(PathBuf::from(app).join("olc"));
            }
            non_empty_trimmed(userprofile).map(|up| {
                PathBuf::from(up)
                    .join("AppData")
                    .join("Roaming")
                    .join("olc")
            })
        }
        "macos" => {
            if let Some(xdg) = non_empty_trimmed(xdg_config_home) {
                return Some(PathBuf::from(xdg).join("olc"));
            }
            non_empty_trimmed(home).map(|h| {
                PathBuf::from(h)
                    .join("Library")
                    .join("Application Support")
                    .join("olc")
            })
        }
        _ => {
            if let Some(xdg) = non_empty_trimmed(xdg_config_home) {
                return Some(PathBuf::from(xdg).join("olc"));
            }
            non_empty_trimmed(home).map(|h| PathBuf::from(h).join(".config").join("olc"))
        }
    }
}

/// Return OLC's per-user configuration directory across Linux, macOS, and Windows.
pub fn olc_config_dir() -> Option<PathBuf> {
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let appdata = std::env::var("APPDATA").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    let home = std::env::var("HOME").ok();
    resolve_config_dir(
        std::env::consts::OS,
        xdg.as_deref(),
        appdata.as_deref(),
        userprofile.as_deref(),
        home.as_deref(),
    )
}

static DWG_RULES_CACHE: OnceLock<DwgRules> = OnceLock::new();

/// Load the embedded `dwg_rules.json` and merge any optional user override file.
pub fn dwg_rules() -> &'static DwgRules {
    DWG_RULES_CACHE.get_or_init(|| {
        let mut rules: DwgRules =
            serde_json::from_str(include_str!("dwg_rules.json")).unwrap_or_default();
        if let Some(dir) = olc_config_dir() {
            let override_path = dir.join("dwg_rules.json");
            if let Ok(raw) = std::fs::read_to_string(override_path) {
                if let Ok(user_rules) = serde_json::from_str::<DwgRules>(&raw) {
                    rules.merge_from(user_rules);
                }
            }
        }
        rules
    })
}

/// Fold European Latin diacritics to ASCII while preserving non-Latin scripts
/// (Cyrillic, Greek, CJK, Arabic, etc.) in Unicode lowercase.
pub fn fold_unicode_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => {
                out.push('a')
            }
            'æ' | 'Æ' => out.push_str("ae"),
            'ç' | 'ć' | 'č' | 'Ç' | 'Ć' | 'Č' => out.push('c'),
            'ď' | 'đ' | 'Ď' | 'Đ' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ě' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => out.push('i'),
            'ł' | 'Ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' | 'Ñ' | 'Ń' | 'Ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => {
                out.push('o')
            }
            'œ' | 'Œ' => out.push_str("oe"),
            'ř' | 'Ř' => out.push('r'),
            'ś' | 'š' | 'Ś' | 'Š' => out.push('s'),
            'ß' | 'ẞ' => out.push_str("ss"),
            'ť' | 'Ť' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ů' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ů' => out.push('u'),
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => out.push('z'),
            _ => {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

/// Canonicalize a block or fixture type name so `"PAR64"`, `"PAR_64"`, `"PAR-64"`,
/// and `"PAR 64"` all produce `"par 64"`.
pub fn canonical_name_key(s: &str) -> String {
    let folded = fold_unicode_lower(s);
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_kind: Option<u8> = None;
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
                    tokens.push(std::mem::take(&mut cur));
                }
                prev_kind = None;
            }
            Some(k) => {
                if let Some(pk) = prev_kind {
                    if pk != k && !cur.is_empty() {
                        tokens.push(std::mem::take(&mut cur));
                    }
                }
                cur.push(ch);
                prev_kind = Some(k);
            }
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens.join(" ")
}

/// Build a size-qualified mapping key (`"<canonical>@<w_cm>x<h_cm>"`) for blocks
/// inserted at multiple scales in the same plan.
pub fn size_qualified_key(base_name: &str, size_m: [f32; 2]) -> String {
    let w_cm = (size_m[0].max(size_m[1]) * 20.0).round() as i32 * 5;
    let h_cm = (size_m[0].min(size_m[1]) * 20.0).round() as i32 * 5;
    format!("{}@{}x{}", canonical_name_key(base_name), w_cm, h_cm)
}

fn normalize_mapping_key(key: &str) -> String {
    let trimmed = key.trim();
    if let Some((base, suffix)) = trimmed.split_once('@') {
        format!(
            "{}@{}",
            canonical_name_key(base),
            suffix.trim().to_lowercase()
        )
    } else {
        canonical_name_key(trimmed)
    }
}

/// Compact geometric fingerprint of a DWG fixture symbol (world meters + normalized segments).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeSignature {
    pub minor_m: f32,
    pub major_m: f32,
    pub aspect_ratio: f32,
    pub seg_count: usize,
    pub circularity: f32,
}

impl ShapeSignature {
    /// Build a rotation-invariant geometric signature from `size_m` and `preview_segments`.
    pub fn from_group(size_m: [f32; 2], segments: &[Seg2D]) -> Self {
        let a = size_m[0].abs().max(0.01);
        let b = size_m[1].abs().max(0.01);
        let minor_m = a.min(b);
        let major_m = a.max(b);
        let aspect_ratio = (major_m / minor_m).clamp(1.0, 100.0);

        // Estimate circularity from segment-angle distribution & radial variance around origin.
        let mut r_sum = 0.0f32;
        let mut r_sq_sum = 0.0f32;
        let mut pt_cnt = 0usize;
        for &(p0, p1) in segments {
            for p in [p0, p1] {
                let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
                r_sum += r;
                r_sq_sum += r * r;
                pt_cnt += 1;
            }
        }
        let circularity = if pt_cnt >= 16 {
            let mean = r_sum / pt_cnt as f32;
            let var = (r_sq_sum / pt_cnt as f32 - mean * mean).max(0.0);
            let cv = if mean > 1e-4 { var.sqrt() / mean } else { 1.0 };
            (1.0 - cv * 2.0).clamp(0.0, 1.0)
        } else {
            0.0
        };

        Self {
            minor_m,
            major_m,
            aspect_ratio,
            seg_count: segments.len(),
            circularity,
        }
    }

    /// Normalized distance between two signatures (`<= 0.25` is a strong shape match).
    pub fn distance(&self, other: &Self) -> f32 {
        let dmaj = (self.major_m - other.major_m).abs() / self.major_m.max(other.major_m).max(0.05);
        let dmin = (self.minor_m - other.minor_m).abs() / self.minor_m.max(other.minor_m).max(0.05);
        let drat = (self.aspect_ratio - other.aspect_ratio).abs()
            / self.aspect_ratio.max(other.aspect_ratio).max(1.0);
        let dseg = if self.seg_count == 0 || other.seg_count == 0 {
            0.5
        } else {
            (self.seg_count as f32 - other.seg_count as f32).abs()
                / (self.seg_count.max(other.seg_count) as f32)
        };
        dmaj * 0.40 + dmin * 0.30 + drat * 0.20 + dseg * 0.10
    }
}

/// Target catalog entry stored in `UserCatalogMappings`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedCatalogTarget {
    pub manufacturer: String,
    pub model: String,
    #[serde(default)]
    pub yaw_offset_deg: f32,
}

/// Saved mapping keyed by a symbol's geometric signature (for anonymous `*U…`/`A$C…` blocks).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedShapeMapping {
    pub shape: ShapeSignature,
    pub target: SavedCatalogTarget,
}

/// Persistent user-defined DWG-to-catalog mappings stored in `~/.config/olc/dwg_mappings.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserCatalogMappings {
    pub by_name: HashMap<String, SavedCatalogTarget>,
    pub by_shape: Vec<SavedShapeMapping>,
}

impl UserCatalogMappings {
    pub fn default_path() -> Option<PathBuf> {
        olc_config_dir().map(|d| d.join("dwg_mappings.json"))
    }

    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, json)
    }

    pub fn load_default() -> Self {
        Self::default_path()
            .map(|p| Self::load_from_path(&p))
            .unwrap_or_default()
    }

    pub fn save_default(&self) {
        if let Some(p) = Self::default_path() {
            let _ = self.save_to_path(&p);
        }
    }

    pub fn record_name(&mut self, key: &str, manufacturer: &str, model: &str) {
        self.record_name_with_offset(key, manufacturer, model, 0.0);
    }

    pub fn record_name_with_offset(
        &mut self,
        key: &str,
        manufacturer: &str,
        model: &str,
        yaw_offset_deg: f32,
    ) {
        let norm = normalize_mapping_key(key);
        if norm.is_empty() {
            return;
        }
        self.by_name.insert(
            norm,
            SavedCatalogTarget {
                manufacturer: manufacturer.to_string(),
                model: model.to_string(),
                yaw_offset_deg,
            },
        );
    }

    #[cfg(test)]
    pub fn record_shape(&mut self, shape: ShapeSignature, manufacturer: &str, model: &str) {
        self.record_shape_with_offset(shape, manufacturer, model, 0.0);
    }

    pub fn record_shape_with_offset(
        &mut self,
        shape: ShapeSignature,
        manufacturer: &str,
        model: &str,
        yaw_offset_deg: f32,
    ) {
        let target = SavedCatalogTarget {
            manufacturer: manufacturer.to_string(),
            model: model.to_string(),
            yaw_offset_deg,
        };
        if let Some(existing) = self
            .by_shape
            .iter_mut()
            .find(|s| s.shape.distance(&shape) <= 0.12)
        {
            existing.shape = shape;
            existing.target = target;
        } else {
            self.by_shape.push(SavedShapeMapping { shape, target });
        }
    }

    fn resolve_target(target: &SavedCatalogTarget, catalog: &[CatalogEntry]) -> Option<usize> {
        catalog.iter().position(|e| {
            e.manufacturer.eq_ignore_ascii_case(&target.manufacturer)
                && e.model.eq_ignore_ascii_case(&target.model)
        })
    }

    /// Look up a saved mapping by normalized name keys first, then by geometric signature.
    /// Returns `(catalog_idx, yaw_offset_deg)`.
    pub fn find_target_in_catalog(
        &self,
        name_keys: &[String],
        shape: Option<&ShapeSignature>,
        catalog: &[CatalogEntry],
    ) -> Option<(usize, f32)> {
        for k in name_keys {
            let norm = normalize_mapping_key(k);
            if norm.is_empty() {
                continue;
            }
            if let Some(target) = self.by_name.get(&norm) {
                if let Some(idx) = Self::resolve_target(target, catalog) {
                    return Some((idx, target.yaw_offset_deg));
                }
            }
        }
        if let Some(sig) = shape {
            let mut best: Option<(f32, usize, f32)> = None;
            for saved in &self.by_shape {
                let d = sig.distance(&saved.shape);
                if d <= 0.25 {
                    if let Some(idx) = Self::resolve_target(&saved.target, catalog) {
                        if best.is_none_or(|(bd, _, _)| d < bd) {
                            best = Some((d, idx, saved.target.yaw_offset_deg));
                        }
                    }
                }
            }
            if let Some((_, idx, off)) = best {
                return Some((idx, off));
            }
        }
        None
    }

    /// Look up a saved mapping by normalized name keys first, then by geometric signature.
    #[cfg(test)]
    pub fn find_in_catalog(
        &self,
        name_keys: &[String],
        shape: Option<&ShapeSignature>,
        catalog: &[CatalogEntry],
    ) -> Option<usize> {
        self.find_target_in_catalog(name_keys, shape, catalog)
            .map(|(idx, _)| idx)
    }

    pub fn remove_name(&mut self, key: &str) -> bool {
        let norm = normalize_mapping_key(key);
        if norm.is_empty() {
            return false;
        }
        self.by_name.remove(&norm).is_some()
    }

    pub fn remove_matching_shape(&mut self, shape: &ShapeSignature) -> bool {
        let mut best: Option<(usize, f32)> = None;
        for (idx, saved) in self.by_shape.iter().enumerate() {
            let d = shape.distance(&saved.shape);
            if d <= 0.25 && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((idx, d));
            }
        }
        if let Some((idx, _)) = best {
            self.by_shape.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn remove_shape_at(&mut self, idx: usize) -> bool {
        if idx < self.by_shape.len() {
            self.by_shape.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn merge_from(&mut self, other: UserCatalogMappings) {
        for (k, v) in other.by_name {
            self.record_name_with_offset(&k, &v.manufacturer, &v.model, v.yaw_offset_deg);
        }
        for s in other.by_shape {
            self.record_shape_with_offset(
                s.shape,
                &s.target.manufacturer,
                &s.target.model,
                s.target.yaw_offset_deg,
            );
        }
    }

    pub fn clear(&mut self) {
        self.by_name.clear();
        self.by_shape.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_dwg_rules_parse_and_merge() {
        let mut base: DwgRules =
            serde_json::from_str(include_str!("dwg_rules.json")).expect("parse dwg_rules.json");
        assert!(base.ignored_layer_keywords.iter().any(|k| k == "légende"));
        assert!(base.rigging_keywords.iter().any(|k| k == "zug"));
        assert!(!base.family_rules.is_empty());

        let extra = DwgRules {
            rigging_keywords: vec!["baton".into(), "zug".into()],
            ..Default::default()
        };
        let before = base.rigging_keywords.len();
        base.merge_from(extra);
        assert_eq!(base.rigging_keywords.len(), before + 1);
        assert!(base.rigging_keywords.iter().any(|k| k == "baton"));
    }

    #[test]
    fn user_mappings_round_trip_and_shape_lookup() {
        let dir = std::env::temp_dir().join(format!("olc_dwg_map_test_{}", std::process::id()));
        let path = dir.join("dwg_mappings.json");
        let _ = std::fs::remove_dir_all(&dir);

        let mut maps = UserCatalogMappings::default();
        maps.record_name("MY_CUSTOM_SYM", "Generic", "PC 2000W");
        let sig = ShapeSignature::from_group(
            [0.28, 0.65],
            &[
                ([-0.14, -0.32], [0.14, -0.32]),
                ([0.14, -0.32], [0.14, 0.32]),
            ],
        );
        maps.record_shape(sig.clone(), "Generic", "Profile 714SX");
        maps.save_to_path(&path).expect("save mappings");

        let loaded = UserCatalogMappings::load_from_path(&path);
        let cat = vec![
            CatalogEntry {
                manufacturer: "Generic".into(),
                model: "Dimmer".into(),
                mode: "8-bit".into(),
                fixture_type: viz_core::FixtureType::Dimmer,
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                gdtf: String::new(),
            },
            CatalogEntry {
                manufacturer: "Generic".into(),
                model: "PC 2000W".into(),
                mode: "8-bit".into(),
                fixture_type: viz_core::FixtureType::Dimmer,
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                gdtf: String::new(),
            },
            CatalogEntry {
                manufacturer: "Generic".into(),
                model: "Profile 714SX".into(),
                mode: "8-bit".into(),
                fixture_type: viz_core::FixtureType::Dimmer,
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                gdtf: String::new(),
            },
        ];

        assert_eq!(
            loaded.find_in_catalog(&["my_custom_sym".into()], None, &cat),
            Some(1)
        );
        let near_sig = ShapeSignature::from_group(
            [0.29, 0.64],
            &[
                ([-0.14, -0.32], [0.14, -0.32]),
                ([0.14, -0.32], [0.14, 0.32]),
            ],
        );
        assert_eq!(
            loaded.find_in_catalog(&["*U42".into()], Some(&near_sig), &cat),
            Some(2)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_mappings_remove_merge_and_clear() {
        let mut maps = UserCatalogMappings::default();
        maps.record_name("PAR64", "Generic", "PAR 64 CP60 (VNSP)");
        let sig1 = ShapeSignature::from_group([0.28, 0.65], &[]);
        let sig2 = ShapeSignature::from_group([1.00, 0.12], &[]);
        maps.record_shape(sig1.clone(), "Generic", "Profile 714SX");
        maps.record_shape(sig2.clone(), "Generic", "LED Bar RGBW");

        assert!(maps.remove_name("PAR 64"));
        assert!(!maps.remove_name("PAR 64"));
        assert!(maps.remove_matching_shape(&sig1));
        assert_eq!(maps.by_shape.len(), 1);
        assert!(maps.remove_shape_at(0));
        assert!(!maps.remove_shape_at(0));

        let mut other = UserCatalogMappings::default();
        other.record_name("PC1000", "Generic", "PC 1000W");
        other.record_shape(sig2, "Generic", "LED Bar RGBW");
        maps.merge_from(other);
        assert_eq!(maps.by_name.len(), 1);
        assert_eq!(maps.by_shape.len(), 1);

        maps.clear();
        assert!(maps.by_name.is_empty());
        assert!(maps.by_shape.is_empty());
    }

    #[test]
    fn olc_config_dir_resolves_per_platform() {
        assert_eq!(
            resolve_config_dir("linux", Some("/custom/xdg"), None, None, Some("/home/u")),
            Some(PathBuf::from("/custom/xdg").join("olc"))
        );
        assert_eq!(
            resolve_config_dir("linux", Some("   "), None, None, Some("/home/u")),
            Some(PathBuf::from("/home/u").join(".config").join("olc"))
        );
        assert_eq!(
            resolve_config_dir("macos", None, None, None, Some("/Users/u")),
            Some(
                PathBuf::from("/Users/u")
                    .join("Library")
                    .join("Application Support")
                    .join("olc")
            )
        );
        assert_eq!(
            resolve_config_dir("macos", Some("/opt/cfg"), None, None, Some("/Users/u")),
            Some(PathBuf::from("/opt/cfg").join("olc"))
        );
        assert_eq!(
            resolve_config_dir(
                "windows",
                None,
                Some("C:\\Users\\u\\AppData\\Roaming"),
                Some("C:\\Users\\u"),
                None
            ),
            Some(PathBuf::from("C:\\Users\\u\\AppData\\Roaming").join("olc"))
        );
        assert_eq!(
            resolve_config_dir("windows", None, None, Some("C:\\Users\\u"), None),
            Some(
                PathBuf::from("C:\\Users\\u")
                    .join("AppData")
                    .join("Roaming")
                    .join("olc")
            )
        );
    }
}
