//! Patched device registry, collision detection, and DMX universe rendering.

use std::collections::{BTreeMap, HashMap};

use olc_devices::{ChannelType, DmxAddress, LightingDevice};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::curve::CurveManager;

/// Errors returned by [`PatchManager`] operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PatchError {
    #[error(
        "DMX collision on universe {universe}, address {address} (already patched to device {existing_device_id})"
    )]
    Collision {
        universe: u16,
        address: u16,
        existing_device_id: u32,
    },
    #[error("device {0} not found in patch")]
    DeviceNotFound(u32),
    #[error("device error: {0}")]
    Device(#[from] olc_devices::DeviceError),
}

/// Manages all patched [`LightingDevice`] instances and renders 512-byte DMX frames.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PatchManager {
    devices: BTreeMap<u32, LightingDevice>,
}

impl PatchManager {
    /// Create an empty patch manager.
    pub fn new() -> Self {
        Self::default()
    }

    fn occupied_slots_for(device: &LightingDevice) -> Result<Vec<DmxAddress>, PatchError> {
        let footprint = device.footprint();
        let mut slots = Vec::with_capacity(device.parts.len() * usize::from(footprint));
        for part in &device.parts {
            for offset in 0..footprint {
                let addr = part.address.offset(offset)?;
                slots.push(addr);
            }
        }
        Ok(slots)
    }

    /// Add `device` to the patch after checking for DMX address collisions.
    pub fn add_device(&mut self, device: LightingDevice) -> Result<(), PatchError> {
        let candidate_slots = Self::occupied_slots_for(&device)?;
        for (&existing_id, existing) in &self.devices {
            if existing_id == device.id {
                continue;
            }
            let existing_slots = Self::occupied_slots_for(existing)?;
            for addr in &candidate_slots {
                if existing_slots.contains(addr) {
                    return Err(PatchError::Collision {
                        universe: addr.universe,
                        address: addr.address,
                        existing_device_id: existing_id,
                    });
                }
            }
        }
        self.devices.insert(device.id, device);
        Ok(())
    }

    /// Remove and return a device by ID.
    pub fn remove_device(&mut self, device_id: u32) -> Option<LightingDevice> {
        self.devices.remove(&device_id)
    }

    /// Retrieve a device by ID.
    pub fn get(&self, device_id: u32) -> Option<&LightingDevice> {
        self.devices.get(&device_id)
    }

    /// Mutably retrieve a device by ID.
    pub fn get_mut(&mut self, device_id: u32) -> Option<&mut LightingDevice> {
        self.devices.get_mut(&device_id)
    }

    /// Return the device ID occupying `addr`, if any.
    pub fn owner_at(&self, addr: DmxAddress) -> Option<u32> {
        for (&id, dev) in &self.devices {
            if let Ok(slots) = Self::occupied_slots_for(dev)
                && slots.contains(&addr)
            {
                return Some(id);
            }
        }
        None
    }

    /// Iterate over `(device_id, device)` pairs in ascending ID order.
    pub fn iter(&self) -> impl Iterator<Item = (&u32, &LightingDevice)> {
        self.devices.iter()
    }

    /// Return the number of patched devices.
    pub fn len(&self) -> usize {
        self.devices.len()
    }

    /// Return `true` if no devices are patched.
    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// Render every active universe into a 512-byte DMX frame, applying part proportions and curves.
    pub fn render_universe_frames(&self, curves: &CurveManager) -> HashMap<u16, [u8; 512]> {
        let mut frames: HashMap<u16, [u8; 512]> = HashMap::new();
        for dev in self.devices.values() {
            let pan_val = dev
                .channel_by_type(ChannelType::Pan)
                .map(|c| c.normalized());
            let tilt_val = dev
                .channel_by_type(ChannelType::Tilt)
                .map(|c| c.normalized());
            for part in &dev.parts {
                let prop = part.proportion.clamp(0.0, 1.0);
                for ch in &dev.channels {
                    let mut norm = match ch.channel_type {
                        ChannelType::Pan if dev.swap_pan_tilt => {
                            tilt_val.unwrap_or_else(|| ch.normalized())
                        }
                        ChannelType::Tilt if dev.swap_pan_tilt => {
                            pan_val.unwrap_or_else(|| ch.normalized())
                        }
                        _ => ch.normalized(),
                    };
                    if (ch.channel_type == ChannelType::Pan && dev.invert_pan)
                        || (ch.channel_type == ChannelType::Tilt && dev.invert_tilt)
                    {
                        norm = 1.0 - norm;
                    }
                    let bytes = if ch.channel_type == ChannelType::Intensity {
                        let curved = curves.evaluate(part.curve_id, norm);
                        let mut scaled = ch.clone();
                        scaled.set_normalized(curved * prop);
                        scaled.to_dmx_bytes()
                    } else if (norm - ch.normalized()).abs() > 1e-6 {
                        let mut scaled = ch.clone();
                        scaled.set_normalized(norm);
                        scaled.to_dmx_bytes()
                    } else {
                        ch.to_dmx_bytes()
                    };
                    if let Some(fine_off) = ch.fine_offset
                        && bytes.len() >= 2
                    {
                        for (off, byte_val) in [(ch.offset, bytes[0]), (fine_off, bytes[1])] {
                            if let Ok(addr) = part.address.offset(off) {
                                let buf = frames.entry(addr.universe).or_insert([0u8; 512]);
                                let slot = addr.zero_based_slot();
                                if byte_val > buf[slot] {
                                    buf[slot] = byte_val;
                                }
                            }
                        }
                    } else {
                        for (byte_idx, byte_val) in bytes.into_iter().enumerate() {
                            if let Ok(addr) = part.address.offset(ch.offset + byte_idx as u16) {
                                let buf = frames.entry(addr.universe).or_insert([0u8; 512]);
                                let slot = addr.zero_based_slot();
                                if byte_val > buf[slot] {
                                    buf[slot] = byte_val;
                                }
                            }
                        }
                    }
                }
            }
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use olc_devices::builtin::{dimmer_definition, rgb_par_definition};

    use super::*;

    #[test]
    fn patch_detects_collisions_and_renders_with_curves() {
        let mut patch = PatchManager::new();
        let dim = dimmer_definition();
        let rgb = rgb_par_definition();

        let mut d1 = LightingDevice::from_definition(
            1,
            "Dim 1",
            &dim,
            None,
            Some(DmxAddress::new(1, 1).expect("a1")),
        )
        .expect("d1");
        d1.set_intensity(0.25);
        d1.parts[0].curve_id = 1; // SquareRoot: sqrt(0.25) = 0.5 -> ~128
        patch.add_device(d1).expect("add d1");

        let d2_collide = LightingDevice::from_definition(
            2,
            "PAR collide",
            &rgb,
            None,
            Some(DmxAddress::new(1, 1).expect("a1")),
        )
        .expect("d2");
        assert!(matches!(
            patch.add_device(d2_collide),
            Err(PatchError::Collision {
                universe: 1,
                address: 1,
                existing_device_id: 1
            })
        ));

        let d2_ok = LightingDevice::from_definition(
            2,
            "PAR ok",
            &rgb,
            None,
            Some(DmxAddress::new(1, 2).expect("a2")),
        )
        .expect("d2 ok");
        patch.add_device(d2_ok).expect("add d2");
        assert_eq!(patch.owner_at(DmxAddress::new(1, 3).expect("a3")), Some(2));

        let frames = patch.render_universe_frames(&CurveManager::with_defaults());
        let u1 = frames.get(&1).expect("universe 1 frame");
        assert_eq!(u1[0], 128);
    }
}
