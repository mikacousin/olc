//! DIN SPEC 15801 (MVR) `GeneralSceneDescription.xml` parser and show importer.

use std::collections::BTreeMap;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, FixtureDefinition, FixtureLibrary, LightingDevice};
use olc_show::Lightshow;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::FileError;
use crate::gdtf::parse_gdtf_bytes;
use crate::zip_reader::ZipArchive;

/// Parsed fixture entry inside an MVR scene.
#[derive(Debug, Clone, PartialEq)]
pub struct MvrFixture {
    pub uuid: String,
    pub name: String,
    pub fixture_id: Option<u32>,
    pub gdtf_spec: String,
    pub gdtf_mode: String,
    pub position: [f32; 3],
    pub address: Option<DmxAddress>,
    pub layer: String,
}

/// Parsed MVR scene containing layers, fixtures, and any embedded `.gdtf` definitions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MvrScene {
    pub layers: Vec<String>,
    pub fixtures: Vec<MvrFixture>,
    pub embedded_gdtfs: BTreeMap<String, FixtureDefinition>,
}

/// Extract `[x, y, z]` meters from an MVR `{u1,u2,u3}{v1,v2,v3}{w1,w2,w3}{tx,ty,tz}` matrix.
pub fn parse_mvr_matrix_translation(raw: &str) -> [f32; 3] {
    let groups: Vec<&str> = raw
        .split('{')
        .filter_map(|part| part.split('}').next())
        .filter(|s| !s.trim().is_empty())
        .collect();
    let Some(last) = groups.last() else {
        return [0.0, 0.0, 0.0];
    };
    let coords: Vec<f32> = last
        .split(',')
        .filter_map(|s| s.trim().parse::<f32>().ok())
        .collect();
    if coords.len() >= 3 {
        [coords[0] / 1000.0, coords[1] / 1000.0, coords[2] / 1000.0]
    } else {
        [0.0, 0.0, 0.0]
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

fn dmx_from_mvr_break(raw: &str) -> Option<DmxAddress> {
    let val = raw.trim().parse::<u32>().ok()?;
    if val == 0 {
        return None;
    }
    let zero = val - 1;
    let universe = u16::try_from(zero / 512 + 1).ok()?;
    let addr = u16::try_from(zero % 512 + 1).ok()?;
    DmxAddress::new(universe, addr).ok()
}

/// Parse `GeneralSceneDescription.xml` into an [`MvrScene`].
pub fn parse_mvr_xml(xml: &str) -> Result<MvrScene, FileError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut scene = MvrScene::default();
    let mut current_layer = "Default".to_string();
    let mut cur_fixture: Option<MvrFixture> = None;
    let mut current_tag = String::new();

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match tag.as_str() {
                    "Layer" => {
                        let name = attr_str(e, b"name").unwrap_or_else(|| "Layer".into());
                        current_layer.clone_from(&name);
                        if !scene.layers.contains(&name) {
                            scene.layers.push(name);
                        }
                    }
                    "Fixture" => {
                        cur_fixture = Some(MvrFixture {
                            uuid: attr_str(e, b"uuid").unwrap_or_default(),
                            name: attr_str(e, b"name").unwrap_or_else(|| "Fixture".into()),
                            fixture_id: None,
                            gdtf_spec: String::new(),
                            gdtf_mode: String::new(),
                            position: [0.0, 0.0, 0.0],
                            address: None,
                            layer: current_layer.clone(),
                        });
                    }
                    _ => {}
                }
                current_tag = tag;
            }
            Ok(Event::Text(ref t)) => {
                if let Some(fix) = &mut cur_fixture
                    && let Ok(txt) = std::str::from_utf8(t.as_ref())
                {
                    let val = txt.trim();
                    match current_tag.as_str() {
                        "Matrix" => fix.position = parse_mvr_matrix_translation(val),
                        "GDTFSpec" => fix.gdtf_spec = val.to_string(),
                        "GDTFMode" => fix.gdtf_mode = val.to_string(),
                        "FixtureID" => fix.fixture_id = val.parse::<u32>().ok(),
                        "Address" if fix.address.is_none() => {
                            fix.address = dmx_from_mvr_break(val);
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"Fixture"
                    && let Some(fix) = cur_fixture.take()
                {
                    scene.fixtures.push(fix);
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(FileError::InvalidFormat(format!("MVR XML error: {err}")));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(scene)
}

/// Parse an `.mvr` ZIP archive from raw bytes, including any embedded `.gdtf` files.
pub fn parse_mvr_bytes(archive_bytes: &[u8]) -> Result<MvrScene, FileError> {
    let zip = ZipArchive::from_bytes(archive_bytes)?;
    let xml_bytes = zip.read_entry("GeneralSceneDescription.xml")?;
    let xml = String::from_utf8(xml_bytes).map_err(|e| {
        FileError::InvalidFormat(format!("GeneralSceneDescription.xml is not UTF-8: {e}"))
    })?;
    let mut scene = parse_mvr_xml(&xml)?;

    for name in zip.entry_names() {
        if name.to_ascii_lowercase().ends_with(".gdtf")
            && let Ok(gdtf_bytes) = zip.read_entry(name)
            && let Ok(def) = parse_gdtf_bytes(&gdtf_bytes)
        {
            scene.embedded_gdtfs.insert(name.to_string(), def);
        }
    }

    Ok(scene)
}

/// Instantiate and patch every [`MvrFixture`] into `show`, returning the count imported.
pub fn import_mvr_into_show(
    scene: &MvrScene,
    show: &mut Lightshow,
    library: &FixtureLibrary,
) -> usize {
    let fallback_dimmer = dimmer_definition();
    let mut next_id = show
        .patch
        .iter()
        .map(|(&id, _)| id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut imported = 0usize;

    for mvr_fix in &scene.fixtures {
        let id = mvr_fix
            .fixture_id
            .filter(|&fid| show.patch.get(fid).is_none())
            .unwrap_or_else(|| {
                let assigned = next_id;
                next_id = next_id.saturating_add(1);
                assigned
            });

        let def = scene
            .embedded_gdtfs
            .get(&mvr_fix.gdtf_spec)
            .or_else(|| {
                let base = mvr_fix.gdtf_spec.trim_end_matches(".gdtf");
                library.search(base).into_iter().next()
            })
            .unwrap_or(&fallback_dimmer);

        let mode_opt = if mvr_fix.gdtf_mode.is_empty() || def.mode(&mvr_fix.gdtf_mode).is_none() {
            None
        } else {
            Some(mvr_fix.gdtf_mode.as_str())
        };

        if let Ok(mut dev) = LightingDevice::from_definition(
            id,
            mvr_fix.name.clone(),
            def,
            mode_opt,
            mvr_fix.address,
        ) {
            dev.position = mvr_fix.position;
            if show.patch.add_device(dev).is_ok() {
                imported += 1;
            }
        }
    }
    imported
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_reader::build_test_zip;

    #[test]
    fn parses_mvr_archive_with_embedded_gdtf_and_imports_into_show() {
        let gdtf_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Manufacturer="Generic" Name="Wash">
    <DMXModes>
      <DMXMode Name="Basic">
        <DMXChannels>
          <DMXChannel Offset="1" Default="0/1">
            <LogicalChannel Attribute="Dimmer"><ChannelFunction Attribute="Dimmer" DMXFrom="0/1"/></LogicalChannel>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>"#;
        let gdtf_zip = build_test_zip(&[("description.xml", gdtf_xml.as_bytes())]);

        let mvr_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Front">
        <ChildList>
          <Fixture uuid="abc-1" name="Wash 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,-3000,5500}</Matrix>
            <GDTFSpec>Wash.gdtf</GDTFSpec>
            <GDTFMode>Basic</GDTFMode>
            <FixtureID>10</FixtureID>
            <Addresses><Address break="0">513</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>"#;

        let mvr_zip = build_test_zip(&[
            ("GeneralSceneDescription.xml", mvr_xml.as_bytes()),
            ("Wash.gdtf", &gdtf_zip),
        ]);

        let scene = parse_mvr_bytes(&mvr_zip).expect("parse mvr");
        assert_eq!(scene.layers, vec!["Front"]);
        assert_eq!(scene.fixtures.len(), 1);
        assert_eq!(scene.fixtures[0].position, [2.0, -3.0, 5.5]);
        assert_eq!(
            scene.fixtures[0].address,
            Some(DmxAddress::new(2, 1).expect("u2 ch1"))
        );

        let mut show = Lightshow::new("MVR Import");
        let count = import_mvr_into_show(&scene, &mut show, &FixtureLibrary::new());
        assert_eq!(count, 1);
        let dev = show.patch.get(10).expect("fixture 10 patched");
        assert_eq!(dev.position, [2.0, -3.0, 5.5]);
    }
}
