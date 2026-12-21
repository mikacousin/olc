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
"""Unit tests for TrackingEngine, cues tracking, and fixture exchange."""
# pylint: disable=too-few-public-methods, missing-class-docstring, missing-function-docstring

import typing

import numpy as np
import pytest

from olc.core.tracking import TrackingDisplayState, TrackingEngine
from olc.define import MAX_CHANNELS
from olc.devices.builtin import create_moving_head_definition, create_rgb_definition
from olc.show.cue import Cue
from olc.show.patch import PatchCollisionError, PatchManager
from olc.show.sequence import Sequence, ThreadGo
from olc.show.step import Step, get_parameter_family


def create_mock_sequence() -> Sequence:
    """Helper to create a Sequence with clean steps."""
    seq = Sequence(index=1, text="Test Sequence")
    seq.steps.clear()
    seq.last = 0
    return seq


def test_conventional_cue_only_vs_tracking() -> None:
    """Verify conventional channel tracking behavior in Cue-Only vs Tracking mode."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.channels = {1: 255, 2: 128}
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0)
    cue2.channels = {2: 200, 3: 50}
    seq.add_step(Step(sequence=1, cue=cue2))

    # In Cue-Only mode (tracking_mode=False) at Step 1 (Cue 2):
    state_cue_only = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=False
    )
    assert state_cue_only.channels[0] == 0  # Channel 1 dropped to 0
    assert state_cue_only.channels[1] == 200  # Channel 2 explicit 200
    assert state_cue_only.channels[2] == 50  # Channel 3 explicit 50

    # In Tracking mode (tracking_mode=True) at Step 1 (Cue 2):
    state_tracking = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=True
    )
    assert state_tracking.channels[0] == 255  # Channel 1 tracked from Cue 1
    assert state_tracking.channels[1] == 200  # Channel 2 updated to 200
    assert state_tracking.channels[2] == 50  # Channel 3 explicit 50


def test_conventional_continuous_float_channel_tracking() -> None:
    """Verify that conventional channels with sub-integer float values
    track accurately without quantization.
    """
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.channels = {1: 127.5, 2: 63.25}
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0)
    cue2.channels = {2: 204.8, 3: 12.3}
    seq.add_step(Step(sequence=1, cue=cue2))

    state_tracking = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=True
    )
    assert state_tracking.channels.dtype == np.float64
    assert state_tracking.channels[0] == pytest.approx(127.5)
    assert state_tracking.channels[1] == pytest.approx(204.8)
    assert state_tracking.channels[2] == pytest.approx(12.3)


def test_conventional_block_cue() -> None:
    """Verify that a Block Cue halts backward tracking of conventional channels."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.channels = {1: 255, 2: 180}
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0, is_block=True)
    cue2.channels = {2: 90}
    seq.add_step(Step(sequence=1, cue=cue2))

    # At Step 1, even in Tracking mode, Channel 1 must NOT track through Block Cue
    state = TrackingEngine.resolve_step_state(seq, step_index=1, tracking_mode=True)
    assert state.channels[0] == 0  # Blocked by Cue 2
    assert state.channels[1] == 90  # Defined in Cue 2


def test_device_ltp_always_tracked() -> None:
    """Verify that LTP parameters (Pan, Tilt, Color, Zoom) are always tracked."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "pan", 45.0)
    cue1.set_device_parameter(1, "tilt", -20.0)
    cue1.set_device_parameter(1, "color", "#FF0000")
    cue1.set_device_parameter(1, "zoom", 18.0)
    cue1.set_device_parameter(1, "intensity", 1.0)
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0)
    cue2.set_device_parameter(1, "tilt", 30.0)  # Move only tilt
    seq.add_step(Step(sequence=1, cue=cue2))

    # In Cue-Only mode: LTP parameters remain tracked, intensity drops to 0
    state_cue_only = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=False
    )
    dev1_co = state_cue_only.device_values[1]
    assert dev1_co["pan"] == 45.0  # LTP tracked
    assert dev1_co["tilt"] == 30.0  # Explicit move
    assert dev1_co["color"] == "#FF0000"  # LTP tracked
    assert dev1_co["zoom"] == 18.0  # LTP tracked
    assert dev1_co["intensity"] == 0.0  # Cue-only drops unassigned intensity to 0.0

    # In Tracking mode: LTP parameters remain tracked AND intensity is tracked
    state_tracking = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=True
    )
    dev1_tr = state_tracking.device_values[1]
    assert dev1_tr["pan"] == 45.0
    assert dev1_tr["tilt"] == 30.0
    assert dev1_tr["color"] == "#FF0000"
    assert dev1_tr["zoom"] == 18.0
    assert dev1_tr["intensity"] == 1.0  # Intensity tracked


def test_device_hard_zero_intensity() -> None:
    """Verify that an explicit 0% intensity (Hard Zero) stops intensity tracking."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "intensity", 0.8)
    cue1.set_device_parameter(1, "pan", 90.0)
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0)
    cue2.set_device_parameter(1, "intensity", 0.0)  # Hard zero
    seq.add_step(Step(sequence=1, cue=cue2))

    cue3 = Cue(1, 3.0)
    cue3.set_device_parameter(1, "pan", 120.0)  # Pan move, no intensity specified
    seq.add_step(Step(sequence=1, cue=cue3))

    state = TrackingEngine.resolve_step_state(seq, step_index=2, tracking_mode=True)
    dev1 = state.device_values[1]
    assert dev1["pan"] == 120.0
    assert dev1["intensity"] == 0.0  # Preserves Hard Zero from Cue 2


def test_device_block_cue_preserves_ltp() -> None:
    """Verify that Block Cues preserve tracked LTP values and mark them BLOCK."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "pan", 55.0)
    cue1.set_device_parameter(1, "tilt", 25.0)
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0, is_block=True)
    # dev 1 defines tilt only; pan is omitted
    cue2.set_device_parameter(1, "tilt", -10.0)
    seq.add_step(Step(sequence=1, cue=cue2))

    state = TrackingEngine.resolve_step_state(seq, step_index=1, tracking_mode=False)
    dev1 = state.device_values[1]
    assert dev1["tilt"] == -10.0
    assert dev1["pan"] == 55.0
    assert state.parameter_states[1]["pan"] == TrackingDisplayState.BLOCK


def test_patch_manager_exchange_fixture_preserves_cues() -> None:
    """Verify fixture exchange preserves cues and recalculates native DMX channels."""
    pm = PatchManager(universes=[1, 2])
    pm.patch_empty()
    mh_def = create_moving_head_definition()
    dev1 = pm.patch_device(
        device_id=1,
        fixture_def=mh_def,
        universe=1,
        address=1,
        label="Spot 1",
    )

    # Cue stores physical degree values
    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "pan", 135.0)  # 135° on [-270..270] -> norm 0.75
    cue1.set_device_parameter(1, "tilt", 45.0)  # 45° on [-135..135]  -> norm ~0.6667
    cue1.set_device_parameter(1, "intensity", 1.0)

    # Apply to device 1
    dev1.apply_device_values(cue1.device_values[1])
    assert dev1.intensity == 1.0
    assert pytest.approx(dev1.pan_degrees, abs=0.1) == 135.0
    assert pytest.approx(dev1.tilt_degrees, abs=0.1) == 45.0

    # Exchange fixture with RGB PAR (different footprint and parameters)
    rgb_def = create_rgb_definition()
    new_dev = pm.exchange_fixture(
        device_id=1,
        new_fixture_def=rgb_def,
        force=True,
    )

    assert pm.get_device(1) is new_dev
    assert new_dev.fixture_id == 1

    # Apply the same cue to the new fixture without any cue modification
    new_dev.apply_device_values(cue1.device_values[1])
    assert new_dev.intensity == 1.0


def test_patch_manager_exchange_collision_detection() -> None:
    """Verify collision handling during fixture exchange."""
    pm = PatchManager(universes=[1])
    pm.patch_empty()
    rgb_def = create_rgb_definition()  # Footprint 3

    # Patch dev 1 at 1..3, dev 2 at 4..6
    pm.patch_device(1, rgb_def, 1, 1)
    pm.patch_device(2, rgb_def, 1, 4)

    # Moving head footprint is 16 channels. Exchanging at 1 collides with dev 2 at 4
    mh_def = create_moving_head_definition()
    with pytest.raises(PatchCollisionError) as exc_info:
        pm.exchange_fixture(1, mh_def, force=False)
    assert exc_info.value.colliding_device_id == 2

    # With force=True, dev 2 is unpatched and exchange succeeds
    new_dev = pm.exchange_fixture(1, mh_def, force=True)
    assert pm.get_device(1) is new_dev
    assert pm.get_device(2) is None


def test_sequence_load_step_integration() -> None:
    """Verify Sequence.load_step resolves and applies state to patched devices."""

    class MockDmx:
        def __init__(self) -> None:
            self.levels = {
                "sequence": np.zeros(MAX_CHANNELS, dtype=np.uint8),
                "user": np.full(MAX_CHANNELS, -1, dtype=np.int32),
            }
            self.set_levels_called = False

        def set_levels(self) -> None:
            self.set_levels_called = True

    class MockBackend:
        def __init__(self) -> None:
            self.dmx = MockDmx()

    class MockApp:
        def __init__(self, backend: MockBackend) -> None:
            self.backend = backend

    class MockLightShow:
        def __init__(self, patch: PatchManager, backend: MockBackend) -> None:
            self.patch = patch
            self.app = MockApp(backend)

    pm = PatchManager(universes=[1])
    pm.patch_empty()
    mh_def = create_moving_head_definition()
    dev = pm.patch_device(1, mh_def, 1, 1)

    backend = MockBackend()
    lightshow: typing.Any = MockLightShow(pm, backend)
    seq = Sequence(index=1, text="Playback", lightshow=lightshow)
    seq.steps.clear()

    # Step 0: Base position
    cue0 = Cue(1, 1.0)
    cue0.channels = {10: 100}
    cue0.set_device_parameter(1, "pan", 45.0)
    cue0.set_device_parameter(1, "intensity", 0.5)
    seq.add_step(Step(sequence=1, cue=cue0))

    # Step 1: Pan moves, intensity omitted
    cue1 = Cue(1, 2.0)
    cue1.channels = {20: 200}
    cue1.set_device_parameter(1, "pan", 90.0)
    seq.add_step(Step(sequence=1, cue=cue1))

    # Load Step 1 in Cue-Only mode
    seq.tracking_mode = False
    seq.load_step(1)

    assert seq.backend.dmx.levels["sequence"][9] == 0  # Channel 10 dropped in Cue-Only
    assert seq.backend.dmx.levels["sequence"][19] == 200  # Channel 20 loaded
    assert pytest.approx(dev.pan_degrees, abs=0.5) == 90.0
    assert dev.intensity == 0.0  # Intensity dropped in Cue-Only

    # Load Step 1 in Tracking mode
    seq.tracking_mode = True
    seq.load_step(1)

    assert seq.backend.dmx.levels["sequence"][9] == 100  # Channel 10 tracked
    assert seq.backend.dmx.levels["sequence"][19] == 200  # Channel 20 loaded
    assert pytest.approx(dev.pan_degrees, abs=0.5) == 90.0
    assert dev.intensity == 0.5  # Intensity tracked


def test_mib_lookahead_prepositions_dark_device() -> None:
    """Verify Move In Black pre-positions LTP attributes while the fixture is dark."""
    seq = create_mock_sequence()

    # Step 0 (Cue 1): Fixture 1 lit at Pan 0, Tilt 0, Red
    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "intensity", 1.0)
    cue1.set_device_parameter(1, "pan", 0.0)
    cue1.set_device_parameter(1, "tilt", 0.0)
    cue1.set_device_parameter(1, "color", "#FF0000")
    seq.add_step(Step(sequence=1, cue=cue1))

    # Step 1 (Cue 2): Fixture 1 turns off (dark)
    cue2 = Cue(1, 2.0)
    cue2.set_device_parameter(1, "intensity", 0.0)
    seq.add_step(Step(sequence=1, cue=cue2))

    # Step 2 (Cue 3): Fixture 1 turns back on at Pan 90, Tilt -30, Blue
    cue3 = Cue(1, 3.0)
    cue3.set_device_parameter(1, "intensity", 0.8)
    cue3.set_device_parameter(1, "pan", 90.0)
    cue3.set_device_parameter(1, "tilt", -30.0)
    cue3.set_device_parameter(1, "color", "#0000FF")
    seq.add_step(Step(sequence=1, cue=cue3))

    # At Step 1 (Cue 2), MIB is enabled by default: LTP attributes are pre-positioned!
    state_mib = TrackingEngine.resolve_step_state(seq, step_index=1, tracking_mode=True)
    dev1 = state_mib.device_values[1]
    assert dev1["intensity"] == 0.0
    assert dev1["pan"] == 90.0
    assert dev1["tilt"] == -30.0
    assert dev1["color"] == "#0000FF"
    assert state_mib.mib_parameters[1] == {"pan", "tilt", "color"}

    # When MIB is disabled, Step 1 keeps the old tracked position from Cue 1
    state_no_mib = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=True, mib_enabled=False
    )
    dev1_no_mib = state_no_mib.device_values[1]
    assert dev1_no_mib["intensity"] == 0.0
    assert dev1_no_mib["pan"] == 0.0
    assert dev1_no_mib["tilt"] == 0.0
    assert dev1_no_mib["color"] == "#FF0000"
    assert not state_no_mib.mib_parameters


def test_mib_spans_multiple_dark_steps_and_respects_block_cue() -> None:
    """Verify MIB holds across multiple dark steps and stops at Block Cue barriers."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "intensity", 1.0)
    cue1.set_device_parameter(1, "pan", 10.0)
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0)
    cue2.set_device_parameter(1, "intensity", 0.0)
    seq.add_step(Step(sequence=1, cue=cue2))

    cue3 = Cue(1, 3.0)
    cue3.set_device_parameter(1, "intensity", 0.0)
    seq.add_step(Step(sequence=1, cue=cue3))

    cue4 = Cue(1, 4.0)
    cue4.set_device_parameter(1, "intensity", 1.0)
    cue4.set_device_parameter(1, "pan", 120.0)
    seq.add_step(Step(sequence=1, cue=cue4))

    # Both dark steps (index 1 and index 2) pre-position to 120.0
    state2 = TrackingEngine.resolve_step_state(seq, step_index=1, tracking_mode=True)
    state3 = TrackingEngine.resolve_step_state(seq, step_index=2, tracking_mode=True)
    assert state2.device_values[1]["pan"] == 120.0
    assert state3.device_values[1]["pan"] == 120.0
    assert "pan" in state2.mib_parameters[1]
    assert "pan" in state3.mib_parameters[1]

    # Even if Cue 4 is a Block Cue, Auto-Mark / MIB still pre-positions dark fixtures
    # (Block stops tracking edits, not Move-in-Black, matching ETC Eos / GrandMA)
    cue4.is_block = True
    state2_blocked = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=True
    )
    assert state2_blocked.device_values[1]["pan"] == 120.0
    assert "pan" in state2_blocked.mib_parameters[1]


def test_mib_temporal_model_2_post_extinction_fade() -> None:
    """Verify Model 2: fading-out fixture waits until t_dark before MIB fade."""

    class MockDmx:
        def __init__(self) -> None:
            self.levels = {
                "sequence": np.zeros(MAX_CHANNELS, dtype=np.uint8),
                "user": np.full(MAX_CHANNELS, -1, dtype=np.int32),
            }

        def set_levels(self) -> None:
            pass

    class MockBackend:
        def __init__(self) -> None:
            self.dmx = MockDmx()

    class MockApp:
        def __init__(self, backend: MockBackend) -> None:
            self.backend = backend

    class MockLightShow:
        def __init__(self, patch: PatchManager, backend: MockBackend) -> None:
            self.patch = patch
            self.app = MockApp(backend)

    pm = PatchManager(universes=[1])
    pm.patch_empty()
    mh_def = create_moving_head_definition()
    dev = pm.patch_device(1, mh_def, 1, 1)

    backend = MockBackend()
    lightshow: typing.Any = MockLightShow(pm, backend)
    seq = Sequence(index=1, text="Playback", lightshow=lightshow)
    seq.tracking_mode = True
    seq.mib_enabled = True
    seq.mib_fade_time = 2.0
    seq.steps.clear()
    seq.last = 0

    # Step 0: Cue 0
    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))

    # Step 1 (Cue 1): Fixture 1 ON at 100%, Pan = 0.0°
    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "intensity", 1.0)
    cue1.set_device_parameter(1, "pan", 0.0)
    seq.add_step(Step(sequence=1, cue=cue1, time_in=1.0, time_out=1.0))

    # Step 2 (Cue 2): Fixture 1 fades out over time_out = 2.0s (t_dark = 2000ms)
    cue2 = Cue(1, 2.0)
    cue2.set_device_parameter(1, "intensity", 0.0)
    seq.add_step(Step(sequence=1, cue=cue2, time_in=2.0, time_out=2.0))

    # Step 3 (Cue 3): Fixture 1 turns back ON at 100% with Pan = 100.0°
    cue3 = Cue(1, 3.0)
    cue3.set_device_parameter(1, "intensity", 1.0)
    cue3.set_device_parameter(1, "pan", 100.0)
    seq.add_step(Step(sequence=1, cue=cue3, time_in=2.0, time_out=2.0))

    # Load Step 1 so Fixture 1 is lit at 100% and Pan = 0.0°
    seq.load_step(1)
    assert dev.intensity == pytest.approx(1.0)
    assert dev.pan_degrees == pytest.approx(0.0, abs=0.5)

    # Start Go transition from Step 1 -> Step 2
    # pylint: disable=protected-access
    thread_go = ThreadGo(False, seq)
    thread_go._capture_start_levels()

    # Total time must be extended to t_dark (2000ms) + mib_fade_time (2000ms) = 4000ms
    assert thread_go.total_time == pytest.approx(4000.0)

    step2 = seq.steps[2]

    # Phase 1 (t = 1000ms < t_dark): fading out (0.5), Pan MUST NOT MOVE (0.0°)
    thread_go._calculate_transitions_go(1000.0, step2)
    assert dev.intensity == pytest.approx(0.5, abs=0.02)
    assert dev.pan_degrees == pytest.approx(0.0, abs=0.5)

    # Exact end of Fade Out (t = 2000ms == t_dark): intensity = 0.0, Pan starts at 0.0°
    thread_go._calculate_transitions_go(2000.0, step2)
    assert dev.intensity == pytest.approx(0.0, abs=0.02)
    assert dev.pan_degrees == pytest.approx(0.0, abs=0.5)

    # Phase 2 (t = 3000ms, 50% through post-extinction MIB window): Pan is at 50.0°
    thread_go._calculate_transitions_go(3000.0, step2)
    assert dev.intensity == pytest.approx(0.0, abs=0.02)
    assert dev.pan_degrees == pytest.approx(50.0, abs=0.5)

    # End of Phase 2 (t = 4000ms, 100% through MIB window): Pan reaches 100.0° smoothly
    thread_go._calculate_transitions_go(4000.0, step2)
    assert dev.intensity == pytest.approx(0.0, abs=0.02)
    assert dev.pan_degrees == pytest.approx(100.0, abs=0.5)


def test_ifcb_family_classification_and_step_total_time() -> None:
    """Test IFCB parameter family mapping and Step effective/total timing."""
    assert get_parameter_family("intensity") == "intensity"
    assert get_parameter_family("Pan") == "position"
    assert get_parameter_family("tilt") == "position"
    assert get_parameter_family("color") == "color"
    assert get_parameter_family("cct") == "color"
    assert get_parameter_family("zoom") == "beam"
    assert get_parameter_family("focus") == "beam"
    assert get_parameter_family("gobo") == "beam"

    step = Step(
        sequence=1,
        time_in=2.0,
        time_out=3.0,
        delay_in=0.5,
        wait=1.0,
    )
    assert step.effective_time_position == pytest.approx(2.0)
    assert step.effective_delay_position == pytest.approx(0.5)
    assert step.has_explicit_family_timing("position") is False
    assert step.total_time == pytest.approx(4.0)  # wait(1.0) + time_out(3.0)

    step.set_time_position(6.0)
    step.set_delay_position(1.5)
    assert step.has_explicit_family_timing("position") is True
    assert step.get_attribute_timing("pan") == (pytest.approx(1.5), pytest.approx(6.0))
    assert step.get_attribute_timing("color") == (
        pytest.approx(0.5),
        pytest.approx(2.0),
    )
    # wait(1.0) + delay_position(1.5) + time_position(6.0) = 8.5s
    assert step.total_time == pytest.approx(8.5)


def test_ifcb_differentiated_interpolation_during_go() -> None:
    """Test independent interpolation of Intensity, Position, Color, and Beam."""
    patch = PatchManager()
    patch.patch_empty()
    dev = patch.patch_device(1, create_moving_head_definition(), 1, 1)

    class MockDMX:
        def __init__(self) -> None:
            self.levels = {
                "sequence": np.zeros(MAX_CHANNELS, dtype=np.uint8),
                "user": np.full(MAX_CHANNELS, -1, dtype=np.int16),
            }

        def set_levels(self) -> None:
            pass

    class MockBackend:
        def __init__(self) -> None:
            self.dmx = MockDMX()

    class MockApp:
        def __init__(self) -> None:
            self.backend = MockBackend()
            self.crossfade = None
            self.midi = None

    class MockLightShow:
        def __init__(self, p: PatchManager) -> None:
            self.patch = p
            self.app = MockApp()

    ls = MockLightShow(patch)
    seq = Sequence(index=1, text="IFCB Go", lightshow=typing.cast(typing.Any, ls))
    seq.tracking_mode = True
    seq.steps.clear()
    seq.last = 0

    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))

    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "intensity", 0.0)
    cue1.set_device_parameter(1, "pan", 0.0)
    cue1.set_device_parameter(1, "color", "#000000")
    cue1.set_device_parameter(1, "zoom", 10.0)
    seq.add_step(Step(sequence=1, cue=cue1, time_in=1.0, time_out=1.0))

    # Cue 2: In=2s, Pos=4s, Color=1s, Beam=8s
    cue2 = Cue(1, 2.0)
    cue2.set_device_parameter(1, "intensity", 1.0)
    cue2.set_device_parameter(1, "pan", 100.0)
    cue2.set_device_parameter(1, "color", "#ff0000")
    cue2.set_device_parameter(1, "zoom", 50.0)
    step2 = Step(
        sequence=1,
        cue=cue2,
        time_in=2.0,
        time_out=2.0,
        time_position=4.0,
        time_color=1.0,
        time_beam=8.0,
    )
    seq.add_step(step2)

    seq.load_step(1)
    # pylint: disable=protected-access
    thread_go = ThreadGo(False, seq)
    thread_go._capture_start_levels()
    assert thread_go.total_time == pytest.approx(8000.0)

    # At t = 1000ms (1.0s):
    # - Color (1s) is 100% (#ff0000 -> r=1.0)
    # - Intensity (2s) is 50% (0.5)
    # - Position (4s) is 25% (25.0°)
    # - Beam/Zoom (8s) is 12.5% (10 + 0.125 * 40 = 15.0°)
    thread_go._calculate_transitions_go(1000.0, step2)
    assert dev.color_srgb.r == pytest.approx(1.0, abs=0.02)
    assert dev.intensity == pytest.approx(0.5, abs=0.02)
    assert dev.pan_degrees == pytest.approx(25.0, abs=0.5)
    assert dev.zoom_degrees == pytest.approx(15.0, abs=0.5)


def test_ifcb_explicit_family_time_overrides_mib() -> None:
    """Explicit family timing on turn-on step excludes that family from MIB."""
    seq = create_mock_sequence()
    seq.tracking_mode = True
    seq.mib_enabled = True

    # Step 0: Cue 0
    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))

    # Step 1 (Cue 1): Fixture 1 dark (0%), Pan=0°, Color=#0000ff
    cue1 = Cue(1, 1.0)
    cue1.set_device_parameter(1, "intensity", 0.0)
    cue1.set_device_parameter(1, "pan", 0.0)
    cue1.set_device_parameter(1, "color", "#0000ff")
    seq.add_step(Step(sequence=1, cue=cue1))

    # Step 2 (Cue 2): Dark cue before Cue 3
    cue2 = Cue(1, 2.0)
    seq.add_step(Step(sequence=1, cue=cue2))

    # Step 3 (Cue 3): Fixture 1 turns ON at 100% with Pan=120° and Color=#ff0000,
    # with EXPLICIT time_position=6.0s (live move!) and inherited time_color=None
    cue3 = Cue(1, 3.0)
    cue3.set_device_parameter(1, "intensity", 1.0)
    cue3.set_device_parameter(1, "pan", 120.0)
    cue3.set_device_parameter(1, "color", "#ff0000")
    seq.add_step(
        Step(sequence=1, cue=cue3, time_in=2.0, time_out=2.0, time_position=6.0)
    )

    # Resolve Step 2:
    # - Color has inherited timing (None) -> pre-positioned in MIB (#ff0000)
    # - Position has explicit time_position=6.0 on Step 3 -> stays 0.0°
    res2 = TrackingEngine.resolve_step_state(seq, 2, tracking_mode=True)
    assert res2.device_values[1]["color"] == "#ff0000"
    assert res2.device_values[1]["pan"] == pytest.approx(0.0)
    assert res2.mib_parameters.get(1) == {"color"}


def test_sequence_get_next_channel_level_and_channels_tracking() -> None:
    """get_next_channel_level and Sequence.channels respect tracking and devices."""
    seq = create_mock_sequence()
    seq.steps.clear()
    seq.channels.clear()
    seq.last = 0

    # Step 0: Cue 0
    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))

    # Step 1 (Cue 1): Conventional Ch 1 at 200, Device 2 at intensity 0.5 (128)
    cue1 = Cue(1, 1.0, channels={1: 200})
    cue1.set_device_parameter(2, "intensity", 0.5)
    seq.add_step(Step(sequence=1, cue=cue1))

    # Step 2 (Cue 2): Ch 3 at 100 (Ch 1 and Dev 2 untouched -> tracked in Tracking mode)
    cue2 = Cue(1, 2.0, channels={3: 100})
    seq.insert_step(2, Step(sequence=1, cue=cue2))

    # Sentinel Step 3 (Cue 0)
    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))

    # Verify Sequence.channels contains conventional channels and device_values keys
    assert seq.channels == {1, 2, 3}
    seq.update_channels()
    assert seq.channels == {1, 2, 3}

    # At Step 1 (next step is Step 2):
    seq.position = 1

    # 1. Cue-Only mode (tracking_mode = False): Ch 1 and Dev 2 drop to 0 in Step 2
    seq.tracking_mode = False
    assert seq.get_next_channel_level(1, 200) == 0
    assert seq.get_next_channel_level(2, 128) == 0
    assert seq.get_next_channel_level(3, 0) == 100

    # 2. Tracking mode (tracking_mode = True): Ch 1 (200) and Dev 2 (128) track
    seq.tracking_mode = True
    assert seq.get_next_channel_level(1, 200) == 200
    assert seq.get_next_channel_level(2, 128) == 128
    assert seq.get_next_channel_level(3, 0) == 100


def test_int_block_stops_intensity_but_tracks_ltp_and_effects() -> None:
    """Verify $$IntBlock cuts intensity tracking while keeping LTP and effects."""
    seq = create_mock_sequence()
    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))

    cue1 = Cue(1, 1.0, channels={10: 0.8})
    cue1.set_device_parameter(1, "intensity", 0.9)
    cue1.set_device_parameter(1, "pan", 90.0)
    cue1.set_device_parameter(2, "intensity", 0.8)
    cue1.set_device_parameter(2, "pan", 45.0)
    cue1.effect_refs = {1: [{"effect": 1.0, "order_index": 0, "channels": [1]}]}
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0, is_int_block=True)
    cue2.set_device_parameter(1, "intensity", 0.5)
    seq.add_step(Step(sequence=1, cue=cue2))

    res = TrackingEngine.resolve_step_state(seq, 2, tracking_mode=True)
    assert res.channels[9] == pytest.approx(0.0)
    assert res.device_values[1]["intensity"] == pytest.approx(0.5)
    assert res.device_values[1]["pan"] == pytest.approx(90.0)
    assert res.device_values[2]["intensity"] == pytest.approx(0.0)
    assert res.device_values[2]["pan"] == pytest.approx(45.0)
    assert res.effect_refs[1][0]["effect"] == 1.0
    assert res.parameter_states[1]["intensity"] == TrackingDisplayState.BLOCK
    assert res.parameter_states[1]["pan"] == TrackingDisplayState.TRACKED_VALUE
    assert res.parameter_states[2]["intensity"] == TrackingDisplayState.INACTIVE
    assert res.parameter_states[2]["pan"] == TrackingDisplayState.TRACKED_VALUE


def test_is_assert_forces_ltp_reapplication() -> None:
    """Verify force_assert re-applies and clears live overrides when unchanged."""
    from unittest.mock import MagicMock

    from olc.core.live_state import LiveParameterState
    from olc.show.sequence_threads import _apply_resolved_device_values

    patch = PatchManager()
    patch.patch_device(1, create_moving_head_definition(), universe=1, address=1)
    dev = patch.get_device(1)
    assert dev is not None
    dev.set_pan_degrees(45.0)

    seq = create_mock_sequence()
    seq.add_step(Step(sequence=1, cue=Cue(0, 0.0)))
    cue1 = Cue(1, 1.0, is_assert=True)
    cue1.set_device_parameter(1, "pan", 45.0)
    seq.add_step(Step(sequence=1, cue=cue1))

    resolved = TrackingEngine.resolve_step_state(
        seq, 1, tracking_mode=True, patch=patch
    )
    app = MagicMock()
    app.live_state = LiveParameterState()
    app.live_state.mark_manual_params(1, ["pan"])

    # Without force_assert and clear_live_state=False, matching pan reports no change
    changed, _ = _apply_resolved_device_values(
        patch, resolved, app, clear_live_state=False, force_assert=False
    )
    assert 1 not in changed
    assert app.live_state.is_param_manual(1, "pan")

    # With force_assert=True, control is reclaimed and parameter_changed is emitted
    changed_assert, _ = _apply_resolved_device_values(
        patch, resolved, app, clear_live_state=False, force_assert=True
    )
    assert 1 in changed_assert
    assert not app.live_state.is_param_manual(1, "pan")
    app.emit.assert_any_call("device.parameters_changed", [1])


def test_mib_waits_for_dark_even_with_explicit_ifcb_family_times() -> None:
    """MIB parameters must wait for dark even if pos/col/beam times are explicit."""
    import typing
    from types import SimpleNamespace

    import numpy as np
    import pytest

    from olc.show.sequence_threads import ThreadGo

    patch = PatchManager()
    patch.patch_device(1, create_moving_head_definition(), universe=1, address=1)

    step = Step(
        sequence=1,
        cue=Cue(1, 107.0, {1: 0.0}),
        time_in=40.0,
        time_out=40.0,
        time_position=2.0,
        time_color=2.0,
        time_beam=2.0,
    )
    seq = create_mock_sequence()
    seq.lightshow = typing.cast("typing.Any", SimpleNamespace(patch=patch))
    seq.mib_enabled = True
    seq.mib_fade_time = 2.0

    resolved = SimpleNamespace(
        channels=np.zeros(10, dtype=np.float64),
        device_values={1: {"pan": 20.0, "color": "#22a0ff", "zoom": 21.0}},
        mib_parameters={1: {"pan", "color", "zoom", "gobo_select_2"}},
    )

    lc = ThreadGo.__new__(ThreadGo)
    lc.sequence = seq
    lc.override_time = None
    lc.wait = 0.0
    lc.old_channels_levels = np.array([0.2] + [0.0] * 9, dtype=np.float64)
    lc.old_device_states = {1: {"intensity": 0.2}}

    # While fixture is still fading out (t=1s and t=20s), all MIB factors are 0.0
    for elapsed_ms in (1000.0, 20000.0):
        _ltp, mib_f, _i_out, _i_in, _fam, _exp, per_dev = lc._compute_device_factors_go(
            elapsed_ms, step, resolved
        )
        assert mib_f[1] == pytest.approx(0.0)
        assert per_dev[(1, "pan")] == pytest.approx(0.0)
        assert per_dev[(1, "color")] == pytest.approx(0.0)
        assert per_dev[(1, "zoom")] == pytest.approx(0.0)
        assert per_dev[(1, "gobo_select_2")] == pytest.approx(0.0)

    # At t=41s (1s after reaching dark at 40s), 2s family mark fade is at 50%
    _ltp, mib_f, _i_out, _i_in, _fam, _exp, per_dev = lc._compute_device_factors_go(
        41000.0, step, resolved
    )
    assert mib_f[1] == pytest.approx(0.5)
    assert per_dev[(1, "pan")] == pytest.approx(0.5)
    assert per_dev[(1, "color")] == pytest.approx(0.5)
    assert per_dev[(1, "zoom")] == pytest.approx(0.5)

    # At t=42s, MIB completes
    _ltp, mib_f, _i_out, _i_in, _fam, _exp, per_dev = lc._compute_device_factors_go(
        42000.0, step, resolved
    )
    assert mib_f[1] == pytest.approx(1.0)
    assert per_dev[(1, "pan")] == pytest.approx(1.0)


def test_mib_on_block_cue_protects_zero_target_ltp_params() -> None:
    """Block Cue fading to dark must keep tracked LTP until dark before MIB to 0."""
    seq = create_mock_sequence()

    cue1 = Cue(1, 1.0, channels={1: 1.0})
    cue1.device_values[1] = {
        "intensity": 1.0,
        "gobo_select_2": 0.106,
        "yellow": 0.73,
        "magenta": 0.24,
        "pan": 10.0,
    }
    seq.add_step(Step(sequence=1, cue=cue1))

    cue2 = Cue(1, 2.0, channels={1: 0.0}, is_block=True)
    cue2.device_values[1] = {"intensity": 0.0}
    seq.add_step(Step(sequence=1, cue=cue2))

    cue3 = Cue(1, 3.0, channels={1: 1.0})
    cue3.device_values[1] = {
        "intensity": 1.0,
        "gobo_select_2": 0.0,
        "yellow": 0.0,
        "magenta": 0.0,
        "pan": 25.0,
    }
    seq.add_step(Step(sequence=1, cue=cue3))

    resolved = TrackingEngine.resolve_step_state(
        seq, step_index=1, tracking_mode=True, mib_enabled=True
    )
    assert {"gobo_select_2", "yellow", "magenta", "pan"}.issubset(
        resolved.mib_parameters.get(1, set())
    )


def test_multi_range_strobe_snaps_across_modes_and_fades_within_range() -> None:
    """Multi-range Shutter_Strobe snaps across modes and fades inside one range."""
    import pytest

    from olc.devices.channel import ChannelRange, ChannelType
    from olc.devices.device import FixtureType
    from olc.devices.fixture import (
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
    )
    from olc.show.sequence_threads import (
        _capture_device_states,
        _interpolate_device_states,
    )

    mode = DmxModeDefinition(
        name="MultiStrobe",
        channel_defs=[
            ChannelDefinition(ChannelType.INTENSITY, offset=0),
            ChannelDefinition(
                ChannelType.STROBE,
                offset=1,
                physical_min=0.0,
                physical_max=1.0,
                ranges=[
                    ChannelRange("Closed", ChannelType.STROBE, 0, 10),
                    ChannelRange("Open", ChannelType.STROBE, 11, 20),
                    ChannelRange("Strobe 1 to 25 Hz", ChannelType.STROBE, 21, 117),
                    ChannelRange("Open 2", ChannelType.STROBE, 118, 126),
                    ChannelRange("Pulse Open +", ChannelType.STROBE, 127, 180),
                    ChannelRange("Open 3", ChannelType.STROBE, 181, 191),
                    ChannelRange("Rnd +", ChannelType.STROBE, 192, 245),
                    ChannelRange("Open 4", ChannelType.STROBE, 246, 255),
                ],
            ),
        ],
    )
    fdef = FixtureDefinition(
        manufacturer="Test",
        model="MultiStrobe",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[mode],
    )
    patch = PatchManager()
    dev = patch.patch_device(1, fdef, universe=1, address=1)
    sch = dev.get_channel(ChannelType.STROBE)
    assert sch is not None

    # 1. Cross-range fade: Open 4 (DMX 255) -> Strobe (DMX 98)
    dev.apply_device_parameter("strobe", 1.0)
    assert sch.value == 255
    start_states = _capture_device_states(patch)
    target = {1: {"strobe": 98.0 / 255.0}}

    _interpolate_device_states(patch, start_states, target, factor=0.0)
    assert sch.value == 255

    _interpolate_device_states(patch, start_states, target, factor=0.1)
    assert sch.value == 98

    # 2. Same-range fade: Strobe (DMX 30) -> Strobe (DMX 100), both in [21-117]
    dev.apply_device_parameter("strobe", 30.0 / 255.0)
    assert sch.value == 30
    start_same = _capture_device_states(patch)
    target_same = {1: {"strobe": 100.0 / 255.0}}

    _interpolate_device_states(patch, start_same, target_same, factor=0.5)
    assert sch.value == pytest.approx(65, abs=1)
