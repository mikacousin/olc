//! ETC Eos personality, parameter table, DMX offset, and range-mapping decoder.

use std::collections::HashMap;

use olc_devices::{
    ChannelDefinition, ChannelRange, ChannelType, DmxModeDefinition, FixtureDefinition,
    FixtureType, Resolution,
};

use crate::eos_spectral::{build_color_profile_from_eos_spd, decode_eos_spd_blob};
use crate::eos_wire::EosValue;

fn as_obj_fields(val: &EosValue) -> Option<(u8, &[EosValue])> {
    match val {
        EosValue::Obj { version, fields } => Some((*version, fields.as_slice())),
        _ => None,
    }
}

fn as_int(val: &EosValue) -> Option<i64> {
    match val {
        EosValue::Int(v) => Some(*v),
        EosValue::Uint(v) => i64::try_from(*v).ok(),
        _ => None,
    }
}

fn as_f32(val: &EosValue) -> Option<f32> {
    match val {
        EosValue::F32(v) => Some(*v),
        EosValue::F64(v) => Some(*v as f32),
        EosValue::Int(v) => Some(*v as f32),
        EosValue::Uint(v) => Some(*v as f32),
        _ => None,
    }
}

fn as_str(val: &EosValue) -> Option<&str> {
    match val {
        EosValue::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

/// Normalize an Eos parameter name into canonical OLC attribute snake_case.
pub fn normalize_param_name(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match lower.as_str() {
        "intens" | "intensity" | "dim" | "dimmer" => "intensity".to_string(),
        "pan" => "pan".to_string(),
        "tilt" => "tilt".to_string(),
        "red" | "r" => "red".to_string(),
        "green" | "g" => "green".to_string(),
        "blue" | "b" => "blue".to_string(),
        "white" | "w" | "warm_white" | "cool_white" => "white".to_string(),
        "amber" | "a" => "amber".to_string(),
        "lime" | "l" => "lime".to_string(),
        "cyan" | "c" => "cyan".to_string(),
        "magenta" | "m" => "magenta".to_string(),
        "yellow" | "y" => "yellow".to_string(),
        "indigo" | "i" => "indigo".to_string(),
        "ctc" | "cto" | "ctb" | "color_temp" | "color_temperature" => "color_temp".to_string(),
        "zoom" => "zoom".to_string(),
        "focus" | "edge" => "focus".to_string(),
        "iris" => "iris".to_string(),
        "shutter_strobe" | "strobe" => "strobe".to_string(),
        "gobo_select" | "gobo" => "gobo_wheel".to_string(),
        "color_select" | "color_wheel" => "color_wheel".to_string(),
        "prism" => "prism".to_string(),
        "frost" => "frost".to_string(),
        _ => lower,
    }
}

/// Map a normalized attribute name to [`ChannelType`].
pub fn attr_to_channel_type(attr: &str) -> ChannelType {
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
        "indigo" => ChannelType::Indigo,
        "magenta" => ChannelType::Magenta,
        "yellow" => ChannelType::Yellow,
        "color_wheel" => ChannelType::ColorWheel,
        "gobo_wheel" => ChannelType::GoboWheel,
        "strobe" => ChannelType::Strobe,
        "zoom" => ChannelType::Zoom,
        "focus" => ChannelType::Focus,
        "iris" => ChannelType::Iris,
        "prism" => ChannelType::Prism,
        "frost" => ChannelType::Frost,
        "color_temp" => ChannelType::ColorTemp,
        _ => ChannelType::Generic,
    }
}

/// Build `param_id -> normalized_name` from `tree[layout.params]`.
pub fn parse_param_types(node: Option<&EosValue>) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Some((_, fields)) = node.and_then(as_obj_fields) else {
        return map;
    };
    for item in fields {
        if let Some((_, pf)) = as_obj_fields(item)
            && pf.len() >= 4
            && let (Some(short), Some(pid)) = (
                as_str(&pf[0]).or_else(|| as_str(&pf[1])),
                as_int(&pf[3]).and_then(|v| u32::try_from(v).ok()),
            )
        {
            map.insert(pid, normalize_param_name(short));
        }
    }
    map
}

/// Build `param_id -> Eos category` (`1=Intensity, 2=Focus, 3=Color, 4/5/6=Beam`).
pub fn parse_param_categories(node: Option<&EosValue>) -> HashMap<u32, u32> {
    let mut map = HashMap::new();
    let Some((_, fields)) = node.and_then(as_obj_fields) else {
        return map;
    };
    for item in fields {
        if let Some((_, pf)) = as_obj_fields(item)
            && pf.len() >= 4
            && let (Some(cat), Some(pid)) = (
                as_int(&pf[2]).and_then(|v| u32::try_from(v).ok()),
                as_int(&pf[3]).and_then(|v| u32::try_from(v).ok()),
            )
        {
            map.insert(pid, cat);
        }
    }
    map
}

/// Single DMX/User subrange inside an [`EosRangeBlock`].
#[derive(Debug, Clone, PartialEq)]
pub struct EosSubRange {
    pub label: String,
    pub dmx_min: i64,
    pub dmx_max: i64,
    pub user_min: f32,
    pub user_max: f32,
    pub home_dmx: i64,
}

/// Conditional range block for an [`EosParamDef`].
#[derive(Debug, Clone, PartialEq)]
pub struct EosRangeBlock {
    pub cond_param_id: Option<u32>,
    pub cond_min: f32,
    pub cond_max: f32,
    pub subranges: Vec<EosSubRange>,
}

/// Decoded Eos parameter definition inside a fixture personality.
#[derive(Debug, Clone, PartialEq)]
pub struct EosParamDef {
    pub param_id: u32,
    pub name: String,
    pub home_dmx: i64,
    pub offset: Option<u16>,
    pub fine_offset: Option<u16>,
    pub num_bytes: u8,
    pub range_blocks: Vec<EosRangeBlock>,
}

/// Decoded Eos fixture personality with DMX mapping and OLC [`FixtureDefinition`].
#[derive(Debug, Clone, PartialEq)]
pub struct EosPersonality {
    pub guid: String,
    pub manufacturer: String,
    pub model: String,
    pub mode_name: String,
    pub is_dimmer: bool,
    pub params: HashMap<u32, EosParamDef>,
    pub definition: FixtureDefinition,
}

fn parse_condition(cond_obj: &EosValue) -> (Option<u32>, f32, f32) {
    let Some((_, cf)) = as_obj_fields(cond_obj) else {
        return (None, 0.0, 0.0);
    };
    if cf.first().and_then(as_int).unwrap_or(0) == 0 {
        return (None, 0.0, 0.0);
    }
    if let Some((_, c_inner)) = cf.get(1).and_then(as_obj_fields)
        && let Some(cond_pid) = c_inner
            .first()
            .and_then(as_int)
            .and_then(|v| u32::try_from(v).ok())
        && let Some((_, bounds_wrap)) = c_inner.get(1).and_then(as_obj_fields)
        && let Some((_, b)) = bounds_wrap.get(1).and_then(as_obj_fields)
        && let (Some(cmin), Some(cmax)) = (b.first().and_then(as_f32), b.get(1).and_then(as_f32))
    {
        return (Some(cond_pid), cmin, cmax);
    }
    (None, 0.0, 0.0)
}

fn parse_subrange(sr: &EosValue) -> Option<EosSubRange> {
    let (_, sf) = as_obj_fields(sr)?;
    if sf.len() < 8 {
        return None;
    }
    let dmx_min = as_int(&sf[1])?;
    let dmx_max = as_int(&sf[2])?;
    let user_min = as_f32(&sf[3])?;
    let user_max = as_f32(&sf[4])?;
    let home_dmx = sf.get(7).and_then(as_int).unwrap_or(dmx_min);
    let label = as_str(&sf[0]).unwrap_or_default().to_string();
    Some(EosSubRange {
        label,
        dmx_min,
        dmx_max,
        user_min,
        user_max,
        home_dmx,
    })
}

fn parse_param_entry(item: &EosValue, param_names: &HashMap<u32, String>) -> Option<EosParamDef> {
    let (_, pf) = as_obj_fields(item)?;
    // Compact synthetic layout: Obj(..., [pid])
    if pf.len() < 3 {
        let pid = pf
            .first()
            .and_then(as_int)
            .and_then(|v| u32::try_from(v).ok())?;
        let name = param_names
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| format!("param_{pid}"));
        return Some(EosParamDef {
            param_id: pid,
            name,
            home_dmx: 0,
            offset: None,
            fine_offset: None,
            num_bytes: 1,
            range_blocks: Vec::new(),
        });
    }

    // Real Eos layout: item[3][4] -> fields[1][2]
    let (_, f1) = as_obj_fields(pf.get(1)?)?;
    let (_, inner) = as_obj_fields(f1.get(2)?)?;
    if inner.len() < 5 {
        return None;
    }
    let pid = as_int(&inner[1]).and_then(|v| u32::try_from(v).ok())?;
    let home_dmx = inner.get(2).and_then(as_int).unwrap_or(0);
    let name = param_names
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| format!("param_{pid}"));

    let mut offset: Option<u16> = None;
    let mut fine_offset: Option<u16> = None;
    let mut num_bytes: u8 = 0;

    if let Some((_, dmx_info)) = pf.get(2).and_then(as_obj_fields)
        && let Some(count) = dmx_info.first().and_then(as_int)
    {
        if count >= 1
            && let Some((_, c_obj)) = dmx_info.get(1).and_then(as_obj_fields)
            && let Some(off) = c_obj
                .first()
                .and_then(as_int)
                .and_then(|v| u16::try_from(v).ok())
        {
            offset = Some(off);
            num_bytes = 1;
        }
        if count >= 2
            && let Some((_, f_obj)) = dmx_info.get(2).and_then(as_obj_fields)
            && let Some(off) = f_obj
                .first()
                .and_then(as_int)
                .and_then(|v| u16::try_from(v).ok())
        {
            fine_offset = Some(off);
            num_bytes = 2;
        }
    }

    let mut range_blocks = Vec::new();
    if let Some((_, ranges_list)) = inner.get(4).and_then(as_obj_fields) {
        for block_raw in ranges_list {
            let Some((_, bf)) = as_obj_fields(block_raw) else {
                continue;
            };
            if bf.len() < 2 {
                continue;
            }
            let (cond_param_id, cond_min, cond_max) = parse_condition(&bf[0]);
            let mut subranges = Vec::new();
            if let Some((_, sr_list)) = bf[1].as_obj_fields_helper() {
                for sr_raw in sr_list {
                    if let Some(sr) = parse_subrange(sr_raw) {
                        subranges.push(sr);
                    }
                }
            }
            range_blocks.push(EosRangeBlock {
                cond_param_id,
                cond_min,
                cond_max,
                subranges,
            });
        }
    }

    Some(EosParamDef {
        param_id: pid,
        name,
        home_dmx,
        offset,
        fine_offset,
        num_bytes,
        range_blocks,
    })
}

trait ObjFieldsExt {
    fn as_obj_fields_helper(&self) -> Option<(u8, &[EosValue])>;
}

impl ObjFieldsExt for EosValue {
    fn as_obj_fields_helper(&self) -> Option<(u8, &[EosValue])> {
        as_obj_fields(self)
    }
}

fn sanitize_channel_ranges(ranges: Vec<ChannelRange>) -> Vec<ChannelRange> {
    let mut out = Vec::with_capacity(ranges.len());
    for mut r in ranges {
        if r.dmx_to < r.dmx_from {
            std::mem::swap(&mut r.dmx_from, &mut r.dmx_to);
        }
        if r.name.is_empty() {
            continue;
        }
        out.push(r);
    }
    out
}

fn build_channel_ranges(param: &EosParamDef) -> Vec<ChannelRange> {
    let Some(block) = param.range_blocks.first() else {
        return Vec::new();
    };
    let is_16 = param.num_bytes >= 2;
    let mut out = Vec::new();
    for sr in &block.subranges {
        let dmx_from = if is_16 {
            (sr.dmx_min >> 8).clamp(0, 255) as u8
        } else {
            sr.dmx_min.clamp(0, 255) as u8
        };
        let dmx_to = if is_16 {
            (sr.dmx_max >> 8).clamp(0, 255) as u8
        } else {
            sr.dmx_max.clamp(0, 255) as u8
        };
        out.push(ChannelRange {
            dmx_from,
            dmx_to,
            name: sr.label.clone(),
            physical_from: Some(sr.user_min),
            physical_to: Some(sr.user_max),
            ..Default::default()
        });
    }
    sanitize_channel_ranges(out)
}

/// Evaluate an Eos physical/user parameter value into normalized `[0.0, 1.0]` DMX space.
pub fn evaluate_eos_param_to_dmx(param: &EosParamDef, raw_val: f32) -> f32 {
    let denom = if param.num_bytes >= 2 { 65535.0 } else { 255.0 };
    if let Some(block) = param.range_blocks.first() {
        for sr in &block.subranges {
            let (umin, umax) = if sr.user_min <= sr.user_max {
                (sr.user_min, sr.user_max)
            } else {
                (sr.user_max, sr.user_min)
            };
            if raw_val >= umin - 1e-3 && raw_val <= umax + 1e-3 {
                let span_u = sr.user_max - sr.user_min;
                let t = if span_u.abs() > 1e-6 {
                    ((raw_val - sr.user_min) / span_u).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dmx = sr.dmx_min as f32 + t * (sr.dmx_max - sr.dmx_min) as f32;
                return (dmx / denom).clamp(0.0, 1.0);
            }
        }
    }
    if param.param_id == 1 {
        if raw_val > 100.0 {
            (raw_val / 65535.0).clamp(0.0, 1.0)
        } else {
            (raw_val / 100.0).clamp(0.0, 1.0)
        }
    } else if raw_val > 255.0 {
        (raw_val / 65535.0).clamp(0.0, 1.0)
    } else {
        (raw_val / 255.0).clamp(0.0, 1.0)
    }
}

/// Extract all fixture personalities from `tree[layout.pers]` keyed by GUID.
pub fn parse_personalities(
    node: Option<&EosValue>,
    param_names: &HashMap<u32, String>,
) -> HashMap<String, EosPersonality> {
    let mut out = HashMap::new();
    let Some((_, top_fields)) = node.and_then(as_obj_fields) else {
        return out;
    };

    // Support both real Eos root list (entries directly in top_fields) and compact wrapper (top_fields[1] = list)
    let entries: &[EosValue] = if let Some(second) = top_fields.get(1)
        && let Some((_, wrapped)) = as_obj_fields(second)
        && top_fields.len() <= 3
    {
        wrapped
    } else {
        top_fields
    };

    for entry in entries {
        let Some((_, pf)) = as_obj_fields(entry) else {
            continue;
        };
        if pf.len() < 7 {
            continue;
        }

        let (guid, manufacturer, model, mode_name, category, footprint, param_slice) = if pf.len()
            >= 17
            && let Some((_, ddef)) = as_obj_fields(&pf[0])
            && ddef.len() >= 9
            && let Some(g) = as_str(&ddef[0])
        {
            let mfr = as_str(&ddef[3]).unwrap_or("Generic").to_string();
            let mdl = as_str(&ddef[4]).unwrap_or("Dimmer").to_string();
            let cat = as_str(&ddef[5]).unwrap_or("").to_string();
            let disp = ddef
                .get(16)
                .and_then(as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(&mdl);
            let mode = if disp == mdl {
                "Standard".to_string()
            } else {
                disp.to_string()
            };
            let fp = pf
                .get(1)
                .and_then(as_int)
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(0);
            let pslice = ddef
                .get(8)
                .and_then(as_obj_fields)
                .and_then(|(_, f)| f.get(1))
                .and_then(as_obj_fields)
                .and_then(|(_, f)| f.get(1..))
                .unwrap_or(&[]);
            (g, mfr, mdl, mode, cat, fp, pslice)
        } else if let Some(g) = as_str(&pf[0]) {
            let mfr = as_str(&pf[3]).unwrap_or("Generic").to_string();
            let mdl = as_str(&pf[4]).unwrap_or("Dimmer").to_string();
            let mode = as_str(&pf[5])
                .filter(|s| !s.is_empty())
                .unwrap_or("Standard")
                .to_string();
            let pslice = pf
                .get(16)
                .or_else(|| pf.get(8))
                .and_then(as_obj_fields)
                .map_or(&[][..], |(_, cf)| cf);
            (g, mfr, mdl, mode, String::new(), 0u16, pslice)
        } else {
            continue;
        };

        let mut parsed_params = Vec::new();
        let mut params_map = HashMap::new();
        for cval in param_slice {
            if let Some(pdef) = parse_param_entry(cval, param_names) {
                params_map.insert(pdef.param_id, pdef.clone());
                parsed_params.push(pdef);
            }
        }
        let has_physical = parsed_params.iter().any(|p| p.offset.is_some());
        let mut channels = Vec::new();
        for (idx, pdef) in parsed_params.iter().enumerate() {
            let offset = if has_physical {
                let Some(off) = pdef.offset else {
                    continue;
                };
                off
            } else {
                idx as u16
            };
            let resolution = if pdef.num_bytes >= 2 {
                Resolution::Bits16
            } else {
                Resolution::Bits8
            };
            let denom = if resolution == Resolution::Bits16 {
                65535.0
            } else {
                255.0
            };
            let default_val = (pdef.home_dmx as f32 / denom).clamp(0.0, 1.0);
            let ct = attr_to_channel_type(&pdef.name);
            let ranges = build_channel_ranges(pdef);
            channels.push(ChannelDefinition {
                channel_type: ct,
                offset,
                fine_offset: pdef.fine_offset,
                label: pdef.name.clone(),
                resolution,
                default_value: default_val,
                highlight_value: if ct == ChannelType::Intensity {
                    1.0
                } else {
                    default_val
                },
                ranges,
            });
        }
        channels.sort_by_key(|c| c.offset);

        let phys_params: Vec<&EosParamDef> =
            params_map.values().filter(|p| p.offset.is_some()).collect();
        let is_dimmer = (category.to_ascii_lowercase().contains("dimmer")
            && phys_params.len() <= 1)
            || (phys_params.len() == 1 && phys_params[0].name == "intensity");

        if channels.is_empty() {
            channels.push(ChannelDefinition::simple(
                ChannelType::Intensity,
                0,
                "intensity",
                0,
                255,
            ));
        }

        let _ = footprint;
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

        let color_profile =
            decode_eos_spd_blob(pf).and_then(|spd| build_color_profile_from_eos_spd(&model, &spd));

        let definition = FixtureDefinition {
            manufacturer: manufacturer.clone(),
            model: model.clone(),
            fixture_type,
            dmx_modes: vec![DmxModeDefinition {
                name: mode_name.clone(),
                description: "Imported from Eos".into(),
                channels,
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 25.0,
            default_beam_ratio: 1.0,
            color_profile,
        };

        out.insert(
            guid.to_string(),
            EosPersonality {
                guid: guid.to_string(),
                manufacturer,
                model,
                mode_name,
                is_dimmer,
                params: params_map,
                definition,
            },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_16bit_offsets_ranges_and_evaluates_physical_params() {
        let subrange = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::Str("Pan".into()),
                EosValue::Uint(0),
                EosValue::Uint(65535),
                EosValue::F32(-270.0),
                EosValue::F32(270.0),
                EosValue::Null,
                EosValue::Null,
                EosValue::Uint(32768),
            ],
        };
        let block = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::Obj {
                    version: 1,
                    fields: vec![EosValue::Uint(0)],
                },
                EosValue::Obj {
                    version: 1,
                    fields: vec![subrange],
                },
            ],
        };
        let inner = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::Null,
                EosValue::Uint(2),
                EosValue::Uint(32768),
                EosValue::Null,
                EosValue::Obj {
                    version: 1,
                    fields: vec![block],
                },
            ],
        };
        let f1 = EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Null, EosValue::Null, inner],
        };
        let dmx_info = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::Uint(2),
                EosValue::Obj {
                    version: 1,
                    fields: vec![EosValue::Uint(4)],
                },
                EosValue::Obj {
                    version: 1,
                    fields: vec![EosValue::Uint(5)],
                },
            ],
        };
        let param_entry = EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Null, f1, dmx_info],
        };

        let mut names = HashMap::new();
        names.insert(2, "pan".to_string());
        let pdef = parse_param_entry(&param_entry, &names).expect("param entry");
        assert_eq!(pdef.offset, Some(4));
        assert_eq!(pdef.fine_offset, Some(5));
        assert_eq!(pdef.num_bytes, 2);

        let mid = evaluate_eos_param_to_dmx(&pdef, 0.0);
        assert!((mid - 0.5).abs() < 1e-3);
        let max = evaluate_eos_param_to_dmx(&pdef, 270.0);
        assert!((max - 1.0).abs() < 1e-3);

        let ranges = build_channel_ranges(&pdef);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0].dmx_from, 0);
        assert_eq!(ranges[0].dmx_to, 255);
    }
}
