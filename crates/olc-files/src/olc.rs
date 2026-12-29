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
use olc_show::{Cue, Group, Lightshow, Sequence, Step};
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
            "workspace": { "split": 0.5 }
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
        assert!(doc.extra.contains_key("workspace"));
    }
}
