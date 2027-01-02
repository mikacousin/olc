//! USITT ASCII Light Cue (`IDENT 3:0`) and multi-console (`Eos`, `Congo`, `D::Light`, `AVAB VLC`, `OLC`) parser and writer.

pub mod chaser_detect;
pub mod eos_devices;
pub mod eos_effects;
pub mod gdtf_matcher;
pub mod writer;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use olc_devices::builtin::dimmer_definition;
use olc_devices::{ChannelRange, LightingDevice, PatchPart};
use olc_show::{
    ChannelTime, Cue, CuePart, Curve, CurveKind, EffectFaderMode, Fader, FaderFlags, FaderType,
    Group, Independent, IndependentType, Lightshow, Palette, PaletteCategory, PaletteMode,
    Sequence, Step,
};

use crate::error::FileError;

pub use chaser_detect::{DetectedChaser, convert_chasers_to_effects, detect_ascii_chasers};
pub use gdtf_matcher::match_fixture_in_library;
pub use writer::write_ascii;

use eos_devices::{
    EosParamTable, RawPatchDevice, RawPersChan, RawPersonality, address_from_linear_dmx,
    eos_param_id_to_attr, finalize_eos_devices, parse_eos_param_token,
};
use eos_effects::RawEosEffect;

/// Console dialect detected from `MANUFACTURER` and `CONSOLE` records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AsciiDialect {
    #[default]
    Generic,
    Eos,
    Congo,
    DLight,
    AvabVlc,
    Olc,
}

impl AsciiDialect {
    fn from_headers(manufacturer: &str, console: &str) -> Self {
        let mfr = manufacturer.trim().to_ascii_lowercase();
        let con = console.trim().to_ascii_lowercase();
        if (mfr == "avab" || mfr == "etc") && (con == "congo" || con == "cobalt") {
            Self::Congo
        } else if mfr == "etc"
            && (con.starts_with("eos")
                || con.starts_with("gio")
                || con.starts_with("ion")
                || con.starts_with("element")
                || con.starts_with("apex")
                || con.starts_with("nomad"))
        {
            Self::Eos
        } else if mfr == "nicobats" && con == "dlight" {
            Self::DLight
        } else if mfr == "avab" && con == "vlc" {
            Self::AvabVlc
        } else if mfr == "mika" && (con == "olc" || con == "openlightingconsole") {
            Self::Olc
        } else if mfr == "etc" {
            Self::Eos
        } else {
            Self::Generic
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Section {
    None,
    Group(u32),
    Cue(u32, f64),
    CueList(u32),
    Sub(u16, u16),
    FaderDef(u16, u16),
    Fader(u16, u16),
    Independent(u32),
    Palette(PaletteCategory, f64),
    Curve(u16),
    Effect(u32),
    Personality(u32),
    PatchDevice,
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

/// Parse a USITT ASCII / D::Light / Eos time token (`SS[.d]`, `MM:SS[.d]`, or `HH:MM:SS[.d]`).
pub fn parse_ascii_time(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val = if trimmed.contains(':') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        match parts.as_slice() {
            [mm, ss] => {
                let m = mm.parse::<u32>().ok()? as f32;
                let s = ss.parse::<f32>().ok()?;
                m * 60.0 + s
            }
            [hh, mm, ss] => {
                let h = hh.parse::<u32>().ok()? as f32;
                let m = mm.parse::<u32>().ok()? as f32;
                let s = ss.parse::<f32>().ok()?;
                h * 3600.0 + m * 60.0 + s
            }
            _ => return None,
        }
    } else {
        trimmed.parse::<f32>().ok()?
    };
    if val.is_finite() {
        Some(val.max(0.0))
    } else {
        None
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

#[derive(Debug, Clone)]
struct AsciiSubControl {
    num: usize,
    mode: i32,
    min_pct: f32,
    max_pct: f32,
}

#[derive(Debug, Default)]
struct AsciiEffectStore {
    started: BTreeMap<u32, Vec<u32>>,
    stopped: HashMap<u32, Option<u32>>,
    has_data: BTreeSet<u32>,
}

struct ParserPending {
    section: Section,
    dialect: AsciiDialect,
    manufacturer: String,
    console: String,
    active_sequence: u32,
    eos_automark: Option<bool>,
    explicit_chaser_seqs: BTreeSet<u32>,
    cue_chan_moves: HashMap<(u32, u64), BTreeMap<u32, f32>>,
    cue_effects: HashMap<(u32, u64), AsciiEffectStore>,
    sub_effects: HashMap<u32, AsciiEffectStore>,
    sub_controls: HashMap<u32, Vec<AsciiSubControl>>,
    effect_masks: HashMap<u32, u32>,

    group: Option<Group>,
    step: Option<Step>,
    current_cue_part: u16,
    has_explicit_parts: bool,
    pending_parttime: Option<(f32, f32)>,
    utext_active: bool,
    sub: Option<(u16, Fader, bool, Option<Palette>)>,
    subs: BTreeMap<u32, (u16, Fader, bool, bool)>,
    fader: Option<(u16, Fader)>,
    fader_defs: Vec<(u16, Fader)>,
    independent: Option<Independent>,
    palette: Option<Palette>,
    by_type_channels: Vec<u32>,
    by_type_palettes: Vec<(PaletteCategory, f64, Vec<u32>)>,
    curve: Option<Curve>,
    curve_points: Vec<(f32, f32)>,
    curve_data_points: Vec<(f32, f32)>,
    curve_interpolated: bool,

    effect: Option<RawEosEffect>,
    personality: Option<RawPersonality>,
    patch_device: Option<RawPatchDevice>,

    param_table: EosParamTable,
    personalities: HashMap<u32, RawPersonality>,
    patch_devices: Vec<RawPatchDevice>,
    cuelist_labels: HashMap<u32, String>,
    resources: Vec<String>,
}

impl ParserPending {
    fn new() -> Self {
        Self {
            section: Section::None,
            dialect: AsciiDialect::Generic,
            manufacturer: String::new(),
            console: String::new(),
            active_sequence: 1,
            eos_automark: None,
            explicit_chaser_seqs: BTreeSet::new(),
            cue_chan_moves: HashMap::new(),
            cue_effects: HashMap::new(),
            sub_effects: HashMap::new(),
            sub_controls: HashMap::new(),
            effect_masks: HashMap::new(),
            group: None,
            step: None,
            current_cue_part: 1,
            has_explicit_parts: false,
            pending_parttime: None,
            utext_active: false,
            sub: None,
            subs: BTreeMap::new(),
            fader: None,
            fader_defs: Vec::new(),
            independent: None,
            palette: None,
            by_type_channels: Vec::new(),
            by_type_palettes: Vec::new(),
            curve: None,
            curve_points: Vec::new(),
            curve_data_points: Vec::new(),
            curve_interpolated: false,
            effect: None,
            personality: None,
            patch_device: None,
            param_table: EosParamTable::default(),
            personalities: HashMap::new(),
            patch_devices: Vec::new(),
            cuelist_labels: HashMap::new(),
            resources: Vec::new(),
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
            Section::CueList(_) => {}
            Section::Sub(_, slot) => {
                if let Some((page, mut fader, fixed, maybe_pal)) = self.sub.take() {
                    let sub_id = u32::from(slot);
                    let has_static = maybe_pal.as_ref().is_some_and(|pal| {
                        !pal.channels.is_empty() || !pal.device_values.is_empty()
                    });
                    let fx_store = self.sub_effects.get(&sub_id);
                    let first_fx = fx_store.and_then(|s| {
                        s.started
                            .iter()
                            .find(|(_, chs)| !chs.is_empty())
                            .map(|(&eid, chs)| (eid, chs.clone()))
                    });
                    if let Some((eid, fx_chs)) = first_fx {
                        fader.fader_type = FaderType::Effect;
                        fader.target_id = Some(eid);
                        fader.effect_channels = fx_chs;
                    } else if let Some(pal) = maybe_pal
                        && has_static
                    {
                        fader.fader_type = FaderType::Preset;
                        fader.target_id = Some(pal.number.round().max(0.0) as u32);
                        show.palettes.insert(pal);
                    }
                    self.subs.insert(sub_id, (page, fader, fixed, has_static));
                }
            }
            Section::FaderDef(page, _) => {
                if let Some((p, fader)) = self.fader.take() {
                    self.fader_defs.push((if p > 0 { p } else { page }, fader));
                }
            }
            Section::Fader(page, _) => {
                if let Some((p, fader)) = self.fader.take() {
                    show.faders.set_fader(if p > 0 { p } else { page }, fader);
                }
            }
            Section::Independent(_) => {
                if let Some(inde) = self.independent.take() {
                    show.independents.insert(inde);
                }
            }
            Section::Palette(cat, pid) => {
                if let Some(p) = self.palette.take() {
                    if !self.by_type_channels.is_empty() {
                        self.by_type_palettes.push((
                            cat,
                            pid,
                            std::mem::take(&mut self.by_type_channels),
                        ));
                    }
                    show.palettes.insert(p);
                }
                self.by_type_channels.clear();
            }
            Section::Curve(_) => {
                if let Some(mut c) = self.curve.take() {
                    let pts = if self.curve_points.is_empty() {
                        std::mem::take(&mut self.curve_data_points)
                    } else {
                        std::mem::take(&mut self.curve_points)
                    };
                    if !pts.is_empty() {
                        c.kind = if self.curve_interpolated {
                            CurveKind::Interpolate { points: pts }
                        } else {
                            CurveKind::Segments { points: pts }
                        };
                    }
                    show.curves.insert(c);
                }
                self.curve_points.clear();
                self.curve_data_points.clear();
                self.curve_interpolated = false;
            }
            Section::Effect(_) => {
                if let Some(raw_fx) = self.effect.take() {
                    let fx = raw_fx.into_definition(&self.param_table);
                    show.effects.insert(fx);
                }
            }
            Section::Personality(_) => {
                if let Some(pers) = self.personality.take() {
                    self.personalities.insert(pers.id, pers);
                }
            }
            Section::PatchDevice => {
                if let Some(pd) = self.patch_device.take() {
                    self.patch_devices.push(pd);
                }
            }
            Section::None => {}
        }
        self.section = Section::None;
        self.utext_active = false;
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
                    if self.has_explicit_parts && self.current_cue_part > 1 {
                        ensure_cue_part(&mut st.cue, self.current_cue_part).label = label;
                    } else {
                        st.cue.text = label;
                    }
                }
            }
            Section::CueList(seq_id) => {
                self.cuelist_labels.insert(seq_id, label);
            }
            Section::Sub(_, _) => {
                if let Some((_, f, _, pal)) = &mut self.sub {
                    f.text.clone_from(&label);
                    if let Some(p) = pal {
                        p.text = label;
                    }
                }
            }
            Section::FaderDef(_, _) | Section::Fader(_, _) => {
                if let Some((_, f)) = &mut self.fader {
                    f.text = label;
                }
            }
            Section::Independent(_) => {
                if let Some(i) = &mut self.independent {
                    i.text = label;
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
            Section::Personality(_) | Section::PatchDevice | Section::None => {}
        }
    }
}

/// Detailed result of parsing an ASCII show file, including chaser/dialect metadata.
#[derive(Debug, Clone)]
pub struct AsciiParseResult {
    pub show: Lightshow,
    pub dialect: AsciiDialect,
    pub explicit_chaser_seqs: BTreeSet<u32>,
    pub resources: Vec<String>,
}

/// Parse a USITT ASCII / ETC Eos / Congo / D::Light / OLC Light Cue text file into a [`Lightshow`].
pub fn parse_ascii(input: &str) -> Result<Lightshow, FileError> {
    parse_ascii_with_meta(input).map(|r| r.show)
}

/// Parse an ASCII file and return both the [`Lightshow`] and detected dialect/chaser metadata.
pub fn parse_ascii_with_meta(input: &str) -> Result<AsciiParseResult, FileError> {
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
        let rest_args: Vec<&str> = parts.collect();

        match upper.as_str() {
            "ENDDATA" => break,
            "MANUFACTURER" => {
                if let Some(m) = rest_args.first() {
                    pending.manufacturer = (*m).to_string();
                    pending.dialect =
                        AsciiDialect::from_headers(&pending.manufacturer, &pending.console);
                }
            }
            "CONSOLE" => {
                if let Some(c) = rest_args.first() {
                    pending.console = (*c).to_string();
                    pending.dialect =
                        AsciiDialect::from_headers(&pending.manufacturer, &pending.console);
                }
            }
            "$$TITLE" => {
                let title = line[kw.len()..].trim();
                if !title.is_empty() {
                    show.name = title.to_string();
                }
            }
            "$$AUTOMARK" => {
                let val = rest_args.first().is_none_or(|s| {
                    !matches!(
                        s.trim().to_ascii_uppercase().as_str(),
                        "0" | "OFF" | "FALSE"
                    )
                });
                pending.eos_automark = Some(val);
            }
            "$$HOMEPRESET" => {
                if let Some(id) = rest_args.first().and_then(|s| s.parse::<f64>().ok()) {
                    let pid = id.round().max(0.0) as u32;
                    if pid > 0 {
                        show.home_preset = Some(pid);
                    }
                }
            }
            "$$UTEXT" => {
                let decoded = decode_utext_entities(line[kw.len()..].trim());
                pending.set_label(decoded);
                pending.utext_active = true;
            }
            "TEXT" | "$$TEXT" | "$$PRESETTEXT" => {
                if !pending.utext_active {
                    let label = line[kw.len()..].trim().to_string();
                    pending.set_label(label);
                }
            }
            "PATCH" => {
                for token in rest_args.iter().skip(1) {
                    parse_patch_token(token, &dim_def, &mut show);
                }
            }
            "$PARAMTYPE" => {
                if rest_args.len() >= 3
                    && let (Ok(id), Ok(cat)) =
                        (rest_args[0].parse::<u32>(), rest_args[1].parse::<u32>())
                {
                    pending
                        .param_table
                        .record_param_type(id, cat, rest_args[2..].join(" "));
                }
            }
            "$$SHORTNAME" => {
                if !rest_args.is_empty() {
                    pending.param_table.set_short_name(rest_args.join(" "));
                }
            }
            "$PERSONALITY" => {
                pending.flush(&mut show);
                if let Some(pid) = rest_args.first().and_then(|s| s.parse::<u32>().ok()) {
                    pending.section = Section::Personality(pid);
                    pending.personality = Some(RawPersonality::new(pid));
                }
            }
            "$RESOURCE" => {
                pending.flush(&mut show);
                pending.section = Section::None;
                pending.resources.push(rest_args.join(" "));
            }
            "$PATCH" => {
                pending.flush(&mut show);
                if rest_args.len() >= 3
                    && let (Ok(ch), Ok(pers_id), Ok(dmx)) = (
                        rest_args[0].parse::<u32>(),
                        rest_args[1].parse::<u32>(),
                        rest_args[2].parse::<u32>(),
                    )
                {
                    let part = rest_args
                        .get(4)
                        .or_else(|| rest_args.get(3))
                        .and_then(|s| s.parse::<u16>().ok())
                        .filter(|&p| p >= 1)
                        .unwrap_or(1);
                    pending.section = Section::PatchDevice;
                    pending.patch_device = Some(RawPatchDevice::new(ch, pers_id, dmx, part));
                }
            }
            "$SEQUENCE" | "$CUELIST" => {
                pending.flush(&mut show);
                if let Some(raw_seq) = rest_args.first().and_then(|s| s.parse::<u32>().ok()) {
                    let seq_id = if pending.dialect == AsciiDialect::DLight && raw_seq == 0 {
                        1
                    } else {
                        raw_seq.max(1)
                    };
                    pending.active_sequence = seq_id;
                    if upper == "$SEQUENCE"
                        && pending.dialect == AsciiDialect::Congo
                        && rest_args
                            .get(1)
                            .and_then(|s| s.parse::<u32>().ok())
                            .is_some_and(|mode| mode == 1)
                    {
                        pending.explicit_chaser_seqs.insert(seq_id);
                    }
                    show.sequences
                        .entry(seq_id)
                        .or_insert_with(|| Sequence::new(seq_id, format!("CueList {seq_id}")));
                    pending.section = Section::CueList(seq_id);
                }
            }
            "$GROUP" => {
                pending.flush(&mut show);
                if let Some(id) = rest_args.first().and_then(|s| s.parse::<f64>().ok()) {
                    let gid = id.round().max(1.0) as u32;
                    pending.section = Section::Group(gid);
                    pending.group = Some(Group {
                        index: gid,
                        text: format!("Group {gid}"),
                        channels: Vec::new(),
                    });
                }
            }
            "GROUP" => {
                pending.flush(&mut show);
                if let Some(id) = rest_args.first().and_then(|s| s.parse::<f64>().ok()) {
                    let gid = id.round().max(1.0) as u32;
                    let as_preset = pending.dialect == AsciiDialect::Eos
                        || (pending.dialect == AsciiDialect::Congo
                            && pending.manufacturer.eq_ignore_ascii_case("avab"));
                    if as_preset {
                        pending.section = Section::Palette(PaletteCategory::Preset, f64::from(gid));
                        pending.palette = Some(Palette::new(
                            PaletteCategory::Preset,
                            f64::from(gid),
                            format!("Preset {gid}"),
                        ));
                    } else {
                        pending.section = Section::Group(gid);
                        pending.group = Some(Group {
                            index: gid,
                            text: format!("Group {gid}"),
                            channels: Vec::new(),
                        });
                    }
                }
            }
            "CUE" | "$CUE" => {
                pending.flush(&mut show);
                let (seq_id, cue_num) = if upper == "$CUE" && rest_args.len() >= 2 {
                    let s = rest_args[0]
                        .parse::<u32>()
                        .unwrap_or(pending.active_sequence);
                    let c = rest_args[1].parse::<f64>().ok();
                    (s.max(1), c)
                } else {
                    let c = rest_args.first().and_then(|s| s.parse::<f64>().ok());
                    let s = rest_args
                        .get(1)
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(pending.active_sequence);
                    (s.max(1), c)
                };
                if let Some(num) = cue_num {
                    pending.section = Section::Cue(seq_id, num);
                    pending.current_cue_part = 1;
                    pending.has_explicit_parts = false;
                    pending.pending_parttime = None;
                    pending.step = Some(Step::new(
                        Cue::new(seq_id, num, format!("Cue {num}")),
                        5.0,
                        5.0,
                    ));
                }
            }
            "PART" => {
                if let Some(st) = &mut pending.step
                    && let Some(part_num) = rest_args.first().and_then(|s| s.parse::<u16>().ok())
                {
                    let pnum = part_num.max(1);
                    pending.current_cue_part = pnum;
                    pending.has_explicit_parts = true;
                    pending.utext_active = false;
                    ensure_cue_part(&mut st.cue, pnum);
                }
            }
            "SUB" => {
                pending.flush(&mut show);
                if let Some(slot) = rest_args.first().and_then(|s| s.parse::<u16>().ok()) {
                    let page = rest_args
                        .get(1)
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or(1);
                    let preset_num = 10_000 + u32::from(slot);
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
                            ..Default::default()
                        },
                        false,
                        Some(Palette::new(
                            PaletteCategory::Preset,
                            f64::from(preset_num),
                            format!("Sub {slot}"),
                        )),
                    ));
                }
            }
            "$FADERDEF" => {
                pending.flush(&mut show);
                if let Some(fader_num) = rest_args.first().and_then(|s| s.parse::<u16>().ok())
                    && fader_num >= 1
                {
                    let page = ((fader_num - 1) / 10) + 1;
                    let slot = ((fader_num - 1) % 10) + 1;
                    pending.section = Section::FaderDef(page, slot);
                    pending.fader = Some((
                        page,
                        Fader {
                            index: slot,
                            fader_type: FaderType::None,
                            target_id: None,
                            text: format!("Fader {fader_num}"),
                            level: 0.0,
                            flags: FaderFlags::default(),
                            ..Default::default()
                        },
                    ));
                }
            }
            "$MASTPAGEITEM" => {
                pending.flush(&mut show);
                if rest_args.len() >= 4
                    && let (Ok(page), Ok(slot), Ok(raw_type), Ok(target_f)) = (
                        rest_args[0].parse::<u16>(),
                        rest_args[1].parse::<u16>(),
                        rest_args[2].parse::<u32>(),
                        rest_args[3].parse::<f64>(),
                    )
                {
                    let ftype = match raw_type {
                        1 => FaderType::Preset,
                        2 => FaderType::Channels,
                        3 | 13 => FaderType::Sequence,
                        4 => FaderType::Effect,
                        5 => FaderType::FxMaster,
                        _ => FaderType::None,
                    };
                    let target_id = if target_f > 0.0 {
                        Some(target_f.round() as u32)
                    } else {
                        None
                    };
                    pending.section = Section::Fader(page, slot);
                    pending.fader = Some((
                        page,
                        Fader {
                            index: slot,
                            fader_type: ftype,
                            target_id,
                            text: format!("Fader {slot}"),
                            level: 0.0,
                            flags: FaderFlags::default(),
                            ..Default::default()
                        },
                    ));
                }
            }
            "$SPECIALFUNCTION" => {
                pending.flush(&mut show);
                if let Some(id) = rest_args.first().and_then(|s| s.parse::<u32>().ok()) {
                    pending.section = Section::Independent(id);
                    pending.independent = Some(Independent {
                        index: id,
                        kind: IndependentType::Knob,
                        text: format!("Independent {id}"),
                        level: 0.0,
                        channels: BTreeMap::new(),
                    });
                }
            }
            "$INTENSITYPALETTE" | "$$INTPAL" | "$FOCUSPALETTE" | "$$FOCUSPAL" | "$COLORPALETTE"
            | "$$COLORPAL" | "$BEAMPALETTE" | "$$BEAMPAL" | "$PRESET" | "$$PRESET" => {
                pending.flush(&mut show);
                let cat = match upper.as_str() {
                    "$INTENSITYPALETTE" | "$$INTPAL" => PaletteCategory::Intensity,
                    "$FOCUSPALETTE" | "$$FOCUSPAL" => PaletteCategory::Focus,
                    "$COLORPALETTE" | "$$COLORPAL" => PaletteCategory::Color,
                    "$BEAMPALETTE" | "$$BEAMPAL" => PaletteCategory::Beam,
                    _ => PaletteCategory::Preset,
                };
                if let Some(num) = rest_args.first().and_then(|s| s.parse::<f64>().ok()) {
                    let pid = num.max(0.0);
                    pending.section = Section::Palette(cat, pid);
                    pending.palette = Some(Palette::new(cat, pid, format!("Palette {pid}")));
                    pending.by_type_channels.clear();
                }
            }
            "$CURVE" | "$$CURVE" => {
                if upper == "$$CURVE" && pending.section == Section::PatchDevice {
                    if let Some(pd) = &mut pending.patch_device
                        && let Some(cid) = rest_args.first().and_then(|s| s.parse::<u16>().ok())
                    {
                        pd.curve_id = cid;
                    }
                } else if upper == "$$CURVE" && matches!(pending.section, Section::Cue(..)) {
                    if let Some(st) = &mut pending.step
                        && let Some(cid) = rest_args.first().and_then(|s| s.parse::<u32>().ok())
                    {
                        st.cue.curve_id = (cid > 0).then_some(cid);
                    }
                } else {
                    pending.flush(&mut show);
                    if let Some(id) = rest_args.first().and_then(|s| s.parse::<u16>().ok()) {
                        pending.section = Section::Curve(id);
                        pending.curve = Some(Curve::linear(id, format!("Curve {id}"), true));
                        pending.curve_points.clear();
                        pending.curve_data_points.clear();
                        pending.curve_interpolated = false;
                    }
                }
            }
            "$$CURVEPOINT" => parse_curve_points(&rest_args, 100.0, &mut pending.curve_points),
            "$$CURVEDATA" => parse_curve_points(&rest_args, 255.0, &mut pending.curve_data_points),
            "$$INTERPOLATED" => pending.curve_interpolated = true,
            "$$STEPPED" => pending.curve_interpolated = false,
            "$EFFECT" | "$$EFFECT" => {
                pending.flush(&mut show);
                if pending.dialect == AsciiDialect::Congo && upper == "$EFFECT" {
                    pending.section = Section::None;
                } else if let Some(id) = rest_args.first().and_then(|s| s.parse::<f64>().ok()) {
                    let eid = id.round().max(1.0) as u32;
                    pending.section = Section::Effect(eid);
                    pending.effect = Some(RawEosEffect::new(eid));
                }
            }
            "UP" | "$$TIMEUP" => {
                if let Some(st) = &mut pending.step
                    && let Some(t) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    let d = rest_args
                        .get(1)
                        .and_then(|s| parse_ascii_time(s))
                        .unwrap_or(0.0);
                    if pending.has_explicit_parts || pending.current_cue_part > 1 {
                        let part = ensure_cue_part(&mut st.cue, pending.current_cue_part);
                        part.time_in = t;
                        part.delay_in = d;
                    }
                    if pending.current_cue_part == 1 {
                        st.time_in = t;
                        st.delay_in = d;
                    }
                }
            }
            "DOWN" | "$$TIMEDOWN" => {
                if let Some(st) = &mut pending.step
                    && let Some(t) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    let d = rest_args
                        .get(1)
                        .and_then(|s| parse_ascii_time(s))
                        .unwrap_or(0.0);
                    if pending.has_explicit_parts || pending.current_cue_part > 1 {
                        let part = ensure_cue_part(&mut st.cue, pending.current_cue_part);
                        part.time_out = t;
                        part.delay_out = d;
                    }
                    if pending.current_cue_part == 1 {
                        st.time_out = t;
                        st.delay_out = d;
                    }
                }
            }
            "$$TIMEPOSITION" | "$$TIMECOLOR" | "$$TIMEGRAPHIC" => {
                if let Some(st) = &mut pending.step
                    && let Some(t) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    let d = rest_args.get(1).and_then(|s| parse_ascii_time(s));
                    let part = ensure_cue_part(&mut st.cue, pending.current_cue_part);
                    match upper.as_str() {
                        "$$TIMEPOSITION" => {
                            part.time_position = Some(t);
                            part.delay_position = d;
                        }
                        "$$TIMECOLOR" => {
                            part.time_color = Some(t);
                            part.delay_color = d;
                        }
                        _ => {
                            part.time_beam = Some(t);
                            part.delay_beam = d;
                        }
                    }
                }
            }
            "WAIT" | "$$WAIT" | "$$DWELL" => {
                if let Some(st) = &mut pending.step
                    && let Some(w) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    st.wait = (w > 0.0).then_some(w);
                }
            }
            "$$PARTTIMECHAN" => {
                if let Some(st) = &mut pending.step
                    && !rest_args.is_empty()
                {
                    if let Some((delay, time)) = pending.pending_parttime
                        && (rest_args.len() == 1
                            || (pending.dialect == AsciiDialect::DLight
                                && rest_args.iter().all(|a| a.parse::<u32>().is_ok())))
                    {
                        for arg in &rest_args {
                            if let Ok(ch) = arg.parse::<u32>() {
                                st.cue.channel_times.insert(
                                    ch,
                                    ChannelTime {
                                        delay_in: delay,
                                        time_in: time,
                                        delay_out: delay,
                                        time_out: time,
                                    },
                                );
                            }
                        }
                    } else if rest_args.len() >= 2
                        && let (Ok(ch), Some(time_in)) =
                            (rest_args[0].parse::<u32>(), parse_ascii_time(rest_args[1]))
                    {
                        let delay_in = rest_args
                            .get(2)
                            .and_then(|s| parse_ascii_time(s))
                            .unwrap_or(0.0);
                        let time_out = rest_args
                            .get(3)
                            .and_then(|s| parse_ascii_time(s))
                            .unwrap_or(time_in);
                        let delay_out = rest_args
                            .get(4)
                            .and_then(|s| parse_ascii_time(s))
                            .unwrap_or(delay_in);
                        st.cue.channel_times.insert(
                            ch,
                            ChannelTime {
                                delay_in,
                                time_in,
                                delay_out,
                                time_out,
                            },
                        );
                    }
                }
            }
            "FOLLOW" => {
                if let Some(st) = &mut pending.step
                    && let Some(f) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    st.follow = Some(f);
                }
            }
            "$$FOLLOW" => {
                if let Some(st) = &mut pending.step
                    && let Some(f) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    st.follow = Some(f);
                    st.wait = None;
                }
            }
            "FOLLOWON" | "$$HANG" => {
                if let Some(st) = &mut pending.step
                    && let Some(f) = rest_args.first().and_then(|s| parse_ascii_time(s))
                {
                    st.wait = Some(f);
                    if upper == "$$HANG" {
                        st.follow = None;
                    }
                }
            }
            "LINK" | "$$LINK" => {
                if let Some(st) = &mut pending.step
                    && let Some(link) = rest_args.first().and_then(|s| s.parse::<f64>().ok())
                {
                    st.link = Some(link);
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
            "$$CUENOTES" | "$$NOTES" => {
                if let Some(st) = &mut pending.step {
                    st.cue.notes = line[kw.len()..].trim().to_string();
                }
            }
            "$$PARTTIME" => {
                if matches!(pending.section, Section::Cue(..)) && rest_args.len() >= 2 {
                    let delay = parse_ascii_time(rest_args[0]).unwrap_or(0.0);
                    let time = parse_ascii_time(rest_args[1]).unwrap_or(0.0);
                    pending.pending_parttime = Some((delay, time));
                }
            }
            "$$TARGET" => {
                if let Some((_, f)) = &mut pending.fader
                    && let Some(kind_raw) = rest_args.first()
                {
                    let kind = kind_raw.to_ascii_uppercase();
                    if kind == "GM" {
                        f.fader_type = FaderType::Main;
                        f.target_id = None;
                        f.level = 1.0;
                        f.text = "Main".to_string();
                    } else if let Some(tid) = rest_args.get(1).and_then(|s| s.parse::<u32>().ok()) {
                        f.target_id = Some(tid);
                        f.fader_type = match kind.as_str() {
                            "S" => FaderType::Preset,
                            "C" | "CL" => FaderType::Sequence,
                            "E" => FaderType::Effect,
                            _ => f.fader_type,
                        };
                    }
                }
            }
            "$$MASTER" => {
                if let Some((_, f, _, _)) = &mut pending.sub
                    && let Some(arg) = rest_args.first()
                {
                    if *arg == "8" {
                        f.flags.intensity_master = true;
                    } else if *arg == "2" {
                        f.flags.inhibitive = true;
                    }
                }
            }
            "$$CONTROL" => {
                if let Section::Sub(_, slot) = pending.section
                    && rest_args.len() >= 4
                    && let (Ok(num), Ok(mode), Ok(min_pct), Ok(max_pct)) = (
                        rest_args[0].parse::<usize>(),
                        rest_args[1].parse::<i32>(),
                        rest_args[2].parse::<f32>(),
                        rest_args[3].parse::<f32>(),
                    )
                {
                    pending
                        .sub_controls
                        .entry(u32::from(slot))
                        .or_default()
                        .push(AsciiSubControl {
                            num,
                            mode,
                            min_pct,
                            max_pct,
                        });
                }
            }
            "$$FIXED" => {
                if let Some((_, _, fixed, _)) = &mut pending.sub {
                    *fixed = true;
                }
            }
            "$$INHIBITIVE" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.inhibitive = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.inhibitive = true;
                }
            }
            "$$SOLOMODE" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.solo_mode = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.solo_mode = true;
                }
            }
            "$$LOCKED" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.locked = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.locked = true;
                } else if let Some(p) = &mut pending.palette {
                    p.locked = true;
                }
            }
            "$$EXCLUDE" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.exclude_record = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.exclude_record = true;
                } else if let Section::CueList(seq_id) = pending.section
                    && rest_args
                        .first()
                        .and_then(|s| s.parse::<i32>().ok())
                        .is_none_or(|v| (v & 1) != 0)
                    && let Some(seq) = show.sequences.get_mut(&seq_id)
                {
                    seq.exclude_record = true;
                }
            }
            "$$EXCLUSIVE" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.exclude_record = true;
                    f.flags.swop_protect = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.exclude_record = true;
                    f.flags.swop_protect = true;
                }
            }
            "$$SWOPPROTECT" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.swop_protect = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.swop_protect = true;
                }
            }
            "$$INTENSITYMASTER" => {
                if let Some((_, f, _, _)) = &mut pending.sub {
                    f.flags.intensity_master = true;
                } else if let Some((_, f)) = &mut pending.fader {
                    f.flags.intensity_master = true;
                }
            }
            "$$EFFECTMODE" => {
                if let Some(arg) = rest_args.first() {
                    let mode = match arg.trim().to_ascii_lowercase().as_str() {
                        "rate" | "1" => EffectFaderMode::Rate,
                        "both" | "2" => EffectFaderMode::Both,
                        _ => EffectFaderMode::Size,
                    };
                    if let Some((_, f, _, _)) = &mut pending.sub {
                        f.effect_mode = mode;
                    } else if let Some((_, f)) = &mut pending.fader {
                        f.effect_mode = mode;
                    }
                }
            }
            "$$HTP" => {
                if let Section::CueList(seq_id) = pending.section
                    && let Some(seq) = show.sequences.get_mut(&seq_id)
                {
                    seq.htp_intensity = true;
                }
            }
            "$$GOFROMLAST" => {
                if let Section::CueList(seq_id) = pending.section
                    && rest_args
                        .first()
                        .and_then(|s| s.parse::<i32>().ok())
                        .is_none_or(|v| v != 0)
                    && let Some(seq) = show.sequences.get_mut(&seq_id)
                {
                    seq.wrap_around = true;
                }
            }
            "$$PRIORITY" => {
                if let Section::CueList(seq_id) = pending.section
                    && let Some(seq) = show.sequences.get_mut(&seq_id)
                {
                    let eos_prio = rest_args
                        .first()
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(4);
                    seq.priority = if eos_prio <= 2 {
                        10
                    } else if eos_prio <= 5 {
                        20
                    } else if eos_prio <= 8 {
                        30
                    } else {
                        40
                    };
                }
            }
            "$$LOOP" => {
                if let Some(st) = &mut pending.step
                    && let Some(cnt) = rest_args.first().and_then(|s| s.parse::<f64>().ok())
                {
                    st.loop_count = cnt.round().max(0.0) as u32;
                }
            }
            "$$TYPECHANLIST" => {
                if pending.palette.is_some() {
                    for tok in &rest_args {
                        if let Ok(ch) = tok.parse::<u32>() {
                            pending.by_type_channels.push(ch);
                        }
                    }
                }
            }
            "$$CHANLIST" => match pending.section {
                Section::Group(_) => {
                    if let Some(g) = &mut pending.group {
                        for tok in &rest_args {
                            if let Ok(ch) = tok.parse::<u32>()
                                && !g.channels.contains(&ch)
                            {
                                g.channels.push(ch);
                            }
                        }
                    }
                }
                Section::Effect(_) => {
                    if let Some(fx) = &mut pending.effect {
                        fx.record_line(&upper, &rest_args);
                    }
                }
                _ => {}
            },
            "CHAN" | "$$CHANMOVE" => {
                let is_move = upper == "$$CHANMOVE";
                for tok in &rest_args {
                    let (ch_str, lvl_str) = tok
                        .split_once('@')
                        .or_else(|| tok.split_once('/'))
                        .unwrap_or((tok, "100"));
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
                        Section::Cue(seq_id, cue_num) => {
                            if let Some(st) = &mut pending.step
                                && let Some(lvl) = parse_ascii_level(lvl_str)
                            {
                                st.cue.channels.insert(ch, lvl);
                                if is_move {
                                    pending
                                        .cue_chan_moves
                                        .entry((seq_id, cue_num.to_bits()))
                                        .or_default()
                                        .insert(ch, lvl);
                                }
                            }
                        }
                        Section::Sub(_, _) => {
                            if let Some((_, _, _, Some(pal))) = &mut pending.sub
                                && let Some(lvl) = parse_ascii_level(lvl_str)
                            {
                                pal.channels.insert(ch, lvl);
                            }
                        }
                        Section::Independent(_) => {
                            if let Some(inde) = &mut pending.independent
                                && let Some(lvl) = parse_ascii_level(lvl_str)
                            {
                                inde.channels.insert(ch, lvl);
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
                let Some(ch) = rest_args.first().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                for tok in rest_args.iter().skip(1) {
                    let Some((p_str, val_str)) = tok.split_once('@') else {
                        continue;
                    };
                    let Ok(param_id) = p_str.parse::<u32>() else {
                        continue;
                    };
                    let (maybe_raw, maybe_ref) = parse_eos_param_token(val_str);
                    if let Some(pref) = maybe_ref {
                        match pending.section {
                            Section::Cue(_, _) => {
                                if let Some(st) = &mut pending.step {
                                    st.cue.palette_refs.entry(ch).or_default().push(pref);
                                }
                            }
                            Section::Palette(_, _) => {
                                if let Some(p) = &mut pending.palette {
                                    p.palette_refs.insert(ch, pref);
                                }
                            }
                            _ => {}
                        }
                        continue;
                    }
                    let Some(raw) = maybe_raw else {
                        continue;
                    };
                    let Some(attr) = eos_param_id_to_attr(param_id, &pending.param_table) else {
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
                                    .insert(attr, norm);
                            }
                        }
                        Section::Sub(_, _) => {
                            if let Some((_, _, _, Some(pal))) = &mut pending.sub {
                                pal.device_values.entry(ch).or_default().insert(attr, norm);
                            }
                        }
                        Section::Palette(_, _) => {
                            if let Some(p) = &mut pending.palette {
                                p.device_values.entry(ch).or_default().insert(attr, norm);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "$$MANUF" => {
                if let Some(pers) = &mut pending.personality
                    && !rest_args.is_empty()
                {
                    pers.manufacturer = rest_args.join(" ");
                }
            }
            "$$MODEL" => {
                if let Some(pers) = &mut pending.personality
                    && !rest_args.is_empty()
                {
                    pers.model = rest_args.join(" ");
                }
            }
            "$$FOOTPRINT" => {
                if let Some(pers) = &mut pending.personality
                    && let Some(fp) = rest_args.first().and_then(|s| s.parse::<u16>().ok())
                {
                    pers.footprint = fp;
                }
            }
            "$$VIRTUALINT" => {
                if let Some(pers) = &mut pending.personality {
                    pers.has_virtual_intensity = true;
                }
            }
            "$$PERSCHAN" => {
                if let Some(pers) = &mut pending.personality
                    && rest_args.len() >= 5
                    && let (Ok(pid), Ok(size), Ok(coarse), Ok(def_raw)) = (
                        rest_args[0].parse::<u32>(),
                        rest_args[1].parse::<u8>(),
                        rest_args[2].parse::<u16>(),
                        rest_args[4].parse::<f32>(),
                    )
                {
                    pers.channels.push(RawPersChan {
                        param_id: pid,
                        size_bytes: size,
                        coarse_offset_1based: coarse,
                        default_raw: def_raw,
                        ranges: Vec::new(),
                    });
                }
            }
            "$$PERSSLOT" => {
                if let Some(pers) = &mut pending.personality
                    && rest_args.len() >= 4
                    && let (Ok(pid), Ok(_slot_idx), Ok(dmx_from), Ok(dmx_to)) = (
                        rest_args[0].parse::<u32>(),
                        rest_args[1].parse::<u32>(),
                        rest_args[2].parse::<u8>(),
                        rest_args[3].parse::<u8>(),
                    )
                {
                    let phys_from = rest_args.get(4).and_then(|s| s.parse::<f32>().ok());
                    let phys_to = rest_args.get(5).and_then(|s| s.parse::<f32>().ok());
                    if let Some(ch) = pers.channels.iter_mut().find(|c| c.param_id == pid) {
                        ch.ranges.push(ChannelRange {
                            dmx_from,
                            dmx_to,
                            name: format!("Slot {}", ch.ranges.len() + 1),
                            physical_from: phys_from,
                            physical_to: phys_to,
                            ..Default::default()
                        });
                    }
                }
            }
            "$$PERSSLTEXT" => {
                if let Some(pers) = &mut pending.personality
                    && rest_args.len() >= 2
                    && let Ok(slot_idx) = rest_args[0].parse::<usize>()
                {
                    let label = rest_args[1..].join(" ");
                    for ch in &mut pers.channels {
                        if let Some(range) = ch.ranges.get_mut(slot_idx) {
                            range.name.clone_from(&label);
                        }
                    }
                }
            }
            "$$PERS" => {
                if let Some(pd) = &mut pending.patch_device
                    && !rest_args.is_empty()
                {
                    pd.pers_name = Some(rest_args.join(" "));
                }
            }
            "$$POSITION" => {
                if let Some(pd) = &mut pending.patch_device
                    && rest_args.len() >= 3
                    && let (Ok(x), Ok(y), Ok(z)) = (
                        rest_args[0].parse::<f32>(),
                        rest_args[1].parse::<f32>(),
                        rest_args[2].parse::<f32>(),
                    )
                {
                    pd.position = [x, y, z];
                }
            }
            "$$ORIENTATION" => {
                if let Some(pd) = &mut pending.patch_device
                    && rest_args.len() >= 3
                    && let (Ok(rx), Ok(ry), Ok(rz)) = (
                        rest_args[0].parse::<f32>(),
                        rest_args[1].parse::<f32>(),
                        rest_args[2].parse::<f32>(),
                    )
                {
                    pd.orientation = [rx, ry, rz];
                }
            }
            "$$TEXTGEL" => {
                if let Some(pd) = &mut pending.patch_device
                    && !rest_args.is_empty()
                {
                    pd.gel = rest_args.join(" ");
                }
            }
            "$$EFFECTCHAN" => {
                if rest_args.len() >= 2
                    && let (Ok(eff_f), Ok(ch)) =
                        (rest_args[0].parse::<f64>(), rest_args[1].parse::<u32>())
                {
                    let mask = rest_args
                        .get(2)
                        .and_then(|s| s.parse::<f64>().ok())
                        .map(|v| v.round().max(0.0) as u32);
                    let store = match pending.section {
                        Section::Cue(seq_id, cue_num) => Some(
                            pending
                                .cue_effects
                                .entry((seq_id, cue_num.to_bits()))
                                .or_default(),
                        ),
                        Section::Sub(_, slot) => {
                            Some(pending.sub_effects.entry(u32::from(slot)).or_default())
                        }
                        _ => None,
                    };
                    if let Some(st) = store {
                        if eff_f.abs() < 1e-6 {
                            st.stopped.insert(ch, mask);
                        } else if eff_f > 0.0 {
                            let eid = eff_f.round() as u32;
                            let list = st.started.entry(eid).or_default();
                            if !list.contains(&ch) {
                                list.push(ch);
                            }
                            if let Some(m) = mask {
                                *pending.effect_masks.entry(eid).or_insert(0) |= m;
                            }
                        }
                    }
                }
            }
            "$$EFFECTDATA" => {
                if !rest_args.is_empty()
                    && let Ok(eff_f) = rest_args[0].parse::<f64>()
                    && eff_f > 0.0
                {
                    let eid = eff_f.round() as u32;
                    match pending.section {
                        Section::Cue(seq_id, cue_num) => {
                            pending
                                .cue_effects
                                .entry((seq_id, cue_num.to_bits()))
                                .or_default()
                                .has_data
                                .insert(eid);
                        }
                        Section::Sub(_, slot) => {
                            pending
                                .sub_effects
                                .entry(u32::from(slot))
                                .or_default()
                                .has_data
                                .insert(eid);
                        }
                        _ => {}
                    }
                }
            }
            "$$PROPORTION" => {
                if let Some(pd) = &mut pending.patch_device
                    && let Some(prop) = rest_args.first().and_then(|s| parse_ascii_level(s))
                {
                    pd.proportion = prop;
                }
            }
            "$$OPTIONS" => {
                if let Some(pd) = &mut pending.patch_device
                    && let Some(mask) = rest_args.first().and_then(|s| s.parse::<i32>().ok())
                {
                    pd.options_mask = mask;
                }
            }
            _ => {
                if pending.section == Section::Effect(0)
                    || matches!(pending.section, Section::Effect(_))
                {
                    if let Some(fx) = &mut pending.effect {
                        fx.record_line(&upper, &rest_args);
                    }
                }
            }
        }
    }

    pending.flush(&mut show);

    // Mount FaderDefs (if present, filtering nonexistent targets) or fallback to Subs
    if pending.fader_defs.is_empty() {
        for (_, (page, fader, fixed, _)) in pending.subs {
            if fixed {
                show.faders.fix_fader(fader.index, fader);
            } else {
                show.faders.set_fader(page, fader);
            }
        }
    } else {
        for (page, mut fader) in pending.fader_defs {
            if !(1..=100).contains(&page) || fader.index == 0 || fader.index > 10 {
                continue;
            }
            let mut expand_controls: Option<(u32, u32, String, Vec<u32>)> = None;
            match fader.fader_type {
                FaderType::Preset => {
                    let Some(tid) = fader.target_id else {
                        continue;
                    };
                    if let Some((_, sub_fader, _, has_static)) = pending.subs.get(&tid) {
                        fader.flags = sub_fader.flags;
                        fader.effect_mode = sub_fader.effect_mode;
                        if sub_fader.fader_type == FaderType::Effect {
                            fader.fader_type = FaderType::Effect;
                            fader.target_id = sub_fader.target_id;
                            fader.effect_channels.clone_from(&sub_fader.effect_channels);
                            if fader.text.starts_with("Fader ") && !sub_fader.text.is_empty() {
                                fader.text.clone_from(&sub_fader.text);
                            }
                            if let Some(eid) = sub_fader.target_id {
                                expand_controls = Some((
                                    tid,
                                    eid,
                                    sub_fader.text.clone(),
                                    sub_fader.effect_channels.clone(),
                                ));
                            }
                        } else if *has_static {
                            if fader.text.starts_with("Fader ") && !sub_fader.text.is_empty() {
                                fader.text.clone_from(&sub_fader.text);
                            }
                        } else {
                            continue;
                        }
                    } else if let Some(pal) =
                        show.palettes.get(PaletteCategory::Preset, f64::from(tid))
                    {
                        if fader.text.starts_with("Fader ") && !pal.text.is_empty() {
                            fader.text.clone_from(&pal.text);
                        }
                    } else {
                        continue;
                    }
                }
                FaderType::Sequence => {
                    let Some(tid) = fader.target_id else {
                        continue;
                    };
                    let Some(seq) = show.sequences.get(&tid) else {
                        continue;
                    };
                    if fader.text.starts_with("Fader ") && !seq.text.is_empty() {
                        fader.text.clone_from(&seq.text);
                    }
                }
                FaderType::Effect | FaderType::Main | FaderType::FxMaster => {}
                FaderType::None => continue,
                _ => {}
            }
            let base_slot = fader.index;
            show.faders.set_fader(page, fader);
            if let Some((sub_id, eid, base_lbl, fx_chs)) = expand_controls
                && let Some(ctrls) = pending.sub_controls.get(&sub_id)
            {
                let base_fader_num = usize::from(page - 1) * 10 + usize::from(base_slot);
                let trimmed_lbl = base_lbl.trim();
                for ctrl in ctrls {
                    if ctrl.num < 2 || !matches!(ctrl.mode, 1 | 2) {
                        continue;
                    }
                    let slot_fader_num = base_fader_num + (ctrl.num - 1);
                    if slot_fader_num > 1000 {
                        continue;
                    }
                    let slot_page = (((slot_fader_num - 1) / 10) + 1) as u16;
                    let slot_idx = (((slot_fader_num - 1) % 10) + 1) as u16;
                    let (effect_mode, suffix) = if ctrl.mode == 1 {
                        (EffectFaderMode::Rate, "Rate")
                    } else {
                        (EffectFaderMode::Size, "Size")
                    };
                    let lbl = if trimmed_lbl.is_empty() {
                        format!("FX {eid} {suffix}")
                    } else {
                        format!("{trimmed_lbl} {suffix}")
                    };
                    show.faders.set_fader(
                        slot_page,
                        Fader {
                            index: slot_idx,
                            fader_type: FaderType::Effect,
                            target_id: Some(eid),
                            text: lbl,
                            level: 0.5,
                            flags: FaderFlags::default(),
                            effect_mode,
                            modifier_only: true,
                            effect_channels: fx_chs.clone(),
                            min_scale: (ctrl.min_pct / 100.0).max(0.0),
                            max_scale: (ctrl.max_pct / 100.0).max(1.0),
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }

    // Apply $CueList labels
    for (seq_id, label) in pending.cuelist_labels {
        if let Some(seq) = show.sequences.get_mut(&seq_id)
            && !label.is_empty()
        {
            seq.text = label;
        }
    }

    if pending.eos_automark == Some(true) {
        for seq in show.sequences.values_mut() {
            seq.mib_enabled = true;
        }
    }

    // Finalize Eos $Personality + $Patch moving-head & 3D fixtures
    finalize_eos_devices(
        &mut show,
        &pending.personalities,
        &pending.patch_devices,
        &pending.param_table,
    );

    // Promote By-Type palettes using resolved fixture manufacturer/model keys
    promote_by_type_palettes(&mut show, &pending.by_type_palettes);

    // Resolve $$EffectChan / $$EffectData into Cue::effect_refs per CueList
    resolve_ascii_effect_refs(&mut show, &pending.cue_effects, &pending.effect_masks);

    // Eos tracking pass (Eos with $$ChanMove/effects = tracking; non-Eos ASCII = Cue-Only/State)
    if pending.dialect == AsciiDialect::Eos {
        finalize_eos_tracking(&mut show, &pending.cue_chan_moves);
    } else {
        for seq in show.sequences.values_mut() {
            seq.tracking_mode = false;
        }
    }

    Ok(AsciiParseResult {
        show,
        dialect: pending.dialect,
        explicit_chaser_seqs: pending.explicit_chaser_seqs,
        resources: pending.resources,
    })
}

fn ensure_cue_part(cue: &mut Cue, part_num: u16) -> &mut CuePart {
    if let Some(idx) = cue.parts.iter().position(|p| p.part_number == part_num) {
        return &mut cue.parts[idx];
    }
    cue.parts.push(CuePart {
        part_number: part_num,
        label: format!("Part {part_num}"),
        ..Default::default()
    });
    let idx = cue.parts.len() - 1;
    &mut cue.parts[idx]
}

fn parse_curve_points(args: &[&str], max_scale: f32, out: &mut Vec<(f32, f32)>) {
    if args.len() == 2
        && !args[0].contains('@')
        && !args[1].contains('@')
        && let (Ok(x), Ok(y)) = (args[0].parse::<f32>(), args[1].parse::<f32>())
    {
        let nx = if x > 1.0 { x / max_scale } else { x };
        let ny = if y > 1.0 { y / max_scale } else { y };
        out.push((nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)));
        return;
    }
    for tok in args {
        if let Some((xs, ys)) = tok.split_once('@')
            && let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>())
        {
            let nx = if x > 1.0 || max_scale > 100.0 {
                x / max_scale
            } else {
                x
            };
            let ny = if y > 1.0 || max_scale > 100.0 {
                y / max_scale
            } else {
                y
            };
            out.push((nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)));
        }
    }
}

fn parse_patch_token(token: &str, dim_def: &olc_devices::FixtureDefinition, show: &mut Lightshow) {
    // Support `ch<dimmer@prop`, `ch<dimmer`, `ch/dimmer@prop`, `ch/dimmer`, and `ch@dimmer`
    let (ch_str, dim_str, prop) =
        if let Some((c, rest)) = token.split_once('<').or_else(|| token.split_once('/')) {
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
    if ch == 0 {
        return;
    }
    let Some(addr) = address_from_linear_dmx(dim) else {
        return;
    };

    if let Some(existing) = show.patch.get_mut(ch) {
        if !existing.parts.iter().any(|p| p.address == addr) {
            let next_part_num = existing
                .parts
                .iter()
                .map(|p| p.part_number)
                .max()
                .map_or(1, |m| m + 1);
            let mut part = PatchPart::new(next_part_num, addr);
            part.proportion = prop;
            existing.parts.push(part);
        }
    } else if let Ok(mut dev) =
        LightingDevice::from_definition(ch, format!("Dimmer {ch}"), dim_def, None, Some(addr))
    {
        if let Some(first) = dev.parts.first_mut() {
            first.proportion = prop;
        }
        let _ = show.patch.add_device(dev);
    }
}

fn promote_by_type_palettes(
    show: &mut Lightshow,
    by_type_palettes: &[(PaletteCategory, f64, Vec<u32>)],
) {
    for (cat, pid, type_chans) in by_type_palettes {
        let mut additions: Vec<(String, BTreeMap<String, f32>)> = Vec::new();
        let mut chan_additions: Vec<(String, f32)> = Vec::new();
        if let Some(pal) = show.palettes.get(*cat, *pid) {
            for &ch in type_chans {
                let Some(dev) = show.patch.get(ch) else {
                    continue;
                };
                let key = format!("{}/{}", dev.manufacturer, dev.model);
                if let Some(vals) = pal.device_values.get(&ch) {
                    additions.push((key.clone(), vals.clone()));
                }
                if let Some(&lvl) = pal.channels.get(&ch) {
                    chan_additions.push((key, lvl));
                }
            }
        }
        if let Some(pal) = show.palettes.get_mut(*cat, *pid)
            && (!additions.is_empty() || !chan_additions.is_empty())
        {
            pal.mode = PaletteMode::ByType;
            for (k, v) in additions {
                pal.by_type_values.insert(k, v);
            }
            for (k, lvl) in chan_additions {
                pal.by_type_channels.insert(k, lvl);
            }
        }
    }
}

fn resolve_ascii_effect_refs(
    show: &mut Lightshow,
    cue_effects: &HashMap<(u32, u64), AsciiEffectStore>,
    effect_masks: &HashMap<u32, u32>,
) {
    for (&seq_id, seq) in &mut show.sequences {
        let mut active_effects: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for step in &mut seq.steps {
            let Some(store) = cue_effects.get(&(seq_id, step.cue.number.to_bits())) else {
                continue;
            };
            if !store.stopped.is_empty() {
                active_effects.retain(|&eid, ch_list| {
                    let emask = effect_masks.get(&eid).copied().unwrap_or(1);
                    ch_list.retain(|ch| match store.stopped.get(ch) {
                        None => true,
                        Some(None) | Some(Some(0)) => false,
                        Some(Some(sm)) => (emask & sm) != emask,
                    });
                    !ch_list.is_empty()
                });
            }
            let mut cue_eids: Vec<u32> = Vec::new();
            for (&eid, ch_list) in &store.started {
                active_effects.insert(eid, ch_list.clone());
                if !cue_eids.contains(&eid) {
                    cue_eids.push(eid);
                }
            }
            for &eid in &store.has_data {
                if !store.started.contains_key(&eid)
                    && active_effects.contains_key(&eid)
                    && !cue_eids.contains(&eid)
                {
                    cue_eids.push(eid);
                }
            }
            for &ch in store.stopped.keys() {
                for (&eid, ch_list) in &active_effects {
                    if ch_list.contains(&ch) && !cue_eids.contains(&eid) {
                        cue_eids.push(eid);
                    }
                }
            }
            if !cue_eids.is_empty() {
                step.cue.effect_refs = cue_eids;
            }
        }
    }
}

fn finalize_eos_tracking(
    show: &mut Lightshow,
    cue_chan_moves: &HashMap<(u32, u64), BTreeMap<u32, f32>>,
) {
    for (&seq_id, seq) in &mut show.sequences {
        let has_moves = seq.steps.iter().any(|st| {
            cue_chan_moves
                .get(&(seq_id, st.cue.number.to_bits()))
                .is_some_and(|m| !m.is_empty())
        });
        let has_effects = seq.steps.iter().any(|st| !st.cue.effect_refs.is_empty());
        seq.tracking_mode = has_moves || has_effects;
        if !has_moves {
            continue;
        }
        for st in &mut seq.steps {
            let Some(moves) = cue_chan_moves.get(&(seq_id, st.cue.number.to_bits())) else {
                if !st.cue.is_block && !st.cue.is_int_block {
                    st.cue.channels.clear();
                }
                continue;
            };
            if st.cue.is_block || st.cue.is_int_block {
                for (&ch, &lvl) in moves {
                    st.cue.channels.insert(ch, lvl);
                }
            } else {
                st.cue.channels.clone_from(moves);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_roundtrips_decimal_cues_utext_groups_and_patch() {
        let sample = "\
IDENT 3:0
MANUFACTURER OLC
CONSOLE OpenLightingConsole
$$TITLE Entrée Public

PATCH 1 1@1 2@513 50<75@Hff 50<67@H80 60/12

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
   $$Param 1 2@32768 12@255

ENDDATA
";
        let show = parse_ascii(sample).expect("parse ascii");
        assert_eq!(show.name, "Entrée Public");
        assert_eq!(show.patch.len(), 4);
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
        assert_eq!(reparsed.patch.len(), 4);
        assert_eq!(reparsed.groups.len(), 1);
    }

    #[test]
    fn dlight_remaps_seq_0_and_treats_group_as_preset() {
        let sample = "\
IDENT 3:0
MANUFACTURER NICOBATS
CONSOLE DLIGHT
$SEQUENCE 0
CUE 1
   CHAN 1@100
GROUP 5
   TEXT Warm Wash
   CHAN 1@50 2@80
$PRESET 12
   TEXT Blue Wash
   CHAN 3@75
ENDDATA
";
        let res = parse_ascii_with_meta(sample).expect("parse dlight");
        assert_eq!(res.dialect, AsciiDialect::DLight);
        assert!(res.show.sequences.contains_key(&1));
        let grp5 = res.show.groups.get(5).expect("group 5");
        assert_eq!(grp5.text, "Warm Wash");
        assert_eq!(grp5.channels, vec![1, 2]);
        let preset = res
            .show
            .palettes
            .get(PaletteCategory::Preset, 12.0)
            .expect("preset 12");
        assert_eq!(preset.text, "Blue Wash");
        assert!((preset.channels[&3] - 0.75).abs() < 1e-5);
    }

    #[test]
    fn congo_marks_explicit_chaser_and_avab_vlc_group_as_preset() {
        let congo = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE CONGO
$SEQUENCE 4 1
$CUE 4 1
   WAIT 0.5
   CHAN 1/HFF
$CUE 4 2
   WAIT 0.5
   CHAN 2/HFF
ENDDATA
";
        let res = parse_ascii_with_meta(congo).expect("parse congo");
        assert_eq!(res.dialect, AsciiDialect::Congo);
        assert!(res.explicit_chaser_seqs.contains(&4));
        let chasers = detect_ascii_chasers(&res.show, &res.explicit_chaser_seqs);
        assert_eq!(chasers.len(), 1);
        assert!(chasers[0].is_explicit);

        let vlc = "\
IDENT 3:0
MANUFACTURER AVAB
CONSOLE VLC
GROUP 2
   TEXT Blue Group
   CHAN 3@100
$PRESET 2
   TEXT Blue Preset
   CHAN 4@100
ENDDATA
";
        let vlc_res = parse_ascii_with_meta(vlc).expect("parse vlc");
        assert_eq!(vlc_res.dialect, AsciiDialect::AvabVlc);
        assert!(vlc_res.show.groups.get(2).is_some());
        assert!(
            vlc_res
                .show
                .palettes
                .get(PaletteCategory::Preset, 2.0)
                .is_some()
        );
    }

    #[test]
    fn utext_takes_priority_over_following_text() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$CUELIST 1
$CUE 1 1
   $$UTEXT Caf&#233;
   TEXT Cafe
   CHAN 1@100
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse utext priority");
        let step = show.sequences[&1].find_cue(1.0).expect("cue 1");
        assert_eq!(step.cue.text, "Café");
    }

    #[test]
    fn parses_advanced_ascii_metadata_automark_homepreset_seq_loop_and_fader_flags() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$$AUTOMARK 1
$$HOMEPRESET 99
$CUELIST 1
   $$HTP
   $$PRIORITY 8
   $$EXCLUDE 1
$CUE 1 1
   UP 3
   $$LOOP 3
   CHAN 1@100
SUB 1
   $$SWOPPROTECT
   $$INTENSITYMASTER
   $$EFFECTMODE rate
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse advanced metadata");
        assert_eq!(show.home_preset, Some(99));
        let seq = &show.sequences[&1];
        assert!(seq.mib_enabled);
        assert!(seq.htp_intensity);
        assert_eq!(seq.priority, 30);
        assert!(seq.exclude_record);
        let step = seq.find_cue(1.0).expect("cue 1");
        assert_eq!(step.loop_count, 3);
        let page = show.faders.pages.get(&1).expect("page 1");
        let sub1 = page.get(&1).expect("sub 1");
        assert!(sub1.flags.swop_protect);
        assert!(sub1.flags.intensity_master);
        assert_eq!(sub1.effect_mode, EffectFaderMode::Rate);
    }

    #[test]
    fn decodes_cp1252_fallback_cleanly() {
        let raw = b"$$TITLE Th\xe9\xe2tre \x80\n";
        let decoded = decode_ascii_bytes(raw);
        assert_eq!(decoded, "$$TITLE Théâtre €\n");
    }

    #[test]
    fn parses_eos_pers_slots_part_time_chan_and_resources() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$PERSONALITY 1
   $$MANUF TestMfr
   $$MODEL Spot 1
   $$FOOTPRINT 2
   $$PERSCHAN 1 1 1 0 0
   $$PERSCHAN 74 1 2 0 0
   $$PERSSLOT 74 0 0 25 0.0 0.0
   $$PERSSLOT 74 1 26 50 1.0 1.0
   $$PERSSLTEXT 0 Open
   $$PERSSLTEXT 1 Red
$PATCH 10 1 1
$RESOURCE gobo_1.png
$CUELIST 1
$CUE 1
   UP 3
   $$PARTTIMECHAN 10 5.0 1.0 6.0 2.0
   CHAN 10@100
ENDDATA
";
        let res = parse_ascii_with_meta(ascii).expect("parse eos slots/parttime/resource");
        assert_eq!(res.resources, vec!["gobo_1.png".to_string()]);
        let dev = res.show.patch.get(10).expect("device 10");
        assert_eq!(dev.channels[1].ranges.len(), 2);
        assert_eq!(dev.channels[1].ranges[1].name, "Red");
        let step = res.show.sequences[&1].find_cue(1.0).expect("cue 1");
        let ct = step.cue.channel_times.get(&10).expect("channel_time 10");
        assert_eq!(ct.time_in, 5.0);
        assert_eq!(ct.delay_in, 1.0);
        assert_eq!(ct.time_out, 6.0);
        assert_eq!(ct.delay_out, 2.0);
    }

    #[test]
    fn parse_ascii_time_supports_seconds_mmss_and_hhmmss() {
        assert_eq!(parse_ascii_time("5"), Some(5.0));
        assert_eq!(parse_ascii_time("1:50"), Some(110.0));
        assert_eq!(parse_ascii_time("1:02:30.5"), Some(3750.5));
        assert_eq!(parse_ascii_time("bad"), None);
    }

    #[test]
    fn dlight_ascii_cues_parse_mmss_times_ignore_wait_zero_and_apply_parttime_channel_times() {
        let ascii = "\
MANUFACTURER NICOBATS
CONSOLE DLIGHT
IDENT 3:0
$SEQUENCE 0
CUE 1.0
DOWN 1:50 0
UP 1:50 0
$$WAIT 0
$$CURVE 2
TEXT CONSTRUCTION
CHAN 21/H59
$$PARTTIME 0.1 25
$$PARTTIMECHAN 43

CUE 2.0
UP 4 0
DOWN 6 0
$$WAIT 2.5
PART 1
UP 4 0
PART 2
TEXT Color Part
UP 10 1
CHAN 43/HFF
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse dlight ascii");
        let seq = show.sequences.get(&1).expect("sequence 1");
        assert!(!seq.tracking_mode);

        let s1 = seq.find_cue(1.0).expect("cue 1.0");
        assert!((s1.time_in - 110.0).abs() < 1e-4);
        assert!((s1.time_out - 110.0).abs() < 1e-4);
        assert!(s1.wait.is_none());
        assert_eq!(s1.cue.curve_id, Some(2));
        assert_eq!(s1.cue.text, "CONSTRUCTION");
        assert!(s1.cue.parts.is_empty());
        let ct43 = s1.cue.channel_times.get(&43).expect("channel_time 43");
        assert!((ct43.delay_in - 0.1).abs() < 1e-4);
        assert!((ct43.time_in - 25.0).abs() < 1e-4);

        let s2 = seq.find_cue(2.0).expect("cue 2.0");
        assert!((s2.time_in - 4.0).abs() < 1e-4);
        assert!((s2.time_out - 6.0).abs() < 1e-4);
        assert_eq!(s2.wait, Some(2.5));
        let p2 = s2
            .cue
            .parts
            .iter()
            .find(|p| p.part_number == 2)
            .expect("part 2");
        assert_eq!(p2.label, "Color Part");
        assert!((p2.time_in - 10.0).abs() < 1e-4);
        assert!((p2.delay_in - 1.0).abs() < 1e-4);
    }

    #[test]
    fn ascii_fader_def_filters_nonexistent_targets_and_prefers_fader_defs_over_unmounted_subs() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$CUELIST 1
$CUE 1 1
   CHAN 1@100
SUB 5
   TEXT Unmounted Sub
   CHAN 1@50
SUB 2
   TEXT Mounted Sub
   $$SWOPPROTECT
   CHAN 1@80
$FADERDEF 1
   $$TARGET S 2
$FADERDEF 2
   $$TARGET S 99
$FADERDEF 3
   $$TARGET C 1
$FADERDEF 4
   $$TARGET C 99
$FADERDEF 1001
   $$TARGET S 2
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse fader defs");
        let p1 = show.faders.pages.get(&1).expect("page 1");
        assert_eq!(p1.len(), 2, "only valid S 2 and C 1 should be mounted");
        assert_eq!(p1[&1].fader_type, FaderType::Preset);
        assert_eq!(p1[&1].target_id, Some(2));
        assert_eq!(p1[&1].text, "Mounted Sub");
        assert!(p1[&1].flags.swop_protect);
        assert_eq!(p1[&3].fader_type, FaderType::Sequence);
        assert_eq!(p1[&3].target_id, Some(1));
        assert!(
            !show.faders.pages.contains_key(&101),
            "page > 100 must be ignored"
        );
    }

    #[test]
    fn ascii_parses_gofromlast_notes_and_patch_options() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$PERSONALITY 1
   $$MANUF Test
   $$MODEL Mover
   $$FOOTPRINT 2
   $$PERSCHAN 2 1 1 0 0
   $$PERSCHAN 3 1 2 0 0
$PATCH 10 1 1
   $$OPTIONS 7
$CUELIST 1
   $$GOFROMLAST 1
$CUE 1 1
   $$NOTES Check spotlight focus
   CHAN 10@50
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse gofromlast/notes/options");
        assert!(show.sequences[&1].wrap_around);
        assert_eq!(
            show.sequences[&1].steps[0].cue.notes,
            "Check spotlight focus"
        );
        let dev = show.patch.get(10).expect("ch 10");
        assert!(dev.invert_pan);
        assert!(dev.invert_tilt);
        assert!(dev.swap_pan_tilt);
    }

    #[test]
    fn ascii_patch_ignores_channel_zero_unpatched_dimmers() {
        let ascii = "\
IDENT 3:0
PATCH 1 0<28 0<29 1<10
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse patch ch 0");
        assert!(show.patch.get(0).is_none(), "channel 0 must be ignored");
        let ch1 = show.patch.get(1).expect("channel 1");
        assert_eq!(ch1.primary_address().map(|a| a.address), Some(10));
    }

    #[test]
    fn ascii_followon_sets_wait_and_chanmove_strips_tracked_channels() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$CUELIST 1
$CUE 1 1
   UP 2
   FOLLOWON 1.5
   CHAN 1@80 2@50
   $$CHANMOVE 1@80 2@50
$CUE 1 2
   UP 2
   CHAN 1@80 2@50 3@100
   $$CHANMOVE 3@100
$CUE 1 3
   $$BLOCK
   CHAN 1@80 3@100
   $$CHANMOVE 1@80
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse followon & chanmove");
        let seq = &show.sequences[&1];
        assert!(seq.tracking_mode);
        let s1 = seq.find_cue(1.0).expect("cue 1");
        assert_eq!(s1.wait, Some(1.5));
        assert_eq!(s1.follow, None);

        let s2 = seq.find_cue(2.0).expect("cue 2");
        assert_eq!(s2.cue.channels.len(), 1);
        assert_eq!(s2.cue.channels.get(&3), Some(&1.0));

        let s3 = seq.find_cue(3.0).expect("cue 3");
        assert_eq!(s3.cue.channels.get(&1), Some(&0.8));
        assert_eq!(s3.cue.channels.get(&3), Some(&1.0));
    }

    #[test]
    fn ascii_effectchan_tracks_cue_effect_refs_and_effect_submasters() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$CUELIST 1
$CUE 1 1
   $$EFFECTCHAN 3 1 1
$CUE 1 2
   $$EFFECTCHAN 103 1 2
$CUE 1 3
   $$EFFECTCHAN 0 1 1
SUB 7
   TEXT Circle FX
   $$EFFECTCHAN 7 21 2
$FADERDEF 1
   $$TARGET S 7
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse effectchan");
        let seq = &show.sequences[&1];
        assert!(seq.tracking_mode);
        assert_eq!(seq.find_cue(1.0).unwrap().cue.effect_refs, vec![3]);
        assert_eq!(seq.find_cue(2.0).unwrap().cue.effect_refs, vec![103]);
        assert_eq!(seq.find_cue(3.0).unwrap().cue.effect_refs, vec![103]);

        assert!(
            show.palettes.get(PaletteCategory::Preset, 7.0).is_none(),
            "empty effect submaster must not create an empty Preset"
        );
        let f = &show.faders.pages[&1][&1];
        assert_eq!(f.fader_type, FaderType::Effect);
        assert_eq!(f.target_id, Some(7));
        assert_eq!(f.effect_channels, vec![21]);
    }

    #[test]
    fn ascii_target_cl_gm_master_and_control_expand_effect_faders_and_skip_empty_subs() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$CUELIST 1
$CUE 1 1
   CHAN 1@100
SUB 7
   TEXT Circle FX
   $$EFFECTCHAN 7 21 2
   $$CONTROL 1 0 0 100
   $$CONTROL 2 1 25 200
   $$CONTROL 3 2 0 300
SUB 8
   TEXT Empty Sub
SUB 9
   TEXT Master Sub
   $$MASTER 8
   $$MASTER 2
   CHAN 1@50
$FADERDEF 1
   $$TARGET S 7
$FADERDEF 4
   $$TARGET S 8
$FADERDEF 5
   $$TARGET S 9
$FADERDEF 6
   $$TARGET CL 1
$FADERDEF 7
   $$TARGET GM
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse target/master/control");
        let p1 = show.faders.pages.get(&1).expect("page 1");
        assert_eq!(p1[&1].fader_type, FaderType::Effect);
        assert!(p1[&2].modifier_only);
        assert_eq!(p1[&2].effect_mode, EffectFaderMode::Rate);
        assert_eq!(p1[&2].text, "Circle FX Rate");
        assert!((p1[&2].level - 0.5).abs() < 1e-4);
        assert!(p1[&3].modifier_only);
        assert_eq!(p1[&3].effect_mode, EffectFaderMode::Size);
        assert_eq!(p1[&3].text, "Circle FX Size");
        assert!(!p1.contains_key(&4), "empty non-effect sub must be skipped");
        assert!(p1[&5].flags.intensity_master);
        assert!(p1[&5].flags.inhibitive);
        assert_eq!(p1[&6].fader_type, FaderType::Sequence);
        assert_eq!(p1[&6].target_id, Some(1));
        assert_eq!(p1[&7].fader_type, FaderType::Main);
        assert!((p1[&7].level - 1.0).abs() < 1e-4);
    }

    #[test]
    fn ascii_hang_and_effectchan_zero_mask_stop_all() {
        let ascii = "\
IDENT 3:0
MANUFACTURER ETC
CONSOLE Eos
$CUELIST 1
$CUE 1 1
   FOLLOW 3
   $$HANG 2.5
   $$EFFECTCHAN 3 1 2
$CUE 1 2
   $$EFFECTCHAN 0 1 0
ENDDATA
";
        let show = parse_ascii(ascii).expect("parse hang and zero mask stop");
        let seq = &show.sequences[&1];
        let s1 = seq.find_cue(1.0).expect("cue 1");
        assert_eq!(s1.wait, Some(2.5));
        assert_eq!(s1.follow, None);
        assert_eq!(s1.cue.effect_refs, vec![3]);
        let s2 = seq.find_cue(2.0).expect("cue 2");
        assert!(
            s2.cue.effect_refs.is_empty(),
            "zero mask stop must stop all effects on channel 1"
        );
    }
}
