//! Native `.olc` show file reader and writer (gzip-compressed or raw JSON).
//!
//! Supports both the legacy Python `OlcWriter` JSON schema and the unified Rust
//! `Lightshow` envelope while preserving unknown top-level metadata sections.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, LightingDevice};
use olc_show::{Cue, Group, Lightshow, Sequence, ShowDrapery, ShowFocusPoint, ShowTruss, Step};
use serde_json::{Map, Value};

use crate::error::FileError;

/// Parsed `.olc` show document with extra preserved top-level sections.
#[derive(Debug, Clone, PartialEq)]
pub struct OlcDocument {
    pub show: Lightshow,
    pub version: String,
    pub extra: BTreeMap<String, Value>,
}

impl Default for OlcDocument {
    fn default() -> Self {
        Self {
            show: Lightshow::default(),
            version: "0.13.0".to_string(),
            extra: BTreeMap::new(),
        }
    }
}

/// Read and decode an `.olc` file from disk (auto-detecting gzip vs plain JSON).
pub fn read_olc_file(path: &Path) -> Result<OlcDocument, FileError> {
    let bytes = std::fs::read(path)?;
    read_olc_bytes(&bytes)
}

/// Decode `.olc` bytes (auto-detecting gzip `[0x1F, 0x8B]` vs plain UTF-8 JSON).
pub fn read_olc_bytes(bytes: &[u8]) -> Result<OlcDocument, FileError> {
    let json_bytes = if bytes.starts_with(&[0x1F, 0x8B]) {
        let mut decoder = GzDecoder::new(bytes);
        let mut out = Vec::new();
        decoder.read_to_end(&mut out)?;
        out
    } else {
        bytes.to_vec()
    };

    let root: Value = serde_json::from_slice(&json_bytes)?;
    let obj = root
        .as_object()
        .ok_or_else(|| FileError::InvalidFormat("root JSON value must be an object".into()))?;

    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.13.0")
        .to_string();

    if let Some(show_val) = obj.get("show") {
        let show: Lightshow = serde_json::from_value(show_val.clone())?;
        let extra = collect_extra(
            obj,
            &[
                "application",
                "version",
                "normalized_levels",
                "show_metadata",
                "show",
            ],
        );
        return Ok(OlcDocument {
            show,
            version,
            extra,
        });
    }

    let mut show = Lightshow::default();
    if let Some(title) = obj
        .get("show_metadata")
        .and_then(|m| m.get("title"))
        .and_then(Value::as_str)
    {
        show.name = title.to_string();
    }

    let normalized = obj
        .get("normalized_levels")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let level_scale = if normalized { 1.0 } else { 1.0 / 255.0 };

    parse_python_groups(obj.get("groups"), &mut show);
    parse_python_park(obj.get("park"), level_scale, &mut show);
    parse_python_sequences(
        obj.get("sequences"),
        obj.get("cues"),
        level_scale,
        &mut show,
    );
    parse_python_devices(obj.get("devices"), &mut show);
    parse_python_extended_sections(obj, &mut show);

    let extra = collect_extra(
        obj,
        &[
            "application",
            "version",
            "normalized_levels",
            "show_metadata",
            "groups",
            "park",
            "sequences",
            "cues",
            "devices",
            "stage",
            "focus_points",
            "trusses",
            "draperies",
            "home_preset",
            "universe_map",
            "gobo_library",
            "midi",
            "osc",
            "virtual_console",
            "workspace",
        ],
    );

    Ok(OlcDocument {
        show,
        version,
        extra,
    })
}

fn collect_extra(obj: &Map<String, Value>, consumed: &[&str]) -> BTreeMap<String, Value> {
    let mut extra = BTreeMap::new();
    for (k, v) in obj {
        if !consumed.contains(&k.as_str()) {
            extra.insert(k.clone(), v.clone());
        }
    }
    extra
}

fn parse_python_groups(groups_val: Option<&Value>, show: &mut Lightshow) {
    let Some(map) = groups_val.and_then(Value::as_object) else {
        return;
    };
    for (k, v) in map {
        let Ok(index) = k.parse::<u32>() else {
            continue;
        };
        let text = v
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let channels = v
            .get("channels")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_u64().and_then(|n| u32::try_from(n).ok()))
                    .collect()
            })
            .unwrap_or_default();
        show.groups.insert(Group {
            index,
            text,
            channels,
        });
    }
}

fn parse_python_park(park_val: Option<&Value>, scale: f32, show: &mut Lightshow) {
    let Some(map) = park_val.and_then(Value::as_object) else {
        return;
    };
    let chans_obj = map
        .get("channels")
        .and_then(Value::as_object)
        .unwrap_or(map);
    for (k, v) in chans_obj {
        if let (Ok(ch), Some(lvl)) = (k.parse::<u32>(), v.as_f64()) {
            show.park.park_channel(ch, (lvl as f32) * scale);
        }
    }
}

fn parse_python_sequences(
    seqs_val: Option<&Value>,
    cues_val: Option<&Value>,
    scale: f32,
    show: &mut Lightshow,
) {
    if let Some(seq_map) = seqs_val.and_then(Value::as_object) {
        for (k, v) in seq_map {
            let Ok(seq_id) = k.parse::<u32>() else {
                continue;
            };
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("Main")
                .to_string();
            let mut seq = Sequence::new(seq_id, text);
            if let Some(steps) = v.get("steps").and_then(Value::as_array) {
                for s in steps {
                    if let Some(step) = parse_python_step(seq_id, s, scale) {
                        seq.insert_step(step);
                    }
                }
            }
            show.sequences.insert(seq_id, seq);
        }
    } else if let Some(cue_map) = cues_val.and_then(Value::as_object) {
        let mut seq = Sequence::new(1, "Main");
        for (k, v) in cue_map {
            if let Ok(num) = k.parse::<f64>()
                && let Some(step) = parse_python_step_with_num(1, num, v, scale)
            {
                seq.insert_step(step);
            }
        }
        show.sequences.insert(1, seq);
    }
}

fn parse_python_step(seq_id: u32, val: &Value, scale: f32) -> Option<Step> {
    let num = val
        .get("cue")
        .or_else(|| val.get("number"))
        .and_then(Value::as_f64)?;
    parse_python_step_with_num(seq_id, num, val, scale)
}

fn parse_python_step_with_num(seq_id: u32, num: f64, val: &Value, scale: f32) -> Option<Step> {
    let text = val.get("text").and_then(Value::as_str).unwrap_or("");
    let mut cue = Cue::new(seq_id, num, text);
    if let Some(chans) = val.get("channels").and_then(Value::as_object) {
        for (ck, cv) in chans {
            if let (Ok(ch), Some(lvl)) = (ck.parse::<u32>(), cv.as_f64()) {
                cue.channels
                    .insert(ch, ((lvl as f32) * scale).clamp(0.0, 1.0));
            }
        }
    }
    let time_in = val.get("time_in").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let time_out = val
        .get("time_out")
        .and_then(Value::as_f64)
        .unwrap_or(f64::from(time_in)) as f32;
    Some(Step::new(cue, time_in, time_out))
}

fn parse_python_devices(devs_val: Option<&Value>, show: &mut Lightshow) {
    let Some(map) = devs_val.and_then(Value::as_object) else {
        return;
    };
    let dim_def = dimmer_definition();
    for (k, v) in map {
        let Ok(id) = k.parse::<u32>() else {
            continue;
        };
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Dimmer")
            .to_string();
        let addr = v
            .get("universe")
            .and_then(Value::as_u64)
            .zip(v.get("address").and_then(Value::as_u64))
            .and_then(|(u, a)| {
                DmxAddress::new(u16::try_from(u).ok()?, u16::try_from(a).ok()?).ok()
            });
        if let Ok(dev) = LightingDevice::from_definition(id, name, &dim_def, None, addr) {
            let _ = show.patch.add_device(dev);
        }
    }
}

fn parse_vec3_value(val: Option<&Value>, default: [f32; 3]) -> [f32; 3] {
    let Some(arr) = val.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(f64::from(default[0])) as f32,
        arr[1].as_f64().unwrap_or(f64::from(default[1])) as f32,
        arr[2].as_f64().unwrap_or(f64::from(default[2])) as f32,
    ]
}

fn parse_python_extended_sections(obj: &Map<String, Value>, show: &mut Lightshow) {
    if let Some(stage_obj) = obj.get("stage").and_then(Value::as_object) {
        if let Some(w) = stage_obj.get("width").and_then(Value::as_f64) {
            show.stage.width = w as f32;
        }
        if let Some(d) = stage_obj.get("depth").and_then(Value::as_f64) {
            show.stage.depth = d as f32;
        }
        if let Some(h) = stage_obj.get("height").and_then(Value::as_f64) {
            show.stage.height = h as f32;
        }
    }

    if let Some(hp) = obj.get("home_preset").and_then(Value::as_u64) {
        show.home_preset = u32::try_from(hp).ok();
    }

    if let Some(umap) = obj.get("universe_map").and_then(Value::as_object) {
        for (k, v) in umap {
            if let Ok(u) = k.parse::<u16>()
                && let Some(label) = v.as_str()
            {
                show.universe_map.insert(u, label.to_string());
            }
        }
    }

    if let Some(glib) = obj.get("gobo_library").and_then(Value::as_object) {
        for (k, v) in glib {
            if let Some(val_str) = v.as_str() {
                show.gobo_library.insert(k.clone(), val_str.to_string());
            }
        }
    }

    if let Some(fps) = obj.get("focus_points").and_then(Value::as_array) {
        for (idx, fp) in fps.iter().enumerate() {
            if let Some(fp_obj) = fp.as_object() {
                show.focus_points.push(ShowFocusPoint {
                    uuid: fp_obj
                        .get("uuid")
                        .and_then(Value::as_str)
                        .unwrap_or(&format!("fp-{idx}"))
                        .to_string(),
                    name: fp_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Focus Point")
                        .to_string(),
                    position: parse_vec3_value(fp_obj.get("position"), [0.0, 0.0, 0.0]),
                });
            }
        }
    }

    if let Some(trusses) = obj.get("trusses").and_then(Value::as_array) {
        for (idx, tr) in trusses.iter().enumerate() {
            if let Some(tr_obj) = tr.as_object() {
                show.trusses.push(ShowTruss {
                    uuid: tr_obj
                        .get("uuid")
                        .and_then(Value::as_str)
                        .unwrap_or(&format!("truss-{idx}"))
                        .to_string(),
                    name: tr_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Truss")
                        .to_string(),
                    layer: tr_obj
                        .get("layer")
                        .and_then(Value::as_str)
                        .unwrap_or("Rigging")
                        .to_string(),
                    position: parse_vec3_value(tr_obj.get("position"), [0.0, 0.0, 5.0]),
                    orientation: parse_vec3_value(tr_obj.get("orientation"), [0.0, 0.0, 0.0]),
                });
            }
        }
    }

    if let Some(drapes) = obj.get("draperies").and_then(Value::as_array) {
        for dr in drapes {
            if let Some(dr_obj) = dr.as_object() {
                show.draperies.push(ShowDrapery {
                    name: dr_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Curtain")
                        .to_string(),
                    layer: dr_obj
                        .get("layer")
                        .and_then(Value::as_str)
                        .unwrap_or("Draperies")
                        .to_string(),
                    kind: dr_obj
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("leg")
                        .to_string(),
                    position: parse_vec3_value(dr_obj.get("position"), [0.0, 0.0, 0.0]),
                    size: parse_vec3_value(dr_obj.get("size"), [1.0, 0.1, 6.0]),
                    color: parse_vec3_value(dr_obj.get("color"), [0.05, 0.05, 0.06]),
                });
            }
        }
    }

    for key in ["midi", "osc", "virtual_console", "workspace"] {
        if let Some(val) = obj.get(key) {
            show.controller_bindings
                .insert(key.to_string(), val.clone());
        }
    }
}

/// Encode an [`OlcDocument`] to `.olc` bytes (gzip-compressed when `compressed == true`).
pub fn write_olc_bytes(doc: &OlcDocument, compressed: bool) -> Result<Vec<u8>, FileError> {
    let mut root = Map::new();
    root.insert("application".into(), Value::String("olc".into()));
    root.insert("version".into(), Value::String(doc.version.clone()));
    root.insert("normalized_levels".into(), Value::Bool(true));

    let mut meta = Map::new();
    meta.insert("title".into(), Value::String(doc.show.name.clone()));
    root.insert("show_metadata".into(), Value::Object(meta));
    root.insert("show".into(), serde_json::to_value(&doc.show)?);

    for (k, v) in &doc.extra {
        if !root.contains_key(k) {
            root.insert(k.clone(), v.clone());
        }
    }

    let json_bytes = serde_json::to_vec_pretty(&Value::Object(root))?;
    if !compressed {
        return Ok(json_bytes);
    }

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&json_bytes)?;
    Ok(encoder.finish()?)
}

/// Write an [`OlcDocument`] to disk as a gzip-compressed `.olc` file.
pub fn write_olc_file(path: &Path, doc: &OlcDocument) -> Result<(), FileError> {
    let bytes = write_olc_bytes(doc, true)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn olc_gzip_and_raw_json_roundtrip() {
        let mut show = Lightshow::new("Macbeth");
        show.groups.insert(Group {
            index: 1,
            text: "Front".into(),
            channels: vec![1, 2, 3],
        });
        show.park.park_channel(10, 0.5);
        show.stage.width = 16.0;
        show.home_preset = Some(99);
        show.universe_map.insert(1, "sACN".into());
        show.plot_layers.insert("Trusses".into(), true);
        show.gobo_library.insert("Leaves".into(), "gobo_01".into());
        show.controller_bindings
            .insert("midi".into(), serde_json::json!({ "channel": 1 }));

        let mut doc = OlcDocument {
            show,
            version: "0.13.0.beta".into(),
            extra: BTreeMap::new(),
        };
        doc.extra
            .insert("stage".into(), serde_json::json!({"width": 12.0}));

        let gz = write_olc_bytes(&doc, true).expect("encode gzip olc");
        assert!(gz.starts_with(&[0x1F, 0x8B]));
        let back_gz = read_olc_bytes(&gz).expect("decode gzip olc");
        assert_eq!(back_gz, doc);

        let raw = write_olc_bytes(&doc, false).expect("encode raw olc");
        let back_raw = read_olc_bytes(&raw).expect("decode raw olc");
        assert_eq!(back_raw, doc);
    }

    #[test]
    fn reads_python_schema_olc_and_preserves_extra_sections() {
        let py_json = serde_json::json!({
            "application": "olc",
            "version": "0.8.5.beta",
            "normalized_levels": false,
            "show_metadata": { "title": "Python Show" },
            "groups": {
                "2": { "text": "Back", "channels": [4, 5] }
            },
            "park": {
                "channels": { "1": 255 }
            },
            "sequences": {
                "1": {
                    "text": "Main",
                    "steps": [
                        { "cue": 1.5, "text": "Point Cue", "channels": { "1": 255 }, "time_in": 3.0 }
                    ]
                }
            },
            "devices": {
                "1": { "name": "Front 1", "universe": 1, "address": 1 }
            },
            "stage": { "width": 18.0, "depth": 12.0, "height": 9.0 },
            "home_preset": 5,
            "universe_map": { "1": "Art-Net" },
            "midi": { "enabled": true },
            "workspace": { "split": 0.5 },
            "custom_section": { "note": "preserved" }
        });

        let bytes = serde_json::to_vec(&py_json).expect("serialize python json");
        let doc = read_olc_bytes(&bytes).expect("read python olc");
        assert_eq!(doc.show.name, "Python Show");
        assert_eq!(
            doc.show.groups.get(2).map(|g| g.channels.as_slice()),
            Some(&[4, 5][..])
        );
        assert_eq!(doc.show.park.channel_level(1), Some(1.0));
        assert!(
            doc.show
                .sequences
                .get(&1)
                .and_then(|s| s.find_cue(1.5))
                .is_some_and(|st| st.cue.text == "Point Cue")
        );
        assert_eq!(doc.show.patch.len(), 1);
        assert_eq!(doc.show.stage.width, 18.0);
        assert_eq!(doc.show.home_preset, Some(5));
        assert_eq!(
            doc.show.universe_map.get(&1).map(String::as_str),
            Some("Art-Net")
        );
        assert!(doc.show.controller_bindings.contains_key("midi"));
        assert!(doc.show.controller_bindings.contains_key("workspace"));
        assert!(doc.extra.contains_key("custom_section"));
    }
}
