//! Bridge between [`CoreApp`] arbitrated levels and [`PatchManager`] DMX frames/snapshots.

use std::collections::HashMap;

use olc_core::CoreApp;
use olc_devices::ChannelType;
use serde_json::json;

/// Apply [`CoreApp`] arbitrated intensities and attributes to patched devices and render
/// 512-byte DMX universe frames.
pub fn render_app_dmx_frames(app: &mut CoreApp) -> HashMap<u16, [u8; 512]> {
    let output = app.arbitrate();
    let device_ids: Vec<u32> = app.show.patch.iter().map(|(&id, _)| id).collect();

    for id in device_ids {
        let intensity = output.channels.get(&id).copied().unwrap_or(0.0);
        let attrs = output.attributes.get(&id);
        if let Some(dev) = app.show.patch.get_mut(id) {
            for ch in &mut dev.channels {
                if ch.channel_type == ChannelType::Intensity {
                    ch.set_normalized(intensity);
                } else if let Some(attr_map) = attrs {
                    let key = attribute_key(ch.channel_type, &ch.label);
                    if let Some(&val) = attr_map.get(&key) {
                        ch.set_normalized(val);
                    }
                }
            }
        }
    }

    app.show.patch.render_universe_frames(&app.show.curves)
}

fn attribute_key(channel_type: ChannelType, label: &str) -> String {
    match channel_type {
        ChannelType::Pan => "pan".into(),
        ChannelType::Tilt => "tilt".into(),
        ChannelType::Zoom => "zoom".into(),
        ChannelType::Focus => "focus".into(),
        ChannelType::Iris => "iris".into(),
        ChannelType::Strobe => "strobe".into(),
        _ => label.to_ascii_lowercase(),
    }
}

/// Build a JSON patch snapshot compatible with `viz-source`'s ZeroMQ REP wire format.
pub fn build_patch_snapshot(app: &CoreApp, patch_version: u64) -> serde_json::Value {
    let devices: Vec<serde_json::Value> = app
        .show
        .patch
        .iter()
        .map(|(&id, dev)| {
            let parts: Vec<serde_json::Value> = dev
                .parts
                .iter()
                .map(|part| {
                    json!({
                        "part_number": part.part_number,
                        "universe": part.address.universe,
                        "address": part.address.address,
                        "proportion": part.proportion,
                        "curve_id": part.curve_id,
                    })
                })
                .collect();

            let primary_part = dev.parts.first();
            json!({
                "id": id,
                "name": dev.name,
                "manufacturer": dev.manufacturer,
                "model": dev.model,
                "mode": dev.mode_name,
                "fixture_type": format!("{:?}", dev.fixture_type).to_ascii_lowercase(),
                "universe": primary_part.map_or(1, |p| p.address.universe),
                "address": primary_part.map_or(1, |p| p.address.address),
                "position": dev.position,
                "orientation": dev.orientation,
                "gel": dev.gel,
                "parts": parts,
            })
        })
        .collect();

    json!({
        "version": patch_version,
        "devices": devices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_dmx_frame_and_builds_patch_snapshot() {
        let mut app = CoreApp::default();
        app.execute("1 PATCH 1 / 1").expect("patch");
        app.execute("1 AT 50").expect("set 50%");

        let frames = render_app_dmx_frames(&mut app);
        let u1 = frames.get(&1).expect("universe 1");
        assert!((i16::from(u1[0]) - 128).abs() <= 1);

        let snap = build_patch_snapshot(&app, 7);
        assert_eq!(snap["version"], 7);
        assert_eq!(snap["devices"][0]["id"], 1);
        assert_eq!(snap["devices"][0]["universe"], 1);
        assert_eq!(snap["devices"][0]["address"], 1);
    }
}
