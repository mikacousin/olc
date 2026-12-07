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
