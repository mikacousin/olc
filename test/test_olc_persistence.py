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
"""Unit and integration tests for .olc show serialization and persistence."""

from __future__ import annotations

import json
import pathlib
from unittest.mock import MagicMock

import pytest

from olc.core.app import CoreApplication
from olc.devices.builtin import create_rgbw_definition
from olc.devices.color import CIExyY, EmitterProfile, FixtureColorProfile
from olc.devices.device import (
    ChannelRange,
    ChannelType,
    FixtureType,
    LightingDevice,
    MergeMode,
)
from olc.devices.fixture import (
    ChannelDefinition,
    DmxModeDefinition,
    FixtureDefinition,
)
from olc.files.parsed_data import Action, ParsedData
from olc.show.cue import Cue
from olc.show.curve import LimitCurve
from olc.show.sequence import Sequence
from olc.show.step import Step


def _create_custom_gdtf_fixture_def() -> FixtureDefinition:
    """Create a rich custom fixture definition simulating an imported GDTF profile."""
    color_profile = FixtureColorProfile(
        fixture_name="CustomCorp HyperSpot 500",
        emitters=[
            EmitterProfile(
                name="Red",
                cie=CIExyY(0.68, 0.31, 21.26),
                dominant_wavelength=625.0,
                diode_part="Osram-R",
                gdtf_attribute="ColorAdd_R",
            ),
            EmitterProfile(
                name="Green",
                cie=CIExyY(0.17, 0.70, 71.52),
                dominant_wavelength=525.0,
                diode_part="Osram-G",
                gdtf_attribute="ColorAdd_G",
            ),
            EmitterProfile(
                name="Blue",
                cie=CIExyY(0.14, 0.06, 7.22),
                dominant_wavelength=460.0,
                diode_part="Osram-B",
                gdtf_attribute="ColorAdd_B",
            ),
            EmitterProfile(
                name="White",
                cie=CIExyY(0.3127, 0.3290, 100.0),
                dominant_wavelength=0.0,
                diode_part="Osram-W",
                gdtf_attribute="ColorAdd_W",
            ),
        ],
        white_point=CIExyY(0.3127, 0.3290, 100.0),
        color_space_mode="Custom",
    )

    mode = DmxModeDefinition(
        name="Extended 24-bit",
        description="Full resolution mode with 24-bit Pan/Tilt",
        channel_defs=[
            ChannelDefinition(
                ChannelType.INTENSITY,
                offset=0,
                fine_offset=1,
                label="Dimmer",
                physical_min=0.0,
                physical_max=100.0,
                physical_unit="%",
            ),
            ChannelDefinition(
                ChannelType.PAN,
                offset=2,
                fine_offset=3,
                ultra_fine_offset=4,
                label="Pan",
                default_value=128,
                physical_min=-270.0,
                physical_max=270.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.TILT,
                offset=5,
                fine_offset=6,
                label="Tilt",
                default_value=128,
                physical_min=-135.0,
                physical_max=135.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.RED,
                offset=7,
                label="Red",
            ),
            ChannelDefinition(
                ChannelType.GREEN,
                offset=8,
                label="Green",
            ),
            ChannelDefinition(
                ChannelType.BLUE,
                offset=9,
                label="Blue",
            ),
            ChannelDefinition(
                ChannelType.WHITE,
                offset=10,
                label="White",
            ),
            ChannelDefinition(
                ChannelType.ZOOM,
                offset=11,
                label="Zoom",
                physical_min=5.0,
                physical_max=50.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.GOBO_WHEEL,
                offset=12,
                label="Gobo1",
                ranges=[
                    ChannelRange("Open", ChannelType.GOBO_WHEEL, 0, 15, snap_value=0),
                    ChannelRange(
                        "Stars", ChannelType.GOBO_WHEEL, 16, 47, snap_value=32
                    ),
                    ChannelRange("Dots", ChannelType.GOBO_WHEEL, 48, 79, snap_value=64),
                ],
            ),
        ],
    )

    return FixtureDefinition(
        manufacturer="CustomCorp",
        model="HyperSpot 500",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[mode],
        color_profile=color_profile,
        gdtf_id="CustomCorp@HyperSpot_500@v1.2",
        thumbnail=b"\x89PNG\r\n\x1a\ndummy",
        notes="Imported from GDTF archive",
    )


def test_color_profile_and_fixture_definition_roundtrip() -> None:
    """Test to_dict / from_dict round-trip for color profiles and fixture defs."""
    orig_def = _create_custom_gdtf_fixture_def()
    serialized = orig_def.to_dict()

    # Verify JSON serializability
    json_str = json.dumps(serialized)
    deserialized_data = json.loads(json_str)

    restored_def = FixtureDefinition.from_dict(deserialized_data)

    assert restored_def.manufacturer == "CustomCorp"
    assert restored_def.model == "HyperSpot 500"
    assert restored_def.fixture_type == FixtureType.MOVING_HEAD
    assert restored_def.gdtf_id == "CustomCorp@HyperSpot_500@v1.2"
    assert restored_def.thumbnail == b"\x89PNG\r\n\x1a\ndummy"
    assert restored_def.notes == "Imported from GDTF archive"

    # Check color profile
    assert restored_def.color_profile is not None
    assert restored_def.color_profile.fixture_name == "CustomCorp HyperSpot 500"
    assert restored_def.color_profile.color_space_mode == "Custom"
    assert restored_def.color_profile.emitter_count == 4
    red_em = restored_def.color_profile.get_emitter("Red")
    assert red_em is not None
    assert red_em.cie.x == pytest.approx(0.68)
    assert red_em.dominant_wavelength == pytest.approx(625.0)
    assert red_em.diode_part == "Osram-R"

    # Check DMX mode and channel definitions
    mode = restored_def.get_mode("Extended 24-bit")
    assert mode.description == "Full resolution mode with 24-bit Pan/Tilt"
    assert mode.footprint() == 13
    pan_def = mode.channel_defs[1]
    assert pan_def.channel_type == ChannelType.PAN
    assert pan_def.offset == 2
    assert pan_def.fine_offset == 3
    assert pan_def.ultra_fine_offset == 4
    assert pan_def.physical_min == pytest.approx(-270.0)
    assert pan_def.physical_max == pytest.approx(270.0)
    assert pan_def.physical_unit == "deg"
    assert pan_def.merge_mode == MergeMode.LTP

    gobo_def = mode.channel_defs[-1]
    assert len(gobo_def.ranges) == 3
    assert gobo_def.ranges[1].label == "Stars"
    assert gobo_def.ranges[1].snap_value == 32


def test_lighting_device_full_serialization_roundtrip() -> None:
    """Test LightingDevice.to_dict / from_dict preserves metadata and color profile."""
    fdef = _create_custom_gdtf_fixture_def()
    dev = fdef.instantiate(
        fixture_id=101,
        label="Lead Spot",
        universe=2,
        address=10,
        mode_name="Extended 24-bit",
        group="Front Truss",
    )
    dev.set_curve_id(3)
    dev.set_intensity(0.75)
    dev.set_pan_degrees(90.0)
    dev.set_tilt_degrees(-45.0)
    dev.set_zoom_degrees(25.0)
    dev.set_color_hex("#FF8000")
    dev.lock()

    dev_dict = dev.to_dict()
    restored = LightingDevice.from_dict(dev_dict)

    assert restored.fixture_id == 101
    assert restored.label == "Lead Spot"
    assert restored.fixture_type == FixtureType.MOVING_HEAD
    assert restored.manufacturer == "CustomCorp"
    assert restored.model == "HyperSpot 500"
    assert restored.mode_name == "Extended 24-bit"
    assert restored.gdtf_id == "CustomCorp@HyperSpot_500@v1.2"
    assert restored.group == "Front Truss"
    assert restored.locked is True
    assert restored.curve_id == 3
    assert restored.color_profile is not None
    assert restored.color_profile.emitter_count == 4
    assert restored.intensity == pytest.approx(0.75, abs=1e-3)
    assert restored.pan_degrees == pytest.approx(90.0, abs=0.05)
    assert restored.tilt_degrees == pytest.approx(-45.0, abs=0.05)
    assert restored.zoom_degrees == pytest.approx(25.0, abs=0.2)
    assert restored.color_srgb.to_hex() == "#FF8000"


def test_olc_save_and_open_autonomous_show_with_devices_and_gdtf(  # pylint: disable=too-many-locals, too-many-statements
    tmp_path: pathlib.Path,
) -> None:
    """Test saving and reopening an .olc show with custom GDTF fixtures and cues."""
    settings = MagicMock()
    app1 = CoreApplication(settings)
    show1 = app1.lightshow

    # 1. Configure custom curve 10
    show1.curves.curves[10] = LimitCurve(limit=200)
    show1.curves.curves[10].name = "Soft Limit"

    # 2. Patch a 16-bit dimmer, an RGBW LED PAR, and a custom GDTF Moving Head
    show1.patch.patch_empty()
    dim1 = show1.patch.patch_dimmer(
        channel=1, universe=1, address=1, curve=10, fine=True, label="Warm Front"
    )
    assert dim1.has_16bit_dimmer is True

    rgbw_def = create_rgbw_definition()
    led_dev = show1.patch.patch_device(
        device_id=50,
        fixture_def=rgbw_def,
        universe=1,
        address=20,
        label="Cyc LED 1",
    )
    led_dev.set_color_hex("#00FF88")
    led_dev.set_intensity(0.6)

    custom_fdef = _create_custom_gdtf_fixture_def()
    spot_dev = show1.patch.patch_device(
        device_id=101,
        fixture_def=custom_fdef,
        universe=2,
        address=1,
        mode_name="Extended 24-bit",
        label="HyperSpot 1",
    )
    spot_dev.set_position_degrees(120.0, -30.0)
    spot_dev.set_zoom_degrees(18.0)

    # 3. Configure Main Playback in Tracking Mode with device_values and Block Cue
    show1.main_playback.tracking_mode = True
    show1.main_playback.mib_enabled = False
    show1.main_playback.mib_fade_time = 3.5
    show1.main_playback.goback_time_mode = "cut"
    cue1 = Cue(0, 1.0, channels={1: 200}, text="Opening")
    cue1.device_values = {
        50: {"intensity": 0.6, "color": "#00FF88"},
        101: {
            "intensity": 1.0,
            "pan": 120.0,
            "tilt": -30.0,
            "zoom": 18.0,
            "gobo": "Stars",
        },
    }
    step1 = Step(
        1,
        cue=cue1,
        time_in=3.0,
        time_out=3.0,
        text="Opening Step",
        time_position=5.0,
        delay_position=0.5,
        time_color=1.5,
        time_beam=4.0,
    )
    show1.main_playback.insert_step(1, step1)

    cue2 = Cue(0, 2.0, channels={1: 100}, text="Blackout Barrier")
    cue2.is_block = True
    cue2.device_values = {101: {"intensity": 0.0}}
    step2 = Step(1, cue=cue2, time_in=2.0, time_out=2.0, text="Block Step")
    show1.main_playback.insert_step(2, step2)

    # 4. Add a secondary sequence with tracking_mode=True
    seq = Sequence(2, text="Effect Chase", lightshow=show1)
    seq.tracking_mode = True
    seq.mib_enabled = False
    seq.mib_fade_time = 1.5
    seq.goback_time_mode = "cue"
    del seq.steps[1:]
    ch_cue = Cue(2, 1.0, channels={1: 255}, text="Flash 1")
    ch_cue.device_values = {50: {"color": "#FF0000"}}
    seq.cues.add(ch_cue)
    seq.add_step(Step(2, cue=ch_cue, time_in=1.0, time_out=1.0))
    show1.sequences.append(seq)

    # 5. Save to .olc
    olc_path = str(tmp_path / "autonomous_show.olc")
    app1.action_registry.execute("show.save", olc_path)
    assert pathlib.Path(olc_path).exists()

    # 6. Open in a brand-new CoreApplication instance (no GDTF file on disk)
    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", olc_path)
    show2 = app2.lightshow

    # Verify custom GDTF fixture definition was restored into show2.fixture_library
    restored_fdef = show2.fixture_library.get("CustomCorp", "HyperSpot 500")
    assert restored_fdef is not None
    assert restored_fdef.gdtf_id == "CustomCorp@HyperSpot_500@v1.2"
    assert restored_fdef.color_profile is not None
    assert restored_fdef.color_profile.emitter_count == 4

    # Verify patched devices
    r_dim = show2.patch.get_device(1)
    assert r_dim is not None
    assert r_dim.label == "Warm Front"
    assert r_dim.has_16bit_dimmer is True
    assert r_dim.curve_id == 10
    assert show2.patch.is_patched(1) is True

    r_led = show2.patch.get_device(50)
    assert r_led is not None
    assert r_led.label == "Cyc LED 1"
    assert r_led.uses_virtual_dimmer is True
    assert r_led.color_srgb.to_hex() == "#00FF88"
    # Loaded shows start dark (live output must be driven by playback/faders/user)
    assert r_led.intensity == pytest.approx(0.0)

    r_spot = show2.patch.get_device(101)
    assert r_spot is not None
    assert r_spot.label == "HyperSpot 1"
    assert r_spot.manufacturer == "CustomCorp"
    assert r_spot.model == "HyperSpot 500"
    assert r_spot.mode_name == "Extended 24-bit"
    assert r_spot.has_24bit_dimmer is False
    assert r_spot.pan_degrees == pytest.approx(120.0, abs=0.05)
    assert r_spot.tilt_degrees == pytest.approx(-30.0, abs=0.05)
    assert r_spot.zoom_degrees == pytest.approx(18.0, abs=0.2)
    assert r_spot.color_profile is not None

    # Verify Main Playback tracking_mode, mib settings, IFCB times, and cues
    assert show2.main_playback.tracking_mode is True
    assert show2.main_playback.mib_enabled is False
    assert show2.main_playback.mib_fade_time == pytest.approx(3.5)
    assert show2.main_playback.goback_time_mode == "cut"
    r_step1 = show2.main_playback.steps[1]
    assert r_step1.time_position == pytest.approx(5.0)
    assert r_step1.delay_position == pytest.approx(0.5)
    assert r_step1.time_color == pytest.approx(1.5)
    assert r_step1.delay_color is None
    assert r_step1.time_beam == pytest.approx(4.0)
    assert r_step1.delay_beam is None
    r_cue1 = show2.get_cue(1.0, 1)
    assert r_cue1 is not None
    assert r_cue1.device_values[101]["pan"] == 120.0
    assert r_cue1.device_values[101]["gobo"] == "Stars"

    r_cue2 = show2.get_cue(2.0, 1)
    assert r_cue2 is not None
    assert r_cue2.is_block is True
    assert r_cue2.device_values[101]["intensity"] == 0.0

    # Verify secondary sequence tracking_mode, mib settings, and cue metadata
    r_seq = show2.get_sequence(2)
    assert r_seq is not None
    assert r_seq.tracking_mode is True
    assert r_seq.mib_enabled is False
    assert r_seq.mib_fade_time == pytest.approx(1.5)
    assert r_seq.goback_time_mode == "cue"


def test_show_import_olc_devices_and_undo_redo(tmp_path: pathlib.Path) -> None:
    """Test show.import with an .olc file containing custom devices and Undo/Redo."""
    settings = MagicMock()

    # Build source show to import from
    src_app = CoreApplication(settings)
    src_app.lightshow.patch.patch_empty()
    custom_fdef = _create_custom_gdtf_fixture_def()
    src_app.lightshow.patch.patch_device(
        device_id=101,
        fixture_def=custom_fdef,
        universe=2,
        address=1,
        label="Imported HyperSpot",
    )
    src_app.lightshow.main_playback.tracking_mode = True
    c1 = Cue(0, 1.0, channels={101: 255}, text="Imported Cue")
    c1.device_values = {101: {"pan": 45.0, "tilt": 15.0}}
    c1.is_block = True
    src_app.lightshow.main_playback.insert_step(
        1, Step(1, cue=c1, time_in=2.0, time_out=2.0)
    )

    import_path = str(tmp_path / "source_import.olc")
    src_app.action_registry.execute("show.save", import_path)

    # Target show with initial state
    dst_app = CoreApplication(settings)
    dst_app.lightshow.patch.patch_empty()
    dst_app.lightshow.patch.patch_dimmer(1, 1, 5, label="Initial Dimmer")
    dst_app.lightshow.main_playback.tracking_mode = False
    init_cue = Cue(0, 10.0, channels={1: 128}, text="Initial Cue")
    init_cue.device_values = {1: {"intensity": 0.5}}
    dst_app.lightshow.main_playback.insert_step(
        1, Step(1, cue=init_cue, time_in=1.0, time_out=1.0)
    )
    dst_app.lightshow.set_not_modified()

    # Execute import
    dst_app.action_registry.execute("show.import", import_path)

    assert dst_app.lightshow.patch.has_device(101) is True
    assert dst_app.lightshow.patch.has_device(1) is False
    assert (
        dst_app.lightshow.fixture_library.get_by_key("CustomCorp:HyperSpot 500")
        is not None
    )
    assert dst_app.lightshow.main_playback.tracking_mode is True
    imp_cue = dst_app.lightshow.get_cue(1.0, 1)
    assert imp_cue is not None
    assert imp_cue.is_block is True
    assert imp_cue.device_values[101]["pan"] == 45.0

    # Undo import
    dst_app.history.undo()

    assert dst_app.lightshow.patch.has_device(101) is False
    assert dst_app.lightshow.patch.has_device(1) is True
    assert dst_app.lightshow.patch.get_device(1).label == "Initial Dimmer"
    assert (
        dst_app.lightshow.fixture_library.get_by_key("CustomCorp:HyperSpot 500") is None
    )
    assert dst_app.lightshow.main_playback.tracking_mode is False
    restored_init_cue = dst_app.lightshow.get_cue(10.0, 1)
    assert restored_init_cue is not None
    assert restored_init_cue.device_values == {1: {"intensity": 0.5}}
    assert dst_app.lightshow.modified is False

    # Redo import
    dst_app.history.redo()

    assert dst_app.lightshow.patch.has_device(101) is True
    assert dst_app.lightshow.main_playback.tracking_mode is True
    assert dst_app.lightshow.modified is True


def test_merge_olc_updates_existing_step_timings() -> None:
    """Test that merging .olc updates standard and IFCB timings on existing steps."""
    settings = MagicMock()
    app = CoreApplication(settings)

    # Initial step with default timings (time_in=5.0, time_out=5.0, no IFCB overrides)
    c1 = Cue(0, 1.0, channels={1: 0.4}, text="Initial Label")
    step1 = Step(1, cue=c1, time_in=5.0, time_out=5.0, text="Old Step Label")
    app.lightshow.main_playback.insert_step(1, step1)

    # Parsed data payload simulating a merged .olc file with updated timings
    merged_payload = {
        "normalized_levels": True,
        "sequences": {
            1: {
                "label": "Main",
                "tracking_mode": True,
                "mib_enabled": True,
                "mib_fade_time": 2.5,
                "steps": {
                    "1": {
                        "cue": 1.0,
                        "label": "Updated Step Label",
                        "time_in": 2.5,
                        "time_out": 3.5,
                        "delay_in": 0.5,
                        "delay_out": 1.0,
                        "wait": 0.2,
                        "channel_time": {"1": {"delay": 0.3, "time": 1.8}},
                        "time_position": 1.2,
                        "delay_position": 0.4,
                        "time_color": 0.8,
                        "delay_color": None,
                        "time_beam": 2.2,
                        "delay_beam": 0.1,
                    }
                },
                "cues": {
                    1.0: {
                        "label": "Updated Cue Label",
                        "channels": {1: 0.8},
                        "device_values": {},
                        "is_block": True,
                    }
                },
            }
        },
    }

    parsed = ParsedData(app.lightshow)
    parsed.data = merged_payload
    parsed.import_main_playback(1, Action.MERGE)

    found, step_nb = app.lightshow.main_playback.get_step(1.0)
    assert found is True
    assert step_nb == 0
    step = app.lightshow.main_playback.steps[1]

    # Verify cue updates
    assert step.cue is not None
    assert step.cue.channels[1] == 0.8
    assert step.cue.text == "Updated Cue Label"
    assert step.cue.is_block is True

    # Verify step metadata and standard timings
    assert step.text == "Updated Step Label"
    assert step.time_in == pytest.approx(2.5)
    assert step.time_out == pytest.approx(3.5)
    assert step.delay_in == pytest.approx(0.5)
    assert step.delay_out == pytest.approx(1.0)
    assert step.wait == pytest.approx(0.2)
    assert step.channel_time[1].time == pytest.approx(1.8)
    assert step.channel_time[1].delay == pytest.approx(0.3)

    # Verify IFCB timings
    assert step.time_position == pytest.approx(1.2)
    assert step.delay_position == pytest.approx(0.4)
    assert step.time_color == pytest.approx(0.8)
    assert step.delay_color is None
    assert step.time_beam == pytest.approx(2.2)
    assert step.delay_beam == pytest.approx(0.1)


def test_olc_palettes_and_cue_palette_refs_roundtrip(
    tmp_path: pathlib.Path,
) -> None:
    """Verify Palettes, Presets, and Cue.palette_refs persist across .olc roundtrip."""
    from olc.show.palette import Palette, PaletteCategory

    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app1 = CoreApplication(settings)
    ls1 = app1.lightshow

    ls1.palettes.add(
        Palette(
            category=PaletteCategory.INTENSITY,
            number=1.0,
            text="Half",
            channels={1: 0.5},
        )
    )
    ls1.palettes.add(
        Palette(
            category=PaletteCategory.FOCUS,
            number=10.0,
            text="Center Stage",
            device_values={1: {"pan": 12.5, "tilt": -25.0}},
        )
    )
    ls1.palettes.add(
        Palette(
            category=PaletteCategory.COLOR,
            number=2.0,
            text="Lee 106",
            device_values={1: {"color": "#ff1100"}},
        )
    )
    ls1.palettes.add(
        Palette(
            category=PaletteCategory.BEAM,
            number=3.0,
            text="Frost",
            device_values={1: {"frost": 1.0}},
        )
    )
    ls1.palettes.add(
        Palette(
            category=PaletteCategory.PRESET,
            number=1.0,
            text="Chorus",
            channels={1: 0.5},
            device_values={1: {"color": "#ff1100", "pan": 12.5}},
            palette_refs={
                1: {
                    "intensity": ("intensity", 1.0),
                    "color": ("color", 2.0),
                    "pan": ("focus", 10.0),
                }
            },
        )
    )

    cue1 = Cue(
        sequence=1,
        number=1.5,
        channels={1: 0.5},
        text="Look 1.5",
        device_values={1: {"color": "#ff1100"}},
        palette_refs={1: {"color": ("color", 2.0)}},
    )
    ls1.main_playback.add_step(Step(1, cue=cue1, text="Look 1.5"))

    olc_file = str(tmp_path / "palettes_roundtrip.olc")
    app1.action_registry.execute("show.save", olc_file)

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", olc_file)

    ls2 = app2.lightshow
    assert len(ls2.palettes) == 5
    cp2 = ls2.palettes.get(PaletteCategory.COLOR, 2.0)
    assert cp2 is not None and cp2.text == "Lee 106"
    assert cp2.device_values == {1: {"color": "#ff1100"}}

    preset2 = ls2.palettes.get(PaletteCategory.PRESET, 1.0)
    assert preset2 is not None
    assert preset2.channels == {1: 0.5}
    assert preset2.palette_refs == {
        1: {
            "intensity": ("intensity", 1.0),
            "color": ("color", 2.0),
            "pan": ("focus", 10.0),
        }
    }

    restored_cue = ls2.main_playback.steps[1].cue
    assert restored_cue is not None
    assert restored_cue.palette_refs == {1: {"color": ("color", 2.0)}}


def test_olc_legacy_group_dict_and_fader_group_migration(
    tmp_path: pathlib.Path,
) -> None:
    """Legacy .olc files with dict Groups and FaderType.GROUP (13) migrate cleanly."""
    import gzip

    from olc.show.fader import FaderPreset, FaderType
    from olc.show.palette import PaletteCategory

    legacy_payload = {
        "application": "olc",
        "version": "0.8.5.beta",
        "normalized_levels": False,
        "patch": {},
        "sequences": {},
        "cues": {},
        "groups": {
            "1.0": {"label": "Front Legacy", "channels": {"2": 255, "1": 128}},
            "2.0": {"label": "Empty Legacy", "channels": {}},
        },
        "faders": {
            "0": {
                "page": 1,
                "number": 1,
                "type": 13,
                "contents": 1.0,
                "text": "Front Legacy",
            },
            "1": {
                "page": 1,
                "number": 2,
                "type": 13,
                "contents": 2.0,
                "text": "Empty Legacy",
            },
        },
    }
    legacy_path = tmp_path / "legacy_groups.olc"
    with gzip.open(str(legacy_path), "wb") as gz_file:
        gz_file.write(json.dumps(legacy_payload).encode("utf-8"))

    settings = MagicMock()
    app = CoreApplication(settings)
    app.action_registry.execute("show.open", str(legacy_path))
    ls = app.lightshow

    # Groups become ordered pure channel selections
    g1 = ls.groups.get(1.0)
    assert g1 is not None
    assert g1.channels == [2, 1]
    assert g1.text == "Front Legacy"
    g2 = ls.groups.get(2.0)
    assert g2 is not None
    assert g2.channels == []

    # Migrated Presets exist with normalized [0.0..1.0] levels
    p1 = ls.palettes.get(PaletteCategory.PRESET, 1.0)
    assert p1 is not None
    assert p1.text == "Front Legacy"
    assert p1.channels[2] == pytest.approx(1.0)
    assert p1.channels[1] == pytest.approx(128.0 / 255.0)
    p2 = ls.palettes.get(PaletteCategory.PRESET, 2.0)
    assert p2 is not None
    assert p2.channels == {}

    # Faders migrated to FaderType.PRESET bound to Preset instances
    assert ls.fader_bank.get_fader_type(1, 1) == FaderType.PRESET
    fader1 = ls.fader_bank.faders[1][1]
    assert isinstance(fader1, FaderPreset)
    assert fader1.contents is p1
    fader1.set_level(0.5)
    assert fader1.dmx[1] == pytest.approx(0.5)
    assert fader1.dmx[0] == pytest.approx(0.5 * (128.0 / 255.0))

    assert ls.fader_bank.get_fader_type(1, 2) == FaderType.PRESET
    assert ls.fader_bank.faders[1][2].contents is p2


def test_olc_persistence_fader_effect_both_mode_and_channels(
    tmp_path: pathlib.Path,
) -> None:
    """Round-trip persistence preserves FaderEffect control_mode='both' and channels."""
    from olc.show.fader import FaderEffect, FaderType

    settings = MagicMock()
    app = CoreApplication(settings)
    app.action_registry.execute(
        "effect.create", 1.0, "Sine Wave", template_id="sine_dimmer"
    )
    app.selected_channels = [3, 4, 5]
    app.action_registry.execute("fader.assign", 1, 1, FaderType.EFFECT, 1.0)
    app.action_registry.execute(
        "fader.configure_effect",
        1,
        1,
        control_mode="both",
        effect_channels=[3, 4, 5],
    )

    save_path = tmp_path / "fader_effect_both.olc"
    app.action_registry.execute("show.save", str(save_path))
    assert save_path.exists()

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    ls2 = app2.lightshow

    assert ls2.fader_bank.get_fader_type(1, 1) == FaderType.EFFECT
    fader = ls2.fader_bank.faders[1][1]
    assert isinstance(fader, FaderEffect)
    assert fader.contents is not None
    assert fader.contents.number == 1.0
    assert fader.control_mode == "both"
    assert fader.effect_channels == [3, 4, 5]


def test_olc_persistence_stepped_curve_and_fader_effect_base_channels(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip for SteppedCurve and FaderEffect base_channels."""
    from olc.show.curve import SteppedCurve
    from olc.show.fader import FaderEffect, FaderType

    settings = MagicMock()
    app = CoreApplication(settings)

    stepped = SteppedCurve()
    stepped.name = "Stepped Out"
    stepped.set_points([(0, 255), (128, 128), (255, 0)])
    app.lightshow.curves.curves[906] = stepped

    app.action_registry.execute(
        "effect.create", 1.0, "Sine Wave", template_id="sine_dimmer"
    )
    app.action_registry.execute("fader.assign", 1, 1, FaderType.EFFECT, 1.0)
    fader = app.lightshow.fader_bank.faders[1][1]
    assert isinstance(fader, FaderEffect)
    fader.text = "Sequence Mixte"
    fader.set_base_channels({21: 1.0, 22: 0.5})

    save_path = tmp_path / "stepped_and_base_channels.olc"
    app.action_registry.execute("show.save", str(save_path))
    assert save_path.exists()

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    ls2 = app2.lightshow

    c906 = ls2.curves.get_curve(906)
    assert isinstance(c906, SteppedCurve)
    assert c906.name == "Stepped Out"
    assert c906.get_level(0) == 255
    assert c906.get_level(127) == 255
    assert c906.get_level(128) == 128
    assert c906.get_level(255) == 0

    re_fader = ls2.fader_bank.faders[1][1]
    assert isinstance(re_fader, FaderEffect)
    assert re_fader.text == "Sequence Mixte"
    assert re_fader.base_channels == {21: pytest.approx(1.0), 22: pytest.approx(0.5)}
    re_fader.set_level(0.5)
    assert re_fader.dmx[20] == pytest.approx(0.5)
    assert re_fader.dmx[21] == pytest.approx(0.25)


def test_olc_persistence_section_6_3_metadata_envelopes_and_faders(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip for 6.3 show metadata, cues, envelopes, and faders."""
    from olc.show.cue import Cue
    from olc.show.effect import EffectDefinition, EffectEnvelopeMode, EffectLayer
    from olc.show.fader import FaderPreset, FaderType
    from olc.show.palette import Palette, PaletteCategory
    from olc.show.step import Step

    settings = MagicMock()
    app = CoreApplication(settings)
    ls = app.lightshow
    ls.title = "Spectacle Test 6.3"
    ls.home_preset = 999.0

    cue1 = Cue(
        1,
        1.0,
        channels={1: 1.0},
        text="Cue Assert",
        is_assert=True,
        notes="Check beam focus",
        execute_preset=5.0,
    )
    cue2 = Cue(1, 2.0, channels={1: 0.0}, text="Cue IntBlock", is_int_block=True)
    ls.main_playback.add_step(Step(sequence=1, cue=cue1))
    ls.main_playback.add_step(Step(sequence=1, cue=cue2))

    eff = EffectDefinition(
        number=2.0,
        label="Cascaded FX",
        layers=[EffectLayer(parameter="intensity", duty_cycle=0.8)],
        entry_mode=EffectEnvelopeMode.FADE_BY_RATE,
        exit_mode=EffectEnvelopeMode.IMMEDIATE,
        cascade=True,
    )
    ls.effects.add(eff)

    pal5 = Palette(PaletteCategory.PRESET, 5.0, text="Gradin", channels={20: 1.0})
    ls.palettes.add(pal5)
    ls.fader_bank.set_max_pages(15)
    ls.fader_bank.skip_empty_pages = True
    ls.fader_bank.set_fader(1, 1, FaderType.PRESET, 5.0)
    ls.fader_bank.set_fader(15, 3, FaderType.PRESET, 5.0)
    ls.fader_bank.set_fader_fixed(15, 3, True)
    fader = ls.fader_bank.faders[1][1]
    assert isinstance(fader, FaderPreset)
    fader.exempt_grand_master = True
    fader.intensity_master = True

    save_path = tmp_path / "show_6_3.olc"
    app.action_registry.execute("show.save", str(save_path))
    assert save_path.exists()

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    ls2 = app2.lightshow

    assert ls2.title == "Spectacle Test 6.3"
    assert ls2.home_preset == pytest.approx(999.0)

    r_cue1 = next(
        s.cue
        for s in ls2.main_playback.steps
        if s.cue is not None and s.cue.number == 1.0
    )
    r_cue2 = next(
        s.cue
        for s in ls2.main_playback.steps
        if s.cue is not None and s.cue.number == 2.0
    )
    assert r_cue1.is_assert is True
    assert r_cue1.is_int_block is False
    assert r_cue1.notes == "Check beam focus"
    assert r_cue1.execute_preset == pytest.approx(5.0)
    assert r_cue2.is_int_block is True
    assert r_cue2.is_assert is False

    r_eff = ls2.effects.get(2.0)
    assert r_eff is not None
    assert r_eff.entry_mode == EffectEnvelopeMode.FADE_BY_RATE
    assert r_eff.exit_mode == EffectEnvelopeMode.IMMEDIATE
    assert r_eff.cascade is True
    assert r_eff.layers[0].duty_cycle == pytest.approx(0.8)

    r_fader = ls2.fader_bank.faders[1][1]
    assert isinstance(r_fader, FaderPreset)
    assert r_fader.exempt_grand_master is True
    assert r_fader.intensity_master is True
    assert ls2.fader_bank.max_fader_page == 15
    assert ls2.fader_bank.skip_empty_pages is True
    assert ls2.fader_bank.get_fader_type(15, 3) == FaderType.PRESET
    assert ls2.fader_bank.is_fader_fixed(15, 3) is True


def test_olc_persistence_fx_masters_and_effect_bus_fields(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip for EffectDefinition buses and FaderEffectMaster."""
    from olc.show.effect import EffectDefinition, EffectLayer
    from olc.show.fader import FaderEffectMaster, FaderType

    settings = MagicMock()
    app = CoreApplication(settings)
    eff = EffectDefinition(
        number=2.0,
        label="Bus FX",
        layers=[EffectLayer(parameter="intensity")],
        speed_master=3,
        speed_multiplier=0.5,
        rate_master=2,
        size_master=4,
    )
    app.lightshow.effects.add(eff)
    app.lightshow.fader_bank.set_fader(1, 2, FaderType.FX_MASTER, ("speed", 3))
    fader = app.lightshow.fader_bank.faders[1][2]
    assert isinstance(fader, FaderEffectMaster)
    fader.set_level(0.5)  # 240 * 0.25 = 60 BPM

    save_path = tmp_path / "fx_masters.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    re_eff = app2.lightshow.effects.get(2.0)
    assert re_eff is not None
    assert re_eff.speed_master == 3
    assert re_eff.speed_multiplier == pytest.approx(0.5)
    assert re_eff.rate_master == 2
    assert re_eff.size_master == 4

    re_fader = app2.lightshow.fader_bank.faders[1][2]
    assert isinstance(re_fader, FaderEffectMaster)
    assert re_fader.master_kind == "speed"
    assert re_fader.master_id == 3
    assert re_fader.level == pytest.approx(0.5)
    assert app2.effects_engine.get_speed_master_bpm(3) == pytest.approx(60.0)

    # Rate master flash_on resets to 1:1 (level 0.5)
    app2.lightshow.fader_bank.set_fader(1, 3, FaderType.FX_MASTER, ("rate", 2))
    rate_fader = app2.lightshow.fader_bank.faders[1][3]
    assert isinstance(rate_fader, FaderEffectMaster)
    rate_fader.set_level(0.75)
    assert app2.effects_engine.get_rate_master(2) == pytest.approx(2.0)
    rate_fader.flash_on()
    assert rate_fader.level == pytest.approx(0.5)
    assert app2.effects_engine.get_rate_master(2) == pytest.approx(1.0)


def test_olc_persistence_fader_effect_modifier_only(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip for modifier_only FaderEffect with centered level."""
    from olc.show.fader import FaderEffect, FaderType

    settings = MagicMock()
    app = CoreApplication(settings)
    app.action_registry.execute(
        "effect.create", 1.0, "Sine Wave", template_id="sine_dimmer"
    )
    app.lightshow.fader_bank.set_fader(1, 4, FaderType.EFFECT, 1.0)
    fader = app.lightshow.fader_bank.faders[1][4]
    assert isinstance(fader, FaderEffect)
    fader.control_mode = "rate"
    fader.modifier_only = True
    fader.min_scale = 0.0
    fader.max_scale = 5.0
    fader.level = 0.5

    save_path = tmp_path / "modifier_fader.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    re_fader = app2.lightshow.fader_bank.faders[1][4]
    assert isinstance(re_fader, FaderEffect)
    assert re_fader.modifier_only is True
    assert re_fader.control_mode == "rate"
    assert re_fader.min_scale == pytest.approx(0.0)
    assert re_fader.max_scale == pytest.approx(5.0)
    assert re_fader.level == pytest.approx(0.5)


def test_olc_persistence_fader_exclusion_and_protection_flags(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip for exclude_record, inhibitive, solo, swop, locked."""
    from olc.show.fader import FaderType

    settings = MagicMock()
    app = CoreApplication(settings)
    app.action_registry.execute("fader.assign", 1, 1, FaderType.CHANNELS, {1: 255})
    app.action_registry.execute(
        "fader.set_options",
        1,
        1,
        exclude_record=True,
        solo_mode=True,
        swop_protect=True,
        locked=True,
    )
    app.action_registry.execute("fader.assign", 1, 2, FaderType.CHANNELS, {2: 255})
    app.action_registry.execute("fader.set_options", 1, 2, inhibitive=True)
    app.action_registry.execute("fader.set_level", 1, 2, 0.6)

    save_path = tmp_path / "fader_flags.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    f1 = app2.lightshow.fader_bank.faders[1][1]
    assert f1.exclude_record is True
    assert f1.solo_mode is True
    assert f1.swop_protect is True
    assert f1.locked is True
    assert f1.inhibitive is False

    f2 = app2.lightshow.fader_bank.faders[1][2]
    assert f2.inhibitive is True
    assert f2.level == pytest.approx(0.6)


def test_olc_persistence_stage_and_device_3d_fields(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip for LightShow.stage and LightingDevice 3D fields."""
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice
    from olc.show.lightshow import StageConfig

    settings = MagicMock()
    app = CoreApplication(settings)
    app.lightshow.stage = StageConfig(
        width=18.5, depth=14.0, color="#121418", grid_spacing=0.5, fog_density=0.75
    )
    dev = LightingDevice(
        fixture_id=42,
        label="Contre 42",
        fixture_type=FixtureType.LED_PAR,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 1),
            Channel(ChannelType.RED, 1, 2),
        ],
        position=(3.0, 4.5, 5.5),
        focus_point=(-1.0, 0.5, 1.2),
        orientation=(15.0, -5.0, 0.0),
        beam_angle=32.0,
    )
    app.lightshow.patch.devices[dev.fixture_id] = dev

    save_path = tmp_path / "stage_3d.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    assert app2.lightshow.stage.width == pytest.approx(18.5)
    assert app2.lightshow.stage.depth == pytest.approx(14.0)
    assert app2.lightshow.stage.color == "#121418"
    assert app2.lightshow.stage.grid_spacing == pytest.approx(0.5)
    assert app2.lightshow.stage.fog_density == pytest.approx(0.75)

    r_dev = app2.lightshow.patch.get_device(42)
    assert r_dev is not None
    assert r_dev.position == pytest.approx((3.0, 4.5, 5.5))
    assert r_dev.focus_point == pytest.approx((-1.0, 0.5, 1.2))
    assert r_dev.orientation == pytest.approx((15.0, -5.0, 0.0))
    assert r_dev.beam_angle == pytest.approx(32.0)


def test_olc_persistence_fader_effect_base_scales(tmp_path: pathlib.Path) -> None:
    """Verify .olc round-trip preserves FaderEffect base_size_scale/base_rate_scale."""
    from olc.show.fader import FaderEffect, FaderType

    settings = MagicMock()
    app = CoreApplication(settings)
    app.action_registry.execute(
        "effect.create", 1.0, "Sine Wave", template_id="sine_dimmer"
    )
    app.action_registry.execute("fader.assign", 1, 2, FaderType.EFFECT, 1.0)
    app.action_registry.execute(
        "fader.configure_effect",
        1,
        2,
        effect_channels=[3, 4],
        base_size_scale=1.98,
        base_rate_scale=0.71,
    )

    save_path = tmp_path / "fader_base_scales.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    re_fader = app2.lightshow.fader_bank.faders[1][2]
    assert isinstance(re_fader, FaderEffect)
    assert re_fader.effect_channels == [3, 4]
    assert re_fader.base_size_scale == pytest.approx(1.98)
    assert re_fader.base_rate_scale == pytest.approx(0.71)


def test_olc_persistence_device_notes_and_pan_tilt_options(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip preserves LightingDevice notes and Pan/Tilt flags."""
    from olc.devices.channel import Channel, ChannelType, FixtureType
    from olc.devices.device import LightingDevice

    settings = MagicMock()
    app = CoreApplication(settings)
    dev = LightingDevice(
        fixture_id=10,
        label="Mover 10",
        fixture_type=FixtureType.MOVING_HEAD,
        notes="Bridge FOH",
        channels=[
            Channel(
                ChannelType.PAN,
                1,
                1,
                physical_min=-270.0,
                physical_max=270.0,
            ),
            Channel(
                ChannelType.TILT,
                1,
                2,
                physical_min=-135.0,
                physical_max=135.0,
            ),
        ],
    )
    dev.set_pan_tilt_options(invert_pan=True, invert_tilt=False, swap_pan_tilt=True)
    app.lightshow.patch.restore_device(dev)

    save_path = tmp_path / "device_pt_notes.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    r_dev = app2.lightshow.patch.get_device(10)
    assert r_dev is not None
    assert r_dev.notes == "Bridge FOH"
    assert r_dev.is_pan_inverted is True
    assert r_dev.is_tilt_inverted is False
    assert r_dev.swap_pan_tilt is True


def test_olc_persistence_step_link_loop_and_curve(tmp_path: pathlib.Path) -> None:
    """Verify .olc round-trip preserves Step link_cue, loop_count, and curve_id."""
    from olc.show.cue import Cue
    from olc.show.curve import SegmentsCurve
    from olc.show.step import Step

    settings = MagicMock()
    app = CoreApplication(settings)
    curve = SegmentsCurve()
    curve.set_points([(0, 0), (128, 220), (255, 255)])
    app.lightshow.curves.curves[15] = curve

    seq = app.lightshow.main_playback
    seq.add_step(Step(1, Cue(1, 1.0, {1: 1.0})))
    seq.add_step(
        Step(1, Cue(1, 2.0, {1: 0.0}), link_cue=1.0, loop_count=3, curve_id=15)
    )

    save_path = tmp_path / "step_link_curve.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    re_step = app2.lightshow.main_playback.steps[2]
    assert re_step.link_cue == pytest.approx(1.0)
    assert re_step.loop_count == 3
    assert re_step.curve_id == 15


def test_olc_persistence_unpatched_devices_and_clear_address(
    tmp_path: pathlib.Path,
) -> None:
    """Verify .olc round-trip, legacy patch/patch_meta, add/clear address."""
    import gzip

    from olc.devices.builtin import (
        create_dimmer_definition,
        create_moving_head_definition,
    )

    settings = MagicMock()
    app = CoreApplication(settings)

    # 1. Create unpatched device directly via patch.device(..., universe=0, address=0)
    fdef = create_moving_head_definition()
    app.action_registry.execute("patch.device", 20, fdef, 0, 0, label="Tour Spot 20")
    d20 = app.lightshow.patch.get_device(20)
    assert d20 is not None
    assert d20.is_patched is False
    assert len(d20.channels) > 0
    assert all(not c.is_patched for c in d20.channels)
    assert app.lightshow.patch.is_patched(20) is False
    d20.notes = "US Truss"
    d20.gel = "L201"
    d20.set_curve_id(3)
    d20.position = (1.5, -2.0, 6.0)

    # 2. Patch a dimmer at 1/10, then clear its DMX address via (0, 0) + Undo/Redo
    app.action_registry.execute(
        "patch.device",
        21,
        create_dimmer_definition(),
        1,
        10,
        label="Front Wash 21",
    )
    d21 = app.lightshow.patch.get_device(21)
    assert d21 is not None
    d21.notes = "Keep me"
    app.action_registry.execute("patch.move_device_address", 21, 0, 0)
    d21_cleared = app.lightshow.patch.get_device(21)
    assert d21_cleared is not None
    assert d21_cleared.is_patched is False
    assert len(d21_cleared.channels) == 1
    assert d21_cleared.label == "Front Wash 21"
    assert d21_cleared.notes == "Keep me"

    app.history.undo()
    d21_restored = app.lightshow.patch.get_device(21)
    assert d21_restored is not None and len(d21_restored.channels) == 1
    assert d21_restored.channels[0].address == 10
    app.history.redo()
    d21_recleared = app.lightshow.patch.get_device(21)
    assert d21_recleared is not None and d21_recleared.is_patched is False

    # 3. .olc save & open preserves both unpatched devices
    save_path = tmp_path / "unpatched_show.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    r20 = app2.lightshow.patch.get_device(20)
    r21 = app2.lightshow.patch.get_device(21)
    assert r20 is not None and r20.is_patched is False and len(r20.channels) > 0
    assert r20.label == "Tour Spot 20"
    assert r20.notes == "US Truss"
    assert r20.gel == "L201"
    assert r20.curve_id == 3
    assert r20.position == pytest.approx((1.5, -2.0, 6.0))
    assert r21 is not None and r21.is_patched is False and len(r21.channels) == 1
    assert r21.label == "Front Wash 21"
    assert r21.notes == "Keep me"

    # 4. Legacy .olc with patch output=0 and orphan patch_meta
    legacy_path = tmp_path / "legacy_unpatched.olc"
    legacy_payload = {
        "application": "olc",
        "version": "0.8.5.beta",
        "patch": {
            "31": [{"output": 0, "universe": 1, "curve": 2, "label": "Legacy 31"}]
        },
        "patch_meta": {
            "31": {"notes": "Note 31", "gel": "L202"},
            "32": {"label": "Orphan 32", "position": [2.0, 1.0, 5.0]},
        },
    }
    with gzip.open(legacy_path, "wt", encoding="utf-8") as gz:
        json.dump(legacy_payload, gz)

    app3 = CoreApplication(settings)
    app3.action_registry.execute("show.open", str(legacy_path))
    r31 = app3.lightshow.patch.get_device(31)
    r32 = app3.lightshow.patch.get_device(32)
    assert r31 is not None and r31.channels == []
    assert r31.label == "Legacy 31"
    assert r31.curve_id == 2
    assert r31.notes == "Note 31"
    assert r31.gel == "L202"
    assert r32 is not None and r32.is_patched is False and len(r32.channels) == 1
    assert r32.label == "Orphan 32"
    assert r32.position == pytest.approx((2.0, 1.0, 5.0))


def test_stage_user_origin_persistence_and_undo_redo(tmp_path: pathlib.Path) -> None:
    """Verify StageConfig.user_origin persists in .olc and supports Undo."""
    settings = MagicMock()
    app1 = CoreApplication(settings)
    assert app1.lightshow.stage.user_origin == (0.0, 0.0)

    app1.action_registry.execute("stage.update", user_origin=[1.5, -5.0], commit=True)
    assert app1.lightshow.stage.user_origin == pytest.approx((1.5, -5.0))

    app1.history.undo()
    assert app1.lightshow.stage.user_origin == pytest.approx((0.0, 0.0))
    app1.history.redo()
    assert app1.lightshow.stage.user_origin == pytest.approx((1.5, -5.0))

    olc_path = str(tmp_path / "stage_origin.olc")
    app1.action_registry.execute("show.save", olc_path)

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", olc_path)
    assert app2.lightshow.stage.user_origin == pytest.approx((1.5, -5.0))


def test_scene_object_wall_cone_sphere_roundtrip() -> None:
    """Verify new wall, cone, sphere and A/V primitives roundtrip via SceneObject."""
    from olc.show.scene import SceneObject

    for kind, prim in (
        ("primitive", "wall"),
        ("primitive", "cone"),
        ("primitive", "sphere"),
        ("video", "led_wall"),
        ("video", "video_screen"),
        ("audio", "line_array"),
        ("audio", "speaker"),
        ("audio", "monitor"),
    ):
        layer = "av" if kind in ("video", "audio") else ""
        obj = SceneObject(
            name=f"Test {prim}",
            kind=kind,
            primitive=prim,
            layer=layer,
        )
        restored = SceneObject.from_dict(obj.to_dict())
        assert restored.kind == kind
        assert restored.primitive == prim
