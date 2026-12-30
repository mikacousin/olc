//! Integration tests for MVR (DIN SPEC 15801) import parity.

use std::path::PathBuf;

use olc_devices::{DmxAddress, FixtureLibrary};
use olc_files::{cie_xyy_to_hex, import_mvr_into_show, parse_mvr_bytes, parse_mvr_xml};
use olc_show::Lightshow;

fn build_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let local_offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let size = data.len() as u32;
        // Local file header (stored, method=0, crc=0 since ZipArchive only checks sizes/data on stored)
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn test_data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/data")
        .join(name)
}

fn build_minimal_glb(verts: &[[f32; 3]], indices: &[u16], base_color: [f32; 4]) -> Vec<u8> {
    let mut bin = Vec::new();
    for v in verts {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let idx_offset = bin.len();
    for &i in indices {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let json = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0]}}],
  "nodes": [{{"mesh": 0}}],
  "materials": [{{"pbrMetallicRoughness": {{"baseColorFactor": [{}, {}, {}, {}]}}}}],
  "meshes": [{{"name": "WallMesh", "primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1, "material": 0}}]}}],
  "buffers": [{{"byteLength": {}}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {}}},
    {{"buffer": 0, "byteOffset": {}, "byteLength": {}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {}, "type": "VEC3"}},
    {{"bufferView": 1, "componentType": 5123, "count": {}, "type": "SCALAR"}}
  ]
}}"#,
        base_color[0],
        base_color[1],
        base_color[2],
        base_color[3],
        bin.len(),
        verts.len() * 12,
        idx_offset,
        indices.len() * 2,
        verts.len(),
        indices.len()
    );

    let mut json_bytes = json.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

fn build_minimal_3ds(verts_mm: &[[f32; 3]], faces: &[[u16; 3]]) -> Vec<u8> {
    let mut vchunk = Vec::new();
    vchunk.extend_from_slice(&0x4110u16.to_le_bytes());
    let vlen = 6 + 2 + verts_mm.len() * 12;
    vchunk.extend_from_slice(&(vlen as u32).to_le_bytes());
    vchunk.extend_from_slice(&(verts_mm.len() as u16).to_le_bytes());
    for v in verts_mm {
        for c in v {
            vchunk.extend_from_slice(&c.to_le_bytes());
        }
    }

    let mut fchunk = Vec::new();
    fchunk.extend_from_slice(&0x4120u16.to_le_bytes());
    let flen = 6 + 2 + faces.len() * 8;
    fchunk.extend_from_slice(&(flen as u32).to_le_bytes());
    fchunk.extend_from_slice(&(faces.len() as u16).to_le_bytes());
    for f in faces {
        fchunk.extend_from_slice(&f[0].to_le_bytes());
        fchunk.extend_from_slice(&f[1].to_le_bytes());
        fchunk.extend_from_slice(&f[2].to_le_bytes());
        fchunk.extend_from_slice(&0u16.to_le_bytes());
    }

    let mut trimesh = Vec::new();
    trimesh.extend_from_slice(&0x4100u16.to_le_bytes());
    trimesh.extend_from_slice(&((6 + vchunk.len() + fchunk.len()) as u32).to_le_bytes());
    trimesh.extend_from_slice(&vchunk);
    trimesh.extend_from_slice(&fchunk);

    let mut obj = Vec::new();
    obj.extend_from_slice(&0x4000u16.to_le_bytes());
    let name = b"TrussBar\0";
    obj.extend_from_slice(&((6 + name.len() + trimesh.len()) as u32).to_le_bytes());
    obj.extend_from_slice(name);
    obj.extend_from_slice(&trimesh);

    let mut editor = Vec::new();
    editor.extend_from_slice(&0x3D3Du16.to_le_bytes());
    editor.extend_from_slice(&((6 + obj.len()) as u32).to_le_bytes());
    editor.extend_from_slice(&obj);

    let mut main = Vec::new();
    main.extend_from_slice(&0x4D4Du16.to_le_bytes());
    main.extend_from_slice(&((6 + editor.len()) as u32).to_le_bytes());
    main.extend_from_slice(&editor);
    main
}

#[test]
fn parses_real_sample_vw_synthetic_gdtf_mvr() {
    let bytes =
        std::fs::read(test_data_path("sample_vw_synthetic_gdtf.mvr")).expect("read sample mvr");
    let scene = parse_mvr_bytes(&bytes).expect("parse sample mvr");

    assert_eq!(scene.layers, vec!["Lighting"]);
    assert_eq!(scene.fixtures.len(), 4);
    assert_eq!(scene.embedded_gdtfs.len(), 4);

    let fresnel = scene
        .fixtures
        .iter()
        .find(|f| f.fixture_id == Some(80))
        .expect("fresnel 80");
    assert_eq!(fresnel.name, "Fresnel 5KW");
    assert_eq!(fresnel.gel, "154");
    assert_eq!(fresnel.position, [0.0, 0.0, 5.0]);

    let mut show = Lightshow::new("VW MVR");
    let imported = import_mvr_into_show(&scene, &mut show, &FixtureLibrary::new());
    assert_eq!(imported, 4);
    assert_eq!(show.patch.get(80).map(|d| d.gel.as_str()), Some("154"));
}

#[test]
fn composes_hierarchical_matrices_dotted_dmx_focus_color_and_meshes() {
    // 90 deg rotation around Z in Layer + translation (1m, 2m, 6m) in GroupObject + (1m, 0, 0) in Fixture
    // World position: Rz(90) * (1, 0, 0) + (1, 2, 6)? Wait: Layer rotates GroupObject too:
    // Layer = Rz(90), Group = T(1000, 2000, 6000), Fixture = T(1000, 0, 0)
    // Layer * (Group + (1,0,0)) = Rz(90) * (2, 2, 6) = (-2, 2, 6)
    let mvr_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <UserData/>
  <Scene>
    <AUXData>
      <Class uuid="cls-1" name="FrontLight"/>
      <Position uuid="pos-1" name="FOH Truss"/>
      <Symdef uuid="sym-curtain">
        <ChildList>
          <Geometry3D fileName="models/curtain.glb"/>
        </ChildList>
      </Symdef>
    </AUXData>
    <Layers>
      <Layer name="Rigging" uuid="lay-1">
        <Matrix>{0,1,0}{-1,0,0}{0,0,1}{0,0,0}</Matrix>
        <ChildList>
          <FocusPoint uuid="fp-center" name="CenterStage">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
          </FocusPoint>
          <GroupObject name="FOH">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,2000,6000}</Matrix>
            <ChildList>
              <Fixture uuid="fix-1" name="Spot 1">
                <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,0}</Matrix>
                <GDTFSpec>Unknown.gdtf</GDTFSpec>
                <FixtureID>101</FixtureID>
                <Classing>cls-1</Classing>
                <Position>pos-1</Position>
                <Focus>fp-center</Focus>
                <Color>0.64,0.33,100.0</Color>
                <Addresses>
                  <Address break="0">2.1</Address>
                  <Address break="1">3.10</Address>
                </Addresses>
              </Fixture>
              <Fixture uuid="acc-1" name="Barndoor 1">
                <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
                <GDTFSpec>Accessory.gdtf</GDTFSpec>
              </Fixture>
            </ChildList>
          </GroupObject>
          <SceneObject name="Black Curtain">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
            <Geometries>
              <Symbol symdef="sym-curtain"/>
            </Geometries>
          </SceneObject>
          <Truss name="Main Truss" uuid="truss-1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,7000}</Matrix>
            <Geometries>
              <Geometry3D fileName="models/truss.3ds"/>
            </Geometries>
          </Truss>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>"#;

    let glb = build_minimal_glb(
        &[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 3.0, 0.0]],
        &[0, 1, 2],
        [0.05, 0.05, 0.05, 1.0],
    );
    let ds3 = build_minimal_3ds(
        &[[0.0, 0.0, 0.0], [1000.0, 0.0, 0.0], [0.0, 1000.0, 0.0]],
        &[[0, 1, 2]],
    );
    let zip = build_stored_zip(&[
        ("GeneralSceneDescription.xml", mvr_xml.as_bytes()),
        ("models/curtain.glb", &glb),
        ("models/truss.3ds", &ds3),
    ]);

    let glb_meshes = olc_files::mvr::decode_glb(&glb).expect("decode_glb");
    assert_eq!(glb_meshes.len(), 1, "glb_meshes");
    let ds3_meshes = olc_files::mvr::decode_3ds(&ds3).expect("decode_3ds");
    assert_eq!(ds3_meshes.len(), 1, "ds3_meshes");

    let scene = parse_mvr_bytes(&zip).expect("parse hierarchical mvr");
    assert_eq!(scene.focus_points.len(), 1);
    assert_eq!(scene.trusses.len(), 1);
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.draperies.len(), 1);
    assert_eq!(scene.draperies[0].kind, "curtain");

    let spot = scene
        .fixtures
        .iter()
        .find(|f| f.fixture_id == Some(101))
        .expect("spot 101");
    assert!((spot.position[0] + 2.0).abs() < 1e-3);
    assert!((spot.position[1] - 2.0).abs() < 1e-3);
    assert!((spot.position[2] - 6.0).abs() < 1e-3);
    assert!((spot.orientation[0] - 90.0).abs() < 1e-3);
    assert_eq!(spot.class_name, "FrontLight");
    assert_eq!(spot.position_name, "FOH Truss");
    assert_eq!(spot.focus_point, Some([0.0, 0.0, 0.0]));
    assert!(spot.gel_color.starts_with('#'));
    assert_eq!(spot.addresses.len(), 2);
    assert_eq!(spot.addresses[0], DmxAddress::new(2, 1).unwrap());
    assert_eq!(spot.addresses[1], DmxAddress::new(3, 10).unwrap());

    let acc = scene
        .fixtures
        .iter()
        .find(|f| f.name == "Barndoor 1")
        .expect("barndoor");
    assert!(acc.is_accessory);

    let mut show = Lightshow::new("Hierarchical");
    let imported = import_mvr_into_show(&scene, &mut show, &FixtureLibrary::new());
    // Accessory skipped -> 1 imported
    assert_eq!(imported, 1);
    let dev = show.patch.get(101).expect("dev 101");
    assert_eq!(dev.parts.len(), 2);

    // D65 neutral white returns None
    assert!(cie_xyy_to_hex("0.3127,0.3290,100").is_none());
    assert!(cie_xyy_to_hex("0.64,0.33,100").is_some());

    // Sanity check parse_mvr_xml standalone
    assert!(parse_mvr_xml(mvr_xml).is_ok());
}
