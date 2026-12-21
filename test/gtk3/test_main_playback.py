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
"""GUI behavior tests for MainPlaybackView."""

from __future__ import annotations

import gi
import pytest

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # noqa: E402

from olc.gtk3.application import Application  # noqa: E402
from olc.gtk3.sequence import format_step_tooltip  # noqa: E402

from test.gtk3.conftest import process_events  # noqa: E402 # isort: skip # pylint: disable=wrong-import-order

pytestmark = pytest.mark.gui


def test_main_playback_enriched_columns_and_live_updates(app_gui: Application) -> None:
    """Verify IFCB timings, FX, Flags, Total, Link, Notes and EventBridge updates."""
    assert app_gui.window is not None
    playback = app_gui.window.playback
    expected_titles = [
        "Step",
        "Cue",
        "Text",
        "Wait",
        "Delay Out",
        "Out",
        "Delay In",
        "In",
        "Channel Time",
        "Pos",
        "Color",
        "Beam",
        "FX",
        "Flags",
        "Total",
        "Link",
        "Curve",
        "Notes",
    ]
    assert [c.get_title() for c in playback.treeview1.get_columns()] == expected_titles
    assert [c.get_title() for c in playback.treeview2.get_columns()] == expected_titles

    scroll1 = playback.treeview1.get_parent()
    scroll2 = playback.treeview2.get_parent()
    assert isinstance(scroll1, Gtk.ScrolledWindow)
    assert isinstance(scroll2, Gtk.ScrolledWindow)
    assert scroll1.get_policy()[0] == Gtk.PolicyType.EXTERNAL
    assert scroll2.get_policy()[0] == Gtk.PolicyType.AUTOMATIC
    assert scroll1.get_hadjustment() is scroll2.get_hadjustment()
    assert [c.get_fixed_width() for c in playback.treeview1.get_columns()] == [
        c.get_fixed_width() for c in playback.treeview2.get_columns()
    ]
    assert all(
        c.get_sizing() == Gtk.TreeViewColumnSizing.FIXED
        for c in playback.treeview1.get_columns()
    )

    app_gui.core.action_registry.execute("sequence.insert_step", 1.0, 1, 1.0, {1: 255})
    step = app_gui.core.lightshow.main_playback.steps[1]
    assert step.cue is not None
    step.cue.execute_preset = 7.0
    step.cue.effect_refs = {1: [{"effect": 3.0}]}

    app_gui.core.action_registry.execute(
        "step.update_times",
        1.0,
        1,
        delay_position=2.0,
        time_position=4.0,
        time_color=1.5,
    )
    app_gui.core.action_registry.execute("cue.set_block", 1.0, True, 1)
    app_gui.core.action_registry.execute("cue.set_int_block", 1.0, True, 1)
    app_gui.core.action_registry.execute("cue.set_assert", 1.0, True, 1)
    app_gui.core.action_registry.execute("cue.set_notes", 1.0, "Blackout on beat", 1)
    app_gui.core.action_registry.execute("step.set_link", 1.0, 1, 1.0, 2)
    app_gui.core.action_registry.execute("step.set_curve", 1.0, 1, 1)
    process_events()

    # Rows 0 and 1 are sentinels, row 2 is step 0, row 3 is step 1
    row = playback.cues_liststore1[3]
    assert row[1] == "1.0"
    assert row[12] == "2/4"
    assert row[13] == "1.5"
    assert row[14] == ""
    assert row[15] == "FX 3"
    assert row[16] == "B IB A"
    assert row[17] == "6"
    assert row[18] == "P7 → Q1 ×2"
    assert row[19] == "Blackout on beat"
    assert row[21] is True
    assert row[22] == "C1"

    # Tooltips helper covers Pos, Flags, Link, Curve, and Notes
    assert format_step_tooltip(step, "Pos") == "Pos — Delay: 2  Time: 4"
    assert (
        format_step_tooltip(step, "Flags")
        == "Block (B), Intensity Block (IB), Assert (A)"
    )
    assert format_step_tooltip(step, "Link") == "Preset P7\nLink → Cue 1 (2 loops)"
    assert format_step_tooltip(step, "Curve", app_gui.core.lightshow) is not None
    assert format_step_tooltip(step, "Notes") == "Blackout on beat"

    # Real-time IFCB and Total countdown during crossfade (position 0 -> step 1)
    # Pos: delay=2s, fade=4s; Color: fade=1.5s; Beam: inherited (''); Total: 6s
    playback.show_timeleft(1000.0)
    assert row[12] == "1/4"
    assert row[13] == "0.5"
    assert row[14] == ""
    assert row[17] == "5"

    playback.show_timeleft(3000.0)
    assert row[12] == "0/3"
    assert row[13] == "0"
    assert row[14] == ""
    assert row[17] == "3"

    playback.show_timeleft(6000.0)
    assert row[12] == "0/0"
    assert row[13] == "0"
    assert row[17] == "0"

    # Restored after transition completes
    playback.display_times()
    assert row[12] == "2/4"
    assert row[13] == "1.5"
    assert row[14] == ""
    assert row[17] == "6"


def test_channel_time_grouping_and_tooltip() -> None:
    """Grouped channel times format compact ranges and single channels cleanly."""
    from olc.show.channel_time import (
        ChannelTime,
        format_channel_ranges,
        group_channel_times,
    )
    from olc.show.step import Step

    assert format_channel_ranges([1, 2, 3, 6, 7, 10]) == "1-3, 6-7, 10"
    assert format_channel_ranges([1, 3, 5, 7], max_groups=2) == "1, 3, ..."

    ct: dict[int, ChannelTime] = {}
    for ch in range(1, 37):
        ct[ch] = ChannelTime(delay=0.0, time=20.0)
    for ch in (43, 47, 48, 87, 91, 92):
        ct[ch] = ChannelTime(delay=4.0, time=20.0)
    ct[161] = ChannelTime(delay=0.0, time=0.1)

    groups = group_channel_times(ct)
    assert len(groups) == 3
    assert groups[0] == (0.0, 0.1, [161])
    assert groups[1][0:2] == (0.0, 20.0)
    assert len(groups[1][2]) == 36
    assert groups[2] == (4.0, 20.0, [43, 47, 48, 87, 91, 92])

    step = Step(channel_time=ct)
    tooltip = format_step_tooltip(step, "Channel Time")
    assert tooltip is not None
    lines = tooltip.splitlines()
    assert len(lines) == 3
    assert lines[0] == "Ch 161: 0.1s"
    assert lines[1] == "20s (36 ch): 1-36"
    assert lines[2] == "4/20s (6 ch): 43, 47-48, 87, 91-92"


def test_sequential_grouped_channel_time_height(app_gui: Application) -> None:
    """SequentialWidget reserves height per timing group, not per channel."""
    from olc.show.channel_time import ChannelTime

    assert app_gui.window is not None
    ct: dict[int, ChannelTime] = {
        ch: ChannelTime(delay=0.0, time=20.0) for ch in range(1, 37)
    }
    ct[161] = ChannelTime(delay=0.0, time=0.1)
    seq_widget = app_gui.window.playback.sequential
    seq_widget.channel_time = ct
    assert len(seq_widget._grouped_channel_times()) == 2
    assert seq_widget._channel_time_band_height() == 24
