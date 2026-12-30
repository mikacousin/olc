//! USITT ASCII Light Cue (`IDENT 3:0`) writer with ETC Eos / OLC extensions.

use std::fmt::Write as _;

use olc_show::{CurveKind, FaderType, Lightshow, PaletteCategory};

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

    write_patch(&mut out, show);
    write_groups(&mut out, show);
    write_palettes(&mut out, show);
    write_curves(&mut out, show);
    write_effects(&mut out, show);
    write_sequences(&mut out, show);
    write_faders(&mut out, show);
    write_independents(&mut out, show);

    out.push_str("\nENDDATA\n");
    out
}

fn write_text_with_utext(out: &mut String, indent: &str, text: &str) {
    if text.is_empty() {
        return;
    }
    let _ = writeln!(out, "{indent}TEXT {text}");
    if !text.is_ascii() {
        let _ = writeln!(out, "{indent}$$UTEXT {text}");
    }
}

fn write_patch(out: &mut String, show: &Lightshow) {
    if show.patch.is_empty() {
        return;
    }
    for (id, dev) in show.patch.iter() {
        for part in &dev.parts {
            let linear =
                u32::from(part.address.universe - 1) * 512 + u32::from(part.address.address);
            let _ = writeln!(out, "PATCH 1 {id}@{linear}");
        }
    }
    out.push('\n');
}

fn write_groups(out: &mut String, show: &Lightshow) {
    for (_, g) in show.groups.iter() {
        let _ = writeln!(out, "GROUP {}", g.index);
        write_text_with_utext(out, "   ", &g.text);
        if !g.channels.is_empty() {
            out.push_str("   CHAN");
            for ch in &g.channels {
                let _ = write!(out, " {ch}@100");
            }
            out.push('\n');
        }
    }
}

fn write_palettes(out: &mut String, show: &Lightshow) {
    for (_, p) in show.palettes.iter() {
        let kw = match p.category {
            PaletteCategory::Intensity => "$IntensityPalette",
            PaletteCategory::Focus => "$FocusPalette",
            PaletteCategory::Color => "$ColorPalette",
            PaletteCategory::Beam => "$BeamPalette",
            PaletteCategory::Preset => "$Preset",
        };
        let _ = writeln!(out, "{kw} {}", p.number);
        write_text_with_utext(out, "   ", &p.text);
        if p.locked {
            out.push_str("   $$Locked\n");
        }
        if !p.channels.is_empty() {
            out.push_str("   CHAN");
            for (ch, lvl) in &p.channels {
                let pct = (lvl.clamp(0.0, 1.0) * 100.0).round() as u32;
                let _ = write!(out, " {ch}@{pct}");
            }
            out.push('\n');
        }
    }
}

fn write_curves(out: &mut String, show: &Lightshow) {
    for (_, c) in show.curves.iter() {
        // Skip built-in default curves if untouched
        if c.id == 0 {
            continue;
        }
        let _ = writeln!(out, "$Curve {}", c.id);
        write_text_with_utext(out, "   ", &c.name);
        match &c.kind {
            CurveKind::Interpolate { points } => {
                out.push_str("   $$Interpolated\n");
                write_curve_points(out, points);
            }
            CurveKind::Segments { points } => {
                out.push_str("   $$Stepped\n");
                write_curve_points(out, points);
            }
            _ => {}
        }
    }
}

fn write_curve_points(out: &mut String, points: &[(f32, f32)]) {
    if points.is_empty() {
        return;
    }
    out.push_str("   $$CurvePoint");
    for &(x, y) in points {
        let px = (x.clamp(0.0, 1.0) * 100.0).round() as u32;
        let py = (y.clamp(0.0, 1.0) * 100.0).round() as u32;
        let _ = write!(out, " {px}@{py}");
    }
    out.push('\n');
}

fn write_effects(out: &mut String, show: &Lightshow) {
    for (&id, fx) in show.effects.iter() {
        let _ = writeln!(out, "$Effect {id}");
        write_text_with_utext(out, "   ", &fx.label);
        if fx.steps.is_empty() {
            out.push_str("   $$Type 1\n");
        } else {
            out.push_str("   $$Type 5\n");
            for (i, st) in fx.steps.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "   $$Step {} {} {} {} {} 100",
                    i + 1,
                    i + 1,
                    st.in_time,
                    st.dwell_time,
                    st.out_time
                );
                if !st.channels.is_empty() {
                    out.push_str("   $$ChanList");
                    for ch in st.channels.keys() {
                        let _ = write!(out, " {ch}");
                    }
                    out.push('\n');
                }
            }
        }
        let _ = writeln!(out, "   $$EffectCycle {}", fx.cycle_time);
        let _ = writeln!(out, "   $$Grouping {}", fx.groups.max(1));
    }
}

fn write_sequences(out: &mut String, show: &Lightshow) {
    for (&seq_id, seq) in &show.sequences {
        let _ = writeln!(out, "\n$SEQUENCE {seq_id} 0");
        if !seq.text.is_empty() {
            let _ = writeln!(out, "$CueList {seq_id}");
            write_text_with_utext(out, "   ", &seq.text);
        }
        for st in &seq.steps {
            let _ = writeln!(out, "CUE {} {seq_id}", st.cue.number);
            write_text_with_utext(out, "   ", &st.cue.text);
            if st.delay_in > 0.0 {
                let _ = writeln!(out, "   UP {} {}", st.time_in, st.delay_in);
            } else {
                let _ = writeln!(out, "   UP {}", st.time_in);
            }
            if st.delay_out > 0.0 {
                let _ = writeln!(out, "   DOWN {} {}", st.time_out, st.delay_out);
            } else {
                let _ = writeln!(out, "   DOWN {}", st.time_out);
            }
            if let Some(w) = st.wait {
                let _ = writeln!(out, "   WAIT {w}");
            }
            if let Some(f) = st.follow {
                let _ = writeln!(out, "   FOLLOW {f}");
            }
            if let Some(l) = st.link {
                let _ = writeln!(out, "   $$LINK {l}");
            }
            if st.cue.is_block {
                out.push_str("   $$Block\n");
            }
            if st.cue.is_int_block {
                out.push_str("   $$IntBlock\n");
            }
            if st.cue.is_assert {
                out.push_str("   $$Assert\n");
            }
            if !st.cue.notes.is_empty() {
                let _ = writeln!(out, "   $$CueNotes {}", st.cue.notes);
            }
            for part in &st.cue.parts {
                let _ = writeln!(out, "   Part {}", part.part_number);
            }
            for (ch, lvl) in &st.cue.channels {
                let pct = (lvl.clamp(0.0, 1.0) * 100.0).round() as u32;
                let _ = writeln!(out, "   CHAN {ch}@{pct}");
            }
        }
    }
}

fn write_faders(out: &mut String, show: &Lightshow) {
    for (&page, slots) in &show.faders.pages {
        if slots.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n$MASTPAGE {page} 0 0 0");
        for (&slot, fader) in slots {
            let ftype = match fader.fader_type {
                FaderType::Preset => 1,
                FaderType::Channels => 2,
                FaderType::Sequence => 3,
                FaderType::Effect => 4,
                FaderType::FxMaster => 5,
                FaderType::Main | FaderType::None => 0,
            };
            let target = fader.target_id.unwrap_or(0);
            let _ = writeln!(
                out,
                "$MASTPAGEITEM {page} {slot} {ftype} {target} 0 0 0 255"
            );
            write_text_with_utext(out, "   ", &fader.text);
        }
    }
}

fn write_independents(out: &mut String, show: &Lightshow) {
    for (&idx, inde) in show.independents.iter() {
        let _ = writeln!(out, "\n$SPECIALFUNCTION {idx} 0 0");
        write_text_with_utext(out, "   ", &inde.text);
        if !inde.channels.is_empty() {
            out.push_str("   CHAN");
            for (ch, lvl) in &inde.channels {
                let pct = (lvl.clamp(0.0, 1.0) * 100.0).round() as u32;
                let _ = write!(out, " {ch}@{pct}");
            }
            out.push('\n');
        }
    }
}
