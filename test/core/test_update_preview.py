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
"""Unit tests for headless EOS-style UPDATE preview and execution."""

from __future__ import annotations

from unittest.mock import MagicMock

import pytest

from olc.actions import register_all_actions
from olc.core.app import CoreApplication
from olc.core.parser.executor import CommandExecutor
from olc.core.parser.parser import CommandParser
from olc.core.update_preview import (
    UpdateOptions,
    build_update_plan,
    execute_update_plan,
    is_update_command,
)
from olc.show.cue import Cue
from olc.show.group import Group
from olc.show.palette import Palette, PaletteCategory
from olc.show.step import Step


def _make_app() -> tuple[CoreApplication, list[float]]:
    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app = CoreApplication(settings)
    register_all_actions(app.action_registry)
    user_levels = [0.0] * 512
    backend = MagicMock()
    backend.dmx = MagicMock()
    backend.dmx.levels = {"user": user_levels}
    app.backend = backend
    return app, user_levels


def test_is_update_command_detection() -> None:
    """Detect bare UPDATE, targeted UPDATE, and selection-prefixed UPDATE."""
    assert is_update_command("UPDATE")
    assert is_update_command("update preset 1")
    assert is_update_command("1 THRU 4 UPDATE GROUP 2")
    assert not is_update_command("RECORD CUE 1")
    assert not is_update_command("GROUP PRESET 1")


def test_build_update_plan_for_cue_refs_cascade_and_group() -> None:
    """Bare UPDATE summarizes active cue, referenced preset, and cascade cues."""
    app, user_levels = _make_app()
    ls = app.lightshow
    ls.palettes.add(
        Palette(
            category=PaletteCategory.PRESET,
            number=1.0,
            text="Face",
            channels={1: 0.5},
        )
    )
    cue1 = Cue(
        1,
        1.0,
        {1: 128.0, 2: 100.0},
        text="Intro",
        palette_refs={1: {"intensity": ("preset", 1.0)}},
    )
    cue2 = Cue(
        1,
        2.0,
        {1: 128.0},
        text="Scene 2",
        palette_refs={1: {"intensity": ("preset", 1.0)}},
    )
    ls.main_playback.steps.append(Step(1, cue=cue1))
    ls.main_playback.steps.append(Step(1, cue=cue2))
    ls.main_playback.position = len(ls.main_playback.steps) - 2
    ls.groups.add(Group(1.0, [1, 2], text="Front"))

    # Manual intensity changes on ch 1 (in Preset 1) and ch 2 (cue-only)
    user_levels[0] = 255.0
    user_levels[1] = 200.0

    plan = build_update_plan(app, "UPDATE")
    assert len(plan.targets) == 2
    preset_t = next(t for t in plan.targets if t.kind == "preset")
    cue_t = next(t for t in plan.targets if t.kind == "cue")

    assert "Preset 1" in preset_t.label
    assert preset_t.channels == [1]
    assert preset_t.cascade_cues == ["1/1", "1/2"]
    assert cue_t.channels == [1, 2]
    assert cue_t.diffs[0].old_value == "50%"
    assert cue_t.diffs[0].new_value == "100%"

    # Targeted UPDATE PRESET 1
    p_plan = build_update_plan(app, "UPDATE PRESET 1")
    assert len(p_plan.targets) == 1
    assert p_plan.targets[0].kind == "preset"
    assert p_plan.targets[0].cascade_cues == ["1/1", "1/2"]

    # Targeted UPDATE GROUP 1
    app.selected_channels = [1, 2, 3]
    g_plan = build_update_plan(app, "UPDATE GROUP 1")
    assert len(g_plan.targets) == 1
    assert g_plan.targets[0].kind == "group"
    assert any(
        d.channel == 3 and d.new_value == "Added" for d in g_plan.targets[0].diffs
    )


def test_execute_update_plan_make_absolute_and_cue_only() -> None:
    """Make Absolute breaks cue palette_refs; Cue Only protects Cue N+1."""
    app, user_levels = _make_app()
    ls = app.lightshow
    ls.main_playback.tracking_mode = True
    ls.palettes.add(
        Palette(
            category=PaletteCategory.PRESET,
            number=1.0,
            text="Base",
            channels={1: 0.5},
        )
    )
    cue1 = Cue(
        1,
        1.0,
        {1: 128.0, 2: 50.0},
        palette_refs={1: {"intensity": ("preset", 1.0)}},
    )
    cue2 = Cue(1, 2.0, {3: 200.0})
    ls.main_playback.steps.append(Step(1, cue=cue1))
    ls.main_playback.steps.append(Step(1, cue=cue2))
    ls.main_playback.position = len(ls.main_playback.steps) - 2

    user_levels[0] = 255.0
    user_levels[1] = 180.0

    opts = UpdateOptions(cue_only=True, make_absolute=True)
    app.update_options = opts
    plan = build_update_plan(app, "UPDATE", options=opts)
    preset_t = next(t for t in plan.targets if t.kind == "preset")
    assert preset_t.selected is False

    res = CommandExecutor(app).execute(CommandParser().parse("UPDATE"))
    assert res.success
    # Cue 1 updated with new values & broken ref on ch 1
    assert cue1.channels[1] == pytest.approx(255.0)
    assert cue1.channels[2] == pytest.approx(180.0)
    assert 1 not in cue1.palette_refs
    # Preset 1 untouched
    preset1 = ls.palettes.get("preset", 1.0)
    assert preset1 is not None
    assert preset1.channels[1] == pytest.approx(0.5)
    # Cue 2 protected by Cue Only (keeps old Cue 1 values)
    assert cue2.channels[1] == pytest.approx(128.0)
    assert cue2.channels[2] == pytest.approx(50.0)


def test_execute_update_plan_update_refs_cascades_to_preset() -> None:
    """Default Update Refs updates both the referenced Preset and the Cue."""
    app, user_levels = _make_app()
    ls = app.lightshow
    ls.palettes.add(
        Palette(
            category=PaletteCategory.PRESET,
            number=1.0,
            text="Base",
            channels={1: 0.5},
        )
    )
    cue1 = Cue(
        1,
        1.0,
        {1: 128.0},
        palette_refs={1: {"intensity": ("preset", 1.0)}},
    )
    ls.main_playback.steps.append(Step(1, cue=cue1))
    ls.main_playback.position = len(ls.main_playback.steps) - 1

    user_levels[0] = 255.0
    opts = UpdateOptions()
    plan = build_update_plan(app, "UPDATE", options=opts)
    ok, msg = execute_update_plan(app, plan, opts)
    assert ok
    assert "Preset 1" in msg
    preset1 = ls.palettes.get("preset", 1.0)
    assert preset1 is not None
    assert preset1.channels[1] == pytest.approx(1.0)


def test_group_preset_modify_tilt_then_update_targets_only_preset_tilt() -> None:
    """GROUP PRESET 100 -> change tilt -> UPDATE targets Preset 100 (tilt only)."""
    from olc.devices.channel import Channel, ChannelType  # noqa: PLC0415
    from olc.devices.device import FixtureType, LightingDevice  # noqa: PLC0415

    app, _user_levels = _make_app()
    ls = app.lightshow
    dev = LightingDevice(
        fixture_id=1,
        label="Spot 1",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, universe=1, address=1),
            Channel(
                ChannelType.PAN,
                universe=1,
                address=2,
                physical_min=-135.0,
                physical_max=135.0,
            ),
            Channel(
                ChannelType.TILT,
                universe=1,
                address=3,
                physical_min=-135.0,
                physical_max=135.0,
            ),
        ],
    )
    ls.patch.devices[1] = dev
    ls.palettes.add(
        Palette(
            category=PaletteCategory.PRESET,
            number=100.0,
            text="Look 100",
            channels={1: 1.0},
            device_values={1: {"pan": 10.0, "tilt": 20.0}},
        )
    )

    executor = CommandExecutor(app)
    parser = CommandParser()
    res_rec = executor.execute(parser.parse("GROUP PRESET 100 PRESET 100"))
    assert res_rec.success

    # Simulate user moving only tilt on ch 1 from 20° to 35°
    dev.set_tilt_degrees(35.0)
    app.device_mixer.set_layer_values("user", 1, {"tilt": 35.0})
    app.live_state.mark_manual_params(1, ["tilt"], break_refs=True)

    plan = build_update_plan(app, "UPDATE")
    assert len(plan.targets) == 1
    t = plan.targets[0]
    assert t.kind == "preset"
    assert "Preset 100" in t.label
    assert [d.param for d in t.diffs] == ["tilt"]
    assert float(t.diffs[0].old_value) == pytest.approx(20.0, abs=0.2)
    assert float(t.diffs[0].new_value) == pytest.approx(35.0, abs=1.2)

    res_upd = executor.execute(parser.parse("UPDATE"))
    assert res_upd.success
    p100 = ls.palettes.get("preset", 100.0)
    assert p100 is not None
    assert p100.device_values[1]["tilt"] == pytest.approx(35.0, abs=1.2)
    assert p100.device_values[1]["pan"] == pytest.approx(10.0, abs=0.2)
    assert app.live_state.get_modified_refs(1) == {}
