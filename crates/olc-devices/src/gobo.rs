//! Gobo asset storage and searchable gobo library.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Detected gobo image asset format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoboFormat {
    Png,
    Svg,
    Raw,
}

/// Single custom or built-in gobo image asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoboAsset {
    pub id: String,
    pub name: String,
    pub image_bytes: Vec<u8>,
}

impl GoboAsset {
    /// Load a gobo asset from disk (`PNG` or `SVG`).
    pub fn from_file(
        id: impl Into<String>,
        name: impl Into<String>,
        path: &std::path::Path,
    ) -> std::io::Result<Self> {
        let image_bytes = std::fs::read(path)?;
        Ok(Self {
            id: id.into(),
            name: name.into(),
            image_bytes,
        })
    }

    /// Detect the asset's image format from magic bytes / XML header.
    pub fn format(&self) -> GoboFormat {
        if self.image_bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            GoboFormat::Png
        } else if self
            .image_bytes
            .windows(4)
            .take(64)
            .any(|w| w.eq_ignore_ascii_case(b"<svg"))
        {
            GoboFormat::Svg
        } else {
            GoboFormat::Raw
        }
    }

    /// Generate a deterministic `size x size` RGBA8 thumbnail preview for UI rendering.
    pub fn thumbnail_rgba(&self, size: usize) -> Vec<u8> {
        let dim = size.max(8);
        let mut rgba = vec![0u8; dim * dim * 4];
        let center = (dim as f32 - 1.0) * 0.5;
        let radius = dim as f32 * 0.42;
        let seed = self.id.bytes().fold(0u32, |acc, b| {
            acc.wrapping_mul(31).wrapping_add(u32::from(b))
        });
        let spokes = 4.0 + (seed % 5) as f32;
        let is_svg = self.format() == GoboFormat::Svg;

        for y in 0..dim {
            for x in 0..dim {
                let dx = x as f32 - center;
                let dy = y as f32 - center;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = (y * dim + x) * 4;
                if dist <= radius {
                    let angle = dy.atan2(dx);
                    let ring = (dist / radius * std::f32::consts::PI * 2.0).cos();
                    let star = (angle * spokes).cos();
                    let lit = if is_svg {
                        star > 0.1 || dist < radius * 0.28
                    } else {
                        (star * 0.5 + ring * 0.5) > -0.1
                    };
                    let v = if lit { 235 } else { 32 };
                    rgba[idx] = v;
                    rgba[idx + 1] = v;
                    rgba[idx + 2] = v;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx + 3] = 0;
                }
            }
        }
        rgba
    }
}

/// Registry of [`GoboAsset`] entries indexed by ID.
#[derive(Debug, Clone, Default)]
pub struct GoboLibrary {
    assets: BTreeMap<String, GoboAsset>,
}

impl GoboLibrary {
    /// Create an empty gobo library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace a gobo asset.
    pub fn insert(&mut self, asset: GoboAsset) -> Option<GoboAsset> {
        self.assets.insert(asset.id.clone(), asset)
    }

    /// Retrieve a gobo asset by ID.
    pub fn get(&self, id: &str) -> Option<&GoboAsset> {
        self.assets.get(id)
    }

    /// Remove a gobo asset by ID.
    pub fn remove(&mut self, id: &str) -> Option<GoboAsset> {
        self.assets.remove(id)
    }

    /// Return the number of stored gobo assets.
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Return `true` if no gobo assets are stored.
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gobo_library_crud_works() {
        let mut lib = GoboLibrary::new();
        assert!(lib.is_empty());
        lib.insert(GoboAsset {
            id: "star".into(),
            name: "Star".into(),
            image_bytes: vec![0x89, b'P', b'N', b'G'],
        });
        assert_eq!(lib.len(), 1);
        assert_eq!(lib.get("star").map(|g| g.name.as_str()), Some("Star"));
        assert_eq!(
            lib.get("star").map(GoboAsset::format),
            Some(GoboFormat::Png)
        );
        let thumb = lib.get("star").expect("star").thumbnail_rgba(16);
        assert_eq!(thumb.len(), 16 * 16 * 4);
        let svg_asset = GoboAsset {
            id: "ring".into(),
            name: "Ring".into(),
            image_bytes: b"<svg viewBox=\"0 0 10 10\"></svg>".to_vec(),
        };
        assert_eq!(svg_asset.format(), GoboFormat::Svg);
        assert!(lib.remove("star").is_some());
        assert!(lib.is_empty());
    }
}
