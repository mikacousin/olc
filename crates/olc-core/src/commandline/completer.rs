//! Context-aware Eos command-line keyword autocompletion.

use crate::commandline::parser::expected_tokens_for_input;

const EOS_KEYWORDS: &[&str] = &[
    "ADDRESS",
    "ALL",
    "ASSERT",
    "AT",
    "BACK",
    "BEAM",
    "BLIND",
    "BLOCK",
    "BLOCKS",
    "BP",
    "BY",
    "CCT",
    "CHANNEL",
    "CHECK",
    "CLEAR",
    "COLOR",
    "COLOR_WHEEL",
    "COPY",
    "CP",
    "CUE",
    "CUEONLY",
    "CURVE",
    "DELAY",
    "DELETE",
    "EFFECT",
    "EVEN",
    "FOCUS",
    "FOLLOW",
    "FP",
    "FULL",
    "GO",
    "GOBO",
    "GOBO_WHEEL",
    "GOTO",
    "GROUP",
    "GROUPS",
    "HIGHLIGHT",
    "HOME",
    "INDEPENDENT",
    "INTENSITY",
    "IP",
    "IRIS",
    "LABEL",
    "LAST",
    "LINK",
    "LIVE",
    "LOCATE",
    "MIB",
    "MOVE",
    "NEXT",
    "ODD",
    "ONLY",
    "OUT",
    "PALETTE",
    "PAN",
    "PARK",
    "PART",
    "PATCH",
    "PAUSE",
    "PRESET",
    "PRISM",
    "QONLY",
    "RATE",
    "RECORD",
    "RELEASE",
    "REMDIM",
    "SELECTIVE",
    "SEQUENCE",
    "SIZE",
    "SNEAK",
    "STOP",
    "STROBE",
    "SUB",
    "THRU",
    "TILT",
    "TIME",
    "TO",
    "TYPE",
    "UNBLOCK",
    "UNIVERSAL",
    "UNPARK",
    "UNPATCH",
    "UPDATE",
    "WAIT",
    "WINGS",
    "ZOOM",
];

/// Return matching Eos keyword completions for the trailing token in `input`.
pub fn complete_command(input: &str) -> Vec<String> {
    let trimmed_start = input.trim_start();
    if trimmed_start.is_empty() {
        return vec![
            "CHANNEL".into(),
            "RECORD".into(),
            "CUE".into(),
            "GROUP".into(),
            "GO".into(),
            "BLIND".into(),
            "LIVE".into(),
        ];
    }

    if input.ends_with(char::is_whitespace) {
        let last_word = trimmed_start
            .split_whitespace()
            .last()
            .unwrap_or("")
            .to_ascii_uppercase();
        return match last_word.as_str() {
            "RECORD" => vec!["CUE".into(), "GROUP".into()],
            "CUE" => vec![
                "TIME".into(),
                "LABEL".into(),
                "PART".into(),
                "FOLLOW".into(),
            ],
            "UPDATE" => vec!["CUE".into(), "QONLY".into()],
            "SNEAK" => vec!["TIME".into()],
            "BLIND" => vec!["CUE".into()],
            "CHANNEL" | "CHAN" => vec!["CHECK".into(), "THRU".into(), "AT".into()],
            "TIME" => vec![
                "FOLLOW".into(),
                "WAIT".into(),
                "LINK".into(),
                "LABEL".into(),
            ],
            _ => Vec::new(),
        };
    }

    let partial = trimmed_start
        .split_whitespace()
        .last()
        .unwrap_or("")
        .to_ascii_uppercase();
    if partial.is_empty() || partial.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Vec::new();
    }

    let expected = expected_tokens_for_input(input);
    let mut matches: Vec<String> = expected
        .iter()
        .filter_map(|e| e.keyword_str())
        .filter(|kw| kw.starts_with(&partial) && *kw != partial)
        .map(str::to_string)
        .collect();
    for kw in EOS_KEYWORDS {
        if kw.starts_with(&partial) && *kw != partial && !matches.iter().any(|m| m == kw) {
            matches.push((*kw).to_string());
        }
    }
    matches
}

/// Context-aware completion combining static keywords with dynamic IDs from `show`.
pub fn complete_command_for_show(input: &str, show: &olc_show::Lightshow) -> Vec<String> {
    let mut out = complete_command(input);
    if input.ends_with(char::is_whitespace) {
        let last_word = input
            .split_whitespace()
            .last()
            .unwrap_or("")
            .to_ascii_uppercase();
        match last_word.as_str() {
            "CUE" | "GOTO" => {
                if let Some(seq) = show.sequences.values().next() {
                    for s in seq.steps.iter().take(12) {
                        let c = format!("{}", s.cue.number);
                        if !out.contains(&c) {
                            out.push(c);
                        }
                    }
                }
            }
            "GROUP" => {
                for (&id, _) in show.groups.iter().take(12) {
                    let g = id.to_string();
                    if !out.contains(&g) {
                        out.push(g);
                    }
                }
            }
            "EFFECT" | "FX" => {
                for (&id, _) in show.effects.iter().take(12) {
                    let fx = id.to_string();
                    if !out.contains(&fx) {
                        out.push(fx);
                    }
                }
            }
            "IP" | "FP" | "CP" | "BP" | "PRESET" | "PR" => {
                let cat = match last_word.as_str() {
                    "IP" => olc_show::PaletteCategory::Intensity,
                    "FP" => olc_show::PaletteCategory::Focus,
                    "CP" => olc_show::PaletteCategory::Color,
                    "BP" => olc_show::PaletteCategory::Beam,
                    _ => olc_show::PaletteCategory::Preset,
                };
                for p in show.palettes.list_category(cat).into_iter().take(12) {
                    let num = p.number.to_string();
                    if !out.contains(&num) {
                        out.push(num);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_partial_and_contextual_keywords() {
        let rec = complete_command("REC");
        assert!(rec.contains(&"RECORD".to_string()));

        let after_sneak = complete_command("SNEAK ");
        assert_eq!(after_sneak, vec!["TIME".to_string()]);

        let after_cue = complete_command("1 THRU 4 ");
        assert!(after_cue.is_empty());
    }
}
