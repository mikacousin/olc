//! Internal DIN SPEC 15800 (GDTF) `description.xml` parser built on `quick-xml`.

use olc_devices::{
    ChannelDefinition, ChannelRange, ChannelType, DmxModeDefinition, FixtureDefinition,
    FixtureType, Resolution,
};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::FileError;
use crate::zip_reader::ZipArchive;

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
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut manufacturer = "Generic".to_string();
    let mut model = "GDTF Fixture".to_string();
    let mut modes: Vec<DmxModeDefinition> = Vec::new();
    let mut cur_mode: Option<DmxModeDefinition> = None;
    let mut cur_chan: Option<ChannelDefinition> = None;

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
                b"DMXMode" => {
                    let name = attr_str(e, b"Name").unwrap_or_else(|| "Default".into());
                    let desc = attr_str(e, b"Description").unwrap_or_default();
                    cur_mode = Some(DmxModeDefinition {
                        name,
                        description: desc,
                        channels: Vec::new(),
                    });
                }
                b"DMXChannel" => {
                    let (offset, resolution) = attr_str(e, b"Offset")
                        .map_or((0, Resolution::Bits8), |s| parse_offsets(&s));
                    let (default_u8, _) = attr_str(e, b"Default")
                        .map_or((0, Resolution::Bits8), |s| parse_gdtf_dmx_value(&s));
                    cur_chan = Some(ChannelDefinition {
                        channel_type: ChannelType::Generic,
                        offset,
                        label: String::new(),
                        resolution,
                        default_value: f32::from(default_u8) / 255.0,
                        highlight_value: 1.0,
                        ranges: Vec::new(),
                    });
                }
                b"ChannelFunction" => {
                    if let Some(ch) = &mut cur_chan
                        && let Some(attr) = attr_str(e, b"Attribute")
                    {
                        if ch.channel_type == ChannelType::Generic {
                            ch.channel_type = map_gdtf_attribute(&attr);
                        }
                        if ch.label.is_empty() {
                            ch.label.clone_from(&attr);
                        }
                        let dmx_from =
                            attr_str(e, b"DMXFrom").map_or(0, |s| parse_gdtf_dmx_value(&s).0);
                        ch.ranges.push(ChannelRange {
                            dmx_from,
                            dmx_to: 255,
                            name: attr,
                            physical_from: None,
                            physical_to: None,
                        });
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"DMXChannel" => {
                    let (offset, resolution) = attr_str(e, b"Offset")
                        .map_or((0, Resolution::Bits8), |s| parse_offsets(&s));
                    let (default_u8, _) = attr_str(e, b"Default")
                        .map_or((0, Resolution::Bits8), |s| parse_gdtf_dmx_value(&s));
                    if let Some(mode) = &mut cur_mode {
                        mode.channels.push(ChannelDefinition {
                            channel_type: ChannelType::Generic,
                            offset,
                            label: format!("Ch {}", offset + 1),
                            resolution,
                            default_value: f32::from(default_u8) / 255.0,
                            highlight_value: 1.0,
                            ranges: Vec::new(),
                        });
                    }
                }
                b"ChannelFunction" => {
                    if let Some(ch) = &mut cur_chan
                        && let Some(attr) = attr_str(e, b"Attribute")
                    {
                        if ch.channel_type == ChannelType::Generic {
                            ch.channel_type = map_gdtf_attribute(&attr);
                        }
                        if ch.label.is_empty() {
                            ch.label.clone_from(&attr);
                        }
                        let dmx_from =
                            attr_str(e, b"DMXFrom").map_or(0, |s| parse_gdtf_dmx_value(&s).0);
                        ch.ranges.push(ChannelRange {
                            dmx_from,
                            dmx_to: 255,
                            name: attr,
                            physical_from: None,
                            physical_to: None,
                        });
                    }
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.name().as_ref() {
                b"DMXChannel" => {
                    if let (Some(mode), Some(mut ch)) = (&mut cur_mode, cur_chan.take()) {
                        if ch.label.is_empty() {
                            ch.label = format!("Ch {}", ch.offset + 1);
                        }
                        mode.channels.push(ch);
                    }
                }
                b"DMXMode" => {
                    if let Some(mode) = cur_mode.take() {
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

    let fixture_type = infer_fixture_type(&modes);
    Ok(FixtureDefinition {
        manufacturer,
        model,
        fixture_type,
        dmx_modes: modes,
        notes: "Imported from GDTF".into(),
        is_builtin: false,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.7,
    })
}

/// Parse a `.gdtf` ZIP archive from raw bytes (`description.xml` inside the archive).
pub fn parse_gdtf_bytes(archive_bytes: &[u8]) -> Result<FixtureDefinition, FileError> {
    let zip = ZipArchive::from_bytes(archive_bytes)?;
    let xml_bytes = zip.read_entry("description.xml")?;
    let xml = String::from_utf8(xml_bytes)
        .map_err(|e| FileError::InvalidFormat(format!("description.xml is not UTF-8: {e}")))?;
    parse_gdtf_xml(&xml)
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
}
