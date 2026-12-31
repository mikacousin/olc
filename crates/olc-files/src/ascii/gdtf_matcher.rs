//! Fuzzy fixture matching between imported console personalities and [`FixtureLibrary`].

use std::collections::BTreeSet;

use olc_devices::{FixtureDefinition, FixtureLibrary};

/// Tokenize an identifier into lowercase alphanumeric words for fuzzy matching.
fn tokenize(s: &str) -> BTreeSet<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn normalized_compact(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Match an imported fixture `(manufacturer, model, mode_name, channel_count)` against `library`.
///
/// Returns the best matching [`FixtureDefinition`] and selected mode name when the similarity
/// score meets the acceptance threshold.
pub fn match_fixture_in_library<'a>(
    library: &'a FixtureLibrary,
    manufacturer: &str,
    model: &str,
    mode_name: Option<&str>,
    channel_count: usize,
) -> Option<(&'a FixtureDefinition, String)> {
    let q_model_compact = normalized_compact(model);
    if q_model_compact.is_empty() {
        return None;
    }
    let q_mfr_compact = normalized_compact(manufacturer);
    let q_tokens = tokenize(model);
    let q_mfr_tokens = tokenize(manufacturer);

    let mut best: Option<(i32, &'a FixtureDefinition, String)> = None;

    for def in library.search("") {
        let mut score = 0_i32;
        let d_model_compact = normalized_compact(&def.model);
        let d_mfr_compact = normalized_compact(&def.manufacturer);

        if d_model_compact == q_model_compact {
            score += 100;
        } else if d_model_compact.contains(&q_model_compact)
            || q_model_compact.contains(&d_model_compact)
        {
            score += 55;
        } else {
            let d_tokens = tokenize(&def.model);
            let overlap = q_tokens.intersection(&d_tokens).count() as i32;
            let union = q_tokens.union(&d_tokens).count().max(1) as i32;
            score += (overlap * 60) / union;
        }

        if !q_mfr_compact.is_empty() {
            if d_mfr_compact == q_mfr_compact {
                score += 30;
            } else {
                let d_mfr_tokens = tokenize(&def.manufacturer);
                if q_mfr_tokens.intersection(&d_mfr_tokens).next().is_some() {
                    score += 15;
                }
            }
        }

        // Select best mode in this definition
        let chosen_mode = select_best_mode(def, mode_name, channel_count);
        if let Some((mode_ref, mode_bonus)) = chosen_mode {
            score += mode_bonus;
            if score >= 65
                && best
                    .as_ref()
                    .is_none_or(|(best_score, _, _)| score > *best_score)
            {
                best = Some((score, def, mode_ref.to_string()));
            }
        }
    }

    best.map(|(_, def, mode)| (def, mode))
}

fn select_best_mode<'a>(
    def: &'a FixtureDefinition,
    mode_name: Option<&str>,
    channel_count: usize,
) -> Option<(&'a str, i32)> {
    if def.dmx_modes.is_empty() {
        return None;
    }
    if let Some(target_mode) = mode_name
        && let Some(m) = def
            .dmx_modes
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(target_mode.trim()))
    {
        return Some((m.name.as_str(), 25));
    }
    if channel_count > 0
        && let Some(m) = def
            .dmx_modes
            .iter()
            .find(|m| usize::from(m.footprint()) == channel_count)
    {
        return Some((m.name.as_str(), 20));
    }
    let first = &def.dmx_modes[0];
    Some((first.name.as_str(), 0))
}

#[cfg(test)]
mod tests {
    use olc_devices::builtin_library;

    use super::*;

    #[test]
    fn matches_builtin_fixture_by_manufacturer_model_and_channel_count() {
        let lib = builtin_library();
        let matched = match_fixture_in_library(&lib, "Generic", "RGBW", None, 4);
        assert!(matched.is_some());
        let (def, _mode) = matched.expect("matched RGBW");
        assert!(def.model.to_ascii_lowercase().contains("rgbw"));

        assert!(
            match_fixture_in_library(&lib, "Unknown", "NonExistentModel999", None, 3).is_none()
        );
    }
}
