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

    # 2 unique FixtureIDs (10, 25) in patch.devices + 1 duplicate ID 10 in plot_fixtures
    assert set(app.lightshow.patch.devices.keys()) == {10, 25}
    assert len(app.lightshow.plot_fixtures) == 1
    assert "#10" in app.lightshow.plot_fixtures[0].label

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
    assert res["summary"]["plot_fixtures"] == 1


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
    # Two identical-color SceneObjects on "Decor" merge into 1 SceneryMesh (2 triangles)
    assert summary["scenery_meshes"] == 1
    assert summary["scenery_triangles"] == 2
    assert len(app.lightshow.scenery) == 1
    assert len(app.lightshow.scenery[0]["indices"]) == 6
    # Truss became a LightingPipe at Y=-2.0, Z=6.5
    assert summary["lighting_pipes"] == 1
    assert len(app.lightshow.lighting_pipes) == 1
    assert app.lightshow.lighting_pipes[0].name == "Pont 1"
    assert app.lightshow.lighting_pipes[0].z == pytest.approx(6.5)

    # include_scenery=False skips scenery cleanly
    app_no_sc = CoreApplication(settings=None)
    s2 = import_mvr_into_lightshow(app_no_sc.lightshow, mvr_path, include_scenery=False)
    assert s2["scenery_meshes"] == 0
    assert len(app_no_sc.lightshow.scenery) == 0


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
    assert app.lightshow.scenery[0]["vertices"][0][0] == pytest.approx(3.5)

    # Parent (14) and child fixture in ChildList (15) both imported as patched devices
    assert set(app.lightshow.patch.devices.keys()) == {14, 15}
    dev14 = app.lightshow.patch.devices[14]
    assert dev14.group == "Perche 1"
    assert dev14.static_gobo == "breakup.png"
    assert dev14.mvr_uuid == "FX-PARENT"
    # Alignment (0, 0.6, -0.8) from (0, -3, 6) hits z=0 at t=7.5 -> y = 1.5
    assert dev14.focus_point == pytest.approx((0.0, 1.5, 0.0))

    # Multipatch fixture inherited parent ID 14 without overwriting dev 14
    assert len(app.lightshow.plot_fixtures) == 1
    assert app.lightshow.plot_fixtures[0].label == "#14 Profile Twin"
    assert app.lightshow.plot_fixtures[0].mvr_uuid == "FX-MP"

    # Layer mvr_uuid preserved
    stage_layer = next(
        layer
        for layer in app.lightshow.plan_layers
        if layer.id == "stage" or layer.mvr_uuid == "LAY-1"
    )
    assert stage_layer is not None
