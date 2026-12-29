//! USITT ASCII Light Cue (`IDENT 3:0`) parser and writer.

use std::fmt::Write as _;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, LightingDevice};
use olc_show::{Cue, Fader, FaderFlags, FaderType, Group, Lightshow, Step};

use crate::error::FileError;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Section {
    None,
    Group(u32),
    Cue(f64),
    Sub(u16),
}

/// Parse a USITT ASCII level token (`FL`/`FULL`, `Hxx` hex, or `0..=100` percentage) to `[0.0, 1.0]`.
pub fn parse_ascii_level(token: &str) -> Option<f32> {
    let t = token.trim();
    if t.eq_ignore_ascii_case("FL") || t.eq_ignore_ascii_case("FULL") {
        return Some(1.0);
    }
    if let Some(hex) = t.strip_prefix('H').or_else(|| t.strip_prefix('h')) {
        let byte = u8::from_str_radix(hex, 16).ok()?;
        return Some(f32::from(byte) / 255.0);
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

fn flush_section(
    section: Section,
    pending_group: &mut Option<Group>,
    pending_step: &mut Option<Step>,
    pending_sub: &mut Option<Fader>,
    show: &mut Lightshow,
) {
    match section {
        Section::Group(_) => {
            if let Some(g) = pending_group.take() {
                show.groups.insert(g);
            }
        }
        Section::Cue(_) => {
            if let Some(st) = pending_step.take() {
                if let Some(seq) = show.sequences.get_mut(&1) {
                    seq.insert_step(st);
                }
            }
        }
        Section::Sub(_) => {
            if let Some(f) = pending_sub.take() {
                show.faders.set_fader(1, f);
            }
        }
        Section::None => {}
    }
}

/// Parse a USITT ASCII Light Cue text file into a [`Lightshow`].
pub fn parse_ascii(input: &str) -> Result<Lightshow, FileError> {
    let mut show = Lightshow::new("ASCII Show");
    let dim_def = dimmer_definition();

    let mut section = Section::None;
    let mut pending_group: Option<Group> = None;
    let mut pending_step: Option<Step> = None;
    let mut pending_sub: Option<Fader> = None;

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('!') {
            continue;
        }

        if let Some(rest) = line
            .strip_prefix("$$TITLE")
            .or_else(|| line.strip_prefix("$$title"))
        {
            let title = rest.trim();
            if !title.is_empty() {
                show.name = title.to_string();
            }
            continue;
        }

        if let Some(utext) = line
            .strip_prefix("$$UTEXT")
            .or_else(|| line.strip_prefix("$$UText"))
            .or_else(|| line.strip_prefix("$$utext"))
        {
            let label = utext.trim().to_string();
            match section {
                Section::Group(_) => {
                    if let Some(g) = &mut pending_group {
                        g.text = label;
                    }
                }
                Section::Cue(_) => {
                    if let Some(st) = &mut pending_step {
                        st.cue.text = label;
                    }
                }
                Section::Sub(_) => {
                    if let Some(f) = &mut pending_sub {
                        f.text = label;
                    }
                }
                Section::None => {}
            }
            continue;
        }

        if line.starts_with("$$") {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(kw) = parts.next() else {
            continue;
        };
        let upper = kw.to_ascii_uppercase();

        match upper.as_str() {
            "ENDDATA" => break,
            "PATCH" => {
                // Format: PATCH <page> <ch>@<dimmer> ...
                let _page = parts.next();
                for pair in parts {
                    if let Some((ch_s, addr_s)) = pair.split_once('@')
                        && let (Ok(ch_id), Ok(linear_addr)) =
                            (ch_s.parse::<u32>(), addr_s.parse::<u32>())
                        && let Some(addr) = address_from_linear_dmx(linear_addr)
                    {
                        if let Some(existing) = show.patch.get_mut(ch_id) {
                            let part_num = (existing.parts.len() + 1) as u16;
                            let _ = existing.add_part(olc_devices::PatchPart::new(part_num, addr));
                        } else if let Ok(dev) = LightingDevice::from_definition(
                            ch_id,
                            format!("Ch {ch_id}"),
                            &dim_def,
                            None,
                            Some(addr),
                        ) {
                            let _ = show.patch.add_device(dev);
                        }
                    }
                }
            }
            "GROUP" => {
                flush_section(
                    section,
                    &mut pending_group,
                    &mut pending_step,
                    &mut pending_sub,
                    &mut show,
                );
                if let Some(n) = parts.next().and_then(|s| s.parse::<u32>().ok()) {
                    section = Section::Group(n);
                    pending_group = Some(Group {
                        index: n,
                        text: String::new(),
                        channels: Vec::new(),
                    });
                }
            }
            "CUE" => {
                flush_section(
                    section,
                    &mut pending_group,
                    &mut pending_step,
                    &mut pending_sub,
                    &mut show,
                );
                if let Some(num) = parts.next().and_then(|s| s.parse::<f64>().ok()) {
                    section = Section::Cue(num);
                    pending_step = Some(Step::new(Cue::new(1, num, ""), 0.0, 0.0));
                }
            }
            "SUB" => {
                flush_section(
                    section,
                    &mut pending_group,
                    &mut pending_step,
                    &mut pending_sub,
                    &mut show,
                );
                if let Some(idx) = parts.next().and_then(|s| s.parse::<u16>().ok()) {
                    section = Section::Sub(idx);
                    pending_sub = Some(Fader {
                        index: idx,
                        fader_type: FaderType::Channels,
                        target_id: None,
                        text: format!("Sub {idx}"),
                        level: 0.0,
                        flags: FaderFlags::default(),
                    });
                }
            }
            "TEXT" => {
                let text = line[kw.len()..].trim().to_string();
                match section {
                    Section::Group(_) => {
                        if let Some(g) = &mut pending_group
                            && g.text.is_empty()
                        {
                            g.text = text;
                        }
                    }
                    Section::Cue(_) => {
                        if let Some(st) = &mut pending_step
                            && st.cue.text.is_empty()
                        {
                            st.cue.text = text;
                        }
                    }
                    Section::Sub(_) => {
                        if let Some(f) = &mut pending_sub {
                            f.text = text;
                        }
                    }
                    Section::None => {}
                }
            }
            "UP" => {
                if let Some(st) = &mut pending_step
                    && let Some(t) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    st.time_in = t;
                    if st.time_out == 0.0 {
                        st.time_out = t;
                    }
                }
            }
            "DOWN" => {
                if let Some(st) = &mut pending_step
                    && let Some(t) = parts.next().and_then(|s| s.parse::<f32>().ok())
                {
                    st.time_out = t;
                }
            }
            "WAIT" => {
                if let Some(st) = &mut pending_step {
                    st.wait = parts.next().and_then(|s| s.parse::<f32>().ok());
                }
            }
            "FOLLOW" => {
                if let Some(st) = &mut pending_step {
                    st.follow = parts.next().and_then(|s| s.parse::<f32>().ok());
                }
            }
            "LINK" => {
                if let Some(st) = &mut pending_step {
                    st.link = parts.next().and_then(|s| s.parse::<f64>().ok());
                }
            }
            "CHAN" => {
                for tok in parts {
                    if let Some((ch_s, lvl_s)) = tok.split_once('@')
                        && let (Ok(ch), Some(lvl)) = (ch_s.parse::<u32>(), parse_ascii_level(lvl_s))
                    {
                        match section {
                            Section::Group(_) => {
                                if let Some(g) = &mut pending_group {
                                    g.channels.push(ch);
                                }
                            }
                            Section::Cue(_) => {
                                if let Some(st) = &mut pending_step {
                                    st.cue.channels.insert(ch, lvl);
                                }
                            }
                            Section::Sub(_) | Section::None => {}
                        }
                    } else if let Section::Group(_) = section
                        && let Ok(ch) = tok.parse::<u32>()
                        && let Some(g) = &mut pending_group
                    {
                        g.channels.push(ch);
                    }
                }
            }
            _ => {}
        }
    }

    flush_section(
        section,
        &mut pending_group,
        &mut pending_step,
        &mut pending_sub,
        &mut show,
    );
    Ok(show)
}

/// Export a [`Lightshow`] into USITT ASCII Light Cue (`IDENT 3:0`) text format.
pub fn write_ascii(show: &Lightshow) -> String {
    let mut out = String::new();
    out.push_str("IDENT 3:0\n");
    out.push_str("MANUFACTURER MIKA\n");
    out.push_str("CONSOLE OLC\n\n");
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

PATCH 1 1@1 2@513

GROUP 1
   TEXT Face
   CHAN 1@100 2@FL

CUE 1.5
   TEXT Entree
   $$UTEXT Top → Musique à vue
   UP 3.5
   DOWN 5.0
   CHAN 1@HFF 2@50

ENDDATA
";
        let show = parse_ascii(sample).expect("parse ascii");
        assert_eq!(show.name, "Entrée Public");
        assert_eq!(show.patch.len(), 2);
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
        assert_eq!(step.cue.text, "Top → Musique à vue");
        assert!((step.time_in - 3.5).abs() < 1e-5);
        assert!((step.time_out - 5.0).abs() < 1e-5);
        assert_eq!(step.cue.channels.get(&1), Some(&1.0));
        assert!((step.cue.channels[&2] - 0.5).abs() < 1e-5);

        let exported = write_ascii(&show);
        let reparsed = parse_ascii(&exported).expect("reparse exported ascii");
        assert_eq!(reparsed.name, "Entrée Public");
        assert_eq!(
            reparsed
                .sequences
                .get(&1)
                .and_then(|s| s.find_cue(1.5))
                .map(|st| st.cue.text.as_str()),
            Some("Top → Musique à vue")
        );
    }
}
