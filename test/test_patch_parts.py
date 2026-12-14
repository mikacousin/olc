# -*- coding: utf-8 -*-
"""Unit tests for PatchPart (two-fer & multi-dimmer/multi-patch) across OLC & viz."""

from __future__ import annotations

import json

import pytest

from olc.core.app import CoreApplication
from olc.devices.device import (
    Channel,
    ChannelType,
    FixtureType,
    LightingDevice,
    PatchPart,
)
from olc.dmx import Dmx
from olc.dmx_engine.patch_snapshot import build_snapshot
from olc.show.patch import PatchCollisionError


def test_add_output_unifies_into_patch_part_and_unpatch_promotes() -> None:
    """add_output on an existing dimmer creates a PatchPart with its own curve."""
    app = CoreApplication(settings=None)
    patch = app.lightshow.patch
    patch.patch_empty()

    patch.add_output(1, 10, 1)
    patch.add_output(1, 11, 1, curve=2)

    dev = patch.get_device(1)
    assert dev is not None
    assert len(dev.channels) == 1
    assert (dev.universe, dev.address) == (1, 10)
    assert len(dev.parts) == 1
    p2 = dev.parts[0]
    assert p2.part_number == 2
    assert (p2.universe, p2.address) == (1, 11)
    assert p2.curve_id == 2
    assert patch.get_output_info(1, 10) == (1, 0)
    assert patch.get_output_info(1, 11) == (1, 2)

    # Unpatching Part 1 promotes Part 2 into Part 1
    patch.unpatch_address(1, 10)
    assert patch.get_address_occupant(1, 10) is None
    assert (dev.universe, dev.address) == (1, 11)
    assert dev.curve_id == 2
    assert len(dev.parts) == 0


def test_two_fer_and_multi_dimmer_dmx_routing_and_proportion() -> None:
    """Two-fer shares Part 1 DMX; Multi-Dimmer drives its output with proportion."""
    app = CoreApplication(settings=None)
    patch = app.lightshow.patch
    dmx = Dmx(None, app.lightshow)
    patch.patch_empty()

    patch.patch_dimmer(1, universe=1, address=10)
    # Part 2: Two-fer (same address, no collision)
    p2 = patch.add_patch_part(1, position=(1.0, 2.0, 5.0))
    assert p2.is_two_fer(1, 10)
    # Part 3: Multi-Dimmer on 1.12 with 50% proportion
    p3 = patch.add_patch_part(1, universe=1, address=12, proportion=0.5)
    assert not p3.is_two_fer(1, 10)

    # Collision on occupied Part 3 address raises PatchCollisionError
    with pytest.raises(PatchCollisionError):
        patch.patch_dimmer(2, universe=1, address=12)

    # Drive channel 1 to 100% -> 1.10 gets 255, 1.12 gets ~128 (50% proportion)
    dmx.levels["user"][0] = 1.0
    dmx.set_levels()
    assert int(dmx.frame[0][9]) == 255
    assert int(dmx.frame[0][11]) in (127, 128)


def test_legacy_multi_channel_dimmer_migrates_to_patch_parts() -> None:
    """Legacy .olc dimmers with >1 coarse INTENSITY channels migrate transparently."""
    legacy = LightingDevice(
        fixture_id=5,
        label="Front",
        fixture_type=FixtureType.DIMMER,
        channels=[
            Channel(ChannelType.INTENSITY, universe=1, address=20),
            Channel(ChannelType.INTENSITY, universe=1, address=21),
        ],
    )
    data = legacy.to_dict()
    assert "parts" not in data
    restored = LightingDevice.from_dict(data)
    assert len(restored.channels) == 1
    assert (restored.universe, restored.address) == (1, 20)
    assert len(restored.parts) == 1
    assert (restored.parts[0].universe, restored.parts[0].address) == (1, 21)

    # Round-trip with parts serialized
    re_data = restored.to_dict()
    assert len(re_data["parts"]) == 1
    restored2 = LightingDevice.from_dict(re_data)
    assert len(restored2.parts) == 1
    assert restored2.parts[0].part_number == 2


def test_patch_part_actions_undo_redo_and_viz_bridge() -> None:
    """Verify patch.add_part/update_part/remove_part undo/redo and olc-viz protocol."""
    app = CoreApplication(settings=None)
    app.lightshow.patch.patch_empty()
    app.lightshow.patch.patch_dimmer(1, universe=1, address=10)

    # Add Part 2 (Two-fer) via action
    p2 = app.action_registry.execute("patch.add_part", 1)
    assert isinstance(p2, PatchPart)
    assert p2.part_number == 2
    dev = app.lightshow.patch.get_device(1)
    assert dev is not None and len(dev.parts) == 1

    # Snapshot emits Part 1 (no "part") and Part 2 ("part": 2) sharing DMX 1.10
    snap = json.loads(build_snapshot(app.lightshow.patch.devices.values(), version=1))
    assert len(snap["devices"]) == 2
    assert "part" not in snap["devices"][0]
    assert snap["devices"][1]["id"] == 1
    assert snap["devices"][1]["part"] == 2
    assert snap["devices"][1]["address"] == 10

    # VizCommand set_3d targeting part=2 updates Part 2 without touching Part 1
    res = app._handle_viz_command(  # noqa: SLF001
        {
            "cmd": "set_3d",
            "device_id": 1,
            "part": 2,
            "position": [2.5, -1.0, 5.5],
            "beam_angle": 18.0,
            "gel": "L201",
            "commit": True,
        }
    )
    assert isinstance(res, dict) and res["ok"] is True
    assert dev.position == pytest.approx((0.0, 0.0, 4.0))
    assert dev.parts[0].position == pytest.approx((2.5, -1.0, 5.5))
    assert dev.parts[0].beam_angle == pytest.approx(18.0)
    assert dev.parts[0].gel == "L201"

    # Undo restores Part 2's previous state; Redo re-applies; Remove + Undo works
    app.history.undo()
    assert dev.parts[0].gel == ""
    app.history.redo()
    assert dev.parts[0].gel == "L201"

    app.action_registry.execute("patch.remove_part", 1, 2)
    assert len(dev.parts) == 0
    app.history.undo()
    assert len(dev.parts) == 1
    assert dev.parts[0].gel == "L201"
