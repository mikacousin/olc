//! Reader and full show importer for ETC Eos `.esf3d` / `.esf2` ZIP archives (`showdat.dat`).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, FixtureLibrary, LightingDevice, PatchPart};
use olc_show::{
    ChannelTime, Cue, CuePart, Curve, CurveKind, EffectDefinition, EffectEnvelopeMode, EffectLayer,
    EffectMode, EffectStep, Fader, FaderFlags, FaderType, Group, Lightshow, Palette,
    PaletteCategory, PaletteMode, Sequence, Step, WaveformType,
};

use crate::eos_personality::{
    EosPersonality, evaluate_eos_param_to_dmx, parse_param_categories, parse_param_types,
    parse_personalities,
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

#[derive(Debug, Clone, Copy)]
struct TreeLayout {
    pers: usize,
    params: usize,
    patch: usize,
    objects: usize,
}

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

fn has_patch_rows(node: Option<&EosValue>) -> bool {
    let Some((_, rows)) = node.and_then(as_obj_fields) else {
        return false;
    };
    rows.iter().any(|row| {
        as_obj_fields(row).is_some_and(|(_, pf)| {
            pf.len() >= 10 && as_int(&pf[1]).is_some_and(|v| v > 0) && as_str(&pf[3]).is_some()
        })
    })
}

fn detect_tree_layout(header: u32, root_values: &[EosValue]) -> TreeLayout {
    const MODERN: TreeLayout = TreeLayout {
        pers: 2,
        params: 3,
        patch: 5,
        objects: 6,
    };
    const LEGACY: TreeLayout = TreeLayout {
        pers: 1,
        params: 2,
        patch: 3,
        objects: 4,
    };
    if header <= 107 {
        return LEGACY;
    }
    if root_values.len() > 5
        && has_patch_rows(root_values.get(3))
        && !has_patch_rows(root_values.get(5))
    {
        return LEGACY;
    }
    MODERN
}

fn address_from_linear(linear_1_based: i64) -> Option<DmxAddress> {
    if linear_1_based <= 0 {
        return None;
    }
    let zero = u32::try_from(linear_1_based - 1).ok()?;
    let universe = u16::try_from((zero / 512) + 1).ok()?;
    let address = u16::try_from((zero % 512) + 1).ok()?;
    DmxAddress::new(universe, address).ok()
}

fn parse_patch_records(
    root_values: &[EosValue],
    patch_idx: usize,
    personalities: &HashMap<String, EosPersonality>,
    a3d_patch_chs: &std::collections::HashSet<u32>,
    show: &mut Lightshow,
) -> HashMap<u32, String> {
    let mut ch_pers_guid = HashMap::new();
    let Some((_, patch_entries)) = root_values.get(patch_idx).and_then(as_obj_fields) else {
        return ch_pers_guid;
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
        if ch == 0 {
            continue;
        }

        let raw_label = as_str(&pf[2]).map(str::trim).filter(|s| !s.is_empty());
        let text1 = pf
            .get(54)
            .and_then(as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let label = raw_label
            .or(text1)
            .map_or_else(|| format!("Ch {ch}"), str::to_string);
        let notes = match (raw_label, text1) {
            (Some(l), Some(t)) if t != l => t.to_string(),
            _ => String::new(),
        };

        let pers_uuid = as_str(&pf[3]).unwrap_or_default();
        if !pers_uuid.is_empty() {
            ch_pers_guid
                .entry(ch)
                .or_insert_with(|| pers_uuid.to_string());
        }

        let dmx_linear = as_int(&pf[4]).unwrap_or(0);
        let addr = address_from_linear(dmx_linear);
        let has_dmx = addr.is_some();

        let curve_id = pf
            .get(25)
            .and_then(as_int)
            .filter(|&v| v > 0)
            .and_then(|v| u16::try_from((v as f64 / 10_000.0).round() as i64).ok())
            .unwrap_or(0);
        let proportion = pf
            .get(11)
            .and_then(as_f32)
            .filter(|&v| (0.0..=200.0).contains(&v))
            .map_or(1.0, |v| (v / 100.0).clamp(0.0, 2.0));
        let opts_mask = pf.get(13).and_then(as_int).unwrap_or(0);
        let invert_pan = (opts_mask & 1) != 0;
        let invert_tilt = (opts_mask & 2) != 0;
        let swap_pan_tilt = (opts_mask & 4) != 0;
        let beam_angle = pf
            .get(62)
            .and_then(as_f32)
            .filter(|v| (1.0..=180.0).contains(v));

        let mut gel = String::new();
        for g_idx in [17usize, 18, 19] {
            if let Some(g) = pf
                .get(g_idx)
                .and_then(as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                gel = g.to_string();
                break;
            }
        }

        let mut position = [0.0_f32; 3];
        let mut orientation = [0.0_f32; 3];
        let mut has_transform = false;
        if let Some((_, tf)) = pf.get(64).and_then(as_obj_fields)
            && tf.len() >= 6
            && let (Some(x), Some(y), Some(z), Some(rx), Some(ry), Some(rz)) = (
                as_f32(&tf[0]),
                as_f32(&tf[1]),
                as_f32(&tf[2]),
                as_f32(&tf[3]),
                as_f32(&tf[4]),
                as_f32(&tf[5]),
            )
            && [x, y, z, rx, ry, rz].iter().any(|&v| v != 0.0)
        {
            position = [x, y, z];
            orientation = crate::a3d::eos_euler_to_olc(rx, ry, rz);
            has_transform = true;
        } else {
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
                    position = [x, y, z];
                    orientation = [rx, ry, rz];
                    has_transform = [x, y, z, rx, ry, rz].iter().any(|&v| v != 0.0);
                    break;
                }
            }
        }

        // Multi-part channel: append new PatchPart if device already exists
        if let Some(existing) = show.patch.get_mut(ch) {
            if let Some(a) = addr
                && !existing.parts.iter().any(|p| p.address == a)
            {
                let mut part = PatchPart::new(existing.parts.len() as u16 + 1, a);
                part.curve_id = curve_id;
                part.proportion = proportion;
                existing.parts.push(part);
            }
            continue;
        }

        let pers = personalities.get(pers_uuid);
        let is_non_dimmer = pers.is_some_and(|p| !p.is_dimmer);
        let in_a3d_patch = a3d_patch_chs.contains(&ch);
        let keep_unpatched = is_non_dimmer
            || in_a3d_patch
            || raw_label.is_some()
            || text1.is_some()
            || !gel.is_empty()
            || has_transform
            || beam_angle.is_some()
            || curve_id > 0
            || (proportion - 1.0).abs() > 1e-3;
        if !has_dmx && !keep_unpatched {
            continue;
        }

        let def = pers.map_or(&fallback, |p| &p.definition);
        let mode_name = pers.map(|p| p.mode_name.as_str());

        if let Ok(mut dev) = LightingDevice::from_definition(ch, label, def, mode_name, addr) {
            if let Some(first_part) = dev.parts.first_mut() {
                first_part.curve_id = curve_id;
                first_part.proportion = proportion;
            }
            dev.invert_pan = invert_pan;
            dev.invert_tilt = invert_tilt;
            dev.swap_pan_tilt = swap_pan_tilt;
            dev.notes = notes;
            dev.gel = gel;
            dev.position = position;
            dev.orientation = orientation;
            dev.color_profile.clone_from(&def.color_profile);
            if let Some(ba) = beam_angle {
                dev.beam_angle = ba;
            }
            if show.patch.add_device(dev.clone()).is_err() {
                dev.parts.clear();
                let _ = show.patch.add_device(dev);
            }
        }
    }

    ch_pers_guid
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

fn extract_palette_ref(v_node_fields: &[EosValue]) -> Option<(PaletteCategory, f64)> {
    let ref_kind = v_node_fields.get(2).and_then(as_int)?;
    let (_, ref_obj) = v_node_fields.get(5).and_then(as_obj_fields)?;
    let raw_num = ref_obj.first().and_then(as_int)?;
    if raw_num <= 0 {
        return None;
    }
    let num = raw_num as f64 / 10_000.0;
    match ref_kind {
        4 => Some((PaletteCategory::Preset, num)),
        3 => {
            let cat_id = ref_obj.get(1).and_then(as_int)?;
            let cat = match cat_id {
                1 => PaletteCategory::Intensity,
                2 => PaletteCategory::Focus,
                3 => PaletteCategory::Color,
                4..=6 => PaletteCategory::Beam,
                _ => return None,
            };
            Some((cat, num))
        }
        _ => None,
    }
}

struct ParamDecodeCtx<'a> {
    param_table: &'a HashMap<u32, String>,
    personalities: &'a HashMap<String, EosPersonality>,
    ch_pers_guid: &'a HashMap<u32, String>,
}

struct DecodedChannelTarget<'a> {
    channels: &'a mut BTreeMap<u32, f32>,
    device_values: &'a mut BTreeMap<u32, BTreeMap<String, f32>>,
    palette_refs: Option<&'a mut BTreeMap<u32, Vec<(PaletteCategory, f64)>>>,
}

fn decode_param_value(ctx: &ParamDecodeCtx<'_>, ch: u32, pid: u32, raw: f32) -> f32 {
    if pid == 1 {
        return if raw > 100.0 {
            (raw / 65535.0).clamp(0.0, 1.0)
        } else {
            (raw / 100.0).clamp(0.0, 1.0)
        };
    }
    if let Some(guid) = ctx.ch_pers_guid.get(&ch)
        && let Some(pers) = ctx.personalities.get(guid)
        && let Some(pdef) = pers.params.get(&pid)
    {
        return evaluate_eos_param_to_dmx(pdef, raw);
    }
    if raw > 100.0 {
        (raw / 65535.0).clamp(0.0, 1.0)
    } else {
        (raw / 255.0).clamp(0.0, 1.0)
    }
}

fn insert_param_value(
    ctx: &ParamDecodeCtx<'_>,
    out: &mut DecodedChannelTarget<'_>,
    ch: u32,
    pid: u32,
    raw: f32,
) {
    let norm = decode_param_value(ctx, ch, pid, raw);
    if pid == 1 {
        out.channels.insert(ch, norm);
    } else {
        let attr = ctx
            .param_table
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| format!("param_{pid}"));
        out.device_values.entry(ch).or_default().insert(attr, norm);
    }
}

fn apply_channel_pfields(
    ch: u32,
    pfields: &[EosValue],
    ctx: &ParamDecodeCtx<'_>,
    out: &mut DecodedChannelTarget<'_>,
) {
    let mut pidx = 0usize;
    while pidx + 1 < pfields.len() {
        // Stop at trailing channel footer Obj(1, ...)
        if let Some((1, _)) = as_obj_fields(&pfields[pidx]) {
            break;
        }
        if let Some(pid) = as_int(&pfields[pidx]).and_then(|v| u32::try_from(v).ok()) {
            // Check complex Eos v_node inside pfields[pidx + 1]
            if let Some((_, val_obj)) = as_obj_fields(&pfields[pidx + 1])
                && let Some((_, v2)) = val_obj.first().and_then(as_obj_fields)
            {
                let v_node = v2
                    .get(8)
                    .and_then(as_obj_fields)
                    .or_else(|| v2.first().and_then(as_obj_fields));
                if let Some((_, vn_fields)) = v_node
                    && let Some(raw) = vn_fields.first().and_then(as_f32)
                {
                    insert_param_value(ctx, out, ch, pid, raw);
                    if let Some(pref) = extract_palette_ref(vn_fields)
                        && let Some(refs_map) = out.palette_refs.as_deref_mut()
                    {
                        let list = refs_map.entry(ch).or_default();
                        if !list.contains(&pref) {
                            list.push(pref);
                        }
                    }
                    pidx += 2;
                    // Optional trailing flat_count + flat pairs
                    if let Some(flat_cnt) = pfields
                        .get(pidx)
                        .and_then(as_int)
                        .and_then(|v| usize::try_from(v).ok())
                    {
                        pidx += 1;
                        for _ in 0..flat_cnt {
                            if pidx + 1 < pfields.len()
                                && let Some(f_pid) =
                                    as_int(&pfields[pidx]).and_then(|v| u32::try_from(v).ok())
                                && let Some(f_raw) = as_f32(&pfields[pidx + 1])
                            {
                                insert_param_value(ctx, out, ch, f_pid, f_raw);
                                pidx += 2;
                            } else {
                                break;
                            }
                        }
                    }
                    continue;
                }
            }

            // Compact (pid, f32/f64/Obj-wrap) — do not match bare Int/Uint (e.g. header count + pid)
            if let Some(raw) = match &pfields[pidx + 1] {
                EosValue::F32(v) => Some(*v),
                EosValue::F64(v) => Some(*v as f32),
                EosValue::Obj { fields: vwrap, .. } => find_first_float(vwrap),
                EosValue::Int(_) | EosValue::Uint(_) | EosValue::Str(_) | EosValue::Null => None,
            } {
                insert_param_value(ctx, out, ch, pid, raw);
                pidx += 2;
                continue;
            }
        }
        pidx += 1;
    }
}

fn extract_channel_params_from_obj(
    val: &EosValue,
    ctx: &ParamDecodeCtx<'_>,
    out: &mut DecodedChannelTarget<'_>,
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
            apply_channel_pfields(ch, pfields, ctx, out);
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
                        apply_channel_pfields(clone_ch, pfields, ctx, out);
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
            apply_channel_pfields(ch, pfields, ctx, out);
            idx += 2;
            continue;
        }
        extract_channel_params_from_obj(&fields[idx], ctx, out);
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
    let delay_ms = tf.get(1).and_then(as_f32).unwrap_or(0.0);
    Some(((time_ms / 1000.0).max(0.0), (delay_ms / 1000.0).max(0.0)))
}

fn extract_ms_time_pair_explicit(val: &EosValue) -> Option<(Option<f32>, Option<f32>)> {
    let (_, tf) = as_obj_fields(val)?;
    let t_explicit = tf.len() <= 3 || matches!(tf[3], EosValue::Null);
    let d_explicit = tf.len() > 2 && matches!(tf[2], EosValue::Null);
    let t_sec = if t_explicit {
        tf.first().and_then(as_f32).map(|v| (v / 1000.0).max(0.0))
    } else {
        None
    };
    let d_sec = if d_explicit {
        tf.get(1).and_then(as_f32).map(|v| (v / 1000.0).max(0.0))
    } else {
        None
    };
    if t_sec.is_some() || d_sec.is_some() {
        Some((t_sec, d_sec))
    } else {
        None
    }
}

fn parse_cue_parts_from_obj(cue25: Option<&EosValue>, default_time: f32) -> Vec<CuePart> {
    let mut parts = Vec::new();
    let Some((_, pf)) = cue25.and_then(as_obj_fields) else {
        return parts;
    };
    let count = pf.first().and_then(as_int).unwrap_or(0);
    if count <= 1 {
        return parts;
    }
    let mut i = 1usize;
    while i + 1 < pf.len() {
        if let Some(pnum) = as_int(&pf[i]).and_then(|v| u16::try_from(v).ok())
            && pnum >= 1
            && let Some((_, p_obj)) = as_obj_fields(&pf[i + 1])
            && let Some((_, t_block)) = p_obj.get(6).and_then(as_obj_fields)
        {
            let (time_in, delay_in) = t_block
                .get(1)
                .and_then(extract_ms_time_pair)
                .unwrap_or((default_time, 0.0));
            let (time_out, delay_out) = t_block
                .get(2)
                .and_then(extract_ms_time_pair)
                .unwrap_or((time_in, delay_in));
            let (time_pos, delay_pos) = t_block
                .get(3)
                .and_then(extract_ms_time_pair_explicit)
                .unwrap_or((None, None));
            let (time_col, delay_col) = t_block
                .get(4)
                .and_then(extract_ms_time_pair_explicit)
                .unwrap_or((None, None));
            let (time_bm, delay_bm) = t_block
                .get(5)
                .and_then(extract_ms_time_pair_explicit)
                .unwrap_or((None, None));
            let label = p_obj
                .get(7)
                .and_then(as_obj_fields)
                .and_then(|(_, lf)| lf.get(1))
                .and_then(as_str)
                .unwrap_or_default()
                .to_string();
            parts.push(CuePart {
                part_number: pnum,
                label,
                time_in,
                time_out,
                delay_in,
                delay_out,
                time_position: time_pos,
                delay_position: delay_pos,
                time_color: time_col,
                delay_color: delay_col,
                time_beam: time_bm,
                delay_beam: delay_bm,
            });
        }
        i += 2;
    }
    parts
}

fn parse_cue_hang_sec(cue21: Option<&EosValue>) -> Option<f32> {
    let (_, cf) = cue21.and_then(as_obj_fields)?;
    if cf.first().and_then(as_int).unwrap_or(0) < 1 {
        return None;
    }
    for act in cf.iter().skip(1) {
        if let Some((_, af)) = as_obj_fields(act)
            && af.get(3).and_then(as_int) == Some(1)
            && let Some(ms) = af.get(1).and_then(as_f32)
        {
            return Some((ms / 1000.0).max(0.0));
        }
    }
    None
}

fn parse_cue_effect_refs(val: Option<&EosValue>) -> Vec<u32> {
    let mut refs = Vec::new();
    let Some((_, ef)) = val.and_then(as_obj_fields) else {
        return refs;
    };
    for node in ef {
        if let Some(eid) = as_int(node).and_then(|v| u32::try_from(v / 10_000).ok())
            && eid > 0
            && !refs.contains(&eid)
        {
            refs.push(eid);
        } else if let Some((_, inner)) = as_obj_fields(node)
            && let Some(eid) = inner
                .first()
                .and_then(as_int)
                .and_then(|v| u32::try_from(v / 10_000).ok())
            && eid > 0
            && !refs.contains(&eid)
        {
            refs.push(eid);
        }
    }
    refs
}

type FaderConfigSlot = (u16, u16, u32, u32, u8);

fn parse_fader_config(fields: &[EosValue]) -> Option<Vec<FaderConfigSlot>> {
    if fields.len() < 33 || as_int(&fields[0]) != Some(30) {
        return None;
    }
    let (_, f1) = as_obj_fields(fields.get(1)?)?;
    if f1.len() < 11 || as_int(&f1[0]) != Some(10) {
        return None;
    }
    if let Some((_, tbl)) = fields.last().and_then(as_obj_fields)
        && tbl.len() >= 11
        && as_int(&tbl[0]).unwrap_or(0) > 0
    {
        let mut slots = Vec::new();
        let mut k = 8usize;
        while k + 2 < tbl.len() {
            let meta_obj = &tbl[k + 1];
            let target_obj = &tbl[k + 2];
            k += 3;
            if let Some((_, mf)) = as_obj_fields(meta_obj)
                && let Some((_, m0)) = mf.first().and_then(as_obj_fields)
                && let Some(raw_num) = m0.first().and_then(as_int)
                && let Some((_, tf)) = as_obj_fields(target_obj)
                && let Some(raw_kind) = tf.first().and_then(as_int)
            {
                let fader_num = raw_num + 1;
                if fader_num < 1 {
                    continue;
                }
                let page = (((fader_num - 1) / 10) + 1) as u16;
                let slot = ((fader_num - 1) % 10) as u16;
                let width = mf
                    .get(17)
                    .and_then(as_obj_fields)
                    .and_then(|(_, m17)| m17.get(17))
                    .and_then(as_obj_fields)
                    .and_then(|(_, m19)| m19.get(1))
                    .and_then(as_int)
                    .and_then(|w| u8::try_from(w).ok())
                    .filter(|&w| w >= 1)
                    .unwrap_or(1);
                let tid = tf
                    .get(5)
                    .and_then(as_obj_fields)
                    .and_then(|(_, rf)| rf.first())
                    .and_then(as_int)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0);
                if raw_kind == 2 && tid > 0 {
                    slots.push((page, slot, tid, 8, width));
                } else if raw_kind == 7 && tid > 0 {
                    slots.push((page, slot, tid, 7, width));
                } else if raw_kind == 30 {
                    slots.push((page, slot, tid.max(1), 30, width));
                }
            }
        }
        return Some(slots);
    }

    let mut slots = Vec::new();
    for (p_idx, page_val) in fields.iter().skip(1).take(30).enumerate() {
        let Some((_, page)) = as_obj_fields(page_val) else {
            continue;
        };
        if page.len() < 11 {
            continue;
        }
        for (f_idx, slot_val) in page.iter().skip(1).take(10).enumerate() {
            if let Some((_, sf)) = as_obj_fields(slot_val)
                && sf.len() >= 2
                && let (Some(tid), Some(ttype)) = (
                    as_int(&sf[0]).and_then(|v| u32::try_from(v).ok()),
                    as_int(&sf[1]).and_then(|v| u32::try_from(v).ok()),
                )
                && tid > 0
            {
                slots.push(((p_idx + 1) as u16, f_idx as u16, tid, ttype, 1));
            }
        }
    }
    Some(slots)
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
        curve_id: None,
    }
}

fn extract_effect_curve_points(curve_obj: &EosValue) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    let Some((_, cf)) = as_obj_fields(curve_obj) else {
        return pts;
    };
    for node in cf {
        if let Some((_, pf)) = as_obj_fields(node)
            && pf.len() >= 2
            && let (Some(x), Some(y)) = (as_f32(&pf[0]), as_f32(&pf[1]))
            && (0.0..=1.0).contains(&x)
            && (-1.0..=1.0).contains(&y)
        {
            pts.push((x, y));
        }
    }
    pts
}

fn decode_esf3d_effect(
    eid: u32,
    label: String,
    fields: &[EosValue],
    curves: &mut olc_show::CurveManager,
) -> EffectDefinition {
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
                let step_label = st
                    .get(1)
                    .and_then(as_str)
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| format!("Step {}", steps.len() + 1), str::to_string);
                steps.push(EffectStep {
                    channels,
                    device_values: BTreeMap::new(),
                    palette_refs: BTreeMap::new(),
                    in_time,
                    dwell_time,
                    out_time: 0.0,
                    label: step_label,
                });
            }
            si += 2;
        }
    }

    let mut layers = Vec::new();
    if steps.is_empty() {
        let curve_pts = fields
            .get(23)
            .map(extract_effect_curve_points)
            .unwrap_or_default();
        if curve_pts.len() >= 2 {
            let mut cid = 1000u16;
            while curves.get(cid).is_some() && cid < u16::MAX {
                cid += 1;
            }
            let mut curve = Curve::linear(cid, format!("{resolved_label} Curve"), true);
            curve.kind = CurveKind::Interpolate {
                points: curve_pts
                    .into_iter()
                    .map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
                    .collect(),
            };
            curves.insert(curve);
            let mut layer = default_layer("intensity", WaveformType::Curve, 0.0);
            layer.curve_id = Some(cid);
            layers.push(layer);
        } else {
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

fn classify_palette_category(
    param_categories: &HashMap<u32, u32>,
    channels: &BTreeMap<u32, f32>,
    device_values: &BTreeMap<u32, BTreeMap<String, f32>>,
    param_table: &HashMap<u32, String>,
) -> PaletteCategory {
    let mut has_pos = false;
    let mut has_col = false;
    let mut has_beam = false;
    let has_int = !channels.is_empty();

    for attr_map in device_values.values() {
        for attr in attr_map.keys() {
            if let Some((&pid, _)) = param_table.iter().find(|(_, name)| *name == attr)
                && let Some(&cat) = param_categories.get(&pid)
            {
                match cat {
                    2 => has_pos = true,
                    3 => has_col = true,
                    4..=6 => has_beam = true,
                    _ => {}
                }
            }
            if attr == "pan" || attr == "tilt" {
                has_pos = true;
            } else if matches!(
                attr.as_str(),
                "red" | "green" | "blue" | "cyan" | "magenta" | "yellow" | "white" | "amber"
            ) {
                has_col = true;
            } else if matches!(attr.as_str(), "zoom" | "focus" | "iris" | "prism" | "frost") {
                has_beam = true;
            }
        }
    }
    let kinds = u8::from(has_pos) + u8::from(has_col) + u8::from(has_beam) + u8::from(has_int);
    if kinds > 1 {
        PaletteCategory::Preset
    } else if has_pos {
        PaletteCategory::Focus
    } else if has_col {
        PaletteCategory::Color
    } else if has_beam {
        PaletteCategory::Beam
    } else if has_int {
        PaletteCategory::Intensity
    } else {
        PaletteCategory::Preset
    }
}

fn cue_num_key(cue_num: f64) -> u64 {
    (cue_num.max(0.0) * 10_000.0).round() as u64
}

fn parse_show_objects(
    root_values: &[EosValue],
    objects_idx: usize,
    param_table: &HashMap<u32, String>,
    param_categories: &HashMap<u32, u32>,
    personalities: &HashMap<String, EosPersonality>,
    ch_pers_guid: &HashMap<u32, String>,
    show: &mut Lightshow,
) {
    let ctx = ParamDecodeCtx {
        param_table,
        personalities,
        ch_pers_guid,
    };
    let mut cuelist_order: Vec<u32> = Vec::new();
    let mut cuelist_labels: HashMap<u32, String> = HashMap::new();
    let mut cuelist_start_cues: HashMap<u64, u32> = HashMap::new();
    let mut raw_cues: Vec<(Option<u32>, f64, Step)> = Vec::new();
    let mut fader_slots_from_config = Vec::new();
    let mut submasters_by_num: HashMap<u32, (String, Option<u32>)> = HashMap::new();
    let mut submaster_faders_fallback: Vec<(u32, String, Option<u32>)> = Vec::new();

    for item in root_values.iter().skip(objects_idx) {
        let Some((ver, fields)) = as_obj_fields(item) else {
            continue;
        };

        // Show Metadata record
        if ver == 1
            && fields.len() == 9
            && let Some(title) = as_str(&fields[3])
            && !title.is_empty()
        {
            show.name = title.to_string();
            continue;
        }

        // FaderConfig record
        if let Some(slots) = parse_fader_config(fields) {
            fader_slots_from_config.extend(slots);
            continue;
        }

        // Playback start-cue record: Python len == 8 -> fields.len() == 6
        if fields.len() == 6
            && let Some((_, f0)) = as_obj_fields(&fields[0])
            && let (Some(raw_cue), Some(cl_id)) = (
                f0.first().and_then(as_int).filter(|&v| v > 0),
                f0.get(1)
                    .and_then(as_int)
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|&v| v > 0),
            )
        {
            cuelist_start_cues.insert(cue_num_key(raw_cue as f64 / 10_000.0), cl_id);
            continue;
        }

        // CueList record: Python len == 27 -> fields.len() == 25
        if fields.len() == 25
            && let Some(cl_id) = as_int(&fields[0]).and_then(|v| u32::try_from(v).ok())
            && cl_id > 0
        {
            let label = fields
                .get(2)
                .and_then(as_str)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("CueList {cl_id}"), str::to_string);
            if !cuelist_order.contains(&cl_id) {
                cuelist_order.push(cl_id);
            }
            cuelist_labels.insert(cl_id, label.clone());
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
            let mut chans = Vec::new();
            let skip_n = if gfields.len() >= 4 { 4 } else { 1 };
            for v in gfields.iter().skip(skip_n) {
                if let Some(ch) = as_int(v).and_then(|n| u32::try_from(n).ok())
                    && ch > 0
                    && !chans.contains(&ch)
                {
                    chans.push(ch);
                }
            }
            if !chans.is_empty() {
                let grp = Group {
                    index: gid,
                    text: if label.is_empty() {
                        format!("Group {gid}")
                    } else {
                        label
                    },
                    channels: chans,
                };
                show.groups.insert(grp);
            }
            continue;
        }

        // Curve record: real Eos len == 3 (Python 5) with cfields.len() > 8, or synthetic
        if fields.len() >= 3
            && let Some((raw_id, label)) = extract_target_header(&fields[1])
            && raw_id > 0
            && let Some((_, cfields)) = as_obj_fields(&fields[2])
        {
            let cid = ((raw_id / 10_000).max(1)).min(u32::from(u16::MAX)) as u16;
            let is_stepped = matches!(fields[0], EosValue::Null);
            let mut points = Vec::new();
            if fields.len() == 3 && cfields.len() > 8 {
                let pts_raw = &cfields[8..];
                let mut idx_p = 0usize;
                while idx_p + 1 < pts_raw.len() {
                    if let Some(x_val) = as_f32(&pts_raw[idx_p])
                        && let Some((_, y_obj)) = as_obj_fields(&pts_raw[idx_p + 1])
                        && let Some(y_val) = y_obj.first().and_then(as_f32)
                    {
                        points.push((
                            (x_val / 100.0).clamp(0.0, 1.0),
                            (y_val / 100.0).clamp(0.0, 1.0),
                        ));
                    }
                    idx_p += 2;
                }
            } else if as_int(&fields[0]) == Some(0) {
                for node in cfields {
                    if let Some((_, pf)) = as_obj_fields(node)
                        && pf.len() >= 2
                        && let (Some(x), Some(y)) = (as_f32(&pf[0]), as_f32(&pf[1]))
                        && (0.0..=1.0).contains(&x)
                        && (0.0..=1.0).contains(&y)
                    {
                        points.push((x, y));
                    }
                }
            }
            if !points.is_empty() || as_int(&fields[0]) == Some(0) {
                let mut curve = Curve::linear(
                    cid,
                    if label.is_empty() {
                        format!("Curve {cid}")
                    } else {
                        label
                    },
                    true,
                );
                if !points.is_empty() {
                    curve.kind = if is_stepped {
                        CurveKind::Stepped { points }
                    } else {
                        CurveKind::Interpolate { points }
                    };
                }
                show.curves.insert(curve);
                continue;
            }
        }

        // Palette / Preset record:
        // Real Eos len == 7 or 8 (Python 9 or 10) with hdr_idx = fields.len() - 5,
        // or synthetic [None, None, None, Obj(hdr), Obj(ch)]
        let pal_indices = if (fields.len() == 7 || fields.len() == 8)
            && extract_target_header(&fields[fields.len() - 5]).is_some()
            && as_obj_fields(&fields[fields.len() - 4]).is_some_and(|(_, cf)| cf.len() >= 3)
        {
            Some(fields.len() - 5)
        } else if fields.len() >= 5
            && matches!(fields[0], EosValue::Null)
            && matches!(fields[1], EosValue::Null)
            && matches!(fields[2], EosValue::Null)
            && extract_target_header(&fields[3]).is_some()
        {
            Some(3)
        } else {
            None
        };

        if let Some(hdr_idx) = pal_indices
            && let Some((raw_id, label)) = extract_target_header(&fields[hdr_idx])
        {
            let pid = (raw_id as f64 / 10_000.0).max(0.0001);
            let mut channels = BTreeMap::new();
            let mut device_values = BTreeMap::new();
            let mut out = DecodedChannelTarget {
                channels: &mut channels,
                device_values: &mut device_values,
                palette_refs: None,
            };
            extract_channel_params_from_obj(&fields[hdr_idx + 1], &ctx, &mut out);
            if channels.is_empty() && device_values.is_empty() {
                continue;
            }
            let category =
                classify_palette_category(param_categories, &channels, &device_values, param_table);

            let mut pal = Palette::new(
                category,
                pid,
                if label.is_empty() {
                    format!("Palette {pid}")
                } else {
                    label
                },
            );

            if let Some(bt_val) = fields.get(hdr_idx + 2) {
                let mut bt_ch = BTreeMap::new();
                let mut bt_dev = BTreeMap::new();
                let mut bt_out = DecodedChannelTarget {
                    channels: &mut bt_ch,
                    device_values: &mut bt_dev,
                    palette_refs: None,
                };
                extract_channel_params_from_obj(bt_val, &ctx, &mut bt_out);
                if !bt_ch.is_empty() || !bt_dev.is_empty() {
                    pal.mode = PaletteMode::ByType;
                    for (ch, lvl) in bt_ch {
                        if let Some(dev) = show.patch.get(ch) {
                            let tk = format!("{}/{}", dev.manufacturer, dev.model);
                            pal.by_type_channels.insert(tk, lvl);
                        }
                    }
                    for (ch, vals) in bt_dev {
                        if let Some(dev) = show.patch.get(ch) {
                            let tk = format!("{}/{}", dev.manufacturer, dev.model);
                            pal.by_type_values.entry(tk).or_default().extend(vals);
                        }
                    }
                }
            }

            pal.channels = channels;
            pal.device_values = device_values;
            show.palettes.insert(pal);
            continue;
        }

        // Effect record: real Eos len == 25 (Python 27) with fields[22] len >= 10, or synthetic nulls at 1..=21
        if fields.len() >= 23
            && let Some((raw_id, label)) = extract_target_header(&fields[0])
            && raw_id > 0
            && let Some((_, efields)) = as_obj_fields(&fields[22])
            && ((fields.len() == 25 && efields.len() >= 10)
                || fields[1..22].iter().all(|v| matches!(v, EosValue::Null)))
        {
            let eid = (raw_id / 10_000).max(1);
            let eff = decode_esf3d_effect(eid, label, fields, &mut show.curves);
            show.effects.insert(eff);
            continue;
        }

        // Cue record: real Eos len 28..=29 (Python 30..=31) or synthetic len == 19 with nulls at 1..=16
        if (fields.len() == 28
            || fields.len() == 29
            || (fields.len() == 19 && fields[1..17].iter().all(|v| matches!(v, EosValue::Null))))
            && let Some((raw_id, label)) = extract_target_header(&fields[0])
            && raw_id > 0
            && as_obj_fields(&fields[17]).is_some()
        {
            let explicit_cl = fields
                .get(18)
                .and_then(as_obj_fields)
                .and_then(|(_, cf)| cf.get(1))
                .and_then(as_int)
                .or_else(|| fields.get(1).and_then(as_int))
                .and_then(|v| u32::try_from(v).ok())
                .filter(|&v| v > 0 && (cuelist_order.is_empty() || cuelist_order.contains(&v)));
            let cue_num = f64::from(raw_id) / 10_000.0;
            let mut time_in = 5.0_f32;
            let mut delay_in = 0.0_f32;
            let mut time_out = None;
            let mut delay_out = None;
            let mut time_pos = None;
            let mut delay_pos = None;
            let mut time_col = None;
            let mut delay_col = None;
            let mut time_bm = None;
            let mut delay_bm = None;
            if let Some((_, tfields)) = as_obj_fields(&fields[17]) {
                if let Some((t_up, d_up)) = tfields.get(1).and_then(extract_ms_time_pair) {
                    time_in = t_up;
                    delay_in = d_up;
                }
                if let Some((t_dn, d_dn)) = tfields.get(2).and_then(extract_ms_time_pair) {
                    time_out = Some(t_dn);
                    delay_out = Some(d_dn);
                }
                if let Some((t, d)) = tfields.get(3).and_then(extract_ms_time_pair_explicit) {
                    time_pos = t;
                    delay_pos = d;
                }
                if let Some((t, d)) = tfields.get(4).and_then(extract_ms_time_pair_explicit) {
                    time_col = t;
                    delay_col = d;
                }
                if let Some((t, d)) = tfields.get(5).and_then(extract_ms_time_pair_explicit) {
                    time_bm = t;
                    delay_bm = d;
                }
            }
            let mut cue = Cue::new(
                explicit_cl.unwrap_or(1),
                cue_num,
                if label.is_empty() {
                    format!("Cue {cue_num}")
                } else {
                    label
                },
            );
            cue.is_int_block = !matches!(fields.get(10), None | Some(EosValue::Null));
            cue.is_block = !matches!(fields.get(11), None | Some(EosValue::Null));
            cue.is_assert = !matches!(fields.get(12), None | Some(EosValue::Null));
            if let Some(notes) = fields
                .get(14)
                .and_then(as_str)
                .or_else(|| fields.get(15).and_then(as_str))
            {
                cue.notes = notes.to_string();
            }
            cue.parts = parse_cue_parts_from_obj(fields.get(23), time_in);
            if (time_pos.is_some() || time_col.is_some() || time_bm.is_some())
                && !cue.parts.iter().any(|p| p.part_number == 1)
            {
                cue.parts.insert(
                    0,
                    CuePart {
                        part_number: 1,
                        label: String::new(),
                        time_in,
                        time_out: time_out.unwrap_or(time_in),
                        delay_in,
                        delay_out: delay_out.unwrap_or(delay_in),
                        time_position: time_pos,
                        delay_position: delay_pos,
                        time_color: time_col,
                        delay_color: delay_col,
                        time_beam: time_bm,
                        delay_beam: delay_bm,
                    },
                );
            }
            cue.effect_refs = parse_cue_effect_refs(fields.get(21));
            for extra_eid in parse_cue_effect_refs(fields.get(24)) {
                if !cue.effect_refs.contains(&extra_eid) {
                    cue.effect_refs.push(extra_eid);
                }
            }

            {
                let mut out = DecodedChannelTarget {
                    channels: &mut cue.channels,
                    device_values: &mut cue.device_values,
                    palette_refs: Some(&mut cue.palette_refs),
                };
                if let Some(ch_obj) = fields.get(20).filter(|v| as_obj_fields(v).is_some()) {
                    extract_channel_params_from_obj(ch_obj, &ctx, &mut out);
                } else {
                    for extra in fields.iter().skip(18) {
                        extract_channel_params_from_obj(extra, &ctx, &mut out);
                    }
                }
            }

            if !cue.channels.is_empty() && delay_in > 0.0 {
                for &ch in cue.channels.keys() {
                    cue.channel_times.entry(ch).or_insert(ChannelTime {
                        delay_in,
                        time_in,
                        delay_out: delay_out.unwrap_or(delay_in),
                        time_out: time_out.unwrap_or(time_in),
                    });
                }
            }

            let mut step = Step::new(cue, time_in, time_out.unwrap_or(time_in));
            step.delay_in = delay_in;
            step.delay_out = delay_out.unwrap_or(delay_in);
            step.wait = parse_cue_hang_sec(fields.get(19));
            raw_cues.push((explicit_cl, cue_num, step));
            continue;
        }

        // Submaster record: real Eos len == 19 (Python 21) with Obj at fields[14],
        // or synthetic len >= 15 with nulls at 1..=13 (excludes Macros where fields[14] is Int).
        if fields.len() >= 15
            && let Some((raw_id, label)) = extract_target_header(&fields[0])
            && raw_id > 0
            && ((fields.len() == 19 && as_obj_fields(&fields[14]).is_some())
                || fields[1..14].iter().all(|v| matches!(v, EosValue::Null)))
        {
            let sub_id = if raw_id >= 10_000 {
                raw_id / 10_000
            } else {
                raw_id
            }
            .max(1);
            let resolved_label = if label.is_empty() {
                format!("Sub {sub_id}")
            } else {
                label
            };
            let mut pal = Palette::new(
                PaletteCategory::Preset,
                f64::from(sub_id),
                resolved_label.clone(),
            );
            let mut out = DecodedChannelTarget {
                channels: &mut pal.channels,
                device_values: &mut pal.device_values,
                palette_refs: None,
            };
            if let Some(sub_obj) = fields
                .get(14)
                .filter(|v| as_obj_fields(v).is_some())
                .or_else(|| fields.get(15).filter(|v| as_obj_fields(v).is_some()))
            {
                extract_channel_params_from_obj(sub_obj, &ctx, &mut out);
            }
            let first_eff = parse_cue_effect_refs(fields.get(15))
                .into_iter()
                .next()
                .or_else(|| parse_cue_effect_refs(fields.get(16)).into_iter().next());
            if (first_eff.is_none() || !pal.channels.is_empty() || !pal.device_values.is_empty())
                && show
                    .palettes
                    .get(PaletteCategory::Preset, f64::from(sub_id))
                    .is_none()
            {
                show.palettes.insert(pal);
            }
            submasters_by_num.insert(sub_id, (resolved_label.clone(), first_eff));
            submaster_faders_fallback.push((sub_id, resolved_label, first_eff));
        }
    }

    // Two-pass CueList assignment matching legacy `src/files/eos/parser.py`
    let mut used_nums: HashMap<u32, std::collections::HashSet<u64>> = HashMap::new();
    let mut explicit_anchors: Vec<(f64, u32)> = Vec::new();
    let mut deferred_cues: Vec<(f64, Step)> = Vec::new();

    for (explicit_cl, cue_num, mut step) in raw_cues {
        if let Some(cl) = explicit_cl {
            step.cue.sequence = cl;
            used_nums
                .entry(cl)
                .or_default()
                .insert(cue_num_key(cue_num));
            explicit_anchors.push((cue_num, cl));
            let cl_label = cuelist_labels
                .get(&cl)
                .cloned()
                .unwrap_or_else(|| format!("CueList {cl}"));
            let seq = show
                .sequences
                .entry(cl)
                .or_insert_with(|| Sequence::new(cl, cl_label));
            seq.insert_step(step);
        } else {
            deferred_cues.push((cue_num, step));
        }
    }

    if cuelist_order.is_empty() {
        cuelist_order.push(1);
    }

    for (cue_num, mut step) in deferred_cues {
        let key = cue_num_key(cue_num);
        let target_cl = if let Some(&start_cl) = cuelist_start_cues.get(&key)
            && !used_nums.get(&start_cl).is_some_and(|s| s.contains(&key))
        {
            start_cl
        } else if !explicit_anchors.is_empty() {
            let mut candidates = explicit_anchors.clone();
            candidates.sort_by(|a, b| (a.0 - cue_num).abs().total_cmp(&(b.0 - cue_num).abs()));
            candidates
                .iter()
                .find(|&&(_, cl)| !used_nums.get(&cl).is_some_and(|s| s.contains(&key)))
                .map_or(candidates[0].1, |&(_, cl)| cl)
        } else {
            cuelist_order
                .iter()
                .copied()
                .find(|&cl| !used_nums.get(&cl).is_some_and(|s| s.contains(&key)))
                .unwrap_or(cuelist_order[0])
        };

        used_nums.entry(target_cl).or_default().insert(key);
        step.cue.sequence = target_cl;
        let cl_label = cuelist_labels
            .get(&target_cl)
            .cloned()
            .unwrap_or_else(|| format!("CueList {target_cl}"));
        let seq = show
            .sequences
            .entry(target_cl)
            .or_insert_with(|| Sequence::new(target_cl, cl_label));
        seq.insert_step(step);
    }

    if show.sequences.values().any(|s| !s.steps.is_empty()) {
        show.sequences.retain(|_, s| !s.steps.is_empty());
    }

    if fader_slots_from_config.is_empty() {
        for (slot, (sub_id, label, eff_opt)) in submaster_faders_fallback.into_iter().enumerate() {
            let (fader_type, target_id) = if let Some(eid) = eff_opt {
                (FaderType::Effect, Some(eid))
            } else {
                (FaderType::Preset, Some(sub_id))
            };
            show.faders.set_fader(
                1,
                Fader {
                    index: slot as u16,
                    fader_type,
                    target_id,
                    text: label,
                    level: 0.0,
                    flags: FaderFlags::default(),
                    ..Default::default()
                },
            );
        }
    } else {
        for (page, slot, tid, ttype, width) in fader_slots_from_config {
            if !(1..=30).contains(&page) || slot >= 10 {
                continue;
            }
            let (fader_type, target_id, text) = match ttype {
                7 => {
                    let Some(seq) = show.sequences.get(&tid) else {
                        continue;
                    };
                    (FaderType::Sequence, Some(tid), seq.text.clone())
                }
                8 => {
                    if let Some((lbl, eff_opt)) = submasters_by_num.get(&tid) {
                        if let Some(eid) = eff_opt {
                            (FaderType::Effect, Some(*eid), lbl.clone())
                        } else {
                            (FaderType::Preset, Some(tid), lbl.clone())
                        }
                    } else if let Some(pal) =
                        show.palettes.get(PaletteCategory::Preset, f64::from(tid))
                    {
                        (FaderType::Preset, Some(tid), pal.text.clone())
                    } else {
                        continue;
                    }
                }
                30 => (FaderType::Main, None, "Main".to_string()),
                _ => continue,
            };
            show.faders.set_fader(
                page,
                Fader {
                    index: slot,
                    fader_type,
                    target_id,
                    text,
                    level: if fader_type == FaderType::Main {
                        1.0
                    } else {
                        0.0
                    },
                    flags: FaderFlags::default(),
                    width,
                    ..Default::default()
                },
            );
        }
    }
}

/// Parse an ETC Eos `.esf3d` / `.esf2` ZIP archive from raw bytes into a full [`Lightshow`].
pub fn parse_esf3d_bytes(bytes: &[u8]) -> Result<Esf3dArchive, FileError> {
    parse_esf3d_bytes_with_library(bytes, None)
}

/// Enrich `existing` from `matched_def` / `mode`, preserving Eos DMX offsets when footprints differ.
pub fn enrich_device_from_matched_def(
    existing: &LightingDevice,
    matched_def: &olc_devices::FixtureDefinition,
    mode: &str,
) -> Option<LightingDevice> {
    let matched_mode = matched_def.mode(mode)?;
    if matched_mode.footprint() == existing.footprint() {
        let mut upgraded = LightingDevice::from_definition(
            existing.id,
            existing.name.clone(),
            matched_def,
            Some(mode),
            existing.primary_address(),
        )
        .ok()?;
        upgraded.position = existing.position;
        upgraded.orientation = existing.orientation;
        upgraded.gel.clone_from(&existing.gel);
        upgraded.parts.clone_from(&existing.parts);
        upgraded.invert_pan = existing.invert_pan;
        upgraded.invert_tilt = existing.invert_tilt;
        upgraded.swap_pan_tilt = existing.swap_pan_tilt;
        upgraded.notes.clone_from(&existing.notes);
        upgraded.beam_angle = existing.beam_angle;
        if upgraded.color_profile.is_none() {
            upgraded.color_profile.clone_from(&existing.color_profile);
        }
        Some(upgraded)
    } else {
        // Footprint differs: preserve Eos DMX channels & footprint, enrich ranges and color_profile.
        let mut enriched = existing.clone();
        if enriched.color_profile.is_none() {
            enriched
                .color_profile
                .clone_from(&matched_def.color_profile);
        }
        for ch in &mut enriched.channels {
            if ch.ranges.is_empty()
                && let Some(src_ch) = matched_mode.channels.iter().find(|c| c.offset == ch.offset)
                && !src_ch.ranges.is_empty()
            {
                ch.ranges.clone_from(&src_ch.ranges);
            }
        }
        Some(enriched)
    }
}

/// Parse an ETC Eos `.esf3d` / `.esf2` ZIP archive, enriching fixtures from `extra_library` first.
pub fn parse_esf3d_bytes_with_library(
    bytes: &[u8],
    extra_library: Option<&FixtureLibrary>,
) -> Result<Esf3dArchive, FileError> {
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

    let a3d_bytes_opt = zip
        .entry_names()
        .into_iter()
        .find(|n| n.to_ascii_lowercase().ends_with("working.a3d"))
        .map(str::to_string)
        .and_then(|name| zip.read_entry(&name).ok());
    let a3d_patch_chs = a3d_bytes_opt
        .as_deref()
        .map(crate::a3d::working_a3d_patch_channels)
        .unwrap_or_default();

    let layout = detect_tree_layout(header_version, &root_values);
    let param_table = parse_param_types(root_values.get(layout.params));
    let param_categories = parse_param_categories(root_values.get(layout.params));
    let personalities = parse_personalities(root_values.get(layout.pers), &param_table);
    let ch_pers_guid = parse_patch_records(
        &root_values,
        layout.patch,
        &personalities,
        &a3d_patch_chs,
        &mut show,
    );
    parse_show_objects(
        &root_values,
        layout.objects,
        &param_table,
        &param_categories,
        &personalities,
        &ch_pers_guid,
        &mut show,
    );

    // Enrich synthesized Eos devices against user GDTF library first, then built-in library.
    let builtin_lib = olc_devices::builtin_library();
    let dev_ids: Vec<u32> = show.patch.iter().map(|(&id, _)| id).collect();
    for id in dev_ids {
        if let Some(existing) = show.patch.get(id).cloned() {
            let fp = usize::from(existing.footprint());
            let matched = extra_library
                .and_then(|lib| {
                    crate::ascii::match_fixture_in_library(
                        lib,
                        &existing.manufacturer,
                        &existing.model,
                        Some(&existing.mode_name),
                        fp,
                    )
                })
                .or_else(|| {
                    crate::ascii::match_fixture_in_library(
                        &builtin_lib,
                        &existing.manufacturer,
                        &existing.model,
                        Some(&existing.mode_name),
                        fp,
                    )
                });
            if let Some((matched_def, mode)) = matched
                && let Some(upgraded) =
                    enrich_device_from_matched_def(&existing, matched_def, &mode)
            {
                show.patch.remove_device(id);
                if show.patch.add_device(upgraded).is_err() {
                    let _ = show.patch.add_device(existing);
                }
            }
        }
    }

    // Parse optional Augment3d `working.a3d` embedded ZIP for 3D stage bounds & scenery meshes.
    if let Some(a3d_bytes) = a3d_bytes_opt {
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
    read_esf3d_file_with_library(path, None)
}

/// Read and parse an ETC Eos `.esf3d` / `.esf2` file from disk using `extra_library` first.
pub fn read_esf3d_file_with_library(
    path: &Path,
    extra_library: Option<&FixtureLibrary>,
) -> Result<Esf3dArchive, FileError> {
    let bytes = std::fs::read(path)?;
    let mut archive = parse_esf3d_bytes_with_library(&bytes, extra_library)?;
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
    fn detects_legacy_eos_3_0_layout_and_unpatched_multipart_channels() {
        let mut patch_row = vec![EosValue::Null; 12];
        patch_row[1] = EosValue::Uint(5);
        patch_row[2] = EosValue::Str("Front Wash".into());
        patch_row[3] = EosValue::Str(String::new());
        patch_row[4] = EosValue::Uint(0); // Unpatched virtual channel

        let mut patched_part = vec![EosValue::Null; 26];
        patched_part[1] = EosValue::Uint(5);
        patched_part[3] = EosValue::Str(String::new());
        patched_part[4] = EosValue::Uint(10);
        patched_part[11] = EosValue::F32(50.0); // 50% proportion
        patched_part[25] = EosValue::Uint(20_000); // Curve 2

        let root = vec![
            EosValue::Null,
            EosValue::Obj {
                version: 1,
                fields: vec![],
            },
            EosValue::Obj {
                version: 1,
                fields: vec![],
            },
            EosValue::Obj {
                version: 1,
                fields: vec![
                    EosValue::Obj {
                        version: 1,
                        fields: patch_row,
                    },
                    EosValue::Obj {
                        version: 1,
                        fields: patched_part,
                    },
                ],
            },
        ];
        let showdat = encode_showdat(100, &root);
        let zip = build_test_zip(&[("showdat.dat", &showdat)]);
        let parsed = parse_esf3d_bytes(&zip).expect("parse legacy layout");
        let dev = parsed.show.patch.get(5).expect("channel 5");
        assert_eq!(dev.name, "Front Wash");
        assert_eq!(dev.parts.len(), 1);
        assert_eq!(dev.parts[0].curve_id, 2);
        assert!((dev.parts[0].proportion - 0.5).abs() < 1e-4);
    }

    #[test]
    fn extracts_cloned_channel_blocks_and_timings_and_effects() {
        let mut channels = BTreeMap::new();
        let mut dev_vals = BTreeMap::new();
        let param_table = HashMap::new();
        let personalities = HashMap::new();
        let ch_pers = HashMap::new();
        let ctx = ParamDecodeCtx {
            param_table: &param_table,
            personalities: &personalities,
            ch_pers_guid: &ch_pers,
        };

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
        let mut out = DecodedChannelTarget {
            channels: &mut channels,
            device_values: &mut dev_vals,
            palette_refs: None,
        };
        extract_channel_params_from_obj(&block, &ctx, &mut out);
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
        let mut curves = olc_show::CurveManager::with_defaults();
        let eff = decode_esf3d_effect(1, "Circle".to_string(), &eff_fields, &mut curves);
        assert!((eff.cycle_time - 4.0).abs() < 1e-4);
        assert_eq!(eff.layers.len(), 2);
        assert_eq!(eff.layers[0].parameter, "pan");
        assert_eq!(eff.layers[1].parameter, "tilt");
    }

    #[test]
    fn esf3d_cue_timing_extracts_up_down_delay_and_explicit_ipcb_without_color_collision() {
        let up_obj = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::F32(10_000.0),
                EosValue::F32(7_000.0),
                EosValue::Null,
                EosValue::Null,
            ],
        };
        let dn_obj = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::F32(40_000.0),
                EosValue::F32(3_000.0),
                EosValue::Null,
                EosValue::Null,
            ],
        };
        let pos_obj = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::F32(12_000.0),
                EosValue::F32(0.0),
                EosValue::Uint(1), // delay NOT explicit
                EosValue::Null,    // time IS explicit
            ],
        };
        let col_obj = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::F32(2_000.0),
                EosValue::F32(0.0),
                EosValue::Uint(1),
                EosValue::Null,
            ],
        };
        let beam_inherited = EosValue::Obj {
            version: 1,
            fields: vec![
                EosValue::F32(9_000.0),
                EosValue::F32(0.0),
                EosValue::Uint(1),
                EosValue::Uint(1), // neither explicit
            ],
        };

        assert_eq!(extract_ms_time_pair(&up_obj), Some((10.0, 7.0)));
        assert_eq!(extract_ms_time_pair(&dn_obj), Some((40.0, 3.0)));
        assert_eq!(
            extract_ms_time_pair_explicit(&pos_obj),
            Some((Some(12.0), None))
        );
        assert_eq!(
            extract_ms_time_pair_explicit(&col_obj),
            Some((Some(2.0), None))
        );
        assert_eq!(extract_ms_time_pair_explicit(&beam_inherited), None);
    }

    #[test]
    fn esf3d_intensity_pid_1_decodes_percentage_even_for_virtual_dimmer() {
        let mut params = HashMap::new();
        params.insert(
            1,
            crate::eos_personality::EosParamDef {
                param_id: 1,
                name: "Intens".to_string(),
                home_dmx: 0,
                offset: None,
                fine_offset: None,
                num_bytes: 1,
                range_blocks: vec![crate::eos_personality::EosRangeBlock {
                    cond_param_id: None,
                    cond_min: 0.0,
                    cond_max: 0.0,
                    subranges: vec![crate::eos_personality::EosSubRange {
                        label: "Virt".to_string(),
                        dmx_min: 0,
                        dmx_max: 255,
                        user_min: 0.0,
                        user_max: 1.0,
                        home_dmx: 0,
                    }],
                }],
            },
        );
        let mut personalities = HashMap::new();
        personalities.insert(
            "guid-virt".to_string(),
            EosPersonality {
                guid: "guid-virt".to_string(),
                manufacturer: "Test".to_string(),
                model: "VirtLed".to_string(),
                mode_name: "5ch".to_string(),
                is_dimmer: false,
                params,
                definition: olc_devices::FixtureDefinition {
                    manufacturer: "Test".to_string(),
                    model: "VirtLed".to_string(),
                    fixture_type: olc_devices::FixtureType::LedPar,
                    dmx_modes: Vec::new(),
                    notes: String::new(),
                    is_builtin: false,
                    default_beam_angle: 25.0,
                    default_beam_ratio: 1.0,
                    color_profile: None,
                },
            },
        );
        let mut ch_pers_guid = HashMap::new();
        ch_pers_guid.insert(216, "guid-virt".to_string());
        let param_table = HashMap::from([(1, "intensity".to_string())]);
        let ctx = ParamDecodeCtx {
            param_table: &param_table,
            personalities: &personalities,
            ch_pers_guid: &ch_pers_guid,
        };
        let norm = decode_param_value(&ctx, 216, 1, 69.0);
        assert!((norm - 0.69).abs() < 1e-4, "expected 0.69, got {norm}");
    }

    #[test]
    fn esf3d_macro_record_with_int_field14_is_not_imported_as_submaster_or_preset() {
        // Real Eos len == 19 record where fields[14] is Int (Macro), not Obj (Submaster).
        let mut macro_fields = vec![EosValue::Null; 19];
        macro_fields[0] = EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Uint(131), EosValue::Str("Osc On".into())],
        };
        macro_fields[1] = EosValue::Int(1); // non-null so synthetic branch does not match
        macro_fields[14] = EosValue::Int(0); // Macro payload, not Submaster channel Obj

        let root_values = vec![EosValue::Obj {
            version: 1,
            fields: macro_fields,
        }];
        let mut show = Lightshow::new("Macro Filter");
        parse_show_objects(
            &root_values,
            0,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &mut show,
        );
        assert!(
            show.palettes.get(PaletteCategory::Preset, 131.0).is_none(),
            "macro should not create a Preset palette"
        );
        assert!(
            show.faders.pages.is_empty(),
            "macro should not create a fallback fader"
        );
    }

    #[test]
    fn esf3d_fader_config_filters_missing_targets_bounds_pages_and_maps_effect_submasters() {
        // Effect submaster 7: len == 19, fields[14] = empty Obj, fields[15] = effect 7
        let mut fx_sub_fields = vec![EosValue::Null; 19];
        fx_sub_fields[0] = EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Uint(7), EosValue::Str("Circle FX".into())],
        };
        fx_sub_fields[14] = EosValue::Obj {
            version: 1,
            fields: vec![],
        };
        fx_sub_fields[15] = EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Int(70_000)],
        };

        // Build FaderConfig (legacy page-grid layout: fields[0] = 30, fields[1..=30] pages, len >= 33)
        let make_slot = |tid: i64, ttype: i64| EosValue::Obj {
            version: 1,
            fields: vec![EosValue::Int(tid), EosValue::Int(ttype)],
        };
        let mut page1_fields = vec![EosValue::Int(10)];
        // slot 0: existing effect submaster 7 (ttype=8)
        page1_fields.push(make_slot(7, 8));
        // slot 1: non-existent submaster 99 (ttype=8) -> must be filtered out
        page1_fields.push(make_slot(99, 8));
        // slot 2: non-existent sequence 5 (ttype=7) -> must be filtered out
        page1_fields.push(make_slot(5, 7));
        // slot 3: Main fader (ttype=30)
        page1_fields.push(make_slot(1, 30));
        while page1_fields.len() < 11 {
            page1_fields.push(EosValue::Null);
        }

        let mut cfg_fields = vec![EosValue::Int(30)];
        cfg_fields.push(EosValue::Obj {
            version: 1,
            fields: page1_fields,
        });
        while cfg_fields.len() < 33 {
            cfg_fields.push(EosValue::Null);
        }

        let root_values = vec![
            EosValue::Obj {
                version: 1,
                fields: fx_sub_fields,
            },
            EosValue::Obj {
                version: 1,
                fields: cfg_fields,
            },
        ];
        let mut show = Lightshow::new("Fader Filter");
        parse_show_objects(
            &root_values,
            0,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &mut show,
        );

        assert!(
            show.palettes.get(PaletteCategory::Preset, 7.0).is_none(),
            "empty effect submaster should not create an empty Preset"
        );
        let p1 = show.faders.pages.get(&1).expect("page 1 faders");
        assert_eq!(p1.len(), 2, "missing submaster/seq slots must be filtered");
        assert_eq!(p1[&0].fader_type, FaderType::Effect);
        assert_eq!(p1[&0].target_id, Some(7));
        assert_eq!(p1[&0].text, "Circle FX");
        assert_eq!(p1[&3].fader_type, FaderType::Main);
    }
}
