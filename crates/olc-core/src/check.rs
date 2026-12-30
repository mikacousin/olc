//! Step-by-step `CHANNEL CHECK` and `ADDRESS CHECK` runtime state.

/// Active check mode target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CheckMode {
    Channel {
        current: u32,
        level: f32,
    },
    Address {
        universe: u16,
        address: u16,
        level: f32,
    },
}

/// Manages `CHANNEL CHECK` / `ADDRESS CHECK` stepping (`NEXT` / `LAST`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CheckState {
    pub active: Option<CheckMode>,
}

impl CheckState {
    /// Start channel check at `ch` (clamped `>= 1`) with normalized `level`.
    pub fn start_channel(&mut self, ch: u32, level: f32) {
        self.active = Some(CheckMode::Channel {
            current: ch.max(1),
            level: level.clamp(0.0, 1.0),
        });
    }

    /// Start DMX address check at `(universe, address)`.
    pub fn start_address(&mut self, universe: u16, address: u16, level: f32) {
        self.active = Some(CheckMode::Address {
            universe: universe.max(1),
            address: address.clamp(1, 512),
            level: level.clamp(0.0, 1.0),
        });
    }

    /// Advance to the next channel or DMX address.
    pub fn step_next(&mut self) -> Option<CheckMode> {
        self.active = match self.active? {
            CheckMode::Channel { current, level } => Some(CheckMode::Channel {
                current: current.saturating_add(1),
                level,
            }),
            CheckMode::Address {
                mut universe,
                mut address,
                level,
            } => {
                if address >= 512 {
                    universe = universe.saturating_add(1);
                    address = 1;
                } else {
                    address += 1;
                }
                Some(CheckMode::Address {
                    universe,
                    address,
                    level,
                })
            }
        };
        self.active
    }

    /// Step back to the previous channel or DMX address.
    pub fn prev(&mut self) -> Option<CheckMode> {
        self.active = match self.active? {
            CheckMode::Channel { current, level } => Some(CheckMode::Channel {
                current: current.saturating_sub(1).max(1),
                level,
            }),
            CheckMode::Address {
                mut universe,
                mut address,
                level,
            } => {
                if address <= 1 {
                    if universe > 1 {
                        universe -= 1;
                        address = 512;
                    }
                } else {
                    address -= 1;
                }
                Some(CheckMode::Address {
                    universe,
                    address,
                    level,
                })
            }
        };
        self.active
    }

    /// Exit check mode.
    pub fn stop(&mut self) {
        self.active = None;
    }

    /// Format a compact UI badge when check mode is active.
    pub fn badge_label(&self) -> Option<String> {
        match self.active? {
            CheckMode::Channel { current, .. } => Some(format!("CHECK #{current}")),
            CheckMode::Address {
                universe, address, ..
            } => Some(format!("CHECK {universe}/{address}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_channel_and_address_check_forward_and_back() {
        let mut chk = CheckState::default();
        chk.start_channel(5, 0.7);
        assert_eq!(chk.badge_label().as_deref(), Some("CHECK #5"));
        chk.step_next();
        assert_eq!(chk.badge_label().as_deref(), Some("CHECK #6"));
        chk.prev();
        assert_eq!(chk.badge_label().as_deref(), Some("CHECK #5"));

        chk.start_address(1, 512, 1.0);
        chk.step_next();
        assert_eq!(chk.badge_label().as_deref(), Some("CHECK 2/1"));
        chk.prev();
        assert_eq!(chk.badge_label().as_deref(), Some("CHECK 1/512"));
        chk.stop();
        assert!(chk.badge_label().is_none());
    }
}
