//! Ordered channel selection groups (`#1, #2, ...`).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

/// Ordered list of channel numbers saved under an index and label.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Group {
    pub index: u32,
    pub text: String,
    pub channels: Vec<u32>,
}

impl Group {
    /// Reverse selection order in place.
    pub fn reverse(&mut self) {
        self.channels.reverse();
    }

    /// Sort channels in ascending numerical order.
    pub fn sort(&mut self) {
        self.channels.sort_unstable();
    }

    /// Remove duplicate channels while preserving first-seen selection order.
    pub fn dedup_preserve_order(&mut self) {
        let mut seen = HashSet::new();
        self.channels.retain(|ch| seen.insert(*ch));
    }
}

/// Registry of [`Group`] entries indexed by group number.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GroupManager {
    groups: BTreeMap<u32, Group>,
}

impl GroupManager {
    /// Create an empty group manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace a group.
    pub fn insert(&mut self, group: Group) -> Option<Group> {
        self.groups.insert(group.index, group)
    }

    /// Retrieve a group by index.
    pub fn get(&self, index: u32) -> Option<&Group> {
        self.groups.get(&index)
    }

    /// Mutably retrieve a group by index.
    pub fn get_mut(&mut self, index: u32) -> Option<&mut Group> {
        self.groups.get_mut(&index)
    }

    /// Remove a group by index.
    pub fn remove(&mut self, index: u32) -> Option<Group> {
        self.groups.remove(&index)
    }

    /// Iterate over `(index, group)` pairs in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = (&u32, &Group)> {
        self.groups.iter()
    }

    /// Return the number of stored groups.
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    /// Return `true` if no groups are stored.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_preserves_order_and_reverses() {
        let mut g = Group {
            index: 1,
            text: "Front Wash".into(),
            channels: vec![3, 1, 2, 1],
        };
        g.dedup_preserve_order();
        assert_eq!(g.channels, vec![3, 1, 2]);
        g.reverse();
        assert_eq!(g.channels, vec![2, 1, 3]);
        g.sort();
        assert_eq!(g.channels, vec![1, 2, 3]);
    }
}
