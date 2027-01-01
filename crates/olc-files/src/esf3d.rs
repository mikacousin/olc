//! Reader and full show importer for ETC Eos `.esf3d` / `.esf2` ZIP archives (`showdat.dat`).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{
    ChannelDefinition, ChannelType, DmxAddress, DmxModeDefinition, FixtureDefinition, FixtureType,
    LightingDevice,
};
use olc_show::{
    Cue, Curve, CurveKind, EffectDefinition, EffectEnvelopeMode, EffectLayer, EffectMode,
    EffectStep, Fader, FaderFlags, FaderType, Group, Lightshow, Palette, PaletteCategory, Sequence,
    Step, WaveformType,
};

use crate::eos_wire::{EosValue, decode_showdat};
use crate::error::FileError;
use crate::zip_reader::ZipArchive;

/// Decoded contents of an ETC Eos `.esf3d` / `.esf2` archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Esf3dArchive {
    pub header_version: u32,
    pub root_values: Vec<EosValue>,
    pub show: Lightshow,
}

fn as_obj_fields(val: &EosValue) -> Option<(u8, &[EosValue])> {
    match val {
        EosValue::Obj { version, fields } => Some((*version, fields.as_slice())),
        _ => None,
    }
}

fn as_int(val: &EosValue) -> Option<i64> {
    match val {
        EosValue::Uint(u) => i64::try_from(*u).ok(),
        EosValue::Int(s) => Some(*s),
        _ => None,
    }
}

fn as_f32(val: &EosValue) -> Option<f32> {
    match val {
        EosValue::F32(f) => Some(*f),
        EosValue::F64(f) => Some(*f as f32),
        EosValue::Uint(u) => Some(*u as f32),
        EosValue::Int(s) => Some(*s as f32),
        _ => None,
    }
}

fn as_str(val: &EosValue) -> Option<&str> {
    match val {
        EosValue::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn address_from_linear(linear_1_based: i64) -> Option<DmxAddress> {
    if linear_1_based <= 0 {
        return None;
    }
    let zero = (linear_1_based - 1) as u32;
    let universe = u16::try_from(zero / 512 + 1).ok()?;
    let addr = u16::try_from(zero % 512 + 1).ok()?;
    DmxAddress::new(universe, addr).ok()
}

fn normalize_param_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "intens" | "intensity" => "intensity".into(),
        "pan" => "pan".into(),
        "tilt" => "tilt".into(),
        "red" => "red".into(),
        "green" => "green".into(),
        "blue" => "blue".into(),
        "white" => "white".into(),
        "amber" => "amber".into(),
        "lime" => "lime".into(),
        "cyan" => "cyan".into(),
        "magenta" => "magenta".into(),
        "yellow" => "yellow".into(),
        "zoom" => "zoom".into(),
        "edge" | "focus" => "focus".into(),
        "iris" => "iris".into(),
        "shutter_strobe" | "strobe" => "strobe".into(),
        other => other.replace(' ', "_"),
    }
}

fn attr_to_channel_type(attr: &str) -> ChannelType {
    match attr {
        "intensity" => ChannelType::Intensity,
        "pan" => ChannelType::Pan,
        "tilt" => ChannelType::Tilt,
        "red" => ChannelType::Red,
        "green" => ChannelType::Green,
        "blue" => ChannelType::Blue,
        "white" => ChannelType::White,
        "amber" => ChannelType::Amber,
        "lime" => ChannelType::Lime,
        "cyan" => ChannelType::Cyan,
        "magenta" => ChannelType::Magenta,
        "yellow" => ChannelType::Yellow,
        "zoom" => ChannelType::Zoom,
        "focus" => ChannelType::Focus,
        "iris" => ChannelType::Iris,
        "strobe" => ChannelType::Strobe,
        _ => ChannelType::Generic,
    }
}

fn parse_param_table(root_values: &[EosValue]) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Some((_, fields)) = root_values.get(3).and_then(as_obj_fields) else {
        return map;
    };
    for item in fields {
        if let Some((_, pf)) = as_obj_fields(item)
            && pf.len() >= 4
            && let (Some(short), Some(pid)) = (
                as_str(&pf[1]).or_else(|| as_str(&pf[0])),
                as_int(&pf[3]).and_then(|v| u32::try_from(v).ok()),
            )
        {
            map.insert(pid, normalize_param_name(short));
        }
    }
    map
}

fn parse_personalities(
    root_values: &[EosValue],
    param_table: &HashMap<u32, String>,
) -> HashMap<String, FixtureDefinition> {
    let mut defs = HashMap::new();
    let Some((_, top_fields)) = root_values.get(2).and_then(as_obj_fields) else {
        return defs;
    };
    let Some(list_val) = top_fields.get(1) else {
        return defs;
    };
    let Some((_, entries)) = as_obj_fields(list_val) else {
        return defs;
    };

    for entry in entries {
        let Some((_, pf)) = as_obj_fields(entry) else {
            continue;
        };
        if pf.len() < 7 {
            continue;
        }
        let Some(uuid) = as_str(&pf[0]) else {
            continue;
        };
        let manufacturer = as_str(&pf[3]).unwrap_or("Generic").to_string();
        let model = as_str(&pf[4]).unwrap_or("Dimmer").to_string();
        let mut channels = Vec::new();
        if let Some(chan_container) = pf.get(8)
            && let Some((_, cf)) = as_obj_fields(chan_container)
        {
            for (idx, cval) in cf.iter().enumerate() {
                if let Some((_, cfields)) = as_obj_fields(cval)
                    && let Some(pid) = cfields
                        .first()
                        .and_then(as_int)
                        .and_then(|v| u32::try_from(v).ok())
                {
                    let attr = param_table
                        .get(&pid)
                        .cloned()
                        .unwrap_or_else(|| format!("param_{pid}"));
                    let ct = attr_to_channel_type(&attr);
                    channels.push(ChannelDefinition::simple(ct, idx as u16, attr, 0, 255));
                }
            }
        }
        if channels.is_empty() {
            channels.push(ChannelDefinition::simple(
                ChannelType::Intensity,
                0,
                "intensity",
                0,
                255,
            ));
        }
        let fixture_type = if channels
            .iter()
            .any(|c| matches!(c.channel_type, ChannelType::Pan | ChannelType::Tilt))
        {
            FixtureType::MovingHead
        } else if channels.iter().any(|c| c.channel_type.is_color()) {
            FixtureType::LedPar
        } else {
            FixtureType::Dimmer
        };
        defs.insert(
            uuid.to_string(),
            FixtureDefinition {
                manufacturer,
                model,
                fixture_type,
                dmx_modes: vec![DmxModeDefinition {
                    name: "Standard".into(),
                    description: "Imported from Eos".into(),
                    channels,
                }],
                notes: String::new(),
                is_builtin: false,
                default_beam_angle: 25.0,
                default_beam_ratio: 1.0,
                color_profile: None,
            },
        );
    }
    defs
}

fn parse_patch_records(
    root_values: &[EosValue],
    personalities: &HashMap<String, FixtureDefinition>,
    show: &mut Lightshow,
) {
    let Some((_, patch_entries)) = root_values.get(5).and_then(as_obj_fields) else {
        return;
    };
    let fallback = dimmer_definition();

    for entry in patch_entries {
        let Some((_, pf)) = as_obj_fields(entry) else {
            continue;
        };
        if pf.len() < 6 {
            continue;
        }
        let Some(ch) = as_int(&pf[1]).and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        let label = as_str(&pf[2])
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("Ch {ch}"), str::to_string);
        let pers_uuid = as_str(&pf[3]).unwrap_or_default();
        let dmx_linear = as_int(&pf[4]).unwrap_or(0);
        let Some(addr) = address_from_linear(dmx_linear) else {
            continue;
        };
        let def = personalities.get(pers_uuid).unwrap_or(&fallback);

        if let Ok(mut dev) = LightingDevice::from_definition(ch, label, def, None, Some(addr)) {
            if let Some(gel) = pf.get(17).and_then(as_str) {
                dev.gel = gel.to_string();
            }
            for item in pf.iter().skip(18) {
                if let Some((_, tf)) = as_obj_fields(item)
                    && tf.len() >= 6
                    && let (Some(x), Some(y), Some(z), Some(rx), Some(ry), Some(rz)) = (
                        as_f32(&tf[0]),
                        as_f32(&tf[1]),
                        as_f32(&tf[2]),
                        as_f32(&tf[3]),
                        as_f32(&tf[4]),
                        as_f32(&tf[5]),
                    )
                {
                    dev.position = [x, y, z];
                    dev.orientation = [rx, ry, rz];
                    break;
                }
            }
            let _ = show.patch.add_device(dev);
        }
    }
}

fn extract_target_header(val: &EosValue) -> Option<(u32, String)> {
    let (ver, fields) = as_obj_fields(val)?;
    if ver != 1 || fields.len() < 2 {
        return None;
    }
    let id = as_int(&fields[0]).and_then(|v| u32::try_from(v).ok())?;
    let label = as_str(&fields[1]).unwrap_or_default().to_string();
    Some((id, label))
}

fn apply_channel_pfields(
    ch: u32,
    pfields: &[EosValue],
    param_table: &HashMap<u32, String>,
    channels: &mut BTreeMap<u32, f32>,
    device_values: &mut BTreeMap<u32, BTreeMap<String, f32>>,
) {
    let mut pidx = 0usize;
    while pidx + 1 < pfields.len() {
        if let Some(pid) = as_int(&pfields[pidx]).and_then(|v| u32::try_from(v).ok())
            && let Some(raw) = match &pfields[pidx + 1] {
                EosValue::F32(v) => Some(*v),
                EosValue::F64(v) => Some(*v as f32),
                EosValue::Obj { fields: vwrap, .. } => find_first_float(vwrap),
                _ => None,
            }
        {
            let norm = if raw > 100.0 {
                (raw / 65535.0).clamp(0.0, 1.0)
            } else if pid == 1 {
                (raw / 100.0).clamp(0.0, 1.0)
            } else {
                (raw / 255.0).clamp(0.0, 1.0)
            };
            if pid == 1 {
                channels.insert(ch, norm);
            } else {
                let attr = param_table
                    .get(&pid)
                    .cloned()
                    .unwrap_or_else(|| format!("param_{pid}"));
                device_values.entry(ch).or_default().insert(attr, norm);
            }
            pidx += 2;
            continue;
        }
        pidx += 1;
    }
}

fn extract_channel_params_from_obj(
    val: &EosValue,
    param_table: &HashMap<u32, String>,
    channels: &mut BTreeMap<u32, f32>,
    device_values: &mut BTreeMap<u32, BTreeMap<String, f32>>,
) {
    let Some((_, fields)) = as_obj_fields(val) else {
        return;
    };
    let mut idx = 0usize;
    while idx < fields.len() {
        // Real Eos cloned channel block: ch, 0, ch_obj, clone_count, [clone_ch_1, ...]
        if let Some(ch) = as_int(&fields[idx]).and_then(|v| u32::try_from(v).ok())
            && fields.get(idx + 1).and_then(as_int) == Some(0)
            && let Some(obj_val) = fields.get(idx + 2)
            && let Some((_, pfields)) = as_obj_fields(obj_val)
        {
            apply_channel_pfields(ch, pfields, param_table, channels, device_values);
            if let Some(clone_cnt) = fields
                .get(idx + 3)
                .and_then(as_int)
                .and_then(|v| usize::try_from(v).ok())
            {
                for offset in 0..clone_cnt {
                    if let Some(clone_ch) = fields
                        .get(idx + 4 + offset)
                        .and_then(as_int)
                        .and_then(|v| u32::try_from(v).ok())
                    {
                        apply_channel_pfields(
                            clone_ch,
                            pfields,
                            param_table,
                            channels,
                            device_values,
                        );
                    }
                }
                idx = (idx + 4 + clone_cnt).min(fields.len());
            } else {
                idx += 3;
            }
            continue;
        }

        // Compact (ch, Obj) format
        if let Some(ch) = as_int(&fields[idx]).and_then(|v| u32::try_from(v).ok())
            && let Some(next) = fields.get(idx + 1)
            && let Some((_, pfields)) = as_obj_fields(next)
        {
            apply_channel_pfields(ch, pfields, param_table, channels, device_values);
            idx += 2;
            continue;
        }
        extract_channel_params_from_obj(&fields[idx], param_table, channels, device_values);
        idx += 1;
    }
}

fn find_first_float(fields: &[EosValue]) -> Option<f32> {
    for f in fields {
        match f {
            EosValue::F32(v) => return Some(*v),
            EosValue::F64(v) => return Some(*v as f32),
            EosValue::Obj { fields: inner, .. } => {
                if let Some(v) = find_first_float(inner) {
                    return Some(v);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_ms_time_pair(val: &EosValue) -> Option<(f32, f32)> {
    let (_, tf) = as_obj_fields(val)?;
    let time_ms = tf.first().and_then(as_f32)?;
    let delay_ms = tf.get(2).and_then(as_f32).unwrap_or(0.0);
    Some(((time_ms / 1000.0).max(0.0), (delay_ms / 1000.0).max(0.0)))
}

fn default_layer(parameter: &str, waveform: WaveformType, phase_offset_deg: f32) -> EffectLayer {
    EffectLayer {
        parameter: parameter.to_string(),
        waveform,
        mode: EffectMode::Relative,
        size: 0.5,
        phase_offset_deg,
        freq_mult: 1.0,
        duty_cycle: 0.5,
        softness: 0.0,
        low_value: None,
        high_value: None,
    }
}

fn decode_esf3d_effect(eid: u32, label: String, fields: &[EosValue]) -> EffectDefinition {
    let resolved_label = if label.is_empty() {
        format!("Effect {eid}")
    } else {
        label
    };
    let mut cycle_time = 2.0_f32;
    if let Some((_, cfields)) = fields.get(23).and_then(as_obj_fields)
        && let Some(ms) = cfields.get(8).and_then(as_f32)
        && ms > 0.0
    {
        cycle_time = (ms / 1000.0).clamp(0.05, 3600.0);
    } else if let Some((_, efields)) = fields.get(22).and_then(as_obj_fields)
        && let Some(ms) = efields.get(8).and_then(as_f32)
        && ms > 0.0
    {
        cycle_time = (ms / 1000.0).clamp(0.05, 3600.0);
    }

    let mut steps = Vec::new();
    if let Some((_, sfields)) = fields.get(24).and_then(as_obj_fields)
        && let Some(step_count) = sfields.get(2).and_then(as_int)
        && (1..=64).contains(&step_count)
    {
        let mut si = 10usize;
        while si + 1 < sfields.len() {
            if let Some((_, st)) = as_obj_fields(&sfields[si + 1])
                && st.len() >= 9
            {
                let raw_val = st.get(3).and_then(as_f32).unwrap_or(100.0);
                let norm_val = if raw_val > 1.0 {
                    (raw_val / 100.0).clamp(0.0, 1.0)
                } else {
                    raw_val.clamp(0.0, 1.0)
                };
                let in_time = st
                    .get(6)
                    .and_then(as_f32)
                    .map_or(0.0, |ms| (ms / 1000.0).max(0.0));
                let dwell_time = st
                    .get(8)
                    .and_then(as_f32)
                    .map_or(0.5, |ms| (ms / 1000.0).max(0.05));
                let mut channels = BTreeMap::new();
                for ch_val in st.iter().skip(10) {
                    if let Some(ch) = as_int(ch_val).and_then(|v| u32::try_from(v).ok())
                        && (1..=32_768).contains(&ch)
                    {
                        channels.insert(ch, norm_val);
                    }
                }
                steps.push(EffectStep {
                    channels,
                    in_time,
                    dwell_time,
                    out_time: 0.0,
                    label: format!("Step {}", steps.len() + 1),
                });
            }
            si += 2;
        }
    }

    let mut layers = Vec::new();
    if steps.is_empty() {
        let lower = resolved_label.to_ascii_lowercase();
        let mut pids = Vec::new();
        if let Some((_, efields)) = fields.get(22).and_then(as_obj_fields) {
            for val in efields {
                if let Some(pid) = as_int(val).and_then(|v| u32::try_from(v).ok()) {
                    pids.push(pid);
                }
            }
        }
        let is_focus = pids.iter().any(|&p| p == 2 || p == 3)
            || lower.contains("circle")
            || lower.contains("pan")
            || lower.contains("tilt")
            || lower.contains("focus");
        let is_color = pids.iter().any(|&p| (9..=14).contains(&p))
            || lower.contains("rainbow")
            || lower.contains("color")
            || lower.contains("rgb");
        if is_focus {
            layers.push(default_layer("pan", WaveformType::Sine, 0.0));
            layers.push(default_layer("tilt", WaveformType::Cosine, 0.0));
        } else if is_color {
            layers.push(default_layer("red", WaveformType::Sine, 0.0));
            layers.push(default_layer("green", WaveformType::Sine, 120.0));
            layers.push(default_layer("blue", WaveformType::Sine, 240.0));
        } else {
            layers.push(default_layer("intensity", WaveformType::Sine, 0.0));
        }
    }

    EffectDefinition {
        number: eid,
        label: resolved_label,
        layers,
        steps,
        single_shot: false,
        background_level: None,
        cycle_time,
        bpm: None,
        direction: olc_show::DistributeDirection::Forward,
        groups: 1,
        blocks: 1,
        wings: 1,
        envelope_mode: EffectEnvelopeMode::FadeBySize,
    }
}

fn parse_show_objects(
    root_values: &[EosValue],
    param_table: &HashMap<u32, String>,
    show: &mut Lightshow,
) {
    let mut next_fader_slot = 0u16;

    for item in root_values.iter().skip(6) {
        let Some((ver, fields)) = as_obj_fields(item) else {
            continue;
        };

        // Show Metadata record
        if ver == 1
            && fields.len() >= 5
            && let Some(title) = as_str(&fields[3])
            && !title.trim().is_empty()
        {
            show.name = title.trim().to_string();
            continue;
        }

        // CueList record
        if fields.len() == 25
            && let Some(cl_id) = as_int(&fields[0]).and_then(|v| u32::try_from(v).ok())
            && cl_id > 0
        {
            let label = fields
                .get(2)
                .and_then(as_str)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("CueList {cl_id}"), str::to_string);
            show.sequences
                .entry(cl_id)
                .and_modify(|s| s.text.clone_from(&label))
                .or_insert_with(|| Sequence::new(cl_id, label));
            continue;
        }

        // Group record: [Obj(1, id*10000, label...), Obj(..., ch1, ch2...)]
        if fields.len() == 2
            && let Some((raw_id, label)) = extract_target_header(&fields[0])
            && let Some((_, gfields)) = as_obj_fields(&fields[1])
        {
            let gid = (raw_id / 10_000).max(1);
            let channels: Vec<u32> = gfields
                .iter()
                .skip(5)
                .filter_map(|v| as_int(v).and_then(|n| u32::try_from(n).ok()))
                .filter(|&c| c >= 1)
                .collect();
            show.groups.insert(Group {
                index: gid,
                text: if label.is_empty() {
                    format!("Group {gid}")
                } else {
                    label
                },
                channels,
            });
            continue;
        }

        // Curve record: [0, Obj(1, id*10000, label...), Obj(...)]
        if fields.len() >= 3
            && as_int(&fields[0]).is_some()
            && let Some((raw_id, label)) = extract_target_header(&fields[1])
        {
            let cid = u16::try_from((raw_id / 10_000).max(1)).unwrap_or(901);
            let mut pts = Vec::new();
            if let Some((_, cfields)) = as_obj_fields(&fields[2]) {
                let mut i = 9usize;
                while i + 1 < cfields.len() {
                    if let (Some(x), Some((_, yobj))) =
                        (as_f32(&cfields[i]), as_obj_fields(&cfields[i + 1]))
                        && let Some(y) = yobj.first().and_then(as_f32)
                    {
                        pts.push(((x / 100.0).clamp(0.0, 1.0), (y / 100.0).clamp(0.0, 1.0)));
                    }
                    i += 2;
                }
            }
            let kind = if pts.is_empty() {
                CurveKind::Linear
            } else {
                CurveKind::Interpolate { points: pts }
            };
            show.curves.insert(Curve {
                id: cid,
                name: if label.is_empty() {
                    format!("Curve {cid}")
                } else {
                    label
                },
                kind,
                editable: true,
            });
            continue;
        }

        // Palette record: [None, None, None, Obj(1, id*10000, label...), Obj(cat, ...)]
        if fields.len() >= 5
            && matches!(fields[0], EosValue::Null)
            && matches!(fields[1], EosValue::Null)
            && matches!(fields[2], EosValue::Null)
            && let Some((raw_id, label)) = extract_target_header(&fields[3])
        {
            let pid = (raw_id / 10_000).max(1);
            let mut channels = BTreeMap::new();
            let mut device_values = BTreeMap::new();
            extract_channel_params_from_obj(
                &fields[4],
                param_table,
                &mut channels,
                &mut device_values,
            );
            // Infer category from recorded attributes (Focus: pan/tilt, Color: rgb/cmy, else Preset)
            let has_pos = device_values
                .values()
                .any(|m| m.contains_key("pan") || m.contains_key("tilt"));
            let has_col = device_values.values().any(|m| {
                m.contains_key("red")
                    || m.contains_key("green")
                    || m.contains_key("blue")
                    || m.contains_key("cyan")
                    || m.contains_key("magenta")
                    || m.contains_key("yellow")
            });
            let cat = if has_pos && !has_col {
                PaletteCategory::Focus
            } else if has_col && !has_pos {
                PaletteCategory::Color
            } else {
                PaletteCategory::Preset
            };
            let mut pal = Palette::new(
                cat,
                pid,
                if label.is_empty() {
                    format!("Palette {pid}")
                } else {
                    label
                },
            );
            pal.channels = channels;
            pal.device_values = device_values;
            show.palettes.insert(pal);
            continue;
        }

        // Effect record: len >= 23 with header at fields[0], nulls at 1..=21, and payload at fields[22]
        if fields.len() >= 23
            && let Some((raw_id, label)) = extract_target_header(&fields[0])
            && fields[1..22].iter().all(|v| matches!(v, EosValue::Null))
            && as_obj_fields(&fields[22]).is_some()
        {
            let eid = (raw_id / 10_000).max(1);
            show.effects.insert(decode_esf3d_effect(eid, label, fields));
            continue;
        }

        // Cue record: fields.len() >= 19, fields[0] = header, fields[17] = timings Obj
        if fields.len() >= 19
            && let Some((raw_id, label)) = extract_target_header(&fields[0])
            && as_obj_fields(&fields[17]).is_some()
        {
            let cuelist_id = fields
                .get(1)
                .and_then(as_int)
                .and_then(|v| u32::try_from(v).ok())
                .filter(|&v| v > 0)
                .unwrap_or(1);
            let cue_num = f64::from(raw_id) / 10_000.0;
            let mut time_in = 5.0_f32;
            let mut delay_in = 0.0_f32;
            let mut time_out = None;
            let mut delay_out = None;
            if let Some((_, tfields)) = as_obj_fields(&fields[17]) {
                if let Some((t_up, d_up)) = tfields.get(1).and_then(extract_ms_time_pair) {
                    time_in = t_up;
                    delay_in = d_up;
                } else if let Some((t_up, d_up)) = tfields.get(3).and_then(extract_ms_time_pair) {
                    time_in = t_up;
                    delay_in = d_up;
                }
                if let Some((t_dn, d_dn)) = tfields.get(4).and_then(extract_ms_time_pair) {
                    time_out = Some(t_dn);
                    delay_out = Some(d_dn);
                } else if let Some((t_dn, d_dn)) = tfields.get(2).and_then(extract_ms_time_pair) {
                    time_out = Some(t_dn);
                    delay_out = Some(d_dn);
                }
            }
            let mut cue = Cue::new(
                cuelist_id,
                cue_num,
                if label.is_empty() {
                    format!("Cue {cue_num}")
                } else {
                    label
                },
            );
            if let Some(notes) = fields.get(15).and_then(as_str) {
                cue.notes = notes.to_string();
            }
            for extra in fields.iter().skip(18) {
                extract_channel_params_from_obj(
                    extra,
                    param_table,
                    &mut cue.channels,
                    &mut cue.device_values,
                );
            }
            let seq = show
                .sequences
                .entry(cuelist_id)
                .or_insert_with(|| Sequence::new(cuelist_id, format!("CueList {cuelist_id}")));
            let mut step = Step::new(cue, time_in, time_out.unwrap_or(time_in));
            step.delay_in = delay_in;
            step.delay_out = delay_out.unwrap_or(delay_in);
            seq.insert_step(step);
            continue;
        }

        // Submaster record: fields.len() >= 15, fields[0] = header, nulls at 1..=13, sub data Obj at fields[14]
        if fields.len() >= 15
            && let Some((sub_id, label)) = extract_target_header(&fields[0])
            && fields[1..14].iter().all(|v| matches!(v, EosValue::Null))
            && as_obj_fields(&fields[14]).is_some()
        {
            let mut pal = Palette::new(
                PaletteCategory::Preset,
                10_000 + sub_id,
                if label.is_empty() {
                    format!("Sub {sub_id}")
                } else {
                    label.clone()
                },
            );
            extract_channel_params_from_obj(
                &fields[14],
                param_table,
                &mut pal.channels,
                &mut pal.device_values,
            );
            show.palettes.insert(pal);
            show.faders.set_fader(
                1,
                Fader {
                    index: next_fader_slot,
                    fader_type: FaderType::Preset,
                    target_id: Some(10_000 + sub_id),
                    text: if label.is_empty() {
                        format!("Sub {sub_id}")
                    } else {
                        label
                    },
                    level: 0.0,
                    flags: FaderFlags::default(),
                    ..Default::default()
                },
            );
            next_fader_slot += 1;
        }
    }
}

/// Parse an ETC Eos `.esf3d` / `.esf2` ZIP archive from raw bytes into a full [`Lightshow`].
pub fn parse_esf3d_bytes(bytes: &[u8]) -> Result<Esf3dArchive, FileError> {
    let zip = ZipArchive::from_bytes(bytes)?;
    let showdat_name = zip
        .entry_names()
        .into_iter()
        .find(|name| name.to_ascii_lowercase().ends_with("showdat.dat"))
        .ok_or_else(|| {
            FileError::InvalidFormat("missing showdat.dat entry in ETC Eos archive".into())
        })?
        .to_string();

    let showdat_bytes = zip.read_entry(&showdat_name)?;
    let (header_version, root_values) = decode_showdat(&showdat_bytes)?;
    let title = extract_first_label(&root_values).unwrap_or_else(|| "ETC Eos Show".to_string());
    let mut show = Lightshow::new(title);

    let param_table = parse_param_table(&root_values);
    let personalities = parse_personalities(&root_values, &param_table);
    parse_patch_records(&root_values, &personalities, &mut show);
    parse_show_objects(&root_values, &param_table, &mut show);

    // Enrich synthesized Eos devices against built-in fixture library when a strong match exists.
    let lib = olc_devices::builtin_library();
    let dev_ids: Vec<u32> = show.patch.iter().map(|(&id, _)| id).collect();
    for id in dev_ids {
        if let Some(existing) = show.patch.get(id).cloned()
            && let Some((matched_def, mode)) = crate::ascii::match_fixture_in_library(
                &lib,
                &existing.manufacturer,
                &existing.model,
                Some(&existing.mode_name),
                existing.channels.len(),
            )
            && let Ok(mut upgraded) = LightingDevice::from_definition(
                id,
                existing.name.clone(),
                matched_def,
                Some(&mode),
                existing.primary_address(),
            )
        {
            upgraded.position = existing.position;
            upgraded.orientation = existing.orientation;
            upgraded.gel = existing.gel;
            upgraded.parts = existing.parts;
            show.patch.remove_device(id);
            let _ = show.patch.add_device(upgraded);
        }
    }

    // Parse optional Augment3d `working.a3d` embedded ZIP for 3D stage bounds & scenery meshes.
    if let Some(a3d_name) = zip
        .entry_names()
        .into_iter()
        .find(|n| n.to_ascii_lowercase().ends_with("working.a3d"))
        .map(str::to_string)
        && let Ok(a3d_bytes) = zip.read_entry(&a3d_name)
    {
        crate::a3d::parse_working_a3d(&a3d_bytes, &mut show, 80_000);
    }

    Ok(Esf3dArchive {
        header_version,
        root_values,
        show,
    })
}

/// Read and parse an ETC Eos `.esf3d` / `.esf2` file from disk.
pub fn read_esf3d_file(path: &Path) -> Result<Esf3dArchive, FileError> {
    let bytes = std::fs::read(path)?;
    let mut archive = parse_esf3d_bytes(&bytes)?;
    if archive.show.name == "ETC Eos Show"
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        archive.show.name = stem.to_string();
    }
    Ok(archive)
}

fn extract_first_label(values: &[EosValue]) -> Option<String> {
    for val in values {
        match val {
            EosValue::Str(s) if !s.trim().is_empty() => return Some(s.trim().to_string()),
            EosValue::Obj { fields, .. } => {
                if let Some(found) = extract_first_label(fields) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::eos_wire::encode_showdat;
    use crate::zip_reader::build_test_zip;

    use super::*;

    #[test]
    fn parses_synthetic_esf3d_archive() {
        let showdat = encode_showdat(
            42,
            &[EosValue::Obj {
                version: 1,
                fields: vec![EosValue::Str("Hamlet Eos".into()), EosValue::Uint(10)],
            }],
        );
        let zip = build_test_zip(&[("showdat.dat", &showdat)]);
        let parsed = parse_esf3d_bytes(&zip).expect("parse esf3d");
        assert_eq!(parsed.header_version, 42);
        assert_eq!(parsed.show.name, "Hamlet Eos");
    }

    #[test]
    fn extracts_cloned_channel_blocks_and_timings_and_effects() {
        let mut channels = BTreeMap::new();
        let mut dev_vals = BTreeMap::new();
        let param_table = HashMap::new();

        let block = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::Uint(1),
                EosValue::Uint(0),
                EosValue::Obj {
                    version: 1,
                    fields: vec![EosValue::Uint(1), EosValue::F32(75.0)],
                },
                EosValue::Uint(2),
                EosValue::Uint(2),
                EosValue::Uint(3),
            ],
        };
        extract_channel_params_from_obj(&block, &param_table, &mut channels, &mut dev_vals);
        assert!((channels[&1] - 0.75).abs() < 1e-4);
        assert!((channels[&2] - 0.75).abs() < 1e-4);
        assert!((channels[&3] - 0.75).abs() < 1e-4);

        let mut eff_fields = vec![EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Uint(10_000), EosValue::Str("Circle".into())],
        }];
        eff_fields.extend(std::iter::repeat_n(EosValue::Null, 21));
        eff_fields.push(EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Uint(2)],
        });
        let mut curve_fields = vec![EosValue::Null; 9];
        curve_fields[8] = EosValue::F32(4000.0);
        eff_fields.push(EosValue::Obj {
            version: 1,
            fields: curve_fields,
        });
        let eff = decode_esf3d_effect(1, "Circle".to_string(), &eff_fields);
        assert!((eff.cycle_time - 4.0).abs() < 1e-4);
        assert_eq!(eff.layers.len(), 2);
        assert_eq!(eff.layers[0].parameter, "pan");
        assert_eq!(eff.layers[1].parameter, "tilt");
    }
}
