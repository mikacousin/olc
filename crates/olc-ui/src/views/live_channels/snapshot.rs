//! Per-channel display snapshot builder, IFCB family summaries, and dynamic parameter discovery.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::Color32;
use olc_core::{CoreApp, TrackingDisplayState, TrackingEngine};
use olc_devices::FixtureType;

use crate::theme::DARK;
use crate::views::live_channels::LevelReadout;

/// Semantic source/status of an attribute family (matches legacy Eos colors).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FamilyStatus {
    #[default]
    Normal,
    Manual,
    Palette,
    Effect,
    Mib,
}

/// Compact summary for one IFCB attribute family (`Focus`, `Color`, `Beam`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilySummary {
    pub text: String,
    pub status: FamilyStatus,
    pub swatch_rgb: Option<[u8; 3]>,
}

/// Complete per-frame display snapshot for a single channel.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelSnapshot {
    pub channel: u32,
    pub fixture_name: String,
    pub address: String,
    pub gel: String,
    pub level: f32,
    pub next_level: Option<f32>,
    pub tracking_state: TrackingDisplayState,
    pub source_cue: Option<f64>,
    pub is_selected: bool,
    pub is_manual: bool,
    pub is_parked: bool,
    pub is_mib: bool,
    pub is_independent: bool,
    pub is_patched: bool,
    pub is_device: bool,
    pub active_effect: Option<u32>,
    pub focus: Option<FamilySummary>,
    pub color: Option<FamilySummary>,
    pub beam: Option<FamilySummary>,
    pub params: BTreeMap<String, f32>,
}

/// Canonical parameter order per IFCB family (matches legacy `FAMILY_PARAM_ORDER`).
pub fn family_param_order(family: &str) -> &'static [&'static str] {
    match family {
        "focus" => &["pan", "tilt"],
        "color" => &[
            "red",
            "green",
            "blue",
            "white",
            "amber",
            "lime",
            "cyan",
            "indigo",
            "magenta",
            "yellow",
            "cct",
            "color_wheel",
        ],
        "beam" => &["zoom", "focus", "iris", "strobe", "gobo", "frost", "prism"],
        _ => &[],
    }
}

/// Human-readable column header for a sub-parameter key.
pub fn param_title(key: &str) -> &'static str {
    match key {
        "pan" => "Pan",
        "tilt" => "Tilt",
        "red" => "Red",
        "green" => "Green",
        "blue" => "Blue",
        "white" => "White",
        "amber" => "Amber",
        "lime" => "Lime",
        "cyan" => "Cyan",
        "indigo" => "Indigo",
        "magenta" => "Magenta",
        "yellow" => "Yellow",
        "cct" => "CCT",
        "color_wheel" => "C.Whl",
        "zoom" => "Zoom",
        "focus" => "Focus",
        "iris" => "Iris",
        "strobe" => "Shtr",
        "gobo" => "Gobo",
        "frost" => "Frost",
        "prism" => "Prism",
        _ => "Param",
    }
}

/// Semantic foreground color for a [`FamilyStatus`].
pub fn family_status_color(status: FamilyStatus) -> Color32 {
    match status {
        FamilyStatus::Manual => DARK.manual,
        FamilyStatus::Palette => Color32::from_rgb(89, 235, 250),
        FamilyStatus::Effect => Color32::from_rgb(217, 89, 242),
        FamilyStatus::Mib => Color32::from_rgb(255, 166, 38),
        FamilyStatus::Normal => DARK.text_secondary,
    }
}

/// Format a normalized `[0.0, 1.0]` parameter value according to `readout`.
pub fn format_param_value(val: f32, readout: LevelReadout) -> String {
    let c = val.clamp(0.0, 1.0);
    match readout {
        LevelReadout::Dmx255 => format!("{}", (c * 255.0).round() as u32),
        LevelReadout::Auto | LevelReadout::Label | LevelReadout::Ref | LevelReadout::Percent => {
            format!("{:.0}", c * 100.0)
        }
    }
}

/// Discover only the sub-parameters of `family` that exist on at least one visible channel.
pub fn discover_family_params(snaps: &[ChannelSnapshot], family: &str) -> Vec<&'static str> {
    let mut present = BTreeSet::new();
    for s in snaps {
        for k in s.params.keys() {
            present.insert(k.as_str());
        }
    }
    family_param_order(family)
        .iter()
        .copied()
        .filter(|k| present.contains(*k))
        .collect()
}

/// Build [`ChannelSnapshot`]s for all `channels` once per frame.
pub fn build_channel_snapshots(
    core: &CoreApp,
    channels: &[u32],
    readout: LevelReadout,
) -> Vec<ChannelSnapshot> {
    let arbitrated = core.arbitrate();

    let (resolved_cur, resolved_mib, resolved_next) =
        if let Some(seq) = core.show.sequences.get(&core.active_sequence) {
            let cur_idx = core
                .runners
                .get(&core.active_sequence)
                .and_then(|r| r.current_step_index());
            let cur_cue = cur_idx.and_then(|i| seq.steps.get(i)).map(|s| s.cue.number);
            let next_cue = cur_idx
                .and_then(|i| seq.steps.get(i + 1))
                .or_else(|| {
                    if cur_idx.is_none() {
                        seq.steps.first()
                    } else {
                        None
                    }
                })
                .map(|s| s.cue.number);

            (
                cur_cue.map(|n| TrackingEngine::resolve(seq, n)),
                cur_cue.map(|n| TrackingEngine::resolve_with_mib(seq, n)),
                next_cue.map(|n| TrackingEngine::resolve(seq, n)),
            )
        } else {
            (None, None, None)
        };

    let mut indep_channels = BTreeSet::new();
    for (_, ind) in core.show.independents.iter() {
        indep_channels.extend(ind.channels.keys().copied());
    }

    let mut active_fx_by_ch: BTreeMap<u32, u32> = BTreeMap::new();
    for running in core.effects.active_instances() {
        for &ch in &running.instance.channels {
            active_fx_by_ch
                .entry(ch)
                .or_insert(running.instance.effect_number);
        }
    }

    channels
        .iter()
        .map(|&ch| {
            let level = arbitrated.channels.get(&ch).copied().unwrap_or(0.0);
            let track_info = resolved_cur.as_ref().and_then(|r| r.channels.get(&ch));
            let next_level = resolved_next
                .as_ref()
                .and_then(|r| r.channels.get(&ch))
                .map(|t| t.level);

            let cur_attrs = resolved_cur.as_ref().and_then(|r| r.attributes.get(&ch));
            let mib_attrs = resolved_mib.as_ref().and_then(|r| r.attributes.get(&ch));
            let is_mib = level <= 1e-6 && mib_attrs.is_some() && mib_attrs != cur_attrs;

            let dev = core.show.patch.get(ch);
            let is_patched = dev.is_some();
            let is_device =
                dev.is_some_and(|d| d.channels.len() > 1 || d.fixture_type != FixtureType::Dimmer);
            let fixture_name = dev.map_or_else(|| format!("Ch {ch}"), |d| d.name.clone());
            let gel = dev.map_or_else(String::new, |d| d.gel.clone());
            let address = dev.and_then(|d| d.parts.first()).map_or_else(
                || "-".to_string(),
                |p| format!("{}.{}", p.address.universe, p.address.address),
            );

            let active_effect = active_fx_by_ch.get(&ch).copied();
            let manual_attrs = core.live.attributes().get(&ch);

            let mut params: BTreeMap<String, f32> = BTreeMap::new();
            if let Some(attrs) = arbitrated.attributes.get(&ch) {
                for (k, &v) in attrs {
                    params.insert(k.to_ascii_lowercase(), v);
                }
            }
            // Include patched device channels not yet overridden so Table shows full capabilities
            if let Some(d) = dev {
                for c in &d.channels {
                    let key = c.label.to_ascii_lowercase();
                    params.entry(key).or_insert(c.normalized());
                }
            }

            let focus = summarize_family(
                &params,
                family_param_order("focus"),
                manual_attrs,
                active_effect,
                is_mib,
                readout,
                None,
            );
            let swatch_rgb = extract_swatch(&params);
            let color = summarize_color(
                &params,
                &gel,
                swatch_rgb,
                manual_attrs,
                active_effect,
                is_mib,
                readout,
            );
            let beam = summarize_family(
                &params,
                family_param_order("beam"),
                manual_attrs,
                active_effect,
                is_mib,
                readout,
                None,
            );

            ChannelSnapshot {
                channel: ch,
                fixture_name,
                address,
                gel,
                level,
                next_level,
                tracking_state: track_info.map_or(TrackingDisplayState::Zero, |t| t.state),
                source_cue: track_info.and_then(|t| t.source_cue),
                is_selected: core.selection.contains(ch),
                is_manual: core.live.has_manual(ch),
                is_parked: core.show.park.is_parked(ch),
                is_mib,
                is_independent: indep_channels.contains(&ch),
                is_patched,
                is_device,
                active_effect,
                focus,
                color,
                beam,
                params,
            }
        })
        .collect()
}

fn family_status_for(
    keys: &[&str],
    manual_attrs: Option<&BTreeMap<String, f32>>,
    active_effect: Option<u32>,
    is_mib: bool,
) -> FamilyStatus {
    if active_effect.is_some() {
        return FamilyStatus::Effect;
    }
    if let Some(m) = manual_attrs
        && keys.iter().any(|k| m.contains_key(*k))
    {
        return FamilyStatus::Manual;
    }
    if is_mib {
        return FamilyStatus::Mib;
    }
    FamilyStatus::Normal
}

fn summarize_family(
    params: &BTreeMap<String, f32>,
    keys: &[&str],
    manual_attrs: Option<&BTreeMap<String, f32>>,
    active_effect: Option<u32>,
    is_mib: bool,
    readout: LevelReadout,
    swatch_rgb: Option<[u8; 3]>,
) -> Option<FamilySummary> {
    let mut parts = Vec::new();
    for &k in keys {
        if let Some(&v) = params.get(k) {
            let abbr = match k {
                "pan" => "P",
                "tilt" => "T",
                "zoom" => "Z",
                "focus" => "F",
                "iris" => "I",
                "strobe" => "S",
                "gobo" => "G",
                "frost" => "Fr",
                "prism" => "Pr",
                _ => k,
            };
            parts.push(format!("{abbr}:{}", format_param_value(v, readout)));
            if parts.len() >= 2 {
                break;
            }
        }
    }
    if parts.is_empty() {
        return None;
    }
    let status = family_status_for(keys, manual_attrs, active_effect, is_mib);
    let text = match (status, active_effect, readout) {
        (
            FamilyStatus::Effect,
            Some(fx),
            LevelReadout::Auto | LevelReadout::Label | LevelReadout::Ref,
        ) => format!("FX {fx}"),
        _ => parts.join(" "),
    };
    Some(FamilySummary {
        text,
        status,
        swatch_rgb,
    })
}

fn extract_swatch(params: &BTreeMap<String, f32>) -> Option<[u8; 3]> {
    if params.contains_key("red") || params.contains_key("green") || params.contains_key("blue") {
        let r = (params.get("red").copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (params.get("green").copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (params.get("blue").copied().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        return Some([r, g, b]);
    }
    None
}

fn summarize_color(
    params: &BTreeMap<String, f32>,
    gel: &str,
    swatch_rgb: Option<[u8; 3]>,
    manual_attrs: Option<&BTreeMap<String, f32>>,
    active_effect: Option<u32>,
    is_mib: bool,
    readout: LevelReadout,
) -> Option<FamilySummary> {
    let keys = family_param_order("color");
    let status = family_status_for(keys, manual_attrs, active_effect, is_mib);
    if let Some(rgb) = swatch_rgb {
        let text = match (status, active_effect, readout) {
            (
                FamilyStatus::Effect,
                Some(fx),
                LevelReadout::Auto | LevelReadout::Label | LevelReadout::Ref,
            ) => format!("FX {fx}"),
            _ if !gel.is_empty() && matches!(readout, LevelReadout::Auto | LevelReadout::Label) => {
                gel.to_string()
            }
            _ => format!("RGB {:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
        };
        return Some(FamilySummary {
            text,
            status,
            swatch_rgb: Some(rgb),
        });
    }
    if !gel.is_empty() {
        return Some(FamilySummary {
            text: gel.to_string(),
            status,
            swatch_rgb: None,
        });
    }
    summarize_family(
        params,
        keys,
        manual_attrs,
        active_effect,
        is_mib,
        readout,
        None,
    )
}
