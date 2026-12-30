//! USITT ASCII Light Cue (`IDENT 3:0`) and ETC Eos `$$` extension parser and writer.

use std::fmt::Write as _;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, LightingDevice, PatchPart};
use olc_show::{
    Cue, CuePart, Curve, CurveKind, EffectDefinition, EffectEnvelopeMode, EffectMode, Fader,
    FaderFlags, FaderType, Group, Lightshow, Palette, PaletteCategory, Sequence, Step,
};

use crate::error::FileError;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Section {
    None,
    Group(u32),
    Cue(u32, f64),
    Sub(u16, u16),
    Palette(PaletteCategory, u32),
    Curve(u16),
    Effect(u32),
}

const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Decode USITT ASCII / ETC Eos file bytes (UTF-8 with optional BOM, or Windows-1252 fallback).
pub fn decode_ascii_bytes(bytes: &[u8]) -> String {
    let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(utf8) = std::str::from_utf8(without_bom) {
        return utf8.to_string();
    }
    let mut out = String::with_capacity(without_bom.len());
    for &b in without_bom {
        match b {
            0x00..=0x7F => out.push(char::from(b)),
            0x80..=0x9F => out.push(CP1252_HIGH[usize::from(b - 0x80)]),
            0xA0..=0xFF => out.push(char::from(b)),
        }
    }
    out
}

/// Decode `$$UText` HTML character entities (e.g. `&#33;` -> `!`, `&#xE9;` -> `é`).
pub fn decode_utext_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';') {
            let entity = &after[1..semi];
            if let Some(decoded) = decode_single_entity(entity) {
                out.push_str(&decoded);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[amp + 1..];
    }
    out.push_str(rest);
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" => Some("'".into()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            let code = u32::from_str_radix(&entity[2..], 16).ok()?;
            char::from_u32(code).map(|c| c.to_string())
        }
        _ if entity.starts_with('#') => {
            let code = entity[1..].parse::<u32>().ok()?;
            char::from_u32(code).map(|c| c.to_string())
        }
        _ => None,
    }
}

/// Parse a USITT ASCII / ETC Eos level token (`FL`/`FULL`, `Hxx`, `Hxxxx`, or `0..=100` %).
pub fn parse_ascii_level(token: &str) -> Option<f32> {
    let t = token.trim();
    if t.eq_ignore_ascii_case("FL") || t.eq_ignore_ascii_case("FULL") {
        return Some(1.0);
    }
    if let Some(hex) = t.strip_prefix('H').or_else(|| t.strip_prefix('h')) {
        let val = u32::from_str_radix(hex, 16).ok()?;
        let norm = if hex.len() >= 3 {
            (val as f32) / 65535.0
        } else {
            (val as f32) / 255.0
        };
        return Some(norm.clamp(0.0, 1.0));
    }
    let pct = t.parse::<f32>().ok()?;
    Some((pct / 100.0).clamp(0.0, 1.0))
}

fn address_from_linear_dmx(linear_1_based: u32) -> Option<DmxAddress> {
    if linear_1_based == 0 {
        return None;
    }
    let zero = linear_1_based - 1;
    let universe = u16::try_from(zero / 512 + 1).ok()?;
    let slot = u16::try_from(zero % 512 + 1).ok()?;
    DmxAddress::new(universe, slot).ok()
}

fn eos_param_id_to_attr(param_id: u32) -> Option<&'static str> {
    match param_id {
        2 => Some("pan"),
        3 => Some("tilt"),
        9 => Some("red"),
        10 => Some("green"),
        11 => Some("blue"),
        12 => Some("white"),
        73 => Some("iris"),
        76 => Some("strobe"),
        78 => Some("zoom"),
        79 => Some("focus"),
        _ => None,
    }
}

struct ParserPending {
    section: Section,
    group: Option<Group>,
    step: Option<Step>,
    sub: Option<(u16, Fader, bool)>,
    palette: Option<Palette>,
    curve: Option<Curve>,
    curve_points: Vec<(f32, f32)>,
    curve_interpolated: bool,
    effect: Option<EffectDefinition>,
}

impl ParserPending {
    fn new() -> Self {
        Self {
            section: Section::None,
            group: None,
            step: None,
            sub: None,
            palette: None,
            curve: None,
            curve_points: Vec::new(),
            curve_interpolated: false,
            effect: None,
        }
    }

    fn flush(&mut self, show: &mut Lightshow) {
        match self.section {
            Section::Group(_) => {
                if let Some(g) = self.group.take() {
                    show.groups.insert(g);
                }
            }
            Section::Cue(seq_id, _) => {
                if let Some(st) = self.step.take() {
                    let seq = show
                        .sequences
                        .entry(seq_id)
                        .or_insert_with(|| Sequence::new(seq_id, format!("CueList {seq_id}")));
                    seq.insert_step(st);
                }
            }
            Section::Sub(_, _) => {
                if let Some((page, fader, fixed)) = self.sub.take() {
                    if fixed {
                        show.faders.fix_fader(fader.index, fader);
                    } else {
                        show.faders.set_fader(page, fader);
                    }
                }
            }
            Section::Palette(_, _) => {
                if let Some(p) = self.palette.take() {
                    show.palettes.insert(p);
                }
            }
            Section::Curve(_) => {
                if let Some(mut c) = self.curve.take() {
                    if !self.curve_points.is_empty() {
                        let pts = std::mem::take(&mut self.curve_points);
                        c.kind = if self.curve_interpolated {
                            CurveKind::Interpolate { points: pts }
                        } else {
                            CurveKind::Segments { points: pts }
                        };
                    }
                    show.curves.insert(c);
                }
                self.curve_points.clear();
                self.curve_interpolated = false;
            }
            Section::Effect(_) => {
                if let Some(fx) = self.effect.take() {
                    show.effects.insert(fx);
                }
            }
            Section::None => {}
        }
        self.section = Section::None;
    }

    fn set_label(&mut self, label: String) {
        match self.section {
            Section::Group(_) => {
                if let Some(g) = &mut self.group {
                    g.text = label;
                }
            }
            Section::Cue(_, _) => {
                if let Some(st) = &mut self.step {
                    st.cue.text = label;
                }
            }
            Section::Sub(_, _) => {
                if let Some((_, f, _)) = &mut self.sub {
                    f.text = label;
                }
            }
            Section::Palette(_, _) => {
                if let Some(p) = &mut self.palette {
                    p.text = label;
                }
            }
            Section::Curve(_) => {
                if let Some(c) = &mut self.curve {
                    c.name = label;
                }
            }
            Section::Effect(_) => {
                if let Some(fx) = &mut self.effect {
                    fx.label = label;
                }
            }
            Section::None => {}
        }
    }
}

/// Parse a USITT ASCII / ETC Eos Light Cue text file into a [`Lightshow`].
pub fn parse_ascii(input: &str) -> Result<Lightshow, FileError> {
    let mut show = Lightshow::new("ASCII Show");
    let dim_def = dimmer_definition();
    let mut pending = ParserPending::new();

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('!') {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(kw) = parts.next() else {
            continue;
        };
        let upper = kw.to_ascii_uppercase();

        match upper.as_str() {
            "ENDDATA" => break,
            "$$TITLE" => {
                let title = line[kw.len()..].trim();
                if !title.is_empty() {
                    show.name = title.to_string();
                }
            }
            "$$UTEXT" => {
                let decoded = decode_utext_entities(line[kw.len()..].trim());
                pending.set_label(decoded);
            }
            "TEXT" => {
                let label = line[kw.len()..].trim().to_string();
                pending.set_label(label);
            }
            "PATCH" => {
                let _page = parts.next();
                for token in parts {
                    parse_patch_token(token, &dim_def, &mut show);
                }
            }
            "GROUP" => {
                pending.flush(&mut show);
                if let Some(id) = parts.next().and_then(|s| s.parse::<f64>().ok()) {
                    let gid = id.round().max(1.0) as u32;
                    pending.section = Section::Group(gid);
                    pending.group = Some(Group {
                        index: gid,
                        text: format!("Group {gid}"),
                        channels: Vec::new(),
                    });
                }
            }
            "CUE" => {
                pending.flush(&mut show);
                if let Some(num) = parts.next().and_then(|s| s.parse::<f64>().ok()) {
                    let seq_id = parts
                        .next()
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(1);
                    pending.section = Section::Cue(seq_id, num);
                    pending.step = Some(Step::new(
                        Cue::new(seq_id, num, format!("Cue {num}")),
                        5.0,
                        5.0,
                    ));
                }
            }
            "PART" => {
                if let Some(st) = &mut pending.step
                    && let Some(part_num) = parts.next().and_then(|s| s.parse::<u16>().ok())
                {
                    st.cue.parts.push(CuePart {
                        part_number: part_num,
                        label: format!("Part {part_num}"),
                        ..Default::default()
                    });
                }
            }
            "SUB" => {
                pending.flush(&mut show);
                if let Some(slot) = parts.next().and_then(|s| s.parse::<u16>().ok()) {
                    let page = parts
                        .next()
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or(1);
                    pending.section = Section::Sub(page, slot);
                    pending.sub = Some((
                        page,
                        Fader {
                            index: slot,
                            fader_type: FaderType::Sequence,
                            target_id: Some(1),
                            text: format!("Sub {slot}"),
                            level: 0.0,
                            flags: FaderFlags::default(),
                        },
                        false,
                    ));
                }
            }
            "$$INTPAL" | "$$FOCUSPAL" | "$$COLORPAL" | "$$BEAMPAL" | "$$PRESET" => {
                pending.flush(&mut show);
                let cat = match upper.as_str() {
                    "$$INTPAL" => PaletteCategory::Intensity,
                    "$$FOCUSPAL" => PaletteCategory::Focus,
                    "$$COLORPAL" => PaletteCategory::Color,
                    "$$BEAMPAL" => PaletteCategory::Beam,
                    _ => PaletteCategory::Preset,
                };
                if let Some(num) = parts.next().and_then(|s| s.parse::<f64>().ok()) {
                    let pid = num.round().max(1.0) as u32;
                    pending.section = Section::Palette(cat, pid);
                    pending.palette = Some(Palette::new(cat, pid, format!("Palette {pid}")));
                }
            }
            "$$CURVE" => {
                pending.flush(&mut show);
                if let Some(id) = parts.next().and_then(|s| s.parse::<u16>().ok()) {
                    pending.section = Section::Curve(id);
                    pending.curve = Some(Curve::linear(id, format!("Curve {id}"), true));
                    pending.curve_points.clear();
                    pending.curve_interpolated = false;
                }
            }
            "$$CURVEPOINT" => {
                if let (Some(x), Some(y)) = (
                    parts.next().and_then(|s| s.parse::<f32>().ok()),
                    parts.next().and_then(|s| s.parse::<f32>().ok()),
                ) {
                    let nx = if x > 1.0 { x / 100.0 } else { x };
                    let ny = if y > 1.0 { y / 100.0 } else { y };
                    pending
                        .curve_points
                        .push((nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)));
                }
            }
            "$$INTERPOLATED" => {
                pending.curve_interpolated = true;
            }
            "$$EFFECT" => {
                pending.flush(&mut show);
                if let Some(id) = parts.next().and_then(|s| s.parse::<u32>().ok()) {
                    pending.section = Section::Effect(id);
                    pending.effect = Some(EffectDefinition {
                        number: id,
                        label: format!("Effect {id}"),
                        layers: Vec::new(),
                        steps: Vec::new(),
                        single_shot: false,
                        background_level: None,
                        cycle_time: 2.0,
                        bpm: None,
                        direction: olc_show::DistributeDirection::Forward,
                        groups: 1,
                        blocks: 1,
                        wings: 1,
                        envelope_mode: EffectEnvelopeMode::Immediate,
                    });
                }
            }
            "$$EFFECTMODE" => {
                if let Some(fx) = &mut pending.effect
                    && let Some(mode_tok) = parts.next()
                    && !fx.layers.is_empty()
                    && mode_tok.eq_ignore_ascii_case("absolute")
                {
                    fx.layers[0].mode = EffectMode::Absolute;
                }
            }
            "UP" | "$$TIMEUP" => {
                if let Some(st) = &mut pending.step
                    && let Some(t) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    st.time_in = t.max(0.0);
                    if let Some(d) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        st.delay_in = d.max(0.0);
                    }
                }
            }
            "DOWN" | "$$TIMEDOWN" => {
                if let Some(st) = &mut pending.step
                    && let Some(t) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    st.time_out = t.max(0.0);
                    if let Some(d) = parts.next().and_then(|s| s.parse::<f32>().ok()) {
                        st.delay_out = d.max(0.0);
                    }
                }
            }
            "WAIT" => {
                if let Some(st) = &mut pending.step
                    && let Some(w) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    st.wait = Some(w.max(0.0));
                }
            }
            "FOLLOW" | "$$FOLLOW" => {
                if let Some(st) = &mut pending.step
                    && let Some(f) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    st.follow = Some(f.max(0.0));
                }
            }
            "$$BLOCK" => {
                if let Some(st) = &mut pending.step {
                    st.cue.is_block = true;
                }
            }
            "$$INTBLOCK" => {
                if let Some(st) = &mut pending.step {
                    st.cue.is_int_block = true;
                }
            }
            "$$ASSERT" => {
                if let Some(st) = &mut pending.step {
                    st.cue.is_assert = true;
                }
            }
            "$$LINK" => {
                if let Some(st) = &mut pending.step
                    && let Some(link) = parts.next().and_then(|s| s.parse::<f64>().ok())
                {
                    st.link = Some(link);
                }
            }
            "$$CUENOTES" => {
                if let Some(st) = &mut pending.step {
                    st.cue.notes = line[kw.len()..].trim().to_string();
                }
            }
            "$$FIXED" => {
                if let Some((_, _, fixed)) = &mut pending.sub {
                    *fixed = true;
                }
            }
            "$$INHIBITIVE" => {
                if let Some((_, f, _)) = &mut pending.sub {
                    f.flags.inhibitive = true;
                }
            }
            "$$SOLOMODE" => {
                if let Some((_, f, _)) = &mut pending.sub {
                    f.flags.solo_mode = true;
                }
            }
            "$$LOCKED" => {
                if let Some((_, f, _)) = &mut pending.sub {
                    f.flags.locked = true;
                }
            }
            "$$EXCLUDE" => {
                if let Some((_, f, _)) = &mut pending.sub {
                    f.flags.exclude_record = true;
                }
            }
            "CHAN" | "$$CHANMOVE" => {
                for tok in parts {
                    let (ch_str, lvl_str) = tok.split_once('@').unwrap_or((tok, "100"));
                    let Ok(ch) = ch_str.parse::<u32>() else {
                        continue;
                    };
                    match pending.section {
                        Section::Group(_) => {
                            if let Some(g) = &mut pending.group
                                && !g.channels.contains(&ch)
                            {
                                g.channels.push(ch);
                            }
                        }
                        Section::Cue(_, _) => {
                            if let Some(st) = &mut pending.step
                                && let Some(lvl) = parse_ascii_level(lvl_str)
                            {
                                st.cue.channels.insert(ch, lvl);
                            }
                        }
                        Section::Palette(_, _) => {
                            if let Some(p) = &mut pending.palette
                                && let Some(lvl) = parse_ascii_level(lvl_str)
                            {
                                p.channels.insert(ch, lvl);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "$$PARAM" => {
                let Some(ch) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                for tok in parts {
                    let Some((p_str, val_str)) = tok.split_once('@') else {
                        continue;
                    };
                    let Ok(param_id) = p_str.parse::<u32>() else {
                        continue;
                    };
                    let Ok(raw) = val_str.parse::<f32>() else {
                        continue;
                    };
                    let Some(attr) = eos_param_id_to_attr(param_id) else {
                        continue;
                    };
                    let norm = if raw > 255.0 {
                        (raw / 65535.0).clamp(0.0, 1.0)
                    } else {
                        (raw / 255.0).clamp(0.0, 1.0)
                    };
                    match pending.section {
                        Section::Cue(_, _) => {
                            if let Some(st) = &mut pending.step {
                                st.cue
                                    .device_values
                                    .entry(ch)
                                    .or_default()
                                    .insert(attr.to_string(), norm);
                            }
                        }
                        Section::Palette(_, _) => {
                            if let Some(p) = &mut pending.palette {
                                p.device_values
                                    .entry(ch)
                                    .or_default()
                                    .insert(attr.to_string(), norm);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    pending.flush(&mut show);
    Ok(show)
}

fn parse_patch_token(token: &str, dim_def: &olc_devices::FixtureDefinition, show: &mut Lightshow) {
    // Support both Eos `ch<dimmer@prop` / `ch<dimmer` and standard `ch@dimmer`
    let (ch_str, dim_str, prop) = if let Some((c, rest)) = token.split_once('<') {
        if let Some((d, p)) = rest.split_once('@') {
            (c, d, parse_ascii_level(p).unwrap_or(1.0))
        } else {
            (c, rest, 1.0)
        }
    } else if let Some((c, d)) = token.split_once('@') {
        (c, d, 1.0)
    } else {
        return;
    };

    let (Ok(ch), Ok(dim)) = (ch_str.parse::<u32>(), dim_str.parse::<u32>()) else {
        return;
    };
    let Some(addr) = address_from_linear_dmx(dim) else {
        return;
    };

    if let Some(existing) = show.patch.get_mut(ch) {
        let next_part_num = existing
            .parts
            .iter()
            .map(|p| p.part_number)
            .max()
            .map_or(1, |m| m + 1);
        let mut part = PatchPart::new(next_part_num, addr);
        part.proportion = prop;
        existing.parts.push(part);
    } else if let Ok(mut dev) =
        LightingDevice::from_definition(ch, format!("Dimmer {ch}"), dim_def, None, Some(addr))
    {
        if let Some(first) = dev.parts.first_mut() {
            first.proportion = prop;
        }
        let _ = show.patch.add_device(dev);
    }
}

/// Serialize a [`Lightshow`] into USITT ASCII Light Cue (`IDENT 3:0`) text.
pub fn write_ascii(show: &Lightshow) -> String {
    let mut out = String::new();
    out.push_str("IDENT 3:0\n");
    out.push_str("MANUFACTURER OLC\n");
    out.push_str("CONSOLE OpenLightingConsole\n");
    out.push_str("CLEAR ALL\n\n");
    if !show.name.is_empty() {
        let _ = writeln!(out, "$$TITLE {}", show.name);
        out.push('\n');
    }

    if !show.patch.is_empty() {
        for (id, dev) in show.patch.iter() {
            for part in &dev.parts {
                let linear =
                    u32::from(part.address.universe - 1) * 512 + u32::from(part.address.address);
                let _ = writeln!(out, "PATCH 1 {id}@{linear}");
            }
        }
        out.push('\n');
    }

    for (_, g) in show.groups.iter() {
        let _ = writeln!(out, "GROUP {}", g.index);
        if !g.text.is_empty() {
            let _ = writeln!(out, "   TEXT {}", g.text);
            if !g.text.is_ascii() {
                let _ = writeln!(out, "   $$UTEXT {}", g.text);
            }
        }
        if !g.channels.is_empty() {
            out.push_str("   CHAN");
            for ch in &g.channels {
                let _ = write!(out, " {ch}@100");
            }
            out.push('\n');
        }
    }

    if let Some(seq) = show.sequences.get(&1) {
        for st in &seq.steps {
            let _ = writeln!(out, "CUE {}", st.cue.number);
            if !st.cue.text.is_empty() {
                let _ = writeln!(out, "   TEXT {}", st.cue.text);
                if !st.cue.text.is_ascii() {
                    let _ = writeln!(out, "   $$UTEXT {}", st.cue.text);
                }
            }
            let _ = writeln!(out, "   UP {}", st.time_in);
            let _ = writeln!(out, "   DOWN {}", st.time_out);
            for (ch, lvl) in &st.cue.channels {
                let pct = (lvl.clamp(0.0, 1.0) * 100.0).round() as u32;
                let _ = writeln!(out, "   CHAN {ch}@{pct}");
            }
        }
    }

    out.push_str("\nENDDATA\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_roundtrips_decimal_cues_utext_groups_and_patch() {
        let sample = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$$TITLE Entrée Public

PATCH 1 1@1 2@513 50<75@Hff 50<67@H80

GROUP 1
   TEXT Face
   CHAN 1@100 2@FL

CUE 1.5
   TEXT Entree
   $$UTEXT Top → Musique à vue &#33;
   UP 3.5
   DOWN 5.0
   $$Block
   $$Assert
   CHAN 1@HFF 2@50
   $$ChanMove 3@HFFFF
   $$Param 1 2@32768 9@255

ENDDATA
";
        let show = parse_ascii(sample).expect("parse ascii");
        assert_eq!(show.name, "Entrée Public");
        assert_eq!(show.patch.len(), 3);
        assert_eq!(show.patch.get(50).map(|d| d.parts.len()), Some(2));
        assert_eq!(
            show.patch
                .get(2)
                .and_then(|d| d.primary_address())
                .map(|a| (a.universe, a.address)),
            Some((2, 1))
        );
        assert_eq!(
            show.groups.get(1).map(|g| g.channels.as_slice()),
            Some(&[1, 2][..])
        );

        let seq = show.sequences.get(&1).expect("seq 1");
        let step = seq.find_cue(1.5).expect("cue 1.5");
        assert_eq!(step.cue.text, "Top → Musique à vue !");
        assert!(step.cue.is_block);
        assert!(step.cue.is_assert);
        assert!((step.time_in - 3.5).abs() < 1e-5);
        assert!((step.time_out - 5.0).abs() < 1e-5);
        assert_eq!(step.cue.channels.get(&1), Some(&1.0));
        assert!((step.cue.channels[&2] - 0.5).abs() < 1e-5);
        assert_eq!(step.cue.channels.get(&3), Some(&1.0));
        assert!((step.cue.device_values[&1]["pan"] - 0.5).abs() < 1e-3);
        assert!((step.cue.device_values[&1]["red"] - 1.0).abs() < 1e-4);

        let exported = write_ascii(&show);
        let reparsed = parse_ascii(&exported).expect("reparse exported ascii");
        assert_eq!(reparsed.name, "Entrée Public");
    }

    #[test]
    fn decodes_cp1252_fallback_cleanly() {
        let raw = b"$$TITLE Th\xe9\xe2tre \x80\n";
        let decoded = decode_ascii_bytes(raw);
        assert_eq!(decoded, "$$TITLE Théâtre €\n");
    }
}
