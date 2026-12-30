//! Independent knobs and buttons bypassing normal sequence tracking.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Control type of an independent master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndependentType {
    Knob,
    Button,
}

/// Independent channel/level controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Independent {
    pub index: u32,
    pub kind: IndependentType,
    pub text: String,
    pub level: f32,
    pub channels: BTreeMap<u32, f32>,
}

/// Registry of [`Independent`] controllers indexed by ID.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct IndependentManager {
    items: BTreeMap<u32, Independent>,
}

impl IndependentManager {
    /// Create an empty independent manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace an independent controller.
    pub fn insert(&mut self, item: Independent) -> Option<Independent> {
        self.items.insert(item.index, item)
    }

    /// Retrieve an independent controller by index.
    pub fn get(&self, index: u32) -> Option<&Independent> {
        self.items.get(&index)
    }

    /// Retrieve a mutable reference to an independent controller by index.
    pub fn get_mut(&mut self, index: u32) -> Option<&mut Independent> {
        self.items.get_mut(&index)
    }

    /// Remove an independent controller by index.
    pub fn remove(&mut self, index: u32) -> Option<Independent> {
        self.items.remove(&index)
    }

    /// Return the number of registered independents.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Return `true` if no independents are registered.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Iterate over all registered independents in index order.
    pub fn iter(&self) -> impl Iterator<Item = (&u32, &Independent)> {
        self.items.iter()
    }

    /// Mutably iterate over all registered independents in index order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&u32, &mut Independent)> {
        self.items.iter_mut()
    }
}
