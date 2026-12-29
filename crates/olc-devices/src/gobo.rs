//! Gobo asset storage and searchable gobo library.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Single custom or built-in gobo image asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoboAsset {
    pub id: String,
    pub name: String,
    pub image_bytes: Vec<u8>,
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
        assert!(lib.remove("star").is_some());
        assert!(lib.is_empty());
    }
}
