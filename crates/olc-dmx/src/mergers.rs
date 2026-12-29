//! HTP (Highest Takes Precedence) and LTP (Latest Takes Precedence) DMX mergers.

use crate::universe::{DmxFrame, NUM_CHANNELS};

/// DMX merge strategy across multiple concurrent sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MergeMode {
    /// Highest value per channel wins.
    #[default]
    Htp,
    /// Most recently written value per channel wins.
    Ltp,
}

/// Merges `N` DMX sources according to the HTP rule (max per channel).
#[derive(Debug, Clone)]
pub struct HtpMerger {
    values: Vec<DmxFrame>,
}

impl HtpMerger {
    /// Create an HTP merger for `num_sources` independent source slots.
    pub fn new(num_sources: usize) -> Self {
        Self {
            values: vec![[0; NUM_CHANNELS]; num_sources],
        }
    }

    /// Write sparse `(channel, value)` updates for `source_id`.
    pub fn write<I>(&mut self, source_id: usize, channels: I)
    where
        I: IntoIterator<Item = (usize, u8)>,
    {
        let Some(buf) = self.values.get_mut(source_id) else {
            return;
        };
        for (ch, val) in channels {
            if let Some(slot) = buf.get_mut(ch) {
                *slot = val;
            }
        }
    }

    /// Write a full 512-byte DMX frame for `source_id`.
    pub fn write_universe(&mut self, source_id: usize, frame: &DmxFrame) {
        if let Some(buf) = self.values.get_mut(source_id) {
            buf.copy_from_slice(frame);
        }
    }

    /// Compute the merged output into `out` without allocating.
    pub fn output(&self, out: &mut DmxFrame) {
        out.fill(0);
        for src in &self.values {
            for (dst, &val) in out.iter_mut().zip(src.iter()) {
                if val > *dst {
                    *dst = val;
                }
            }
        }
    }

    /// Return the merged 512-byte DMX frame.
    pub fn merged(&self) -> DmxFrame {
        let mut out = [0; NUM_CHANNELS];
        self.output(&mut out);
        out
    }
}

/// Merges `N` DMX sources according to the LTP rule (latest write per channel wins).
#[derive(Debug, Clone)]
pub struct LtpMerger {
    values: Vec<DmxFrame>,
    stamps: Vec<[u64; NUM_CHANNELS]>,
    seq: u64,
}

impl LtpMerger {
    /// Create an LTP merger for `num_sources` independent source slots.
    pub fn new(num_sources: usize) -> Self {
        Self {
            values: vec![[0; NUM_CHANNELS]; num_sources],
            stamps: vec![[0; NUM_CHANNELS]; num_sources],
            seq: 0,
        }
    }

    /// Write sparse `(channel, value)` updates for `source_id`.
    pub fn write<I>(&mut self, source_id: usize, channels: I)
    where
        I: IntoIterator<Item = (usize, u8)>,
    {
        if source_id >= self.values.len() {
            return;
        }
        self.seq = self.seq.saturating_add(1);
        let stamp = self.seq;
        let buf = &mut self.values[source_id];
        let ts = &mut self.stamps[source_id];
        for (ch, val) in channels {
            if let (Some(slot), Some(t)) = (buf.get_mut(ch), ts.get_mut(ch)) {
                *slot = val;
                *t = stamp;
            }
        }
    }

    /// Write a full 512-byte DMX frame for `source_id`.
    pub fn write_universe(&mut self, source_id: usize, frame: &DmxFrame) {
        if source_id >= self.values.len() {
            return;
        }
        self.seq = self.seq.saturating_add(1);
        let stamp = self.seq;
        self.values[source_id].copy_from_slice(frame);
        self.stamps[source_id].fill(stamp);
    }

    /// Compute the merged output into `out` without allocating.
    pub fn output(&self, out: &mut DmxFrame) {
        out.fill(0);
        let mut best_stamp = [0u64; NUM_CHANNELS];
        for (src_vals, src_stamps) in self.values.iter().zip(self.stamps.iter()) {
            for ch in 0..NUM_CHANNELS {
                if src_stamps[ch] > best_stamp[ch] {
                    best_stamp[ch] = src_stamps[ch];
                    out[ch] = src_vals[ch];
                }
            }
        }
    }

    /// Return the merged 512-byte DMX frame.
    pub fn merged(&self) -> DmxFrame {
        let mut out = [0; NUM_CHANNELS];
        self.output(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn htp_merger_picks_highest_per_channel() {
        let mut m = HtpMerger::new(2);
        m.write(0, [(0, 100), (1, 200)]);
        m.write(1, [(0, 150), (1, 50)]);
        let out = m.merged();
        assert_eq!(out[0], 150);
        assert_eq!(out[1], 200);
        assert_eq!(out[2], 0);
    }

    #[test]
    fn ltp_merger_picks_most_recent_write_per_channel() {
        let mut m = LtpMerger::new(2);
        m.write(0, [(0, 200), (1, 120)]);
        m.write(1, [(0, 40)]);
        let out = m.merged();
        assert_eq!(out[0], 40);
        assert_eq!(out[1], 120);

        let mut frame = [0u8; NUM_CHANNELS];
        frame[1] = 10;
        m.write_universe(1, &frame);
        let out2 = m.merged();
        assert_eq!(out2[1], 10);
    }
}
