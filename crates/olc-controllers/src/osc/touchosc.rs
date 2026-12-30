//! Bidirectional TouchOSC delta state synchronizer.

use std::collections::BTreeMap;

use olc_core::CoreApp;

use crate::osc::codec::{OscArg, OscMessage};

const EPS: f32 = 1e-3;

/// Tracks last-sent OSC state so only changed values are transmitted to TouchOSC clients.
#[derive(Debug, Clone, Default)]
pub struct TouchOscSync {
    last_gm: Option<f32>,
    last_blackout: Option<bool>,
    last_cue: Option<f64>,
    last_channels: BTreeMap<u32, f32>,
    last_faders: BTreeMap<(u16, u16), f32>,
}

impl TouchOscSync {
    /// Create a fresh synchronizer with empty cached state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Clear cached state so the next [`Self::diff_messages`] emits a full snapshot.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Compute OSC feedback messages for every state field changed since the previous call.
    pub fn diff_messages(&mut self, app: &CoreApp) -> Vec<OscMessage> {
        let mut out = Vec::new();

        let gm = app.show.grand_master;
        if self.last_gm.is_none_or(|prev| (prev - gm).abs() > EPS) {
            self.last_gm = Some(gm);
            out.push(OscMessage::new(
                "/olc/grand_master",
                vec![OscArg::Float(gm)],
            ));
        }

        if self.last_blackout != Some(app.blackout) {
            self.last_blackout = Some(app.blackout);
            out.push(OscMessage::new(
                "/olc/blackout",
                vec![OscArg::Bool(app.blackout)],
            ));
        }

        let cur_cue = app
            .show
            .sequences
            .get(&app.active_sequence)
            .and_then(|seq| {
                app.runners
                    .get(&app.active_sequence)
                    .and_then(|r| r.current_cue_number(seq))
            });
        if cur_cue != self.last_cue {
            self.last_cue = cur_cue;
            if let Some(cue) = cur_cue {
                out.push(OscMessage::new(
                    "/olc/status/cue",
                    vec![OscArg::Float(cue as f32)],
                ));
            }
        }

        let arb = app.arbitrate();
        for (&ch, &lvl) in &arb.channels {
            if self
                .last_channels
                .get(&ch)
                .is_none_or(|&prev| (prev - lvl).abs() > EPS)
            {
                self.last_channels.insert(ch, lvl);
                out.push(OscMessage::new(
                    format!("/olc/chan/{ch}"),
                    vec![OscArg::Float(lvl)],
                ));
            }
        }
        let dropped: Vec<u32> = self
            .last_channels
            .keys()
            .filter(|ch| !arb.channels.contains_key(ch))
            .copied()
            .collect();
        for ch in dropped {
            self.last_channels.remove(&ch);
            out.push(OscMessage::new(
                format!("/olc/chan/{ch}"),
                vec![OscArg::Float(0.0)],
            ));
        }

        let active_page = app.show.faders.active_page;
        if let Some(page_map) = app.show.faders.pages.get(&active_page) {
            for (&slot, fader) in page_map {
                let key = (active_page, slot);
                if self
                    .last_faders
                    .get(&key)
                    .is_none_or(|&prev| (prev - fader.level).abs() > EPS)
                {
                    self.last_faders.insert(key, fader.level);
                    out.push(OscMessage::new(
                        format!("/olc/fader/{active_page}/{slot}"),
                        vec![OscArg::Float(fader.level)],
                    ));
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
    fn emits_only_changed_deltas_after_initial_sync() {
        let mut app = CoreApp::default();
        app.execute("1 AT 50").expect("ch 1 at 50");

        let mut sync = TouchOscSync::new();
        let initial = sync.diff_messages(&app);
        assert!(initial.iter().any(|m| m.address == "/olc/grand_master"));
        assert!(initial.iter().any(|m| m.address == "/olc/blackout"));
        assert!(initial.iter().any(|m| m.address == "/olc/chan/1"));

        // Second call with no changes emits nothing
        assert!(sync.diff_messages(&app).is_empty());

        // Mutating blackout emits only /olc/blackout
        app.set_blackout(true);
        let delta = sync.diff_messages(&app);
        assert!(delta.iter().any(|m| m.address == "/olc/blackout"));
        assert!(delta.iter().any(|m| m.address == "/olc/chan/1"));
        assert!(!delta.iter().any(|m| m.address == "/olc/grand_master"));
    }
}
