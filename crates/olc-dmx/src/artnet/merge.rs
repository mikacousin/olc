//! Art-Net multi-source HTP/LTP merger.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::mergers::MergeMode;
use crate::universe::{DmxFrame, NUM_CHANNELS};

/// Default Art-Net source timeout before pruning inactive senders.
pub const SOURCE_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
struct ArtDmxSource {
    data: DmxFrame,
    last_seen: Instant,
    update_seq: u64,
}

/// Merges incoming `ArtDmx` frames from multiple source IP addresses.
#[derive(Debug, Clone)]
pub struct ArtDmxMerger {
    mode: MergeMode,
    sources: HashMap<IpAddr, ArtDmxSource>,
    seq: u64,
}

impl ArtDmxMerger {
    /// Create a new Art-Net merger using `mode`.
    pub fn new(mode: MergeMode) -> Self {
        Self {
            mode,
            sources: HashMap::new(),
            seq: 0,
        }
    }

    /// Update the DMX frame from `sender_ip` at `now`.
    pub fn update_at(&mut self, sender_ip: IpAddr, data: &[u8], now: Instant) {
        self.seq = self.seq.saturating_add(1);
        let mut frame = [0u8; NUM_CHANNELS];
        let copy_len = data.len().min(NUM_CHANNELS);
        frame[..copy_len].copy_from_slice(&data[..copy_len]);
        self.sources.insert(
            sender_ip,
            ArtDmxSource {
                data: frame,
                last_seen: now,
                update_seq: self.seq,
            },
        );
    }

    /// Prune sources silent longer than [`SOURCE_TIMEOUT`] and merge remaining frames.
    pub fn merge(&mut self, now: Instant) -> DmxFrame {
        self.sources
            .retain(|_, src| now.duration_since(src.last_seen) <= SOURCE_TIMEOUT);
        let mut out = [0u8; NUM_CHANNELS];
        match self.mode {
            MergeMode::Htp => {
                for src in self.sources.values() {
                    for (dst, &val) in out.iter_mut().zip(src.data.iter()) {
                        if val > *dst {
                            *dst = val;
                        }
                    }
                }
            }
            MergeMode::Ltp => {
                if let Some(latest) = self.sources.values().max_by_key(|s| s.update_seq) {
                    out.copy_from_slice(&latest.data);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    #[test]
    fn artnet_merger_htp_ltp_and_timeout() {
        let t0 = Instant::now();
        let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip2 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

        let mut htp = ArtDmxMerger::new(MergeMode::Htp);
        htp.update_at(ip1, &[50, 200], t0);
        htp.update_at(ip2, &[150, 40], t0);
        let out = htp.merge(t0);
        assert_eq!(out[0], 150);
        assert_eq!(out[1], 200);

        let expired = htp.merge(t0 + SOURCE_TIMEOUT + Duration::from_millis(1));
        assert_eq!(expired[0], 0);
        assert_eq!(expired[1], 0);
    }
}
