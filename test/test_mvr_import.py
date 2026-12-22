# -*- coding: utf-8 -*-
"""Unit tests for MVR (My Virtual Rig) archive import."""

from __future__ import annotations

import pathlib
import zipfile

import pytest

from olc.core.app import CoreApplication
from olc.files.file_type import FileType
from olc.files.import_file import ImportFile
from olc.files.mvr.parser import (
    cie_xyy_to_hex,
    matrix_to_pos_ori,
    parse_mvr_matrix,
)

_MINIMAL_GDTF_XML = """<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Name="PC 1kW" ShortName="PC1K" LongName="Theatre PC 1kW"
               Manufacturer="Generic" Description="PC"
               FixtureTypeID="11111111-1111-1111-1111-111111111111">
    <DMXModes>
      <DMXMode Name="1ch" Geometry="Body">
        <DMXChannels>
          <DMXChannel DMXBreak="1" Offset="1" Geometry="Body">
            <LogicalChannel Attribute="Dimmer">
              <ChannelFunction Attribute="Dimmer" DMXFrom="0/1" Default="0/1"/>
            </LogicalChannel>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>
"""

_MINIMAL_MVR_XML = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="5">
  <Scene>
    <Layers>
      <Layer name="POINTS FOCUS">
        <ChildList>
          <FocusPoint uuid="FP-0001" name="Center">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{10000,20000,1500}</Matrix>
          </FocusPoint>
        </ChildList>
      </Layer>
      <Layer name="LUX">
        <ChildList>
          <Fixture uuid="FX-1" name="PC Jardin">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{8000,18000,6000}</Matrix>
            <GDTFSpec>Generic@PC_1kW.gdtf</GDTFSpec>
            <GDTFMode>1ch</GDTFMode>
            <FixtureID>10</FixtureID>
            <Addresses><Address break="0">12</Address></Addresses>
            <Focus>FP-0001</Focus>
            <Color>0.6400,0.3300,21.26</Color>
          </Fixture>
          <Fixture uuid="FX-2" name="PC Cour (dup ch 10)">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{12000,18000,6000}</Matrix>
            <GDTFSpec>Generic@PC_1kW.gdtf</GDTFSpec>
            <GDTFMode>1ch</GDTFMode>
            <FixtureID>10</FixtureID>
            <Addresses><Address break="0">0</Address></Addresses>
            <Color>0.3127,0.3290,100.0</Color>
          </Fixture>
        </ChildList>
      </Layer>
      <Layer name="SOL">
        <ChildList>
          <Fixture uuid="FX-3" name="Floor Wash">
            <Matrix>{0,1,0}{-1,0,0}{0,0,1}{10000,24000,500}</Matrix>
            <GDTFSpec>Generic@PC_1kW.gdtf</GDTFSpec>
            <GDTFMode>1ch</GDTFMode>
            <FixtureID>25</FixtureID>
            <Addresses><Address break="0">0</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""


def _write_sample_mvr(tmp_path: pathlib.Path) -> pathlib.Path:
    gdtf_path = tmp_path / "Generic@PC_1kW.gdtf"
    with zipfile.ZipFile(gdtf_path, "w") as gz:
        gz.writestr("description.xml", _MINIMAL_GDTF_XML)

    mvr_path = tmp_path / "sample.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", _MINIMAL_MVR_XML)
        mz.write(gdtf_path, arcname="Generic@PC_1kW.gdtf")
    return mvr_path


def test_mvr_matrix_and_cie_color_helpers() -> None:
    """Matrix mm->m conversion and CIE xyY->Hex conversion handle edge cases."""
    mat = parse_mvr_matrix("{0,1,0}{-1,0,0}{0,0,1}{2000,-3500,6000}")
    pos, ori = matrix_to_pos_ori(mat)
    assert pos == pytest.approx((2.0, -3.5, 6.0))
    assert ori[0] == pytest.approx(90.0)

    # Neutral D65 white -> empty string (no gel)
    assert cie_xyy_to_hex("0.312712,0.329008,100.0") == ""
    # Saturated red -> starts with #ff
    red_hex = cie_xyy_to_hex("0.6400,0.3300,21.26")
    assert red_hex.startswith("#ff")


def test_mvr_import_via_import_file_and_zmq_command(tmp_path: pathlib.Path) -> None:
    """MVR import loads GDTF, layers, focus points, colors, and preserves dup IDs."""
    mvr_path = _write_sample_mvr(tmp_path)

    # 1. Via ImportFile (FileType.MVR)
    app = CoreApplication(settings=None)
    imp = ImportFile(app.lightshow, mvr_path, FileType.MVR)
    imp.parse_sync(auto_import=True)

    # 2 unique FixtureIDs (10, 25) in patch.devices + duplicate ID 10 as PatchPart 2
    assert set(app.lightshow.patch.devices.keys()) == {10, 25}
    assert len(app.lightshow.plot_fixtures) == 0
    assert len(app.lightshow.patch.devices[10].parts) == 1
    assert app.lightshow.patch.devices[10].parts[0].part_number == 2

    # Recentered XY (centroid was X=10m, Y=20m) while Z stays absolute
    dev10 = app.lightshow.patch.devices[10]
    assert dev10.position == pytest.approx((-2.0, -2.0, 6.0))
    assert dev10.focus_point == pytest.approx((0.0, 0.0, 1.5))
    assert dev10.universe == 1 and dev10.address == 12
    assert dev10.gel_color.startswith("#ff")
    assert dev10.layer == "lux"

    dev25 = app.lightshow.patch.devices[25]
    assert dev25.position == pytest.approx((0.0, 4.0, 0.5))
    assert dev25.layer == "sol"

    # Layers created in lightshow.plan_layers
    layer_ids = {layer.id for layer in app.lightshow.plan_layers}
    assert {"lux", "sol"}.issubset(layer_ids)

    # 2. Via ZMQ command `import_mvr`
    app2 = CoreApplication(settings=None)
    res = app2._handle_viz_command(  # noqa: SLF001
        {"cmd": "import_mvr", "path": str(mvr_path), "recenter_xy": True}
    )
    assert isinstance(res, dict) and res["ok"] is True
    assert res["summary"]["total_fixtures"] == 3
    assert res["summary"]["patched_devices"] == 2
    assert res["summary"]["plot_fixtures"] == 0


def _make_minimal_glb(color_rgb: tuple[float, float, float]) -> bytes:
    """Build a valid binary glTF 2.0 (.glb) containing one triangle."""
    import json
    import struct

    # 3 vertices in Y-up meters -> Z-up: (0,0,1), (2,0,1), (1,0,3)
    pos_bytes = struct.pack("<9f", 0.0, 1.0, 0.0, 2.0, 1.0, 0.0, 1.0, 3.0, 0.0)
    idx_bytes = struct.pack("<3H", 0, 1, 2)
    # Pad BIN to 4-byte boundary
    bin_raw = pos_bytes + idx_bytes
    while len(bin_raw) % 4 != 0:
        bin_raw += b"\x00"

    gltf = {
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "materials": [
            {
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color_rgb[0], color_rgb[1], color_rgb[2], 1.0]
                }
            }
        ],
        "buffers": [{"byteLength": len(bin_raw)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos_bytes)},
            {"buffer": 0, "byteOffset": len(pos_bytes), "byteLength": len(idx_bytes)},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
            },
            {
                "bufferView": 1,
                "componentType": 5123,
                "count": 3,
                "type": "SCALAR",
            },
        ],
        "meshes": [
            {
                "primitives": [
                    {"attributes": {"POSITION": 0}, "indices": 1, "material": 0}
                ]
            }
        ],
    }
    json_bytes = json.dumps(gltf).encode("utf-8")
    while len(json_bytes) % 4 != 0:
        json_bytes += b" "

    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_raw)
    header = struct.pack("<4sII", b"glTF", 2, total_len)
    c_json = struct.pack("<II", len(json_bytes), 0x4E4F534A) + json_bytes
    c_bin = struct.pack("<II", len(bin_raw), 0x004E4942) + bin_raw
    return header + c_json + c_bin


def test_mvr_glb_scenery_merging_budget_and_truss_pipes(
    tmp_path: pathlib.Path,
) -> None:
    """GLB SceneObjects merge by layer/color under budget and Trusses become pipes."""
    from olc.files.mvr.glb import decode_glb
    from olc.files.mvr.parser import import_mvr_into_lightshow

    glb_bytes = _make_minimal_glb((0.8, 0.2, 0.2))
    prims = decode_glb(glb_bytes)
    assert len(prims) == 1
    # Y-up (0, 1, 0) -> Z-up (0, 0, 1)
    assert prims[0].vertices[0] == pytest.approx((0.0, 0.0, 1.0))

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="5">
  <Scene>
    <Layers>
      <Layer name="Decor">
        <ChildList>
          <SceneObject name="Wall A">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
            <Geometries><Geometry3D fileName="wall.glb"/></Geometries>
          </SceneObject>
          <SceneObject name="Wall B">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{3000,0,0}</Matrix>
            <Geometries><Geometry3D fileName="wall.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
      <Layer name="Rigging">
        <ChildList>
          <Truss name="Pont 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,-2000,6500}</Matrix>
          </Truss>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "scenery_truss.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("wall.glb", glb_bytes)

    app = CoreApplication(settings=None)
    summary = import_mvr_into_lightshow(app.lightshow, mvr_path, include_scenery=True)
    # Two identical-GLB SceneObjects on "Decor" become 2 individual SceneObjects
    # sharing 1 SceneAsset (1 triangle stored once)
    assert summary["scenery_meshes"] == 2
    assert summary["scenery_triangles"] == 2
    assert len(app.lightshow.scene_objects) == 2
    assert len(app.lightshow.scene_assets) == 1
    aid = app.lightshow.scene_objects[0].asset_id
    assert app.lightshow.scene_objects[1].asset_id == aid
    assert len(app.lightshow.scene_assets[aid].indices) == 3
    # Truss became a LightingPipe at Y=-2.0, Z=6.5
    assert summary["lighting_pipes"] == 1
    assert len(app.lightshow.lighting_pipes) == 1
    assert app.lightshow.lighting_pipes[0].name == "Pont 1"
    assert app.lightshow.lighting_pipes[0].z == pytest.approx(6.5)

    # include_scenery=False skips scenery cleanly
    app_no_sc = CoreApplication(settings=None)
    s2 = import_mvr_into_lightshow(app_no_sc.lightshow, mvr_path, include_scenery=False)
    assert s2["scenery_meshes"] == 0
    assert len(app_no_sc.lightshow.scene_objects) == 0


def test_mvr_16_symdef_multipatch_position_alignment_gobo_and_uuid(
    tmp_path: pathlib.Path,
) -> None:
    """MVR 1.6 Symdef/Symbol, Geometry3D/Matrix, multipatch, Position, Alignment."""
    from olc.files.mvr.parser import import_mvr_into_lightshow

    glb_bytes = _make_minimal_glb((0.2, 0.6, 0.8))
    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <AUXData>
      <Symdef uuid="SYM-1" name="DeckTile">
        <ChildList>
          <Geometry3D fileName="tile.glb">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,0}</Matrix>
          </Geometry3D>
        </ChildList>
      </Symdef>
      <Position uuid="POS-1" name="Perche 1"/>
    </AUXData>
    <Layers>
      <Layer uuid="LAY-1" name="Stage">
        <ChildList>
          <SceneObject uuid="OBJ-1" name="Deck">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,0,0}</Matrix>
            <Geometries>
              <Symbol uuid="INST-1" symdef="SYM-1">
                <Matrix>{1,0,0}{0,1,0}{0,0,1}{500,0,0}</Matrix>
              </Symbol>
            </Geometries>
          </SceneObject>
          <Fixture uuid="FX-PARENT" name="Profile Face">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,-3000,6000}</Matrix>
            <FixtureID>#14</FixtureID>
            <FixtureIDNumeric>14</FixtureIDNumeric>
            <Position>POS-1</Position>
            <Alignments>
              <Alignment direction="0,0.6,-0.8" up="0,0,1"/>
            </Alignments>
            <Gobo rotation="15.0">breakup.png</Gobo>
            <ChildList>
              <Fixture uuid="FX-CHILD" name="Sub Attachment">
                <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,-500}</Matrix>
                <FixtureID>15</FixtureID>
              </Fixture>
            </ChildList>
          </Fixture>
          <Fixture uuid="FX-MP" name="Profile Twin" multipatch="FX-PARENT">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,-3000,6000}</Matrix>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "mvr16.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("tile.glb", glb_bytes)

    app = CoreApplication(settings=None)
    summary = import_mvr_into_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=True
    )
    # Symdef + Symbol + Geometry3D/Matrix: X = 2.0 + 0.5 + 1.0 + 0.0 = 3.5 m
    assert summary["scenery_meshes"] == 1
    assert len(app.lightshow.scene_objects) == 1
    obj = app.lightshow.scene_objects[0]
    assert obj.position[0] == pytest.approx(3.5)

    # Parent (14) and child fixture in ChildList (15) both imported as patched devices
    assert set(app.lightshow.patch.devices.keys()) == {14, 15}
    dev14 = app.lightshow.patch.devices[14]
    assert dev14.group == "Perche 1"
    assert dev14.static_gobo == "breakup.png"
    assert dev14.mvr_uuid == "FX-PARENT"
    # Alignment (0, 0.6, -0.8) from (0, -3, 6) hits z=0 at t=7.5 -> y = 1.5
    assert dev14.focus_point == pytest.approx((0.0, 1.5, 0.0))

    # Multipatch fixture inherited parent ID 14 as PatchPart 2 without overwriting
    assert len(app.lightshow.plot_fixtures) == 0
    assert len(dev14.parts) == 1
    assert dev14.parts[0].part_number == 2
    assert dev14.parts[0].label == "Profile Twin"
    assert dev14.parts[0].mvr_uuid == "FX-MP"

    # Layer mvr_uuid preserved
    stage_layer = next(
        layer
        for layer in app.lightshow.plan_layers
        if layer.id == "stage" or layer.mvr_uuid == "LAY-1"
    )
    assert stage_layer is not None


def _make_minimal_3ds(
    verts_mm: list[tuple[float, float, float]],
    faces: list[tuple[int, int, int]],
    rgb: tuple[int, int, int] = (200, 100, 50),
    mat_name: str = "Steel",
) -> bytes:
    """Build a minimal valid binary `.3ds` mesh buffer."""
    import struct  # pylint: disable=import-outside-toplevel

    def _chunk(cid: int, payload: bytes) -> bytes:
        return struct.pack("<HI", cid, 6 + len(payload)) + payload

    # Material chunk
    rgb_c = _chunk(0x0011, struct.pack("<BBB", *rgb))
    diff_c = _chunk(0xA020, rgb_c)
    mname_c = _chunk(0xA000, mat_name.encode("ascii") + b"\x00")
    mat_c = _chunk(0xAFFF, mname_c + diff_c)

    # Vertices + Faces + Material group
    v_payload = struct.pack("<H", len(verts_mm)) + b"".join(
        struct.pack("<fff", *v) for v in verts_mm
    )
    v_c = _chunk(0x4110, v_payload)
    mg_payload = (
        mat_name.encode("ascii")
        + b"\x00"
        + struct.pack("<H", len(faces))
        + b"".join(struct.pack("<H", i) for i in range(len(faces)))
    )
    mg_c = _chunk(0x4130, mg_payload)
    f_payload = (
        struct.pack("<H", len(faces))
        + b"".join(struct.pack("<HHHH", a, b, c, 0) for a, b, c in faces)
        + mg_c
    )
    f_c = _chunk(0x4120, f_payload)
    tri_c = _chunk(0x4100, v_c + f_c)
    obj_c = _chunk(0x4000, b"MeshObj\x00" + tri_c)
    ed_c = _chunk(0x3D3D, mat_c + obj_c)
    return _chunk(0x4D4D, ed_c)


def test_decode_3ds_and_import_scenery_and_truss(tmp_path: pathlib.Path) -> None:
    """3DS meshes decode to meters with material colors for scenery and trusses."""
    from olc.files.mvr.mesh3ds import decode_3ds  # pylint: disable=import-outside-toplevel
    from olc.files.mvr.parser import parse_mvr_archive  # pylint: disable=import-outside-toplevel

    raw_3ds = _make_minimal_3ds(
        verts_mm=[(-3000.0, 0.0, 0.0), (3000.0, 0.0, 0.0), (0.0, 1000.0, 0.0)],
        faces=[(0, 1, 2)],
        rgb=(255, 128, 0),
    )
    prims = decode_3ds(raw_3ds)
    assert len(prims) == 1
    assert prims[0].vertices[0] == pytest.approx((-3.0, 0.0, 0.0))
    assert prims[0].vertices[1] == pytest.approx((3.0, 0.0, 0.0))
    assert prims[0].color[0] == pytest.approx(1.0, abs=0.01)
    assert prims[0].color[1] == pytest.approx(0.5, abs=0.02)

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Scenery3DS">
        <ChildList>
          <SceneObject name="Deck">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
            <Geometries><Geometry3D fileName="deck.3ds"/></Geometries>
          </SceneObject>
          <Truss uuid="TR-3DS" name="Bridge 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,2000,6000}</Matrix>
            <Geometries><Geometry3D fileName="deck.3ds"/></Geometries>
          </Truss>
        </ChildList>
      </Layer>
      <Layer name="Dimensions">
        <ChildList>
          <SceneObject name="DimText">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
            <Geometries><Geometry3D fileName="deck.3ds"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "scene3ds.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("deck.3ds", raw_3ds)

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=True)
    # Dimensions layer skipped; only Scenery3DS kept
    assert parsed["summary"]["scenery_meshes"] == 1
    assert parsed["summary"]["scenery_triangles"] == 1
    # Truss pipe extracted from 3DS span [-3..+3]m at Y=2m, Z=6m
    assert len(parsed["lighting_pipes"]) == 1
    pipe = parsed["lighting_pipes"][0]
    assert pipe["name"] == "Bridge 1"
    assert pipe["x_min"] == pytest.approx(-3.0, abs=0.05)
    assert pipe["x_max"] == pytest.approx(3.0, abs=0.05)
    assert pipe["z"] == pytest.approx(6.0, abs=0.05)


def test_decode_gltf_base64_and_external_bin_in_mvr(tmp_path: pathlib.Path) -> None:
    """Both base64-embedded and external `.bin` `.gltf` meshes decode in MVR."""
    import base64  # pylint: disable=import-outside-toplevel
    import json  # pylint: disable=import-outside-toplevel
    import struct  # pylint: disable=import-outside-toplevel

    from olc.files.mvr.glb import decode_gltf  # pylint: disable=import-outside-toplevel
    from olc.files.mvr.parser import parse_mvr_archive  # pylint: disable=import-outside-toplevel

    bin_blob = struct.pack(
        "<9f3H",
        0.0,
        0.0,
        0.0,
        2.0,
        0.0,
        0.0,
        0.0,
        0.0,
        -2.0,
        0,
        1,
        2,
    )
    b64 = base64.b64encode(bin_blob).decode("ascii")
    gltf_doc = {
        "asset": {"version": "2.0"},
        "buffers": [
            {
                "uri": f"data:application/octet-stream;base64,{b64}",
                "byteLength": len(bin_blob),
            }
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
    }
    prims = decode_gltf(json.dumps(gltf_doc).encode("utf-8"))
    assert len(prims) == 1
    assert len(prims[0].vertices) == 3

    # External .bin inside MVR archive
    gltf_ext = dict(gltf_doc)
    gltf_ext["buffers"] = [{"uri": "mesh.bin", "byteLength": len(bin_blob)}]
    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Stage">
        <ChildList>
          <SceneObject name="Floor">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
            <Geometries><Geometry3D fileName="floor.gltf"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "gltf_ext.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("floor.gltf", json.dumps(gltf_ext))
        mz.writestr("mesh.bin", bin_blob)

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=True)
    assert parsed["summary"]["scenery_meshes"] == 1
    assert parsed["summary"]["scenery_triangles"] == 1


def test_mvr16_multibreak_function_groups_classing_unit_and_gel(
    tmp_path: pathlib.Path,
) -> None:
    """MVR 1.6 Function groups, Classing, UnitNumber, Filter gel, and multi-break."""
    import xml.etree.ElementTree as ET  # pylint: disable=import-outside-toplevel

    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        _parse_dmx_addresses,
        import_mvr_into_lightshow,
    )
    from olc.show.group import Group  # pylint: disable=import-outside-toplevel

    fx_el = ET.fromstring(
        "<Fixture><Addresses>"
        '<Address break="1">1.10</Address>'
        '<Address break="2">2.25</Address>'
        "</Addresses></Fixture>"
    )
    assert _parse_dmx_addresses(fx_el) == {1: (1, 10), 2: (2, 25)}

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <AUXData>
      <Class uuid="CLS-1" name="Front Wash Class"/>
    </AUXData>
    <Layers>
      <Layer name="MVR">
        <ChildList>
          <Fixture uuid="FX-1" name="Fixture">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-2000,-3000,5000}</Matrix>
            <FixtureIDNumeric>21</FixtureIDNumeric>
            <UnitNumber>3</UnitNumber>
            <Function>Front Wash</Function>
            <Classing>CLS-1</Classing>
            <Filter>L201</Filter>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-2" name="Wash R">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,-3000,5000}</Matrix>
            <FixtureIDNumeric>22</FixtureIDNumeric>
            <Function>Front Wash</Function>
            <Classing>CLS-1</Classing>
            <UserData><Data provider="Vectorworks"><Gel>R80</Gel></Data></UserData>
            <Addresses><Address break="1">1.2</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "mvr16_meta.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    app = CoreApplication(settings=None)
    # Pre-existing group 1 must NOT be overwritten
    app.lightshow.groups.add(Group(1.0, [1], "Existing"))

    summary = import_mvr_into_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=False
    )
    assert summary["group_count"] == 1
    g1 = app.lightshow.groups.get(1.0)
    assert g1 is not None
    assert g1.text == "Existing"
    g2 = app.lightshow.groups.get(2.0)
    assert g2 is not None
    assert g2.text == "Front Wash"
    assert g2.channels == [21, 22]

    dev21 = app.lightshow.patch.devices[21]
    assert dev21.gel == "L201"
    assert "#3" in dev21.label
    assert dev21.layer == "front_wash_class"
    assert dev21.group == "Front Wash Class"

    dev22 = app.lightshow.patch.devices[22]
    assert dev22.gel == "R80"


def test_mvr_local_gdtf_fallback_and_missing_diagnostics(
    tmp_path: pathlib.Path,
) -> None:
    """Resolve GDTFSpec from local fixture_library when omitted from MVR ZIP."""
    from olc.devices.channel import ChannelType  # pylint: disable=import-outside-toplevel
    from olc.devices.device import FixtureType  # pylint: disable=import-outside-toplevel
    from olc.devices.fixture import (  # pylint: disable=import-outside-toplevel
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
    )
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        import_mvr_into_lightshow,
    )

    app = CoreApplication(settings=None)
    app.lightshow.fixture_library.register(
        FixtureDefinition(
            manufacturer="Robe",
            model="Robin T1 Profile",
            fixture_type=FixtureType.MOVING_HEAD,
            default_beam_angle=18.0,
            dmx_modes=[
                DmxModeDefinition(
                    name="Standard",
                    channel_defs=[
                        ChannelDefinition(ChannelType.INTENSITY, 0, label="Dimmer"),
                        ChannelDefinition(ChannelType.PAN, 1, label="Pan"),
                    ],
                )
            ],
        )
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Rig">
        <ChildList>
          <Fixture uuid="FX-LOC" name="T1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,6000}</Matrix>
            <FixtureIDNumeric>31</FixtureIDNumeric>
            <GDTFSpec>Robe@Robin_T1_Profile.gdtf</GDTFSpec>
            <GDTFMode>Standard</GDTFMode>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-MISS" name="Unknown">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,6000}</Matrix>
            <FixtureIDNumeric>32</FixtureIDNumeric>
            <GDTFSpec>Acme@GhostLight_9000.gdtf</GDTFSpec>
            <Addresses><Address break="1">1.10</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-DUP" name="Duplicate ID">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,0,6000}</Matrix>
            <FixtureIDNumeric>32</FixtureIDNumeric>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "local_gdtf.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    summary = import_mvr_into_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=False
    )
    assert summary["gdtf_local"] == 1
    assert summary["gdtf_embedded"] == 0
    assert summary["gdtf_missing"] == 2
    assert summary["missing_gdtf_specs"] == ["Acme@GhostLight_9000.gdtf"]
    assert summary["duplicate_fixture_ids"] == 1

    dev31 = app.lightshow.patch.devices[31]
    assert dev31.manufacturer == "Robe"
    assert dev31.model == "Robin T1 Profile"
    assert len(dev31.channels) == 2


def test_mvr_incremental_merge_by_uuid_preserves_patch_and_layers(
    tmp_path: pathlib.Path,
) -> None:
    """Re-importing a revised MVR with merge_by_uuid updates geometry safely."""
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        import_mvr_into_lightshow,
        update_mvr_in_lightshow,
    )

    xml_v1 = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-V1" name="LX 1">
        <ChildList>
          <Truss uuid="PIPE-1" name="Truss A">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
          </Truss>
          <Fixture uuid="FX-10" name="Spot 10">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-1000,0,5000}</Matrix>
            <FixtureIDNumeric>10</FixtureIDNumeric>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-11" name="Spot 11">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,5000}</Matrix>
            <FixtureIDNumeric>11</FixtureIDNumeric>
            <Addresses><Address break="1">1.2</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_v1 = tmp_path / "show_v1.mvr"
    with zipfile.ZipFile(mvr_v1, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml_v1)

    app = CoreApplication(settings=None)
    import_mvr_into_lightshow(
        app.lightshow, mvr_v1, recenter_xy=False, include_scenery=False
    )

    # Simulate user edits in OLC: lock layer and re-patch fixture 10 to U2.50
    lx1 = next(
        layer for layer in app.lightshow.plan_layers if layer.mvr_uuid == "LAY-V1"
    )
    lx1.locked = True
    dev10 = app.lightshow.patch.devices[10]
    dev10.channels[0].universe = 2
    dev10.channels[0].address = 50

    # Revised MVR v2: FX-10 moved + gel added, FX-11 removed, FX-12 added, PIPE-1 raised
    xml_v2 = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-V1" name="LX 1 Renamed">
        <ChildList>
          <Truss uuid="PIPE-1" name="Truss A High">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,7500}</Matrix>
          </Truss>
          <Fixture uuid="FX-10" name="Spot 10">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-2500,1000,7500}</Matrix>
            <FixtureIDNumeric>10</FixtureIDNumeric>
            <Filter>L202</Filter>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-12" name="Spot 12 New">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{3000,0,7500}</Matrix>
            <FixtureIDNumeric>12</FixtureIDNumeric>
            <Addresses><Address break="1">1.3</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_v2 = tmp_path / "show_v2.mvr"
    with zipfile.ZipFile(mvr_v2, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml_v2)

    summary = update_mvr_in_lightshow(
        app.lightshow, mvr_v2, recenter_xy=False, include_scenery=False
    )
    assert summary["updated_devices"] == 1
    assert summary["added_devices"] == 1
    assert summary["missing_in_mvr"] == 1
    assert summary["updated_pipes"] == 1

    # Fixture 10 moved and got gel, but kept user DMX patch U2.50
    assert app.lightshow.patch.devices[10].position == pytest.approx((-2.5, 1.0, 7.5))
    assert app.lightshow.patch.devices[10].gel == "L202"
    assert app.lightshow.patch.devices[10].channels[0].universe == 2
    assert app.lightshow.patch.devices[10].channels[0].address == 50

    # Fixture 11 preserved safely; Fixture 12 added
    assert 11 in app.lightshow.patch.devices
    assert 12 in app.lightshow.patch.devices

    # Layer renamed while keeping user lock=True
    assert lx1.name == "LX 1 Renamed"
    assert lx1.locked is True

    # Truss pipe updated in place
    pipe = next(p for p in app.lightshow.lighting_pipes if p.mvr_uuid == "PIPE-1")
    assert pipe.name == "Truss A High"
    assert pipe.z == pytest.approx(7.5)


def test_mvr16_overwrites_apply_gobo_and_filter(tmp_path: pathlib.Path) -> None:
    """MVR 1.6 `<Overwrites>` fills missing gobo/filter without overriding explicit."""
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        import_mvr_into_lightshow,
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Stage">
        <ChildList>
          <Fixture uuid="FX-OW1" name="Profile 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureIDNumeric>41</FixtureIDNumeric>
            <Overwrites>
              <Overwrite universal="star.png" target="Gobo1.Slot1"/>
              <Overwrite universal="L201" target="Color1.Filter"/>
            </Overwrites>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-OW2" name="Profile 2">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,5000}</Matrix>
            <FixtureIDNumeric>42</FixtureIDNumeric>
            <Gobo>explicit.png</Gobo>
            <Filter>R80</Filter>
            <Overwrites>
              <Overwrite universal="ignored.png" target="Gobo1.Slot1"/>
              <Overwrite universal="L202" target="Color1.Filter"/>
            </Overwrites>
            <Addresses><Address break="1">1.2</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "overwrites.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    app = CoreApplication(settings=None)
    summary = import_mvr_into_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=False
    )
    assert summary["overwrites_applied"] == 2
    assert app.lightshow.patch.devices[41].static_gobo == "star.png"
    assert app.lightshow.patch.devices[41].gel == "L201"
    # Explicit Gobo/Filter are preserved over Overwrites
    assert app.lightshow.patch.devices[42].static_gobo == "explicit.png"
    assert app.lightshow.patch.devices[42].gel == "R80"


def test_mvr16_protocols_and_rdm_extracted(tmp_path: pathlib.Path) -> None:
    """MVR 1.6 `<Protocols>`, `<FTRDM>`, and `<Addresses>/<Network>` are parsed."""
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        parse_mvr_archive,
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Net">
        <ChildList>
          <Fixture uuid="FX-NET1" name="Node Fix">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureIDNumeric>51</FixtureIDNumeric>
            <Protocols>
              <Protocol name="sACN" type="DMX" version="1.0"/>
              <FTRDM manufacturer="0x5253" device_model_id="0x0001"/>
            </Protocols>
            <Addresses>
              <Address break="1">1.1</Address>
              <Network dmxprotocol="Art-Net" ipv4="2.0.0.10" subnetmask="255.0.0.0"/>
            </Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "protocols.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=False)
    assert parsed["summary"]["protocols"] == ["Art-Net", "sACN"]
    assert parsed["summary"]["rdm_fixtures"] == 1
    assert len(parsed["protocols"]) == 2
    artnet = next(p for p in parsed["protocols"] if p["protocol"] == "Art-Net")
    assert artnet["ipv4"] == "2.0.0.10"


def test_format_mvr_summary_info_and_warnings() -> None:
    """`format_mvr_summary` formats clean INFO and WARNING messages."""
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        format_mvr_summary,
    )

    ok_title, ok_body, ok_warn = format_mvr_summary(
        {
            "total_fixtures": 4,
            "patched_devices": 4,
            "plot_fixtures": 0,
            "group_count": 2,
            "layer_count": 1,
            "lighting_pipes": 1,
            "scenery_meshes": 1,
            "scenery_triangles": 120,
            "gdtf_embedded": 4,
            "gdtf_local": 0,
            "gdtf_missing": 0,
            "missing_gdtf_specs": [],
            "duplicate_fixture_ids": 0,
            "protocols": ["sACN"],
            "rdm_fixtures": 2,
        }
    )
    assert not ok_warn
    assert "Completed" in ok_title
    assert "sACN" in ok_body

    w_title, w_body, w_warn = format_mvr_summary(
        {
            "total_fixtures": 2,
            "patched_devices": 1,
            "plot_fixtures": 1,
            "gdtf_missing": 1,
            "missing_gdtf_specs": ["Acme@Foo.gdtf"],
            "duplicate_fixture_ids": 1,
        }
    )
    assert w_warn
    assert "Warnings" in w_title
    assert "Acme@Foo.gdtf" in w_body
    assert "duplicate" in w_body


def test_mvr_scenery_skip_annotation_layers_toggle(tmp_path: pathlib.Path) -> None:
    """`skip_annotation_layers` toggles annotation-layer filtering and counts."""
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        format_mvr_summary,
        parse_mvr_archive,
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Stage">
        <ChildList>
          <SceneObject name="Deck">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
      <Layer name="Dimensions">
        <ChildList>
          <SceneObject name="DimLine">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "ann_filter.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("tri.glb", _make_minimal_glb((0.5, 0.5, 0.5)))

    parsed_skip = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=True)
    assert parsed_skip["summary"]["scenery_triangles"] == 1
    assert parsed_skip["summary"]["scenery_skipped_layers"] == 1
    assert parsed_skip["summary"]["scenery_skipped_budget"] == 0
    _, body_skip, warn_skip = format_mvr_summary(parsed_skip["summary"])
    assert not warn_skip
    assert "annotation-layer" in body_skip

    parsed_keep = parse_mvr_archive(
        mvr_path,
        recenter_xy=False,
        include_scenery=True,
        skip_annotation_layers=False,
    )
    assert parsed_keep["summary"]["scenery_triangles"] == 2
    assert parsed_keep["summary"]["scenery_skipped_layers"] == 0
    assert parsed_keep["summary"]["scenery_skipped_budget"] == 0


def test_mvr_scenery_triangle_budget_and_unlimited(tmp_path: pathlib.Path) -> None:
    """`max_scenery_triangles` reports budget-skipped objects and supports `None`."""
    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        format_mvr_summary,
        parse_mvr_archive,
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Stage">
        <ChildList>
          <SceneObject name="Wall A">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
          <SceneObject name="Wall B">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "budget.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("tri.glb", _make_minimal_glb((0.6, 0.6, 0.6)))

    parsed_cap = parse_mvr_archive(
        mvr_path,
        recenter_xy=False,
        include_scenery=True,
        max_scenery_triangles=1,
    )
    assert parsed_cap["summary"]["scenery_triangles"] == 1
    assert parsed_cap["summary"]["scenery_skipped_budget"] == 1
    _, body_cap, warn_cap = format_mvr_summary(parsed_cap["summary"])
    assert warn_cap
    assert "triangle budget" in body_cap

    parsed_unlim = parse_mvr_archive(
        mvr_path,
        recenter_xy=False,
        include_scenery=True,
        max_scenery_triangles=None,
    )
    assert parsed_unlim["summary"]["scenery_triangles"] == 2
    assert parsed_unlim["summary"]["scenery_skipped_budget"] == 0
    _, _, warn_unlim = format_mvr_summary(parsed_unlim["summary"])
    assert not warn_unlim


def test_mvr_parser_respects_include_scenery_flag(tmp_path: pathlib.Path) -> None:
    """`MvrParser.read_sync` skips 3D scenery when `mvr_include_scenery` is False."""
    from olc.files.file_type import FileType
    from olc.files.import_file import ImportFile

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Stage">
        <ChildList>
          <SceneObject name="Deck">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "preview_skip.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("tri.glb", _make_minimal_glb((0.5, 0.5, 0.5)))

    app = CoreApplication(settings=None)
    imp = ImportFile(app.lightshow, mvr_path, FileType.MVR, importation=True)
    imp.actions["mvr_include_scenery"] = False
    imp.parse_sync(auto_import=False)
    assert imp.data.data["scenery"] == []
    assert imp.data.data["mvr_summary"]["scenery_triangles"] == 0


def test_mvr_scenery_budget_early_exit_and_progress(
    tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """Budget saturation stops decoding remaining `.glb` files and emits progress."""
    from olc.core.progress import ProgressEvent, ProgressManager
    from olc.files.mvr import parser as mp
    from olc.files.mvr.glb import DecodedPrimitive

    objs = "\n".join(
        f'<SceneObject name="Obj{i}">'
        f'<Geometries><Geometry3D fileName="m{i}.glb"/></Geometries>'
        f"</SceneObject>"
        for i in range(25)
    )
    xml = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<GeneralSceneDescription verMajor="1" verMinor="6">\n'
        '  <Scene><Layers><Layer name="Stage">\n'
        f"    <ChildList>{objs}</ChildList>\n"
        "  </Layer></Layers></Scene>\n"
        "</GeneralSceneDescription>\n"
    )
    mvr_path = tmp_path / "early_exit.mvr"
    glb = _make_minimal_glb((0.5, 0.5, 0.5))
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        for i in range(25):
            mz.writestr(f"m{i}.glb", glb)

    decode_calls = 0
    orig_decode = mp._decode_geometry_file

    def _counting_decode(
        zf: zipfile.ZipFile,
        zip_lookup: dict[str, str],
        fn: str,
        cache: dict[str, list[DecodedPrimitive]],
    ) -> list[DecodedPrimitive]:
        nonlocal decode_calls
        decode_calls += 1
        return orig_decode(zf, zip_lookup, fn, cache)

    monkeypatch.setattr(mp, "_decode_geometry_file", _counting_decode)

    events: list[ProgressEvent] = []
    pm = ProgressManager(emitter=events.append)
    with pm.start("test.mvr", message="Start") as reporter:
        parsed = mp.parse_mvr_archive(
            mvr_path,
            recenter_xy=False,
            include_scenery=True,
            max_scenery_triangles=2,
            progress=reporter,
        )

    assert parsed["summary"]["scenery_triangles"] == 2
    assert parsed["summary"]["scenery_skipped_budget"] == 23
    # Only the first 2 meshes were decoded; remaining 23 were skipped without decoding
    assert decode_calls == 2
    assert any(ev.phase == "scenery" and ev.fraction is not None for ev in events)


def test_show_import_reuses_preparsed_import(
    tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """`show.import` reuses `_preparsed_import` without re-parsing and supports redo."""
    from olc.files.file_type import FileType
    from olc.files.import_file import ImportFile

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="LX 1">
        <ChildList>
          <Fixture uuid="FX-PRE1" name="Spot 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureIDNumeric>1</FixtureIDNumeric>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "preparsed.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    app = CoreApplication(settings=None)
    preparsed = ImportFile(app.lightshow, mvr_path, FileType.MVR, importation=True)
    preparsed.parse_sync(auto_import=False)

    parse_calls = 0
    orig_parse_sync = ImportFile.parse_sync

    def _counting_parse(self: ImportFile, auto_import: bool = True) -> None:
        nonlocal parse_calls
        parse_calls += 1
        orig_parse_sync(self, auto_import=auto_import)

    monkeypatch.setattr(ImportFile, "parse_sync", _counting_parse)

    opts = dict(preparsed.actions)
    opts["_preparsed_import"] = preparsed
    app.action_registry.execute("show.import", str(mvr_path), opts)
    assert parse_calls == 0
    assert 1 in app.lightshow.patch.devices
    assert app.last_mvr_summary is not None
    assert app.last_mvr_summary["patched_devices"] == 1

    # Undo & redo still work (redo re-parses cleanly since _preparsed_import was popped)
    app.history.undo()
    assert 1 not in app.lightshow.patch.devices
    app.history.redo()
    assert parse_calls == 1
    assert 1 in app.lightshow.patch.devices


def test_show_import_mvr_recenter_and_merge_by_uuid_with_undo(
    tmp_path: pathlib.Path,
) -> None:
    """`show.import` honours `mvr_recenter_xy=False` and `mvr_merge_by_uuid=True`."""
    from olc.files.file_type import FileType
    from olc.files.import_file import ImportFile

    xml_v1 = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-OPTB" name="LX 1">
        <ChildList>
          <Fixture uuid="FX-OPTB-1" name="Spot 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{20000,10000,5000}</Matrix>
            <FixtureIDNumeric>1</FixtureIDNumeric>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_v1 = tmp_path / "optb_v1.mvr"
    with zipfile.ZipFile(mvr_v1, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml_v1)

    app = CoreApplication(settings=None)
    imp = ImportFile(app.lightshow, mvr_v1, FileType.MVR, importation=True)
    imp.actions["mvr_recenter_xy"] = False
    imp.parse_sync(auto_import=False)
    # Without XY recentering, position stays at (20.0, 10.0, 5.0)
    assert imp.data.data["devices"][1]["position"] == pytest.approx((20.0, 10.0, 5.0))

    app.action_registry.execute("show.import", str(mvr_v1), {"mvr_recenter_xy": False})
    # User re-patches fixture 1 to U2.42
    dev1 = app.lightshow.patch.devices[1]
    dev1.channels[0].universe = 2
    dev1.channels[0].address = 42

    xml_v2 = xml_v1.replace("{20000,10000,5000}", "{25000,12000,6000}")
    mvr_v2 = tmp_path / "optb_v2.mvr"
    with zipfile.ZipFile(mvr_v2, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml_v2)

    app.action_registry.execute(
        "show.import",
        str(mvr_v2),
        {"mvr_recenter_xy": False, "mvr_merge_by_uuid": True},
    )
    assert app.lightshow.patch.devices[1].position == pytest.approx((25.0, 12.0, 6.0))
    assert app.lightshow.patch.devices[1].channels[0].universe == 2
    assert app.lightshow.patch.devices[1].channels[0].address == 42
    assert app.last_mvr_summary is not None
    assert app.last_mvr_summary["updated_devices"] == 1

    # Undo restores v1 position while keeping U2.42
    app.history.undo()
    assert app.lightshow.patch.devices[1].position == pytest.approx((20.0, 10.0, 5.0))
    assert app.lightshow.patch.devices[1].channels[0].address == 42


def test_mvr_wheels_overwrites_extract_gel_and_resolve_color(
    tmp_path: pathlib.Path,
) -> None:
    """Vectorworks `Wheels.<slot>.<slot>` overwrites populate `gel` and `gel_color`."""
    from olc.files.mvr.parser import parse_mvr_archive

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="LUX">
        <ChildList>
          <Fixture uuid="FX-W1" name="Fresnel 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureID>80</FixtureID>
            <Color>0.312712,0.329008,99.999960</Color>
            <Overwrites>
              <Overwrite target="Wheels.712 #114.712 #114"
                         universal="Wheels.712 #114.712 #114"/>
            </Overwrites>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-W2" name="Fresnel 2">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,5000}</Matrix>
            <FixtureID>81</FixtureID>
            <Color>0.312712,0.329008,99.999960</Color>
            <Overwrites>
              <Overwrite target="Wheels.053.053" universal="Wheels.053.053"/>
            </Overwrites>
            <Addresses><Address break="1">1.2</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-W3" name="Explicit CIE">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,0,5000}</Matrix>
            <FixtureID>82</FixtureID>
            <Color>0.64,0.33,50.0</Color>
            <Overwrites>
              <Overwrite target="Wheels.053.053" universal="Wheels.053.053"/>
            </Overwrites>
            <Addresses><Address break="1">1.3</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "wheels_gels.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=False)
    assert parsed["summary"]["overwrites_applied"] == 3
    assert parsed["devices"][80]["gel"] == "712 #114"
    assert parsed["devices"][80]["gel_color"] == "#3780ff"
    assert parsed["devices"][81]["gel"] == "053"
    assert parsed["devices"][81]["gel_color"] == "#d2d5ff"
    # Non-white explicit CIE <Color> is preserved over gel swatch lookup
    assert parsed["devices"][82]["gel"] == "053"
    assert parsed["devices"][82]["gel_color"] != "#d2d5ff"


_SAMPLE_VW_MVR = (
    pathlib.Path(__file__).resolve().parent / "data" / "sample_vw_synthetic_gdtf.mvr"
)


def test_vw_synthetic_gdtf_normalization_and_geometry_preservation() -> None:
    """Synthetic VW 4ch/0ch GDTFs normalize to 1ch Dimmer while keeping 3D/SVG art."""
    from olc.devices.gdtf import extract_gdtf_geometry_payload
    from olc.files.mvr.parser import format_mvr_summary, parse_mvr_archive

    assert _SAMPLE_VW_MVR.is_file()
    parsed = parse_mvr_archive(_SAMPLE_VW_MVR, recenter_xy=False, include_scenery=False)

    # 1. Synthetic 4ch Fresnel 5KW -> 1ch Dimmer + gel & GDTF link preserved
    dev_fresnel = parsed["devices"][80]
    assert dev_fresnel["fixture_type"] == "dimmer"
    assert len(dev_fresnel["channels"]) == 1
    assert dev_fresnel["channels"][0]["channel_type"] == "intensity"
    assert dev_fresnel["gel"] == "154"
    assert dev_fresnel["gdtf_id"] == "11111111-1111-4111-8111-111111111101"

    # Verify GDTF 3D .glb meshes + 2D thumbnail.svg are fully preserved on disk
    fresnel_def = next(
        fd for fd in parsed["fixture_definitions"] if fd["model"] == "Fresnel 5KW"
    )
    assert fresnel_def["fixture_type"] == "dimmer"
    gdtf_path = fresnel_def.get("gdtf_path", "")
    assert gdtf_path and pathlib.Path(gdtf_path).is_file()
    geom = extract_gdtf_geometry_payload(gdtf_path)
    assert geom is not None and geom["ok"] is True
    assert set(geom["models_glb"].keys()) >= {"Base", "Yoke", "Body"}
    assert geom["thumbnail_svg"] and "<svg" in geom["thumbnail_svg"]

    # 2. Synthetic 0ch PAR 64 -> 1ch Dimmer
    dev_par = parsed["devices"][10]
    assert dev_par["fixture_type"] == "dimmer"
    assert len(dev_par["channels"]) == 1
    assert dev_par["channels"][0]["channel_type"] == "intensity"

    # 3. Already-clean 1ch VW PC 1KW -> untouched 1ch Dimmer
    dev_pc = parsed["devices"][20]
    assert dev_pc["fixture_type"] == "dimmer"
    assert len(dev_pc["channels"]) == 1

    # 4. Real manufacturer 4ch Moving Head -> untouched 4ch Moving Head
    dev_mh = parsed["devices"][30]
    assert dev_mh["fixture_type"] == "moving_head"
    assert len(dev_mh["channels"]) == 4

    # 5. Summary & formatted report
    summary = parsed["summary"]
    assert summary["vw_synthetic_normalized"] == 2
    assert summary["vw_synthetic_4ch_models"] == ["Fresnel 5KW"]
    assert summary["vw_synthetic_0ch_models"] == ["PAR 64"]
    assert summary["vw_synthetic_4ch_warnings"] == []
    _title, body, has_warnings = format_mvr_summary(summary)
    assert has_warnings is False
    assert "Fresnel 5KW" in body
    assert "2 fixture(s)" in body


def test_vw_synthetic_gdtf_normalization_disabled_warns() -> None:
    """Disabling VW normalization keeps raw 4ch channels and emits a summary warning."""
    from olc.files.mvr.parser import format_mvr_summary, parse_mvr_archive

    parsed = parse_mvr_archive(
        _SAMPLE_VW_MVR,
        recenter_xy=False,
        include_scenery=False,
        normalize_vw_synthetic_gdtf=False,
    )
    dev_fresnel = parsed["devices"][80]
    assert dev_fresnel["fixture_type"] == "moving_head"
    assert len(dev_fresnel["channels"]) == 4

    summary = parsed["summary"]
    assert summary["vw_synthetic_normalized"] == 0
    assert summary["vw_synthetic_4ch_warnings"] == ["Fresnel 5KW"]
    _title, body, has_warnings = format_mvr_summary(summary)
    assert has_warnings is True
    assert "Fresnel 5KW" in body


def test_detect_synthetic_vw_gdtf_no_false_positives() -> None:
    """Real moving heads and non-VW custom GDTFs must never be flagged as synthetic."""
    from olc.devices.channel import ChannelType
    from olc.devices.fixture import (
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
        FixtureType,
    )
    from olc.devices.gdtf import detect_synthetic_vw_gdtf

    def _make_4ch(
        *,
        manufacturer: str = "Custom",
        rev: str = "Created from Vectorworks with customized user data",
        pan_default: int = 0,
        pan_fine: int | None = None,
        zoom_bounds: tuple[float, float] = (0.0, 1.0),
    ) -> FixtureDefinition:
        return FixtureDefinition(
            manufacturer=manufacturer,
            model="Test Fixture",
            fixture_type=FixtureType.MOVING_HEAD,
            gdtf_revision_text=rev,
            dmx_modes=[
                DmxModeDefinition(
                    name="DMX Mode",
                    channel_defs=[
                        ChannelDefinition(ChannelType.INTENSITY, offset=0),
                        ChannelDefinition(
                            ChannelType.PAN,
                            offset=1,
                            fine_offset=pan_fine,
                            default_value=pan_default,
                        ),
                        ChannelDefinition(
                            ChannelType.TILT, offset=2, default_value=pan_default
                        ),
                        ChannelDefinition(
                            ChannelType.ZOOM,
                            offset=3,
                            physical_min=zoom_bounds[0],
                            physical_max=zoom_bounds[1],
                        ),
                    ],
                )
            ],
        )

    assert detect_synthetic_vw_gdtf(_make_4ch()) == "vw_synthetic_4ch"
    assert detect_synthetic_vw_gdtf(_make_4ch(manufacturer="Robe")) is None
    assert detect_synthetic_vw_gdtf(_make_4ch(rev="Hand-crafted GDTF")) is None
    assert detect_synthetic_vw_gdtf(_make_4ch(pan_default=128)) is None
    assert detect_synthetic_vw_gdtf(_make_4ch(pan_fine=4)) is None
    assert detect_synthetic_vw_gdtf(_make_4ch(zoom_bounds=(10.0, 50.0))) is None


def test_mvr_scenery_creates_per_layer_plan_layers(tmp_path: pathlib.Path) -> None:
    """MVR scenery layers create dedicated locked PlanLayers and tag each mesh."""
    from olc.files.mvr.parser import parse_mvr_archive

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-DRAP" name="DRAPERIE">
        <ChildList>
          <SceneObject name="Pendrillon 1">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
      <Layer uuid="LAY-DEC" name="Décor">
        <ChildList>
          <SceneObject name="Mur fond">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
      <Layer uuid="LAY-COT" name="COTATIONS">
        <ChildList>
          <SceneObject name="Cote 1">
            <Geometries><Geometry3D fileName="tri.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "scenery_layers.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("tri.glb", _make_minimal_glb((0.2, 0.2, 0.2)))

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=True)
    layer_by_id = {ly["id"]: ly for ly in parsed["plan_layers"]}

    # DRAPERIE and Décor have active scenery meshes -> dedicated PlanLayers
    assert "draperie" in layer_by_id
    assert layer_by_id["draperie"]["name"] == "DRAPERIE"
    assert layer_by_id["draperie"]["locked"] is True
    assert layer_by_id["draperie"]["mvr_uuid"] == "LAY-DRAP"
    assert 20 < layer_by_id["draperie"]["order"] < 30

    decor_layers = [ly for ly in parsed["plan_layers"] if ly["name"] == "Décor"]
    assert len(decor_layers) == 1
    decor_id = decor_layers[0]["id"]
    assert decor_layers[0]["mvr_uuid"] == "LAY-DEC"

    # Filtered annotation layer COTATIONS must not create an empty PlanLayer
    assert not any(ly["name"] == "COTATIONS" for ly in parsed["plan_layers"])

    # Each scenery object carries its MVR layer ID
    mesh_layers = {m["layer"] for m in parsed["scene_objects"]}
    assert mesh_layers == {"draperie", decor_id}


def _make_box_glb(lx: float, ly: float, lz: float) -> bytes:
    """Build a valid binary glTF 2.0 (.glb) box of size (lx, ly, lz) in Z-up meters."""
    import json
    import struct

    # glTF is Y-up (x, y_up, z_fwd) -> OLC Z-up (x, -z_fwd, y_up)
    # Corners spanning X:[0, lx], Y_zup:[0, ly], Z_zup:[0, lz]
    verts = [
        (0.0, 0.0, 0.0),
        (lx, 0.0, 0.0),
        (lx, 0.0, -ly),
        (0.0, 0.0, -ly),
        (0.0, lz, 0.0),
        (lx, lz, 0.0),
        (lx, lz, -ly),
        (0.0, lz, -ly),
    ]
    tris = [
        (0, 1, 2),
        (0, 2, 3),
        (4, 5, 6),
        (4, 6, 7),
        (0, 1, 5),
        (0, 5, 4),
        (2, 3, 7),
        (2, 7, 6),
        (1, 2, 6),
        (1, 6, 5),
        (3, 0, 4),
        (3, 4, 7),
    ]
    pos_bytes = b"".join(struct.pack("<3f", *v) for v in verts)
    idx_bytes = b"".join(struct.pack("<3H", *t) for t in tris)
    bin_raw = pos_bytes + idx_bytes
    while len(bin_raw) % 4 != 0:
        bin_raw += b"\x00"

    gltf = {
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "buffers": [{"byteLength": len(bin_raw)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos_bytes)},
            {"buffer": 0, "byteOffset": len(pos_bytes), "byteLength": len(idx_bytes)},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": len(verts),
                "type": "VEC3",
                "min": [0.0, 0.0, -ly],
                "max": [lx, lz, 0.0],
            },
            {
                "bufferView": 1,
                "componentType": 5123,
                "count": len(tris) * 3,
                "type": "SCALAR",
            },
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
    }
    json_raw = json.dumps(gltf, separators=(",", ":")).encode("utf-8")
    while len(json_raw) % 4 != 0:
        json_raw += b" "
    total_len = 12 + 8 + len(json_raw) + 8 + len(bin_raw)
    header = struct.pack("<3I", 0x46546C67, 2, total_len)
    c0 = struct.pack("<2I", len(json_raw), 0x4E4F534A) + json_raw
    c1 = struct.pack("<2I", len(bin_raw), 0x004E4942) + bin_raw
    return header + c0 + c1


def test_mvr_drapery_detection_and_height_normalization(
    tmp_path: pathlib.Path,
) -> None:
    """MVR drapery detection converts thin soft goods and fixes anomalous VW heights."""
    from olc.files.mvr.parser import format_mvr_summary, parse_mvr_archive

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="LUX">
        <ChildList>
          <Fixture uuid="FX-D1" name="Spot 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,8000}</Matrix>
            <FixtureIDNumeric>1</FixtureIDNumeric>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
      <Layer name="DRAPERIE">
        <ChildList>
          <SceneObject name="Rideau cintré">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-6000,-1000,6500}</Matrix>
            <Geometries><Geometry3D fileName="border.glb"/></Geometries>
          </SceneObject>
          <SceneObject name="Rideau cintré">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-6000,1000,6500}</Matrix>
            <Geometries><Geometry3D fileName="leg.glb"/></Geometries>
          </SceneObject>
          <SceneObject name="Rideau cintré">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-5000,5000,-2000}</Matrix>
            <Geometries><Geometry3D fileName="backdrop.glb"/></Geometries>
          </SceneObject>
          <SceneObject name="Caisson">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
            <Geometries><Geometry3D fileName="cube.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "drapery_detect.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("border.glb", _make_box_glb(12.0, 0.14, 2.0))
        mz.writestr("leg.glb", _make_box_glb(2.0, 0.14, 2.0))
        mz.writestr("backdrop.glb", _make_box_glb(10.0, 0.14, 2.0))
        mz.writestr("cube.glb", _make_box_glb(2.0, 2.0, 2.0))

    # 1. Default: detect_drapery=True, normalize_drapery_heights=True
    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=True)
    draps = parsed["draperies"]
    assert len(draps) == 3
    by_kind = {d["kind"]: d for d in draps}
    assert set(by_kind.keys()) == {"border", "leg", "curtain"}

    # Border already valid (6.5..8.5 m) -> untouched
    assert by_kind["border"]["z_top"] == pytest.approx(8.5, abs=0.05)
    assert by_kind["border"]["height"] == pytest.approx(2.0, abs=0.05)

    # Floating leg (6.5..8.5 m) -> normalized to drop to floor (0..8.5 m)
    assert by_kind["leg"]["z_top"] == pytest.approx(8.5, abs=0.05)
    assert by_kind["leg"]["height"] == pytest.approx(8.5, abs=0.05)

    # Underground backdrop (-2..0 m) -> normalized to fixture trim Z (0..8.0 m)
    assert by_kind["curtain"]["z_top"] == pytest.approx(8.0, abs=0.05)
    assert by_kind["curtain"]["height"] == pytest.approx(8.0, abs=0.05)

    # Bulky cube stays in scenery (not converted to drapery)
    assert parsed["summary"]["draperies_detected"] == 3
    assert parsed["summary"]["draperies_heights_normalized"] == 2
    assert parsed["summary"]["scenery_meshes"] == 1
    _title, body, _warn = format_mvr_summary(parsed["summary"])
    assert "3 editable object(s)" in body
    assert "2 anomalous height(s)" in body

    # 2. detect_drapery=True, normalize_drapery_heights=False -> raw heights preserved
    parsed_raw = parse_mvr_archive(
        mvr_path,
        recenter_xy=False,
        include_scenery=True,
        detect_drapery=True,
        normalize_drapery_heights=False,
    )
    assert len(parsed_raw["draperies"]) == 3
    assert parsed_raw["summary"]["draperies_heights_normalized"] == 0
    raw_leg = next(d for d in parsed_raw["draperies"] if d["kind"] == "leg")
    assert raw_leg["height"] == pytest.approx(2.0, abs=0.05)

    # 3. detect_drapery=False -> 0 draperies, all 4 objects remain in scenery
    parsed_off = parse_mvr_archive(
        mvr_path,
        recenter_xy=False,
        include_scenery=True,
        detect_drapery=False,
    )
    assert parsed_off["draperies"] == []
    assert parsed_off["summary"]["draperies_detected"] == 0
    assert parsed_off["summary"]["scenery_triangles"] == 48


def test_mvr_smart_merge_cascade_by_channel_and_dmx(
    tmp_path: pathlib.Path,
) -> None:
    """Smart merge matches existing fixtures by channel ID or primary DMX."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.mvr.parser import format_mvr_summary, update_mvr_in_lightshow

    app = CoreApplication(settings=None)
    # Manually patched show (no mvr_uuid on existing devices)
    app.lightshow.patch.devices[10] = LightingDevice(
        fixture_id=10,
        label="Face Jardin",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=10)],
        position=(0.0, 0.0, 0.0),
    )
    app.lightshow.patch.devices[20] = LightingDevice(
        fixture_id=20,
        label="Contre Cour",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=2, address=42)],
        position=(0.0, 0.0, 0.0),
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-SM" name="LX 1">
        <ChildList>
          <FocusPoint uuid="FP-MVR-1" name="Center">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,1500}</Matrix>
          </FocusPoint>
          <Fixture uuid="FX-CH10" name="MVR Spot 10">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-2000,3000,6500}</Matrix>
            <FixtureIDNumeric>10</FixtureIDNumeric>
            <Filter>L201</Filter>
            <Focus>FP-MVR-1</Focus>
            <Addresses><Address break="1">1.99</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-DMX20" name="MVR Spot 99">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,-3000,7000}</Matrix>
            <FixtureIDNumeric>99</FixtureIDNumeric>
            <Addresses><Address break="1">2.42</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-NEW30" name="New Wash">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureIDNumeric>30</FixtureIDNumeric>
            <Addresses><Address break="1">1.30</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "smart_merge.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    summary = update_mvr_in_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=False
    )
    assert summary["updated_devices"] == 2
    assert summary["updated_by_uuid"] == 0
    assert summary["updated_by_channel"] == 1
    assert summary["updated_by_dmx"] == 1
    assert summary["added_devices"] == 1
    assert summary["missing_in_mvr"] == 0

    # Channel 10 matched by FixtureID: 3D/gel/focus updated, DMX & label preserved
    d10 = app.lightshow.patch.devices[10]
    assert d10.position == pytest.approx((-2.0, 3.0, 6.5))
    assert d10.gel == "L201"
    assert d10.mvr_uuid == "FX-CH10"
    assert d10.focus_point == pytest.approx((0.0, 0.0, 1.5))
    assert d10.focus_point_uid == "fp-mvr-1"
    assert d10.label == "Face Jardin"
    assert (d10.channels[0].universe, d10.channels[0].address) == (1, 10)

    # Channel 20 matched by primary DMX U2.42 despite FixtureID=99: no duplicate 99
    d20 = app.lightshow.patch.devices[20]
    assert d20.position == pytest.approx((2.0, -3.0, 7.0))
    assert d20.mvr_uuid == "FX-DMX20"
    assert d20.label == "Contre Cour"
    assert (d20.channels[0].universe, d20.channels[0].address) == (2, 42)
    assert 99 not in app.lightshow.patch.devices

    # Channel 30 added cleanly
    assert 30 in app.lightshow.patch.devices

    _title, body, _warn = format_mvr_summary(summary)
    assert "Patch merge: 2 updated (1 channel, 1 DMX), 1 added" in body


def test_mvr_smart_merge_conflicting_uuid_protection(
    tmp_path: pathlib.Path,
) -> None:
    """An existing device with a different `mvr_uuid` is never overwritten."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.mvr.parser import update_mvr_in_lightshow

    app = CoreApplication(settings=None)
    app.lightshow.patch.devices[1] = LightingDevice(
        fixture_id=1,
        label="Original Spot",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=1)],
        position=(1.0, 2.0, 5.0),
        mvr_uuid="FX-ORIG-A",
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="LX 1">
        <ChildList>
          <Fixture uuid="FX-OTHER-B" name="Conflicting Spot">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{9000,9000,9000}</Matrix>
            <FixtureIDNumeric>1</FixtureIDNumeric>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "conflict_uuid.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    summary = update_mvr_in_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=False
    )
    assert summary["updated_devices"] == 0
    assert summary["missing_in_mvr"] == 1
    assert summary["added_devices"] == 0
    assert summary["duplicate_fixture_ids"] == 1

    # Existing device 1 untouched
    d1 = app.lightshow.patch.devices[1]
    assert d1.mvr_uuid == "FX-ORIG-A"
    assert d1.position == pytest.approx((1.0, 2.0, 5.0))
    # Incoming conflicting fixture safely demoted to plot_fixtures
    assert len(app.lightshow.plot_fixtures) == 1
    assert app.lightshow.plot_fixtures[0].mvr_uuid == "FX-OTHER-B"


def test_mvr_smart_merge_focus_points_and_draperies_preserve_manual(
    tmp_path: pathlib.Path,
) -> None:
    """Smart merge updates matching focus points & draperies and keeps manual ones."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.mvr.parser import update_mvr_in_lightshow
    from olc.show.lightshow import Drapery, FocusPoint

    app = CoreApplication(settings=None)
    app.lightshow.patch.devices[1] = LightingDevice(
        fixture_id=1,
        label="Face 1",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=1)],
        position=(0.0, 0.0, 5.0),
    )
    app.lightshow.focus_points.extend(
        [
            FocusPoint(uid="fp-user-center", name="Center", x=0.0, y=0.0, z=1.0),
            FocusPoint(uid="fp-manual", name="Manual Spot", x=3.0, y=1.0, z=1.2),
        ]
    )
    app.lightshow.draperies.extend(
        [
            Drapery(
                uid="drap-border",
                name="Border 1",
                kind="border",
                x1=-5.0,
                y1=-1.0,
                x2=5.0,
                y2=-1.0,
                z_top=6.0,
                height=1.5,
            ),
            Drapery(
                uid="drap-manual",
                name="Pendrillon Manuel",
                kind="leg",
                x1=-6.0,
                y1=2.0,
                x2=-4.0,
                y2=2.0,
                z_top=7.0,
                height=7.0,
            ),
        ]
    )

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="LUX">
        <ChildList>
          <FocusPoint uuid="FP-MVR-C" name="center">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,2000,1600}</Matrix>
          </FocusPoint>
          <FocusPoint uuid="FP-MVR-2" name="Upstage">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,4000,1500}</Matrix>
          </FocusPoint>
          <Fixture uuid="FX-1" name="Spot 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,8000}</Matrix>
            <FixtureIDNumeric>1</FixtureIDNumeric>
            <Focus>FP-MVR-C</Focus>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
      <Layer name="DRAPERIE">
        <ChildList>
          <SceneObject name="Rideau cintré">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-6000,-1000,6500}</Matrix>
            <Geometries><Geometry3D fileName="border.glb"/></Geometries>
          </SceneObject>
          <SceneObject name="Rideau Fond">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-5000,5000,-2000}</Matrix>
            <Geometries><Geometry3D fileName="backdrop.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "fp_drap_merge.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("border.glb", _make_box_glb(12.0, 0.14, 2.0))
        mz.writestr("backdrop.glb", _make_box_glb(10.0, 0.14, 2.0))

    summary = update_mvr_in_lightshow(
        app.lightshow, mvr_path, recenter_xy=False, include_scenery=True
    )
    assert summary["updated_focus_points"] == 1
    assert summary["added_focus_points"] == 1
    assert summary["updated_draperies"] == 1
    assert summary["added_draperies"] == 1

    # Focus points: existing 'Center' updated in place, manual preserved, Upstage added
    fp_by_uid = {fp.uid: fp for fp in app.lightshow.focus_points}
    assert set(fp_by_uid.keys()) == {"fp-user-center", "fp-manual", "fp-mvr-2"}
    assert (
        fp_by_uid["fp-user-center"].x,
        fp_by_uid["fp-user-center"].y,
        fp_by_uid["fp-user-center"].z,
    ) == pytest.approx((1.0, 2.0, 1.6))
    # Device 1's focus_point_uid was remapped to existing UID 'fp-user-center'
    assert app.lightshow.patch.devices[1].focus_point_uid == "fp-user-center"

    # Draperies: existing border updated in place, manual preserved, backdrop added
    drap_by_uid = {d.uid: d for d in app.lightshow.draperies}
    assert "drap-border" in drap_by_uid
    assert "drap-manual" in drap_by_uid
    assert len(app.lightshow.draperies) == 3
    assert drap_by_uid["drap-border"].z_top == pytest.approx(8.5, abs=0.05)


def test_mvr_import_file_auto_enables_merge_on_patched_show(
    tmp_path: pathlib.Path,
) -> None:
    """`ImportFile` auto-enables `mvr_merge_by_uuid` on an already-patched show."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.file_type import FileType
    from olc.files.import_file import ImportFile

    mvr_path = tmp_path / "dummy.mvr"
    mvr_path.write_bytes(b"")

    app_empty = CoreApplication(settings=None)
    imp_empty = ImportFile(
        app_empty.lightshow, mvr_path, FileType.MVR, importation=True
    )
    assert imp_empty.actions["mvr_merge_by_uuid"] is False

    app_patched = CoreApplication(settings=None)
    app_patched.lightshow.patch.devices[1] = LightingDevice(
        fixture_id=1,
        label="Face 1",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=1)],
    )
    imp_patched = ImportFile(
        app_patched.lightshow, mvr_path, FileType.MVR, importation=True
    )
    assert imp_patched.actions["mvr_merge_by_uuid"] is True


def test_mvr_smart_merge_registers_new_embedded_gdtf_definitions() -> None:
    """Smart merge registers unseen embedded GDTF definitions without KeyError."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.mvr.parser import update_mvr_in_lightshow

    app = CoreApplication(settings=None)
    # Pre-patched channel 80 (no GDTF definition in fixture_library yet)
    app.lightshow.patch.devices[80] = LightingDevice(
        fixture_id=80,
        label="Face 80",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=80)],
        position=(0.0, 0.0, 0.0),
    )

    summary = update_mvr_in_lightshow(
        app.lightshow, _SAMPLE_VW_MVR, recenter_xy=False, include_scenery=False
    )
    assert summary["updated_by_channel"] == 1
    assert app.lightshow.fixture_library.get("Custom", "Fresnel 5KW") is not None
    assert app.lightshow.patch.devices[80].gel == "154"
    assert app.lightshow.patch.devices[80].label == "Face 80"


def test_parse_custom_commands_and_pan_tilt_direction() -> None:
    """Vectorworks `CustomCommands` are keyed by GDTF attribute; Pan/Tilt aim."""
    import math  # pylint: disable=import-outside-toplevel
    import xml.etree.ElementTree as ET  # pylint: disable=import-outside-toplevel

    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        _pan_tilt_local_dir,
        _parse_custom_commands,
    )

    fx_el = ET.fromstring(
        "<Fixture><CustomCommands>"
        "<CustomCommand>Yoke_Pan.Pan.Pan 1,f 21.5</CustomCommand>"
        "<CustomCommand>Body_Tilt.Tilt.Tilt 1,f -12</CustomCommand>"
        "<CustomCommand>Base_Zoom.Zoom.Zoom 1,i 13</CustomCommand>"
        "<CustomCommand>Blade1A.Blade1A.Blade1A,f 0.000000</CustomCommand>"
        "<CustomCommand>Broken</CustomCommand>"
        "<CustomCommand>Body.Gobo.Gobo 1,s abc</CustomCommand>"
        "<CustomCommand>Body.Dimmer.Dimmer,f nan</CustomCommand>"
        "</CustomCommands></Fixture>"
    )
    assert _parse_custom_commands(fx_el) == {
        "Pan": 21.5,
        "Tilt": -12.0,
        "Zoom": 13.0,
        "Blade1A": 0.0,
    }
    assert _parse_custom_commands(ET.fromstring("<Fixture/>")) == {}

    # No pan/tilt: straight down. Tilt 90: horizontal toward +Y. Pan 90: toward -X.
    assert _pan_tilt_local_dir(0.0, 0.0) == pytest.approx((0.0, 0.0, -1.0))
    assert _pan_tilt_local_dir(0.0, 90.0) == pytest.approx((0.0, 1.0, 0.0), abs=1e-9)
    assert _pan_tilt_local_dir(90.0, 90.0) == pytest.approx((-1.0, 0.0, 0.0), abs=1e-9)
    assert math.isclose(sum(c * c for c in _pan_tilt_local_dir(33.0, 57.0)), 1.0)


def test_mvr_custom_commands_aim_and_zoom(tmp_path: pathlib.Path) -> None:
    """Pan/Tilt move the focus point and Zoom sets the beam angle on import."""

    def _fixture(
        uuid: str,
        fid: int,
        matrix: str,
        commands: dict[str, str],
        extra: str = "",
    ) -> str:
        cmds = "".join(
            f"<CustomCommand>{path},{value}</CustomCommand>"
            for path, value in commands.items()
        )
        return (
            f'<Fixture uuid="{uuid}" name="PC {fid}">'
            f"<Matrix>{matrix}</Matrix>"
            f"<CustomCommands>{cmds}</CustomCommands>"
            f"{extra}"
            f"<FixtureID>{fid}</FixtureID>"
            f'<Addresses><Address break="0">{fid}</Address></Addresses>'
            "</Fixture>"
        )

    ident = "{1,0,0}{0,1,0}{0,0,1}{0,0,8500}"
    # Fixture rotated +90 deg about Z: local +Y points to world -X
    yawed = "{0,1,0}{-1,0,0}{0,0,1}{0,0,8500}"
    tilt45 = {"Body_Tilt.Tilt.Tilt 1": "f 45.000000"}
    zoom13 = {"Base_Zoom.Zoom.Zoom 1": "f 13.000000"}
    xml = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<GeneralSceneDescription verMajor="1" verMinor="5"><Scene><Layers>'
        '<Layer name="LUX"><ChildList>'
        # 1: tilt only -> impact 8.5 m toward +Y
        + _fixture("FX-1", 1, ident, {**tilt45, **zoom13})
        # 2: same tilt, body yawed 90 deg -> impact toward -X
        + _fixture("FX-2", 2, yawed, tilt45)
        # 3: pan 90 + tilt 45 -> impact toward -X
        + _fixture(
            "FX-3",
            3,
            ident,
            {**tilt45, "Yoke_Pan.Pan.Pan 1": "f 90.000000"},
        )
        # 4: no commands -> straight down, default beam angle
        + _fixture("FX-4", 4, ident, {})
        # 5: zoom out of range is ignored
        + _fixture("FX-5", 5, ident, {"Base_Zoom.Zoom.Zoom 1": "f 0.000000"})
        + "</ChildList></Layer></Layers></Scene></GeneralSceneDescription>"
    )
    mvr_path = tmp_path / "custom_commands.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
        parse_mvr_archive,
    )

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False, include_scenery=False)
    devs = parsed["devices"]
    assert parsed["summary"]["pan_tilt_applied"] == 3
    assert parsed["summary"]["zoom_applied"] == 1

    assert devs[1]["focus_point"] == pytest.approx([0.0, 8.5, 0.0], abs=1e-3)
    assert devs[1]["beam_angle"] == pytest.approx(13.0)
    assert devs[2]["focus_point"] == pytest.approx([-8.5, 0.0, 0.0], abs=1e-3)
    assert devs[3]["focus_point"] == pytest.approx([-8.5, 0.0, 0.0], abs=1e-3)
    assert devs[4]["focus_point"] == pytest.approx([0.0, 0.0, 0.0], abs=1e-3)
    assert devs[4]["beam_angle"] == devs[5]["beam_angle"]
    assert devs[5]["beam_angle"] != pytest.approx(0.0)


def test_show_import_mvr_populates_scene_objects(tmp_path: pathlib.Path) -> None:
    """`show.import` on an `.mvr` archive populates `scene_objects` & `scene_assets`."""
    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Stage">
        <ChildList>
          <SceneObject uuid="SO-IMP-1" name="Deck Box">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,2000,0}</Matrix>
            <Geometries><Geometry3D fileName="box.glb"/></Geometries>
          </SceneObject>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "scene_import.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)
        mz.writestr("box.glb", _make_box_glb(2.0, 1.0, 0.5))

    app = CoreApplication(settings=None)
    app.action_registry.execute(
        "show.import", str(mvr_path), {"mvr_recenter_xy": False}
    )

    assert len(app.lightshow.scene_objects) == 1
    assert len(app.lightshow.scene_assets) == 1
    obj = app.lightshow.scene_objects[0]
    assert obj.name == "Deck Box"
    assert obj.asset_id == "mvr:box.glb"
    assert app.lightshow.scene_assets[obj.asset_id].vertices


def test_mvr_import_cleans_empty_main_playback(tmp_path: pathlib.Path) -> None:
    """MvrParser.read_sync cleans the default empty MainPlayback sequence."""
    from olc.files.file_type import FileType
    from olc.files.import_file import ImportFile
    from olc.show.cue import Cue
    from olc.show.step import Step

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-1" name="LX">
        <ChildList>
          <Fixture uuid="FX-1" name="Spot 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureIDNumeric>1</FixtureIDNumeric>
            <Addresses><Address break="1">1.1</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "no_seq.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    app = CoreApplication(settings=None)
    cue1 = Cue(1, 1.0, channels={1: 1.0}, text="Keep Me")
    app.lightshow.main_playback.cues.add(cue1)
    app.lightshow.main_playback.insert_step(1, Step(sequence=1, cue=cue1))

    imp = ImportFile(app.lightshow, str(mvr_path), FileType.MVR)
    imp.parse_sync(auto_import=False)
    assert imp.data.data["sequences"] == {}

    imp.do_import()
    assert len(app.lightshow.main_playback.steps) == 3
    assert app.lightshow.main_playback.steps[1].cue is cue1


def test_mvr_smart_merge_merges_multipatch_parts(tmp_path: pathlib.Path) -> None:
    """Smart merge adds/updates MVR Part 2+ and keeps unplaced console-only parts."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.mvr.parser import update_mvr_in_lightshow

    app = CoreApplication(settings=None)
    # Ch 115: Part 1 only in console; MVR has 2 fixtures for ch 115 (adds Part 2 placed)
    dev115 = LightingDevice(
        fixture_id=115,
        label="Dimmer 115",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=15)],
        placed=False,
    )
    # Ch 151: Part 1 + unplaced Part 2 in console; MVR has only 1 fixture for ch 151
    dev151 = LightingDevice(
        fixture_id=151,
        label="Dimmer 151",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=25)],
        placed=False,
    )
    dev151.add_part(part_number=2, universe=1, address=28)
    # Ch 160: Part 1 + unplaced Part 2 in console; MVR has 2 fixtures -> updates Part 2
    dev160 = LightingDevice(
        fixture_id=160,
        label="Dimmer 160",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=30)],
        placed=False,
    )
    dev160.add_part(part_number=2, universe=1, address=31)

    app.lightshow.patch.devices[115] = dev115
    app.lightshow.patch.devices[151] = dev151
    app.lightshow.patch.devices[160] = dev160

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-MP" name="LX">
        <ChildList>
          <Fixture uuid="FX-115-A" name="PAR 115 A">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-2000,0,8500}</Matrix>
            <FixtureIDNumeric>115</FixtureIDNumeric>
            <Addresses><Address break="1">1.15</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-115-B" name="PAR 115 B">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-1000,0,8500}</Matrix>
            <FixtureIDNumeric>115</FixtureIDNumeric>
            <Addresses><Address break="1">1.15</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-151-A" name="PAR 151">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,7500}</Matrix>
            <FixtureIDNumeric>151</FixtureIDNumeric>
            <Addresses><Address break="1">1.25</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-160-A" name="PAR 160 A">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,0,8000}</Matrix>
            <FixtureIDNumeric>160</FixtureIDNumeric>
            <Addresses><Address break="1">1.30</Address></Addresses>
          </Fixture>
          <Fixture uuid="FX-160-B" name="PAR 160 B">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{3000,0,8000}</Matrix>
            <FixtureIDNumeric>160</FixtureIDNumeric>
            <Addresses><Address break="1">1.31</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "mp_merge.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    update_mvr_in_lightshow(app.lightshow, mvr_path, recenter_xy=False)

    assert dev115.placed is True
    assert len(dev115.parts) == 1
    assert dev115.parts[0].part_number == 2
    assert dev115.parts[0].placed is True
    assert dev115.parts[0].position == pytest.approx((-1.0, 0.0, 8.5))

    assert dev151.placed is True
    assert len(dev151.parts) == 1
    assert dev151.parts[0].placed is False

    assert dev160.placed is True
    assert len(dev160.parts) == 1
    assert dev160.parts[0].placed is True
    assert dev160.parts[0].position == pytest.approx((3.0, 0.0, 8.0))


def test_mvr_import_patch_action_modes(tmp_path: pathlib.Path) -> None:
    """show.import respects Patch=MERGE/REPLACE/IGNORE without mvr_merge_by_uuid."""
    from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
    from olc.files.import_types import Action

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-ACT" name="LX">
        <ChildList>
          <Fixture uuid="FX-10" name="MVR Spot 10">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,2000,6000}</Matrix>
            <FixtureIDNumeric>10</FixtureIDNumeric>
            <Addresses><Address break="1">1.50</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "modes.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    def _seed_app() -> CoreApplication:
        a = CoreApplication(settings=None)
        a.lightshow.patch.devices[10] = LightingDevice(
            fixture_id=10,
            label="Old 10",
            fixture_type=FixtureType.DIMMER,
            channels=[Channel(ChannelType.INTENSITY, universe=2, address=5)],
            placed=False,
        )
        a.lightshow.patch.devices[99] = LightingDevice(
            fixture_id=99,
            label="Keep 99",
            fixture_type=FixtureType.DIMMER,
            channels=[Channel(ChannelType.INTENSITY, universe=2, address=6)],
            placed=False,
        )
        return a

    # 1. Action.MERGE: updates 3D coords on 10, preserves DMX (2, 5) and keeps 99
    app_m = _seed_app()
    app_m.action_registry.execute(
        "show.import", str(mvr_path), {"patch": Action.MERGE, "recenter_xy": False}
    )
    assert app_m.lightshow.patch.devices[10].placed is True
    assert app_m.lightshow.patch.devices[10].channels[0].universe == 2
    assert 99 in app_m.lightshow.patch.devices

    # 2. Action.REPLACE: overwrites patch with MVR (99 removed, 10 gets DMX 1.50)
    app_r = _seed_app()
    app_r.action_registry.execute(
        "show.import", str(mvr_path), {"patch": Action.REPLACE, "recenter_xy": False}
    )
    assert 99 not in app_r.lightshow.patch.devices
    assert app_r.lightshow.patch.devices[10].channels[0].universe == 1
    assert app_r.lightshow.patch.devices[10].channels[0].address == 50

    # 3. Action.IGNORE: keeps existing patch untouched (10 remains unplaced, 99 kept)
    app_i = _seed_app()
    app_i.action_registry.execute(
        "show.import", str(mvr_path), {"patch": Action.IGNORE, "recenter_xy": False}
    )
    assert app_i.lightshow.patch.devices[10].placed is False
    assert 99 in app_i.lightshow.patch.devices


def test_mvr_childlist_passive_accessories_attach_to_parent(
    tmp_path: pathlib.Path,
) -> None:
    """MVR ChildList passive accessories attach to parent instead of PlotFixture."""
    from olc.files.mvr.parser import parse_mvr_archive

    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer uuid="LAY-ACC" name="LX">
        <ChildList>
          <Fixture uuid="FX-PC" name="Juliat 310 PC">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,5000}</Matrix>
            <FixtureIDNumeric>12</FixtureIDNumeric>
            <Addresses><Address break="1">1.12</Address></Addresses>
            <ChildList>
              <Fixture uuid="ACC-BD" name="Barndoor 4-leaf">
                <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
              </Fixture>
              <Fixture uuid="ACC-TH" name="Top Hat">
                <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,0,0}</Matrix>
              </Fixture>
            </ChildList>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>
"""
    mvr_path = tmp_path / "accessories.mvr"
    with zipfile.ZipFile(mvr_path, "w") as mz:
        mz.writestr("GeneralSceneDescription.xml", xml)

    parsed = parse_mvr_archive(mvr_path, recenter_xy=False)
    assert parsed["plot_fixtures"] == []
    dev12 = parsed["devices"][12]
    assert dev12["accessories"] == ["barndoor", "top_hat"]
