//! Internal DIN SPEC 15800 (GDTF) `description.xml` parser built on `quick-xml`.

use std::collections::BTreeMap;

use olc_devices::{
    ChannelDefinition, ChannelRange, ChannelType, DmxModeDefinition, FixtureDefinition,
    FixtureType, Resolution,
};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::FileError;
use crate::mvr::cie_xyy_to_hex;
use crate::zip_reader::ZipArchive;

/// Single slot inside a GDTF color/gobo/prism [`GdtfWheel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GdtfWheelSlot {
    pub name: String,
    pub color_hex: Option<String>,
    pub media_file: Option<String>,
}

/// GDTF physical wheel (`<Wheel>`) containing ordered [`GdtfWheelSlot`] entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GdtfWheel {
    pub name: String,
    pub slots: Vec<GdtfWheelSlot>,
}

/// Full GDTF parse result including wheels, embedded media files, and synthetic VW flag.
#[derive(Debug, Clone, PartialEq)]
pub struct GdtfParsed {
    pub definition: FixtureDefinition,
    pub wheels: Vec<GdtfWheel>,
    pub media_files: BTreeMap<String, Vec<u8>>,
    pub is_synthetic_vw: bool,
}

/// Map a standard GDTF `Attribute` name to [`ChannelType`].
pub fn map_gdtf_attribute(attr: &str) -> ChannelType {
    let lower = attr.trim().to_ascii_lowercase();
    if lower == "dimmer" {
        ChannelType::Intensity
    } else if lower == "pan" {
        ChannelType::Pan
    } else if lower == "tilt" {
        ChannelType::Tilt
    } else if lower == "coloradd_r" || lower == "red" {
        ChannelType::Red
    } else if lower == "coloradd_g" || lower == "green" {
        ChannelType::Green
    } else if lower == "coloradd_b" || lower == "blue" {
        ChannelType::Blue
    } else if lower == "coloradd_w" || lower == "white" || lower == "coloradd_ww" {
        ChannelType::White
    } else if lower == "coloradd_ry" || lower == "amber" {
        ChannelType::Amber
    } else if lower == "coloradd_gy" || lower == "lime" {
        ChannelType::Lime
    } else if lower == "colorsub_c" || lower == "cyan" {
        ChannelType::Cyan
    } else if lower == "colorsub_m" || lower == "magenta" {
        ChannelType::Magenta
    } else if lower == "colorsub_y" || lower == "yellow" {
        ChannelType::Yellow
    } else if lower.starts_with("color") && !lower.contains("temp") {
        ChannelType::ColorWheel
    } else if lower.starts_with("gobo") {
        ChannelType::GoboWheel
    } else if lower.contains("strobeduration") {
        ChannelType::StrobeDuration
    } else if lower.starts_with("shutter") || lower.contains("strobe") {
        ChannelType::Strobe
    } else if lower == "zoom" {
        ChannelType::Zoom
    } else if lower.starts_with("focus") {
        ChannelType::Focus
    } else if lower == "iris" {
        ChannelType::Iris
    } else if lower.starts_with("prism") {
        ChannelType::Prism
    } else if lower.starts_with("frost") {
        ChannelType::Frost
    } else if lower.contains("cto") || lower.contains("ctc") || lower.contains("colortemp") {
        ChannelType::ColorTemp
    } else {
        ChannelType::Generic
    }
}

/// Parse a GDTF DMX value string such as `"0/1"`, `"32768/2"`, or `"8388608/3"` into `(u8_msb, Resolution)`.
pub fn parse_gdtf_dmx_value(raw: &str) -> (u8, Resolution) {
    let mut parts = raw.trim().split('/');
    let val = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let byte_count = parts.next().and_then(|s| s.parse::<u8>().ok()).unwrap_or(1);
    match byte_count {
        2 => (((val >> 8) & 0xFF) as u8, Resolution::Bits16),
        3 => (((val >> 16) & 0xFF) as u8, Resolution::Bits24),
        _ => ((val & 0xFF) as u8, Resolution::Bits8),
    }
}

fn attr_str(e: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == key {
            return attr
                .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                .ok()
                .map(|v| v.into_owned());
        }
    }
    None
}

fn parse_offsets(raw: &str) -> (u16, Resolution) {
    let nums: Vec<u16> = raw
        .split(',')
        .filter_map(|s| s.trim().parse::<u16>().ok())
        .filter(|&n| n >= 1)
        .collect();
    let Some(&first) = nums.first() else {
        return (0, Resolution::Bits8);
    };
    let res = match nums.len() {
        2 => Resolution::Bits16,
        3 => Resolution::Bits24,
        _ => Resolution::Bits8,
    };
    (first - 1, res)
}

fn infer_fixture_type(modes: &[DmxModeDefinition]) -> FixtureType {
    let has_pan_tilt = modes.iter().any(|m| {
        m.channels
            .iter()
            .any(|c| matches!(c.channel_type, ChannelType::Pan | ChannelType::Tilt))
    });
    if has_pan_tilt {
        return FixtureType::MovingHead;
    }
    let has_rgb = modes.iter().any(|m| {
        m.channels.iter().any(|c| {
            matches!(
                c.channel_type,
                ChannelType::Red | ChannelType::Green | ChannelType::Blue
            )
        })
    });
    if has_rgb {
        return FixtureType::LedPar;
    }
    let is_single_dimmer = modes.first().is_some_and(|m| {
        m.channels.len() == 1 && m.channels[0].channel_type == ChannelType::Intensity
    });
    if is_single_dimmer {
        FixtureType::Dimmer
    } else {
        FixtureType::Generic
    }
}

/// Parse a GDTF `description.xml` string into a [`FixtureDefinition`].
pub fn parse_gdtf_xml(xml: &str) -> Result<FixtureDefinition, FileError> {
    parse_gdtf_full_xml(xml).map(|p| p.definition)
}

/// Parse a GDTF `description.xml` string into a full [`GdtfParsed`] (definition, wheels, beam angle).
pub fn parse_gdtf_full_xml(xml: &str) -> Result<GdtfParsed, FileError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut manufacturer = "Generic".to_string();
    let mut model = "GDTF Fixture".to_string();
    let mut modes: Vec<DmxModeDefinition> = Vec::new();
    let mut wheels: Vec<GdtfWheel> = Vec::new();
    let mut beam_angle: Option<f32> = None;

    let mut cur_wheel: Option<GdtfWheel> = None;
    let mut cur_mode: Option<DmxModeDefinition> = None;
    let mut cur_chan: Option<ChannelDefinition> = None;
    let mut cur_chan_geom: Option<String> = None;
    let mut cur_chan_virtual = false;
    let mut geom_refs: Vec<(String, String, u16)> = Vec::new();
    let mut cur_geom_ref: Option<(String, String, u16)> = None;
    let mut mode_chan_geoms: Vec<Option<String>> = Vec::new();

    let push_slot = |wheel: &mut GdtfWheel, e: &BytesStart<'_>| {
        let name = attr_str(e, b"Name").unwrap_or_else(|| "Slot".into());
        let color_hex = attr_str(e, b"Color").and_then(|c| cie_xyy_to_hex(&c));
        let media_file = attr_str(e, b"MediaFileName").filter(|s| !s.trim().is_empty());
        wheel.slots.push(GdtfWheelSlot {
            name,
            color_hex,
            media_file,
        });
    };

    let push_fn_or_set = |ch: &mut ChannelDefinition, e: &BytesStart<'_>, is_set: bool| {
        let label = if is_set {
            attr_str(e, b"Name")
        } else {
            attr_str(e, b"Attribute").or_else(|| attr_str(e, b"Name"))
        };
        let Some(name) = label else {
            return;
        };
        if !is_set {
            if ch.channel_type == ChannelType::Generic {
                ch.channel_type = map_gdtf_attribute(&name);
            }
            if ch.label.is_empty() {
                ch.label.clone_from(&name);
            }
        }
        let dmx_from = attr_str(e, b"DMXFrom").map_or(0, |s| parse_gdtf_dmx_value(&s).0);
        let physical_from = attr_str(e, b"PhysicalFrom").and_then(|s| s.parse::<f32>().ok());
        let physical_to = attr_str(e, b"PhysicalTo").and_then(|s| s.parse::<f32>().ok());
        if let Some(prev) = ch.ranges.last_mut()
            && dmx_from > prev.dmx_from
        {
            prev.dmx_to = dmx_from.saturating_sub(1);
        }
        ch.ranges.push(ChannelRange {
            dmx_from,
            dmx_to: 255,
            name,
            physical_from,
            physical_to,
            ..Default::default()
        });
    };

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"FixtureType" => {
                    if let Some(m) = attr_str(e, b"Manufacturer") {
                        manufacturer = m;
                    }
                    if let Some(n) = attr_str(e, b"LongName").or_else(|| attr_str(e, b"Name")) {
                        model = n;
                    }
                }
                b"Wheel" => {
                    cur_wheel = Some(GdtfWheel {
                        name: attr_str(e, b"Name").unwrap_or_else(|| "Wheel".into()),
                        slots: Vec::new(),
                    });
                }
                b"Slot" => {
                    if let Some(w) = &mut cur_wheel {
                        push_slot(w, e);
                    }
                }
                b"Beam" => {
                    if beam_angle.is_none()
                        && let Some(ba) =
                            attr_str(e, b"BeamAngle").and_then(|s| s.parse::<f32>().ok())
                    {
                        beam_angle = Some(ba.clamp(1.0, 179.0));
                    }
                }
                b"DMXMode" => {
                    let name = attr_str(e, b"Name").unwrap_or_else(|| "Default".into());
                    let desc = attr_str(e, b"Description").unwrap_or_default();
                    cur_mode = Some(DmxModeDefinition {
                        name,
                        description: desc,
                        channels: Vec::new(),
                    });
                    mode_chan_geoms.clear();
                }
                b"GeometryReference" => {
                    let name = attr_str(e, b"Name").unwrap_or_else(|| "Cell".into());
                    let geom = attr_str(e, b"Geometry").unwrap_or_default();
                    cur_geom_ref = Some((name, geom, 1));
                }
                b"Break" => {
                    if let Some((_, _, ref mut dmx_off)) = cur_geom_ref
                        && let Some(off) =
                            attr_str(e, b"DMXOffset").and_then(|s| s.parse::<u16>().ok())
                    {
                        *dmx_off = off.max(1);
                    }
                }
                b"DMXChannel" => {
                    let raw_off = attr_str(e, b"Offset").unwrap_or_default();
                    cur_chan_virtual = raw_off.trim().is_empty();
                    cur_chan_geom = attr_str(e, b"Geometry");
                    let (offset, resolution) = if cur_chan_virtual {
                        (0, Resolution::Bits8)
                    } else {
                        parse_offsets(&raw_off)
                    };
                    let (default_u8, _) = attr_str(e, b"Default")
                        .map_or((0, Resolution::Bits8), |s| parse_gdtf_dmx_value(&s));
                    cur_chan = Some(ChannelDefinition {
                        channel_type: ChannelType::Generic,
                        offset,
                        fine_offset: None,
                        label: String::new(),
                        resolution,
                        default_value: f32::from(default_u8) / 255.0,
                        highlight_value: 1.0,
                        ranges: Vec::new(),
                    });
                }
                b"ChannelFunction" => {
                    if let Some(ch) = &mut cur_chan {
                        push_fn_or_set(ch, e, false);
                    }
                }
                b"ChannelSet" => {
                    if let Some(ch) = &mut cur_chan {
                        push_fn_or_set(ch, e, true);
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"Slot" => {
                    if let Some(w) = &mut cur_wheel {
                        push_slot(w, e);
                    }
                }
                b"Beam" => {
                    if beam_angle.is_none()
                        && let Some(ba) =
                            attr_str(e, b"BeamAngle").and_then(|s| s.parse::<f32>().ok())
                    {
                        beam_angle = Some(ba.clamp(1.0, 179.0));
                    }
                }
                b"Break" => {
                    if let Some((_, _, ref mut dmx_off)) = cur_geom_ref
                        && let Some(off) =
                            attr_str(e, b"DMXOffset").and_then(|s| s.parse::<u16>().ok())
                    {
                        *dmx_off = off.max(1);
                    }
                }
                b"DMXChannel" => {
                    let raw_off = attr_str(e, b"Offset").unwrap_or_default();
                    if !raw_off.trim().is_empty()
                        && let Some(mode) = &mut cur_mode
                    {
                        let (offset, resolution) = parse_offsets(&raw_off);
                        let (default_u8, _) = attr_str(e, b"Default")
                            .map_or((0, Resolution::Bits8), |s| parse_gdtf_dmx_value(&s));
                        mode.channels.push(ChannelDefinition {
                            channel_type: ChannelType::Generic,
                            offset,
                            fine_offset: None,
                            label: format!("Ch {}", offset + 1),
                            resolution,
                            default_value: f32::from(default_u8) / 255.0,
                            highlight_value: 1.0,
                            ranges: Vec::new(),
                        });
                        mode_chan_geoms.push(attr_str(e, b"Geometry"));
                    }
                }
                b"ChannelFunction" => {
                    if let Some(ch) = &mut cur_chan {
                        push_fn_or_set(ch, e, false);
                    }
                }
                b"ChannelSet" => {
                    if let Some(ch) = &mut cur_chan {
                        push_fn_or_set(ch, e, true);
                    }
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.name().as_ref() {
                b"Wheel" => {
                    if let Some(w) = cur_wheel.take() {
                        wheels.push(w);
                    }
                }
                b"GeometryReference" => {
                    if let Some(gr) = cur_geom_ref.take() {
                        geom_refs.push(gr);
                    }
                }
                b"DMXChannel" => {
                    if let (Some(mode), Some(mut ch)) = (&mut cur_mode, cur_chan.take())
                        && !cur_chan_virtual
                    {
                        if ch.label.is_empty() {
                            ch.label = format!("Ch {}", ch.offset + 1);
                        }
                        mode.channels.push(ch);
                        mode_chan_geoms.push(cur_chan_geom.take());
                    } else {
                        cur_chan_geom = None;
                    }
                    cur_chan_virtual = false;
                }
                b"DMXMode" => {
                    if let Some(mut mode) = cur_mode.take() {
                        if geom_refs.len() > 1 {
                            expand_geometry_references(&mut mode, &mode_chan_geoms, &geom_refs);
                        }
                        modes.push(mode);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(FileError::InvalidFormat(format!("GDTF XML error: {err}")));
            }
            _ => {}
        }
        buf.clear();
    }

    let is_synthetic_vw = manufacturer.eq_ignore_ascii_case("Custom")
        || model.contains("Fresnel")
        || model.contains("PAR64")
        || model.contains("PC_");
    let fixture_type = infer_fixture_type(&modes);
    Ok(GdtfParsed {
        definition: FixtureDefinition {
            manufacturer,
            model,
            fixture_type,
            dmx_modes: modes,
            notes: "Imported from GDTF".into(),
            is_builtin: false,
            default_beam_angle: beam_angle.unwrap_or(25.0),
            default_beam_ratio: 0.7,
            color_profile: None,
        },
        wheels,
        media_files: BTreeMap::new(),
        is_synthetic_vw,
    })
}

fn expand_geometry_references(
    mode: &mut DmxModeDefinition,
    chan_geoms: &[Option<String>],
    geom_refs: &[(String, String, u16)],
) {
    let mut expanded = Vec::new();
    let mut handled_geoms = std::collections::BTreeSet::new();

    for (ref_name, target_geom, dmx_offset_1based) in geom_refs {
        let base_shift = dmx_offset_1based.saturating_sub(1);
        for (ch, ch_geom) in mode.channels.iter().zip(chan_geoms.iter()) {
            if ch_geom.as_deref() == Some(target_geom.as_str()) {
                handled_geoms.insert(target_geom.clone());
                let mut cloned = ch.clone();
                cloned.offset = ch.offset.saturating_add(base_shift);
                cloned.label = format!("{ref_name} {}", ch.label);
                expanded.push(cloned);
            }
        }
    }

    if expanded.is_empty() {
        return;
    }

    let mut merged = Vec::new();
    for (ch, ch_geom) in mode.channels.iter().zip(chan_geoms.iter()) {
        if ch_geom
            .as_deref()
            .is_none_or(|g| !handled_geoms.contains(g))
        {
            merged.push(ch.clone());
        }
    }
    merged.extend(expanded);
    merged.sort_by_key(|c| c.offset);
    mode.channels = merged;
}

/// Parse a `.gdtf` ZIP archive from raw bytes (`description.xml` inside the archive).
pub fn parse_gdtf_bytes(archive_bytes: &[u8]) -> Result<FixtureDefinition, FileError> {
    parse_gdtf_full_bytes(archive_bytes).map(|p| p.definition)
}

/// Parse a `.gdtf` ZIP archive into [`GdtfParsed`] including wheels and embedded `.png`/`.svg` media.
pub fn parse_gdtf_full_bytes(archive_bytes: &[u8]) -> Result<GdtfParsed, FileError> {
    let zip = ZipArchive::from_bytes(archive_bytes)?;
    let xml_bytes = zip.read_entry("description.xml")?;
    let xml = String::from_utf8(xml_bytes)
        .map_err(|e| FileError::InvalidFormat(format!("description.xml is not UTF-8: {e}")))?;
    let mut parsed = parse_gdtf_full_xml(&xml)?;
    for name in zip.entry_names() {
        let lower = name.to_ascii_lowercase();
        if (lower.ends_with(".png") || lower.ends_with(".svg"))
            && let Ok(bytes) = zip.read_entry(name)
        {
            parsed.media_files.insert(name.to_string(), bytes);
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_reader::build_test_zip;

    #[test]
    fn parses_gdtf_xml_and_zip_archive() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Manufacturer="Robe" Name="Robin Esprit" LongName="Robin Esprit">
    <DMXModes>
      <DMXMode Name="Mode 1" Description="Standard">
        <DMXChannels>
          <DMXChannel Offset="1,2" Default="32768/2">
            <LogicalChannel Attribute="Pan">
              <ChannelFunction Attribute="Pan" DMXFrom="0/2"/>
            </LogicalChannel>
          </DMXChannel>
          <DMXChannel Offset="3" Default="0/1">
            <LogicalChannel Attribute="Dimmer">
              <ChannelFunction Attribute="Dimmer" DMXFrom="0/1"/>
            </LogicalChannel>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>"#;

        let zip_bytes = build_test_zip(&[("description.xml", xml.as_bytes())]);
        let def = parse_gdtf_bytes(&zip_bytes).expect("parse gdtf archive");
        assert_eq!(def.manufacturer, "Robe");
        assert_eq!(def.model, "Robin Esprit");
        assert_eq!(def.fixture_type, FixtureType::MovingHead);
        let mode = def.mode("Mode 1").expect("Mode 1 present");
        assert_eq!(mode.footprint(), 3);
        assert_eq!(mode.channels[0].channel_type, ChannelType::Pan);
        assert_eq!(mode.channels[0].resolution, Resolution::Bits16);
        assert!((mode.channels[0].default_value - 128.0 / 255.0).abs() < 1e-4);
        assert_eq!(mode.channels[1].channel_type, ChannelType::Intensity);
    }

    #[test]
    fn parses_gdtf_multi_geometry_sub_fixtures() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Manufacturer="Astera" Name="TitanTube" LongName="Titan Tube">
    <Geometries>
      <Geometry Name="Pixel" />
      <Geometry Name="Bar">
        <GeometryReference Name="Cell1" Geometry="Pixel">
          <Break DMXOffset="1" DMXBreak="1" />
        </GeometryReference>
        <GeometryReference Name="Cell2" Geometry="Pixel">
          <Break DMXOffset="4" DMXBreak="1" />
        </GeometryReference>
      </Geometry>
    </Geometries>
    <DMXModes>
      <DMXMode Name="2Cell RGB">
        <DMXChannels>
          <DMXChannel Offset="1" Geometry="Pixel" Default="0/1">
            <LogicalChannel Attribute="ColorAdd_R"><ChannelFunction Attribute="ColorAdd_R" DMXFrom="0/1"/></LogicalChannel>
          </DMXChannel>
          <DMXChannel Offset="2" Geometry="Pixel" Default="0/1">
            <LogicalChannel Attribute="ColorAdd_G"><ChannelFunction Attribute="ColorAdd_G" DMXFrom="0/1"/></LogicalChannel>
          </DMXChannel>
          <DMXChannel Offset="3" Geometry="Pixel" Default="0/1">
            <LogicalChannel Attribute="ColorAdd_B"><ChannelFunction Attribute="ColorAdd_B" DMXFrom="0/1"/></LogicalChannel>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>"#;

        let parsed = parse_gdtf_full_xml(xml).expect("parse multi-geometry gdtf");
        let mode = parsed.definition.mode("2Cell RGB").expect("mode");
        assert_eq!(mode.channels.len(), 6);
        assert_eq!(mode.footprint(), 6);
        assert_eq!(mode.channels[0].offset, 0);
        assert_eq!(mode.channels[3].offset, 3);
        assert!(mode.channels[3].label.starts_with("Cell2"));
    }
}
