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
"""Tests for the patch snapshot served to external viewers (olc-viz)."""

import json
import socket
import time
from types import SimpleNamespace

import pytest
import zmq

from olc.dmx_engine.engine import CoreEngine
from olc.dmx_engine.patch_snapshot import (
    SNAPSHOT_REQUEST,
    PatchSnapshotServer,
    build_snapshot,
)
from olc.dmx_engine.universe_config import UniverseMap


def _free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def _device(
    fixture_id: int, universe: int, address: int, footprint: int, **kw: str
) -> SimpleNamespace:
    channels = [
        SimpleNamespace(universe=universe, address=address + i)
        for i in range(footprint)
    ]
    return SimpleNamespace(
        fixture_id=fixture_id,
        label=kw.get("label", f"Dev {fixture_id}"),
        manufacturer=kw.get("manufacturer", "Robe"),
        model=kw.get("model", "Robin 600"),
        mode_name=kw.get("mode_name", "Mode 1"),
        gdtf_id=kw.get("gdtf_id", ""),
        universe=universe,
        address=address,
        channels=channels,
    )


def _request_snapshot(port: int) -> dict:
    ctx = zmq.Context()
    sock = ctx.socket(zmq.REQ)
    sock.setsockopt(zmq.LINGER, 0)
    sock.setsockopt(zmq.RCVTIMEO, 3000)
    sock.connect(f"tcp://127.0.0.1:{port}")
    try:
        sock.send(SNAPSHOT_REQUEST)
        return json.loads(sock.recv())
    finally:
        sock.close()
        ctx.term()


def test_build_snapshot_describes_devices_sorted_by_id() -> None:
    """Rows carry the fields olc-viz needs and are sorted by fixture id."""
    devices = [
        _device(101, 2, 17, 24, gdtf_id="Robe@Robin600"),
        _device(5, 1, 5, 1, manufacturer="Generic", model="Dimmer"),
    ]
    snap = json.loads(build_snapshot(devices, version=7))
    assert snap["version"] == 7
    assert [d["id"] for d in snap["devices"]] == [5, 101]
    robin = snap["devices"][1]
    assert robin["universe"] == 2
    assert robin["address"] == 17
    assert robin["footprint"] == 24
    assert robin["gdtf"] == "Robe@Robin600"
    assert robin["mode"] == "Mode 1"


def test_footprint_counts_primary_universe_only() -> None:
    """A dimmer patched on several outputs reports its primary universe span."""
    dev = _device(3, 1, 10, 1)
    dev.channels.append(SimpleNamespace(universe=2, address=400))
    row = json.loads(build_snapshot([dev], 1))["devices"][0]
    assert (row["universe"], row["address"], row["footprint"]) == (1, 10, 1)


def test_update_bumps_version() -> None:
    """Each update publishes a strictly newer version."""
    server = PatchSnapshotServer(_free_port())
    assert server.version == 0
    first = server.update([])
    second = server.update([_device(1, 1, 1, 1)])
    assert 0 < first < second == server.version


def test_server_answers_snapshot_requests() -> None:
    """A REQ client receives the latest snapshot; unknown requests get {}."""
    port = _free_port()
    server = PatchSnapshotServer(port)
    server.start()
    try:
        assert _request_snapshot(port)["devices"] == []
        version = server.update([_device(101, 2, 17, 24)])
        snap = _request_snapshot(port)
        assert snap["version"] == version
        assert snap["devices"][0]["id"] == 101
    finally:
        server.stop()


def test_server_start_fails_when_port_is_taken() -> None:
    """A port conflict is reported instead of being silently ignored."""
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        s.listen()
        server = PatchSnapshotServer(int(s.getsockname()[1]))
        with pytest.raises(zmq.ZMQError):
            server.start()


def test_engine_announces_patch_version_in_monitor_metadata() -> None:
    """Monitor frames carry patch_version, and it changes with publish_patch."""
    port = _free_port() - 1  # the snapshot server uses monitor_port + 1
    engine = CoreEngine(
        UniverseMap(1), loopback=True, no_listen=True, monitor_port=port
    )
    ctx = zmq.Context()
    sub = ctx.socket(zmq.SUB)
    sub.setsockopt(zmq.LINGER, 0)
    sub.setsockopt(zmq.SUBSCRIBE, b"universe:")
    sub.setsockopt(zmq.RCVTIMEO, 3000)
    sub.connect(f"tcp://127.0.0.1:{port}")

    def next_patch_version() -> int:
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline:
            _topic, meta, _data = sub.recv_multipart()
            version = json.loads(meta).get("patch_version")
            if version is not None:
                return int(version)
        raise AssertionError("no patch_version received")

    try:
        engine.start()
        first = next_patch_version()
        engine.publish_patch([_device(1, 1, 1, 1)])
        deadline = time.monotonic() + 5.0
        latest = first
        while latest == first and time.monotonic() < deadline:
            latest = next_patch_version()
        assert latest > first
        assert _request_snapshot(port + 1)["version"] == latest
    finally:
        sub.close()
        ctx.term()
        engine.stop()


def test_build_snapshot_includes_stage_3d_and_optical_channels() -> None:
    """Snapshot exposes stage floor/fog, device 3D coords, and full DMX channel map."""
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice
    from olc.show.lightshow import StageConfig

    stage = StageConfig(
        width=16.0, depth=12.0, color="#1a1a1f", grid_spacing=0.5, fog_density=0.6
    )
    spot = LightingDevice(
        fixture_id=101,
        label="Face 1",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 1),
            Channel(
                ChannelType.PAN,
                1,
                2,
                physical_min=-270.0,
                physical_max=270.0,
            ),
            Channel(ChannelType.PAN, 1, 3, fine=True),
            Channel(ChannelType.ZOOM, 1, 4, physical_min=10.0, physical_max=50.0),
        ],
        position=(-2.5, -4.0, 6.0),
        focus_point=(0.0, 1.0, 1.5),
        orientation=(0.0, 0.0, 180.0),
        beam_angle=20.0,
    )
    multi_dimmer = LightingDevice(
        fixture_id=5,
        label="Duo Dim",
        fixture_type=FixtureType.DIMMER,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 20),
            Channel(ChannelType.INTENSITY, 2, 100),
        ],
    )

    snap = json.loads(build_snapshot([spot, multi_dimmer], version=3, stage=stage))
    assert snap["stage"] == {
        "width": 16.0,
        "depth": 12.0,
        "color": "#1a1a1f",
        "grid_spacing": 0.5,
        "fog_density": 0.6,
        "enabled": True,
        "user_origin": [0.0, 0.0],
    }

    d5, d101 = snap["devices"]
    assert d5["id"] == 5
    assert d5["fixture_type"] == "dimmer"
    assert [(c["universe"], c["address"]) for c in d5["channels"]] == [
        (1, 20),
        (2, 100),
    ]

    assert d101["id"] == 101
    assert d101["fixture_type"] == "moving_head"
    assert d101["position"] == [-2.5, -4.0, 6.0]
    assert d101["focus_point"] == [0.0, 1.0, 1.5]
    assert d101["orientation"] == [0.0, 0.0, 180.0]
    assert d101["beam_angle"] == 20.0
    assert d101["channels"] == [
        {"type": "intensity", "universe": 1, "address": 1, "label": "intensity"},
        {
            "type": "pan",
            "universe": 1,
            "address": 2,
            "label": "pan",
            "physical_min": -270.0,
            "physical_max": 270.0,
        },
        {"type": "pan", "universe": 1, "address": 3, "label": "pan", "fine": True},
        {
            "type": "zoom",
            "universe": 1,
            "address": 4,
            "label": "zoom",
            "physical_min": 10.0,
            "physical_max": 50.0,
        },
    ]

    unpatched = LightingDevice(
        fixture_id=200,
        label="Touring Spare",
        fixture_type=FixtureType.DIMMER,
        channels=[],
        position=(1.0, 2.0, 4.5),
    )
    snap2 = json.loads(build_snapshot([unpatched], version=4, stage=stage))
    assert snap2["devices"] == [
        {
            "id": 200,
            "label": "Touring Spare",
            "manufacturer": "",
            "model": "",
            "mode": "",
            "gdtf": "",
            "fixture_type": "dimmer",
            "universe": 0,
            "address": 0,
            "footprint": 0,
            "position": [1.0, 2.0, 4.5],
            "placed": False,
            "focus_point": [0.0, 0.0, 0.0],
            "orientation": [0.0, 0.0, 0.0],
            "beam_angle": 25.0,
            "beam_ratio": 1.0,
            "beam_rotation": 0.0,
            "static_gobo": "",
            "gel": "",
            "gel_color": "",
            "channels": [],
        }
    ]


def test_set_focus_and_set_stage_commands_over_zmq_and_undo() -> None:
    """REQ commands set_focus (fixed + moving head IK) & set_stage update CoreApp."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice

    port = _free_port() - 1
    app = CoreApplication(MagicMock())

    fixed = LightingDevice(
        fixture_id=10,
        label="Face",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 1, 1)],
        position=(0.0, -4.0, 4.0),
    )
    mover = LightingDevice(
        fixture_id=20,
        label="Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 2),
            Channel(ChannelType.PAN, 1, 3, physical_min=-270.0, physical_max=270.0),
            Channel(ChannelType.TILT, 1, 4, physical_min=-135.0, physical_max=135.0),
        ],
        position=(0.0, 0.0, 4.0),
    )
    app.lightshow.patch.devices[10] = fixed
    app.lightshow.patch.devices[20] = mover

    engine = app.init_engine(monitor_port=port, no_listen=True, no_transmit=True)
    engine.start()

    ctx = zmq.Context()
    sock = ctx.socket(zmq.REQ)
    sock.setsockopt(zmq.LINGER, 0)
    sock.setsockopt(zmq.RCVTIMEO, 3000)
    sock.connect(f"tcp://127.0.0.1:{port + 1}")
    try:
        # 1. Fixed fixture preview (commit=False -> not added to undo stack)
        sock.send_json(
            {
                "cmd": "set_focus",
                "device_id": 10,
                "target": [1.0, 2.0, 0.0],
                "commit": False,
            }
        )
        rep = json.loads(sock.recv())
        assert rep["ok"] is True
        assert fixed.focus_point == pytest.approx((1.0, 2.0, 0.0))
        assert len(app.history.undo_stack) == 0

        # 2. Moving head commit=True -> updates focus_point, pan/tilt, and undo stack
        sock.send_json(
            {
                "cmd": "set_focus",
                "device_id": 20,
                "target": [0.0, 4.0, 0.0],
                "commit": True,
            }
        )
        rep = json.loads(sock.recv())
        assert rep["ok"] is True
        assert mover.focus_point == pytest.approx((0.0, 4.0, 0.0))
        assert mover.pan_degrees == pytest.approx(0.0, abs=1.5)
        assert mover.tilt_degrees == pytest.approx(45.0, abs=1.5)
        assert len(app.history.undo_stack) == 1

        app.history.undo()
        assert mover.focus_point == pytest.approx((0.0, 0.0, 0.0))
        app.history.redo()
        assert mover.focus_point == pytest.approx((0.0, 4.0, 0.0))

        # 3. Stage fog update
        sock.send_json({"cmd": "set_stage", "fog_density": 0.8, "commit": True})
        rep = json.loads(sock.recv())
        assert rep["ok"] is True
        assert app.lightshow.stage.fog_density == pytest.approx(0.8)
    finally:
        sock.close()
        ctx.term()
        engine.stop()


def test_device_set_3d_action_and_undo_redo() -> None:
    """Verify device.set_3d updates 3D geometry and supports Undo/Redo."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice

    app = CoreApplication(MagicMock())
    dev = LightingDevice(
        fixture_id=7,
        label="Wash",
        fixture_type=FixtureType.LED_PAR,
        channels=[Channel(ChannelType.INTENSITY, 1, 1)],
    )
    app.lightshow.patch.devices[7] = dev

    app.action_registry.execute(
        "device.set_3d",
        7,
        position=(1.5, -2.0, 5.0),
        focus_point=(0.0, 1.0, 0.5),
        orientation=(0.0, 10.0, 0.0),
        beam_angle=40.0,
    )
    assert dev.position == pytest.approx((1.5, -2.0, 5.0))
    assert dev.focus_point == pytest.approx((0.0, 1.0, 0.5))
    assert dev.orientation == pytest.approx((0.0, 10.0, 0.0))
    assert dev.beam_angle == pytest.approx(40.0)

    app.history.undo()
    assert dev.position == pytest.approx((0.0, 0.0, 4.0))
    assert dev.beam_angle == pytest.approx(25.0)

    app.history.redo()
    assert dev.position == pytest.approx((1.5, -2.0, 5.0))
    assert dev.beam_angle == pytest.approx(40.0)


def test_set_3d_command_preview_and_commit_undo() -> None:
    """Viz command set_3d supports preview (commit=False) and undoable commit."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice

    app = CoreApplication(MagicMock())
    dev = LightingDevice(
        fixture_id=3,
        label="Face",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 1, 1)],
    )
    app.lightshow.patch.devices[3] = dev

    # Non-committing preview during drag should update position without pushing Undo
    res_preview = app._handle_viz_command(
        {"cmd": "set_3d", "device_id": 3, "position": [2.0, -1.5, 6.0], "commit": False}
    )
    assert isinstance(res_preview, dict)
    assert res_preview["ok"] is True
    assert dev.position == pytest.approx((2.0, -1.5, 6.0))
    assert not app.history.can_undo

    # Committing update should push Undo
    res_commit = app._handle_viz_command(
        {
            "cmd": "set_3d",
            "device_id": 3,
            "position": [2.5, -1.0, 6.0],
            "orientation": [30.0, 0.0, 0.0],
            "commit": True,
        }
    )
    assert isinstance(res_commit, dict)
    assert res_commit["ok"] is True
    assert dev.position == pytest.approx((2.5, -1.0, 6.0))
    assert dev.orientation == pytest.approx((30.0, 0.0, 0.0))
    assert app.history.can_undo

    app.history.undo()
    assert dev.position == pytest.approx((2.0, -1.5, 6.0))
    assert dev.orientation == pytest.approx((0.0, 0.0, 0.0))


def test_snapshot_gobo_ranges_static_gobo_and_get_gobo_command() -> None:
    """Snapshot exports gobo ranges/static_gobo and get_gobo returns raw PNG bytes."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.devices.channel import Channel, ChannelRange, ChannelType, FixtureType
    from olc.devices.device import LightingDevice
    from olc.devices.gobo import GoboAsset

    port = _free_port() - 1
    app = CoreApplication(MagicMock())
    png_bytes = b"\x89PNG\r\n\x1a\nfake-gobo-png"
    app.lightshow.gobo_library.add(
        GoboAsset(gobo_id="cid-g1", name="Star", data=png_bytes, ext="png")
    )
    mover = LightingDevice(
        fixture_id=10,
        label="Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(
                ChannelType.GOBO_WHEEL,
                1,
                1,
                ranges=[
                    ChannelRange(
                        "Open", ChannelType.GOBO_WHEEL, 0, 127, gobo_id="builtin:open"
                    ),
                    ChannelRange(
                        "Star", ChannelType.GOBO_WHEEL, 128, 255, gobo_id="cid-g1"
                    ),
                ],
            )
        ],
    )
    fixed = LightingDevice(
        fixture_id=11,
        label="Decoupe",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 1, 2)],
        static_gobo="builtin:breakup",
    )
    app.lightshow.patch.devices[10] = mover
    app.lightshow.patch.devices[11] = fixed

    engine = app.init_engine(monitor_port=port, no_listen=True, no_transmit=True)
    engine.start()
    ctx = zmq.Context()
    sock = ctx.socket(zmq.REQ)
    sock.setsockopt(zmq.LINGER, 0)
    sock.setsockopt(zmq.RCVTIMEO, 3000)
    sock.connect(f"tcp://127.0.0.1:{port + 1}")
    try:
        sock.send(SNAPSHOT_REQUEST)
        snap = json.loads(sock.recv())
        d10, d11 = snap["devices"]
        assert d10["channels"][0]["ranges"] == [
            {"label": "Open", "min": 0, "max": 127, "gobo_id": "builtin:open"},
            {"label": "Star", "min": 128, "max": 255, "gobo_id": "cid-g1"},
        ]
        assert d11["static_gobo"] == "builtin:breakup"

        sock.send_json({"cmd": "get_gobo", "id": "cid-g1"})
        assert sock.recv() == png_bytes
    finally:
        sock.close()
        ctx.term()
        engine.stop()


def test_unpatched_devices_get_virtual_viz_universes_and_frames() -> None:
    """Unpatched devices with channels get 60001+ virtual universes and ZMQ frames."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice
    from olc.dmx_engine.patch_snapshot import VIRTUAL_VIZ_UNIVERSE_BASE

    port = _free_port() - 1
    app = CoreApplication(MagicMock())

    # 1. Unpatched moving head (3 channels) + unpatched dimmer (1 channel)
    mover = LightingDevice(
        fixture_id=10,
        label="Unpatched Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, 0, 0),
            Channel(ChannelType.PAN, 0, 0, physical_min=-270.0, physical_max=270.0),
            Channel(ChannelType.RED, 0, 0),
        ],
    )
    dim = LightingDevice(
        fixture_id=20,
        label="Unpatched Dim",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 0, 0)],
    )
    # 2. Large unpatched filler (510 channels) to test overflow into 60002
    filler = LightingDevice(
        fixture_id=30,
        label="Matrix Filler",
        fixture_type=FixtureType.GENERIC,
        channels=[Channel(ChannelType.GENERIC, 0, 0) for _ in range(510)],
    )
    app.lightshow.patch.restore_device(mover)
    app.lightshow.patch.restore_device(dim)
    app.lightshow.patch.restore_device(filler)

    engine = app.init_engine(monitor_port=port, no_listen=True, no_transmit=True)
    snap = json.loads(build_snapshot(app.lightshow.patch.devices.values(), version=1))
    by_id = {d["id"]: d for d in snap["devices"]}

    assert by_id[10]["virtual_patch"] is True
    assert by_id[10]["universe"] == VIRTUAL_VIZ_UNIVERSE_BASE
    assert by_id[10]["address"] == 1
    assert by_id[10]["footprint"] == 3
    assert [(c["universe"], c["address"]) for c in by_id[10]["channels"]] == [
        (VIRTUAL_VIZ_UNIVERSE_BASE, 1),
        (VIRTUAL_VIZ_UNIVERSE_BASE, 2),
        (VIRTUAL_VIZ_UNIVERSE_BASE, 3),
    ]

    assert by_id[20]["virtual_patch"] is True
    assert by_id[20]["universe"] == VIRTUAL_VIZ_UNIVERSE_BASE
    assert by_id[20]["address"] == 4

    # 4 + 510 > 512, so filler spills cleanly to 60002:1
    assert by_id[30]["virtual_patch"] is True
    assert by_id[30]["universe"] == VIRTUAL_VIZ_UNIVERSE_BASE + 1
    assert by_id[30]["address"] == 1

    # Drive channels via OLC and run Dmx.set_levels()
    mover.set_intensity(1.0)
    mover.channels[1].set_value(200)
    mover.channels[2].set_value(180)
    from olc.core.dmx_backend import DMXBackend

    app.backend = DMXBackend(app.lightshow)
    dmx = app.backend.dmx
    dmx.levels["user"][19] = 0.5  # ch 20 at 50%
    dmx.set_levels()

    vframes = engine._virtual_frames  # pylint: disable=protected-access
    assert VIRTUAL_VIZ_UNIVERSE_BASE in vframes
    assert VIRTUAL_VIZ_UNIVERSE_BASE + 1 in vframes
    assert int(vframes[VIRTUAL_VIZ_UNIVERSE_BASE][0]) == 255
    assert int(vframes[VIRTUAL_VIZ_UNIVERSE_BASE][1]) == 200
    assert int(vframes[VIRTUAL_VIZ_UNIVERSE_BASE][2]) == 180
    assert int(vframes[VIRTUAL_VIZ_UNIVERSE_BASE][3]) == 128
    # Physical universe 1 must remain untouched (all zeros)
    assert not any(dmx.frame[0])

    # Re-addressing ch 20 to real DMX 1/10 removes it from virtual patch
    app.action_registry.execute("patch.move_device_address", 20, 1, 10)
    snap2 = json.loads(build_snapshot(app.lightshow.patch.devices.values(), version=2))
    by_id2 = {d["id"]: d for d in snap2["devices"]}
    assert "virtual_patch" not in by_id2[20]
    assert by_id2[20]["universe"] == 1
    assert by_id2[20]["address"] == 10
    engine.stop()


def test_extract_gdtf_geometry_payload_includes_svg_symbols(tmp_path: object) -> None:
    """extract_gdtf_geometry_payload returns models/svg and thumbnail.svg."""
    import zipfile
    from pathlib import Path

    from olc.devices.gdtf import extract_gdtf_geometry_payload

    gdtf_path = Path(str(tmp_path)) / "sample_svg.gdtf"
    desc_xml = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<GDTF DataVersion="1.2"><FixtureType Name="Demo">'
        '<Models><Model Name="Base" File="base" Length="0.4" Width="0.4" Height="0.2"/>'
        "</Models></FixtureType></GDTF>"
    )
    svg_top = (
        '<svg viewBox="0 0 400 400" width="400mm" height="400mm">'
        '<rect width="400" height="400"/></svg>'
    )
    svg_front = (
        '<svg viewBox="0 0 400 200" width="400mm" height="200mm">'
        '<rect width="400" height="200"/></svg>'
    )
    thumb_svg = (
        '<svg viewBox="0 0 365 227" width="365mm" height="227mm">'
        '<circle cx="182" cy="113" r="80"/></svg>'
    )
    with zipfile.ZipFile(gdtf_path, "w") as zf:
        zf.writestr("description.xml", desc_xml)
        zf.writestr("models/svg/base.svg", svg_top)
        zf.writestr("models/svg/base_front.svg", svg_front)
        zf.writestr("thumbnail.svg", thumb_svg)

    payload = extract_gdtf_geometry_payload(gdtf_path)
    assert payload is not None
    assert payload["ok"] is True
    assert payload["models_svg"]["base"] == svg_top
    assert payload["models_svg"]["base_front"] == svg_front
    assert "base_side" not in payload["models_svg"]
    assert payload["thumbnail_svg"] == thumb_svg


def test_eos_euler_to_olc_floor_mounted_fixtures_aim_inward() -> None:
    """Eos Augment3d Z-X-Y floor fixtures (ry=180) aim inward toward stage center."""
    from olc.devices.device import compute_focus_point_from_orientation
    from olc.files.eos.a3d import eos_euler_to_olc

    # Overhead fixture (ry=0) keeps yaw unchanged
    assert eos_euler_to_olc(0.0, 0.0, 120.0) == pytest.approx((120.0, 0.0, 0.0))

    # Floor-mounted fixture at (-1.77, +1.77, 0.10) with Eos (rx=40, ry=180, rz=45)
    orient = eos_euler_to_olc(40.0, 180.0, 45.0)
    focus = compute_focus_point_from_orientation((-1.77, 1.77, 0.10), orient)
    # Beam must travel inward (+X, -Y) and upward (+Z), not outward
    assert focus[0] > -1.77
    assert focus[1] < 1.77
    assert focus[2] > 1.0


def test_builtin_par64_optics_snapshot_and_exchange() -> None:
    """Built-in PAR 64 CP60/61/62/95 expose elliptical optics in snapshot & exchange."""
    from olc.devices.builtin import populate_builtin_library
    from olc.devices.device import LightingDevice
    from olc.devices.fixture import FixtureLibrary
    from olc.show.lightshow import LightShow

    lib = FixtureLibrary()
    populate_builtin_library(lib)

    expected = {
        "PAR 64 CP60 (VNSP)": (9.0, 1.33),
        "PAR 64 CP61 (NSP)": (10.0, 1.40),
        "PAR 64 CP62 (MFL)": (11.0, 2.18),
        "PAR 64 CP95 (EWFL)": (24.0, 2.00),
    }
    for model, (angle, ratio) in expected.items():
        fdef = lib.get("Generic", model)
        assert fdef is not None, f"missing builtin {model}"
        assert fdef.default_beam_angle == pytest.approx(angle)
        assert fdef.default_beam_ratio == pytest.approx(ratio)
        dev = fdef.instantiate(
            fixture_id=1,
            label=model,
            mode_name="8-bit",
            universe=1,
            address=1,
        )
        assert dev.beam_angle == pytest.approx(angle)
        assert dev.beam_ratio == pytest.approx(ratio)
        assert dev.beam_rotation == 0.0

    # Round-trip to_dict / from_dict + snapshot export
    cp60_def = lib.get("Generic", "PAR 64 CP60 (VNSP)")
    cp62_def = lib.get("Generic", "PAR 64 CP62 (MFL)")
    assert cp60_def is not None and cp62_def is not None
    dev = cp60_def.instantiate(
        fixture_id=10,
        label="PAR 64 CP60",
        mode_name="8-bit",
        universe=1,
        address=10,
    )
    dev.beam_rotation = 35.0
    dev.position = (1.5, -2.0, 5.5)

    reloaded = LightingDevice.from_dict(dev.to_dict())
    assert reloaded.beam_ratio == pytest.approx(1.33)
    assert reloaded.beam_rotation == pytest.approx(35.0)

    snap = json.loads(build_snapshot([dev], version=1))
    d10 = snap["devices"][0]
    assert d10["beam_angle"] == pytest.approx(9.0)
    assert d10["beam_ratio"] == pytest.approx(1.33)
    assert d10["beam_rotation"] == pytest.approx(35.0)

    # Exchanging CP60 -> CP62 applies CP62 optics while keeping rotation & 3D pos
    show = LightShow()
    patched = show.patch.patch_device(10, cp60_def, 1, 10, mode_name="8-bit")
    patched.beam_rotation = 35.0
    patched.position = (1.5, -2.0, 5.5)
    exchanged = show.patch.exchange_fixture(10, cp62_def, "8-bit")
    assert exchanged is not None
    assert exchanged.beam_angle == pytest.approx(11.0)
    assert exchanged.beam_ratio == pytest.approx(2.18)
    assert exchanged.beam_rotation == pytest.approx(35.0)
    assert exchanged.position == pytest.approx((1.5, -2.0, 5.5))


def test_plot_fixtures_lifecycle_isolation_and_promotion(tmp_path: object) -> None:
    """Plot-only fixtures stay isolated from show.patch until promoted to a channel."""
    from pathlib import Path

    from olc.core.app import CoreApplication
    from olc.files.file_type import FileType
    from olc.files.import_file import ImportFile
    from olc.files.olc.writer import OlcWriter
    from olc.show.lightshow import LightShow

    app = CoreApplication(settings=None)
    # 1. Add plot-only PAR 64 CP62 via viz command -> zero impact on show.patch
    res_add = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "PAR 64 CP62 (MFL)",
            "position": [-2.0, -3.0, 5.0],
        }
    )
    assert isinstance(res_add, dict) and res_add["ok"] is True
    uid = str(res_add["uid"])
    assert len(app.lightshow.patch.devices) == 0
    assert len(app.lightshow.plot_fixtures) == 1
    pf = app.lightshow.plot_fixtures[0]
    assert pf.beam_angle == pytest.approx(11.0)
    assert pf.beam_ratio == pytest.approx(2.18)

    # 2. Update label, gel, position, and lamp rotation -> still 0 console devices
    res_upd = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_update",
            "uid": uid,
            "label": "Face Jardin",
            "gel": "L201",
            "position": [-1.5, -3.0, 5.5],
            "beam_rotation": 25.0,
        }
    )
    assert isinstance(res_upd, dict) and res_upd["ok"] is True
    assert len(app.lightshow.patch.devices) == 0
    assert pf.label == "Face Jardin"
    assert pf.gel == "L201"
    assert pf.gel_color.startswith("#")
    assert pf.beam_rotation == pytest.approx(25.0)

    # 3. Snapshot exposes plot_fixtures + catalog while keeping devices empty
    snap = json.loads(
        build_snapshot(
            app.lightshow.patch.devices.values(),
            version=2,
            plot_fixtures=app.lightshow.plot_fixtures,
            catalog=app.lightshow.fixture_library.all(),
        )
    )
    assert snap["devices"] == []
    assert len(snap["plot_fixtures"]) == 1
    assert snap["plot_fixtures"][0]["uid"] == uid
    assert any(c["model"] == "PAR 64 CP62 (MFL)" for c in snap["catalog"])

    # 4. .olc save & reload preserves plot_fixtures with 0 console devices
    olc_path = Path(str(tmp_path)) / "plot_only.olc"
    writer = OlcWriter(olc_path, app.lightshow)
    writer.export()
    writer.write()
    reloaded = LightShow()
    ImportFile(reloaded, olc_path, FileType.OLC).parse_sync()
    assert len(reloaded.patch.devices) == 0
    assert len(reloaded.plot_fixtures) == 1
    assert reloaded.plot_fixtures[0].uid == uid
    assert reloaded.plot_fixtures[0].gel == "L201"

    # 5. Promote to channel 12 -> moves from plot_fixtures to show.patch
    res_prom = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_assign_channel", "uid": uid, "channel": 12}
    )
    assert isinstance(res_prom, dict) and res_prom["ok"] is True
    assert len(app.lightshow.plot_fixtures) == 0
    assert 12 in app.lightshow.patch.devices
    dev12 = app.lightshow.patch.devices[12]
    assert dev12.label == "Face Jardin"
    assert dev12.gel == "L201"
    assert dev12.beam_ratio == pytest.approx(2.18)
    assert dev12.beam_rotation == pytest.approx(25.0)
    assert dev12.position == pytest.approx((-1.5, -3.0, 5.5))

    # 6. Assigning an already-occupied channel fails without removing plot fixture
    res_add2 = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_add", "manufacturer": "Generic", "model": "Dimmer"}
    )
    assert isinstance(res_add2, dict) and res_add2["ok"] is True
    uid2 = str(res_add2["uid"])
    res_dup = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_assign_channel", "uid": uid2, "channel": 12}
    )
    assert isinstance(res_dup, dict) and res_dup["ok"] is False
    assert len(app.lightshow.plot_fixtures) == 1

    # 7. Delete plot-only fixture
    res_del = app._handle_viz_command({"cmd": "plot_delete", "uid": uid2})  # noqa: SLF001
    assert isinstance(res_del, dict) and res_del["ok"] is True
    assert len(app.lightshow.plot_fixtures) == 0


def test_plot_assign_batch_skip_and_conflict() -> None:
    """Spotlight batch auto-numbering promotes multiple plot fixtures atomically."""
    from olc.core.app import CoreApplication

    app = CoreApplication(settings=None)
    uids: list[str] = []
    for i in range(3):
        r = app._handle_viz_command(  # noqa: SLF001
            {
                "cmd": "plot_add",
                "manufacturer": "Generic",
                "model": "PAR 64 CP62 (MFL)",
                "position": [float(i), 0.0, 5.0],
            }
        )
        assert isinstance(r, dict) and r["ok"] is True
        uids.append(str(r["uid"]))

    # Occupy channel 2 first
    r_occ = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_add", "manufacturer": "Generic", "model": "Dimmer"}
    )
    assert isinstance(r_occ, dict) and r_occ["ok"] is True
    r_ch2 = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_assign_channel", "uid": r_occ["uid"], "channel": 2}
    )
    assert isinstance(r_ch2, dict) and r_ch2["ok"] is True

    # With skip_occupied=False, starting at 1 fails atomically (nothing promoted)
    r_fail = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_assign_batch",
            "uids": uids,
            "start": 1,
            "step": 1,
            "skip_occupied": False,
        }
    )
    assert isinstance(r_fail, dict) and r_fail["ok"] is False
    assert len(app.lightshow.plot_fixtures) == 3
    assert set(app.lightshow.patch.devices.keys()) == {2}

    # With skip_occupied=True, assigns 1, 3, 4 and clears plot_fixtures
    r_ok = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_assign_batch",
            "uids": uids,
            "start": 1,
            "step": 1,
            "skip_occupied": True,
        }
    )
    assert isinstance(r_ok, dict) and r_ok["ok"] is True
    assert [ch for _, ch in r_ok["assigned"]] == [1, 3, 4]
    assert r_ok["next_channel"] == 5
    assert len(app.lightshow.plot_fixtures) == 0
    assert set(app.lightshow.patch.devices.keys()) == {1, 2, 3, 4}


def test_builtin_theatrical_catalog_gdtf_id_and_plot_model_swap() -> None:
    """Catalog exports gdtf_id & theatrical fixtures; plot_update swaps models."""
    from olc.core.app import CoreApplication
    from olc.devices.channel import ChannelType, FixtureType
    from olc.devices.fixture import (
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
    )

    app = CoreApplication(settings=None)
    # All new theatrical & stage built-ins exist in the library
    for model in (
        "PC 1kW",
        "Fresnel 1kW",
        "Profile 614SX",
        "Blinder 4-Lite",
        "LED Bar RGBW",
        "Strobe",
    ):
        assert app.lightshow.fixture_library.get("Generic", model) is not None

    # Register a GDTF fixture and verify catalog + plot_add + plot_update carry gdtf_id
    gdtf_def = FixtureDefinition(
        manufacturer="Robe",
        model="T1 Profile",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[
            DmxModeDefinition(
                name="Mode 1",
                channel_defs=[ChannelDefinition(ChannelType.INTENSITY, 0)],
            )
        ],
        gdtf_id="Robe@T1_Profile",
        default_beam_angle=18.0,
    )
    app.lightshow.fixture_library.register(gdtf_def)

    snap = json.loads(
        build_snapshot(
            [],
            version=1,
            catalog=app.lightshow.fixture_library.all(),
        )
    )
    t1_entry = next(c for c in snap["catalog"] if c["model"] == "T1 Profile")
    assert t1_entry["gdtf"] == "Robe@T1_Profile"

    # Add a Dimmer plot fixture, then swap its model to Robe T1 Profile via plot_update
    r_add = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_add", "manufacturer": "Generic", "model": "Dimmer"}
    )
    assert isinstance(r_add, dict) and r_add["ok"] is True
    uid = str(r_add["uid"])
    r_swap = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_update",
            "uid": uid,
            "manufacturer": "Robe",
            "model": "T1 Profile",
        }
    )
    assert isinstance(r_swap, dict) and r_swap["ok"] is True
    pf = app.lightshow.plot_fixtures[0]
    assert pf.model == "T1 Profile"
    assert pf.fixture_type == "moving_head"
    assert pf.gdtf == "Robe@T1_Profile"
    assert pf.beam_angle == pytest.approx(18.0)


def test_zoom_bounds_and_profile_shutters_lifecycle() -> None:
    """Built-ins expose real zoom bounds; Profile shutters persist & transfer to OLC."""
    from olc.core.app import CoreApplication
    from olc.devices.device import LightingDevice

    app = CoreApplication(settings=None)
    expected_bounds = {
        "PC 1kW": (10.0, 55.0),
        "Fresnel 1kW": (12.0, 60.0),
        "Profile 614SX": (16.0, 35.0),
        "PAR 64 CP62 (MFL)": (11.0, 11.0),
    }
    for model, (lo, hi) in expected_bounds.items():
        fdef = app.lightshow.fixture_library.get("Generic", model)
        assert fdef.beam_angle_min == pytest.approx(lo)
        assert fdef.beam_angle_max == pytest.approx(hi)

    # Add Profile 614SX plot fixture and apply framing shutters
    r_add = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "Profile 614SX",
            "position": [0.0, -3.0, 5.0],
        }
    )
    assert isinstance(r_add, dict) and r_add["ok"] is True
    uid = str(r_add["uid"])
    shutters_payload = {
        "blades": [[0.35, 10.0], [0.2, 0.0], [0.0, 0.0], [0.4, -15.0]],
        "rotation": 12.0,
    }
    r_upd = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_update",
            "uid": uid,
            "beam_angle": 28.0,
            "shutters": shutters_payload,
        }
    )
    assert isinstance(r_upd, dict) and r_upd["ok"] is True
    pf = app.lightshow.plot_fixtures[0]
    assert pf.beam_angle == pytest.approx(28.0)
    assert pf.beam_angle_min == pytest.approx(16.0)
    assert pf.beam_angle_max == pytest.approx(35.0)
    assert pf.shutters == shutters_payload

    # Promote to channel 25 -> shutters & zoom bounds transfer cleanly to LightingDevice
    r_prom = app._handle_viz_command(  # noqa: SLF001
        {"cmd": "plot_assign_channel", "uid": uid, "channel": 25}
    )
    assert isinstance(r_prom, dict) and r_prom["ok"] is True
    dev25 = app.lightshow.patch.devices[25]
    assert dev25.beam_angle_min == pytest.approx(16.0)
    assert dev25.beam_angle_max == pytest.approx(35.0)
    assert dev25.shutters == shutters_payload

    reloaded = LightingDevice.from_dict(dev25.to_dict())
    assert reloaded.shutters == shutters_payload

    snap = json.loads(build_snapshot([dev25], version=1))
    assert snap["devices"][0]["beam_angle_min"] == pytest.approx(16.0)
    assert snap["devices"][0]["beam_angle_max"] == pytest.approx(35.0)
    assert snap["devices"][0]["shutters"] == shutters_payload


def test_viz_plot_add_batch() -> None:
    """plot_add_batch creates N plot fixtures atomically at the requested positions."""
    from olc.core.app import CoreApplication

    app = CoreApplication(settings=None)
    positions = [[-3.0, 2.0, 5.5], [-1.0, 2.0, 5.5], [1.0, 2.0, 5.5], [3.0, 2.0, 5.5]]
    res = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_add_batch",
            "manufacturer": "Generic",
            "model": "PC 1kW",
            "positions": positions,
            "beam_angle": 25.0,
            "gel": "L201",
        }
    )
    assert isinstance(res, dict) and res["ok"] is True
    uids = res["uids"]
    assert isinstance(uids, list) and len(uids) == 4
    assert len(set(uids)) == 4
    assert len(app.lightshow.plot_fixtures) == 4
    for pf, expected_pos in zip(app.lightshow.plot_fixtures, positions, strict=True):
        assert pf.model == "PC 1kW"
        assert pf.position == pytest.approx(tuple(expected_pos))
        assert pf.gel == "L201"
        assert pf.beam_angle == pytest.approx(25.0)

    # Empty positions should be rejected cleanly
    err = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_add_batch",
            "manufacturer": "Generic",
            "model": "PC 1kW",
            "positions": [],
        }
    )
    assert isinstance(err, dict) and err["ok"] is False


def test_viz_lighting_pipes_add_update_move_fixtures_and_delete() -> None:
    """Lighting pipes serialize in snapshots and move rigged fixtures on Z/Y."""
    from olc.core.app import CoreApplication

    app = CoreApplication(settings=None)
    # Place 2 plot fixtures on Y=2.0, Z=5.0 and 1 fixture elsewhere (Y=-2.0, Z=5.0)
    app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_add_batch",
            "manufacturer": "Generic",
            "model": "PC 1kW",
            "positions": [[-2.0, 2.0, 5.0], [2.0, 2.0, 5.0], [0.0, -2.0, 5.0]],
        }
    )

    r_add = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "pipe_add",
            "name": "Perche 1",
            "x_min": -4.0,
            "x_max": 4.0,
            "y": 2.0,
            "z": 5.0,
        }
    )
    assert isinstance(r_add, dict) and r_add["ok"] is True
    uid = str(r_add["uid"])
    assert len(app.lightshow.lighting_pipes) == 1

    # Raise pipe Z from 5.0 -> 6.5 (move_fixtures=True): only the 2 rigged move
    r_upd = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "pipe_update",
            "uid": uid,
            "z": 6.5,
            "move_fixtures": True,
            "commit": True,
        }
    )
    assert isinstance(r_upd, dict) and r_upd["ok"] is True
    assert r_upd["moved_fixtures"] == 2
    assert app.lightshow.lighting_pipes[0].z == pytest.approx(6.5)
    assert app.lightshow.plot_fixtures[0].position == pytest.approx((-2.0, 2.0, 6.5))
    assert app.lightshow.plot_fixtures[1].position == pytest.approx((2.0, 2.0, 6.5))
    assert app.lightshow.plot_fixtures[2].position == pytest.approx((0.0, -2.0, 5.0))

    snap = json.loads(
        build_snapshot([], version=1, lighting_pipes=app.lightshow.lighting_pipes)
    )
    assert len(snap["lighting_pipes"]) == 1
    assert snap["lighting_pipes"][0]["name"] == "Perche 1"
    assert snap["lighting_pipes"][0]["z"] == pytest.approx(6.5)

    r_del = app._handle_viz_command({"cmd": "pipe_delete", "uid": uid})  # noqa: SLF001
    assert isinstance(r_del, dict) and r_del["ok"] is True
    assert len(app.lightshow.lighting_pipes) == 0


def test_viz_plan_layers_upsert_delete_snapshot_and_olc_roundtrip() -> None:
    """Plan layers upsert/delete, reassign fixtures, and round-trip via .olc."""

    from olc.core.app import CoreApplication
    from olc.files.olc.writer import OlcWriter
    from olc.files.parsed_data import ParsedData

    app = CoreApplication(settings=None)

    # Create a custom user layer
    res = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "layer_upsert",
            "layer": {
                "id": "floor",
                "name": "Floor",
                "visibility": "gray",
                "locked": False,
                "printable": False,
                "opacity": 0.65,
                "default_z": 0.0,
                "order": 45,
                "builtin": False,
            },
        }
    )
    assert isinstance(res, dict) and res["ok"] is True
    assert any(
        layer.id == "floor" and layer.visibility == "gray"
        for layer in app.lightshow.plan_layers
    )

    # Add plot fixture on the custom layer
    r_add = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "PC 1kW",
            "position": [1.0, 2.0, 0.0],
            "layer": "floor",
        }
    )
    assert isinstance(r_add, dict) and r_add["ok"] is True
    assert app.lightshow.plot_fixtures[0].layer == "floor"

    # Snapshot carries layers and fixture layer
    snap = json.loads(
        build_snapshot(
            [],
            version=2,
            plot_fixtures=app.lightshow.plot_fixtures,
            plan_layers=app.lightshow.plan_layers,
        )
    )
    assert any(
        layer["id"] == "floor" and layer["printable"] is False
        for layer in snap["layers"]
    )
    assert snap["plot_fixtures"][0]["layer"] == "floor"

    # .olc writer + ParsedData import round-trip
    writer = OlcWriter(None, app.lightshow)
    writer.export()
    raw = writer.data
    assert any(layer["id"] == "floor" for layer in raw["plan_layers"])
    assert raw["plot_fixtures"][0]["layer"] == "floor"

    app2 = CoreApplication(settings=None)
    pd = ParsedData(app2.lightshow)
    pd.data["plan_layers"] = raw["plan_layers"]
    pd.data["plot_fixtures"] = raw["plot_fixtures"]
    pd.import_plan_layers()
    pd.import_plot_fixtures()
    assert any(
        layer.id == "floor" and layer.visibility == "gray"
        for layer in app2.lightshow.plan_layers
    )
    assert app2.lightshow.plot_fixtures[0].layer == "floor"

    # Reject deleting built-in layer
    r_err = app._handle_viz_command({"cmd": "layer_delete", "id": "lighting"})  # noqa: SLF001
    assert isinstance(r_err, dict) and r_err["ok"] is False

    # Deleting user layer clears fixture's layer back to default
    r_del = app._handle_viz_command({"cmd": "layer_delete", "id": "floor"})  # noqa: SLF001
    assert isinstance(r_del, dict) and r_del["ok"] is True
    assert not any(layer.id == "floor" for layer in app.lightshow.plan_layers)
    assert app.lightshow.plot_fixtures[0].layer == ""


def test_viz_plan_underlays_upsert_delete_snapshot_and_olc_roundtrip() -> None:
    """Plan underlays upsert/delete via ZMQ, serialize in snapshot, and round-trip."""
    from olc.core.app import CoreApplication
    from olc.files.olc.writer import OlcWriter
    from olc.files.parsed_data import ParsedData

    app = CoreApplication(settings=None)
    res = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "underlay_upsert",
            "underlay": {
                "uid": "ul_plan",
                "name": "Plan Sol",
                "path": "/tmp/theatre_plan.pdf",
                "page": 2,
                "dpi": 300,
                "plane": "top",
                "elevation": 0.0,
                "origin": [1.25, -0.75],
                "scale_x": 0.008,
                "scale_y": 0.0085,
                "rotation_deg": -1.5,
                "flip_x": False,
                "exclude_crops": [[10.0, -5.0, 20.0, 5.0]],
                "invert": True,
                "grayscale": True,
                "visible": True,
                "visible_in_3d": True,
                "opacity_3d": 0.65,
                "hidden_dxf_layers": ["COTES", "CARTOUCHE"],
            },
        }
    )
    assert isinstance(res, dict) and res["ok"] is True
    res2 = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "underlay_upsert",
            "underlay": {
                "uid": "ul_sec",
                "name": "Coupe",
                "path": "/tmp/theatre_plan.dwg",
                "plane": "side",
                "elevation": 2.5,
                "flip_x": True,
                "crop": [-10.0, 0.0, 10.0, 12.0],
                "visible_in_3d": True,
                "opacity_3d": 0.45,
            },
        }
    )
    assert isinstance(res2, dict) and res2["ok"] is True
    assert len(app.lightshow.plan_underlays) == 2
    assert app.lightshow.plan_underlays[0].page == 2
    assert app.lightshow.plan_underlays[0].rotation_deg == pytest.approx(-1.5)
    assert app.lightshow.plan_underlays[0].hidden_dxf_layers == ["COTES", "CARTOUCHE"]
    assert app.lightshow.plan_underlays[1].plane == "side"
    assert app.lightshow.plan_underlays[1].crop == (-10.0, 0.0, 10.0, 12.0)

    snap = json.loads(
        build_snapshot(
            [],
            version=3,
            plan_underlays=app.lightshow.plan_underlays,
        )
    )
    assert len(snap["underlays"]) == 2
    assert snap["underlays"][0]["path"] == "/tmp/theatre_plan.pdf"
    assert snap["underlays"][0]["dpi"] == 300
    assert snap["underlays"][0]["hidden_dxf_layers"] == ["COTES", "CARTOUCHE"]
    assert snap["underlays"][0]["exclude_crops"] == [[10.0, -5.0, 20.0, 5.0]]
    assert snap["underlays"][1]["plane"] == "side"
    assert snap["underlays"][1]["flip_x"] is True

    writer = OlcWriter(None, app.lightshow)
    writer.export()
    raw = writer.data
    assert len(raw["plan_underlays"]) == 2
    assert raw["plan_underlays"][0]["path"] == "/tmp/theatre_plan.pdf"

    app2 = CoreApplication(settings=None)
    pd = ParsedData(app2.lightshow)
    pd.data["plan_underlays"] = raw["plan_underlays"]
    pd.import_plan_underlays()
    assert len(app2.lightshow.plan_underlays) == 2
    assert app2.lightshow.plan_underlays[0].scale_y == pytest.approx(0.0085)
    assert app2.lightshow.plan_underlays[0].hidden_dxf_layers == ["COTES", "CARTOUCHE"]
    assert app2.lightshow.plan_underlays[0].exclude_crops == [(10.0, -5.0, 20.0, 5.0)]
    assert app2.lightshow.plan_underlays[1].elevation == pytest.approx(2.5)
    assert app2.lightshow.plan_underlays[1].crop == (-10.0, 0.0, 10.0, 12.0)

    r_del = app._handle_viz_command({"cmd": "underlay_delete", "uid": "ul_plan"})  # noqa: SLF001
    assert isinstance(r_del, dict) and r_del["ok"] is True
    assert len(app.lightshow.plan_underlays) == 1
    assert app.lightshow.plan_underlays[0].uid == "ul_sec"


def test_viz_drapery_crud_layer_snapshot_and_olc_roundtrip() -> None:
    """Built-in Drapery layer + Drapery CRUD + ZMQ snapshot + .olc round-trip."""
    from olc.core.app import CoreApplication
    from olc.files.olc.writer import OlcWriter
    from olc.files.parsed_data import ParsedData
    from olc.show.lightshow import default_plan_layers

    # 1. Built-in Drapery layer is present at order 25 (between scenery 20 & rigging 30)
    defs = {ly.id: ly for ly in default_plan_layers()}
    assert "drapery" in defs
    assert defs["drapery"].order == 25
    assert defs["drapery"].locked is False
    assert defs["drapery"].builtin is True

    app = CoreApplication(settings=None)
    # Create a custom user layer first
    r_ly = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "layer_upsert",
            "layer": {"id": "masking", "name": "Masking", "order": 26},
        }
    )
    assert isinstance(r_ly, dict) and r_ly["ok"] is True

    # 2. Add drapery via ZMQ command
    r_add = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "drapery_add",
            "name": "Pendrillon J1",
            "kind": "leg",
            "x1": -6.0,
            "y1": 1.0,
            "x2": -4.0,
            "y2": 1.0,
            "z_top": 7.5,
            "height": 7.5,
            "pleated": True,
            "pleat_depth": 0.15,
            "layer": "masking",
        }
    )
    assert isinstance(r_add, dict) and r_add["ok"] is True
    uid = r_add["uid"]
    assert len(app.lightshow.draperies) == 1
    assert app.lightshow.draperies[0].kind == "leg"

    # 3. Update drapery
    r_upd = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "drapery_update",
            "uid": uid,
            "kind": "curtain",
            "opening": 0.35,
            "color": "#202028",
            "opacity": 0.9,
            "commit": True,
        }
    )
    assert isinstance(r_upd, dict) and r_upd["ok"] is True
    d0 = app.lightshow.draperies[0]
    assert d0.kind == "curtain"
    assert d0.opening == pytest.approx(0.35)
    assert d0.color == "#202028"
    assert d0.opacity == pytest.approx(0.9)

    # 4. Snapshot serialization
    snap = json.loads(
        build_snapshot(
            [],
            version=4,
            draperies=app.lightshow.draperies,
            plan_layers=app.lightshow.plan_layers,
        )
    )
    assert len(snap["draperies"]) == 1
    assert snap["draperies"][0]["uid"] == uid
    assert snap["draperies"][0]["layer"] == "masking"

    # 5. .olc writer + ParsedData import round-trip
    writer = OlcWriter(None, app.lightshow)
    writer.export()
    raw = writer.data
    assert len(raw["draperies"]) == 1
    app2 = CoreApplication(settings=None)
    pd = ParsedData(app2.lightshow)
    pd.data["draperies"] = raw["draperies"]
    pd.import_draperies()
    assert len(app2.lightshow.draperies) == 1
    assert app2.lightshow.draperies[0].name == "Pendrillon J1"
    assert app2.lightshow.draperies[0].opening == pytest.approx(0.35)

    # 6. Deleting user layer clears drapery.layer back to built-in default ("")
    r_del_ly = app._handle_viz_command({"cmd": "layer_delete", "id": "masking"})  # noqa: SLF001
    assert isinstance(r_del_ly, dict) and r_del_ly["ok"] is True
    assert app.lightshow.draperies[0].layer == ""

    # 7. Deleting built-in drapery layer is rejected
    r_err = app._handle_viz_command({"cmd": "layer_delete", "id": "drapery"})  # noqa: SLF001
    assert isinstance(r_err, dict) and r_err["ok"] is False

    # 8. Delete drapery
    r_del = app._handle_viz_command({"cmd": "drapery_delete", "uid": uid})  # noqa: SLF001
    assert isinstance(r_del, dict) and r_del["ok"] is True
    assert app.lightshow.draperies == []
