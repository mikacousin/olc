"""Tests for Eos effect overrides, PSD '*' formatting, and multi-instance playback."""

from __future__ import annotations

import io
import math
import typing
from types import SimpleNamespace
from unittest.mock import MagicMock

import numpy as np
import pytest

from olc.core.effects_engine import EffectsEngine
from olc.devices.channel import ChannelType
from olc.files.ascii.eos_effects import parse_effect_data_value
from olc.files.ascii.parser import AsciiParser
from olc.files.ascii.writer import AsciiWriter
from olc.gtk3.sequence import SequenceTab, format_step_tooltip
from olc.show.cue import Cue
from olc.show.effect import (
    EffectDefinition,
    EffectLayer,
    EffectManager,
    EffectMode,
    WaveformType,
    effect_ref_has_override,
)
from olc.show.sequence import Sequence
from olc.show.sequence_threads import _sync_resolved_effects
from olc.show.step import Step


def test_effect_ref_has_override() -> None:
    """Detect non-default effect overrides accurately."""
    assert effect_ref_has_override(None) is False
    assert effect_ref_has_override({"stop": True}) is False
    assert (
        effect_ref_has_override({"effect": 1.0, "rate_scale": 1.0, "size_scale": 1.0})
        is False
    )
    assert effect_ref_has_override({"effect": 1.0, "rate_scale": 1.5}) is True
    assert effect_ref_has_override({"effect": 1.0, "size_scale": 0.5}) is True
    assert effect_ref_has_override({"effect": 1.0, "groups_override": 2}) is True
    assert effect_ref_has_override({"effect": 1.0, "blocks_override": 2}) is True
    assert effect_ref_has_override({"effect": 1.0, "wings_override": 2}) is True
    assert (
        effect_ref_has_override({"effect": 1.0, "direction_override": "reverse"})
        is True
    )
    assert effect_ref_has_override({"effect": 1.0, "delay": 1.25}) is True
    assert effect_ref_has_override({"effect": 1.0, "phase_offset_deg": 90.0}) is True
    assert effect_ref_has_override({"effect": 1.0, "axis_deg": 45.0}) is True


def test_effects_engine_delay_phase_axis_and_disjoint_instances() -> None:
    """Verify delay, phase_offset_deg, axis_deg_override, and coexisting instances."""
    eff_int = EffectDefinition(
        number=1.0,
        cycle_time=2.0,
        layers=[
            EffectLayer(
                parameter="intensity",
                waveform=WaveformType.PULSE,
                mode=EffectMode.ABSOLUTE,
                low_value=0.0,
                high_value=100.0,
                duty_cycle=0.5,
                softness=0.0,
            )
        ],
    )
    eff_pos = EffectDefinition(
        number=2.0,
        cycle_time=4.0,
        layers=[
            EffectLayer(
                parameter="pan",
                waveform=WaveformType.COSINE,
                mode=EffectMode.RELATIVE,
                size=10.0,
            ),
            EffectLayer(
                parameter="tilt",
                waveform=WaveformType.SINE,
                mode=EffectMode.RELATIVE,
                size=0.0,
            ),
        ],
    )
    effects = EffectManager()
    effects.add(eff_int)
    effects.add(eff_pos)

    class _FakeDev:
        def __init__(self, fid: int) -> None:
            self.fixture_id = fid
            self.pan_degrees = 0.0
            self.tilt_degrees = 0.0

        def get_channel(self, ctype: ChannelType) -> object | None:
            if ctype in (ChannelType.PAN, ChannelType.TILT):
                return object()
            return None

        def set_pan_degrees(self, val: float) -> None:
            self.pan_degrees = float(val)

        def set_tilt_degrees(self, val: float) -> None:
            self.tilt_degrees = float(val)

    dev2 = _FakeDev(2)
    patch = SimpleNamespace(
        devices={2: dev2},
        get_device=lambda ch: dev2 if ch == 2 else None,
    )
    show = SimpleNamespace(effects=effects, patch=patch)
    eng = EffectsEngine(lightshow=typing.cast("typing.Any", show))

    # 1. Delay + two disjoint instances of effect 1.0 with different rates
    eng.start_effect(1.0, [1], rate_scale=1.0, delay=1.0, now=10.0)
    eng.start_effect(1.0, [3], rate_scale=2.0, delay=0.0, now=10.0)
    assert len(eng.get_active_instances()) == 2

    base = np.zeros(10, dtype=np.float64)
    # At t=10.2, ch 1 is delayed so base[0] remains 0.0; ch 3 is active (1.0)
    mod_early = eng.apply_intensity_modulation(base, now=10.2)
    assert mod_early[0] == pytest.approx(0.0)
    assert mod_early[2] == pytest.approx(1.0)

    # At t=11.1, ch 1 delay has elapsed and starts modulating
    mod_late = eng.apply_intensity_modulation(base, now=11.1)
    assert mod_late[0] == pytest.approx(1.0)

    # 2. Axis rotation override (90 deg turns +pan into +tilt)
    eng.start_effect(2.0, [2], axis_deg_override=90.0, now=10.0)
    eng.tick(now=10.0)
    # At phase=0, cosine=1 -> d_pan=10, d_tilt=0 -> rotated 90 deg: pan=0, tilt=10
    assert math.isclose(dev2.pan_degrees, 0.0, abs_tol=1e-6)
    assert math.isclose(dev2.tilt_degrees, 10.0, abs_tol=1e-6)


def test_sync_cue_effects_groups_by_override_signature() -> None:
    """Channels sharing an effect with different overrides launch distinct instances."""
    eff = EffectDefinition(
        number=3.0,
        cycle_time=1.0,
        layers=[
            EffectLayer(
                parameter="intensity",
                waveform=WaveformType.SINE,
                mode=EffectMode.ABSOLUTE,
            )
        ],
    )
    effects = EffectManager()
    effects.add(eff)
    show = SimpleNamespace(effects=effects, patch=SimpleNamespace(devices={}))
    eng = EffectsEngine(lightshow=typing.cast("typing.Any", show))
    app = SimpleNamespace(effects_engine=eng, live_state=None)
    resolved = SimpleNamespace(
        effect_refs={
            1: [
                {"effect": 3.0, "order_index": 0, "rate_scale": 1.0, "size_scale": 1.0}
            ],
            2: [
                {"effect": 3.0, "order_index": 0, "rate_scale": 2.0, "size_scale": 0.5}
            ],
        }
    )

    _sync_resolved_effects(typing.cast("typing.Any", app), resolved)
    instances = eng.get_active_instances()
    assert len(instances) == 2
    by_ch = {tuple(inst.channels): inst for inst in instances}
    assert by_ch[(1,)].rate_scale == pytest.approx(1.0)
    assert by_ch[(2,)].rate_scale == pytest.approx(2.0)
    assert by_ch[(2,)].size_scale == pytest.approx(0.5)


def test_ascii_effect_data_parse_and_write_roundtrip() -> None:
    """Parse and export extended $$EffectData overrides in ASCII cues."""
    assert parse_effect_data_value("RATE", "150") == ("rate_scale", 1.5)
    assert parse_effect_data_value("SIZE", "50") == ("size_scale", 0.5)
    assert parse_effect_data_value("AXIS", "45") == ("axis_deg", 45.0)
    assert parse_effect_data_value("GROUPS", "3") == ("groups_override", 3)
    assert parse_effect_data_value("BLOCKS", "2") == ("blocks_override", 2)
    assert parse_effect_data_value("WINGS", "2") == ("wings_override", 2)
    assert parse_effect_data_value("OFFSET", "90") == ("phase_offset_deg", 90.0)
    assert parse_effect_data_value("DELAY", "1.5") == ("delay", 1.5)
    assert parse_effect_data_value("DIRECTION", "REVERSE") == (
        "direction_override",
        "reverse",
    )

    imported = MagicMock(data=SimpleNamespace(data={}), window=None)
    parser = AsciiParser(typing.cast("typing.Any", imported), 5.0)
    parser._raw_effects[3.0] = {"number": 3.0, "label": "FX3"}
    parser.data["sequences"] = {
        1: {
            "steps": {1: {"cue": 1.0}},
            "cues": {1.0: {}},
        }
    }
    store: dict[str, typing.Any] = {
        "chans": {3.0: [1, 2]},
        "data": {
            3.0: {
                "rate_scale": 1.5,
                "size_scale": 0.5,
                "axis_deg": 45.0,
                "groups_override": 2,
                "blocks_override": 2,
                "wings_override": 2,
                "phase_offset_deg": 90.0,
                "delay": 1.5,
                "direction_override": "reverse",
            }
        },
        "stop_states": {},
    }
    parser._cue_effects[(1, 1.0)] = store
    parser._resolve_effect_refs()

    refs = parser.data["sequences"][1]["cues"][1.0]["effect_refs"]
    assert refs[1][0]["rate_scale"] == pytest.approx(1.5)
    assert refs[1][0]["groups_override"] == 2
    assert refs[1][0]["delay"] == pytest.approx(1.5)
    assert refs[1][0]["direction_override"] == "reverse"

    buf = io.BytesIO()
    writer = AsciiWriter.__new__(AsciiWriter)
    writer.stream = buf
    writer._save_effect_refs(refs)
    text = buf.getvalue().decode("ascii")
    assert "$$EFFECTDATA 3 RATE 150" in text
    assert "$$EFFECTDATA 3 SIZE 50" in text
    assert "$$EFFECTDATA 3 AXIS 45" in text
    assert "$$EFFECTDATA 3 GROUPS 2" in text
    assert "$$EFFECTDATA 3 BLOCKS 2" in text
    assert "$$EFFECTDATA 3 WINGS 2" in text
    assert "$$EFFECTDATA 3 OFFSET 90" in text
    assert "$$EFFECTDATA 3 DELAY 1.5" in text
    assert "$$EFFECTDATA 3 DIRECTION REVERSE" in text


def test_psd_fx_status_asterisk_and_tooltip() -> None:
    """PSD FX column displays '*' for overridden effects and details in tooltip."""
    cue1 = Cue(
        sequence=1,
        number=1.0,
        effect_refs={
            1: [{"effect": 3.0, "rate_scale": 1.5, "size_scale": 0.5, "delay": 1.0}],
            2: [{"effect": 3.0, "rate_scale": 1.5, "size_scale": 0.5, "delay": 1.0}],
            3: [{"effect": 1.0, "rate_scale": 1.0, "size_scale": 1.0}],
        },
    )
    cue2 = Cue(sequence=1, number=2.0, effect_refs={})
    seq = Sequence(index=1)
    seq.tracking_mode = True
    seq.steps = [
        Step(sequence=1, cue=cue1),
        Step(sequence=1, cue=cue2),
    ]

    lbl1, col1 = SequenceTab._format_step_fx_status(seq, 0)
    assert lbl1 == "FX 1,3*"
    assert col1 == "#E59933"

    lbl2, col2 = SequenceTab._format_step_fx_status(seq, 1)
    assert lbl2 == "FX 1,3* (T)"
    assert col2 == "#33D9F2"

    tip = format_step_tooltip(seq.steps[0], "FX", lightshow=MagicMock())
    assert tip is not None
    assert "FX 1 (ch 3)" in tip
    assert "FX 3* (ch 1-2): Rate 150%, Size 50%, Delay 1s" in tip


def test_split_cue_timing_stops_effect_over_up_time() -> None:
    """StopEffect in a split-time cue (Up 25 / Down 5) fades out over Up time (25s)."""
    eff = EffectDefinition(
        number=7.0,
        cycle_time=5.0,
        layers=[
            EffectLayer(
                parameter="intensity",
                waveform=WaveformType.SINE,
                mode=EffectMode.RELATIVE,
                size=50.0,
            )
        ],
    )
    effects = EffectManager()
    effects.add(eff)
    show = SimpleNamespace(effects=effects, patch=SimpleNamespace(devices={}))
    eng = EffectsEngine(lightshow=typing.cast("typing.Any", show))
    eng.start_effect(7.0, [21, 22], now=0.0)

    step_stop = Step(
        sequence=1,
        cue=Cue(
            sequence=1,
            number=110.0,
            effect_refs={21: [{"stop": True}], 22: [{"stop": True}]},
        ),
        time_in=25.0,
        time_out=5.0,
    )
    fake_app = SimpleNamespace(effects_engine=eng, live_state=None)

    fade_s = float(step_stop.time_in)
    _sync_resolved_effects(
        typing.cast("typing.Any", fake_app),
        SimpleNamespace(effect_refs={}),
        fade_time=max(0.0, fade_s),
        fade_out_time=max(0.0, fade_s),
        channel_time=step_stop.channel_time,
        step=step_stop,
        clear_live_state=True,
    )

    instances = eng.get_active_instances()
    assert len(instances) == 1
    assert instances[0].fade_duration == pytest.approx(25.0)
    assert instances[0].remove_on_fade_end is True


def test_interpolate_device_states_preserves_active_zoom_effect() -> None:
    """Cue transitions must not overwrite device params modulated by active effects."""
    from olc.show.sequence_threads import _interpolate_device_states

    eff = EffectDefinition(
        number=5.0,
        cycle_time=4.0,
        layers=[
            EffectLayer(
                parameter="zoom",
                waveform=WaveformType.SINE,
                mode=EffectMode.RELATIVE,
                size=15.0,
            )
        ],
    )
    effects = EffectManager()
    effects.add(eff)

    class _FakeZoomDev:
        def __init__(self, fid: int, zoom: float) -> None:
            self.fixture_id = fid
            self.zoom_degrees = zoom
            self.zoom_writes: list[float] = []

        def get_channel(self, ctype: ChannelType) -> object | None:
            if ctype == ChannelType.ZOOM:
                return object()
            return None

        def set_zoom_degrees(self, val: float) -> None:
            self.zoom_degrees = float(val)
            self.zoom_writes.append(float(val))

        def apply_device_parameter(self, param: str, val: float) -> None:
            if param == "zoom":
                self.set_zoom_degrees(val)

    dev = _FakeZoomDev(1, 37.7)
    patch = SimpleNamespace(
        devices={1: dev},
        get_device=lambda ch: dev if ch == 1 else None,
    )
    show = SimpleNamespace(effects=effects, patch=patch)
    eng = EffectsEngine(lightshow=typing.cast("typing.Any", show))

    # Start zoom effect at quarter cycle (sine(0.25) = +1.0 -> zoom = 37.7 + 15 = 52.7)
    eng.start_effect(5.0, [1], now=0.0)
    eng.tick(now=1.0)
    assert dev.zoom_degrees == pytest.approx(52.7)
    dev.zoom_writes.clear()

    # 1. Static tracked zoom (start == target == 37.7) must NOT touch dev
    _interpolate_device_states(
        typing.cast("typing.Any", patch),
        {1: {"zoom": 37.7}},
        {1: {"zoom": 37.7}},
        0.5,
        effects_engine=eng,
    )
    assert dev.zoom_writes == []
    assert dev.zoom_degrees == pytest.approx(52.7)

    # 2. Moving zoom (20.0 -> 40.0 at 50% = 30.0) updates base in EffectsEngine
    #    without writing the unmodulated 30.0 to dev; next tick outputs 30.0 + 15.0
    _interpolate_device_states(
        typing.cast("typing.Any", patch),
        {1: {"zoom": 20.0}},
        {1: {"zoom": 40.0}},
        0.5,
        effects_engine=eng,
    )
    assert dev.zoom_writes == []
    eng.tick(now=1.0)
    assert dev.zoom_degrees == pytest.approx(45.0)


def test_concurrent_multi_category_effects_and_stop_mask_tracking() -> None:
    """Beam effect (5) tracks cleanly alongside Intensity effect (3) on same ch."""
    from olc.core.tracking import TrackingEngine

    eff3 = EffectDefinition(
        number=3.0,
        cycle_time=0.05,
        layers=[
            EffectLayer(
                parameter="intensity",
                waveform=WaveformType.PULSE,
                mode=EffectMode.ABSOLUTE,
            )
        ],
    )
    eff5 = EffectDefinition(
        number=5.0,
        cycle_time=5.0,
        layers=[
            EffectLayer(
                parameter="zoom",
                waveform=WaveformType.SINE,
                mode=EffectMode.RELATIVE,
                size=15.0,
            )
        ],
    )
    effects = EffectManager()
    effects.add(eff3)
    effects.add(eff5)

    cue116 = Cue(
        sequence=1,
        number=116.0,
        effect_refs={
            1: [
                {
                    "effect": 5.0,
                    "order_index": 0,
                    "channels": [1],
                    "size_scale": 2.01,
                    "rate_scale": 1.0,
                    "mask": 79,
                }
            ]
        },
    )
    cue117 = Cue(
        sequence=1,
        number=117.0,
        effect_refs={
            1: [
                {
                    "effect": 3.0,
                    "order_index": 0,
                    "channels": [1, 4],
                    "size_scale": 1.0,
                    "rate_scale": 1.0,
                    "mask": 1,
                }
            ],
            4: [
                {
                    "effect": 3.0,
                    "order_index": 1,
                    "channels": [1, 4],
                    "size_scale": 1.0,
                    "rate_scale": 1.0,
                    "mask": 1,
                }
            ],
        },
    )
    cue118 = Cue(
        sequence=1,
        number=118.0,
        effect_refs={1: [{"stop": True, "stop_mask": 1}]},
    )

    seq = Sequence(index=1)
    seq.tracking_mode = True
    seq.steps = [
        Step(sequence=1, cue=cue116),
        Step(sequence=1, cue=cue117),
        Step(sequence=1, cue=cue118),
    ]

    # Cue 117 resolves BOTH Effect 3 (intensity) and Effect 5 (beam, size_scale=2.01)
    res117 = TrackingEngine.resolve_step_state(seq, 1, tracking_mode=True)
    assert [s["effect"] for s in res117.effect_refs[1]] == [3.0, 5.0]
    assert res117.effect_refs[1][1]["size_scale"] == pytest.approx(2.01)

    lbl117, _ = SequenceTab._format_step_fx_status(seq, 1)
    assert lbl117 == "FX 3 / FX 5* (T)"

    # Syncing EffectsEngine runs both concurrently with size_scale=2.01 on Effect 5
    show = SimpleNamespace(effects=effects, patch=SimpleNamespace(devices={}))
    eng = EffectsEngine(lightshow=typing.cast("typing.Any", show))
    app = SimpleNamespace(effects_engine=eng, live_state=None)
    _sync_resolved_effects(typing.cast("typing.Any", app), res117)
    by_fx = {inst.effect_number: inst for inst in eng.get_active_instances()}
    assert set(by_fx) == {3.0, 5.0}
    assert by_fx[5.0].size_scale == pytest.approx(2.01)

    # Cue 118 stops ONLY intensity (stop_mask=1), keeping Beam Effect 5 running!
    res118 = TrackingEngine.resolve_step_state(seq, 2, tracking_mode=True)
    assert [s["effect"] for s in res118.effect_refs[1]] == [5.0]
    eng.stop_all()
