# -*- coding: utf-8 -*-
# Open Lighting Console
# Copyright (c) 2026 Mika Cousin <mika.cousin@gmail.com>
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
# GNU General Public License for more details.
# You should have received a copy of the GNU General Public License
# along with this program. If not, see <http://www.gnu.org/licenses/>.
"""Tests for GDTF 3D geometry extraction and OLC-to-viz serving."""

from __future__ import annotations

import base64
import zipfile
from pathlib import Path
from unittest.mock import MagicMock

from olc.core.app import CoreApplication
from olc.devices.fixture import FixtureDefinition
from olc.devices.gdtf import extract_gdtf_geometry_payload


def _write_synthetic_gdtf(path: Path) -> None:
    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType
      Name="SyntheticSpot"
      FixtureTypeID="11111111-2222-3333-4444-555555555555">
    <Models>
      <Model Name="Base" Length="0.3" Width="0.2" Height="0.1"
             PrimitiveType="Undefined" File="base"/>
      <Model Name="Beam" Length="0.1" Width="0.1" Height="0.01"
             PrimitiveType="Cylinder" File=""/>
    </Models>
    <Geometries>
      <Geometry Name="Base" Model="Base">
        <Beam Name="Beam" Model="Beam"/>
      </Geometry>
    </Geometries>
  </FixtureType>
</GDTF>"""
    with zipfile.ZipFile(path, "w") as zf:
        zf.writestr("description.xml", xml)
        zf.writestr("models/gltf/base.glb", b"glTF_STD_BYTES")
        zf.writestr("models/gltf_high/base.glb", b"glTF_HIGH_BYTES")


def test_extract_gdtf_geometry_payload_standard_and_high(tmp_path: Path) -> None:
    """Standard quality prefers models/gltf/; high prefers models/gltf_high/."""
    gdtf_file = tmp_path / "spot.gdtf"
    _write_synthetic_gdtf(gdtf_file)

    std = extract_gdtf_geometry_payload(gdtf_file, quality="standard")
    assert std is not None
    assert std["ok"] is True
    assert std["quality"] == "standard"
    assert "SyntheticSpot" in std["description_xml"]
    assert base64.b64decode(std["models_glb"]["base"]) == b"glTF_STD_BYTES"

    hi = extract_gdtf_geometry_payload(gdtf_file, quality="high")
    assert hi is not None
    assert hi["quality"] == "high"
    assert base64.b64decode(hi["models_glb"]["base"]) == b"glTF_HIGH_BYTES"


def test_extract_gdtf_geometry_payload_3ds_fallback(tmp_path: Path) -> None:
    """When models/gltf/ has no GLB, falls back to models/3ds/<stem>.3ds."""
    gdtf_file = tmp_path / "fresnel_1_1.gdtf"
    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.1">
  <FixtureType Name="CameoFresnel">
    <Models>
      <Model Name="Body" Length="0.25" Width="0.25" Height="0.3"
             PrimitiveType="Undefined" File="body"/>
    </Models>
  </FixtureType>
</GDTF>"""
    with zipfile.ZipFile(gdtf_file, "w") as zf:
        zf.writestr("description.xml", xml)
        zf.writestr("models/3ds/body.3ds", b"\x4d\x4d\x06\x00\x00\x00")

    payload = extract_gdtf_geometry_payload(gdtf_file, quality="standard")
    assert payload is not None
    assert base64.b64decode(payload["models_glb"]["body"]) == (
        b"\x4d\x4d\x06\x00\x00\x00"
    )


def test_viz_command_get_gdtf_geometry_and_gdtf_path_roundtrip(tmp_path: Path) -> None:
    """CoreApplication serves GDTF 3D geometry via get_gdtf_geometry command."""
    gdtf_file = tmp_path / "spot.gdtf"
    _write_synthetic_gdtf(gdtf_file)

    defn = FixtureDefinition(
        manufacturer="Acme",
        model="SyntheticSpot",
        gdtf_id="11111111-2222-3333-4444-555555555555",
        gdtf_path=str(gdtf_file),
    )
    restored = FixtureDefinition.from_dict(defn.to_dict())
    assert restored.gdtf_path == str(gdtf_file)

    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app = CoreApplication(settings)
    app.lightshow.fixture_library.register(restored)

    reply = app._handle_viz_command(  # pylint: disable=protected-access
        {
            "cmd": "get_gdtf_geometry",
            "gdtf_id": "11111111-2222-3333-4444-555555555555",
            "quality": "standard",
        }
    )
    assert isinstance(reply, dict)
    assert reply["ok"] is True
    assert base64.b64decode(reply["models_glb"]["base"]) == b"glTF_STD_BYTES"

    missing = app._handle_viz_command(  # pylint: disable=protected-access
        {"cmd": "get_gdtf_geometry", "gdtf_id": "unknown-id"}
    )
    assert isinstance(missing, dict)
    assert missing["ok"] is False
