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
"""Unit tests for DMX Patch actions and Undo/Redo."""

from __future__ import annotations

from unittest.mock import MagicMock

import numpy as np

from olc.core.app import CoreApplication


def test_patch_add_outputs_and_undo_redo() -> None:
    """Test patch.add_outputs action and its undo/redo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch

    # 1. Initialize empty patch
    app.action_registry.execute("patch.clear")
    assert len(patch.devices) == 0

    patch_events = 0

    def on_patch_changed() -> None:
        nonlocal patch_events
        patch_events += 1

    app.subscribe("patch.changed", on_patch_changed)

    # Add output patch: Channel 5 to Output 10, Universe 1
    app.action_registry.execute("patch.add_outputs", [(5, 10, 1, 0)])
    assert patch_events == 1
    assert patch.get_output_info(1, 10) == (5, 0)  # (channel, curve)
    assert [(ch.address, ch.universe) for ch in patch.devices[5].channels] == [(10, 1)]

    # Undo add patch
    app.history.undo()
    assert patch_events == 2
    assert patch.get_output_info(1, 10) is None

    # Redo add patch
    app.history.redo()
    assert patch_events == 3
    assert patch.get_output_info(1, 10) == (5, 0)

    # Add another patch to the same output: Channel 6 to Output 10, Universe 1
    # This should unpatch Channel 5 from Output 10 first
    app.action_registry.execute("patch.add_outputs", [(6, 10, 1, 0)])
    assert patch.get_output_info(1, 10) == (6, 0)
    assert not patch.is_patched(5)
    assert [(ch.address, ch.universe) for ch in patch.devices[6].channels] == [(10, 1)]

    # Undo setting to Channel 6 -> should restore Channel 5 on Output 10
    app.history.undo()
    assert patch.get_output_info(1, 10) == (5, 0)
    assert [(ch.address, ch.universe) for ch in patch.devices[5].channels] == [(10, 1)]
    assert not patch.is_patched(6)

    # Redo -> Channel 6 on Output 10
    app.history.redo()
    assert patch.get_output_info(1, 10) == (6, 0)


def test_patch_unpatch_batch_and_undo_redo() -> None:
    """Test patch.unpatch_batch action and its undo/redo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch

    app.action_registry.execute("patch.clear")
    app.action_registry.execute("patch.add_outputs", [(6, 10, 1, 0)])
    assert patch.get_output_info(1, 10) == (6, 0)

    # Unpatch output 10
    app.action_registry.execute("patch.unpatch_batch", addresses=[(1, 10)])
    assert patch.get_output_info(1, 10) is None
    assert not patch.is_patched(6)

    # Undo unpatch -> restore Channel 6 on Output 10
    app.history.undo()
    assert patch.get_output_info(1, 10) == (6, 0)
    assert [(ch.address, ch.universe) for ch in patch.devices[6].channels] == [(10, 1)]


def test_patch_set_1on1_and_undo_redo() -> None:
    """Test patch.set_1on1 action and its undo/redo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch

    app.action_registry.execute("patch.clear")
    app.action_registry.execute("patch.add_outputs", [(6, 10, 1, 0)])

    # Set 1on1 patch
    app.action_registry.execute("patch.set_1on1")
    # Output 1 should be Channel 1, Output 10 should be Channel 10
    assert patch.get_output_info(1, 1) == (1, 0)
    assert patch.get_output_info(1, 10) == (10, 0)

    # Undo 1on1 -> should restore Channel 6 on Output 10 and clear others
    app.history.undo()
    assert patch.get_output_info(1, 10) == (6, 0)
    assert patch.get_output_info(1, 1) is None

    # Redo 1on1
    app.history.redo()
    assert patch.get_output_info(1, 1) == (1, 0)
    assert patch.get_output_info(1, 10) == (10, 0)


def test_patch_set_device_curve_and_undo_redo() -> None:
    """Test patch.set_device_curve action and its undo/redo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch

    app.action_registry.execute("patch.set_1on1")
    assert patch.get_output_info(1, 10) == (10, 0)

    # Set device curve
    app.action_registry.execute("patch.set_device_curve", 10, 5)
    assert patch.get_output_info(1, 10) == (10, 5)

    # Undo set device curve
    app.history.undo()
    assert patch.get_output_info(1, 10) == (10, 0)

    # Redo set device curve
    app.history.redo()
    assert patch.get_output_info(1, 10) == (10, 5)


def test_universe_blackout_and_undo_redo() -> None:
    """Test universe.blackout action and its undo/redo."""
    settings = MagicMock()
    app = CoreApplication(settings)

    mock_engine = MagicMock()
    initial_frame = np.full(512, 120, dtype=np.uint8)
    mock_engine.snapshot_universe.return_value = initial_frame.copy()
    app.engine = mock_engine

    blackout_events: list[int] = []

    def on_blackout_changed(univ_id: int) -> None:
        blackout_events.append(univ_id)

    app.subscribe("universe.blackout_changed", on_blackout_changed)

    # Execute blackout on universe 2
    app.action_registry.execute("universe.blackout", 2)
    mock_engine.snapshot_universe.assert_called_with(2)
    mock_engine.blackout.assert_called_once_with(2)
    assert blackout_events == [2]

    # Undo blackout -> should restore initial frame
    app.history.undo()
    mock_engine.apply_universe_frame.assert_called_once()
    assert mock_engine.apply_universe_frame.call_args[0][0] == 2
    assert np.array_equal(
        mock_engine.apply_universe_frame.call_args[0][1], initial_frame
    )
    assert blackout_events == [2, 2]

    # Redo blackout
    app.history.redo()
    assert mock_engine.blackout.call_count == 2
    assert blackout_events == [2, 2, 2]


def test_dmx_set_universe_levels() -> None:
    """Test dmx.set_universe_levels action."""
    settings = MagicMock()
    app = CoreApplication(settings)

    mock_engine = MagicMock()
    app.engine = mock_engine

    dmx_events: list[tuple[int, dict[int, int]]] = []

    def on_dmx_changed(univ_id: int, channels: dict[int, int]) -> None:
        dmx_events.append((univ_id, channels))

    app.subscribe("universe.dmx_changed", on_dmx_changed)

    # Execute set_universe_levels
    app.action_registry.execute("dmx.set_universe_levels", 1, {0: 255, 10: 128})
    mock_engine.set_channels.assert_called_once_with(1, {0: 255, 10: 128})
    assert len(dmx_events) == 1
    assert dmx_events[0] == (1, {0: 255, 10: 128})

    # Action should not be undoable
    assert len(app.history.undo_stack) == 0


def test_patch_set_device_label_and_move_address_undo_redo() -> None:
    """Test patch.set_device_label and patch.move_device_address."""
    import pytest

    from olc.show.patch import PatchCollisionError

    settings = MagicMock()
    app = CoreApplication(settings)
    app.action_registry.execute("patch.clear")
    patch = app.lightshow.patch
    patch.add_universe(2)

    patch.patch_dimmer(channel=1, universe=1, address=10)
    patch.patch_dimmer(channel=2, universe=1, address=20)

    # 1. Set device label + Undo/Redo
    app.action_registry.execute("patch.set_device_label", 1, "Key Left")
    dev1 = patch.get_device(1)
    assert dev1 is not None
    assert dev1.label == "Key Left"

    app.history.undo()
    dev1 = patch.get_device(1)
    assert dev1 is not None
    assert dev1.label != "Key Left"

    app.history.redo()
    dev1 = patch.get_device(1)
    assert dev1 is not None
    assert dev1.label == "Key Left"

    # 2. Move address to universe 2, address 50 (no collision)
    app.action_registry.execute("patch.move_device_address", 1, 2, 50)
    assert patch.get_address_occupant(1, 10) is None
    assert patch.get_address_occupant(2, 50) == 1

    app.history.undo()
    assert patch.get_address_occupant(1, 10) == 1
    assert patch.get_address_occupant(2, 50) is None

    # 3. Collision with force=False raises PatchCollisionError
    with pytest.raises(PatchCollisionError):
        app.action_registry.execute("patch.move_device_address", 1, 1, 20, force=False)

    # 4. Collision with force=True overwrites channel 2, and Undo restores both
    app.action_registry.execute("patch.move_device_address", 1, 1, 20, force=True)
    assert patch.get_address_occupant(1, 20) == 1
    assert patch.get_device(2) is None

    app.history.undo()
    assert patch.get_address_occupant(1, 10) == 1
    assert patch.get_address_occupant(1, 20) == 2


def test_patch_set_device_notes_and_pan_tilt_options_undo_redo() -> None:
    """Test patch.set_device_notes and patch.set_device_pan_tilt_options."""
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice

    app = CoreApplication(MagicMock())
    dev = LightingDevice(
        fixture_id=1,
        label="Mover 1",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(
                ChannelType.PAN,
                1,
                1,
                physical_min=-270.0,
                physical_max=270.0,
            ),
            Channel(
                ChannelType.PAN,
                1,
                2,
                fine=True,
                physical_min=-270.0,
                physical_max=270.0,
            ),
            Channel(
                ChannelType.TILT,
                1,
                3,
                physical_min=-135.0,
                physical_max=135.0,
            ),
            Channel(
                ChannelType.TILT,
                1,
                4,
                fine=True,
                physical_min=-135.0,
                physical_max=135.0,
            ),
        ],
    )
    app.lightshow.patch.restore_device(dev)

    # 1. Notes edit + undo/redo
    app.action_registry.execute("patch.set_device_notes", 1, "Stage Right")
    assert dev.notes == "Stage Right"
    app.history.undo()
    assert dev.notes == ""
    app.history.redo()
    assert dev.notes == "Stage Right"

    # 2. Pan/Tilt invert + swap 16-bit + undo/redo
    app.action_registry.execute(
        "patch.set_device_pan_tilt_options",
        1,
        invert_pan=True,
        invert_tilt=True,
        swap_pan_tilt=True,
    )
    assert dev.is_pan_inverted is True
    assert dev.is_tilt_inverted is True
    assert dev.swap_pan_tilt is True
    pan_c = dev.get_channel(ChannelType.PAN)
    tilt_c = dev.get_channel(ChannelType.TILT)
    assert pan_c is not None and tilt_c is not None
    assert pan_c.address == 3
    assert tilt_c.address == 1

    app.history.undo()
    assert dev.is_pan_inverted is False
    assert dev.is_tilt_inverted is False
    assert dev.swap_pan_tilt is False
    assert pan_c.address == 1
    assert tilt_c.address == 3

    app.history.redo()
    assert dev.is_pan_inverted is True
    assert dev.is_tilt_inverted is True
    assert dev.swap_pan_tilt is True
    assert pan_c.address == 3
    assert tilt_c.address == 1


def test_invert_tilt_flips_dmx_preserves_angle_and_viz_bounds() -> None:
    """Invert Tilt keeps angle, flips DMX, and sends canonical viz bounds."""
    import pytest

    from olc.devices.channel import Channel, ChannelType
    from olc.devices.device import FixtureType, LightingDevice
    from olc.dmx_engine.patch_snapshot import _channel_row

    settings = MagicMock()
    app = CoreApplication(settings)
    dev = LightingDevice(
        fixture_id=1,
        label="Spot 1",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(
                ChannelType.TILT,
                1,
                1,
                physical_min=-135.0,
                physical_max=135.0,
                physical_unit="deg",
            ),
            Channel(
                ChannelType.TILT,
                1,
                2,
                fine=True,
                physical_min=-135.0,
                physical_max=135.0,
                physical_unit="deg",
            ),
        ],
    )
    app.lightshow.patch.restore_device(dev)
    dev.set_tilt_degrees(45.0)
    tilt_c = dev.get_channel(ChannelType.TILT)
    assert tilt_c is not None
    dmx_before = tilt_c.value
    assert dmx_before > 128

    app.action_registry.execute(
        "patch.set_device_pan_tilt_options", 1, invert_tilt=True
    )
    # Logical angle stays +45° while DMX output flips to opposite side of midpoint
    assert dev.tilt_degrees == pytest.approx(45.0, abs=0.1)
    assert tilt_c.value == pytest.approx(255 - dmx_before, abs=1)

    # Patch snapshot sends canonical mechanical limits (-135, 135) to olc-viz
    row = _channel_row(tilt_c)
    assert row["physical_min"] == pytest.approx(-135.0)
    assert row["physical_max"] == pytest.approx(135.0)
