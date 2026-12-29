//! Raw DMX512 universe frame storage and diffing utilities.

/// Standard DMX512 universe slot count.
pub const NUM_CHANNELS: usize = 512;

/// Fixed-size 512-channel DMX512 frame buffer.
pub type DmxFrame = [u8; NUM_CHANNELS];

/// Mutable DMX512 universe buffer with zero-allocation updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmxUniverse {
    id: u16,
    data: DmxFrame,
}

impl DmxUniverse {
    /// Create a zeroed DMX universe with the given 0-based or 1-based `id`.
    pub fn new(id: u16) -> Self {
        Self {
            id,
            data: [0; NUM_CHANNELS],
        }
    }

    /// Return the universe identifier.
    pub fn id(&self) -> u16 {
        self.id
    }

    /// Read a single 0-based channel (`0..512`). Returns `None` if out of range.
    pub fn channel(&self, ch: usize) -> Option<u8> {
        self.data.get(ch).copied()
    }

    /// Set a single 0-based channel (`0..512`), ignoring out-of-bounds indices.
    pub fn set_channel(&mut self, ch: usize, val: u8) {
        if let Some(slot) = self.data.get_mut(ch) {
            *slot = val;
        }
    }

    /// Apply multiple `(channel_index, value)` updates.
    pub fn set_channels<I>(&mut self, channels: I)
    where
        I: IntoIterator<Item = (usize, u8)>,
    {
        for (ch, val) in channels {
            self.set_channel(ch, val);
        }
    }

    /// Fill every channel in the universe with `val`.
    pub fn set_all(&mut self, val: u8) {
        self.data.fill(val);
    }

    /// Copy an entire 512-byte frame into this universe without allocating.
    pub fn apply_frame(&mut self, frame: &DmxFrame) {
        self.data.copy_from_slice(frame);
    }

    /// Reset all 512 channels to zero.
    pub fn blackout(&mut self) {
        self.data.fill(0);
    }

    /// Immutable view of all 512 DMX channels.
    pub fn as_slice(&self) -> &DmxFrame {
        &self.data
    }

    /// Mutable view of all 512 DMX channels.
    pub fn as_mut_slice(&mut self) -> &mut DmxFrame {
        &mut self.data
    }

    /// Return a copy of the current 512-byte frame.
    pub fn snapshot(&self) -> DmxFrame {
        self.data
    }

    /// Return 0-based channel indices whose values differ from `other`.
    pub fn diff(&self, other: &DmxFrame) -> Vec<usize> {
        self.data
            .iter()
            .zip(other.iter())
            .enumerate()
            .filter_map(|(idx, (a, b))| if a == b { None } else { Some(idx) })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn universe_operations_and_diff() {
        let mut u = DmxUniverse::new(1);
        assert_eq!(u.id(), 1);
        assert_eq!(u.channel(0), Some(0));
        assert_eq!(u.channel(512), None);

        u.set_channel(0, 255);
        u.set_channel(511, 128);
        u.set_channel(999, 42);
        assert_eq!(u.channel(0), Some(255));
        assert_eq!(u.channel(511), Some(128));

        let prev = [0u8; NUM_CHANNELS];
        assert_eq!(u.diff(&prev), vec![0, 511]);

        u.set_channels([(10, 77), (20, 88)]);
        assert_eq!(u.channel(10), Some(77));
        assert_eq!(u.channel(20), Some(88));

        let snap = u.snapshot();
        u.set_all(12);
        assert_eq!(u.channel(0), Some(12));
        u.apply_frame(&snap);
        assert_eq!(u.channel(0), Some(255));

        u.blackout();
        assert_eq!(u.as_slice(), &[0u8; NUM_CHANNELS]);
    }
}
