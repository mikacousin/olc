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
"""Tests for Eos-compatible Cue Parts across model, playback, I/O, CLI, and UI."""

from __future__ import annotations

import pathlib
from unittest.mock import MagicMock

import numpy as np
import pytest

from olc.core.app import CoreApplication
from olc.core.parser.executor import CommandExecutor
from olc.core.parser.parser import CommandParser
from olc.files.ascii.writer import AsciiWriter
from olc.files.file_type import FileType
from olc.files.import_file import ImportFile
from olc.files.olc.writer import OlcWriter
from olc.show.channel_time import ChannelTime
from olc.show.cue import Cue
from olc.show.cue_part import CuePart
from olc.show.lightshow import LightShow
from olc.show.step import Step


def _run_cli(app: CoreApplication, cmd: str) -> tuple[bool, str]:
    ast = CommandParser().parse(cmd)
    res = CommandExecutor(app).execute(ast)
    return res.success, res.message


def test_cue_part_model_priority_uniqueness_and_total_time() -> None:
    """Verify Eos priority (discrete > Part > Step), uniqueness, and total_time."""
    step = Step(
        sequence=1.0,
        cue=Cue(1, 1.0, {1: 1.0, 2: 1.0, 3: 1.0}),
        time_in=5.0,
        time_out=5.0,
        delay_in=0.0,
        delay_out=0.0,
        wait=1.0,
    )
    p2 = CuePart(
        part_number=2,
        label="PAR milieu",
        time_in=20.0,
        time_out=10.0,
        delay_in=4.0,
        delay_out=2.0,
        time_color=6.0,
        delay_color=1.0,
        channels={1: set(), 2: set()},
    )
    step.parts[2] = p2
    step.channel_time[2] = ChannelTime(delay=0.5, time=3.0)
    step.update_total_time()

    # total_time includes wait (1s) + Part 2 (delay 4s + time 20s) = 25s
    assert step.total_time == pytest.approx(25.0)

    # Channel 1 uses Part 2 (Up vs Down vs Color)
    assert step.get_effective_timing_for(1, "intensity", is_down=False) == (
        4.0,
        20.0,
        0,
    )
    assert step.get_effective_timing_for(1, "intensity", is_down=True) == (
        2.0,
        10.0,
        0,
    )
    assert step.get_effective_timing_for(1, "red", is_down=False) == (1.0, 6.0, 0)

    # Channel 2 discrete channel_time overrides Part 2
    assert step.get_effective_timing_for(2, "intensity", is_down=False) == (
        0.5,
        3.0,
        0,
    )

    # Channel 3 falls back to Step main timing
    assert step.get_effective_timing_for(3, "intensity", is_down=False) == (
        0.0,
        5.0,
        0,
    )

    # Moving channel 1 to Part 3 removes it from Part 2 (Eos disjoint ownership)
    step.assign_to_part(3, 1)
    assert 1 not in step.parts[2].channels
    assert 1 in step.parts[3].channels

    # Serialization roundtrip
    restored = CuePart.from_dict(p2.to_dict())
    assert restored.part_number == 2
    assert restored.label == "PAR milieu"
    assert restored.time_color == pytest.approx(6.0)
    assert 2 in restored.channels


def test_crossfade_evaluates_cue_parts_and_discrete_priority() -> None:
    """Manual Crossfade A/B respects Part Up/Down timings and discrete override."""
    app = CoreApplication(MagicMock())
    app.backend = MagicMock()
    app.backend.dmx.levels = {"user": np.full(10, -1.0)}
    assert app.crossfade is not None
    seq = app.lightshow.main_playback
    cue1 = Cue(1, 1.0, {1: 0.0, 2: 1.0, 3: 0.0})
    cue2 = Cue(1, 2.0, {1: 1.0, 2: 0.0, 3: 1.0})
    step1 = Step(1.0, cue1, time_in=2.0, time_out=2.0)
    step2 = Step(1.0, cue2, time_in=2.0, time_out=2.0)
    step2.parts[2] = CuePart(
        part_number=2,
        label="Slow",
        time_in=10.0,
        time_out=10.0,
        delay_in=2.0,
        delay_out=2.0,
        channels={1: set(), 2: set(), 3: set()},
    )
    # Channel 3 has discrete 0s delay / 4s time -> overrides Part 2
    step2.channel_time[3] = ChannelTime(delay=0.0, time=4.0)
    step2.update_total_time()
    seq.steps.append(step1)
    seq.steps.append(step2)
    seq.last = len(seq.steps)

    old_lvls = np.zeros(10, dtype=np.float64)
    old_lvls[1] = 1.0  # ch 2 starts at 1.0
    next_lvls = np.zeros(10, dtype=np.float64)
    next_lvls[0] = 1.0  # ch 1 attacks 0 -> 1
    next_lvls[2] = 1.0  # ch 3 attacks 0 -> 1

    # At t = 2000ms: Part 2 is still in 2s delay (ch1=0, ch2=1), ch3 is halfway (0.5)
    lvls_b = app.crossfade._calculate_scale_b(2000.0, step2, old_lvls, next_lvls)
    lvls_a = app.crossfade._calculate_scale_a(2000.0, step2, old_lvls, next_lvls)
    assert lvls_b[0] == pytest.approx(0.0)
    assert lvls_a[1] == pytest.approx(1.0)
    assert lvls_b[2] == pytest.approx(0.5)

    # At t = 7000ms: Part 2 is 5s into its 10s fade (0.5); ch3 already reached 1.0
    lvls_b2 = app.crossfade._calculate_scale_b(7000.0, step2, old_lvls, next_lvls)
    lvls_a2 = app.crossfade._calculate_scale_a(7000.0, step2, old_lvls, next_lvls)
    assert lvls_b2[0] == pytest.approx(0.5)
    assert lvls_a2[1] == pytest.approx(0.5)
    assert lvls_b2[2] == pytest.approx(1.0)


def test_cue_part_actions_undo_redo_and_cli() -> None:
    """Test step.part.* actions (undo/redo) and Eos CLI syntax."""
    app = CoreApplication(MagicMock())
    seq = app.lightshow.main_playback
    cue = Cue(1, 62.0, {1: 1.0, 2: 1.0, 3: 1.0})
    step = Step(1.0, cue, time_in=20.0, time_out=20.0, delay_in=2.0, delay_out=2.0)
    seq.steps.append(step)
    seq.last = len(seq.steps)

    # CLI: CUE 62 PART 2 TIME 15 DELAY 4 LABEL "PAR milieu"
    ok, _msg = _run_cli(app, 'CUE 62 PART 2 TIME 15 DELAY 4 LABEL "PAR milieu"')
    assert ok
    assert 2 in step.parts
    assert step.parts[2].label == "PAR milieu"
    assert step.parts[2].time_in == pytest.approx(15.0)
    assert step.parts[2].delay_in == pytest.approx(4.0)

    # CLI: RECORD CUE 62 PART 2 assigns selected channels
    app.selected_channels = [1, 2]
    ok, _msg = _run_cli(app, "RECORD CUE 62 PART 2")
    assert ok
    assert set(step.parts[2].channels.keys()) == {1, 2}

    # Undo channel assignment restores empty Part 2 channels
    app.history.undo()
    assert not step.parts[2].channels
    app.history.redo()
    assert set(step.parts[2].channels.keys()) == {1, 2}

    # CLI: DELETE CUE 62 PART 2 + Undo
    ok, _msg = _run_cli(app, "DELETE CUE 62 PART 2")
    assert ok
    assert 2 not in step.parts
    app.history.undo()
    assert 2 in step.parts
    assert set(step.parts[2].channels.keys()) == {1, 2}


def test_cue_parts_olc_and_ascii_roundtrip(tmp_path: pathlib.Path) -> None:
    """Verify Cue Parts survive both .olc JSON and .asc USITT ASCII roundtrips."""
    ls = LightShow()
    cue = Cue(1, 62.0, {1: 0.5, 2: 0.8, 10: 1.0})
    step = Step(1.0, cue, time_in=20.0, time_out=20.0, delay_in=2.0, delay_out=2.0)
    step.text = "Horace"
    step.parts[1] = CuePart(
        part_number=1,
        label="PAR face",
        time_in=20.0,
        time_out=20.0,
        delay_in=2.0,
        delay_out=2.0,
        channels={1: set()},
    )
    step.parts[2] = CuePart(
        part_number=2,
        label="PC",
        time_in=17.0,
        time_out=17.0,
        delay_in=4.0,
        delay_out=4.0,
        channels={2: set(), 10: set()},
    )
    step.update_total_time()
    ls.main_playback.steps.append(step)
    ls.main_playback.last = len(ls.main_playback.steps)

    # 1. .olc roundtrip
    olc_path = tmp_path / "parts_test.olc"
    OlcWriter(olc_path, ls).write()
    ls_olc = LightShow()
    ImportFile(ls_olc, olc_path, FileType.OLC).parse_sync()
    restored_olc = next(
        s for s in ls_olc.main_playback.steps if s.cue and s.cue.number == 62.0
    )
    assert set(restored_olc.parts.keys()) == {1, 2}
    assert restored_olc.parts[1].label == "PAR face"
    assert restored_olc.parts[2].label == "PC"
    assert restored_olc.parts[2].time_in == pytest.approx(17.0)
    assert set(restored_olc.parts[2].channels.keys()) == {2, 10}

    # 2. .asc roundtrip
    asc_path = tmp_path / "parts_test.asc"
    AsciiWriter(asc_path, ls).write()
    ls_asc = LightShow()
    ImportFile(ls_asc, asc_path, FileType.ASCII).parse_sync()
    restored_asc = next(
        s for s in ls_asc.main_playback.steps if s.cue and s.cue.number == 62.0
    )
    assert set(restored_asc.parts.keys()) == {1, 2}
    assert restored_asc.parts[1].label == "PAR face"
    assert restored_asc.parts[2].label == "PC"
    assert restored_asc.parts[2].delay_in == pytest.approx(4.0)
    assert set(restored_asc.parts[2].channels.keys()) == {2, 10}


def test_edf_real_esf3d_and_asc_parts_parity() -> None:
    """On EDF showfile (if present), Cue 62 imports 6 named Parts & 0 channel_time."""
    esf = pathlib.Path(
        "work/Conduites Eos/"
        "EDF- AGEN DUCOURNEAU - 17 NOVEMBRE 2026 2026-11-17 22-13-10.esf3d"
    )
    asc = pathlib.Path("work/Conduites Eos/EDF- AGEN DUCOURNEAU - 17 NOVEMBRE 2026.asc")
    if not esf.exists() or not asc.exists():
        pytest.skip("EDF real showfiles not present")

    results = {}
    for key, path, ftype in (
        ("esf3d", esf, FileType.ESF3D),
        ("asc", asc, FileType.ASCII),
    ):
        ls = LightShow()
        imp = ImportFile(ls, str(path), ftype)
        imp.parser.read_sync()
        steps = imp.data.data["sequences"][1]["steps"]
        cue62 = next(s for s in steps.values() if s.get("cue") == 62.0)
        assert not cue62.get("channel_time")
        results[key] = {
            pnum: (p["label"], p["delay_in"], p["time_in"], len(p["channels"]))
            for pnum, p in sorted(cue62["parts"].items())
        }

    assert results["esf3d"] == results["asc"]
    assert len(results["esf3d"]) == 6
    assert results["esf3d"][1] == ("PAR face cour", 2.0, 20.0, 15)
    assert results["esf3d"][6] == ("PC", 0.0, 20.0, 36)
    assert results["esf3d"][7] == ("Faces", 0.0, 17.0, 11)


def test_sync_resolved_effects_respects_cue_part_and_discrete_times() -> None:
    """Effects in a Cue Part use Part fade times (discrete channel_time wins)."""
    import types
    import typing

    from olc.show.sequence_threads import _sync_resolved_effects

    step = Step(1.0, Cue(1, 2.0, {1: 1.0, 2: 0.0, 3: 0.0}), time_in=5.0, time_out=5.0)
    step.parts[2] = CuePart(
        part_number=2,
        label="FX Part",
        time_in=8.0,
        time_out=12.0,
        channels={1: set(), 2: set(), 3: set()},
    )
    step.channel_time[3] = ChannelTime(delay=0.0, time=1.5)

    started: list[tuple[float, list[int], float]] = []
    stopped: list[tuple[list[int] | None, float]] = []

    class _FakeEffEng:
        def get_active_instances(self) -> list[object]:
            return [types.SimpleNamespace(effect_number=10.0, channels=[2, 3])]

        def stop_effect(
            self,
            *,
            effect_number: float | None = None,  # noqa: ARG002
            channels: list[int] | None = None,
            fade_out: float = 0.0,
        ) -> None:
            stopped.append((channels, fade_out))

        def start_effect(
            self,
            fx_id: float,
            channels: list[int],
            *,
            fade_in: float = 0.0,
            **_kw: object,
        ) -> None:
            started.append((fx_id, channels, fade_in))

    fake_app = types.SimpleNamespace(effects_engine=_FakeEffEng(), live_state=None)
    resolved = types.SimpleNamespace(effect_refs={1: {"effect": 20.0}})

    _sync_resolved_effects(
        typing.cast("CoreApplication", fake_app),
        resolved,
        fade_time=5.0,
        fade_out_time=5.0,
        channel_time=step.channel_time,
        step=step,
    )

    assert started == [(20.0, [1], 8.0)]
    assert ([2], 12.0) in stopped
    assert ([3], 1.5) in stopped


def test_eos_per_parameter_cue_part_assignment() -> None:
    """Verify _parse_eos_channel_params tracks per-parameter Part splits on one ch."""
    from olc.files.eos.parser import _parse_eos_channel_params

    # Channel 10: pid 1 (Intens) in Part 1 (no tag), pid 2 (Pan) + flat pid 3 (Tilt)
    # in Part 2 (v2[4] == 2), pid 4 (Red) in Part 3 (v2[4] == 3).
    ch_obj: list[object] = [
        "OBJ",
        0,
        3,
        1,
        [
            "OBJ",
            0,
            ["OBJ", 0, None, None, None, None, 1, None, None, None, ["OBJ", 0, 100]],
        ],
        0,
        2,
        [
            "OBJ",
            0,
            ["OBJ", 0, None, None, 2, None, 2, None, None, None, ["OBJ", 0, 45]],
        ],
        1,
        3,
        -30,
        4,
        [
            "OBJ",
            0,
            ["OBJ", 0, None, None, 3, None, 4, None, None, None, ["OBJ", 0, 80]],
        ],
        0,
        ["OBJ", 1, 10, 0, 0],
    ]
    param_parts: dict[int, int] = {}
    raw = _parse_eos_channel_params(ch_obj, 10, param_parts_out=param_parts)
    assert set(raw.keys()) == {1, 2, 3, 4}
    assert 1 not in param_parts  # Part 1 default
    assert param_parts[2] == 2
    assert param_parts[3] == 2
    assert param_parts[4] == 3


def test_ascii_per_parameter_cue_part_assignment(tmp_path: pathlib.Path) -> None:
    """In .asc, $$Param in Part 2 only claims those parameters, keeping Intens in P1."""
    asc = tmp_path / "split_parts.asc"
    asc.write_text(
        """Ident 3:0
Manufacturer ETC
Console Eos
$ParamType 1 1 Intens
$ParamType 2 2 Pan
$ParamType 3 2 Tilt
$CueList 1
Cue 1 1
   Part 1
   $$Text Intens
   Up 5
   Chan 10@Hff
   Part 2
   $$Text Position
   Up 12 2
   $$Param 10 2@32768 3@32768
   Text Split Move
EndData
""",
        encoding="utf-8",
    )
    ls = LightShow()
    ImportFile(ls, asc, FileType.ASCII).parse_sync()
    step = next(s for s in ls.main_playback.steps if s.cue and s.cue.number == 1.0)
    assert step.text == "Split Move"
    assert step.parts[2].label == "Position"
    assert step.parts[2].channels[10] == {"pan", "tilt"}
    # Intensity stays in Part 1 (5s), while Pan/Tilt use Part 2 (delay 2s, time 12s)
    assert step.get_effective_timing_for(10, "intensity") == (0.0, 5.0, 0)
    assert step.get_effective_timing_for(10, "pan") == (2.0, 12.0, 0)
    assert step.get_effective_timing_for(10, "tilt") == (2.0, 12.0, 0)


def test_step_channel_snapshot_exposes_part_badge_number() -> None:
    """build_step_channel_snapshot sets part_number for channels assigned to Parts."""
    from olc.core.channel_snapshot import build_step_channel_snapshot

    ls = LightShow()
    cue = Cue(1, 1.0, {1: 1.0, 2: 1.0, 3: 1.0})
    step = Step(1.0, cue, time_in=5.0, time_out=5.0)
    step.parts[1] = CuePart(part_number=1, label="Main", channels={1: set()})
    step.parts[6] = CuePart(part_number=6, label="PC", channels={2: set()})
    ls.main_playback.steps.append(step)
    ls.main_playback.last = len(ls.main_playback.steps)
    step_idx = len(ls.main_playback.steps) - 1

    snap1 = build_step_channel_snapshot(ls, ls.main_playback, step_idx, 1)
    snap2 = build_step_channel_snapshot(ls, ls.main_playback, step_idx, 2)
    snap3 = build_step_channel_snapshot(ls, ls.main_playback, step_idx, 3)
    assert snap1.part_number == 1
    assert snap2.part_number == 6
    assert snap3.part_number is None
