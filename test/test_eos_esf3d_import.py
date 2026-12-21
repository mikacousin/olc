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
"""Integration tests for native ETC Eos ``.esf3d`` import."""

from __future__ import annotations

import pathlib
import zipfile

import pytest

from olc.actions.show import _detect_file_type
from olc.devices.channel import ChannelRange, ChannelType
from olc.devices.device import FixtureType
from olc.devices.fixture import (
    ChannelDefinition,
    DmxModeDefinition,
    FixtureDefinition,
)
from olc.files.eos.personality import (
    EosParamDef,
    EosRangeBlock,
    EosSubRange,
    evaluate_eos_param_to_dmx,
)
from olc.files.eos.wire import decode_showdat, encode_showdat
from olc.files.file_type import FileType
from olc.files.import_file import ImportFile
from olc.show.lightshow import LightShow
from olc.show.palette import PaletteCategory

DATA_DIR = pathlib.Path(__file__).resolve().parent / "data"


def test_detect_file_type_esf3d() -> None:
    """File type detection maps .esf3d and .esf2 to FileType.ESF3D."""
    assert _detect_file_type("show.esf3d") is FileType.ESF3D
    assert _detect_file_type("SHOW.ESF2") is FileType.ESF3D
    assert _detect_file_type("show.asc") is FileType.ASCII
    assert _detect_file_type("show.olc") is FileType.OLC


@pytest.mark.parametrize(
    ("filename", "expected_title"),
    [
        ("eos_sample_32.esf3d", "Anon Show 32"),
        ("eos_sample_33.esf3d", "Anon Show 33"),
    ],
)
def test_import_esf3d_autonomous_fixtures_and_show(
    filename: str, expected_title: str
) -> None:
    """Import anonymized Eos 3.2 and 3.3 .esf3d files without GDTF switching."""
    show = LightShow()
    imp = ImportFile(show, DATA_DIR / filename, FileType.ESF3D)
    imp.parse_sync()

    assert show.title == expected_title
    assert show.main_playback.tracking_mode is True

    # Autonomous fixture definition built directly from tree[2]
    fdef = show.fixture_library.get("AnonLights", "Spot_16bit_Anon")
    assert fdef is not None
    assert fdef.dmx_modes[0].channel_count() == 12

    # Dimmer channel 1 with gel, beam_angle, and 3D transform
    dim1 = show.patch.devices[1]
    assert dim1.gel == "L201"
    assert dim1.beam_angle == pytest.approx(22.0)
    assert dim1.position == pytest.approx((1.0, 2.0, 5.0))
    assert dim1.orientation == pytest.approx((-90.0, 0.0, 0.0))

    # Moving head ch 5 on universe 2 (addr 525 -> univ 2, addr 13), floor orient
    # Eos Augment3d Z-X-Y (rx=40, ry=180, rz=-45) converts to OLC Z-Y-X (135, 0, 140)
    spot5 = show.patch.devices[5]
    assert spot5.channels[0].universe == 2
    assert spot5.channels[0].address == 13
    assert spot5.beam_angle == pytest.approx(60.0)
    assert spot5.orientation == pytest.approx((135.0, 0.0, 140.0), abs=1e-4)

    # Cue 1: Ch 1 cloned to Ch 2 (both at 80%), not blocked
    cue1 = next(
        s.cue
        for s in show.main_playback.steps
        if s.cue is not None and s.cue.number == 1.0
    )
    assert cue1.channels[1] == pytest.approx(0.8)
    assert cue1.channels[2] == pytest.approx(0.8)
    assert cue1.is_block is False

    # Cue 110 starts Effect 1.0 on Ch 4, 5 with size_scale=2.01, rate_scale=0.79
    cue110 = next(
        s.cue
        for s in show.main_playback.steps
        if s.cue is not None and s.cue.number == 110.0
    )
    assert cue110.effect_refs[4][0]["effect"] == 1.0
    assert cue110.effect_refs[4][0]["order_index"] == 0
    assert cue110.effect_refs[4][0]["channels"] == [4, 5]
    assert cue110.effect_refs[4][0]["rate_scale"] == pytest.approx(0.79)
    assert cue110.effect_refs[4][0]["size_scale"] == pytest.approx(2.01)
    assert cue110.effect_refs[5][0]["order_index"] == 1

    # Cue 115: Gobo_Mode=191 tracked from Cue 110 -> -55=CCW (52155), +55=CW (46148)
    cue115 = next(
        s.cue
        for s in show.main_playback.steps
        if s.cue is not None and s.cue.number == 115.0
    )
    assert cue115.effect_refs[4] == [{"stop": True}]
    assert cue115.effect_refs[5] == [{"stop": True}]
    assert cue115.is_block is True
    assert cue115.is_assert is True
    assert cue115.notes == "Check smoke"
    assert cue115.palette_refs[4]["cyan"] == ("color", 1.0)
    val_ch4 = cue115.device_values[4]["gobo_index/speed"]
    val_ch5 = cue115.device_values[5]["gobo_index/speed"]
    assert round(val_ch4 * 65535) == 52155  # coarse 203 (CCW)
    assert round(val_ch5 * 65535) == 46148  # coarse 180 (CW)
    assert (round(val_ch4 * 65535) >> 8) == 203
    assert (round(val_ch5 * 65535) >> 8) == 180

    # Groups & Palettes (Focus + Color including cloned Ch 5)
    grp1 = show.groups.get(1.0)
    assert grp1 is not None
    assert grp1.channels == [4, 5]

    foc_pal = show.palettes.get(PaletteCategory.FOCUS, 1.0)
    assert foc_pal is not None
    assert foc_pal.text == "Stage Center"
    assert foc_pal.device_values[4]["pan"] == pytest.approx(15.0, abs=0.05)
    assert foc_pal.device_values[4]["tilt"] == pytest.approx(-10.0, abs=0.05)

    col_pal = show.palettes.get(PaletteCategory.COLOR, 1.0)
    assert col_pal is not None
    assert col_pal.device_values[4]["cyan"] == pytest.approx(1.0)
    assert col_pal.device_values[5]["cyan"] == pytest.approx(1.0)

    # Curve 901, Submaster 2 -> Preset 2 & Fader (1, 2), and Effect 1.0
    assert 901 in show.curves.curves
    assert show.curves.curves[901].name == "Anon Curve"
    sub_preset = show.palettes.get(PaletteCategory.PRESET, 2.0)
    assert sub_preset is not None
    assert sub_preset.text == "Anon Sub"
    assert sub_preset.channels[1] == pytest.approx(0.75)
    assert show.fader_bank.faders[1][2].contents.number == 2.0
    assert len(show.effects) == 1


def test_import_esf3d_routes_cuelists_without_duplication(
    tmp_path: pathlib.Path,
) -> None:
    """Cue Lists (len=27) and cue[20][3] route cues without duplicating."""
    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    # Add Cue List 1 & Cue List 2 ("Secondary List")
    cl1 = ["OBJ", 0, 1, None, 0] + [None] * 22
    cl2 = ["OBJ", 0, 2, None, "Secondary List"] + [None] * 22

    # Clone Cue 115 into Cue List 2 with its own label and intensity
    cue115_orig = next(
        it
        for it in tree[6:]
        if isinstance(it, list) and len(it) == 31 and it[2][2] == 1150000
    )
    cue115_cl2 = [list(x) if isinstance(x, list) else x for x in cue115_orig]
    cue115_cl2[2] = ["OBJ", 1, 1150000, "CL2 Cue 115", 0, 0.0, 0.0, 0]
    cue115_cl2[20] = ["OBJ", 0, None, 2, None]

    new_tree = tree[:6] + [cl1, cl2] + tree[6:] + [cue115_cl2]
    esf_path = tmp_path / "multi_cuelist.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, new_tree))

    show = LightShow()
    imp = ImportFile(show, esf_path, FileType.ESF3D)
    imp.parse_sync()

    # Main playback must have exactly one Cue 115 with Cue List 1's label
    main_115 = [
        s.cue
        for s in show.main_playback.steps
        if s.cue is not None and s.cue.number == 115.0
    ]
    assert len(main_115) == 1
    assert main_115[0].text == "Cue 115"

    # Secondary sequence #2 must be created with its own Cue 115
    seq2 = next((seq for seq in show.sequences if seq.index == 2), None)
    assert seq2 is not None
    assert seq2.tracking_mode is True
    assert seq2.text == "Secondary List"
    sec_115 = [s.cue for s in seq2.steps if s.cue is not None and s.cue.number == 115.0]
    assert len(sec_115) == 1
    assert sec_115[0].text == "CL2 Cue 115"


def test_import_esf3d_routes_none_cuelist_via_start_and_nearest_anchor(
    tmp_path: pathlib.Path,
) -> None:
    """Cues with cue[20][3] == None route via start-cue (len=8) or nearest anchor."""
    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    cl3 = ["OBJ", 0, 3, None, "Third List"] + [None] * 22
    start_cl3 = ["OBJ", 0, ["OBJ", 0, 100000, 3, None], ["OBJ", 0, -4, 3, None]] + [
        None
    ] * 4
    cue115_orig = next(
        it
        for it in tree[6:]
        if isinstance(it, list) and len(it) == 31 and it[2][2] == 1150000
    )
    cue10_none = [list(x) if isinstance(x, list) else x for x in cue115_orig]
    cue10_none[2] = ["OBJ", 1, 100000, "CL3 Start 10", 0, 0.0, 0.0, 0]
    cue10_none[20] = ["OBJ", 0, None, None, None]

    cue25_none = [list(x) if isinstance(x, list) else x for x in cue115_orig]
    cue25_none[2] = ["OBJ", 1, 250000, "CL3 Near 25", 0, 0.0, 0.0, 0]
    cue25_none[20] = ["OBJ", 0, None, None, None]

    cue29_cl3 = [list(x) if isinstance(x, list) else x for x in cue115_orig]
    cue29_cl3[2] = ["OBJ", 1, 290000, "CL3 Anchor 29", 0, 0.0, 0.0, 0]
    cue29_cl3[20] = ["OBJ", 0, None, 3, None]

    new_tree = tree[:6] + [cl3, start_cl3, cue10_none, cue25_none, cue29_cl3] + tree[6:]
    esf_path = tmp_path / "none_cuelist.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, new_tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    seq3 = next((seq for seq in show.sequences if seq.index == 3), None)
    assert seq3 is not None
    seq3_nums = [s.cue.number for s in seq3.steps if s.cue and s.cue.number > 0]
    assert seq3_nums == [10.0, 25.0, 29.0]


def test_import_esf3d_tracks_cue26_effect_modifier_updates(
    tmp_path: pathlib.Path,
) -> None:
    """A cue with empty cue[23] and cue[26] scales updates active effect_refs."""
    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    cue110_orig = next(
        it
        for it in tree[6:]
        if isinstance(it, list) and len(it) == 31 and it[2][2] == 1100000
    )
    cue112 = [list(x) if isinstance(x, list) else x for x in cue110_orig]
    cue112[2] = ["OBJ", 1, 1120000, "Cue 112 Scale", 0, 0.0, 0.0, 0]
    cue112[23] = ["OBJ", 0, 0, ["OBJ", 0, 0]]
    cue112[26] = ["OBJ", 0, 1, 10000, ["OBJ", 0, 77, 7, 100, 100, 180]]

    new_tree = tree + [cue112]
    esf_path = tmp_path / "eff_scale.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, new_tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    c112 = next(
        s.cue
        for s in show.main_playback.steps
        if s.cue is not None and s.cue.number == 112.0
    )
    assert c112.effect_refs[4][0]["effect"] == 1.0
    assert c112.effect_refs[4][0]["order_index"] == 0
    assert c112.effect_refs[4][0]["channels"] == [4, 5]
    assert c112.effect_refs[4][0]["rate_scale"] == pytest.approx(0.07)
    assert c112.effect_refs[4][0]["size_scale"] == pytest.approx(0.77)


def test_evaluate_discrete_slots_and_point_ranges() -> None:
    """Discrete slots and point sub-ranges snap to home_dmx instead of midpoint."""
    prism = EosParamDef(
        param_id=201,
        name="Beam_Fx_Select",
        home_dmx=0,
        offset=10,
        num_bytes=1,
        range_blocks=[
            EosRangeBlock(
                None,
                0.0,
                0.0,
                [
                    EosSubRange("open", 0, 127, 0.5, 1.499999, 0),
                    EosSubRange("effect", 128, 255, 1.5, 2.4, 191),
                ],
            )
        ],
    )
    assert evaluate_eos_param_to_dmx(prism, 1.0, {}) == 0

    ct = EosParamDef(
        param_id=1719,
        name="Color_Temperature",
        home_dmx=0,
        offset=11,
        num_bytes=1,
        range_blocks=[
            EosRangeBlock(
                None,
                0.0,
                0.0,
                [
                    EosSubRange("Off", 0, 5, 1594.0, 1594.0, 0),
                    EosSubRange("1600-6500", 6, 255, 1600.0, 6500.0, 128),
                ],
            )
        ],
    )
    assert evaluate_eos_param_to_dmx(ct, 1594.0, {}) == 0


def _make_anon_spot_gdtf() -> FixtureDefinition:
    """Build a synthetic local GDTF matching AnonLights Spot_16bit_Anon (12ch)."""
    mode = DmxModeDefinition(
        name="12ch Standard",
        channel_defs=[
            ChannelDefinition(ChannelType.PAN, offset=0, fine_offset=1, label="Pan"),
            ChannelDefinition(ChannelType.TILT, offset=2, fine_offset=3, label="Tilt"),
            ChannelDefinition(
                ChannelType.INTENSITY,
                offset=4,
                fine_offset=5,
                label="Dimmer",
                highlight_value=65535,
            ),
            ChannelDefinition(ChannelType.CYAN, offset=6, label="Cyan"),
            ChannelDefinition(ChannelType.MAGENTA, offset=7, label="Magenta"),
            ChannelDefinition(ChannelType.YELLOW, offset=8, label="Yellow"),
            ChannelDefinition(
                ChannelType.GOBO_WHEEL,
                offset=9,
                label="Gobo1",
                ranges=[
                    ChannelRange("Open", ChannelType.GOBO_WHEEL, 0, 9),
                    ChannelRange(
                        "Star",
                        ChannelType.GOBO_WHEEL,
                        10,
                        77,
                        snap_value=40,
                        description="Star gobo",
                        gobo_id="gdtf:star",
                    ),
                ],
            ),
            ChannelDefinition(
                ChannelType.GENERIC,
                offset=10,
                fine_offset=11,
                label="GoboRot",
            ),
        ],
    )
    return FixtureDefinition(
        manufacturer="AnonLights",
        model="Spot_16bit_Anon",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[mode],
        gdtf_id="gdtf-anon-spot-12ch",
        is_builtin=False,
    )


def test_import_esf3d_gdtf_enrichment_enabled() -> None:
    """Local GDTF enriches gobos/gdtf_id while preserving Eos DMX and Cue values."""
    show = LightShow()
    show.fixture_library.register(_make_anon_spot_gdtf())

    imp = ImportFile(show, DATA_DIR / "eos_sample_32.esf3d", FileType.ESF3D)
    imp.parse_sync()

    matches = imp.data.data["gdtf_matches"]
    assert matches[1]["status"] == "compatible"
    assert matches[1]["gobo_count"] == 1

    dev4 = show.patch.devices[4]
    assert dev4.gdtf_id == "gdtf-anon-spot-12ch"
    gobo_ch = next(c for c in dev4.channels if c.channel_type is ChannelType.GOBO_WHEEL)
    assert any(r.gobo_id == "gdtf:star" for r in gobo_ch.ranges)
    star_r = next(r for r in gobo_ch.ranges if r.gobo_id == "gdtf:star")
    assert star_r.description == "Star gobo"

    # Eos Cue 115 Gobo_Index/Speed (52155 / 46148) and DMX offsets remain intact
    cue115 = next(
        s.cue
        for s in show.main_playback.steps
        if s.cue is not None and s.cue.number == 115.0
    )
    assert round(cue115.device_values[4]["gobo_index/speed"] * 65535) == 52155
    assert round(cue115.device_values[5]["gobo_index/speed"] * 65535) == 46148


@pytest.mark.parametrize(
    "actions",
    [
        {"use_gdtf_matches": False},
        {"use_gdtf_matches": True, "gdtf_overrides": {1: "eos"}},
    ],
)
def test_import_esf3d_gdtf_enrichment_disabled_or_overridden(
    actions: dict[str, object],
) -> None:
    """use_gdtf_matches=False or gdtf_overrides={1: 'eos'} skips GDTF enrichment."""
    show = LightShow()
    show.fixture_library.register(_make_anon_spot_gdtf())

    imp = ImportFile(show, DATA_DIR / "eos_sample_32.esf3d", FileType.ESF3D)
    imp.actions.update(actions)
    imp.parse_sync()

    # Match summary is still recorded for the import dialog
    assert imp.data.data["gdtf_matches"][1]["status"] == "compatible"

    dev4 = show.patch.devices[4]
    assert dev4.gdtf_id == ""
    gobo_ch = next(c for c in dev4.channels if c.channel_type is ChannelType.GOBO_WHEEL)
    assert all(r.gobo_id == "" for r in gobo_ch.ranges)


def test_eos_zoom_effects_stepbased_palette_and_engine() -> None:
    """StepBased Zoom, palette-based Absolute Zoom, ESF3D ref, and engine."""
    from olc.core.effects_engine import EffectsEngine
    from olc.files.ascii.eos_effects import (
        EOS_TYPE_ABSOLUTE,
        EOS_TYPE_STEPBASED,
        convert_eos_effect,
        new_eos_effect,
    )
    from olc.files.eos.parser import _extract_effect_step_token
    from olc.show.effect import EffectLayer, EffectMode, WaveformType
    from olc.show.palette import Palette

    param_types = {79: "Zoom"}

    # 1. StepBased effect with param_id 79 -> parameter == "zoom"
    raw_step = new_eos_effect(1.0)
    raw_step["label"] = "Zoom"
    raw_step["eos_type"] = EOS_TYPE_STEPBASED
    raw_step["param_ids"] = [79]
    raw_step["steps"] = [[1.0, 0.0, 0.0, 0.0, 100.0, 0.0]] * 2
    eff1 = convert_eos_effect(raw_step, param_types)
    assert eff1["groups"] == 2
    assert eff1["layers"][0]["parameter"] == "zoom"

    # 2. ESF3D step token extraction for BP 1 (ref_kind=3, cat_id=4, num=10000)
    st_bp1: list[object] = [
        "OBJ",
        0,
        3,
        0,
        0,
        0,
        2000,
        3,
        0,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        ["OBJ", 0, 10000, 4, None],
        None,
    ]
    assert _extract_effect_step_token(st_bp1) == "BP 1"

    # 3. Absolute effect with BP 1 / BP 2 and empty param_ids infers "zoom"
    raw_abs = new_eos_effect(2.0)
    raw_abs["label"] = "Zoom2"
    raw_abs["eos_type"] = EOS_TYPE_ABSOLUTE
    raw_abs["actions"] = [(2.0, 0.0, "BP 1"), (2.0, 0.0, "BP 2")]
    palettes = {
        "beam": {
            1.0: {"device_values": {1: {"zoom": 60.0}}},
            2.0: {"device_values": {1: {"zoom": 10.0}}},
        }
    }
    eff2 = convert_eos_effect(raw_abs, param_types, palettes=palettes)
    assert eff2["layers"][0]["parameter"] == "zoom"
    assert eff2["layers"][0]["low_palette"] == ["beam", 1.0]
    assert eff2["layers"][0]["high_palette"] == ["beam", 2.0]

    # 4. EffectsEngine resolves low_palette / high_palette for zoom in ABSOLUTE mode
    show = LightShow()
    fdef = FixtureDefinition(
        manufacturer="Test",
        model="ZoomSpot",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[
            DmxModeDefinition(
                name="1ch",
                channel_defs=[
                    ChannelDefinition(
                        ChannelType.ZOOM,
                        offset=0,
                        label="Zoom",
                        physical_min=10.0,
                        physical_max=60.0,
                    )
                ],
            )
        ],
    )
    dev = fdef.instantiate(fixture_id=1, label="Spot 1", universe=1, address=1)
    show.patch.devices[1] = dev
    show.palettes.add(
        Palette(
            category=PaletteCategory.BEAM,
            number=1.0,
            text="Narrow",
            device_values={1: {"zoom": 60.0}},
        )
    )
    show.palettes.add(
        Palette(
            category=PaletteCategory.BEAM,
            number=2.0,
            text="Wide",
            device_values={1: {"zoom": 10.0}},
        )
    )
    engine = EffectsEngine(None, lightshow=show)
    layer = EffectLayer(
        parameter="zoom",
        waveform=WaveformType.PULSE,
        mode=EffectMode.ABSOLUTE,
        low_palette=("beam", 1.0),
        high_palette=("beam", 2.0),
    )
    res_low: dict[str, object] = {"zoom": 20.0}
    assert engine._apply_scalar_layer_to_dict(dev, 1, layer, 0.0, 1.0, res_low)
    assert res_low["zoom"] == pytest.approx(60.0, abs=0.5)
    res_high: dict[str, object] = {"zoom": 20.0}
    assert engine._apply_scalar_layer_to_dict(dev, 1, layer, 1.0, 1.0, res_high)
    assert res_high["zoom"] == pytest.approx(10.0, abs=0.5)


def _make_synthetic_cmy_spd() -> dict[str, object]:
    """Build a synthetic 380..780 nm CMY subtractive SPD dict."""
    wls = list(range(380, 781, 5))
    white_sp = [100.0] * len(wls)
    cyan_sp = [90.0 if w < 570 else 5.0 for w in wls]
    magenta_sp = [85.0 if (w < 490 or w > 600) else 5.0 for w in wls]
    yellow_sp = [95.0 if w > 510 else 5.0 for w in wls]
    return {
        "wavelengths": wls,
        "channels": [
            {
                "name": "White",
                "method": "additive",
                "spectra": [{"intensity": 1, "spectral_power": white_sp}],
            },
            {
                "name": "Cyan",
                "method": "subtractive",
                "spectra": [{"intensity": 1, "spectral_power": cyan_sp}],
            },
            {
                "name": "Magenta",
                "method": "subtractive",
                "spectra": [{"intensity": 1, "spectral_power": magenta_sp}],
            },
            {
                "name": "Yellow",
                "method": "subtractive",
                "spectra": [{"intensity": 1, "spectral_power": yellow_sp}],
            },
        ],
    }


def test_build_color_profile_from_eos_spd_subtractive_and_additive() -> None:
    """Synthetic subtractive CMY and additive RGBW SPD blobs build valid profiles."""
    from olc.devices.color import FixtureColorProfile
    from olc.files.eos.spectral import build_color_profile_from_eos_spd

    # 1. Subtractive CMY
    cmy_spd = _make_synthetic_cmy_spd()
    sub_prof = build_color_profile_from_eos_spd("Anon CMY Spot", cmy_spd)
    assert sub_prof is not None
    assert sub_prof.mixing_mode == "subtractive"
    assert sub_prof.has_spectral_filters is True
    assert len(sub_prof.source_spectrum) == 81
    for flt in sub_prof.filters:
        assert len(flt.spectral_transmission) == 81
        assert all(0.0 <= t <= 1.0 for _wl, t in flt.spectral_transmission)

    cyan_xyz = sub_prof.evaluate_subtractive_xyz_array(1.0, 0.0, 0.0)
    assert cyan_xyz[2] > cyan_xyz[0]  # Blue/cyan dominant over red

    roundtrip = FixtureColorProfile.from_dict(sub_prof.to_dict())
    assert roundtrip.has_spectral_filters is True
    assert len(roundtrip.source_spectrum) == 81

    # 2. Additive RGBW
    wls = list(range(380, 781, 5))
    rgbw_spd = {
        "wavelengths": wls,
        "channels": [
            {
                "name": "Red",
                "method": "additive",
                "spectra": [
                    {
                        "intensity": 1,
                        "spectral_power": [100.0 if w == 630 else 0.0 for w in wls],
                    }
                ],
            },
            {
                "name": "Green",
                "method": "additive",
                "spectra": [
                    {
                        "intensity": 1,
                        "spectral_power": [100.0 if w == 530 else 0.0 for w in wls],
                    }
                ],
            },
            {
                "name": "Blue",
                "method": "additive",
                "spectra": [
                    {
                        "intensity": 1,
                        "spectral_power": [100.0 if w == 460 else 0.0 for w in wls],
                    }
                ],
            },
            {
                "name": "White",
                "method": "additive",
                "spectra": [{"intensity": 1, "spectral_power": [20.0] * len(wls)}],
            },
        ],
    }
    add_prof = build_color_profile_from_eos_spd("Anon RGBW", rgbw_spd)
    assert add_prof is not None
    assert add_prof.mixing_mode == "additive"
    assert len(add_prof.emitters) == 4
    assert sum(e.cie.Y for e in add_prof.emitters) == pytest.approx(100.0, abs=0.5)
    red = add_prof.get_emitter("Red")
    green = add_prof.get_emitter("Green")
    blue = add_prof.get_emitter("Blue")
    assert red is not None and red.dominant_wavelength == pytest.approx(630.0)
    assert green is not None and green.dominant_wavelength == pytest.approx(530.0)
    assert blue is not None and blue.dominant_wavelength == pytest.approx(460.0)


def test_import_esf3d_personality_uses_embedded_spd_blob(
    tmp_path: pathlib.Path,
) -> None:
    """An .esf3d personality with entry[22][6] SPD JSON builds spectral filters."""
    import base64
    import json

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    b64_spd = base64.b64encode(
        json.dumps(_make_synthetic_cmy_spd()).encode("utf-8")
    ).decode("ascii")
    for entry in tree[2]:
        if isinstance(entry, list) and len(entry) > 6 and isinstance(entry[2], list):
            if len(entry[2]) > 6 and entry[2][6] == "Spot_16bit_Anon":
                while len(entry) <= 22:
                    entry.append(None)
                entry[22] = ["OBJ", 0, 0, 0, 0, 0, b64_spd]
                break

    esf_path = tmp_path / "spd_sample.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()
    fdef = show.fixture_library.get("AnonLights", "Spot_16bit_Anon")
    assert fdef.color_profile is not None
    assert fdef.color_profile.has_spectral_filters is True
    assert len(fdef.color_profile.source_spectrum) == 81


def test_eos_separate_timings_ifcb_discrete_parts_and_hang(
    tmp_path: pathlib.Path,
) -> None:
    """IFCB explicit/inherited flags, cue[24] discrete, cue[25] Parts, cue[21] Hang."""
    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    cues = [
        it
        for it in tree[6:]
        if isinstance(it, list)
        and len(it) == 31
        and isinstance(it[2], list)
        and len(it[2]) >= 4
        and isinstance(it[2][2], int)
    ]
    cue1 = next(c for c in cues if c[2][2] == 10000)
    cue2 = next(c for c in cues if c[2][2] > 10000)

    # Cue 1: up=5s, focus=2s explicit (flag None), color=inherited (flag 0),
    #        color delay=1.5s explicit (flag None), beam=0s explicit (flag None)
    cue1[19] = [
        "OBJ",
        0,
        5,
        ["OBJ", 0, 5000, 0, 0, None],
        ["OBJ", 0, 5000, 0, 0, 0],
        ["OBJ", 0, 2000, 0, 0, None],
        ["OBJ", 0, 5000, 1500, None, 0],
        ["OBJ", 0, 0, 0, 0, None],
    ]
    # Part 2 = 3s on channel 2 (tagged in val_obj[2][4] = 2)
    cue1[25] = [
        "OBJ",
        0,
        2,
        1,
        ["OBJ", 0, 100, 0, None, None, None, None, cue1[19], ["OBJ", 1, 1]],
        2,
        [
            "OBJ",
            0,
            100,
            0,
            None,
            None,
            None,
            None,
            ["OBJ", 0, 5, ["OBJ", 0, 3000, 0, 0, None]],
            ["OBJ", 1, 2],
        ],
    ]
    cue1[22] = [
        "OBJ",
        0,
        1,
        2,
        0,
        [
            "OBJ",
            0,
            1,
            1,
            [
                "OBJ",
                0,
                ["OBJ", 0, None, None, 2, None, 2, None, None, None, ["OBJ", 0, 50]],
            ],
            0,
            ["OBJ", 1, 2, 0, 0],
        ],
        0,
    ]
    # Discrete time 12s + delay 1s on ch 4 cloned to ch 5 (overrides any part)
    cue1[24] = [
        "OBJ",
        0,
        2,
        4,
        0,
        [
            "OBJ",
            0,
            1,
            1,
            ["OBJ", 0, ["OBJ", 0, 12000], ["OBJ", 0, 1000]],
            0,
            ["OBJ", 1, 4, 0, 0],
        ],
        1,
        5,
    ]
    # Hang 0.2s after Cue 1 -> Cue 2 gets wait=0.2
    cue1[21] = ["OBJ", 0, 1, ["OBJ", 0, 1, 200, 0, 1, 0, None, 0, 0, 0]]
    cue2[21] = ["OBJ", 0, 0]

    esf_path = tmp_path / "timings.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()
    steps = {s.cue.number: s for s in show.main_playback.steps if s.cue is not None}
    st1 = steps[1.0]
    st2 = steps[cue2[2][2] / 10000.0]

    assert st1.time_position == pytest.approx(2.0)
    assert st1.delay_position is None
    assert st1.time_color is None
    assert st1.delay_color == pytest.approx(1.5)
    assert st1.time_beam == pytest.approx(0.0)
    assert st1.delay_beam is None
    assert st1.parts[2].time_in == pytest.approx(3.0)
    assert 2 in st1.parts[2].channels
    assert 2 not in st1.channel_time
    assert st1.channel_time[4].time == pytest.approx(12.0)
    assert st1.channel_time[4].delay == pytest.approx(1.0)
    assert st1.channel_time[5].time == pytest.approx(12.0)
    assert st2.wait == pytest.approx(0.2)


def _make_minimal_glb_triangle() -> bytes:
    """Build a minimal valid glTF 2.0 binary (.glb) containing one triangle."""
    import json as _json
    import struct as _struct

    bin_buf = _struct.pack(
        "<9f3H",
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0,
        1,
        2,
    )
    while len(bin_buf) % 4 != 0:
        bin_buf += b"\x00"

    gltf = {
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": len(bin_buf)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
            },
            {
                "bufferView": 1,
                "componentType": 5123,
                "count": 3,
                "type": "SCALAR",
            },
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "nodes": [{"mesh": 0, "translation": [2.0, 0.0, 1.0]}],
    }
    json_bytes = _json.dumps(gltf).encode("utf-8")
    while len(json_bytes) % 4 != 0:
        json_bytes += b" "

    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_buf)
    return (
        _struct.pack("<4sII", b"glTF", 2, total_len)
        + _struct.pack("<II", len(json_bytes), 0x4E4F534A)
        + json_bytes
        + _struct.pack("<II", len(bin_buf), 0x004E4942)
        + bin_buf
    )


def test_working_a3d_scenery_and_glb_import(tmp_path: pathlib.Path) -> None:
    """working.a3d GLB meshes and procedural boxes populate show.scenery."""
    import io
    import json as _json

    from olc.files.eos.a3d import _decode_glb_mesh, parse_working_a3d_scenery

    glb = _make_minimal_glb_triangle()
    verts, norms, idx = _decode_glb_mesh(glb)
    assert len(verts) == 3
    assert len(norms) == 3
    assert idx == [0, 1, 2]
    assert verts[0] == pytest.approx((2.0, -1.0, 0.0))

    a3d_buf = io.BytesIO()
    with zipfile.ZipFile(a3d_buf, "w", zipfile.ZIP_DEFLATED) as azf:
        azf.writestr("Resources/Wall.glb", glb)
        azf.writestr(
            "resource_database.json",
            _json.dumps(
                {
                    "items": [
                        {
                            "obj": {
                                "uid": "{11111111-1111-1111-1111-111111111111}",
                                "path": "Resources/Wall.glb",
                            }
                        },
                        {
                            "obj": {
                                "uid": "{22222222-2222-2222-2222-222222222222}",
                                "base_color": {"x": 0.2, "y": 0.4, "z": 0.8},
                            }
                        },
                    ]
                }
            ),
        )
        azf.writestr(
            "Scene/Primitive.json",
            _json.dumps(
                {
                    "items": [
                        {
                            "obj": {
                                "name": "Back Wall",
                                "model_uid": "{11111111-1111-1111-1111-111111111111}",
                                "material_uids": [
                                    "{22222222-2222-2222-2222-222222222222}"
                                ],
                                "world": {
                                    "pos": {"x": 0, "y": 5, "z": 0},
                                    "quat": {"w": 1, "x": 0, "y": 0, "z": 0},
                                    "scale": {"x": 1, "y": 1, "z": 1},
                                },
                            }
                        }
                    ]
                }
            ),
        )
        azf.writestr(
            "Scene/Procedural Primitive.json",
            _json.dumps(
                {
                    "items": [
                        {
                            "obj": {
                                "name": "Truss 1",
                                "color": "ff804020",
                                "local_bounds": {
                                    "center": {"x": 0, "y": 0, "z": 0},
                                    "size": {"x": 6, "y": 0.3, "z": 0.3},
                                },
                                "world": {
                                    "pos": {"x": 0, "y": 0, "z": 5},
                                    "quat": {"w": 1, "x": 0, "y": 0, "z": 0},
                                    "scale": {"x": 1, "y": 1, "z": 1},
                                },
                            }
                        }
                    ]
                }
            ),
        )

    scenery = parse_working_a3d_scenery(a3d_buf.getvalue())
    assert len(scenery) == 2
    assert scenery[0]["name"] == "Back Wall"
    assert scenery[0]["color"] == pytest.approx([0.2, 0.4, 0.8])
    assert scenery[0]["vertices"][0] == pytest.approx([2.0, 4.0, 0.0])
    assert scenery[1]["name"] == "Truss 1"
    assert len(scenery[1]["indices"]) == 36

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        showdat = zf.read("showdat.dat")
    esf_path = tmp_path / "scenery_sample.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", showdat)
        zf.writestr("working.a3d", a3d_buf.getvalue())

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()
    assert len(show.scene_objects) == 1
    assert len(show.scene_assets) == 1
    assert show.scene_objects[0].position == pytest.approx([0.0, 5.0, 0.0])
    assert len(show.lighting_pipes) == 1
    assert show.lighting_pipes[0].name == "Truss 1"
    assert show.lighting_pipes[0].kind == "truss_box"
    assert show.lighting_pipes[0].truss_width == pytest.approx(0.3)


def test_eos_strobe_channel_keeps_normalized_bounds() -> None:
    """Multi-function Shutter_Strobe keeps [0, 1] bounds so DMX 255 stays Open."""
    from olc.files.eos.personality import EosPersonality, build_olc_fixture_definition

    pers = EosPersonality(
        guid="test-strobe-guid",
        manufacturer="AnonLights",
        model="Spot_Strobe",
        display_name="Spot Strobe",
        category="Luminaire",
        footprint=2,
        params={
            1: EosParamDef(
                param_id=1, name="Intens", home_dmx=0, offset=0, num_bytes=1
            ),
            204: EosParamDef(
                param_id=204,
                name="Shutter_Strobe",
                home_dmx=255,
                offset=1,
                num_bytes=1,
                range_blocks=[
                    EosRangeBlock(
                        None,
                        0.0,
                        0.0,
                        [
                            EosSubRange("Closed", 0, 10, 0.0, 10.0, 0),
                            EosSubRange("Strobe 1 to 25 Hz", 21, 117, 21.0, 117.0, 21),
                            EosSubRange("Open 4", 246, 255, 246.0, 255.0, 255),
                        ],
                    )
                ],
            ),
        },
    )
    fdef = build_olc_fixture_definition(pers)
    strobe_def = next(
        c
        for c in fdef.dmx_modes[0].channel_defs
        if c.channel_type is ChannelType.STROBE
    )
    assert (strobe_def.physical_min, strobe_def.physical_max) == (0.0, 1.0)

    dev = fdef.instantiate(fixture_id=1, label="Spot 1", universe=1, address=1)
    dev.set_strobe_hz(1.0)
    strobe_ch = dev.get_channel(ChannelType.STROBE)
    assert strobe_ch is not None
    assert strobe_ch.value == 255


def test_eos_advanced_effects_curves_and_submasters(
    tmp_path: pathlib.Path,
) -> None:
    """Import custom 1D/2D curves, envelope/random flags, Macro filter, and FX subs."""
    import numpy as np

    from olc.core.effects_engine import evaluate_waveform
    from olc.show.effect import DistributeDirection, EffectEnvelopeMode, WaveformType
    from olc.show.fader import FaderEffect

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    # 1. Macro of len == 27 without item[24][11] must NOT be imported as an Effect
    macro_item = ["OBJ", 0, ["OBJ", 1, 9, "LAMP OFF", 0], 0, 0] + [0] * 22

    # 2. Linear 1D Effect with custom curve (None == -1.0), trail, exit=3, 1562
    def _pt(vx: float | None, vy: float | None, dt_ms: float) -> list[object]:
        return ["OBJ", 0, 3, vx, vy, 0, dt_ms, 0, 0] + [None] * 8

    pts_1d_flat: list[object] = [
        "OBJ",
        0,
        21,
        None,
        0,
        0,
        0,
        0,
        99999990,
        1,
    ]
    for i in range(21):
        frac = i / 20.0
        vx = None if i == 0 else (-1.0 + 2.0 * frac)
        dt_ms = 0.0 if i == 0 else 200.0
        pts_1d_flat.extend([i + 1, _pt(vx, 0.0, dt_ms)])

    curve_1d_obj = [
        "OBJ",
        0,
        0,
        0,
        1,  # dim = 1
        0,
        0,
        0,
        4000,  # cycle_ms
        1,
        pts_1d_flat,
    ]
    eff_1d: list[object] = ["OBJ"] + [0] * 26
    eff_1d[2] = ["OBJ", 1, 50000, "Ramp 1D", 0]
    eff_1d[3] = 2  # grouping
    eff_1d[4] = 100  # trail
    eff_1d[6] = 0  # entry_mode: immediate
    eff_1d[7] = 3  # exit_mode: fade_by_size_and_rate
    eff_1d[24] = ["OBJ"] + [0] * 10 + [["OBJ", 0, 0, 35, 0, 1, 1, curve_1d_obj]]
    eff_1d[26] = ["OBJ", 0, 1, 2, 1562, 0, None]  # 1562 -> random

    # 3. Focus 2D Effect with Pan/Tilt custom curve points
    curve_2d_obj = [
        "OBJ",
        0,
        0,
        0,
        2,  # dim = 2
        0,
        0,
        0,
        5000,
        1,
        [
            "OBJ",
            0,
            3,
            None,
            0,
            0,
            0,
            0,
            99999990,
            1,
            1,
            _pt(None, 1.0, 0.0),
            2,
            _pt(1.0, None, 2500.0),
            3,
            _pt(0.0, 0.5, 2500.0),
        ],
    ]
    eff_2d: list[object] = ["OBJ"] + [0] * 26
    eff_2d[2] = ["OBJ", 1, 9010000, "Custom 2D", 0]
    eff_2d[6] = 1
    eff_2d[7] = 1
    eff_2d[24] = ["OBJ"] + [0] * 10 + [["OBJ", 0, 0, 25, 0, 2, 2, 3, curve_2d_obj]]
    eff_2d[26] = ["OBJ", 0, 0, 2]

    # 4. Effect Submaster (len == 21) referencing Effect 5.0 on channels [4, 5]
    sub_item: list[object] = ["OBJ"] + [0] * 20
    sub_item[2] = ["OBJ", 0, 12, "FX Sub 12"]
    sub_item[16] = ["OBJ", 0, 0, 0, 0, ["OBJ", 0, 0]]
    sub_item[17] = [
        "OBJ",
        0,
        2,
        4,
        0,
        ["OBJ", 0, 1, 79, ["OBJ", 0, ["OBJ", 0, 50000]], 0, ["OBJ", 1, 4, 0, 0]],
        1,
        5,
        ["OBJ", 0, 0],
    ]
    sub_item[18] = [
        "OBJ",
        0,
        1,
        50000,
        ["OBJ", 0, 198, 71, 100, 100, 180],
    ]

    tree.extend([macro_item, eff_1d, eff_2d, sub_item])
    esf_path = tmp_path / "adv_effects.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    # Macro excluded
    assert show.effects.get(0.0009) is None

    # 1D effect fields + custom curve evaluation
    e5 = show.effects.get(5.0)
    assert e5 is not None
    assert e5.groups == 2
    assert e5.direction is DistributeDirection.RANDOM
    assert e5.entry_mode is EffectEnvelopeMode.IMMEDIATE
    assert e5.exit_mode is EffectEnvelopeMode.FADE_BY_SIZE_AND_RATE
    assert e5.layers[0].waveform is WaveformType.CURVE
    cid_1d = e5.layers[0].curve_id
    assert cid_1d is not None
    curve_1d = show.curves.get_curve(cid_1d)
    assert curve_1d is not None
    out = evaluate_waveform(
        WaveformType.CURVE,
        np.array([0.0, 0.5, 0.99]),
        curve_evaluator=curve_1d.evaluate_normalized,
    )
    assert out[0] == pytest.approx(-1.0, abs=0.02)
    assert out[1] == pytest.approx(0.0, abs=0.02)
    assert out[2] == pytest.approx(0.98, abs=0.03)

    # 2D effect Pan & Tilt custom curves
    e901 = show.effects.get(901.0)
    assert e901 is not None
    assert len(e901.layers) == 2
    assert e901.layers[0].waveform is WaveformType.CURVE
    assert e901.layers[1].waveform is WaveformType.CURVE
    assert e901.layers[0].curve_id is not None
    assert e901.layers[1].curve_id is not None
    assert e901.layers[0].curve_id != e901.layers[1].curve_id

    # Submaster 12 imported as FaderEffect on expected page/fader slot
    from olc.define import MAX_FADER_PER_PAGE

    exp_page = ((12 - 1) // MAX_FADER_PER_PAGE) + 1
    exp_num = ((12 - 1) % MAX_FADER_PER_PAGE) + 1
    fx_fader = show.fader_bank.faders[exp_page][exp_num]
    assert isinstance(fx_fader, FaderEffect)
    assert fx_fader.contents is not None
    assert fx_fader.contents.number == pytest.approx(5.0)
    assert fx_fader.effect_channels == [4, 5]
    assert fx_fader.base_size_scale == pytest.approx(1.98)
    assert fx_fader.base_rate_scale == pytest.approx(0.71)


def test_eos_patch_advanced_options_curve_invert_swap_notes(
    tmp_path: pathlib.Path,
) -> None:
    """Import patch curve (item[27]), invert/swap (item[15]), and notes (item[56])."""
    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    # Reuse the existing Pan/Tilt Spot personality from eos_sample_32.esf3d
    pers_guid = next(
        it[2][2]
        for it in tree[2]
        if isinstance(it, list)
        and len(it) >= 19
        and isinstance(it[2], list)
        and len(it[2]) > 6
        and it[2][6] == "Spot_16bit_Anon"
    )

    # Helper to build a tree[5] patch record of len 75
    def _patch_rec(
        ch: int,
        label: object,
        guid: str,
        addr: int,
        *,
        opts: int = 0,
        curve_id: int = 0,
        text1: str = "",
    ) -> list[object]:
        rec: list[object] = ["OBJ"] + [0] * 74
        rec[3] = ch
        rec[4] = label
        rec[5] = guid
        rec[6] = addr
        rec[7] = addr
        rec[13] = 100
        rec[15] = opts
        rec[27] = curve_id * 10000 if curve_id else 0
        rec[56] = text1
        return rec

    # Pick an existing dimmer guid from tree[5]
    dim_guid = next(
        it[5]
        for it in tree[5]
        if isinstance(it, list) and len(it) >= 40 and isinstance(it[5], str)
    )

    # Ch 501: multi-part dimmer with curve 905
    # Ch 502: Invert Pan (opts=1) + curve 905 + distinct notes
    # Ch 503: Invert Tilt (opts=2)
    # Ch 504: Swap Pan/Tilt (opts=4)
    # Ch 505: Baseline Spot (opts=0) to compare Pan/Tilt addresses
    tree[5].extend(
        [
            _patch_rec(501, "Dim MP", dim_guid, 101, curve_id=905, text1="Dimmer Note"),
            _patch_rec(501, "Dim MP", dim_guid, 102, curve_id=905),
            _patch_rec(
                502,
                "Spot Flip Pan",
                pers_guid,
                210,
                opts=1,
                curve_id=905,
                text1="Downstage Left",
            ),
            _patch_rec(503, "Spot Flip Tilt", pers_guid, 240, opts=2),
            _patch_rec(504, "Spot Swap PT", pers_guid, 270, opts=4),
            _patch_rec(505, "Spot Base", pers_guid, 300, opts=0),
        ]
    )

    esf_path = tmp_path / "patch_options.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    # Multi-part dimmer Ch 501 -> curve 905 + notes
    d501 = show.patch.get_device(501)
    assert d501 is not None
    assert d501.curve_id == 905
    assert d501.notes == "Dimmer Note"

    # Ch 502: Invert Pan, curve 905, label + notes
    d502 = show.patch.get_device(502)
    assert d502 is not None
    assert d502.label == "Spot Flip Pan"
    assert d502.notes == "Downstage Left"
    assert d502.curve_id == 905
    pan502 = d502.get_channel(ChannelType.PAN)
    tilt502 = d502.get_channel(ChannelType.TILT)
    assert pan502 is not None and tilt502 is not None
    assert pan502.physical_min > pan502.physical_max
    assert tilt502.physical_min < tilt502.physical_max

    # Ch 503: Invert Tilt
    d503 = show.patch.get_device(503)
    assert d503 is not None
    pan503 = d503.get_channel(ChannelType.PAN)
    tilt503 = d503.get_channel(ChannelType.TILT)
    assert pan503 is not None and tilt503 is not None
    assert pan503.physical_min < pan503.physical_max
    assert tilt503.physical_min > tilt503.physical_max

    # Ch 504: Swap Pan & Tilt addresses relative to baseline Ch 505
    d504 = show.patch.get_device(504)
    d505 = show.patch.get_device(505)
    assert d504 is not None and d505 is not None
    pan504 = d504.get_channel(ChannelType.PAN)
    tilt504 = d504.get_channel(ChannelType.TILT)
    pan505 = d505.get_channel(ChannelType.PAN)
    tilt505 = d505.get_channel(ChannelType.TILT)
    assert pan504 is not None and tilt504 is not None
    assert pan505 is not None and tilt505 is not None
    assert (pan504.address - 270) == (tilt505.address - 300)
    assert (tilt504.address - 270) == (pan505.address - 300)
    assert d502.is_pan_inverted is True
    assert d503.is_tilt_inverted is True
    assert d504.swap_pan_tilt is True


def test_eos_patch_proportion_curves_and_multipart_fixture(
    tmp_path: pathlib.Path,
) -> None:
    """Import Proportion (item[13]) as curves with dedup, and merge multi-part."""
    from olc.show.curve import LimitCurve, SegmentsCurve

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    pers_guid = next(
        it[2][2]
        for it in tree[2]
        if isinstance(it, list)
        and len(it) >= 19
        and isinstance(it[2], list)
        and len(it[2]) > 6
        and it[2][6] == "Spot_16bit_Anon"
    )
    dim_guid = next(
        it[5]
        for it in tree[5]
        if isinstance(it, list) and len(it) >= 40 and isinstance(it[5], str)
    )

    def _rec(
        ch: int, label: str, guid: str, addr: int, prop: int = 100
    ) -> list[object]:
        rec: list[object] = ["OBJ"] + [0] * 74
        rec[3] = ch
        rec[4] = label
        rec[5] = guid
        rec[6] = addr
        rec[7] = addr
        rec[13] = prop
        return rec

    tree[5].extend(
        [
            _rec(601, "Dim 80A", dim_guid, 150, prop=80),
            _rec(602, "Dim 80B", dim_guid, 151, prop=80),
            _rec(603, "Dim 150", dim_guid, 152, prop=150),
            _rec(604, "Multi Spot", pers_guid, 300, prop=100),
            _rec(604, "Multi Spot", pers_guid, 320, prop=100),
        ]
    )

    esf_path = tmp_path / "prop_multipart.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    # Proportion 80% -> LimitCurve, deduplicated between Ch 601 and Ch 602
    d601 = show.patch.get_device(601)
    d602 = show.patch.get_device(602)
    assert d601 is not None and d602 is not None
    assert d601.curve_id >= 1000
    assert d601.curve_id == d602.curve_id
    c_80 = show.curves.get_curve(d601.curve_id)
    assert isinstance(c_80, LimitCurve)
    assert c_80.evaluate_normalized(0.5) == pytest.approx(0.4, abs=0.01)

    # Proportion 150% -> SegmentsCurve clamping at 1.0 above 66.7%
    d603 = show.patch.get_device(603)
    assert d603 is not None
    c_150 = show.curves.get_curve(d603.curve_id)
    assert isinstance(c_150, SegmentsCurve)
    assert c_150.evaluate_normalized(0.5) == pytest.approx(0.75, abs=0.02)
    assert c_150.evaluate_normalized(0.8) == pytest.approx(1.0, abs=0.01)

    # Multi-part fixture Ch 604 -> 2 parts merged, both DMX intensity channels updated
    d604 = show.patch.get_device(604)
    assert d604 is not None
    int_chs = [
        c
        for c in d604.channels
        if c.channel_type is ChannelType.INTENSITY and not c.fine and not c.ultra_fine
    ]
    assert len(int_chs) == 2
    d604.set_intensity(0.5)
    assert all(c.value in (127, 128) for c in int_chs)


def test_eos_a3d_pbr_materials_and_stage_extraction(tmp_path: pathlib.Path) -> None:
    """Test PBR extraction from resource_database/GLB, Ground->StageConfig, walls."""
    import io
    import json as _json
    import struct
    import zipfile

    from olc.files.eos.a3d import (
        parse_working_a3d_scene_info,
        parse_working_a3d_scenery,
    )

    # Build minimal GLB with 1 triangle, TEXCOORD_0, and pbrMetallicRoughness
    pos_bytes = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
    uv_bytes = struct.pack("<6f", 0.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    bin_chunk = pos_bytes + uv_bytes
    while len(bin_chunk) % 4:
        bin_chunk += b"\x00"

    gltf = {
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": len(bin_chunk)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos_bytes)},
            {"buffer": 0, "byteOffset": len(pos_bytes), "byteLength": len(uv_bytes)},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
            },
            {
                "bufferView": 1,
                "componentType": 5126,
                "count": 3,
                "type": "VEC2",
            },
        ],
        "materials": [
            {
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.9, 0.1, 0.2, 1.0],
                    "metallicFactor": 0.75,
                    "roughnessFactor": 0.25,
                },
                "emissiveFactor": [0.1, 0.0, 0.0],
            }
        ],
        "meshes": [
            {
                "primitives": [
                    {
                        "attributes": {"POSITION": 0, "TEXCOORD_0": 1},
                        "material": 0,
                    }
                ]
            }
        ],
    }
    json_bytes = _json.dumps(gltf).encode("utf-8")
    while len(json_bytes) % 4:
        json_bytes += b" "
    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_chunk)
    glb = (
        struct.pack("<4sII", b"glTF", 2, total_len)
        + struct.pack("<II", len(json_bytes), 0x4E4F534A)
        + json_bytes
        + struct.pack("<II", len(bin_chunk), 0x004E4942)
        + bin_chunk
    )

    a3d_buf = io.BytesIO()
    with zipfile.ZipFile(a3d_buf, "w", zipfile.ZIP_DEFLATED) as azf:
        azf.writestr("Resources/Panel.glb", glb)
        azf.writestr(
            "resource_database.json",
            _json.dumps(
                {
                    "items": [
                        {
                            "obj": {
                                "uid": "{aaaa1111-1111-1111-1111-111111111111}",
                                "path": "Resources/Panel.glb",
                            }
                        },
                        {
                            "obj": {
                                "uid": "{bbbb2222-2222-2222-2222-222222222222}",
                                "base_color": {"x": 0.2, "y": 0.4, "z": 0.6},
                                "metallic": 0.8,
                                "smoothness": 0.2,
                                "emissive": {"x": 0.05, "y": 0.1, "z": 0.0},
                                "opacity": 0.6,
                                "transparent": True,
                            }
                        },
                        {
                            "obj": {
                                "uid": "{cccc3333-3333-3333-3333-333333333333}",
                                "base_color": {"x": 0.2, "y": 0.3, "z": 0.4},
                                "metallic": 0.0,
                                "smoothness": 0.5,
                            }
                        },
                    ]
                }
            ),
        )
        azf.writestr(
            "Scene/Primitive.json",
            _json.dumps(
                {
                    "items": [
                        {
                            "obj": {
                                "name": "Ground",
                                "material_uids": [
                                    "{cccc3333-3333-3333-3333-333333333333}"
                                ],
                                "local_bounds": {
                                    "center": {"x": 0, "y": 0, "z": 0},
                                    "size": {"x": 25.0, "y": 15.0, "z": 0.0001},
                                },
                                "world": {
                                    "pos": {"x": 0, "y": 0, "z": 0},
                                    "quat": {"w": 1, "x": 0, "y": 0, "z": 0},
                                    "scale": {"x": 2.0, "y": 2.0, "z": 1.0},
                                },
                            }
                        },
                        {
                            "obj": {
                                "name": "Ground",
                                "local_bounds": {
                                    "center": {"x": 0, "y": 0, "z": 0},
                                    "size": {"x": 4.0, "y": 4.0, "z": 0.0001},
                                },
                                "world": {
                                    "pos": {"x": 0, "y": 5, "z": 2},
                                    "quat": {"w": 0.7071, "x": 0, "y": -0.7071, "z": 0},
                                    "scale": {"x": 1.0, "y": 1.0, "z": 1.0},
                                },
                            }
                        },
                        {
                            "obj": {
                                "name": "PBR Wall",
                                "model_uid": "{aaaa1111-1111-1111-1111-111111111111}",
                                "material_uids": [
                                    "{bbbb2222-2222-2222-2222-222222222222}"
                                ],
                                "world": {
                                    "pos": {"x": 0, "y": 0, "z": 0},
                                    "quat": {"w": 1, "x": 0, "y": 0, "z": 0},
                                    "scale": {"x": 1, "y": 1, "z": 1},
                                },
                            }
                        },
                        {
                            "obj": {
                                "name": "GLB Fallback Panel",
                                "model_uid": "{aaaa1111-1111-1111-1111-111111111111}",
                                "world": {
                                    "pos": {"x": 2, "y": 0, "z": 0},
                                    "quat": {"w": 1, "x": 0, "y": 0, "z": 0},
                                    "scale": {"x": 1, "y": 1, "z": 1},
                                },
                            }
                        },
                    ]
                }
            ),
        )

    a3d_bytes = a3d_buf.getvalue()
    stage_info = parse_working_a3d_scene_info(a3d_bytes)
    assert stage_info["width"] == pytest.approx(50.0)
    assert stage_info["depth"] == pytest.approx(30.0)
    assert stage_info["color"] == "#334c66"
    assert stage_info["enabled"] is True

    scenery = parse_working_a3d_scenery(a3d_bytes)
    # Horizontal Ground skipped; rotated Ground panel + 2 GLB panels kept
    assert [s["name"] for s in scenery] == [
        "Ground",
        "PBR Wall",
        "GLB Fallback Panel",
    ]
    pbr_mat = scenery[1]["material"]
    assert pbr_mat["base_color"] == pytest.approx([0.2, 0.4, 0.6])
    assert pbr_mat["metallic"] == pytest.approx(0.8)
    assert pbr_mat["roughness"] == pytest.approx(0.8)
    assert pbr_mat["emissive"] == pytest.approx([0.05, 0.1, 0.0])
    assert pbr_mat["opacity"] == pytest.approx(0.6)
    assert pbr_mat["transparent"] is True
    assert scenery[1]["uvs"] == [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]

    glb_mat = scenery[2]["material"]
    assert glb_mat["base_color"] == pytest.approx([0.9, 0.1, 0.2])
    assert glb_mat["metallic"] == pytest.approx(0.75)
    assert glb_mat["roughness"] == pytest.approx(0.25)

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        showdat = zf.read("showdat.dat")
    esf_path = tmp_path / "stage_pbr_sample.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", showdat)
        zf.writestr("working.a3d", a3d_bytes)

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()
    assert show.stage.width == pytest.approx(50.0)
    assert show.stage.depth == pytest.approx(30.0)
    assert show.stage.color == "#334c66"
    assert show.stage.enabled is True


def test_stage_enabled_toggle_action_undo_and_viz_ipc() -> None:
    """Test StageConfig.enabled, stage.update, Undo/Redo, and olc-viz set_stage IPC."""
    import json as _json
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.dmx_engine.patch_snapshot import build_snapshot
    from olc.show.lightshow import StageConfig

    cfg = StageConfig.from_dict({"width": 16.0})
    assert cfg.enabled is True
    assert StageConfig.from_dict({"enabled": False}).enabled is False

    app = CoreApplication(MagicMock())
    assert app.lightshow.stage.enabled is True

    app.action_registry.execute("stage.update", enabled=False)
    assert app.lightshow.stage.enabled is False

    app.history.undo()
    assert app.lightshow.stage.enabled is True

    app.history.redo()
    assert app.lightshow.stage.enabled is False

    res = app._handle_viz_command(  # pylint: disable=protected-access
        {"cmd": "set_stage", "enabled": True, "commit": True}
    )
    assert isinstance(res, dict) and res["ok"] is True
    assert res["stage"]["enabled"] is True
    assert app.lightshow.stage.enabled is True

    snap = _json.loads(build_snapshot([], 1, stage=app.lightshow.stage).decode("utf-8"))
    assert snap["stage"]["enabled"] is True


def test_eos_esf3d_imports_unpatched_channels_and_allows_readdressing(
    tmp_path: pathlib.Path,
) -> None:
    """Unpatched Eos channels (addr=0) keep labels, gels, notes, 3D, and re-address."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.devices.channel import ChannelType
    from olc.files.eos.wire import encode_showdat
    from olc.files.olc.writer import OlcWriter

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    pers_guid = next(
        it[2][2]
        for it in tree[2]
        if isinstance(it, list)
        and len(it) >= 19
        and isinstance(it[2], list)
        and len(it[2]) > 6
        and it[2][6] == "Spot_16bit_Anon"
    )
    dim_guid = next(
        it[5]
        for it in tree[5]
        if isinstance(it, list) and len(it) >= 40 and isinstance(it[5], str)
    )

    def _rec(
        ch: int,
        label: str,
        guid: str,
        addr: int,
        *,
        gel: str = "",
        notes: str = "",
        pos: tuple[float, float, float] = (0.0, 0.0, 0.0),
    ) -> list[object]:
        rec: list[object] = ["OBJ"] + [0] * 74
        rec[3] = ch
        rec[4] = label
        rec[5] = guid
        rec[6] = addr
        rec[7] = addr
        rec[19] = gel
        rec[56] = notes
        rec[66] = [
            "OBJ",
            1,
            pos[0],
            pos[1],
            pos[2],
            0.0,
            0.0,
            0.0,
            1.0,
            1.0,
            1.0,
        ]
        return rec

    tree[5].extend(
        [
            _rec(
                701,
                "Front 1",
                dim_guid,
                0,
                gel="L201",
                notes="Spare front",
                pos=(1.0, -2.0, 5.0),
            ),
            _rec(
                702,
                "Spot Tour",
                pers_guid,
                0,
                notes="FOH truss",
                pos=(0.0, 0.0, 7.0),
            ),
        ]
    )

    esf_path = tmp_path / "unpatched_tour.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    app = CoreApplication(MagicMock())
    show = app.lightshow
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    d701 = show.patch.get_device(701)
    d702 = show.patch.get_device(702)
    assert d701 is not None and d702 is not None
    assert d701.label == "Front 1"
    assert d701.gel == "L201"
    assert d701.notes == "Spare front"
    assert d701.position == pytest.approx((1.0, -2.0, 5.0))
    assert d701.is_patched is False
    assert len(d701.channels) == 1
    assert all(not c.is_patched for c in d701.channels)
    assert show.patch.is_patched(701) is False

    assert d702.label == "Spot Tour"
    assert d702.notes == "FOH truss"
    assert d702.position == pytest.approx((0.0, 0.0, 7.0))
    assert d702.is_patched is False
    assert len(d702.channels) > 1
    assert all(not c.is_patched for c in d702.channels)
    assert d702.model == "Spot_16bit_Anon"

    # Re-addressing on arrival preserves metadata and supports Undo/Redo
    app.action_registry.execute("patch.move_device_address", 701, 1, 15)
    d701_patched = show.patch.get_device(701)
    assert d701_patched is not None
    assert len(d701_patched.channels) == 1
    assert d701_patched.channels[0].universe == 1
    assert d701_patched.channels[0].address == 15
    assert d701_patched.label == "Front 1"
    assert d701_patched.gel == "L201"
    assert d701_patched.notes == "Spare front"

    app.history.undo()
    d701_undo = show.patch.get_device(701)
    assert d701_undo is not None and d701_undo.is_patched is False

    # .olc round-trip preserves unpatched devices
    olc_path = tmp_path / "unpatched_roundtrip.olc"
    writer = OlcWriter(olc_path, show)
    writer.export()
    writer.write()

    reloaded = LightShow()
    ImportFile(reloaded, olc_path, FileType.OLC).parse_sync()
    r702 = reloaded.patch.get_device(702)
    assert r702 is not None
    assert r702.label == "Spot Tour"
    assert r702.is_patched is False
    assert len(r702.channels) > 1
    assert any(c.channel_type is ChannelType.INTENSITY for c in d701_patched.channels)


def test_esf3d_palette_by_type(tmp_path: pathlib.Path) -> None:
    """Palette item[7] By-Type reference promotes channel values to by_type_*."""
    from olc.show.palette import PaletteCategory, PaletteMode

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    # Find an existing palette (len == 10) and a moving-light channel inside it
    palettes = [
        it
        for it in tree[6:]
        if isinstance(it, list)
        and len(it) == 10
        and isinstance(it[5], list)
        and len(it[5]) >= 4
        and isinstance(it[5][2], int)
        and isinstance(it[6], list)
        and len(it[6]) >= 6
    ]
    assert palettes
    pal = palettes[0]
    ref_ch = pal[6][3]
    assert isinstance(ref_ch, int) and ref_ch > 0

    pal[7] = [
        "OBJ",
        0,
        1,
        ref_ch,
        0,
        ["OBJ", 0, 0, ["OBJ", 1, ref_ch, "00000000-0000-0000-0000-000000000000 ", 0]],
        0,
        ["OBJ", 0, 0],
    ]

    esf_path = tmp_path / "by_type_pal.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    dev = show.patch.get_device(ref_ch)
    assert dev is not None
    pal_num = pal[5][2] / 10000.0
    found = None
    for cat in (
        PaletteCategory.INTENSITY,
        PaletteCategory.FOCUS,
        PaletteCategory.COLOR,
        PaletteCategory.BEAM,
        PaletteCategory.PRESET,
    ):
        cand = show.palettes.get(cat, pal_num)
        if cand is not None and cand.text == str(pal[5][3]):
            found = cand
            break
    assert found is not None
    assert found.mode is PaletteMode.BY_TYPE
    assert (
        dev.type_key in found.by_type_values or dev.type_key in found.by_type_channels
    )


def test_esf3d_fader_config_pages_and_fallback(tmp_path: pathlib.Path) -> None:
    """FaderConfig maps Submasters (8) and CueLists (7) and ignores GM (30)."""
    from olc.show.fader import FaderType

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    # Add synthetic Submaster 6 (len == 21) and CueList 2 (len == 27)
    sub6 = (
        ["OBJ", 0, ["OBJ", 1, 6, "Sub Six", 0]]
        + [None] * 13
        + [
            [
                "OBJ",
                0,
                1,
                1,
                0,
                ["OBJ", 0, 1, 1, ["OBJ", 0, 80], 0, ["OBJ", 1, 1, 0, 0]],
                0,
            ],
            None,
            None,
            None,
            None,
        ]
    )
    assert len(sub6) == 21
    cl2 = ["OBJ", 0, 2, None, "Seq Two"] + [None] * 22
    assert len(cl2) == 27
    cue_cl2 = [
        "OBJ",
        0,
        ["OBJ", 1, 10000, "Cue 1 Seq 2", 0],
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        "",
        None,
        None,
        ["OBJ", 0, 5, ["OBJ", 0, 2000, 0, 0, None], ["OBJ", 0, 2000, 0, 0, 0]],
        ["OBJ", 0, None, 2, None],
        ["OBJ", 0, 0],
        ["OBJ", 0, 0],
        ["OBJ", 0, 0, ["OBJ", 0, 0]],
        ["OBJ", 0, 0, ["OBJ", 0, 0]],
        ["OBJ", 0, 0],
        ["OBJ", 0, 0],
        None,
        None,
        None,
        None,
    ]
    assert len(cue_cl2) == 31

    def _empty_page() -> list[object]:
        return ["OBJ", 1, 10] + [["OBJ", 1, 0, 8] for _ in range(10)]

    pages = [_empty_page() for _ in range(30)]
    pages[0][3] = ["OBJ", 1, 6, 8]  # Page 1 Fader 1 -> Sub 6
    pages[0][7] = ["OBJ", 1, 2, 7]  # Page 1 Fader 5 -> CueList 2
    pages[1][10] = ["OBJ", 1, 1, 30]  # Page 2 Fader 8 -> GrandMaster (ignored)

    fader_cfg = ["OBJ", 0, 30, *pages, None, None, None, None, None, None]
    assert len(fader_cfg) == 39

    tree[6:] = [
        it for it in tree[6:] if not (isinstance(it, list) and len(it) == 21)
    ] + [sub6, cl2, cue_cl2, fader_cfg]

    esf_path = tmp_path / "fader_cfg.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    assert show.fader_bank.get_fader_type(1, 1) == FaderType.PRESET
    assert show.fader_bank.get_fader_type(1, 5) == FaderType.SEQUENCE
    assert show.fader_bank.faders[1][5].contents is not None
    assert show.fader_bank.faders[1][5].contents.index == 2
    assert show.fader_bank.get_fader_type(2, 8) == FaderType.MAIN

    # Full $FaderDef table in FaderConfig[-1] supports pages > 30 (e.g. page 30 & 42)
    def _fader_def_entry(idx0: int, raw_kind: int, tid: int) -> list[object]:
        meta = ["OBJ", 0, ["OBJ", 1, idx0, 0, 0]]
        target = [
            "OBJ",
            0,
            raw_kind,
            1,
            0,
            None,
            0,
            ["OBJ", 0, tid, None, None],
        ]
        return [idx0, meta, target]

    full_tbl: list[object] = ["OBJ", 0, 4] + [None] * 7
    full_tbl.extend(_fader_def_entry(0, 2, 6))  # Page 1 Fader 1 -> Sub 6
    full_tbl.extend(_fader_def_entry(4, 7, 2))  # Page 1 Fader 5 -> CueList 2
    full_tbl.extend(_fader_def_entry(299, 30, 1))  # Page 30 Fader 10 -> GM
    full_tbl.extend(_fader_def_entry(410, 2, 6))  # Page 42 Fader 1 -> Sub 6
    fader_cfg[-1] = full_tbl

    esf_full = tmp_path / "fader_full_tbl.esf3d"
    with zipfile.ZipFile(esf_full, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show_full = LightShow()
    ImportFile(show_full, esf_full, FileType.ESF3D).parse_sync()
    assert show_full.fader_bank.max_fader_page >= 42
    assert show_full.fader_bank.get_fader_type(1, 1) == FaderType.PRESET
    assert show_full.fader_bank.get_fader_type(1, 5) == FaderType.SEQUENCE
    assert show_full.fader_bank.get_fader_type(30, 10) == FaderType.MAIN
    assert show_full.fader_bank.get_fader_type(42, 1) == FaderType.PRESET

    # Without FaderConfig, Submaster 6 falls back sequentially to Page 1 Fader 6
    tree[6:] = [it for it in tree[6:] if it is not fader_cfg]
    esf_fallback = tmp_path / "fader_fallback.esf3d"
    with zipfile.ZipFile(esf_fallback, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show_fb = LightShow()
    ImportFile(show_fb, esf_fallback, FileType.ESF3D).parse_sync()
    assert show_fb.fader_bank.get_fader_type(1, 6) == FaderType.PRESET


def test_esf3d_cue21_execute_does_not_set_hang(tmp_path: pathlib.Path) -> None:
    """cue[21] with Execute Macro (act[5]==3) must not set _hang_after / wait."""
    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    cues = [
        it
        for it in tree[6:]
        if isinstance(it, list)
        and len(it) == 31
        and isinstance(it[2], list)
        and len(it[2]) >= 4
        and isinstance(it[2][2], int)
    ]
    cue1 = next(c for c in cues if c[2][2] == 10000)
    cue2 = next(c for c in cues if c[2][2] > 10000)

    # Execute Macro 303 on Cue 1 (act[5] == 3, act[3] == 0) -> no wait on Cue 2
    cue1[21] = [
        "OBJ",
        0,
        1,
        ["OBJ", 0, 1, 0, None, 3, 13, None, 0, 0, 0, ["OBJ", 0, 303, None, None]],
    ]
    cue2[21] = ["OBJ", 0, 0]

    esf_path = tmp_path / "exec_only.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()
    steps = {s.cue.number: s for s in show.main_playback.steps if s.cue is not None}
    st2 = steps[cue2[2][2] / 10000.0]
    assert st2.wait == pytest.approx(0.0)


def test_esf3d_multi_width_effect_faders(tmp_path: pathlib.Path) -> None:
    """Multi-width effect submasters expand $$Control 2/3 into Rate/Size faders."""
    from olc.show.fader import FaderEffect, FaderType

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, tree = decode_showdat(zf.read("showdat.dat"))

    # Minimal synthetic Linear Effect 7 (len == 27, item[24][11] is list)
    eff7 = (
        ["OBJ", 0, ["OBJ", 1, 70000, "Chase 7", 0]]
        + [None] * 21
        + [
            ["OBJ", 0, 1] + [None] * 8 + [["OBJ", 0, 0, 100, 0, 1, 1, None]],
            None,
            None,
        ]
    )
    assert len(eff7) == 27

    # Submaster 21 starting Effect 7 on ch 1..2 with 3 controls (Master, Rate, Size)
    eff_ch_block = [
        "OBJ",
        0,
        1,
        1,
        0,
        ["OBJ", 0, 1, 1, ["OBJ", 0, ["OBJ", 0, 70000]], 0, ["OBJ", 1, 1, 0, 0]],
        1,
        2,
    ]
    eff_scales = ["OBJ", 0, 1, 70000, ["OBJ", 0, 100, 100]]
    sub19 = (
        ["OBJ", 0]
        + [None] * 17
        + [
            [
                "OBJ",
                0,
                3,
                1,
                ["OBJ", 0, 0, 52, 818, 817, 0, 100, 0, 0, 0],
                ["OBJ", 0, 1, 822, 822, 822, 0, 200, 0, 0, 0],
                ["OBJ", 0, 2, 822, 822, 822, 0, 400, 0, 0, 0],
            ]
        ]
    )
    sub21 = (
        ["OBJ", 0, ["OBJ", 1, 21, "FX Chase", 0]]
        + [None] * 13
        + [["OBJ", 0, 0], eff_ch_block, eff_scales, sub19, ["OBJ", 0, 0]]
    )
    assert len(sub21) == 21

    # FaderConfig with full $FaderDef table: $FaderDef 21 (idx0=20, Page 3 Fader 1)
    # with width=3 (meta[19][19][3] == 3)
    def _empty_page() -> list[object]:
        return ["OBJ", 1, 10] + [["OBJ", 1, 0, 8] for _ in range(10)]

    pages = [_empty_page() for _ in range(30)]
    meta_21: list[object] = (
        ["OBJ", 0, ["OBJ", 1, 20, 0, 0]]
        + [None] * 16
        + [["OBJ", 0] + [None] * 17 + [["OBJ", 0, 3, 3]]]
    )
    target_21 = [
        "OBJ",
        0,
        2,
        1,
        0,
        None,
        0,
        ["OBJ", 0, 21, None, None],
    ]
    full_tbl: list[object] = ["OBJ", 0, 1] + [None] * 7 + [20, meta_21, target_21]
    fader_cfg = ["OBJ", 0, 30, *pages, 2, 1, 1, 2, 1, full_tbl]
    assert len(fader_cfg) == 39

    tree[6:] = [
        it for it in tree[6:] if not (isinstance(it, list) and len(it) == 21)
    ] + [eff7, sub21, fader_cfg]

    esf_path = tmp_path / "multi_width_fx.esf3d"
    with zipfile.ZipFile(esf_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, tree))

    show = LightShow()
    ImportFile(show, esf_path, FileType.ESF3D).parse_sync()

    assert show.fader_bank.get_fader_type(3, 1) == FaderType.EFFECT
    assert show.fader_bank.get_fader_type(3, 2) == FaderType.EFFECT
    assert show.fader_bank.get_fader_type(3, 3) == FaderType.EFFECT

    f1 = show.fader_bank.faders[3][1]
    f2 = show.fader_bank.faders[3][2]
    f3 = show.fader_bank.faders[3][3]
    assert isinstance(f1, FaderEffect) and f1.modifier_only is False
    assert isinstance(f2, FaderEffect) and f2.modifier_only is True
    assert f2.control_mode == "rate"
    assert f2.min_scale == pytest.approx(0.0)
    assert f2.max_scale == pytest.approx(2.0)
    assert f2.level == pytest.approx(0.5)
    assert f2.text.endswith("Rate")

    assert isinstance(f3, FaderEffect) and f3.modifier_only is True
    assert f3.control_mode == "size"
    assert f3.min_scale == pytest.approx(0.0)
    assert f3.max_scale == pytest.approx(4.0)
    assert f3.level == pytest.approx(0.5)
    assert f3.text.endswith("Size")


def test_esf3d_legacy_eos_30_layout_parity(tmp_path: pathlib.Path) -> None:
    """Eos 3.0.x legacy layout (header 107, tree[1..3], cue 30, pal 9) matches 3.2."""
    import copy

    from olc.files.eos.parser import (
        _LAYOUT_LEGACY,
        _LAYOUT_MODERN,
        _detect_tree_layout,
    )
    from olc.show.palette import PaletteCategory, PaletteMode

    with zipfile.ZipFile(DATA_DIR / "eos_sample_32.esf3d", "r") as zf:
        header, modern_tree = decode_showdat(zf.read("showdat.dat"))

    # Add a By-Type block on the first palette so both modern & legacy test it
    for it in modern_tree[6:]:
        if (
            isinstance(it, list)
            and len(it) == 10
            and isinstance(it[5], list)
            and isinstance(it[6], list)
            and len(it[6]) >= 6
            and isinstance(it[6][3], int)
            and it[6][3] > 0
        ):
            ref_ch = it[6][3]
            it[7] = [
                "OBJ",
                0,
                1,
                ref_ch,
                0,
                [
                    "OBJ",
                    0,
                    0,
                    ["OBJ", 1, ref_ch, "00000000-0000-0000-0000-000000000000 ", 0],
                ],
                0,
                ["OBJ", 0, 0],
            ]
            break

    modern_path = tmp_path / "modern_ref.esf3d"
    with zipfile.ZipFile(modern_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(header, modern_tree))

    # Convert modern_tree -> legacy 3.0.x layout (header 107)
    legacy_patch = [
        (row[:73] if isinstance(row, list) and len(row) >= 75 else copy.deepcopy(row))
        for row in modern_tree[5]
    ]
    legacy_objects: list[object] = []
    for it in modern_tree[6:]:
        obj = copy.deepcopy(it)
        if isinstance(obj, list) and len(obj) == 31:
            obj = obj[:30]
        elif (
            isinstance(obj, list)
            and len(obj) == 10
            and isinstance(obj[5], list)
            and isinstance(obj[6], list)
        ):
            obj = obj[:2] + obj[3:]
            assert len(obj) == 9
        legacy_objects.append(obj)

    legacy_tree = [
        copy.deepcopy(modern_tree[0]),
        copy.deepcopy(modern_tree[2]),
        copy.deepcopy(modern_tree[3]),
        legacy_patch,
        *legacy_objects,
    ]
    assert _detect_tree_layout(header, modern_tree) == _LAYOUT_MODERN
    assert _detect_tree_layout(107, legacy_tree) == _LAYOUT_LEGACY
    assert _detect_tree_layout(118, legacy_tree) == _LAYOUT_LEGACY

    legacy_path = tmp_path / "legacy_30.esf3d"
    with zipfile.ZipFile(legacy_path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("showdat.dat", encode_showdat(107, legacy_tree))

    show_mod = LightShow()
    ImportFile(show_mod, modern_path, FileType.ESF3D).parse_sync()

    show_leg = LightShow()
    ImportFile(show_leg, legacy_path, FileType.ESF3D).parse_sync()

    assert set(show_leg.patch.devices.keys()) == set(show_mod.patch.devices.keys())
    for dev_id, mod_dev in show_mod.patch.devices.items():
        leg_dev = show_leg.patch.devices[dev_id]
        assert leg_dev.universe == mod_dev.universe
        assert leg_dev.address == mod_dev.address
        assert leg_dev.model == mod_dev.model

    mod_cues = [s.cue.number for s in show_mod.main_playback.steps if s.cue is not None]
    leg_cues = [s.cue.number for s in show_leg.main_playback.steps if s.cue is not None]
    assert leg_cues == mod_cues and len(leg_cues) > 0

    for cat in (
        PaletteCategory.INTENSITY,
        PaletteCategory.FOCUS,
        PaletteCategory.COLOR,
        PaletteCategory.BEAM,
        PaletteCategory.PRESET,
    ):
        mod_pals = {p.number: p.mode for p in show_mod.palettes.list_by_category(cat)}
        leg_pals = {p.number: p.mode for p in show_leg.palettes.list_by_category(cat)}
        assert leg_pals == mod_pals

    assert any(
        p.mode is PaletteMode.BY_TYPE
        for cat in (
            PaletteCategory.INTENSITY,
            PaletteCategory.FOCUS,
            PaletteCategory.COLOR,
            PaletteCategory.BEAM,
            PaletteCategory.PRESET,
        )
        for p in show_leg.palettes.list_by_category(cat)
    )


def test_eos_effect_step_bkgrd_and_strobe_hz_parsing() -> None:
    """ref_kind=6 decodes to Bkgrd and Eos strobe labels populate Hz physical bounds."""
    from olc.files.eos.parser import _extract_effect_step_token
    from olc.files.eos.personality import _parse_hz_range

    # Absolute effect step with ref_kind == 6 must return "Bkgrd" even if st[3] is 0/50
    step_bkgrd = [
        "OBJ",
        0,
        3,
        50,
        0,
        0,
        10,
        6,
        0,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ]
    assert _extract_effect_step_token(step_bkgrd) == "Bkgrd"

    step_num = [
        "OBJ",
        0,
        3,
        0,
        0,
        0,
        20,
        0,
        0,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ]
    assert _extract_effect_step_token(step_num) == "0"

    assert _parse_hz_range("Strobe 1 to 25 Hz") == pytest.approx((1.0, 25.0))
    assert _parse_hz_range("Strobe 0.5-20Hz") == pytest.approx((0.5, 20.0))
    assert _parse_hz_range("Open 4") is None


def test_eos_build_fixture_sanitizes_overlapping_ranges() -> None:
    """Overlapping Eos sub-ranges (inverted, multi-block, 16-bit MSB) instantiate OK."""
    from olc.files.eos.personality import (
        EosParamDef,
        EosPersonality,
        EosRangeBlock,
        EosSubRange,
        build_olc_fixture_definition,
    )

    pers = EosPersonality(
        guid="test-overlap",
        manufacturer="Test",
        model="OverlapFix",
        display_name="Test OverlapFix",
        category="",
        footprint=4,
        params={
            # 1. Inverted/overlapping boundary (like ParKolor 120HD Shutter_Strobe)
            1: EosParamDef(
                param_id=1,
                name="Shutter_Strobe",
                offset=0,
                num_bytes=1,
                home_dmx=6,
                range_blocks=[
                    EosRangeBlock(
                        None,
                        0.0,
                        0.0,
                        [EosSubRange("Closed", 0, 5, 0.0, 1.0, 0)],
                    ),
                    EosRangeBlock(
                        None,
                        0.0,
                        0.0,
                        [EosSubRange("Open", 6, 3, 0.0, 1.0, 6)],
                    ),
                    EosRangeBlock(
                        None,
                        0.0,
                        0.0,
                        [EosSubRange("Strobe 0 to 10 Hz", 11, 90, 0.0, 10.0, 11)],
                    ),
                ],
            ),
            # 2. Multiple conditional blocks covering 0..255
            2: EosParamDef(
                param_id=2,
                name="Intens",
                offset=1,
                num_bytes=1,
                home_dmx=0,
                range_blocks=[
                    EosRangeBlock(
                        cond_param_id=99,
                        cond_min=0.0,
                        cond_max=127.0,
                        subranges=[EosSubRange("%", 0, 255, 0.0, 100.0, 0)],
                    ),
                    EosRangeBlock(
                        cond_param_id=99,
                        cond_min=128.0,
                        cond_max=255.0,
                        subranges=[EosSubRange("100%", 0, 255, 0.0, 100.0, 255)],
                    ),
                ],
            ),
            # 3. 16-bit parameter whose >> 8 boundaries collide on byte 4
            3: EosParamDef(
                param_id=3,
                name="Macro",
                offset=2,
                fine_offset=3,
                num_bytes=2,
                home_dmx=0,
                range_blocks=[
                    EosRangeBlock(
                        None,
                        0.0,
                        0.0,
                        [
                            EosSubRange("Effect 1", 0, 1156, 0.0, 1.0, 0),
                            EosSubRange("Effect 2", 1157, 2441, 1.0, 2.0, 1157),
                        ],
                    )
                ],
            ),
        },
    )

    fdef = build_olc_fixture_definition(pers)
    dev = fdef.instantiate(fixture_id=1, label="Test 1", universe=1, address=1)

    shutter = next(c for c in dev.channels if c.label == "Shutter_Strobe")
    assert [(r.label, r.value_min, r.value_max) for r in shutter.ranges] == [
        ("Closed", 0, 5),
        ("Open", 6, 6),
        ("Strobe 0 to 10 Hz", 11, 90),
    ]

    intens = next(c for c in dev.channels if c.label == "Intens")
    assert [(r.label, r.value_min, r.value_max) for r in intens.ranges] == [
        ("%", 0, 255)
    ]

    macro = next(c for c in dev.channels if c.label == "Macro" and not c.fine)
    assert [(r.label, r.value_min, r.value_max) for r in macro.ranges] == [
        ("Effect 1", 0, 4),
        ("Effect 2", 5, 9),
    ]


def test_eos_cue24_effect_channel_table_not_parsed_as_discrete_times() -> None:
    """EOS `cue[24]` effect-channel entries (`len == 3` or mirroring `cue[23]`)
    must never be parsed as discrete channel fade times."""
    from olc.files.eos.parser import _parse_cue_discrete_times

    # Real EOS showdat cue[24] stopping Effect 7 on channels 21..26 (t_obj len == 3)
    eff_stop_table = [
        "OBJ",
        0,
        6,
        21,
        0,
        ["OBJ", 0, 1, 1, ["OBJ", 0, ["OBJ", 0, 0]], 0, ["OBJ", 1, 21, 0, 0]],
        5,
        22,
        23,
        24,
        25,
        26,
        ["OBJ", 0, 0],
    ]
    assert _parse_cue_discrete_times(eff_stop_table) == {}
    assert _parse_cue_discrete_times(eff_stop_table, eff_stop_table) == {}

    # Real discrete time entry carries both fade and delay (`len == 4`)
    real_discrete = [
        "OBJ",
        0,
        1,
        4,
        0,
        [
            "OBJ",
            0,
            1,
            1,
            ["OBJ", 0, ["OBJ", 0, 12000], ["OBJ", 0, 1000]],
            0,
            ["OBJ", 1, 4, 0, 0],
        ],
        0,
    ]
    assert _parse_cue_discrete_times(real_discrete) == {4: {"delay": 1.0, "time": 12.0}}


def test_extract_draperies_from_esf3d_scenery_meshes() -> None:
    """ESF3D drapery scenery meshes convert into editable Drapery dicts."""
    from olc.files.mvr.parser import extract_draperies_from_scenery_meshes

    def _box_verts(
        x0: float, x1: float, y0: float, y1: float, z0: float, z1: float
    ) -> list[list[float]]:
        return [[x, y, z] for x in (x0, x1) for y in (y0, y1) for z in (z0, z1)]

    meshes = [
        {
            "name": "Curtain - Gray",
            "vertices": _box_verts(-9.0, 9.0, 13.0, 13.5, 0.0, 8.0),
            "indices": [],
            "color": [0.5373, 0.5373, 0.5373],
        },
        {
            "name": "Curtain - Black",
            "vertices": _box_verts(-6.75, -5.0, 3.0, 3.11, 0.0, 8.0),
            "indices": [],
            "color": [0.1, 0.1, 0.1],
        },
        {
            "name": "Frise P7",
            "vertices": _box_verts(-6.75, 6.75, 2.8, 2.91, 7.4, 10.4),
            "indices": [],
            "color": [0.1, 0.1, 0.1],
        },
        # Non-drapery props must remain in scenery
        {
            "name": "Volume",
            "vertices": _box_verts(-5.0, 5.0, -6.0, 6.0, 0.0, 0.5),
            "indices": [],
            "color": [1.0, 1.0, 1.0],
        },
        {
            "name": "Wall - Upstage",
            "vertices": _box_verts(-8.0, 8.0, 14.0, 14.0, 0.0, 12.0),
            "indices": [],
            "color": [0.8, 0.8, 0.8],
        },
    ]

    draps, remaining = extract_draperies_from_scenery_meshes(meshes)
    assert [m["name"] for m in remaining] == ["Volume", "Wall - Upstage"]
    assert len(draps) == 3

    by_name = {d["name"]: d for d in draps}
    assert by_name["Curtain - Gray"]["kind"] == "curtain"
    assert by_name["Curtain - Gray"]["color"] == "#898989"
    assert by_name["Curtain - Gray"]["height"] == pytest.approx(8.0)

    assert by_name["Curtain - Black"]["kind"] == "leg"
    assert by_name["Curtain - Black"]["color"] == "#1a1a1a"

    assert by_name["Frise P7"]["kind"] == "border"
    assert by_name["Frise P7"]["z_top"] == pytest.approx(10.4)
    assert by_name["Frise P7"]["height"] == pytest.approx(3.0)


def test_gdtf_enrichment_prefers_gdtf_strobe_physical_hz() -> None:
    """GDTF enrichment prefers GDTF physical Hz bounds on STROBE ranges."""
    from olc.devices.channel import ChannelRange
    from olc.devices.fixture import (
        ChannelDefinition,
        DmxModeDefinition,
        FixtureDefinition,
        FixtureType,
    )
    from olc.files.eos.gdtf_enrich import enrich_fixture_from_gdtf

    eos_def = FixtureDefinition(
        manufacturer="Ayrton",
        model="Ghibli_Extended",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[
            DmxModeDefinition(
                name="Default",
                channel_defs=[
                    ChannelDefinition(
                        channel_type=ChannelType.STROBE,
                        offset=5,
                        label="Shutter_Strobe",
                        ranges=[
                            ChannelRange(
                                label="Strobe 1 to 25 Hz",
                                channel_type=ChannelType.STROBE,
                                value_min=21,
                                value_max=117,
                                physical_min=1.0,
                                physical_max=25.0,
                                physical_unit="Hz",
                            )
                        ],
                    )
                ],
            )
        ],
    )
    gdtf_mode = DmxModeDefinition(
        name="Extended_540",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.STROBE,
                offset=5,
                label="Shutter1",
                ranges=[
                    ChannelRange(
                        label="ShutterStrobe",
                        channel_type=ChannelType.STROBE,
                        value_min=21,
                        value_max=117,
                        physical_min=0.5,
                        physical_max=25.0,
                        physical_unit="Hz",
                    )
                ],
            )
        ],
    )
    gdtf_def = FixtureDefinition(
        manufacturer="Ayrton",
        model="Ghibli",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[gdtf_mode],
    )

    enriched = enrich_fixture_from_gdtf(eos_def, gdtf_def, gdtf_mode)
    st_ch = enriched.dmx_modes[0].channel_defs[0]
    assert st_ch.ranges[0].physical_min == pytest.approx(0.5)
    assert st_ch.ranges[0].physical_max == pytest.approx(25.0)
    assert st_ch.ranges[0].physical_unit == "Hz"
