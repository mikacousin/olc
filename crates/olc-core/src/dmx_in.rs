//! DMX-In hardware receive routing into [`CoreApp`](crate::CoreApp) channels, faders, and cues.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Target action triggered by an incoming DMX-In slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DmxInAction {
    Channel(u32),
    Fader { page: u16, slot: u16 },
    GrandMaster,
    GoSequence(u32),
}

/// Mapping from a 1-based `(universe, address)` DMX-In slot to a console action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmxInMapping {
    pub universe: u16,
    pub address: u16,
    pub action: DmxInAction,
}

/// Stateful DMX-In router with rising-edge detection for trigger actions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmxInRouter {
    mappings: Vec<DmxInMapping>,
    #[serde(skip)]
    prev_values: BTreeMap<(u16, u16), u8>,
}

impl DmxInRouter {
    /// Create an empty DMX-In router.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace all DMX-In mappings (preserving edge-detection state only for matching keys).
    pub fn replace_mappings(&mut self, mappings: Vec<DmxInMapping>) {
        self.mappings = mappings
            .into_iter()
            .filter(|m| (1..=512).contains(&m.address))
            .collect();
    }

    /// Add or replace a mapping for `(universe, address)`.
    pub fn set_mapping(&mut self, mapping: DmxInMapping) {
        if !(1..=512).contains(&mapping.address) {
            return;
        }
        self.mappings
            .retain(|m| !(m.universe == mapping.universe && m.address == mapping.address));
        self.mappings.push(mapping);
    }

    /// Remove any mapping bound to `(universe, address)`.
    pub fn remove_mapping(&mut self, universe: u16, address: u16) {
        self.mappings
            .retain(|m| !(m.universe == universe && m.address == address));
    }

    /// Return all active DMX-In mappings.
    pub fn mappings(&self) -> &[DmxInMapping] {
        &self.mappings
    }

    /// Evaluate `frame` for `universe` and return `(action, raw_value, rising_edge)` events.
    pub fn process_frame(
        &mut self,
        universe: u16,
        frame: &[u8; 512],
    ) -> Vec<(DmxInAction, u8, bool)> {
        let mut events = Vec::new();
        for m in &self.mappings {
            if m.universe != universe {
                continue;
            }
            let idx = usize::from(m.address - 1);
            let val = frame[idx];
            let prev = self
                .prev_values
                .insert((universe, m.address), val)
                .unwrap_or(0);
            if val != prev {
                let rising = prev < 128 && val >= 128;
                events.push((m.action, val, rising));
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreApp;
    use olc_show::{Cue, Step};

    #[test]
    fn dmx_in_routes_channels_faders_gm_and_rising_edge_go() {
        let mut core = CoreApp::default();
        if let Some(seq) = core.show.sequences.get_mut(&1) {
            seq.insert_step(Step::new(Cue::new(1, 1.0, "Q1"), 0.0, 0.0));
        }

        core.dmx_in.set_mapping(DmxInMapping {
            universe: 1,
            address: 1,
            action: DmxInAction::Channel(5),
        });
        core.dmx_in.set_mapping(DmxInMapping {
            universe: 1,
            address: 2,
            action: DmxInAction::Fader { page: 1, slot: 1 },
        });
        core.dmx_in.set_mapping(DmxInMapping {
            universe: 1,
            address: 3,
            action: DmxInAction::GrandMaster,
        });
        core.dmx_in.set_mapping(DmxInMapping {
            universe: 1,
            address: 4,
            action: DmxInAction::GoSequence(1),
        });

        let mut frame = [0u8; 512];
        frame[0] = 255;
        frame[1] = 128;
        frame[2] = 204;
        frame[3] = 200;

        let applied = core.apply_dmx_in_frame(1, &frame);
        assert_eq!(applied, 4);
        assert_eq!(core.live.intensity(5), Some(1.0));
        assert!(
            (core
                .show
                .faders
                .pages
                .get(&1)
                .and_then(|p| p.get(&1))
                .map_or(0.0, |f| f.level)
                - (128.0 / 255.0))
                .abs()
                < 1e-4
        );
        assert!((core.show.grand_master - (204.0 / 255.0)).abs() < 1e-4);
        assert_eq!(
            core.runners[&1].current_cue_number(&core.show.sequences[&1]),
            Some(1.0)
        );

        // Second identical frame should not re-trigger GoSequence
        assert_eq!(core.apply_dmx_in_frame(1, &frame), 0);
    }

    #[test]
    fn dmx_in_router_replace_mappings_filters_invalid_addresses() {
        let mut router = DmxInRouter::new();
        router.replace_mappings(vec![
            DmxInMapping {
                universe: 2,
                address: 0,
                action: DmxInAction::GrandMaster,
            },
            DmxInMapping {
                universe: 2,
                address: 15,
                action: DmxInAction::Fader { page: 1, slot: 3 },
            },
        ]);
        assert_eq!(router.mappings().len(), 1);
        assert_eq!(router.mappings()[0].address, 15);
    }
}
