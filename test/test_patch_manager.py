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
"""Unit tests for the unified PatchManager, collision detection, and routing."""
# pylint: disable=import-outside-toplevel

from __future__ import annotations

from unittest.mock import MagicMock

import pytest

from olc.core.app import CoreApplication
from olc.devices.builtin import (
    create_moving_head_definition,
)
from olc.dmx import Dmx
from olc.show.patch import PatchCollisionError, PatchManager


def test_patch_manager_initialization() -> None:
    """Test default initialization with empty patch and explicit 1:1 patch."""
    pm = PatchManager(universes=[1, 2])
    assert pm.universes == [1, 2]
    # Default patch is empty
    assert not pm.is_patched(1)
    assert pm.get_address_occupant(1, 1) is None
    assert pm.is_address_free(1, 1)
    assert len(pm.devices) == 0

    # Explicit 1:1 patch
    pm.patch_1on1()
    assert pm.is_patched(1)
    assert pm.get_address_occupant(1, 1) == 1
    assert pm.get_address_occupant(1, 512) == 512
    assert not pm.is_address_free(1, 1)
    assert pm.get_first_patched_channel() == 1
    assert pm.get_last_patched_channel() == 1024


def test_patch_dimmer_8bit_and_16bit() -> None:
    """Test patching standard and 16-bit dimmers."""
    pm = PatchManager(universes=[1])
    pm.patch_empty()
    assert len(pm.devices) == 0

    # 1. Patch 8-bit dimmer on channel 5, address 10, curve 3
    dev1 = pm.patch_dimmer(channel=5, universe=1, address=10, curve=3)
    assert dev1.fixture_id == 5
    assert pm.get_address_occupant(1, 10) == 5
    assert not pm.is_address_free(1, 10)
    assert pm.get_output_info(1, 10) == (5, 3)
    assert [(ch.address, ch.universe) for ch in dev1.channels] == [(10, 1)]

    # 2. Patch 16-bit dimmer on channel 6, address 20
    dev2 = pm.patch_dimmer(channel=6, universe=1, address=20, fine=True)
    assert dev2.fixture_id == 6
    assert dev2.has_16bit_dimmer
    assert pm.get_address_occupant(1, 20) == 6
    assert pm.get_address_occupant(1, 21) == 6


def test_patch_device_moving_head() -> None:
    """Test patching a multi-parameter fixture."""
    pm = PatchManager(universes=[1, 2])
    pm.patch_empty()

    mh_def = create_moving_head_definition()
    dev = pm.patch_device(
        device_id=101,
        fixture_def=mh_def,
        universe=1,
        address=100,
        label="Spot 1",
    )
    assert dev.fixture_id == 101
    assert dev.channel_count() == 8
    # Addresses 100 to 107 should be occupied by 101
    for addr in range(100, 108):
        assert pm.get_address_occupant(1, addr) == 101
        assert not pm.is_address_free(1, addr)
    assert pm.is_address_free(1, 99)
    assert pm.is_address_free(1, 108)


def test_collision_detection_and_prevention() -> None:
    """Test collision detection and error raising."""
    pm = PatchManager(universes=[1])
    pm.patch_empty()

    mh_def = create_moving_head_definition()
    pm.patch_device(device_id=1, fixture_def=mh_def, universe=1, address=10)

    # Collision overlapping at start
    with pytest.raises(PatchCollisionError) as exc_info:
        pm.patch_device(device_id=2, fixture_def=mh_def, universe=1, address=15)
    assert exc_info.value.universe == 1
    assert exc_info.value.address == 15
    assert exc_info.value.colliding_device_id == 1
    assert exc_info.value.new_device_id == 2

    # Collision overlapping at boundary (address 17 is the last channel of device 1)
    with pytest.raises(PatchCollisionError):
        pm.patch_dimmer(channel=3, universe=1, address=17)

    # Free address right after (address 18)
    pm.patch_dimmer(channel=3, universe=1, address=18)
    assert pm.get_address_occupant(1, 18) == 3

    # Force patch should overwrite collision
    pm.patch_dimmer(channel=4, universe=1, address=12, force=True)
    assert pm.get_address_occupant(1, 12) == 4
    # The previous fixture 1 was unpatched due to the collision overwrite
    assert pm.get_device(1) is None


def test_auto_patch_sequential() -> None:
    """Test auto_patch across multiple devices and universe overflow."""
    pm = PatchManager(universes=[1, 2])
    pm.patch_empty()

    mh_def = create_moving_head_definition()
    # 3 moving heads (8 channels each) starting at universe 1 address 1
    patched = pm.auto_patch(
        device_ids=[1, 2, 3],
        fixture_def=mh_def,
        start_universe=1,
        start_address=1,
    )
    assert len(patched) == 3
    # Device 1: 1-8
    assert patched[0].footprint()[1] == (1, 8)
    # Device 2: 9-16
    assert patched[1].footprint()[1] == (9, 16)
    # Device 3: 17-24
    assert patched[2].footprint()[1] == (17, 24)

    # Overflow case: start at 508 (508 + 8 = 515 > 512)
    # Should wrap to universe 2 address 1
    patched_overflow = pm.auto_patch(
        device_ids=[4],
        fixture_def=mh_def,
        start_universe=1,
        start_address=508,
    )
    assert patched_overflow[0].footprint()[2] == (1, 8)


def test_unpatch_device_and_address() -> None:
    """Test unpatching devices and specific addresses."""
    pm = PatchManager(universes=[1])
    pm.patch_empty()

    mh_def = create_moving_head_definition()
    pm.patch_device(device_id=10, fixture_def=mh_def, universe=1, address=50)
    assert not pm.is_address_free(1, 50)

    # Unpatch device
    removed = pm.unpatch_device(10)
    assert removed is not None
    assert removed.fixture_id == 10
    assert pm.is_address_free(1, 50)
    assert pm.get_device(10) is None

    # Patch and unpatch by address
    pm.patch_device(device_id=20, fixture_def=mh_def, universe=1, address=50)
    unpatched_id = pm.unpatch_address(1, 55)
    assert unpatched_id == 20
    assert pm.is_address_free(1, 50)


def test_patch_actions_device_undo_redo() -> None:
    """Test patch.device and patch.unpatch_device actions with Undo/Redo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch
    patch.patch_empty()

    mh_def = create_moving_head_definition()

    # 1. Execute patch.device
    app.action_registry.execute(
        "patch.device",
        device_id=42,
        fixture_def=mh_def,
        universe=1,
        address=100,
        label="MySpot",
    )
    assert patch.has_device(42)
    assert patch.get_address_occupant(1, 100) == 42

    # 2. Undo
    app.history.undo()
    assert not patch.has_device(42)
    assert patch.is_address_free(1, 100)

    # 3. Redo
    app.history.redo()
    assert patch.has_device(42)
    assert patch.get_address_occupant(1, 100) == 42

    # 4. Unpatch device action
    app.action_registry.execute("patch.unpatch_device", device_id=42)
    assert not patch.has_device(42)

    # Undo unpatch
    app.history.undo()
    assert patch.has_device(42)
    assert patch.get_address_occupant(1, 100) == 42


def test_engine_vectorized_levels_with_devices() -> None:
    """Test fast vector distribution in Dmx engine with multi-parameter devices."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch
    patch.patch_empty()

    # 1. Patch a dimmer on ch 1, addr 1
    patch.patch_dimmer(channel=1, universe=1, address=1)
    # 2. Patch a moving head on id 2, addr 10 (8 channels)
    mh_def = create_moving_head_definition()
    spot = patch.patch_device(device_id=2, fixture_def=mh_def, universe=1, address=10)

    # Set pan to 16-bit value: 0x1234
    spot.set_pan_16bit(0x1234)

    dmx = Dmx(backend=None, lightshow=app.lightshow)
    # Set dimmer level for ch 1 to 200/255
    dmx.levels["sequence"][0] = 200.0 / 255.0

    # Call set_levels()
    dmx.set_levels()

    # Check universe 1 frame:
    # addr 1 (index 0) = dimmer = 200
    assert dmx.frame[0][0] == 200
    # addr 10 (index 9) = pan coarse = 0x12
    assert dmx.frame[0][9] == 0x12
    # addr 11 (index 10) = pan fine = 0x34
    assert dmx.frame[0][10] == 0x34


def test_patch_clear_and_set_1on1_undo_preserves_multi_param_devices() -> None:
    """Test undo of patch.clear and patch.set_1on1 restores multi-param devices."""
    from olc.devices.builtin import create_rgbw_definition

    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch
    patch.patch_empty()

    mh_def = create_moving_head_definition()
    rgbw_def = create_rgbw_definition()

    patch.patch_device(
        device_id=42, fixture_def=mh_def, universe=1, address=100, label="Spot 42"
    )
    patch.patch_device(
        device_id=10, fixture_def=rgbw_def, universe=1, address=20, label="Wash 10"
    )

    # 1. patch.clear and undo
    app.action_registry.execute("patch.clear")
    assert not patch.has_device(42)
    assert not patch.has_device(10)

    app.history.undo()
    assert patch.has_device(42)
    assert patch.has_device(10)
    dev42 = patch.get_device(42)
    assert dev42 is not None
    assert dev42.label == "Spot 42"
    assert dev42.channel_count() == 8

    # 2. patch.set_1on1 and undo
    app.action_registry.execute("patch.set_1on1")
    app.history.undo()
    dev42_after = patch.get_device(42)
    dev10_after = patch.get_device(10)
    assert dev42_after is not None
    assert dev42_after.label == "Spot 42"
    assert dev42_after.channel_count() == 8
    assert dev10_after is not None
    assert dev10_after.label == "Wash 10"
    assert dev10_after.uses_virtual_dimmer is True


# pylint: disable=too-many-locals
def test_fixture_exchange_clamping_warning() -> None:
    """Test detection of clamped cue parameters when exchanging fixture profiles."""
    from olc.devices.device import ChannelType, FixtureType
    from olc.devices.fixture import (
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
    )
    from olc.show.cue import Cue
    from olc.show.patch import FixtureExchangeWarning
    from olc.show.step import Step

    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch
    patch.patch_empty()

    # Original moving head has Pan [-270°..270°], Tilt [-135°..135°]
    orig_mh_def = create_moving_head_definition()
    patch.patch_device(
        device_id=1,
        fixture_def=orig_mh_def,
        universe=1,
        address=1,
        label="Main Spot",
    )

    # Cue 1.0 has Pan = 250.0°, Tilt = 45.0°, Zoom = 20.0°
    cue1 = Cue(1, 1.0, channels={1: 255})
    cue1.set_device_parameter(1, "pan", 250.0)
    cue1.set_device_parameter(1, "tilt", 45.0)
    cue1.set_device_parameter(1, "zoom", 20.0)
    step1 = Step(1, cue=cue1)
    app.lightshow.main_playback.insert_step(1, step1)

    # Compact moving head profile with Pan [-180°..180°] and Zoom [15°..25°]
    compact_mode = DmxModeDefinition(
        name="Compact 4ch",
        channel_defs=[
            ChannelDefinition(
                ChannelType.PAN,
                offset=0,
                physical_min=-180.0,
                physical_max=180.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.TILT,
                offset=1,
                physical_min=-135.0,
                physical_max=135.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.ZOOM,
                offset=2,
                physical_min=15.0,
                physical_max=25.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.INTENSITY,
                offset=3,
                physical_min=0.0,
                physical_max=1.0,
            ),
        ],
    )
    compact_fdef = FixtureDefinition(
        manufacturer="Generic",
        model="Compact Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[compact_mode],
    )

    # 1. Preview check
    warnings = patch.check_clamped_cue_parameters(1, compact_fdef, "Compact 4ch")
    assert len(warnings) == 1
    w = warnings[0]
    assert isinstance(w, FixtureExchangeWarning)
    assert w.device_id == 1
    assert w.cue_number == 1.0
    assert w.parameter == "pan"
    assert w.original_value == pytest.approx(250.0)
    assert w.clamped_value == pytest.approx(180.0)
    assert w.physical_min == pytest.approx(-180.0)
    assert w.physical_max == pytest.approx(180.0)
    assert "clamped to 180" in w.format_message()

    # 2. Exchange fixture and event emission
    received_events: list[tuple[object, list[FixtureExchangeWarning]]] = []
    app.subscribe(
        "patch.fixture_exchanged",
        lambda dev, warns: received_events.append((dev, warns)),
    )

    new_dev = patch.exchange_fixture(1, compact_fdef, force=True)
    assert len(patch.last_exchange_warnings) == 1
    assert len(received_events) == 1
    event_dev, event_warns = received_events[0]
    assert event_dev is new_dev
    assert len(event_warns) == 1

    # 3. Verify non-destructive cue preservation: cue still holds 250.0°
    assert cue1.device_values[1]["pan"] == pytest.approx(250.0)

    # 4. Applying to new device clamps to 180.0°
    new_dev.apply_device_values(cue1.device_values[1])
    assert new_dev.pan_degrees == pytest.approx(180.0)


def test_exchange_fixture_preserves_3d_and_rigging_metadata() -> None:
    """Exchanging a fixture preserves 3D coordinates, gel, notes, and P/T options."""
    from olc.devices.channel import ChannelType, FixtureType
    from olc.devices.fixture import (
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
    )

    pm = PatchManager(universes=[1])

    def _make_spot(model: str) -> FixtureDefinition:
        mode = DmxModeDefinition(
            name="3ch",
            channel_defs=[
                ChannelDefinition(ChannelType.INTENSITY, offset=0),
                ChannelDefinition(
                    ChannelType.PAN, offset=1, physical_min=-270.0, physical_max=270.0
                ),
                ChannelDefinition(
                    ChannelType.TILT, offset=2, physical_min=-135.0, physical_max=135.0
                ),
            ],
        )
        return FixtureDefinition(
            manufacturer="Generic",
            model=model,
            fixture_type=FixtureType.MOVING_HEAD,
            dmx_modes=[mode],
        )

    old_fdef = _make_spot("OldSpot")
    new_fdef = _make_spot("NewSpot")

    dev = pm.patch_device(1, old_fdef, universe=1, address=1, label="Face 1")
    dev.position = (2.5, -3.0, 6.2)
    dev.focus_point = (0.5, 1.0, 1.6)
    dev.orientation = (15.0, -5.0, 0.0)
    dev.beam_angle = 32.0
    dev.gel = "L201"
    dev.gel_color = "#88bbff"
    dev.static_gobo = "breakup"
    dev.notes = "Pont 1 jardin"
    dev.group = "Faces"
    dev.set_pan_tilt_options(invert_pan=True, invert_tilt=False, swap_pan_tilt=True)

    exchanged = pm.exchange_fixture(1, new_fdef, force=True)
    assert exchanged.model == "NewSpot"
    assert exchanged.label == "Face 1"
    assert exchanged.position == pytest.approx((2.5, -3.0, 6.2))
    assert exchanged.focus_point == pytest.approx((0.5, 1.0, 1.6))
    assert exchanged.orientation == pytest.approx((15.0, -5.0, 0.0))
    assert exchanged.beam_angle == pytest.approx(32.0)
    assert exchanged.gel == "L201"
    assert exchanged.gel_color == "#88bbff"
    assert exchanged.static_gobo == "breakup"
    assert exchanged.notes == "Pont 1 jardin"
    assert exchanged.group == "Faces"
    assert exchanged.is_pan_inverted is True
    assert exchanged.is_tilt_inverted is False
    assert exchanged.swap_pan_tilt is True


def test_address_parameter_info_dimmer_8bit() -> None:
    """Test get_address_parameter_info for standard 8-bit dimmer."""
    pm = PatchManager(universes=[1])
    pm.patch_dimmer(channel=5, universe=1, address=10)

    info = pm.get_address_parameter_info(1, 10)
    assert info is not None
    assert info.device_id == 5
    assert info.is_simple_dimmer is True
    assert info.short_name == ""


def test_address_parameter_info_dimmer_16bit() -> None:
    """Test get_address_parameter_info for 16-bit dimmer."""
    pm = PatchManager(universes=[1])
    pm.patch_dimmer(channel=6, universe=1, address=20, fine=True)

    info_coarse = pm.get_address_parameter_info(1, 20)
    assert info_coarse is not None
    assert info_coarse.device_id == 6
    assert info_coarse.is_simple_dimmer is False
    assert info_coarse.short_name == "DIM"

    info_fine = pm.get_address_parameter_info(1, 21)
    assert info_fine is not None
    assert info_fine.device_id == 6
    assert info_fine.is_simple_dimmer is False
    assert info_fine.short_name == "DIM_F"


def test_address_parameter_info_rgb_led() -> None:
    """Test get_address_parameter_info for RGB LED fixture."""
    from olc.devices.builtin import create_rgb_definition

    pm = PatchManager(universes=[1])
    rgb_def = create_rgb_definition()
    pm.patch_device(device_id=10, fixture_def=rgb_def, universe=1, address=30)

    info_r = pm.get_address_parameter_info(1, 30)
    assert info_r is not None
    assert info_r.device_id == 10
    assert info_r.is_simple_dimmer is False
    assert info_r.short_name == "RED"
    assert info_r.param_color == (1.0, 0.4, 0.4)

    info_g = pm.get_address_parameter_info(1, 31)
    assert info_g is not None
    assert info_g.short_name == "GRN"
    assert info_g.param_color == (0.35, 1.0, 0.35)

    info_b = pm.get_address_parameter_info(1, 32)
    assert info_b is not None
    assert info_b.short_name == "BLU"
    assert info_b.param_color == (0.4, 0.7, 1.0)


def test_address_parameter_info_moving_head() -> None:
    """Test get_address_parameter_info for 16-bit moving head fixture."""
    pm = PatchManager(universes=[1])
    mh_def = create_moving_head_definition()
    pm.patch_device(
        device_id=20,
        fixture_def=mh_def,
        universe=1,
        address=50,
        mode_name="Standard 8ch",
    )

    expected = [
        (50, "PAN", (0.0, 0.82, 1.0)),
        (51, "P_F", (0.0, 0.82, 1.0)),
        (52, "TILT", (0.0, 0.82, 1.0)),
        (53, "T_F", (0.0, 0.82, 1.0)),
        (54, "DIM", (1.0, 0.6, 0.2)),
        (55, "DIM_F", (1.0, 0.6, 0.2)),
        (56, "SHUT", (1.0, 0.4, 0.8)),
        (57, "ZOOM", (1.0, 0.8, 0.1)),
    ]

    for addr, exp_short, exp_color in expected:
        info = pm.get_address_parameter_info(1, addr)
        assert info is not None, f"Address {addr} should have parameter info"
        assert info.device_id == 20
        assert info.short_name == exp_short
        assert info.param_color == exp_color


def test_address_parameter_info_unpatch_and_clear() -> None:
    """Test cache cleanup when unpatching or clearing patch."""
    from olc.devices.builtin import create_rgb_definition

    pm = PatchManager(universes=[1])
    rgb_def = create_rgb_definition()
    pm.patch_device(device_id=15, fixture_def=rgb_def, universe=1, address=40)
    assert pm.get_address_parameter_info(1, 40) is not None

    # Unpatch device
    pm.unpatch_device(15)
    assert pm.get_address_parameter_info(1, 40) is None
    assert pm.get_address_parameter_info(1, 41) is None
    assert pm.get_address_parameter_info(1, 42) is None

    # Patch and clear
    pm.patch_device(device_id=16, fixture_def=rgb_def, universe=1, address=40)
    assert pm.get_address_parameter_info(1, 40) is not None
    pm.patch_empty()
    assert pm.get_address_parameter_info(1, 40) is None


def test_address_parameter_info_collision_overwrite() -> None:
    """Test cache updates when overwriting an address with force=True."""
    from olc.devices.builtin import create_rgb_definition

    pm = PatchManager(universes=[1])
    rgb_def = create_rgb_definition()
    pm.patch_device(device_id=30, fixture_def=rgb_def, universe=1, address=1)
    info_30 = pm.get_address_parameter_info(1, 1)
    assert info_30 is not None
    assert info_30.device_id == 30
    assert info_30.short_name == "RED"

    # Overwrite address 1 with a dimmer
    pm.patch_dimmer(channel=99, universe=1, address=1, force=True)
    info = pm.get_address_parameter_info(1, 1)
    assert info is not None
    assert info.device_id == 99
    assert info.is_simple_dimmer is True


def test_action_patch_set_device_curve() -> None:
    """Test PatchSetDeviceCurveAction execute, undo, and redo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch
    patch.patch_empty()
    patch.patch_dimmer(channel=1, universe=1, address=1, curve=0)
    dev = patch.get_device(1)
    assert dev is not None
    assert dev.curve_id == 0
    assert patch.get_output_info(1, 1) == (1, 0)

    # Execute action to change curve to 2
    app.action_registry.execute("patch.set_device_curve", 1, 2)
    assert dev.curve_id == 2
    assert patch.get_output_info(1, 1) == (1, 2)

    # Undo action
    app.history.undo()
    assert dev.curve_id == 0
    assert patch.get_output_info(1, 1) == (1, 0)

    # Redo action
    app.history.redo()
    assert dev.curve_id == 2
    assert patch.get_output_info(1, 1) == (1, 2)

    # Test error when device does not exist
    with pytest.raises(ValueError, match="Device 999 is not patched"):
        app.action_registry.execute("patch.set_device_curve", 999, 1)


def test_multi_address_dimmer_remains_simple_dimmer() -> None:
    """Multi-address 8-bit dimmers must keep is_simple_dimmer=True after re-register."""
    from olc.devices.builtin import create_dimmer_definition
    from olc.devices.device import LightingDevice

    pm = PatchManager(universes=[1])
    pm.add_output(channel=5, output=10, univ=1)
    pm.add_output(channel=5, output=11, univ=1)

    dev = pm.get_device(5)
    assert dev is not None
    assert len(dev.channels) == 1
    assert len(dev.parts) == 1
    assert (dev.parts[0].universe, dev.parts[0].address) == (1, 11)

    # Simulate save/reload via restore_device -> _register_device_in_grid
    restored_pm = PatchManager(universes=[1])
    restored_pm.restore_device(LightingDevice.from_dict(dev.to_dict()))
    for addr in (10, 11):
        info = restored_pm.get_address_parameter_info(1, addr)
        assert info is not None
        assert info.device_id == 5
        assert info.is_simple_dimmer is True
        assert info.short_name == ""

    # 16-bit dimmer must still display DIM / DIM F (is_simple_dimmer=False)
    dim16_def = create_dimmer_definition(fine=True)
    pm.patch_device(device_id=6, fixture_def=dim16_def, universe=1, address=20)
    info_coarse = pm.get_address_parameter_info(1, 20)
    info_fine = pm.get_address_parameter_info(1, 21)
    assert info_coarse is not None and info_coarse.is_simple_dimmer is False
    assert info_coarse.short_name == "DIM"
    assert info_fine is not None and info_fine.is_simple_dimmer is False
    assert info_fine.short_name == "DIM_F"


def test_action_patch_set_device_gel() -> None:
    """Test PatchSetDeviceGelAction resolve, custom color, clear, undo/redo, sync."""
    from olc.devices.color_pick.gels import resolve_gel_hex

    settings = MagicMock()
    app = CoreApplication(settings)
    patch = app.lightshow.patch
    patch.patch_empty()
    patch.patch_dimmer(channel=1, universe=1, address=1, curve=0)
    dev = patch.get_device(1)
    assert dev is not None
    assert dev.gel == ""
    assert dev.gel_color == ""

    changed_events = 0
    published = 0

    def _on_changed(*_args: object) -> None:
        nonlocal changed_events
        changed_events += 1

    app.subscribe("patch.changed", _on_changed)
    app.publish_patch = lambda: nonlocal_inc()  # type: ignore[method-assign]

    def nonlocal_inc() -> None:
        nonlocal published
        published += 1

    # 1. Lee code without explicit hex -> auto-resolved
    app.action_registry.execute("patch.set_device_gel", 1, "L201")
    expected_l201 = resolve_gel_hex("L201")
    assert expected_l201.startswith("#")
    assert dev.gel == "L201"
    assert dev.gel_color == expected_l201
    assert changed_events == 1
    assert published == 1

    # 2. Custom hex override
    app.action_registry.execute("patch.set_device_gel", 1, "CustomAmber", "#ffaa22")
    assert dev.gel == "CustomAmber"
    assert dev.gel_color == "#ffaa22"

    # Undo restores L201
    app.history.undo()
    assert dev.gel == "L201"
    assert dev.gel_color == expected_l201

    # Redo restores CustomAmber
    app.history.redo()
    assert dev.gel == "CustomAmber"
    assert dev.gel_color == "#ffaa22"

    # 3. Clear gel
    app.action_registry.execute("patch.set_device_gel", 1, "", "")
    assert dev.gel == ""
    assert dev.gel_color == ""

    # 4. Unknown device raises ValueError
    with pytest.raises(ValueError, match="Device 999 is not patched"):
        app.action_registry.execute("patch.set_device_gel", 999, "L201")


def test_patch_actions_immediately_publish_patch() -> None:
    """Unpatching, patching, renaming, and undo/redo immediately publish patch."""
    from olc.devices.builtin import create_dimmer_definition

    settings = MagicMock()
    app = CoreApplication(settings)
    app.lightshow.patch.patch_empty()

    mock_engine = MagicMock()
    app.engine = mock_engine

    dim_def = create_dimmer_definition()
    app.action_registry.execute(
        "patch.device", 1, dim_def, universe=1, address=1, label="Dim 1"
    )
    assert mock_engine.publish_patch.call_count == 1

    app.action_registry.execute("patch.set_device_label", 1, "Front 1")
    assert mock_engine.publish_patch.call_count == 2

    app.action_registry.execute("patch.unpatch_device", 1)
    assert mock_engine.publish_patch.call_count == 3

    app.history.undo()
    assert mock_engine.publish_patch.call_count == 4

    app.history.redo()
    assert mock_engine.publish_patch.call_count == 5


def test_plan_batch_patch_offset_and_universe_wrap() -> None:
    """plan_batch_patch follows console offset convention and wraps universes at 512."""
    from olc.actions.patch import plan_batch_patch

    # Contiguous (offset == footprint = 16)
    p1 = plan_batch_patch(10, 3, footprint=16, universe=1, start_address=1, offset=16)
    assert p1 == [(10, 1, 1, ""), (11, 1, 17, ""), (12, 1, 33, "")]

    # Console offset = 20 on 16-ch fixture -> 1, 21, 41 (+4 free channels between each)
    p2 = plan_batch_patch(
        10, 3, footprint=16, universe=1, start_address=1, offset=20, label="Wash"
    )
    assert p2 == [
        (10, 1, 1, "Wash 1"),
        (11, 1, 21, "Wash 2"),
        (12, 1, 41, "Wash 3"),
    ]

    # Universe wrap: 49-ch fixture, offset 50 from U1:451 -> U1:451, U2:1, U2:51
    p3 = plan_batch_patch(1, 3, footprint=49, universe=1, start_address=451, offset=50)
    assert p3 == [(1, 1, 451, ""), (2, 2, 1, ""), (3, 2, 51, "")]

    # Unpatched batch
    p4 = plan_batch_patch(
        5, 2, footprint=16, universe=0, start_address=0, offset=20, label="Spot"
    )
    assert p4 == [(5, 0, 0, "Spot 1"), (6, 0, 0, "Spot 2")]


def test_patch_devices_batch_action_atomic_undo_redo() -> None:
    """patch.devices_batch patches N fixtures atomically with one undo/redo."""
    from olc.devices.builtin import create_moving_head_definition

    settings = MagicMock()
    app = CoreApplication(settings)
    app.lightshow.patch.patch_empty()

    changed = 0
    app.subscribe("patch.changed", lambda: nonlocal_inc())

    def nonlocal_inc() -> None:
        nonlocal changed
        changed += 1

    mh_def = create_moving_head_definition()
    fp = mh_def.default_mode().footprint()
    offset = fp + 4

    app.action_registry.execute(
        "patch.devices_batch",
        start_device_id=10,
        quantity=4,
        fixture_def=mh_def,
        universe=1,
        address=1,
        offset=offset,
        label="Spot",
    )
    assert changed == 1
    for i in range(4):
        dev = app.lightshow.patch.get_device(10 + i)
        assert dev is not None
        assert dev.label == f"Spot {i + 1}"
        assert dev.universe == 1
        assert dev.address == 1 + i * offset

    # Single atomic undo removes all 4 devices
    app.history.undo()
    assert changed == 2
    for i in range(4):
        assert app.lightshow.patch.get_device(10 + i) is None

    # Redo restores all 4 devices at their offset addresses
    app.history.redo()
    assert changed == 3
    for i in range(4):
        dev = app.lightshow.patch.get_device(10 + i)
        assert dev is not None
        assert dev.address == 1 + i * offset


def test_history_manager_batch_atomic_undo_redo_and_sequential_dmx() -> None:
    """Verify HistoryManager.batch() groups multi-fixture edits into 1 Undo step."""
    from olc.gtk3.patch_channels import compute_sequential_dmx_addresses

    # Sequential DMX addressing with universe rollover > 512
    assert compute_sequential_dmx_addresses([1, 4, 10], 1, 1) == [
        (1, 1),
        (1, 2),
        (1, 6),
    ]
    assert compute_sequential_dmx_addresses([8, 8, 8], 1, 505) == [
        (1, 505),
        (2, 1),
        (2, 9),
    ]

    app = CoreApplication(MagicMock())
    app.lightshow.patch.patch_empty()
    app.lightshow.patch.patch_dimmer(1, 1, 1, label="A")
    app.lightshow.patch.patch_dimmer(2, 1, 2, label="B")
    app.lightshow.patch.patch_dimmer(3, 1, 3, label="C")

    # Batch rename 3 fixtures -> single Undo entry!
    with app.history.batch("Rename 3 fixtures"):
        app.action_registry.execute("patch.set_device_label", 1, "Face 1")
        app.action_registry.execute("patch.set_device_label", 2, "Face 2")
        app.action_registry.execute("patch.set_device_label", 3, "Face 3")

    assert len(app.history.undo_stack) == 1
    assert app.lightshow.patch.devices[1].label == "Face 1"
    assert app.lightshow.patch.devices[3].label == "Face 3"

    # Single Undo reverts all 3
    app.history.undo()
    assert app.lightshow.patch.devices[1].label == "A"
    assert app.lightshow.patch.devices[2].label == "B"
    assert app.lightshow.patch.devices[3].label == "C"

    # Single Redo reapplies all 3
    app.history.redo()
    assert app.lightshow.patch.devices[1].label == "Face 1"
    assert app.lightshow.patch.devices[2].label == "Face 2"
    assert app.lightshow.patch.devices[3].label == "Face 3"
