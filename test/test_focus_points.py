"""Unit tests for named FocusPoint model, OLC persistence, MVR import, and ZMQ
re-aiming."""

from __future__ import annotations

import io
import json
import pathlib
import zipfile
from typing import Any

from olc.core.app import CoreApplication
from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice
from olc.dmx_engine.patch_snapshot import build_snapshot
from olc.files.mvr.parser import parse_mvr_archive
from olc.files.olc.parser import OlcParser
from olc.files.olc.writer import OlcWriter
from olc.files.parsed_data import ParsedData
from olc.show.lightshow import FocusPoint, LightShow, PlotFixture


def _cmd(app: CoreApplication, payload: dict[str, Any]) -> dict[str, Any]:
    res = app._handle_viz_command(payload)  # pylint: disable=protected-access
    assert isinstance(res, dict)
    return res


def test_focus_point_crud_and_automatic_reaim_of_linked_fixtures() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow

    # Add a patched device and a plot-only fixture
    dev = LightingDevice(
        fixture_id=1,
        label="Face 1",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=1)],
        position=(0.0, -4.0, 5.0),
        focus_point=(0.0, 0.0, 0.0),
    )
    ls.patch.devices[1] = dev
    pf = PlotFixture(
        label="Plot 1",
        position=(2.0, -4.0, 5.0),
        focus_point=(0.0, 0.0, 0.0),
    )
    ls.plot_fixtures.append(pf)

    # 1. Create named Focus Point via ZMQ command handler
    r_add = _cmd(
        app, {"cmd": "focus_point_add", "name": "A1", "x": 1.0, "y": 2.0, "z": 1.6}
    )
    assert r_add["ok"] is True
    fp_uid = str(r_add["uid"])
    assert len(ls.focus_points) == 1
    assert ls.focus_points[0].name == "A1"

    # 2. Link both fixtures to A1
    r_link1 = _cmd(
        app,
        {"cmd": "set_3d", "device_id": 1, "focus_point_uid": fp_uid, "commit": True},
    )
    assert r_link1["ok"] is True
    assert dev.focus_point_uid == fp_uid
    assert dev.focus_point == (1.0, 2.0, 1.6)

    r_link2 = _cmd(
        app,
        {
            "cmd": "plot_update",
            "uid": pf.uid,
            "focus_point_uid": fp_uid,
            "commit": True,
        },
    )
    assert r_link2["ok"] is True
    assert pf.focus_point_uid == fp_uid
    assert pf.focus_point == (1.0, 2.0, 1.6)

    # 3. Move Focus Point A1 -> both linked fixtures automatically re-aim!
    r_upd = _cmd(
        app,
        {
            "cmd": "focus_point_update",
            "uid": fp_uid,
            "name": "Face Jardin",
            "x": -3.5,
            "y": 1.25,
            "z": 1.8,
            "commit": True,
        },
    )
    assert r_upd["ok"] is True
    assert ls.focus_points[0].name == "Face Jardin"
    assert dev.focus_point == (-3.5, 1.25, 1.8)
    assert pf.focus_point == (-3.5, 1.25, 1.8)

    # 4. Snapshot JSON includes focus_points and focus_point_uid
    snap = json.loads(
        build_snapshot(
            ls.patch.devices.values(),
            version=1,
            plot_fixtures=ls.plot_fixtures,
            focus_points=ls.focus_points,
        ).decode("utf-8")
    )
    assert len(snap["focus_points"]) == 1
    assert snap["focus_points"][0]["name"] == "Face Jardin"
    assert snap["devices"][0]["focus_point_uid"] == fp_uid
    assert snap["plot_fixtures"][0]["focus_point_uid"] == fp_uid

    # 5. Delete Focus Point -> detaches fixtures while keeping last coordinates
    r_del = _cmd(app, {"cmd": "focus_point_delete", "uid": fp_uid})
    assert r_del["ok"] is True
    assert ls.focus_points == []
    assert dev.focus_point_uid == ""
    assert pf.focus_point_uid == ""
    assert dev.focus_point == (-3.5, 1.25, 1.8)
    assert pf.focus_point == (-3.5, 1.25, 1.8)


def test_focus_points_olc_roundtrip() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow
    fp = FocusPoint(uid="fp_a1", name="A1", x=1.5, y=-2.0, z=1.6, color="#ffaa00")
    ls.focus_points.append(fp)
    ls.plot_fixtures.append(
        PlotFixture(
            uid="pf1",
            label="Decoupe 1",
            focus_point=(1.5, -2.0, 1.6),
            focus_point_uid="fp_a1",
        )
    )

    buf = io.BytesIO()
    writer = OlcWriter(None, ls)
    writer.stream = buf
    writer.export()

    payload = json.loads(buf.getvalue().decode("utf-8"))
    assert len(payload["focus_points"]) == 1
    assert payload["focus_points"][0]["name"] == "A1"

    ls2 = LightShow()
    pd = ParsedData(ls2)
    pd.data["focus_points"] = payload["focus_points"]
    pd.data["plot_fixtures"] = payload["plot_fixtures"]
    pd.import_focus_points()
    pd.import_plot_fixtures()
    assert len(ls2.focus_points) == 1
    assert ls2.focus_points[0].uid == "fp_a1"
    assert ls2.focus_points[0].name == "A1"
    assert ls2.plot_fixtures[0].focus_point_uid == "fp_a1"
    # Ensure OlcParser symbol is valid
    assert OlcParser is not None


def test_mvr_imports_named_focus_points_and_links_fixtures(
    tmp_path: pathlib.Path,
) -> None:
    mvr_xml = """<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Lighting" uuid="layer-1">
        <ChildList>
          <FocusPoint name="Center Stage" uuid="fp-uuid-01">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,1000,1600}</Matrix>
          </FocusPoint>
          <Fixture name="Spot 1" uuid="fix-uuid-01">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{0,-3000,5000}</Matrix>
            <FixtureID>1</FixtureID>
            <Addresses><Address break="0">1</Address></Addresses>
            <Focus>fp-uuid-01</Focus>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>"""
    mvr_path = tmp_path / "focus_test.mvr"
    with zipfile.ZipFile(mvr_path, "w") as zf:
        zf.writestr("GeneralSceneDescription.xml", mvr_xml)

    parsed = parse_mvr_archive(mvr_path, include_scenery=False, recenter_xy=False)
    fps = parsed["focus_points"]
    assert len(fps) == 1
    assert fps[0]["uid"] == "fp-uuid-01"
    assert fps[0]["name"] == "Center Stage"
    assert (fps[0]["x"], fps[0]["y"], fps[0]["z"]) == (2.0, 1.0, 1.6)
    dev = parsed["devices"][1]
    assert dev["focus_point_uid"] == "fp-uuid-01"
    assert dev["focus_point"] == [2.0, 1.0, 1.6]
