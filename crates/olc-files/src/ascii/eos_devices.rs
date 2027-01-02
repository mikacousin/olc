//! ETC Eos `$ParamType`, `$Personality`, and `$Patch` (3D moving-head) ASCII helpers.

use std::collections::HashMap;

use olc_devices::{
    ChannelDefinition, ChannelRange, ChannelType, DmxAddress, DmxModeDefinition, FixtureDefinition,
    FixtureType, LightingDevice, PatchPart, Resolution,
};
use olc_show::{Lightshow, PaletteCategory};

/// Dynamic `$ParamType` lookup table mapping Eos parameter ID to `(category, short_name)`.
#[derive(Debug, Default)]
pub(crate) struct EosParamTable {
    entries: HashMap<u32, (u32, String)>,
    last_id: Option<u32>,
}

impl EosParamTable {
    pub(crate) fn record_param_type(&mut self, id: u32, cat: u32, name: String) {
        self.entries.insert(id, (cat, name));
        self.last_id = Some(id);
    }

    pub(crate) fn set_short_name(&mut self, short_name: String) {
        if let Some(id) = self.last_id
            && let Some(entry) = self.entries.get_mut(&id)
        {
            entry.1 = short_name;
        }
    }

    pub(crate) fn raw_name(&self, id: u32) -> Option<&str> {
        self.entries.get(&id).map(|(_, n)| n.as_str())
    }
}

/// Parse an Eos `$$Param` value token into a numeric value or a palette reference.
///
/// Handles standard numbers, gel/library prefixed values (`GL106#65535`),
/// tracked/by-type prefixes (`t255`, `u255`), and palette refs (`IP1`, `FP2`, `CP3`, `BP4`, `PR5`).
pub(crate) fn parse_eos_param_token(token: &str) -> (Option<f32>, Option<(PaletteCategory, f64)>) {
    let tok = token.trim();
    if tok.is_empty() {
        return (None, None);
    }
    let lower = tok.to_ascii_lowercase();
    for (prefix, cat) in [
        ("ip", PaletteCategory::Intensity),
        ("fp", PaletteCategory::Focus),
        ("cp", PaletteCategory::Color),
        ("bp", PaletteCategory::Beam),
        ("pr", PaletteCategory::Preset),
    ] {
        if let Some(rest) = lower.strip_prefix(prefix)
            && let Ok(num) = rest.parse::<f64>()
        {
            return (None, Some((cat, num.max(0.0))));
        }
    }
    if let Some((_, raw_part)) = lower.rsplit_once('#') {
        return (raw_part.parse::<f32>().ok(), None);
    }
    if (lower.starts_with('t') || lower.starts_with('u')) && lower.len() > 1 {
        return (lower[1..].parse::<f32>().ok(), None);
    }
    (lower.parse::<f32>().ok(), None)
}

/// Map an Eos parameter ID (using `$ParamType` when available) to an OLC attribute key.
pub(crate) fn eos_param_id_to_attr(param_id: u32, table: &EosParamTable) -> Option<String> {
    if let Some(raw) = table.raw_name(param_id) {
        let key = normalize_eos_param_name(raw);
        if !key.is_empty() {
            return Some(key);
        }
    }
    let fallback = match param_id {
        1 => "intensity",
        2 => "pan",
        3 => "tilt",
        7 => "hue",
        8 => "saturation",
        9 => "cyan",
        10 => "magenta",
        11 => "yellow",
        12 => "red",
        13 => "green",
        14 => "blue",
        15 => "white",
        16 => "amber",
        17 => "lime",
        51 => "color_temp",
        73 => "iris",
        76 => "strobe",
        78 => "zoom",
        79 => "focus",
        _ => return None,
    };
    Some(fallback.to_string())
}

fn normalize_eos_param_name(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match lower.as_str() {
        "intens" | "intensity" => "intensity".to_string(),
        "pan" => "pan".to_string(),
        "tilt" => "tilt".to_string(),
        "red" => "red".to_string(),
        "green" => "green".to_string(),
        "blue" => "blue".to_string(),
        "white" => "white".to_string(),
        "amber" => "amber".to_string(),
        "lime" => "lime".to_string(),
        "cyan" => "cyan".to_string(),
        "indigo" => "indigo".to_string(),
        "magenta" => "magenta".to_string(),
        "yellow" => "yellow".to_string(),
        "color_select" | "color_wheel" => "color_wheel".to_string(),
        "gobo_select" | "gobo" => "gobo".to_string(),
        "shutter_strobe" | "strobe" => "strobe".to_string(),
        "zoom" => "zoom".to_string(),
        "edge" | "focus" => "focus".to_string(),
        "iris" => "iris".to_string(),
        "beam_fx_select" | "prism" => "prism".to_string(),
        "diffusion" | "frost" => "frost".to_string(),
        "_macros" | "macro" => "macro".to_string(),
        "fixture_global_reset" | "reset" => "reset".to_string(),
        "color_temperature" | "cto" | "color_temp" => "color_temp".to_string(),
        other => other.to_string(),
    }
}

fn attr_to_channel_type(attr: &str) -> ChannelType {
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
        "gobo" => ChannelType::GoboWheel,
        "strobe" => ChannelType::Strobe,
        "zoom" => ChannelType::Zoom,
        "focus" => ChannelType::Focus,
        "iris" => ChannelType::Iris,
        "prism" => ChannelType::Prism,
        "frost" => ChannelType::Frost,
        "macro" => ChannelType::Macro,
        "reset" => ChannelType::Reset,
        "color_temp" => ChannelType::ColorTemp,
        _ => ChannelType::Generic,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RawPersChan {
    pub param_id: u32,
    pub size_bytes: u8,
    pub coarse_offset_1based: u16,
    pub default_raw: f32,
    pub ranges: Vec<ChannelRange>,
}

#[derive(Debug, Clone)]
pub(crate) struct RawPersonality {
    pub id: u32,
    pub manufacturer: String,
    pub model: String,
    pub footprint: u16,
    pub channels: Vec<RawPersChan>,
    pub has_virtual_intensity: bool,
}

impl RawPersonality {
    pub(crate) fn new(id: u32) -> Self {
        Self {
            id,
            manufacturer: "Generic".to_string(),
            model: format!("Personality {id}"),
            footprint: 0,
            channels: Vec::new(),
            has_virtual_intensity: false,
        }
    }

    pub(crate) fn to_fixture_definition(&self, table: &EosParamTable) -> FixtureDefinition {
        let mut channels = Vec::with_capacity(self.channels.len());
        let mut has_pan_tilt = false;
        let mut has_color = false;
        let mut has_strobe = false;

        for ch in &self.channels {
            let attr = eos_param_id_to_attr(ch.param_id, table)
                .unwrap_or_else(|| format!("param_{}", ch.param_id));
            let ctype = attr_to_channel_type(&attr);
            if ctype.is_position() {
                has_pan_tilt = true;
            }
            if ctype.is_color() {
                has_color = true;
            }
            if ctype == ChannelType::Strobe {
                has_strobe = true;
            }
            let resolution = if ch.size_bytes >= 2 {
                Resolution::Bits16
            } else {
                Resolution::Bits8
            };
            let max_raw = if ch.size_bytes >= 2 { 65535.0 } else { 255.0 };
            let default_value = (ch.default_raw / max_raw).clamp(0.0, 1.0);
            channels.push(ChannelDefinition {
                channel_type: ctype,
                offset: ch.coarse_offset_1based.saturating_sub(1),
                fine_offset: None,
                label: attr,
                resolution,
                default_value,
                highlight_value: if ctype == ChannelType::Intensity {
                    1.0
                } else {
                    default_value
                },
                ranges: ch.ranges.clone(),
            });
        }

        let fixture_type = if has_pan_tilt {
            FixtureType::MovingHead
        } else if has_color {
            FixtureType::LedPar
        } else if has_strobe && channels.len() <= 4 {
            FixtureType::Strobe
        } else if channels.len() == 1
            && channels
                .first()
                .is_some_and(|c| c.channel_type == ChannelType::Intensity)
        {
            FixtureType::Dimmer
        } else {
            FixtureType::Generic
        };

        let footprint_desc = if self.footprint > 0 {
            format!("{}ch", self.footprint)
        } else {
            "Standard".to_string()
        };

        FixtureDefinition {
            manufacturer: self.manufacturer.clone(),
            model: self.model.clone(),
            fixture_type,
            dmx_modes: vec![DmxModeDefinition {
                name: footprint_desc.clone(),
                description: format!("Imported from Eos Personality {}", self.id),
                channels,
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 25.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RawPatchDevice {
    pub channel: u32,
    pub pers_id: u32,
    pub dmx_linear: u32,
    pub part_number: u16,
    pub pers_name: Option<String>,
    pub position: [f32; 3],
    pub orientation: [f32; 3],
    pub gel: String,
    pub proportion: f32,
    pub curve_id: u16,
    pub options_mask: i32,
}

impl RawPatchDevice {
    pub(crate) fn new(channel: u32, pers_id: u32, dmx_linear: u32, part_number: u16) -> Self {
        Self {
            channel,
            pers_id,
            dmx_linear,
            part_number: part_number.max(1),
            pers_name: None,
            position: [0.0, 0.0, 0.0],
            orientation: [0.0, 0.0, 0.0],
            gel: String::new(),
            proportion: 1.0,
            curve_id: 0,
            options_mask: 0,
        }
    }
}

pub(crate) fn address_from_linear_dmx(linear_1_based: u32) -> Option<DmxAddress> {
    if linear_1_based == 0 {
        return None;
    }
    let zero = linear_1_based - 1;
    let universe = u16::try_from(zero / 512 + 1).ok()?;
    let slot = u16::try_from(zero % 512 + 1).ok()?;
    DmxAddress::new(universe, slot).ok()
}

/// Finalize Eos `$Personality` + `$Patch` records into `show.patch`.
pub(crate) fn finalize_eos_devices(
    show: &mut Lightshow,
    personalities: &HashMap<u32, RawPersonality>,
    patches: &[RawPatchDevice],
    param_table: &EosParamTable,
) {
    let mut defs: HashMap<u32, FixtureDefinition> = HashMap::new();
    for (&pid, raw) in personalities {
        defs.insert(pid, raw.to_fixture_definition(param_table));
    }
    let mut upgraded_channels = std::collections::HashSet::new();

    for rp in patches {
        let Some(addr) = address_from_linear_dmx(rp.dmx_linear) else {
            continue;
        };
        let Some(def) = defs.get(&rp.pers_id) else {
            continue;
        };
        let mode_name = def.default_mode().map(|m| m.name.as_str());

        if let Some(existing) = show.patch.get_mut(rp.channel) {
            // If previously created as generic Dimmer by `PATCH`, upgrade definition once
            let is_placeholder_dimmer = !upgraded_channels.contains(&rp.channel)
                && existing.manufacturer == "Generic"
                && existing.model == "Dimmer";
            if is_placeholder_dimmer {
                upgraded_channels.insert(rp.channel);
                let mut prev_parts = std::mem::take(&mut existing.parts);
                if let Ok(mut upgraded) = LightingDevice::from_definition(
                    rp.channel,
                    rp.pers_name
                        .clone()
                        .unwrap_or_else(|| format!("{} {}", def.manufacturer, def.model)),
                    def,
                    mode_name,
                    Some(addr),
                ) {
                    upgraded.position = rp.position;
                    upgraded.orientation = rp.orientation;
                    if !rp.gel.is_empty() {
                        upgraded.gel.clone_from(&rp.gel);
                    }
                    if let Some(first) = upgraded.parts.first_mut() {
                        first.part_number = rp.part_number.max(1);
                        first.proportion = rp.proportion;
                        first.curve_id = rp.curve_id;
                    }
                    for mut old in prev_parts.drain(..) {
                        if old.address != addr {
                            if upgraded
                                .parts
                                .iter()
                                .any(|p| p.part_number == old.part_number)
                            {
                                old.part_number = upgraded
                                    .parts
                                    .iter()
                                    .map(|p| p.part_number)
                                    .max()
                                    .map_or(1, |m| m + 1);
                            }
                            let _ = upgraded.add_part(old);
                        }
                    }
                    *existing = upgraded;
                }
            } else {
                // Multipatch part or metadata enrichment on existing device
                if existing.position == [0.0, 0.0, 0.0] && rp.position != [0.0, 0.0, 0.0] {
                    existing.position = rp.position;
                }
                if existing.orientation == [0.0, 0.0, 0.0] && rp.orientation != [0.0, 0.0, 0.0] {
                    existing.orientation = rp.orientation;
                }
                if existing.gel.is_empty() && !rp.gel.is_empty() {
                    existing.gel.clone_from(&rp.gel);
                }
                if !existing.parts.iter().any(|p| p.address == addr) {
                    let next_num = existing
                        .parts
                        .iter()
                        .map(|p| p.part_number)
                        .max()
                        .map_or(1, |m| m + 1);
                    let mut part = PatchPart::new(next_num, addr);
                    part.proportion = rp.proportion;
                    part.curve_id = rp.curve_id;
                    let _ = existing.add_part(part);
                }
            }
        } else if let Ok(mut dev) = LightingDevice::from_definition(
            rp.channel,
            rp.pers_name
                .clone()
                .unwrap_or_else(|| format!("{} {}", def.manufacturer, def.model)),
            def,
            mode_name,
            Some(addr),
        ) {
            dev.position = rp.position;
            dev.orientation = rp.orientation;
            dev.gel.clone_from(&rp.gel);
            dev.invert_pan = (rp.options_mask & 1) != 0;
            dev.invert_tilt = (rp.options_mask & 2) != 0;
            dev.swap_pan_tilt = (rp.options_mask & 4) != 0;
            if let Some(first) = dev.parts.first_mut() {
                first.part_number = rp.part_number;
                first.proportion = rp.proportion;
                first.curve_id = rp.curve_id;
            }
            let _ = show.patch.add_device(dev);
        }
    }
}
