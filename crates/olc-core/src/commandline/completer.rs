//! Context-aware Eos command-line keyword autocompletion.

const EOS_KEYWORDS: &[&str] = &[
    "ADDRESS",
    "ALL",
    "ASSERT",
    "AT",
    "BACK",
    "BEAM",
    "BLIND",
    "BLOCK",
    "BP",
    "CHANNEL",
    "CHECK",
    "CLEAR",
    "COLOR",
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
    "GOTO",
    "GROUP",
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
    "QONLY",
    "RECORD",
    "RELEASE",
    "REMDIM",
    "SEQUENCE",
    "SNEAK",
    "STOP",
    "STROBE",
    "SUB",
    "THRU",
    "TILT",
    "TIME",
    "TO",
    "UNBLOCK",
    "UNPARK",
    "UNPATCH",
    "UPDATE",
    "WAIT",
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

    EOS_KEYWORDS
        .iter()
        .filter(|kw| kw.starts_with(&partial) && **kw != partial)
        .map(|kw| (*kw).to_string())
        .collect()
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
