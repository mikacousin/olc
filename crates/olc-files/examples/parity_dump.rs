//! Canonical JSON dump utility for differential parity testing (Legacy Python vs Rust).

use std::collections::BTreeMap;
use std::path::PathBuf;

use olc_devices::builtin_library;
use olc_files::{
    FileType, decode_ascii_bytes, detect_from_path, parse_ascii_with_meta,
    read_esf3d_file_with_library, read_olc_file,
};
use olc_show::{Lightshow, PaletteCategory};
use serde_json::{Value, json};

fn cat_key(cat: PaletteCategory) -> &'static str {
    match cat {
        PaletteCategory::Intensity => "intensity",
        PaletteCategory::Focus => "focus",
        PaletteCategory::Color => "color",
        PaletteCategory::Beam => "beam",
        PaletteCategory::Preset => "preset",
    }
}

fn load_show(path: &PathBuf) -> Result<(Lightshow, Vec<String>), String> {
    let ftype = detect_from_path(path);
    match ftype {
        FileType::EosEsf3d => {
            let lib = builtin_library();
            let archive =
                read_esf3d_file_with_library(path, Some(&lib)).map_err(|e| e.to_string())?;
            Ok((archive.show, Vec::new()))
        }
        FileType::Ascii => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let text = decode_ascii_bytes(&bytes);
            let res = parse_ascii_with_meta(&text).map_err(|e| e.to_string())?;
            Ok((res.show, Vec::new()))
        }
        FileType::Olc => {
            let doc = read_olc_file(path).map_err(|e| e.to_string())?;
            Ok((doc.show, Vec::new()))
        }
        other => Err(format!("Unsupported file type for parity_dump: {other:?}")),
    }
}

fn canonicalize_show(show: &Lightshow, warnings: Vec<String>) -> Value {
    let mut patch = BTreeMap::new();
    for (&ch_id, dev) in show.patch.iter() {
        let parts: Vec<Value> = dev
            .parts
            .iter()
            .map(|p| {
                json!({
                    "part": p.part_number,
                    "universe": p.address.universe,
                    "address": p.address.address,
                    "proportion": p.proportion,
                    "curve_id": p.curve_id,
                })
            })
            .collect();
        patch.insert(
            ch_id.to_string(),
            json!({
                "name": dev.name,
                "manufacturer": dev.manufacturer,
                "model": dev.model,
                "mode_name": dev.mode_name,
                "footprint": dev.footprint(),
                "parts": parts,
                "gel": dev.gel,
                "position": dev.position,
                "orientation": dev.orientation,
            }),
        );
    }

    let mut sequences = BTreeMap::new();
    for (&seq_id, seq) in &show.sequences {
        let steps: Vec<Value> = seq
            .steps
            .iter()
            .map(|st| {
                let channels: BTreeMap<String, f32> = st
                    .cue
                    .channels
                    .iter()
                    .map(|(&ch, &lvl)| (ch.to_string(), lvl))
                    .collect();
                let device_values: BTreeMap<String, BTreeMap<String, f32>> = st
                    .cue
                    .device_values
                    .iter()
                    .map(|(&ch, attrs)| (ch.to_string(), attrs.clone()))
                    .collect();
                let palette_refs: BTreeMap<String, Vec<Value>> = st
                    .cue
                    .palette_refs
                    .iter()
                    .map(|(&ch, refs)| {
                        let rlist = refs.iter().map(|(c, n)| json!([cat_key(*c), *n])).collect();
                        (ch.to_string(), rlist)
                    })
                    .collect();
                json!({
                    "cue": st.cue.number,
                    "label": st.cue.text,
                    "time_in": st.time_in,
                    "time_out": st.time_out,
                    "delay_in": st.delay_in,
                    "delay_out": st.delay_out,
                    "wait": st.wait,
                    "follow": st.follow,
                    "link": st.link,
                    "loop_count": st.loop_count,
                    "is_block": st.cue.is_block,
                    "is_assert": st.cue.is_assert,
                    "is_int_block": st.cue.is_int_block,
                    "curve_id": st.cue.curve_id,
                    "parts_count": st.cue.parts.len(),
                    "channel_times_count": st.cue.channel_times.len(),
                    "channels": channels,
                    "device_values": device_values,
                    "palette_refs": palette_refs,
                    "effect_refs": st.cue.effect_refs,
                })
            })
            .collect();
        sequences.insert(
            seq_id.to_string(),
            json!({
                "text": seq.text,
                "tracking_mode": seq.tracking_mode,
                "mib_enabled": seq.mib_enabled,
                "wrap_around": seq.wrap_around,
                "steps": steps,
            }),
        );
    }

    let mut groups = BTreeMap::new();
    for (&gid, g) in show.groups.iter() {
        groups.insert(
            gid.to_string(),
            json!({
                "text": g.text,
                "channels": g.channels,
            }),
        );
    }

    let mut palettes: BTreeMap<&'static str, BTreeMap<String, Value>> = BTreeMap::new();
    for cat in [
        PaletteCategory::Intensity,
        PaletteCategory::Focus,
        PaletteCategory::Color,
        PaletteCategory::Beam,
        PaletteCategory::Preset,
    ] {
        let mut map = BTreeMap::new();
        for p in show.palettes.list_category(cat) {
            map.insert(
                format!("{:.3}", p.number),
                json!({
                    "number": p.number,
                    "text": p.text,
                    "mode": format!("{:?}", p.mode),
                    "channels_count": p.channels.len(),
                    "device_values_count": p.device_values.len(),
                }),
            );
        }
        palettes.insert(cat_key(cat), map);
    }

    let mut effects = BTreeMap::new();
    for (&eid, fx) in show.effects.iter() {
        effects.insert(
            eid.to_string(),
            json!({
                "label": fx.label,
                "layers_count": fx.layers.len(),
                "steps_count": fx.steps.len(),
                "cycle_time": fx.cycle_time,
            }),
        );
    }

    let mut faders = BTreeMap::new();
    for (&page, slots) in &show.faders.pages {
        let mut slot_map = BTreeMap::new();
        for (&slot, f) in slots {
            slot_map.insert(
                slot.to_string(),
                json!({
                    "fader_type": format!("{:?}", f.fader_type),
                    "target_id": f.target_id,
                    "text": f.text,
                }),
            );
        }
        faders.insert(page.to_string(), slot_map);
    }

    let mut curves = BTreeMap::new();
    for (&cid, c) in show.curves.iter() {
        curves.insert(cid.to_string(), json!(c.name));
    }

    json!({
        "name": show.name,
        "home_preset": show.home_preset,
        "patch": patch,
        "sequences": sequences,
        "groups": groups,
        "palettes": palettes,
        "effects": effects,
        "faders": faders,
        "curves": curves,
        "scene": {
            "scenery_count": show.scenery.len(),
            "focus_points_count": show.focus_points.len(),
            "trusses_count": show.trusses.len(),
            "draperies_count": show.draperies.len(),
        },
        "warnings": warnings,
    })
}

fn main() {
    let Some(arg) = std::env::args_os().nth(1) else {
        eprintln!("Usage: parity_dump <path-to-showfile>");
        std::process::exit(2);
    };
    let path = PathBuf::from(arg);
    match load_show(&path) {
        Ok((show, warnings)) => {
            let val = canonicalize_show(&show, warnings);
            println!(
                "{}",
                serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".to_string())
            );
        }
        Err(err) => {
            eprintln!("parity_dump error: {err}");
            std::process::exit(1);
        }
    }
}
