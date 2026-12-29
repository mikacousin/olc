//! ANSI E1.31 multi-source priority and HTP/LTP merger.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::mergers::MergeMode;
use crate::universe::{DmxFrame, NUM_CHANNELS};

/// Default E1.31 source loss timeout (2.5 seconds per standard).
pub const SOURCE_TIMEOUT: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone)]
struct SacnSource {
    priority: u8,
    data: DmxFrame,
    last_seen: Instant,
    update_seq: u64,
    terminated: bool,
}

/// Merges multiple sACN sources on a single universe using E1.31 priority and HTP/LTP.
#[derive(Debug, Clone)]
pub struct SacnMerger {
    mode: MergeMode,
    sources: HashMap<[u8; 16], SacnSource>,
    seq: u64,
}

impl SacnMerger {
    /// Create a new sACN merger with the given tie-breaking [`MergeMode`].
    pub fn new(mode: MergeMode) -> Self {
        Self {
            mode,
            sources: HashMap::new(),
            seq: 0,
        }
    }

    /// Update or terminate a source identified by its 16-byte `cid` at `now`.
    pub fn update_at(
        &mut self,
        cid: [u8; 16],
        priority: u8,
        data: &[u8],
        terminated: bool,
        now: Instant,
    ) {
        if terminated {
            self.sources.remove(&cid);
            return;
        }
        self.seq = self.seq.saturating_add(1);
        let mut frame = [0u8; NUM_CHANNELS];
        let copy_len = data.len().min(NUM_CHANNELS);
        frame[..copy_len].copy_from_slice(&data[..copy_len]);

        self.sources.insert(
            cid,
            SacnSource {
                priority,
                data: frame,
                last_seen: now,
                update_seq: self.seq,
                terminated: false,
            },
        );
    }

    /// Update or terminate a source using [`Instant::now`].
    pub fn update(&mut self, cid: [u8; 16], priority: u8, data: &[u8], terminated: bool) {
        self.update_at(cid, priority, data, terminated, Instant::now());
    }

    /// Remove sources that have exceeded [`SOURCE_TIMEOUT`] at `now`.
    pub fn prune_expired(&mut self, now: Instant) {
        self.sources.retain(|_, src| {
            !src.terminated && now.duration_since(src.last_seen) <= SOURCE_TIMEOUT
        });
    }

    /// Return the number of currently tracked active sources.
    pub fn active_source_count(&mut self, now: Instant) -> usize {
        self.prune_expired(now);
        self.sources.len()
    }

    /// Merge all active highest-priority sources into a 512-byte DMX frame.
    pub fn merge(&mut self, now: Instant) -> DmxFrame {
        self.prune_expired(now);
        let mut out = [0u8; NUM_CHANNELS];
        let Some(max_prio) = self.sources.values().map(|s| s.priority).max() else {
            return out;
        };

        match self.mode {
            MergeMode::Htp => {
                for src in self.sources.values().filter(|s| s.priority == max_prio) {
                    for (dst, &val) in out.iter_mut().zip(src.data.iter()) {
                        if val > *dst {
                            *dst = val;
                        }
                    }
                }
            }
            MergeMode::Ltp => {
                if let Some(latest) = self
                    .sources
                    .values()
                    .filter(|s| s.priority == max_prio)
                    .max_by_key(|s| s.update_seq)
                {
                    out.copy_from_slice(&latest.data);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_htp_ltp_and_expiration() {
        let t0 = Instant::now();
        let mut merger = SacnMerger::new(MergeMode::Htp);
        let cid_a = [1u8; 16];
        let cid_b = [2u8; 16];

        let mut d_a = [0u8; 512];
        d_a[0] = 100;
        d_a[1] = 200;
        let mut d_b = [0u8; 512];
        d_b[0] = 180;
        d_b[1] = 50;

        merger.update_at(cid_a, 100, &d_a, false, t0);
        merger.update_at(cid_b, 100, &d_b, false, t0);
        let out = merger.merge(t0);
        assert_eq!(out[0], 180);
        assert_eq!(out[1], 200);

        // Higher priority wins exclusively
        merger.update_at(cid_b, 150, &d_b, false, t0);
        let out_prio = merger.merge(t0);
        assert_eq!(out_prio[0], 180);
        assert_eq!(out_prio[1], 50);

        // Stream termination removes source immediately
        merger.update_at(cid_b, 150, &d_b, true, t0);
        let out_term = merger.merge(t0);
        assert_eq!(out_term[0], 100);
        assert_eq!(out_term[1], 200);

        // Expiration clears stale sources
        let out_exp = merger.merge(t0 + SOURCE_TIMEOUT + Duration::from_millis(1));
        assert_eq!(out_exp[0], 0);
        assert_eq!(
            merger.active_source_count(t0 + SOURCE_TIMEOUT + Duration::from_millis(1)),
            0
        );
    }
}
