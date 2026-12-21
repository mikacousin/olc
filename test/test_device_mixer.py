"""Tests for layered non-destructive DeviceParameterMixer and effect composition."""

from __future__ import annotations

import typing
from types import SimpleNamespace

import pytest

from olc.core.device_mixer import DeviceParameterMixer
from olc.core.effects_engine import EffectsEngine
from olc.devices.channel import ChannelType
from olc.show.effect import (
    EffectDefinition,
    EffectLayer,
    EffectManager,
    EffectMode,
    WaveformType,
)
from olc.show.sequence_threads import _interpolate_device_states


class _FakeDev:
    def __init__(self, fid: int, zoom: float = 20.0) -> None:
        self.fixture_id = fid
        self.pan_degrees = 0.0
        self.tilt_degrees = 0.0
        self.zoom_degrees = zoom
        self.focus_meters = 5.0
        self.strobe_hz = 0.0
        self.color_temp_kelvin = 3200.0
        self.has_color_capability = True
        self._rgb = (1.0, 1.0, 1.0)
        self.writes: list[tuple[str, object]] = []

    def get_channel(self, ctype: ChannelType) -> object | None:
        if ctype in (
            ChannelType.PAN,
            ChannelType.TILT,
            ChannelType.ZOOM,
            ChannelType.FOCUS,
        ):
            return object()
        return None

    def get_preview_rgb(self) -> tuple[float, float, float]:
        return self._rgb

    def set_pan_degrees(self, val: float) -> None:
        self.pan_degrees = float(val)
        self.writes.append(("pan", self.pan_degrees))

    def set_tilt_degrees(self, val: float) -> None:
        self.tilt_degrees = float(val)
        self.writes.append(("tilt", self.tilt_degrees))

    def set_zoom_degrees(self, val: float) -> None:
        self.zoom_degrees = float(val)
        self.writes.append(("zoom", self.zoom_degrees))

    def set_color_srgb(self, r: float, g: float, b: float) -> None:
        self._rgb = (float(r), float(g), float(b))
        self.writes.append(("color", self._rgb))

    def apply_device_parameter(self, param: str, val: object) -> None:
        if param == "zoom":
            self.set_zoom_degrees(float(typing.cast("float", val)))
        elif param == "focus":
            self.focus_meters = float(typing.cast("float", val))
            self.writes.append(("focus", self.focus_meters))


def test_device_mixer_layer_priority_and_restoration() -> None:
    """Verify sequence < faders < user < sneak < park and clean restoration."""
    dev = _FakeDev(1, zoom=20.0)
    patch = SimpleNamespace(
        devices={1: dev}, get_device=lambda ch: dev if ch == 1 else None
    )
    mixer = DeviceParameterMixer()

    mixer.set_layer_param("sequence", 1, "zoom", 25.0)
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(25.0)

    mixer.set_layer_param("faders", 1, "zoom", 30.0)
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(30.0)

    mixer.set_layer_param("user", 1, "zoom", 35.0)
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(35.0)

    mixer.set_layer_param("sneak", 1, "zoom", 28.0)
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(28.0)

    mixer.set_layer_param("park", 1, "zoom", 45.0)
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(45.0)

    # Clear park -> back to sneak (28.0)
    mixer.clear_layer("park", channels=[1])
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(28.0)

    # Clear sneak & user -> back to faders (30.0)
    mixer.clear_layer("sneak", channels=[1])
    mixer.clear_layer("user", channels=[1])
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(30.0)

    # Clear faders -> back to sequence (25.0)
    mixer.clear_layer("faders", channels=[1])
    mixer.compose_and_apply(patch)
    assert dev.zoom_degrees == pytest.approx(25.0)


def test_device_mixer_dirty_tracking_skips_unchanged_devices() -> None:
    """Devices that are not dirty and have no active effects are not rewritten."""
    dev = _FakeDev(1, zoom=20.0)
    patch = SimpleNamespace(
        devices={1: dev}, get_device=lambda ch: dev if ch == 1 else None
    )
    mixer = DeviceParameterMixer()

    mixer.set_layer_param("sequence", 1, "zoom", 22.0)
    changed, _ = mixer.compose_and_apply(patch)
    assert changed == {1}
    assert len(dev.writes) == 1

    # Second pass without changes should do zero writes
    dev.writes.clear()
    changed2, _ = mixer.compose_and_apply(patch)
    assert changed2 == set()
    assert dev.writes == []


def test_device_mixer_atomic_composition_with_fade_and_two_relative_effects() -> None:
    """Sequence fade + 2 relative effects compose without unmodulated frames."""
    dev = _FakeDev(1, zoom=20.0)
    patch = SimpleNamespace(
        devices={1: dev}, get_device=lambda ch: dev if ch == 1 else None
    )
    effects = EffectManager()
    effects.add(
        EffectDefinition(
            number=1.0,
            cycle_time=4.0,
            layers=[
                EffectLayer(
                    parameter="zoom",
                    waveform=WaveformType.SINE,
                    mode=EffectMode.RELATIVE,
                    size=10.0,
                )
            ],
        )
    )
    effects.add(
        EffectDefinition(
            number=2.0,
            cycle_time=4.0,
            layers=[
                EffectLayer(
                    parameter="focus",
                    waveform=WaveformType.SINE,
                    mode=EffectMode.RELATIVE,
                    size=2.0,
                )
            ],
        )
    )
    show = SimpleNamespace(effects=effects, patch=patch)
    mixer = DeviceParameterMixer()
    app = SimpleNamespace(device_mixer=mixer, backend=None, lightshow=show)
    eng = EffectsEngine(
        app=typing.cast("typing.Any", app),
        lightshow=typing.cast("typing.Any", show),
    )

    mixer.set_layer_param("sequence", 1, "zoom", 20.0)
    eng.start_effect(1.0, [1], now=0.0)
    eng.start_effect(2.0, [1], now=0.0)

    # At t=1.0 (quarter cycle, sine=+1.0): zoom = 20 + 10 = 30, focus = 5 + 2 = 7
    eng.tick(now=1.0)
    assert dev.zoom_degrees == pytest.approx(30.0)
    assert dev.focus_meters == pytest.approx(7.0)
    dev.writes.clear()

    # Sequence fade moves zoom base 20 -> 40 at 50% (= 30) while effect 1.0 runs
    _interpolate_device_states(
        typing.cast("typing.Any", patch),
        {1: {"zoom": 20.0}},
        {1: {"zoom": 40.0}},
        0.5,
        effects_engine=eng,
        device_mixer=mixer,
        mixer_layer="sequence",
    )
    # _interpolate_device_states wrote only to mixer layer, NOT directly to dev
    assert dev.writes == []

    # Compose atomically at t=1.0 -> dev gets 30 + 10 = 40 directly, never 30!
    mixer.compose_and_apply(patch, effects_engine=eng, now=1.0)
    assert dev.zoom_degrees == pytest.approx(40.0)
    assert ("zoom", 30.0) not in dev.writes

    # Base state for Record/Update must still be unmodulated 30.0
    assert mixer.get_base_value(1, "zoom", dev=dev) == pytest.approx(30.0)
    assert eng.get_base_device_value(1, "zoom") == pytest.approx(30.0)
    eng.stop_all()
