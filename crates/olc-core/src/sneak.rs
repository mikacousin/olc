//! Timed `SNEAK TIME N` fade-back manager for manual programmer overrides.

use crate::live_state::LiveParameterState;

/// Active timed sneak transition interpolating a channel's manual override back to playback/zero.
#[derive(Debug, Clone, PartialEq)]
pub struct SneakTransition {
    pub channel: u32,
    pub start_level: f32,
    pub target_level: f32,
    pub duration: f32,
    pub elapsed: f32,
}

/// Manages active timed sneak transitions ticked on [`CoreApp::tick`](crate::CoreApp::tick).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SneakManager {
    transitions: Vec<SneakTransition>,
}

impl SneakManager {
    /// Create an empty sneak manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Schedule timed sneak transitions for `(channel, start_level, target_level)` over `duration` seconds.
    pub fn start(&mut self, channels: &[(u32, f32, f32)], duration: f32) {
        let dur = duration.max(0.01);
        for &(ch, start_level, target_level) in channels {
            self.transitions.retain(|t| t.channel != ch);
            self.transitions.push(SneakTransition {
                channel: ch,
                start_level: start_level.clamp(0.0, 1.0),
                target_level: target_level.clamp(0.0, 1.0),
                duration: dur,
                elapsed: 0.0,
            });
        }
    }

    /// Advance all active sneak transitions by `dt` seconds, releasing channels once complete.
    pub fn tick(&mut self, dt: f32, live: &mut LiveParameterState) {
        if self.transitions.is_empty() || dt <= 0.0 {
            return;
        }
        let mut completed = Vec::new();
        for tr in &mut self.transitions {
            tr.elapsed += dt;
            let frac = (tr.elapsed / tr.duration).clamp(0.0, 1.0);
            if frac >= 1.0 {
                completed.push(tr.channel);
            } else {
                let val = tr.start_level + (tr.target_level - tr.start_level) * frac;
                live.set_intensity(tr.channel, val);
            }
        }
        if !completed.is_empty() {
            for ch in &completed {
                live.clear_channel(*ch);
            }
            self.transitions.retain(|t| !completed.contains(&t.channel));
        }
    }

    /// Return `true` if at least one timed sneak is currently running.
    pub fn is_active(&self) -> bool {
        !self.transitions.is_empty()
    }

    /// Cancel all pending sneak transitions.
    pub fn clear(&mut self) {
        self.transitions.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_sneak_interpolates_then_releases_manual_override() {
        let mut live = LiveParameterState::new();
        live.set_intensity(1, 0.8);
        live.set_attr(1, "pan", 0.7);

        let mut sneak = SneakManager::new();
        sneak.start(&[(1, 0.8, 0.0)], 2.0);
        assert!(sneak.is_active());

        sneak.tick(1.0, &mut live);
        assert!((live.intensity(1).unwrap_or(0.0) - 0.4).abs() < 1e-4);

        sneak.tick(1.0, &mut live);
        assert!(!sneak.is_active());
        assert!(!live.has_manual(1));
    }
}
