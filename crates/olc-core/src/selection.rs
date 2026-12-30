//! Ordered channel selection manager (`SelectionManager`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Maintains an ordered, deduplicated list of selected channel numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionManager {
    channels: Vec<u32>,
    cursor: Option<usize>,
}

impl SelectionManager {
    /// Create an empty selection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the current selection with `channels`, preserving order and removing duplicates.
    pub fn select(&mut self, channels: impl IntoIterator<Item = u32>) {
        self.channels.clear();
        self.cursor = None;
        self.add(channels);
    }

    /// Append unseen channels to the current selection in iteration order.
    pub fn add(&mut self, channels: impl IntoIterator<Item = u32>) {
        let mut seen: HashSet<u32> = self.channels.iter().copied().collect();
        for ch in channels {
            if seen.insert(ch) {
                self.channels.push(ch);
            }
        }
    }

    /// Remove `channels` from the current selection.
    pub fn remove(&mut self, channels: impl IntoIterator<Item = u32>) {
        let to_remove: HashSet<u32> = channels.into_iter().collect();
        if to_remove.is_empty() {
            return;
        }
        self.channels.retain(|ch| !to_remove.contains(ch));
        if self.channels.is_empty() {
            self.cursor = None;
        } else if let Some(idx) = self.cursor
            && idx >= self.channels.len()
        {
            self.cursor = Some(self.channels.len() - 1);
        }
    }

    /// Clear all selected channels.
    pub fn clear(&mut self) {
        self.channels.clear();
        self.cursor = None;
    }

    /// Return `true` if no channels are selected.
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// Return the number of selected channels.
    pub fn len(&self) -> usize {
        self.channels.len()
    }

    /// Return selected channels in selection order.
    pub fn as_slice(&self) -> &[u32] {
        &self.channels
    }

    /// Return `true` if `channel` is currently selected.
    pub fn contains(&self, channel: u32) -> bool {
        self.channels.contains(&channel)
    }

    /// Step forward to the next channel in `available` (wrapping around) and select only it.
    pub fn next(&mut self, available: &[u32]) -> Option<u32> {
        if available.is_empty() {
            return None;
        }
        let target = match self.channels.last() {
            Some(current) => match available.iter().position(|ch| ch == current) {
                Some(pos) => available[(pos + 1) % available.len()],
                None => available[0],
            },
            None => available[0],
        };
        self.select([target]);
        self.cursor = Some(0);
        Some(target)
    }

    /// Step backward to the previous channel in `available` (wrapping around) and select only it.
    pub fn last(&mut self, available: &[u32]) -> Option<u32> {
        if available.is_empty() {
            return None;
        }
        let target = match self.channels.first() {
            Some(current) => match available.iter().position(|ch| ch == current) {
                Some(0) | None => available[available.len() - 1],
                Some(pos) => available[pos - 1],
            },
            None => available[available.len() - 1],
        };
        self.select([target]);
        self.cursor = Some(0);
        Some(target)
    }

    /// Keep only 1-based odd positions (indices 0, 2, 4, ...) from the current selection.
    pub fn odd(&mut self) {
        let mut idx = 0usize;
        self.channels.retain(|_| {
            let keep = idx % 2 == 0;
            idx += 1;
            keep
        });
        self.cursor = None;
    }

    /// Keep only 1-based even positions (indices 1, 3, 5, ...) from the current selection.
    pub fn even(&mut self) {
        let mut idx = 0usize;
        self.channels.retain(|_| {
            let keep = idx % 2 == 1;
            idx += 1;
            keep
        });
        self.cursor = None;
    }

    /// Replace the selection with all channels in `universe_channels` not currently selected.
    pub fn invert(&mut self, universe_channels: &[u32]) {
        let current: HashSet<u32> = self.channels.iter().copied().collect();
        let mut inverted = Vec::new();
        let mut seen = HashSet::new();
        for &ch in universe_channels {
            if !current.contains(&ch) && seen.insert(ch) {
                inverted.push(ch);
            }
        }
        self.channels = inverted;
        self.cursor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_add_and_remove_preserve_order_and_deduplicate() {
        let mut sel = SelectionManager::new();
        sel.select([5, 1, 5, 3]);
        assert_eq!(sel.as_slice(), &[5, 1, 3]);

        sel.add([1, 8, 3, 2]);
        assert_eq!(sel.as_slice(), &[5, 1, 3, 8, 2]);

        sel.remove([1, 8]);
        assert_eq!(sel.as_slice(), &[5, 3, 2]);
        assert!(sel.contains(3));
        assert!(!sel.contains(1));
    }

    #[test]
    fn odd_even_and_invert_filter_selection() {
        let mut odd_sel = SelectionManager::new();
        odd_sel.select([10, 20, 30, 40, 50]);
        odd_sel.odd();
        assert_eq!(odd_sel.as_slice(), &[10, 30, 50]);

        let mut even_sel = SelectionManager::new();
        even_sel.select([10, 20, 30, 40, 50]);
        even_sel.even();
        assert_eq!(even_sel.as_slice(), &[20, 40]);

        even_sel.invert(&[10, 20, 30, 40, 50]);
        assert_eq!(even_sel.as_slice(), &[10, 30, 50]);
    }

    #[test]
    fn next_and_last_wrap_around_available_channels() {
        let available = [1, 2, 5];
        let mut sel = SelectionManager::new();
        assert_eq!(sel.next(&available), Some(1));
        assert_eq!(sel.next(&available), Some(2));
        assert_eq!(sel.next(&available), Some(5));
        assert_eq!(sel.next(&available), Some(1));
        assert_eq!(sel.last(&available), Some(5));
        assert_eq!(sel.last(&available), Some(2));
        assert_eq!(sel.next(&[]), None);
    }
}
