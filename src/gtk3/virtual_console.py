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
# pylint: disable=too-many-lines
from __future__ import annotations

import threading
import typing
from gettext import gettext as _

from gi.repository import Gdk, GLib, Gtk, Pango

from olc.core.commandline import (
    apply_console_keyword,
    toggle_patch_keyword,
    trailing_patch_keyword,
)
from olc.core.edit_context import EditContext
from olc.core.parser.highlighter import highlight_commandline_markup
from olc.core.parser.tokens import TokenType
from olc.gtk3.widgets.button import ButtonWidget
from olc.gtk3.widgets.controller import ControllerWidget
from olc.gtk3.widgets.fader import FaderScribbleStrip, FaderWidget
from olc.gtk3.widgets.flash import FlashWidget
from olc.gtk3.widgets.go import GoWidget
from olc.gtk3.widgets.knob import KnobWidget
from olc.gtk3.widgets.pause import PauseWidget
from olc.gtk3.widgets.toggle import ToggleWidget
from olc.show.fader import (
    Fader,
    FaderChannels,
    FaderEffect,
    FaderEffectMaster,
    FaderMain,
    FaderPreset,
    FaderSequence,
    fader_level_to_centered_scale,
    fader_level_to_rate_scale,
    fader_level_to_speed_bpm,
    rate_scale_to_fader_level,
    speed_bpm_to_fader_level,
)
from olc.show.independent import IndependentType

if typing.TYPE_CHECKING:
    from olc.core.commandline import CoreCommandLine
    from olc.gtk3.application import Application


def _fader_visual_style(fader: Fader) -> tuple[tuple[float, float, float], bool, bool]:
    """Return *(accent_rgb, is_empty, center_detent)* for a logical Fader."""
    has_channels = bool(getattr(fader, "channels", None))
    has_contents = getattr(fader, "contents", None) is not None
    is_empty = (
        not fader.text
        and not has_contents
        and not has_channels
        and not isinstance(fader, (FaderMain, FaderEffectMaster))
    )
    if is_empty:
        return (0.28, 0.28, 0.30), True, False
    if isinstance(fader, FaderMain):
        return (0.88, 0.68, 0.18), False, False
    if getattr(fader, "inhibitive", False):
        return (0.85, 0.22, 0.22), False, False
    if isinstance(fader, FaderSequence):
        return (0.22, 0.72, 0.36), False, False
    if isinstance(fader, FaderEffect):
        return (0.76, 0.28, 0.78), False, bool(getattr(fader, "modifier_only", False))
    if isinstance(fader, FaderEffectMaster):
        return (0.18, 0.68, 0.82), False, fader.master_kind == "rate"
    if isinstance(fader, FaderPreset):
        return (0.90, 0.56, 0.16), False, False
    if isinstance(fader, FaderChannels):
        return (0.26, 0.52, 0.88), False, False
    return (0.55, 0.55, 0.60), False, False


def _is_sequence_paused(seq: typing.Any) -> bool:  # noqa: ANN401
    """Return True if *seq* currently has a paused transition thread."""
    if not getattr(seq, "on_go", False):
        return False
    thread = getattr(seq, "thread", None)
    pause_ev = getattr(thread, "pause", None) if thread is not None else None
    return pause_ev is not None and not pause_ev.is_set()


def _format_fader_badges(fader: Fader) -> list[str]:
    """Return compact protection/mode badge strings for a fader strip."""
    badges: list[str] = []
    if (
        isinstance(fader, FaderSequence)
        and fader.contents is not None
        and _is_sequence_paused(fader.contents)
    ):
        badges.append("PAUSED")
    if getattr(fader, "solo_mode", False):
        badges.append("SOLO")
    if getattr(fader, "inhibitive", False):
        badges.append("INHIB")
    if getattr(fader, "exempt_grand_master", False):
        badges.append("GM")
    if getattr(fader, "locked", False):
        badges.append("LOCK")
    return badges


def _make_section(title: str, child: Gtk.Widget) -> Gtk.Box:
    """Wrap *child* in a titled console section box with a subtle header."""
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3)
    lbl = Gtk.Label()
    escaped_title = GLib.markup_escape_text(title)
    lbl.set_markup(
        f"<span size='x-small' weight='bold' foreground='#9E9E9E'>"
        f"{escaped_title}</span>"
    )
    lbl.set_xalign(0.0)
    box.pack_start(lbl, False, False, 0)
    box.pack_start(
        Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 0
    )
    box.pack_start(child, True, True, 0)
    return box


# pylint: disable=too-many-instance-attributes
class VirtualConsoleWindow(Gtk.Window):
    """Virtual Console Window"""

    app: Application
    commandline: CoreCommandLine
    blackout: Gtk.ToggleButton
    midi: Gtk.ToggleButton
    shortcuts_toggle: Gtk.ToggleButton
    is_holding_f1: bool
    updating_blackout: bool
    updating_crossfade: bool
    updating_edit_context: bool

    # pylint: disable=too-many-statements
    def __init__(self, app: Application) -> None:
        self.app = app
        self.commandline = app.core.commandline
        self.is_holding_f1 = False
        self.updating_fader = False
        self.updating_independent = False
        self.updating_blackout = False
        self.updating_crossfade = False
        self.updating_edit_context = False
        self._suppress_button_flash: set[str] = set()

        super().__init__(title="Virtual Console")
        self.set_default_size(400, 300)

        # On close window
        self.connect("delete-event", self._close)
        self.connect("focus-out-event", self._on_focus_out)

        # Header bar
        self.header = Gtk.HeaderBar()
        self.header.set_show_close_button(True)
        self.header.props.title = "Virtual Console"
        self.set_titlebar(self.header)

        self.live_btn = Gtk.ToggleButton(label=_("Live"))
        self.live_btn.set_tooltip_text(_("Switch to Live view"))
        self.live_btn.connect("toggled", self._on_live_toggled)
        self.header.pack_start(self.live_btn)

        self.blind_btn = Gtk.ToggleButton(label=_("Blind"))
        self.blind_btn.set_tooltip_text(_("Switch to Blind / Sequences view"))
        self.blind_btn.connect("toggled", self._on_blind_toggled)
        self.header.pack_start(self.blind_btn)

        self.edit_context_label = Gtk.Label()
        self.header.pack_start(self.edit_context_label)
        self.app.core.subscribe("edit_context.changed", self._on_edit_context_changed)
        self._apply_edit_context(getattr(self.app.core, "edit_context", None))

        # Blackout toggle button
        self.blackout = Gtk.ToggleButton(label="BLACKOUT")
        self.blackout.get_style_context().add_class("olc-blackout-toggle")
        self.blackout.set_tooltip_text(_("Toggle Scenic Blackout (DBO) (Ctrl+Shift+B)"))
        self.blackout.connect("toggled", self._on_blackout_toggled)
        self.header.pack_start(self.blackout)

        # Park alert indicator button
        self.park_indicator = Gtk.Button(label="PARK")
        self.park_indicator.get_style_context().add_class("olc-park-indicator")
        self.park_indicator.set_tooltip_text(
            "Parked channels or addresses active. Click to unpark all."
        )
        self.park_indicator.set_no_show_all(True)
        self.park_indicator.set_visible(False)
        self.park_indicator.connect("clicked", self._on_park_indicator_clicked)
        self.header.pack_start(self.park_indicator)

        self.midi = Gtk.ToggleButton(label="MIDI")
        self.midi.get_style_context().add_class("olc-midi-toggle")
        self.midi.connect("toggled", self._on_button_toggled, "MIDI")
        self.header.pack_end(self.midi)

        # Keyboard shortcuts toggle button
        self.shortcuts_toggle = Gtk.ToggleButton(label="⌨")
        self.shortcuts_toggle.get_style_context().add_class("olc-shortcuts-toggle")
        self.shortcuts_toggle.set_tooltip_text(
            "Afficher les raccourcis clavier (ou maintenir F1)"
        )
        self.shortcuts_toggle.connect("toggled", self._on_shortcuts_toggled)
        self.header.pack_end(self.shortcuts_toggle)

        # Initial blackout display state
        initial_blackout = bool(getattr(self.app.core, "blackout_active", False))
        self.update_blackout_display(initial_blackout)

        # Zone 1: Keypad & Intensity (4x7)
        self.num_pad = Gtk.Grid()
        self.num_pad.set_row_spacing(2)
        self.num_pad.set_column_spacing(2)
        self.channel = ButtonWidget(
            label="Channel", text="channel", shortcut_text="C", role="target"
        )
        self.channel.connect("clicked", self._on_channel)
        self.group = ButtonWidget(
            label="Group", text="group", shortcut_text="G", role="target"
        )
        self.group.connect("clicked", self._on_group)
        self.address = ButtonWidget(
            label="Address", text="address", shortcut_text="⇧D", role="target"
        )
        self.address.connect("clicked", self._on_address)
        self.thru = ButtonWidget(label="Thru", text="thru", shortcut_text="T")
        self.thru.connect("clicked", self._on_thru)

        self.seven = ButtonWidget(
            label="7", text="number_7", shortcut_text="7", role="numpad"
        )
        self.seven.connect("clicked", self._on_7)
        self.eight = ButtonWidget(
            label="8", text="number_8", shortcut_text="8", role="numpad"
        )
        self.eight.connect("clicked", self._on_8)
        self.nine = ButtonWidget(
            label="9", text="number_9", shortcut_text="9", role="numpad"
        )
        self.nine.connect("clicked", self._on_9)
        self.plus = ButtonWidget(label="+", text="plus", shortcut_text="+")
        self.plus.connect("clicked", self._on_plus)

        self.four = ButtonWidget(
            label="4", text="number_4", shortcut_text="4", role="numpad"
        )
        self.four.connect("clicked", self._on_4)
        self.five = ButtonWidget(
            label="5", text="number_5", shortcut_text="5", role="numpad"
        )
        self.five.connect("clicked", self._on_5)
        self.six = ButtonWidget(
            label="6", text="number_6", shortcut_text="6", role="numpad"
        )
        self.six.connect("clicked", self._on_6)
        self.minus = ButtonWidget(label="-", text="minus", shortcut_text="-")
        self.minus.connect("clicked", self._on_minus)

        self.one = ButtonWidget(
            label="1", text="number_1", shortcut_text="1", role="numpad"
        )
        self.one.connect("clicked", self._on_1)
        self.two = ButtonWidget(
            label="2", text="number_2", shortcut_text="2", role="numpad"
        )
        self.two.connect("clicked", self._on_2)
        self.three = ButtonWidget(
            label="3", text="number_3", shortcut_text="3", role="numpad"
        )
        self.three.connect("clicked", self._on_3)
        self.at_level = ButtonWidget(
            label="At", text="at", shortcut_text="A", role="intensity"
        )
        self.at_level.connect("clicked", self._on_at)

        self.clear = ButtonWidget(
            label="Clear", text="clear", shortcut_text="Esc / ⇧C", role="clear"
        )
        self.clear.connect("clicked", self._on_clear)
        self.zero = ButtonWidget(
            label="0", text="number_0", shortcut_text="0", role="numpad"
        )
        self.zero.connect("clicked", self._on_zero)
        self.dot = ButtonWidget(label=".", text="dot", shortcut_text=".", role="numpad")
        self.dot.connect("clicked", self._on_dot)
        self.slash = ButtonWidget(
            label="/", text="slash", shortcut_text="/", role="numpad"
        )
        self.slash.connect("clicked", self._on_slash)

        self.backspace = ButtonWidget(
            label="⌫", text="backspace", shortcut_text="⌫", role="clear"
        )
        self.backspace.connect("clicked", self._on_backspace)
        self.full = ButtonWidget(
            label="Full", text="full", shortcut_text="F / ⇧A", role="intensity"
        )
        self.full.connect("clicked", self._on_full)
        self.enter = ButtonWidget(
            label="Enter",
            text="enter",
            shortcut_text="↵ / Ent",
            role="enter",
            width=102,
        )
        self.enter.connect("clicked", self._on_enter)

        self.out = ButtonWidget(
            label="Out",
            text="out",
            shortcut_text="O / ⇧O",
            role="intensity",
            width=102,
        )
        self.out.connect("clicked", self._on_out)
        self.percent_plus = ButtonWidget(
            label="+%", text="percent_plus", shortcut_text="^↑", role="intensity"
        )
        self.percent_plus.connect("clicked", self._on_percent_plus)
        self.percent_minus = ButtonWidget(
            label="-%", text="percent_minus", shortcut_text="^↓", role="intensity"
        )
        self.percent_minus.connect("clicked", self._on_percent_minus)

        # Attach Zone 1 (Keypad & Intensity, 4x7)
        self.num_pad.attach(self.channel, 0, 0, 1, 1)
        self.num_pad.attach(self.group, 1, 0, 1, 1)
        self.num_pad.attach(self.address, 2, 0, 1, 1)
        self.num_pad.attach(self.thru, 3, 0, 1, 1)

        self.num_pad.attach(self.seven, 0, 1, 1, 1)
        self.num_pad.attach(self.eight, 1, 1, 1, 1)
        self.num_pad.attach(self.nine, 2, 1, 1, 1)
        self.num_pad.attach(self.plus, 3, 1, 1, 1)

        self.num_pad.attach(self.four, 0, 2, 1, 1)
        self.num_pad.attach(self.five, 1, 2, 1, 1)
        self.num_pad.attach(self.six, 2, 2, 1, 1)
        self.num_pad.attach(self.minus, 3, 2, 1, 1)

        self.num_pad.attach(self.one, 0, 3, 1, 1)
        self.num_pad.attach(self.two, 1, 3, 1, 1)
        self.num_pad.attach(self.three, 2, 3, 1, 1)
        self.num_pad.attach(self.at_level, 3, 3, 1, 1)

        self.num_pad.attach(self.clear, 0, 4, 1, 1)
        self.num_pad.attach(self.zero, 1, 4, 1, 1)
        self.num_pad.attach(self.dot, 2, 4, 1, 1)
        self.num_pad.attach(self.slash, 3, 4, 1, 1)

        self.num_pad.attach(self.backspace, 0, 5, 1, 1)
        self.num_pad.attach(self.full, 1, 5, 1, 1)
        self.num_pad.attach(self.enter, 2, 5, 2, 1)

        self.num_pad.attach(self.out, 0, 6, 2, 1)
        self.num_pad.attach(self.percent_plus, 2, 6, 1, 1)
        self.num_pad.attach(self.percent_minus, 3, 6, 1, 1)

        # Zone 2: Cue, Record, Timing, System & Display (4x7)
        self.actions_pad = Gtk.Grid()
        self.actions_pad.set_row_spacing(2)
        self.actions_pad.set_column_spacing(2)
        self.cue = ButtonWidget(
            label="Cue", text="cue", shortcut_text="Q", role="target"
        )
        self.cue.connect("clicked", self._on_cue)
        self.part = ButtonWidget(
            label="Part", text="part", shortcut_text="Alt+Q", role="target"
        )
        self.part.connect("clicked", self._on_part)
        self.seq = ButtonWidget(
            label="Seq", text="seq", shortcut_text="S", role="target"
        )
        self.seq.connect("clicked", self._on_seq)
        self.independent_btn = ButtonWidget(
            label="Inde", text="independent", shortcut_text="Alt+N", role="target"
        )
        self.independent_btn.connect("clicked", self._on_independent)

        self.record = ButtonWidget(
            label="Record", text="record", shortcut_text="R / ⇧R", role="record"
        )
        self.record.connect("clicked", self._on_record)
        self.update = ButtonWidget(
            label="Update", text="update", shortcut_text="U / ⇧U", role="record"
        )
        self.update.connect("clicked", self._on_update)
        self.goto = ButtonWidget(label="Goto", text="goto", shortcut_text="⇧Q")
        self.goto.connect("clicked", self._on_goto)
        self.delete = ButtonWidget(
            label="Delete", text="delete", shortcut_text="D", role="danger"
        )
        self.delete.connect("clicked", self._on_delete)

        self.time = ButtonWidget(label="Time", text="time", shortcut_text="I")
        self.time.connect("clicked", self._on_time)
        self.delay = ButtonWidget(label="Delay", text="delay", shortcut_text="Y")
        self.delay.connect("clicked", self._on_delay)
        self.wait_btn = ButtonWidget(label="Wait", text="wait", shortcut_text="Alt+W")
        self.wait_btn.connect("clicked", self._on_wait)
        self.sneak = ButtonWidget(
            label="Sneak", text="sneak", shortcut_text="N", role="clear"
        )
        self.sneak.connect("clicked", self._on_sneak)

        self.block = ButtonWidget(label="Block", text="block", shortcut_text="B")
        self.block.connect("clicked", self._on_block)
        self.unblock = ButtonWidget(
            label="Unblock", text="unblock", shortcut_text="Alt+B"
        )
        self.unblock.connect("clicked", self._on_unblock)
        self.assert_btn = ButtonWidget(
            label="Assert", text="assert", shortcut_text="Alt+A"
        )
        self.assert_btn.connect("clicked", self._on_assert)
        self.release_btn = ButtonWidget(
            label="Release", text="release", shortcut_text="Alt+X"
        )
        self.release_btn.connect("clicked", self._on_release)

        self.park = ButtonWidget(label="Park", text="park", shortcut_text="⇧P")
        self.park.connect("clicked", self._on_park)
        self.unpark = ButtonWidget(label="Unpark", text="unpark", shortcut_text="Alt+P")
        self.unpark.connect("clicked", self._on_unpark)
        self.patch = ButtonWidget(label="Patch", text="patch", shortcut_text="P")
        self.patch.connect("clicked", self._on_patch)
        self.check = ButtonWidget(label="Check", text="check", shortcut_text="⇧K")
        self.check.connect("clicked", self._on_check)

        self.label_btn = ButtonWidget(label="Label", text="label", shortcut_text="^L")
        self.label_btn.connect("clicked", self._on_label)
        self.undo = ButtonWidget(label="Undo", text="undo", shortcut_text="^Z")
        self.undo.connect("clicked", self._on_undo)
        self.redo = ButtonWidget(label="Redo", text="redo", shortcut_text="⇧^Z")
        self.redo.connect("clicked", self._on_redo)
        self.stop_btn = ButtonWidget(
            label="Stop", text="stop", shortcut_text="Alt+S", role="clear"
        )
        self.stop_btn.connect("clicked", self._on_stop)

        self.channels_format = ButtonWidget(
            label="Format",
            text="gui.channels_format",
            shortcut_text="⇧Alt+F",
            role="display",
        )
        self.channels_format.connect("clicked", self._on_channels_format)
        self.channels_data = ButtonWidget(
            label="Data",
            text="gui.channels_data",
            shortcut_text="⇧Alt+D",
            role="display",
        )
        self.channels_data.connect("clicked", self._on_channels_data)
        self.channels_labels = ButtonWidget(
            label="Labels",
            text="gui.channels_labels",
            shortcut_text="⇧Alt+L",
            role="display",
        )
        self.channels_labels.connect("clicked", self._on_channels_labels)
        self.channels_flexi = ButtonWidget(
            label="Flexi",
            text="gui.channels_flexi",
            shortcut_text="^F",
            role="display",
        )
        self.channels_flexi.connect("clicked", self._on_channels_flexi)

        # Attach Zone 2 (Cue & System, 4x7)
        self.actions_pad.attach(self.cue, 0, 0, 1, 1)
        self.actions_pad.attach(self.part, 1, 0, 1, 1)
        self.actions_pad.attach(self.seq, 2, 0, 1, 1)
        self.actions_pad.attach(self.independent_btn, 3, 0, 1, 1)

        self.actions_pad.attach(self.record, 0, 1, 1, 1)
        self.actions_pad.attach(self.update, 1, 1, 1, 1)
        self.actions_pad.attach(self.goto, 2, 1, 1, 1)
        self.actions_pad.attach(self.delete, 3, 1, 1, 1)

        self.actions_pad.attach(self.time, 0, 2, 1, 1)
        self.actions_pad.attach(self.delay, 1, 2, 1, 1)
        self.actions_pad.attach(self.wait_btn, 2, 2, 1, 1)
        self.actions_pad.attach(self.sneak, 3, 2, 1, 1)

        self.actions_pad.attach(self.block, 0, 3, 1, 1)
        self.actions_pad.attach(self.unblock, 1, 3, 1, 1)
        self.actions_pad.attach(self.assert_btn, 2, 3, 1, 1)
        self.actions_pad.attach(self.release_btn, 3, 3, 1, 1)

        self.actions_pad.attach(self.park, 0, 4, 1, 1)
        self.actions_pad.attach(self.unpark, 1, 4, 1, 1)
        self.actions_pad.attach(self.patch, 2, 4, 1, 1)
        self.actions_pad.attach(self.check, 3, 4, 1, 1)

        self.actions_pad.attach(self.label_btn, 0, 5, 1, 1)
        self.actions_pad.attach(self.undo, 1, 5, 1, 1)
        self.actions_pad.attach(self.redo, 2, 5, 1, 1)
        self.actions_pad.attach(self.stop_btn, 3, 5, 1, 1)

        self.actions_pad.attach(self.channels_format, 0, 6, 1, 1)
        self.actions_pad.attach(self.channels_data, 1, 6, 1, 1)
        self.actions_pad.attach(self.channels_labels, 2, 6, 1, 1)
        self.actions_pad.attach(self.channels_flexi, 3, 6, 1, 1)

        # Zone 3: Attributes (IFCB), Palettes & Selection (3x7)
        self.tools_pad = Gtk.Grid()
        self.tools_pad.set_row_spacing(2)
        self.tools_pad.set_column_spacing(2)
        self.intensity = ButtonWidget(
            label="Intensity", text="intensity", shortcut_text="Alt+I", role="attr"
        )
        self.intensity.connect("clicked", self._on_intensity)
        self.position = ButtonWidget(
            label="Position", text="position", shortcut_text="⇧Alt+P", role="attr"
        )
        self.position.connect("clicked", self._on_position)
        self.focus = ButtonWidget(
            label="Focus", text="focus", shortcut_text="Alt+F", role="attr"
        )
        self.focus.connect("clicked", self._on_focus)

        self.color = ButtonWidget(
            label="Color", text="color", shortcut_text="Alt+C", role="attr"
        )
        self.color.connect("clicked", self._on_color)
        self.beam = ButtonWidget(
            label="Beam", text="beam", shortcut_text="Alt+M", role="attr"
        )
        self.beam.connect("clicked", self._on_beam)
        self.effect = ButtonWidget(
            label="Effect", text="effect", shortcut_text="Alt+E", role="attr"
        )
        self.effect.connect("clicked", self._on_effect)

        self.ip_btn = ButtonWidget(label="IP", text="ip", role="target")
        self.ip_btn.connect("clicked", self._on_ip)
        self.fp_btn = ButtonWidget(label="FP", text="fp", role="target")
        self.fp_btn.connect("clicked", self._on_fp)
        self.cp_btn = ButtonWidget(label="CP", text="cp", role="target")
        self.cp_btn.connect("clicked", self._on_cp)

        self.bp_btn = ButtonWidget(label="BP", text="bp", role="target")
        self.bp_btn.connect("clicked", self._on_bp)
        self.palette = ButtonWidget(
            label="Palette", text="palette", shortcut_text="Alt+L", role="target"
        )
        self.palette.connect("clicked", self._on_palette)
        self.preset = ButtonWidget(
            label="Preset", text="preset_key", shortcut_text="Alt+R", role="target"
        )
        self.preset.connect("clicked", self._on_preset)

        self.home = ButtonWidget(label="Home", text="home", shortcut_text="H / ⇧H")
        self.home.connect("clicked", self._on_home)
        self.locate = ButtonWidget(
            label="Locate", text="locate", shortcut_text="L / ⇧L", width=102
        )
        self.locate.connect("clicked", self._on_locate)

        self.all = ButtonWidget(label="All", text="all", shortcut_text="M")
        self.all.connect("clicked", self._on_all)
        self.odd = ButtonWidget(label="Odd", text="odd", shortcut_text="J")
        self.odd.connect("clicked", self._on_odd)
        self.even = ButtonWidget(label="Even", text="even", shortcut_text="E")
        self.even.connect("clicked", self._on_even)

        self.last_btn = ButtonWidget(
            label="Last", text="channel_last", shortcut_text="←"
        )
        self.last_btn.connect("clicked", self._on_last_channel)
        self.next_btn = ButtonWidget(
            label="Next", text="channel_next", shortcut_text="→", width=102
        )
        self.next_btn.connect("clicked", self._on_next_channel)

        # Attach Zone 3 (Attributes & Palettes, 3x7)
        self.tools_pad.attach(self.intensity, 0, 0, 1, 1)
        self.tools_pad.attach(self.position, 1, 0, 1, 1)
        self.tools_pad.attach(self.focus, 2, 0, 1, 1)

        self.tools_pad.attach(self.color, 0, 1, 1, 1)
        self.tools_pad.attach(self.beam, 1, 1, 1, 1)
        self.tools_pad.attach(self.effect, 2, 1, 1, 1)

        self.tools_pad.attach(self.ip_btn, 0, 2, 1, 1)
        self.tools_pad.attach(self.fp_btn, 1, 2, 1, 1)
        self.tools_pad.attach(self.cp_btn, 2, 2, 1, 1)

        self.tools_pad.attach(self.bp_btn, 0, 3, 1, 1)
        self.tools_pad.attach(self.palette, 1, 3, 1, 1)
        self.tools_pad.attach(self.preset, 2, 3, 1, 1)

        self.tools_pad.attach(self.home, 0, 4, 1, 1)
        self.tools_pad.attach(self.locate, 1, 4, 2, 1)

        self.tools_pad.attach(self.all, 0, 5, 1, 1)
        self.tools_pad.attach(self.odd, 1, 5, 1, 1)
        self.tools_pad.attach(self.even, 2, 5, 1, 1)

        self.tools_pad.attach(self.last_btn, 0, 6, 1, 1)
        self.tools_pad.attach(self.next_btn, 1, 6, 2, 1)

        # Navigation Pad (Up, Down, Left, Right)
        self.modify_pad = Gtk.Grid()
        # self.modify_pad.set_column_homogeneous(True)
        # self.modify_pad.set_row_homogeneous(True)
        self.up = ButtonWidget(label="^", text="up", shortcut_text="↑")
        self.up.connect("clicked", self._on_up)
        self.down = ButtonWidget(label="v", text="down", shortcut_text="↓")
        self.down.connect("clicked", self._on_down)
        self.left = ButtonWidget(label="<", text="left", shortcut_text="←")
        self.left.connect("clicked", self._on_left)
        self.right = ButtonWidget(label=">", text="right", shortcut_text="→")
        self.right.connect("clicked", self._on_right)
        self.modify_pad.attach(self.up, 1, 0, 1, 1)
        self.modify_pad.attach(self.left, 0, 1, 1, 1)
        self.modify_pad.attach(self.down, 1, 1, 1, 1)
        self.modify_pad.attach(self.right, 2, 1, 1, 1)

        # Controller for channels level
        self.wheel = ControllerWidget(text="wheel")
        self.wheel.connect("moved", self._on_wheel)
        self.wheel.connect("clicked", self._controller_clicked)

        # Crossfade
        self.crossfade_pad = Gtk.Grid()
        self.crossfade_pad.set_column_spacing(5)
        self.crossfade_pad.set_row_spacing(4)
        self.crossfade_pad.set_column_homogeneous(True)

        self.label_crossfade_a = Gtk.Label()
        self.label_crossfade_a.set_markup("<span weight='bold' size='small'>A</span>")
        self.label_crossfade_a.set_halign(Gtk.Align.CENTER)

        self.label_crossfade_b = Gtk.Label()
        self.label_crossfade_b.set_markup("<span weight='bold' size='small'>B</span>")
        self.label_crossfade_b.set_halign(Gtk.Align.CENTER)

        adjustment = Gtk.Adjustment(
            value=0,
            lower=0,
            upper=255,
            step_increment=1,
            page_increment=10,
            page_size=0,
        )
        self.scale_a = FaderWidget(
            text="crossfade_out",
            red=0.3,
            green=0.3,
            blue=0.7,
            orientation=Gtk.Orientation.VERTICAL,
            adjustment=adjustment,
            crossfade=self.app.core.crossfade,
            is_crossfade=True,
        )
        self.scale_a.set_size_request(48, -1)
        self.scale_a.led = False
        self.scale_a.connect("clicked", self._scale_clicked)
        self.scale_a.set_draw_value(False)
        self.scale_a.set_vexpand(True)
        self.scale_a.set_inverted(True)
        self.scale_a.connect("value-changed", self.scale_moved)

        adjustment = Gtk.Adjustment(
            value=0,
            lower=0,
            upper=255,
            step_increment=1,
            page_increment=10,
            page_size=0,
        )
        self.scale_b = FaderWidget(
            text="crossfade_in",
            red=0.6,
            green=0.2,
            blue=0.2,
            orientation=Gtk.Orientation.VERTICAL,
            adjustment=adjustment,
            crossfade=self.app.core.crossfade,
            is_crossfade=True,
        )
        self.scale_b.set_size_request(48, -1)
        self.scale_b.led = False
        self.scale_b.connect("clicked", self._scale_clicked)
        self.scale_b.set_draw_value(False)
        self.scale_b.set_vexpand(True)
        self.scale_b.set_inverted(True)
        self.scale_b.connect("value-changed", self.scale_moved)

        self.crossfade_pad.attach(self.label_crossfade_a, 0, 0, 1, 1)
        self.crossfade_pad.attach(self.label_crossfade_b, 1, 0, 1, 1)
        self.crossfade_pad.attach(self.scale_a, 0, 1, 1, 1)
        self.crossfade_pad.attach(self.scale_b, 1, 1, 1, 1)

        # Independents
        self.independents = Gtk.Grid()
        self.independent_widgets: list[KnobWidget | ToggleWidget] = []
        self.build_independents()

        # Go, Seq-, Seq+, Pause, Go Back
        self.go_pad = Gtk.Grid()
        self.go_button = GoWidget(shortcut_text="Space / ^G")
        self.go_button.connect("clicked", self._on_go)
        self.seq_plus = ButtonWidget(
            label="Next\nCue", text="playback.sequence_plus", shortcut_text="Alt+↓"
        )
        self.seq_plus.connect("clicked", self._on_seq_plus)
        self.seq_minus = ButtonWidget(
            label="Prev\nCue", text="playback.sequence_minus", shortcut_text="Alt+↑"
        )
        self.seq_minus.connect("clicked", self._on_seq_minus)
        self.goback = ButtonWidget(
            label="Go\nBack", text="playback.go_back", shortcut_text="^B"
        )
        self.goback.connect("clicked", self._on_go_back)
        self.pause = PauseWidget("Pause", "playback.pause", shortcut_text="^Space")
        self.pause.connect("clicked", self._on_pause)
        self.go_pad.attach(self.seq_minus, 0, 0, 1, 1)
        self.go_pad.attach(self.seq_plus, 1, 0, 1, 1)
        self.go_pad.attach(self.pause, 0, 1, 1, 1)
        self.go_pad.attach(self.goback, 1, 1, 1, 1)
        self.go_pad.attach(self.go_button, 0, 2, 2, 1)

        # Faders
        self.faders_pad = Gtk.Grid()
        self.faders_pad.set_column_spacing(4)
        self.faders_pad.set_row_spacing(3)
        self.fader_strips: list[FaderScribbleStrip] = []
        self.faders = []
        self.flashes = []
        for i in range(10):  # 10 Faders per page
            strip = FaderScribbleStrip(i + 1)
            strip.connect(
                "double-clicked",
                lambda _w, idx=i: self._on_fader_double_clicked(idx),
            )
            strip.connect(
                "context-menu",
                lambda _w, idx=i: self._on_fader_context_menu(idx),
            )
            self.fader_strips.append(strip)
            self.faders_pad.attach(strip, i, 0, 1, 1)

            adjustment = Gtk.Adjustment(
                value=0,
                lower=0,
                upper=255,
                step_increment=1,
                page_increment=10,
                page_size=0,
            )
            self.faders.append(
                FaderWidget(
                    text=f"fader_{i + 1}",
                    orientation=Gtk.Orientation.VERTICAL,
                    adjustment=adjustment,
                )
            )
            self.faders[i].set_vexpand(True)
            self.faders[i].set_halign(Gtk.Align.CENTER)
            self.faders[i].set_draw_value(False)
            self.faders[i].set_inverted(True)
            self.faders[i].connect("value-changed", self.fader_moved)
            self.faders[i].connect("clicked", self._fader_clicked)
            self.faders[i].connect(
                "double-clicked",
                lambda _w, idx=i: self._on_fader_double_clicked(idx),
            )
            self.faders[i].connect(
                "context-menu",
                lambda _w, idx=i: self._on_fader_context_menu(idx),
            )
            self.flashes.append(
                FlashWidget("", width=56, height=28, compact_flash=True)
            )
            self.flashes[i].set_halign(Gtk.Align.CENTER)
            self.flashes[i].connect("button-press-event", self._flash_on)
            self.flashes[i].connect("button-release-event", self._flash_off)
            self.flashes[i].connect("clicked", self._on_flash)
            self.faders_pad.attach(self.faders[i], i, 1, 1, 1)
            self.faders_pad.attach(self.flashes[i], i, 2, 1, 1)
            text = f"flash_{i + 1}"
            self.flashes[i].text = text

        fader_bank = self.app.core.lightshow.fader_bank
        self.fader_pages = Gtk.Grid()
        self.fader_pages.set_row_spacing(3)
        self.fader_pages.set_valign(Gtk.Align.CENTER)
        self.fader_page_plus = ButtonWidget(label="Page+", text="page_plus")
        self.fader_page_plus.connect("clicked", self._on_fader_page)
        self.fader_page_minus = ButtonWidget(label="Page-", text="page_minus")
        self.fader_page_minus.connect("clicked", self._on_fader_page)
        self.page_number = Gtk.Label(label=str(fader_bank.active_page))
        self.page_total_label = Gtk.Label(label=f"/ {len(fader_bank.faders)}")
        self.page_total_label.set_opacity(0.65)
        self.fader_pages.attach(self.fader_page_plus, 0, 0, 1, 1)
        self.fader_pages.attach(self.page_number, 0, 1, 1, 1)
        self.fader_pages.attach(self.page_total_label, 0, 2, 1, 1)
        self.fader_pages.attach(self.fader_page_minus, 0, 3, 1, 1)
        self.faders_pad.attach(self.fader_pages, 10, 0, 1, 4)

        strip_css = Gtk.CssProvider()
        strip_css.load_from_data(
            b"button { min-width: 0; min-height: 18px; "
            b"padding: 0 1px; font-size: 8px; }"
        )
        self.fader_strip_boxes: list[Gtk.Box] = []
        self.fader_buttons: list[tuple[Gtk.Button, Gtk.Button, Gtk.Button]] = []
        for i in range(10):
            strip_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=1)
            strip_box.set_homogeneous(True)
            strip_box.set_halign(Gtk.Align.CENTER)
            strip_box.set_hexpand(False)
            strip_box.set_vexpand(False)
            strip_box.set_size_request(56, 24)
            btns: list[Gtk.Button] = []
            for slot in range(3):
                btn = Gtk.Button(label="—")
                btn.get_style_context().add_provider(
                    strip_css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
                )
                btn.set_no_show_all(True)
                btn.set_visible(False)
                btn.set_sensitive(False)
                btn.connect(
                    "clicked",
                    lambda _w, idx=i, s=slot: self._on_fader_strip_button(idx, s),
                )
                strip_box.pack_start(btn, True, True, 0)
                btns.append(btn)
            self.fader_strip_boxes.append(strip_box)
            self.fader_buttons.append((btns[0], btns[1], btns[2]))
            self.faders_pad.attach(strip_box, i, 3, 1, 1)
        for fader in fader_bank.iter_page_faders():
            level = round(fader.level * 255)
            self.faders[fader.index - 1].set_value(level)
            self.refresh_fader_strip(fader.index - 1, fader)

        self._runner_sub = self._on_runner_changed_event
        self.app.core.subscribe("playback.runner_changed", self._runner_sub)
        self.app.core.subscribe("playback.main_sequence_changed", self._runner_sub)
        self.connect("destroy", self._on_vc_destroy)

        # Mirrored Command Line Readout Bar
        self.cmdline_bar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.cmdline_bar.set_margin_start(10)
        self.cmdline_bar.set_margin_end(10)
        self.cmdline_bar.set_margin_top(6)
        self.cmdline_bar.set_margin_bottom(2)
        self.cmdline_prompt_label = Gtk.Label()
        self.cmdline_bar.pack_start(self.cmdline_prompt_label, False, False, 0)
        self.cmdline_text_label = Gtk.Label()
        self.cmdline_text_label.set_xalign(0.0)
        self.cmdline_text_label.set_use_markup(True)
        self.cmdline_text_label.set_ellipsize(Pango.EllipsizeMode.START)
        self.cmdline_bar.pack_start(self.cmdline_text_label, True, True, 0)

        # Master Playback composite section (Independents + Crossfade + Go)
        playback_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        playback_box.pack_start(self.independents, False, False, 0)
        master_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        master_row.pack_start(self.crossfade_pad, False, False, 0)
        master_row.pack_start(self.go_pad, True, True, 0)
        playback_box.pack_start(master_row, True, True, 0)

        # Navigation & Intensity Wheel composite section
        nav_wheel_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        nav_wheel_box.pack_start(self.modify_pad, False, False, 0)
        nav_wheel_box.pack_start(self.wheel, True, True, 0)

        # General Grid (6 pro-console sections: Playback LEFT -> Programming RIGHT)
        self.grid = Gtk.Grid()
        self.grid.set_row_spacing(8)
        self.grid.set_column_spacing(12)
        self.grid.set_margin_start(8)
        self.grid.set_margin_end(8)
        self.grid.set_margin_bottom(8)
        self.grid.attach(_make_section("FADERS", self.faders_pad), 0, 0, 1, 1)
        self.grid.attach(_make_section("PLAYBACK", playback_box), 1, 0, 1, 1)
        self.grid.attach(_make_section("CUE & SYSTEM", self.actions_pad), 2, 0, 1, 1)
        self.grid.attach(_make_section("KEYPAD & INTENSITY", self.num_pad), 3, 0, 1, 1)
        self.grid.attach(_make_section("LEVEL & NAV", nav_wheel_box), 4, 0, 1, 1)
        self.grid.attach(
            _make_section("ATTRIBUTES & PALETTES", self.tools_pad), 5, 0, 1, 1
        )

        self.root_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.root_box.pack_start(self.cmdline_bar, False, False, 0)
        self.root_box.pack_start(
            Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 0
        )
        self.root_box.pack_start(self.grid, True, True, 0)
        self.add(self.root_box)

        # Listen for events to dynamically update button sensitivity
        self.app.core.subscribe("commandline.changed", self._on_commandline_changed)
        self.app.core.subscribe("park.changed", self._on_park_changed)
        self.app.core.subscribe("history.changed", self._on_history_changed)
        self.app.core.subscribe("effect.master_changed", self._on_effect_master_changed)
        self._apply_edit_context(getattr(self.app.core, "edit_context", None))
        self._update_cmdline_bar(self.commandline.get_string())
        self.update_button_sensitivity()
        if (
            hasattr(self.app.core, "lightshow")
            and hasattr(self.app.core.lightshow, "park")
            and self.app.core.lightshow.park.total_parked_count() > 0
        ):
            self._update_park_indicator(
                self.app.core.lightshow.park.total_parked_count()
            )

        # Handle keyboard events via modern EventControllerKey
        self.key_controller = Gtk.EventControllerKey.new(self)
        self.key_controller.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        self.key_controller.connect("key-pressed", self._on_key_controller_pressed)
        self.key_controller.connect("key-released", self._on_key_controller_released)

    def _on_shortcuts_toggled(self, _btn: Gtk.ToggleButton) -> None:
        """Handle toggling the display of keyboard shortcuts."""
        self.queue_draw()

    def _on_focus_out(self, _widget: Gtk.Widget, _event: Gdk.EventFocus) -> bool:
        """Reset F1 hold state if window loses focus."""
        if self.is_holding_f1:
            self.is_holding_f1 = False
            self.queue_draw()
        return False

    def _on_key_controller_pressed(
        self,
        controller: Gtk.EventControllerKey,
        keyval: int,
        keycode: int,
        state: Gdk.ModifierType,
    ) -> bool:
        """Handle keyboard events for Virtual Console.

        Closes the window on Control+W, handles F1 overlay toggle,
        and delegates console shortcuts and modifiers to the main window.

        Args:
            controller: Gtk EventControllerKey.
            keyval: Key value.
            keycode: Hardware keycode.
            state: Modifier state.

        Returns:
            True if event handled, False otherwise.
        """
        if keyval == Gdk.KEY_F1:
            if not self.is_holding_f1:
                self.is_holding_f1 = True
                self.queue_draw()
            return True

        modifiers = int(state) & Gtk.accelerator_get_default_mod_mask()
        if bool(modifiers & Gdk.ModifierType.CONTROL_MASK) and keyval in (
            Gdk.KEY_w,
            Gdk.KEY_W,
        ):
            self.close()
            return True

        if self.app.window is not None:
            return bool(
                self.app.window._on_key_controller_pressed(
                    controller, keyval, keycode, state
                )
            )
        return False

    def _on_key_controller_released(
        self,
        _controller: Gtk.EventControllerKey,
        keyval: int,
        _keycode: int,
        _state: Gdk.ModifierType,
    ) -> bool:
        """Handle key release events for Virtual Console.

        Args:
            _controller: Gtk EventControllerKey.
            keyval: Key value.
            _keycode: Hardware keycode.
            _state: Modifier state.

        Returns:
            True if event handled, False otherwise.
        """
        if keyval == Gdk.KEY_F1:
            if self.is_holding_f1:
                self.is_holding_f1 = False
                self.queue_draw()
            return True
        return False

    @property
    def is_learning_midi(self) -> bool:
        """Return True if the console is currently learning a MIDI command."""
        return self.app.core.midi is not None and bool(self.app.core.midi.learning)

    def _close(self, _widget: Gtk.Widget, _event: Gdk.Event) -> bool:
        """Mark Window as closed

        Returns:
            False to propagate the event further
        """
        self.app.core.unsubscribe("commandline.changed", self._on_commandline_changed)
        self.app.core.unsubscribe("park.changed", self._on_park_changed)
        self.app.core.unsubscribe("history.changed", self._on_history_changed)
        self.app.core.unsubscribe(
            "effect.master_changed", self._on_effect_master_changed
        )
        self.app.virtual_console = None
        return False

    def _update_cmdline_bar(self, text: str) -> None:
        """Render syntax-highlighted command line text in the Virtual Console bar."""
        if not hasattr(self, "cmdline_text_label"):
            return
        if text:
            markup = highlight_commandline_markup(text)
            self.cmdline_text_label.set_markup(
                f"<span font_family='monospace' size='large'>{markup}_</span>"
            )
        else:
            self.cmdline_text_label.set_markup(
                "<span font_family='monospace' size='large' foreground='#666666'>"
                "_</span>"
            )

    def _on_commandline_changed(self, text: str) -> None:
        """Handle commandline buffer changes by refreshing bar and sensitivity."""
        if threading.current_thread() is threading.main_thread():
            self._update_cmdline_bar(text)
            self.update_button_sensitivity()
        else:
            GLib.idle_add(
                lambda: (
                    self._update_cmdline_bar(text),
                    self.update_button_sensitivity(),
                    False,
                )[2]
            )

    def _on_history_changed(self, _data: object) -> None:
        """Handle undo/redo history changed event."""
        GLib.idle_add(self.update_button_sensitivity)

    _TOKEN_BUTTON_MAP: tuple[tuple[str, TokenType], ...] = (
        ("slash", TokenType.SLASH),
        ("channel", TokenType.CHANNEL),
        ("cue", TokenType.CUE),
        ("part", TokenType.PART),
        ("group", TokenType.GROUP),
        ("address", TokenType.ADDRESS),
        ("thru", TokenType.THRU),
        ("plus", TokenType.PLUS),
        ("minus", TokenType.MINUS),
        ("at_level", TokenType.AT),
        ("full", TokenType.FULL),
        ("out", TokenType.OUT),
        ("block", TokenType.BLOCK),
        ("record", TokenType.RECORD),
        ("update", TokenType.UPDATE),
        ("delete", TokenType.DELETE),
        ("goto", TokenType.GOTO),
        ("time", TokenType.TIME),
        ("delay", TokenType.DELAY),
        ("sneak", TokenType.SNEAK),
        ("unblock", TokenType.UNBLOCK),
        ("park", TokenType.PARK),
        ("unpark", TokenType.UNPARK),
        ("check", TokenType.CHECK),
        ("palette", TokenType.PALETTE),
        ("preset", TokenType.PRESET),
        ("ip_btn", TokenType.IP),
        ("fp_btn", TokenType.FP),
        ("cp_btn", TokenType.CP),
        ("bp_btn", TokenType.BP),
        ("home", TokenType.HOME),
        ("locate", TokenType.LOCATE),
        ("intensity", TokenType.INTENSITY),
        ("position", TokenType.POSITION),
        ("focus", TokenType.FOCUS),
        ("color", TokenType.COLOR),
        ("beam", TokenType.BEAM),
        ("effect", TokenType.EFFECT),
        ("all", TokenType.ALL),
        ("odd", TokenType.ODD),
        ("even", TokenType.EVEN),
    )

    def update_button_sensitivity(self) -> None:
        """Enable or disable commandline buttons based on parser expectations."""
        if self.is_learning_midi:
            return

        cmd_text = self.commandline.get_string()
        expected = set(self.commandline.parser.get_expected_tokens(cmd_text))
        is_empty = not cmd_text.strip()

        def set_sens(attr_name: str, sensitive: bool) -> None:
            btn = getattr(self, attr_name, None)
            if btn is not None:
                btn.set_sensitive(sensitive)

        # Numeric pad
        can_number = TokenType.NUMBER in expected
        for num_name in (
            "zero",
            "one",
            "two",
            "three",
            "four",
            "five",
            "six",
            "seven",
            "eight",
            "nine",
            "dot",
        ):
            set_sens(num_name, can_number)

        # Grammar-driven buttons
        for attr_name, token_type in self._TOKEN_BUTTON_MAP:
            set_sens(attr_name, token_type in expected)

        # UI-specific controls
        set_sens("enter", not is_empty)
        set_sens("backspace", not is_empty)
        set_sens("clear", True)
        set_sens("percent_plus", TokenType.AT in expected)
        set_sens("percent_minus", TokenType.AT in expected)
        set_sens("seq", TokenType.SEQUENCE in expected or is_empty)
        set_sens("label_btn", True)
        set_sens("assert_btn", TokenType.ASSERT in expected or is_empty)
        set_sens("release_btn", TokenType.RELEASE in expected or is_empty)
        set_sens("stop_btn", TokenType.STOP in expected or is_empty)

        can_undo = bool(
            hasattr(self.app.core, "history")
            and getattr(self.app.core.history, "can_undo", False)
        )
        can_redo = bool(
            hasattr(self.app.core, "history")
            and getattr(self.app.core.history, "can_redo", False)
        )
        set_sens("undo", can_undo)
        set_sens("redo", can_redo)
        patch_btn = getattr(self, "patch", None)
        trailing_patch = trailing_patch_keyword(cmd_text)
        if trailing_patch == "PATCH":
            if patch_btn is not None:
                patch_btn.label = "Unpatch"
            set_sens("patch", True)
        elif trailing_patch == "UNPATCH":
            if patch_btn is not None:
                patch_btn.label = "Patch"
            set_sens("patch", True)
        else:
            if patch_btn is not None:
                patch_btn.label = "Patch"
            set_sens(
                "patch",
                TokenType.PATCH in expected or TokenType.UNPATCH in expected,
            )

        self.queue_draw()

    def _on_button_toggled(self, button: Gtk.ToggleButton, name: str) -> None:
        """MIDI learn On / Off

        Args:
            button: Button clicked
            name: Name of the button
        """
        if name == "MIDI":
            action_name = " " if button.get_active() else None
            self.app.core.action_registry.execute("midi.learn_toggle", action_name)
            if self.app.virtual_console:
                self.app.virtual_console.queue_draw()

    def _select_midi_learn_target(self, action_name: str) -> None:
        """Select a MIDI learn target through the Core action registry."""
        self.app.core.action_registry.execute("midi.learn_toggle", action_name)
        self.queue_draw()

    def _on_blackout_toggled(self, button: Gtk.ToggleButton) -> None:
        """Handle blackout toggle button interaction."""
        if self.updating_blackout:
            return

        target_state = button.get_active()
        if self.is_learning_midi:
            self._select_midi_learn_target("dmx.blackout_all")
            current_state = bool(getattr(self.app.core, "blackout_active", False))
            self.update_blackout_display(current_state)
        else:
            self.app.core.action_registry.execute("dmx.blackout_all", target_state)

    def update_blackout_display(self, state: bool | None = None) -> None:
        """Update blackout toggle button state without re-triggering action.

        Args:
            state: Explicit boolean state or None to query core.blackout_active.
        """
        if state is None:
            state = bool(getattr(self.app.core, "blackout_active", False))
        self.updating_blackout = True
        try:
            if self.blackout.get_active() != state:
                self.blackout.set_active(state)
        finally:
            self.updating_blackout = False

    def _on_fader_page(self, widget: Gtk.Widget) -> None:
        """Change fader page

        Args:
            widget: clicked button
        """
        if self.is_learning_midi:
            if widget is self.fader_page_plus:
                self._select_midi_learn_target("page_plus")
            elif widget is self.fader_page_minus:
                self._select_midi_learn_target("page_minus")
        else:
            fader_bank = self.app.core.lightshow.fader_bank
            target_page = fader_bank.active_page
            if widget is self.fader_page_plus:
                target_page = fader_bank.get_next_page(1)
            elif widget is self.fader_page_minus:
                target_page = fader_bank.get_next_page(-1)

            if self.app is not None and hasattr(self.app.core, "action_registry"):
                self.app.core.action_registry.execute("fader.set_page", target_page)
            else:
                fader_bank.active_page = target_page
                self.update_page_display()

    def update_page_display(self) -> None:
        """Update fader page labels and values on virtual console."""
        fader_bank = self.app.core.lightshow.fader_bank
        self.page_number.set_label(str(fader_bank.active_page))
        if hasattr(self, "page_total_label"):
            self.page_total_label.set_label(f"/ {len(fader_bank.faders)}")
        for fader in fader_bank.iter_page_faders():
            text = f"fader_{fader.index + ((fader_bank.active_page - 1) * 10)}"
            self.faders[fader.index - 1].text = text
            self.updating_fader = True
            try:
                val = round(fader.level * 255)
                self.faders[fader.index - 1].set_value(val)
            finally:
                self.updating_fader = False
            self.refresh_fader_strip(fader.index - 1, fader)

    def _on_vc_destroy(self, _widget: Gtk.Widget) -> None:
        if hasattr(self.app.core, "unsubscribe"):
            self.app.core.unsubscribe("playback.runner_changed", self._runner_sub)
            self.app.core.unsubscribe(
                "playback.main_sequence_changed", self._runner_sub
            )

    def _on_runner_changed_event(self, *_args: object) -> None:
        GLib.idle_add(self._refresh_sequence_fader_labels)

    def _refresh_sequence_fader_labels(self) -> bool:
        if self.app.virtual_console is not self:
            return False
        fader_bank = self.app.core.lightshow.fader_bank
        for fader in fader_bank.iter_page_faders():
            if isinstance(fader, FaderSequence):
                self.refresh_fader_strip(fader.index - 1, fader)
        return False

    def _format_fader_value_text(self, fader: Fader) -> str:
        """Format compact live value text for the scribble strip header."""
        if isinstance(fader, FaderEffect) and getattr(fader, "modifier_only", False):
            scale = fader_level_to_centered_scale(
                fader.level, fader.min_scale, fader.max_scale
            )
            if fader.control_mode == "rate":
                return "FRZ" if scale <= 0.0 else f"×{scale:.1f}"
            return f"{round(scale * 100)}%"
        if isinstance(fader, FaderSequence) and fader.contents is not None:
            seq = fader.contents
            arb = getattr(self.app.core, "playback_arbitrator", None)
            state = arb.get_state(seq.index) if arb is not None else None
            paused = _is_sequence_paused(seq)
            if state is not None and state.active and state.cue_number is not None:
                return f"⏸Q{state.cue_number:g}" if paused else f"Q{state.cue_number:g}"
            if paused:
                return "⏸"
        if isinstance(fader, FaderEffectMaster):
            engine = getattr(self.app.core, "effects_engine", None)
            if fader.master_kind == "speed":
                bpm = (
                    engine.get_speed_master_bpm(fader.master_id)
                    if engine is not None
                    else fader_level_to_speed_bpm(fader.level)
                )
                frozen = (
                    engine.is_master_frozen("speed", fader.master_id)
                    if engine is not None
                    else False
                )
                return "FRZ" if (frozen or bpm <= 0.0) else f"{bpm:.0f}"
            if fader.master_kind == "rate":
                rate = (
                    engine.get_rate_master(fader.master_id)
                    if engine is not None
                    else fader_level_to_rate_scale(fader.level)
                )
                frozen = (
                    engine.is_master_frozen("rate", fader.master_id)
                    if engine is not None
                    else False
                )
                return "FRZ" if (frozen or rate <= 0.0) else f"×{rate:.1f}"
            sz = (
                engine.get_size_master(fader.master_id)
                if engine is not None
                else fader.level
            )
            return f"{round(sz * 100)}%"
        pct = round(max(0.0, min(1.0, fader.level)) * 100)
        return "FL" if pct >= 100 else f"{pct}%"

    def refresh_fader_strip(self, index: int, fader: Fader | None = None) -> None:
        """Synchronize scribble strip, fader LED, flash button, and strip controls."""
        if not (0 <= index < len(self.faders)):
            return
        if fader is None:
            fader = self.app.core.lightshow.fader_bank.get_fader(index + 1)
        accent, is_empty, center_detent = _fader_visual_style(fader)
        badges = _format_fader_badges(fader)
        flash_lbl = self.format_fader_flash_label(fader)

        f_widget = self.faders[index]
        f_widget.led_color = accent
        f_widget.is_empty = is_empty
        f_widget.center_detent = center_detent
        f_widget.queue_draw()

        fl_widget = self.flashes[index]
        fl_widget.label = flash_lbl
        fl_widget.is_empty = is_empty
        fl_widget.accent_color = accent
        fl_widget.compact_label = (
            "GO"
            if isinstance(fader, FaderSequence) and fader.contents is not None
            else "FLASH"
        )
        fl_widget.set_tooltip_text(
            flash_lbl or _("Fader {num} (Empty)").format(num=index + 1)
        )
        fl_widget.queue_draw()

        if index < len(self.fader_strips):
            strip = self.fader_strips[index]
            title = fader.text or (
                f"Seq {int(fader.contents.index)}"
                if isinstance(fader, FaderSequence) and fader.contents is not None
                else ""
            )
            strip.title = title
            strip.value_text = "" if is_empty else self._format_fader_value_text(fader)
            strip.badges = badges
            strip.accent_color = accent
            strip.is_empty = is_empty
            strip.is_active = fader.level > 0.0
            strip.set_tooltip_text(flash_lbl or _("Fader {num}").format(num=index + 1))
            strip.queue_draw()

        self._update_fader_strip_buttons(index, fader)

    def _update_fader_strip_buttons(self, index: int, fader: Fader) -> None:
        """Configure the 3 contextual strip buttons under fader *index* for its type."""
        if not (0 <= index < len(self.fader_buttons)):
            return
        btns = self.fader_buttons[index]
        specs: list[tuple[str, str]] = []
        if isinstance(fader, FaderSequence) and fader.contents is not None:
            specs = [("◀", "Go Back"), ("⏸", "Pause"), ("✕", "Release")]
        elif isinstance(fader, FaderEffectMaster):
            if fader.master_kind == "speed":
                specs = [
                    ("T", "Tap Tempo"),
                    ("F", "Freeze / Unfreeze"),
                    ("1×", "Reset 120 BPM"),
                ]
            elif fader.master_kind == "rate":
                specs = [
                    (".5", "Half Rate"),
                    ("F", "Freeze / Unfreeze"),
                    ("1×", "Reset Rate ×1.0"),
                ]
            else:
                specs = [("0%", "Size 0%"), ("FL", "Size 100%")]
        elif isinstance(fader, FaderEffect):
            specs = [("✕", "Stop Effect"), ("1×", "Reset Effect Level")]

        for slot, btn in enumerate(btns):
            if slot < len(specs):
                lbl, tip = specs[slot]
                btn.set_label(lbl)
                btn.set_tooltip_text(tip)
                btn.set_sensitive(True)
                btn.set_visible(True)
            else:
                btn.set_visible(False)
                btn.set_sensitive(False)

    def _on_fader_strip_button(self, index: int, slot: int) -> None:
        """Dispatch click on one of the contextual strip buttons under a fader."""
        fader_bank = self.app.core.lightshow.fader_bank
        fader = fader_bank.get_fader(index + 1)
        if fader is None:
            return
        if isinstance(fader, FaderSequence) and fader.contents is not None:
            actions = ("sequence.go_back", "sequence.pause", "sequence.release")
            if 0 <= slot < len(actions):
                self.app.core.action_registry.execute(
                    actions[slot], fader.contents.index
                )
                self.refresh_fader_strip(index, fader)
            return

        engine = getattr(self.app.core, "effects_engine", None)
        if isinstance(fader, FaderEffectMaster) and engine is not None:
            if fader.master_kind == "speed":
                if slot == 0:
                    engine.tap_speed_master(fader.master_id)
                elif slot == 1:
                    engine.toggle_master_freeze("speed", fader.master_id)
                elif slot == 2:
                    engine.set_speed_master_bpm(fader.master_id, 120.0)
            elif fader.master_kind == "rate":
                if slot == 0:
                    engine.scale_rate_master(fader.master_id, 0.5)
                elif slot == 1:
                    engine.toggle_master_freeze("rate", fader.master_id)
                elif slot == 2:
                    engine.set_rate_master(fader.master_id, 1.0)
            else:
                target_lvl = 0.0 if slot == 0 else 1.0
                self.app.core.action_registry.execute(
                    "fader.set_level", fader_bank.active_page, index + 1, target_lvl
                )
            self.refresh_fader_strip(index, fader)
            return

        if isinstance(fader, FaderEffect):
            if slot == 0:
                target_lvl = 0.0
            else:
                target_lvl = 0.5 if getattr(fader, "modifier_only", False) else 1.0
            self.app.core.action_registry.execute(
                "fader.set_level", fader_bank.active_page, index + 1, target_lvl
            )
            self.refresh_fader_strip(index, fader)

    def _on_fader_double_clicked(self, index: int) -> None:
        """Reset fader level on double-click (0% <-> 100%, or 50% if centered)."""
        if self.is_learning_midi:
            return
        fader_bank = self.app.core.lightshow.fader_bank
        fader = fader_bank.get_fader(index + 1)
        _accent, _empty, center_detent = _fader_visual_style(fader)
        if center_detent:
            target = 0.5
        else:
            target = 1.0 if fader.level <= 0.01 else 0.0
        self.app.core.action_registry.execute(
            "fader.set_level", fader_bank.active_page, index + 1, target
        )
        self.refresh_fader_strip(index, fader)

    def _on_fader_context_menu(self, index: int) -> None:
        """Open a quick context menu for fader options (Lock, Inhib, Solo, Edit)."""
        fader_bank = self.app.core.lightshow.fader_bank
        fader = fader_bank.get_fader(index + 1)
        menu = Gtk.Menu()

        def _toggle_attr(attr: str) -> None:
            setattr(fader, attr, not bool(getattr(fader, attr, False)))
            self.refresh_fader_strip(index, fader)
            fader_tab = self.app.tabs.tabs.get("faders") if self.app.tabs else None
            if fader_tab is not None and hasattr(fader_tab, "refresh"):
                typing.cast(typing.Any, fader_tab).refresh()

        for attr, label in (
            ("locked", "Lock Fader"),
            ("inhibitive", "Inhibitive"),
            ("solo_mode", "Solo Mode"),
        ):
            item = Gtk.CheckMenuItem(label=label)
            item.set_active(bool(getattr(fader, attr, False)))
            item.connect("toggled", lambda _w, a=attr: _toggle_attr(a))
            menu.append(item)

        menu.append(Gtk.SeparatorMenuItem())
        reset_item = Gtk.MenuItem(label="Reset Level")
        reset_item.connect("activate", lambda _w: self._on_fader_double_clicked(index))
        menu.append(reset_item)

        edit_item = Gtk.MenuItem(label="Edit Faders...")
        edit_item.connect(
            "activate",
            lambda _w: self.app.core.action_registry.execute("gui.tab_open", "faders"),
        )
        menu.append(edit_item)

        menu.show_all()
        menu.popup_at_pointer(None)

    def format_fader_flash_label(self, fader: Fader) -> str:
        """Format flash label with live telemetry and protection/solo badges."""
        base = self._format_fader_base_label(fader)
        badges: list[str] = []
        if getattr(fader, "solo_mode", False):
            badges.append("SOLO")
        if getattr(fader, "inhibitive", False):
            badges.append("INHIB")
        if getattr(fader, "exempt_grand_master", False):
            badges.append("GM")
        if getattr(fader, "locked", False):
            badges.append("LOCK")
        if not badges:
            return base
        tag = f"[{' '.join(badges)}]"
        return f"{base}\n{tag}" if base else tag

    def _format_fader_base_label(self, fader: Fader) -> str:
        if isinstance(fader, FaderEffect) and getattr(fader, "modifier_only", False):
            scale = fader_level_to_centered_scale(
                fader.level, fader.min_scale, fader.max_scale
            )
            if fader.control_mode == "rate":
                if scale <= 0.0:
                    return f"{fader.text}\nFROZEN"
                return f"{fader.text}\n×{scale:.2f}"
            return f"{fader.text}\n{round(scale * 100)}%"
        if isinstance(fader, FaderEffect):
            bs = float(getattr(fader, "base_size_scale", 1.0))
            br = float(getattr(fader, "base_rate_scale", 1.0))
            if abs(bs - 1.0) > 1e-3 or abs(br - 1.0) > 1e-3:
                parts: list[str] = []
                if abs(bs - 1.0) > 1e-3:
                    parts.append(f"S{round(bs * 100)}%")
                if abs(br - 1.0) > 1e-3:
                    parts.append(f"R×{br:.2f}")
                suffix = " ".join(parts)
                return f"{fader.text}\n{suffix}" if fader.text else suffix
            return fader.text
        if isinstance(fader, FaderSequence) and fader.contents is not None:
            seq = fader.contents
            base = fader.text or f"Seq {int(seq.index)}"
            arb = getattr(self.app.core, "playback_arbitrator", None)
            state = arb.get_state(seq.index) if arb is not None else None
            if state is not None and state.active and state.cue_number is not None:
                return f"{base}\nQ{state.cue_number:g}"
            return base
        if not isinstance(fader, FaderEffectMaster):
            return fader.text
        engine = getattr(self.app.core, "effects_engine", None)
        if fader.master_kind == "speed":
            bpm = (
                engine.get_speed_master_bpm(fader.master_id)
                if engine is not None
                else fader_level_to_speed_bpm(fader.level)
            )
            frozen = (
                engine.is_master_frozen("speed", fader.master_id)
                if engine is not None
                else False
            )
            if frozen or bpm <= 0.0:
                return f"{fader.text}\nFROZEN"
            return f"{fader.text}\n{bpm:.0f} BPM"
        if fader.master_kind == "rate":
            rate = (
                engine.get_rate_master(fader.master_id)
                if engine is not None
                else fader_level_to_rate_scale(fader.level)
            )
            frozen = (
                engine.is_master_frozen("rate", fader.master_id)
                if engine is not None
                else False
            )
            if frozen or rate <= 0.0:
                return f"{fader.text}\nFROZEN"
            return f"{fader.text}\n×{rate:.2f}"
        sz = (
            engine.get_size_master(fader.master_id)
            if engine is not None
            else fader.level
        )
        return f"{fader.text}\n{round(sz * 100)}%"

    def _on_effect_master_changed(
        self, kind: str, master_id: int, value: float
    ) -> None:
        """Sync VirtualConsole fader sliders and labels when an FX Master changes."""
        if threading.current_thread() is not threading.main_thread():
            GLib.idle_add(
                lambda: (
                    self._on_effect_master_changed(kind, master_id, value),
                    False,
                )[1]
            )
            return
        fader_bank = self.app.core.lightshow.fader_bank
        engine = getattr(self.app.core, "effects_engine", None)
        if engine is None:
            return
        for fader in fader_bank.iter_page_faders():
            if (
                isinstance(fader, FaderEffectMaster)
                and fader.master_kind == kind
                and fader.master_id == master_id
            ):
                if kind == "speed":
                    lvl = speed_bpm_to_fader_level(
                        engine.get_speed_master_bpm(master_id)
                    )
                elif kind == "rate":
                    lvl = rate_scale_to_fader_level(engine.get_rate_master(master_id))
                else:
                    lvl = engine.get_size_master(master_id)
                fader.level = lvl
                self.updating_fader = True
                try:
                    self.faders[fader.index - 1].set_value(round(lvl * 255))
                finally:
                    self.updating_fader = False
                self.refresh_fader_strip(fader.index - 1, fader)

    def _on_time(self, _widget: Gtk.Widget) -> None:
        """Time button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("time")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " TIME ")

    def _on_delay(self, _widget: Gtk.Widget) -> None:
        """Delay button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("delay")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " DELAY ")

    def _on_go(self, _widget: Gtk.Widget) -> None:
        """Go"""
        if self.is_learning_midi:
            self._select_midi_learn_target("playback.go")
        else:
            self.app.core.action_registry.execute("playback.go")

    def _on_go_back(self, _widget: Gtk.Widget) -> None:
        """Go back"""
        if self.is_learning_midi:
            self._select_midi_learn_target("playback.go_back")
        else:
            self._suppress_button_flash.add("goback")
            self.app.core.action_registry.execute("playback.go_back")

    def _on_pause(self, _widget: Gtk.Widget) -> None:
        """Pause"""
        if self.is_learning_midi:
            self._select_midi_learn_target("playback.pause")
        else:
            self.app.core.action_registry.execute("playback.pause")

    def consume_suppressed_flash(self, attr_name: str) -> bool:
        """Consume a one-shot flash suppression flag for *attr_name*."""
        if attr_name in self._suppress_button_flash:
            self._suppress_button_flash.discard(attr_name)
            return True
        return False

    def _on_seq_plus(self, _widget: Gtk.Widget) -> None:
        """Sequence +"""
        if self.is_learning_midi:
            self._select_midi_learn_target("playback.sequence_plus")
        else:
            self._suppress_button_flash.add("seq_plus")
            self.app.core.action_registry.execute("playback.sequence_plus")

    def _on_seq_minus(self, _widget: Gtk.Widget) -> None:
        """Sequence -"""
        if self.is_learning_midi:
            self._select_midi_learn_target("playback.sequence_minus")
        else:
            self._suppress_button_flash.add("seq_minus")
            self.app.core.action_registry.execute("playback.sequence_minus")

    def _on_channel(self, _widget: Gtk.Widget) -> None:
        """Channel button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("channel")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}CHANNEL "
            )

    def _on_cue(self, _widget: Gtk.Widget) -> None:
        """Cue button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("cue")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}CUE "
            )

    def _on_slash(self, _widget: Gtk.Widget) -> None:
        """Slash button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("slash")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "/")

    def _on_address(self, _widget: Gtk.Widget) -> None:
        """Address button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("address")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}ADDRESS "
            )

    def _on_park(self, _widget: Gtk.Widget) -> None:
        """Park button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("park")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}PARK "
            )

    def _on_unpark(self, _widget: Gtk.Widget) -> None:
        """Unpark button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("unpark")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}UNPARK "
            )

    def _on_patch(self, _widget: Gtk.Widget) -> None:
        """Patch / Unpatch toggle button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("patch")
        else:
            toggle_patch_keyword(self.app.core)

    def _on_check(self, _widget: Gtk.Widget) -> None:
        """Channel Check button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("check")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}CHECK "
            )

    def _on_park_changed(self, count: int) -> None:
        """Handle park state changed event."""
        GLib.idle_add(self._update_park_indicator, count)

    def _update_park_indicator(self, count: int) -> bool:
        if hasattr(self, "park_indicator") and self.park_indicator:
            if count > 0:
                self.park_indicator.set_label(f"⚠️ PARK ({count})")
                self.park_indicator.set_visible(True)
            else:
                self.park_indicator.set_visible(False)
        return False

    def _on_park_indicator_clicked(self, _widget: Gtk.Widget) -> None:
        """Unpark all parked items on indicator click."""
        self.app.core.action_registry.execute("park.unpark_all")

    def _on_seq(self, _widget: Gtk.Widget) -> None:
        """Seq"""
        if self.is_learning_midi:
            self._select_midi_learn_target("seq")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}SEQ "
            )

    def _on_part(self, _widget: Gtk.Widget) -> None:
        """Part"""
        if self.is_learning_midi:
            self._select_midi_learn_target("part")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}PART "
            )

    def _on_wait(self, _widget: Gtk.Widget) -> None:
        """Wait / Follow"""
        if self.is_learning_midi:
            self._select_midi_learn_target("wait")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}WAIT "
            )

    def _on_independent(self, _widget: Gtk.Widget) -> None:
        """Independent"""
        if self.is_learning_midi:
            self._select_midi_learn_target("independent")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}INDEPENDENT "
            )

    def _on_group(self, _widget: Gtk.Widget) -> None:
        """Group"""
        if self.is_learning_midi:
            self._select_midi_learn_target("group")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}GROUP "
            )

    def _on_unblock(self, _widget: Gtk.Widget) -> None:
        """Unblock button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("unblock")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}UNBLOCK "
            )

    def _on_home(self, _widget: Gtk.Widget) -> None:
        """Home button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("home")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}HOME"
            )

    def _on_locate(self, _widget: Gtk.Widget) -> None:
        """Locate button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("locate")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}LOCATE"
            )

    def _on_position(self, _widget: Gtk.Widget) -> None:
        """Position button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("position")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}POSITION "
            )

    def _on_focus(self, _widget: Gtk.Widget) -> None:
        """Focus button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("focus")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}FOCUS "
            )

    def _on_color(self, _widget: Gtk.Widget) -> None:
        """Color button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("color")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}COLOR "
            )

    def _on_beam(self, _widget: Gtk.Widget) -> None:
        """Beam button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("beam")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}BEAM "
            )

    def _on_intensity(self, _widget: Gtk.Widget) -> None:
        """Intensity button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("intensity")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}INTENSITY "
            )

    def _on_effect(self, _widget: Gtk.Widget) -> None:
        """Effect button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("effect")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}EFFECT "
            )

    def _on_palette(self, _widget: Gtk.Widget) -> None:
        """Palette button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("palette")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}PALETTE "
            )

    def _on_preset(self, _widget: Gtk.Widget) -> None:
        """Preset button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("preset_key")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}PRESET "
            )

    def _on_ip(self, _widget: Gtk.Widget) -> None:
        """Intensity Palette (IP) button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("ip")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}IP "
            )

    def _on_fp(self, _widget: Gtk.Widget) -> None:
        """Focus Palette (FP) button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("fp")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}FP "
            )

    def _on_cp(self, _widget: Gtk.Widget) -> None:
        """Color Palette (CP) button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("cp")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}CP "
            )

    def _on_bp(self, _widget: Gtk.Widget) -> None:
        """Beam Palette (BP) button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("bp")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}BP "
            )

    def _on_last_channel(self, _widget: Gtk.Widget) -> None:
        """Select previous channel (Last)"""
        self._on_left(_widget)

    def _on_next_channel(self, _widget: Gtk.Widget) -> None:
        """Select next channel (Next)"""
        self._on_right(_widget)

    def _on_undo(self, _widget: Gtk.Widget) -> None:
        """Undo button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("undo")
        else:
            if hasattr(self.app.core, "action_registry"):
                self.app.core.action_registry.execute("edit.undo")

    def _on_redo(self, _widget: Gtk.Widget) -> None:
        """Redo button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("redo")
        else:
            if hasattr(self.app.core, "action_registry"):
                self.app.core.action_registry.execute("edit.redo")

    def _on_goto(self, _widget: Gtk.Widget) -> None:
        """Goto"""
        if self.is_learning_midi:
            self._select_midi_learn_target("goto")
        else:
            self.app.core.action_registry.execute(
                "commandline.append_char", "GOTO CUE "
            )

    def _append_cli_keyword(self, midi_key: str, keyword: str) -> None:
        """Append a CLI keyword to the command line or learn MIDI."""
        if self.is_learning_midi:
            self._select_midi_learn_target(midi_key)
            return
        curr = self.commandline.get_string()
        prefix = " " if curr and not curr.endswith(" ") else ""
        self.app.core.action_registry.execute(
            "commandline.append_char", f"{prefix}{keyword} "
        )

    def _on_label(self, _widget: Gtk.Widget) -> None:
        """Label"""
        self._append_cli_keyword("label", "LABEL")
        win = getattr(self.app, "window", None)
        cmd_w = getattr(win, "commandline_widget", None) if win is not None else None
        entry = getattr(cmd_w, "entry", None) or getattr(cmd_w, "widget", None)
        if entry is not None and hasattr(entry, "grab_focus"):
            entry.grab_focus()

    def _on_assert(self, _widget: Gtk.Widget) -> None:
        """Assert"""
        self._append_cli_keyword("assert", "ASSERT")

    def _on_release(self, _widget: Gtk.Widget) -> None:
        """Release"""
        self._append_cli_keyword("release", "RELEASE")

    def _on_stop(self, _widget: Gtk.Widget) -> None:
        """Stop"""
        self._append_cli_keyword("stop", "STOP")

    def _on_delete(self, _widget: Gtk.Widget) -> None:
        """Delete"""
        if self.is_learning_midi:
            self._select_midi_learn_target("delete")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "DELETE ")

    def _on_sneak(self, _widget: Gtk.Widget) -> None:
        """Sneak"""
        if self.is_learning_midi:
            self._select_midi_learn_target("sneak")
        else:
            curr = self.commandline.get_string()
            prefix = " " if curr and not curr.endswith(" ") else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}SNEAK "
            )

    def _on_full(self, _widget: Gtk.Widget) -> None:
        """Full (FULL without AT; FULL FULL executes)."""
        if self.is_learning_midi:
            self._select_midi_learn_target("full")
        else:
            apply_console_keyword(self.app.core, "FULL", trailing_space=False)

    def _on_out(self, _widget: Gtk.Widget) -> None:
        """Out (OUT without AT; OUT OUT executes)."""
        if self.is_learning_midi:
            self._select_midi_learn_target("out")
        else:
            apply_console_keyword(self.app.core, "OUT", trailing_space=False)

    def _on_odd(self, _widget: Gtk.Widget) -> None:
        """Odd"""
        if self.is_learning_midi:
            self._select_midi_learn_target("odd")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " ODD")

    def _on_even(self, _widget: Gtk.Widget) -> None:
        """Even"""
        if self.is_learning_midi:
            self._select_midi_learn_target("even")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " EVEN")

    def _on_block(self, _widget: Gtk.Widget) -> None:
        """Block"""
        if self.is_learning_midi:
            self._select_midi_learn_target("block")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " BLOCK")

    def _on_thru(self, _widget: Gtk.Widget) -> None:
        """Thru"""
        if self.is_learning_midi:
            self._select_midi_learn_target("thru")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " THRU ")

    def _on_plus(self, _widget: Gtk.Widget) -> None:
        """+ button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("plus")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " + ")

    def _on_minus(self, _widget: Gtk.Widget) -> None:
        """- button"""
        if self.is_learning_midi:
            self._select_midi_learn_target("minus")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " - ")

    def _on_all(self, _widget: Gtk.Widget) -> None:
        """All"""
        if self.is_learning_midi:
            self._select_midi_learn_target("all")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "ALL")

    def _on_at(self, _widget: Gtk.Widget) -> None:
        """At level (AT AT executes AT FULL)."""
        if self.is_learning_midi:
            self._select_midi_learn_target("at")
        else:
            apply_console_keyword(self.app.core, "AT", trailing_space=True)

    def _on_percent_plus(self, _widget: Gtk.Widget) -> None:
        """% +"""
        if self.is_learning_midi:
            self._select_midi_learn_target("percent_plus")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " AT + 10")

    def _on_percent_minus(self, _widget: Gtk.Widget) -> None:
        """% -"""
        if self.is_learning_midi:
            self._select_midi_learn_target("percent_minus")
        else:
            self.app.core.action_registry.execute("commandline.append_char", " AT - 10")

    def _on_update(self, _widget: Gtk.Widget) -> None:
        """Update"""
        if self.is_learning_midi:
            self._select_midi_learn_target("update")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}UPDATE "
            )

    def _on_record(self, _widget: Gtk.Widget) -> None:
        """Record"""
        if self.is_learning_midi:
            self._select_midi_learn_target("record")
        else:
            curr = self.app.core.commandline.get_string()
            prefix = " " if (curr and not curr.endswith(" ")) else ""
            self.app.core.action_registry.execute(
                "commandline.append_char", f"{prefix}RECORD "
            )

    def _on_right(self, _widget: Gtk.Widget) -> None:
        """Right arrow"""
        if self.is_learning_midi:
            self._select_midi_learn_target("right")
        else:
            if self.app.core.step_address_check(1) or self.app.core.step_channel_check(
                1
            ):
                return
            if self.app.window and hasattr(self.app.window, "live_view"):
                self.app.window.live_view.channels_view.select_next()

    def _on_left(self, _widget: Gtk.Widget) -> None:
        """Left arrow"""
        if self.is_learning_midi:
            self._select_midi_learn_target("left")
        else:
            if self.app.core.step_address_check(-1) or self.app.core.step_channel_check(
                -1
            ):
                return
            if self.app.window and hasattr(self.app.window, "live_view"):
                self.app.window.live_view.channels_view.select_previous()

    def _on_up(self, _widget: Gtk.Widget) -> None:
        """Up arrow"""
        if self.is_learning_midi:
            self._select_midi_learn_target("up")
        else:
            self.app.core.action_registry.execute("commandline.history_prev")

    def _on_down(self, _widget: Gtk.Widget) -> None:
        """Down arrow"""
        if self.is_learning_midi:
            self._select_midi_learn_target("down")
        else:
            self.app.core.action_registry.execute("commandline.history_next")

    def _on_clear(self, _widget: Gtk.Widget) -> None:
        """Clear"""
        if self.is_learning_midi:
            self._select_midi_learn_target("clear")
        else:
            self.app.core.action_registry.execute("commandline.clear")

    def _on_backspace(self, _widget: Gtk.Widget) -> None:
        """Backspace"""
        if self.is_learning_midi:
            self._select_midi_learn_target("backspace")
        else:
            self.app.core.action_registry.execute("commandline.backspace")

    def _on_enter(self, _widget: Gtk.Widget) -> None:
        """Enter"""
        if self.is_learning_midi:
            self._select_midi_learn_target("enter")
        else:
            self.app.core.action_registry.execute("commandline.execute")

    def _on_channels_format(self, _widget: Gtk.Widget) -> None:
        """Cycle display format on active ChannelsView."""
        if self.is_learning_midi:
            self._select_midi_learn_target("gui.channels_format")
        else:
            self.app.core.action_registry.execute("gui.channels_format")

    def _on_channels_data(self, _widget: Gtk.Widget) -> None:
        """Toggle Data / Readout mode on active ChannelsView."""
        if self.is_learning_midi:
            self._select_midi_learn_target("gui.channels_data")
        else:
            self.app.core.action_registry.execute("gui.channels_data")

    def _on_channels_labels(self, _widget: Gtk.Widget) -> None:
        """Toggle fixture label visibility on active ChannelsView."""
        if self.is_learning_midi:
            self._select_midi_learn_target("gui.channels_labels")
        else:
            self.app.core.action_registry.execute("gui.channels_labels")

    def _on_channels_flexi(self, _widget: Gtk.Widget) -> None:
        """Cycle Flexi filter mode on active ChannelsView."""
        if self.is_learning_midi:
            self._select_midi_learn_target("gui.channels_flexi")
        else:
            self.app.core.action_registry.execute("gui.channels_flexi")

    def _on_zero(self, _widget: Gtk.Widget) -> None:
        """0"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_0")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "0")

    def _on_1(self, _widget: Gtk.Widget) -> None:
        """1"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_1")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "1")

    def _on_2(self, _widget: Gtk.Widget) -> None:
        """2"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_2")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "2")

    def _on_3(self, _widget: Gtk.Widget) -> None:
        """3"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_3")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "3")

    def _on_4(self, _widget: Gtk.Widget) -> None:
        """4"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_4")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "4")

    def _on_5(self, _widget: Gtk.Widget) -> None:
        """5"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_5")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "5")

    def _on_6(self, _widget: Gtk.Widget) -> None:
        """6"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_6")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "6")

    def _on_7(self, _widget: Gtk.Widget) -> None:
        """7"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_7")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "7")

    def _on_8(self, _widget: Gtk.Widget) -> None:
        """8"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_8")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "8")

    def _on_9(self, _widget: Gtk.Widget) -> None:
        """9"""
        if self.is_learning_midi:
            self._select_midi_learn_target("number_9")
        else:
            self.app.core.action_registry.execute("commandline.append_char", "9")

    def _on_dot(self, _widget: Gtk.Widget) -> None:
        """."""
        if self.is_learning_midi:
            self._select_midi_learn_target("dot")
        else:
            self.app.core.action_registry.execute("commandline.append_char", ".")

    def _flash_on(self, widget: Gtk.Widget, event: Gdk.Event) -> None:
        """Flash button pressed

        Args:
            widget: Button clicked
            event: GDK button event
        """
        if not self.is_learning_midi:
            for index, flash in enumerate(self.flashes):
                if flash == widget:
                    fader_bank = self.app.core.lightshow.fader_bank
                    fader = fader_bank.get_fader(index + 1)
                    if getattr(event, "button", 1) == 3 and isinstance(
                        fader, FaderEffectMaster
                    ):
                        self._show_fx_master_popover(widget, fader)
                        return
                    if isinstance(fader, FaderSequence) and fader.contents is not None:
                        if getattr(event, "button", 1) == 3:
                            self._show_sequence_fader_popover(widget, fader)
                            return
                        if getattr(event, "button", 1) == 1:
                            self.app.core.action_registry.execute(
                                "sequence.go", fader.contents.index
                            )
                            self.refresh_fader_strip(index, fader)
                            return
                    self.app.core.action_registry.execute(
                        "fader.flash", fader_bank.active_page, index + 1, True
                    )

    def _show_sequence_fader_popover(
        self, widget: Gtk.Widget, fader: FaderSequence
    ) -> None:
        """Open quick transport popover (Go, Back, Pause, Assert, Release)."""
        seq = fader.contents
        if seq is None:
            return
        popover = Gtk.Popover.new(widget)
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        vbox.set_border_width(4)
        for lbl, act_name in (
            ("Go", "sequence.go"),
            ("Go Back", "sequence.go_back"),
            ("Pause", "sequence.pause"),
            ("Assert", "sequence.assert"),
            ("Release", "sequence.release"),
        ):
            btn = Gtk.ModelButton()
            btn.set_label(lbl)
            btn.connect(
                "clicked",
                lambda _b, a=act_name: (
                    self.app.core.action_registry.execute(a, seq.index),
                    popover.popdown(),
                ),
            )
            vbox.pack_start(btn, False, False, 0)
        main_btn = Gtk.ModelButton()
        main_btn.set_label(_("Set as Main Sequence"))
        main_btn.connect(
            "clicked",
            lambda _b: (
                self.app.core.action_registry.execute(
                    "playback.set_main_sequence", seq.index
                ),
                popover.popdown(),
            ),
        )
        vbox.pack_start(main_btn, False, False, 0)
        vbox.show_all()
        popover.add(vbox)
        popover.popup()

    def _show_fx_master_popover(
        self, widget: Gtk.Widget, fader: FaderEffectMaster
    ) -> None:
        """Open a quick context popover (/2, x2, Freeze, 1:1) on right-click."""
        engine = getattr(self.app.core, "effects_engine", None)
        if engine is None:
            return
        popover = Gtk.Popover.new(widget)
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        vbox.set_border_width(4)
        if fader.master_kind == "speed":
            for lbl, factor in (("/2", 0.5), ("×2", 2.0)):
                btn = Gtk.ModelButton()
                btn.set_label(lbl)
                btn.connect(
                    "clicked",
                    lambda _b, f=factor: (
                        engine.scale_speed_master(fader.master_id, f),
                        engine.tick(),
                    ),
                )
                vbox.add(btn)
        if fader.master_kind in ("speed", "rate"):
            frozen = engine.is_master_frozen(fader.master_kind, fader.master_id)
            btn_frz = Gtk.ModelButton()
            btn_frz.set_label(_("Unfreeze") if frozen else _("Freeze"))
            btn_frz.connect(
                "clicked",
                lambda _b: (
                    engine.toggle_master_freeze(fader.master_kind, fader.master_id),
                    engine.tick(),
                ),
            )
            vbox.add(btn_frz)
        if fader.master_kind == "rate":
            btn_rst = Gtk.ModelButton()
            btn_rst.set_label(_("Reset 1:1"))
            btn_rst.connect("clicked", lambda _b: fader.set_level(0.5))
            vbox.add(btn_rst)
        vbox.show_all()
        popover.add(vbox)
        popover.popup()

    def _flash_off(self, widget: Gtk.Widget, _event: Gdk.Event) -> None:
        """Flash button released

        Args:
            widget: Button clicked
        """
        if not self.is_learning_midi:
            for index, flash in enumerate(self.flashes):
                if flash == widget:
                    fader_bank = self.app.core.lightshow.fader_bank
                    fader = fader_bank.get_fader(index + 1)
                    if isinstance(fader, FaderSequence) and fader.contents is not None:
                        return
                    self.app.core.action_registry.execute(
                        "fader.flash", fader_bank.active_page, index + 1, False
                    )

    def _on_flash(self, widget: FlashWidget) -> None:
        """Flash button clicked

        Args:
            widget: Button clicked
        """
        if self.is_learning_midi:
            index = self.flashes.index(widget) + 1
            self._select_midi_learn_target(f"flash_{index}")

    def fader_moved(self, fader: FaderWidget) -> None:
        """Fader moved

        Args:
            fader: FaderWidget
        """
        if self.updating_fader:
            return

        if self.is_learning_midi:
            index = self.faders.index(fader) + 1
            self._select_midi_learn_target(f"fader_{index}")
        else:
            value = fader.get_value()
            index = self.faders.index(fader) + 1
            fader_bank = self.app.core.lightshow.fader_bank
            if self.app is not None and hasattr(self.app.core, "action_registry"):
                self.app.core.action_registry.execute(
                    "fader.set_level", fader_bank.active_page, index, value / 255
                )
            else:
                fader_bank.get_fader(index).set_level(value / 255)
            self.refresh_fader_strip(index - 1)

    def _fader_clicked(self, fader: FaderWidget) -> None:
        """Fader clicked

        Args:
            fader: FaderWidget
        """
        if self.is_learning_midi:
            index = self.faders.index(fader) + 1
            self._select_midi_learn_target(f"fader_{index}")

    def update_crossfade_display(
        self,
        val_a: float | None = None,
        val_b: float | None = None,
        toggle_inverted: bool = False,
    ) -> None:
        """Update crossfade faders programmatically without triggering scale_moved.

        Args:
            val_a: New value for scale A (0-255), or None to leave unchanged.
            val_b: New value for scale B (0-255), or None to leave unchanged.
            toggle_inverted: Toggle slider inversion between A and B transitions.
        """
        self.updating_crossfade = True
        try:
            if toggle_inverted:
                inverted = not self.scale_a.get_inverted()
                self.scale_a.set_inverted(inverted)
                self.scale_b.set_inverted(inverted)
            if val_a is not None:
                self.scale_a.set_value(val_a)
            if val_b is not None:
                self.scale_b.set_value(val_b)
        finally:
            self.updating_crossfade = False

    def scale_moved(self, scale: FaderWidget) -> None:
        """Crossfade moved

        Args:
            scale (FaderWidget): crossfade fader
        """
        if self.updating_crossfade:
            return
        if self.is_learning_midi:
            if scale == self.scale_a:
                self._select_midi_learn_target("crossfade_out")
            elif scale == self.scale_b:
                self._select_midi_learn_target("crossfade_in")
        else:
            value = scale.get_value()

            crossfade = self.app.core.crossfade
            if not crossfade:
                return
            if scale == self.scale_a:
                crossfade.scale_a.set_value(int(value))
                self.app.core.emit("playback.xfade_moved", "a", int(value))
                if crossfade.manual:
                    crossfade.scale_moved(crossfade.scale_a)
            elif scale == self.scale_b:
                crossfade.scale_b.set_value(int(value))
                self.app.core.emit("playback.xfade_moved", "b", int(value))
                if crossfade.manual:
                    crossfade.scale_moved(crossfade.scale_b)

    def _scale_clicked(self, scale: FaderWidget) -> None:
        """Crossfade clicked

        Args:
            scale: FaderWidget
        """
        if self.is_learning_midi:
            if scale == self.scale_a:
                self._select_midi_learn_target("crossfade_out")
            elif scale == self.scale_b:
                self._select_midi_learn_target("crossfade_in")

    def _controller_clicked(self, widget: Gtk.Widget) -> None:
        """Controller clicked

        Args:
            widget: Object clicked
        """
        if self.is_learning_midi and widget == self.wheel:
            self._select_midi_learn_target("wheel")
        else:
            self.queue_draw()

    def _on_wheel(
        self, _widget: Gtk.Widget, direction: Gdk.ScrollDirection, step: int
    ) -> None:
        """Wheel for channels level

        Args:
            direction : Up or down
            step : increment or decrement step size
        """
        if self.is_learning_midi:
            return
        ctx = getattr(self.app.core, "edit_context", None)
        if self.app.tabs and ctx is not None:
            if ctx.mode == "blind_cue" and self.app.tabs.tabs.get("sequences"):
                seq_cv = getattr(self.app.tabs.tabs["sequences"], "channels_view", None)
                if seq_cv and hasattr(seq_cv, "wheel_level"):
                    typing.cast(typing.Any, seq_cv).wheel_level(step, direction)
                    return
            if ctx.mode == "blind_independent" and self.app.tabs.tabs.get("indes"):
                inde_cv = getattr(self.app.tabs.tabs["indes"], "channels_view", None)
                if inde_cv and hasattr(inde_cv, "wheel_level"):
                    typing.cast(typing.Any, inde_cv).wheel_level(step, direction)
                    return
        child = self.app.window.get_active_tab() if self.app.window else None
        if self.app.tabs and child in (
            self.app.tabs.tabs["indes"],
            self.app.tabs.tabs["faders"],
            self.app.tabs.tabs["sequences"],
        ):
            channels_view = getattr(child, "channels_view", None)
            if channels_view and hasattr(channels_view, "wheel_level"):
                typing.cast(typing.Any, channels_view).wheel_level(step, direction)
                return
        dir_val = 1 if direction == Gdk.ScrollDirection.UP else -1
        self.app.core.action_registry.execute("channel.wheel_adjust", step, dir_val)

    def _on_live_toggled(self, btn: Gtk.ToggleButton) -> None:
        """Switch main window / edit context to Live mode."""
        if self.updating_edit_context:
            return
        if not btn.get_active():
            self._apply_edit_context(getattr(self.app.core, "edit_context", None))
            return
        if self.app.window is not None and hasattr(self.app.window, "notebook"):
            nb = typing.cast(Gtk.Notebook, self.app.window.notebook)
            nb.set_current_page(0)
            if hasattr(self.app.window, "sync_edit_context"):
                self.app.window.sync_edit_context()
                return
        self.app.core.set_edit_context(EditContext(mode="live"))

    def _on_blind_toggled(self, btn: Gtk.ToggleButton) -> None:
        """Switch main window / edit context to Blind (Sequences) mode."""
        if self.updating_edit_context:
            return
        if not btn.get_active():
            self._apply_edit_context(getattr(self.app.core, "edit_context", None))
            return
        self.app.core.action_registry.execute("gui.tab_open", "sequences")

    def _on_edit_context_changed(self, context: object) -> None:
        """Schedule Virtual Console header badge update on the GTK main loop."""
        GLib.idle_add(self._apply_edit_context, context)

    def _apply_edit_context(self, context: object) -> bool:
        """Render the Live/Blind badge and toggle buttons in Virtual Console."""
        if context is not None and hasattr(context, "format_badge"):
            label_txt, color_hex = typing.cast(typing.Any, context).format_badge()
        else:
            label_txt, color_hex = "Live", "#FFD54F"
        self.edit_context_label.set_markup(
            f'<span foreground="{color_hex}" weight="bold">{label_txt}</span>'
        )
        if hasattr(self, "cmdline_prompt_label"):
            self.cmdline_prompt_label.set_markup(
                f'<span foreground="{color_hex}" weight="bold">{label_txt} &gt; </span>'
            )
        is_live = getattr(context, "mode", "live") == "live"
        self.updating_edit_context = True
        try:
            if hasattr(self, "live_btn"):
                self.live_btn.set_active(is_live)
            if hasattr(self, "blind_btn"):
                self.blind_btn.set_active(not is_live)
        finally:
            self.updating_edit_context = False
        return False

    def _inde_clicked(self, widget: KnobWidget | ToggleWidget) -> None:
        """Independent clicked

        Args:
            widget: Object clicked
        """
        if widget not in self.independent_widgets:
            return

        idx = self.independent_widgets.index(widget)
        inde = self.app.core.lightshow.independents.independents[idx]
        name = f"inde_{inde.number}"

        if self.is_learning_midi:
            self._select_midi_learn_target(name)
            if isinstance(widget, ToggleWidget):
                widget.set_active(False)
        elif isinstance(widget, ToggleWidget):
            if self.updating_independent:
                return
            level = 1.0 if widget.get_active() else 0.0
            if self.app is not None and hasattr(self.app.core, "action_registry"):
                self.app.core.action_registry.execute(
                    "independent.set_level", inde.number, level
                )
            else:
                raw_level = round(level * 255)
                inde.level = raw_level
                inde.update_dmx()

    def _inde_changed(self, widget: Gtk.Widget) -> None:
        """Independent value changed

        Args:
            widget: Object changed
        """
        if self.is_learning_midi:
            return
        if self.updating_independent:
            return
        if widget not in self.independent_widgets:
            return
        idx = self.independent_widgets.index(typing.cast(typing.Any, widget))
        if not isinstance(widget, KnobWidget):
            return

        value = widget.value
        level_float = value / 255.0
        inde = self.app.core.lightshow.independents.independents[idx]
        if self.app is not None and hasattr(self.app.core, "action_registry"):
            self.app.core.action_registry.execute(
                "independent.set_level", inde.number, level_float
            )
        else:
            inde.set_level(int(value))
            self.app.core.emit("independent.level_changed", inde.number, level_float)

    def queue_draw(self) -> None:
        """Synchronize learning states and shortcut display before drawing."""
        show_sc = bool(
            (hasattr(self, "shortcuts_toggle") and self.shortcuts_toggle.get_active())
            or getattr(self, "is_holding_f1", False)
        )
        learning_target = self.app.core.midi.learning if self.app.core.midi else ""
        if hasattr(self, "go_button") and self.go_button:
            self.go_button.is_learning = learning_target == "playback.go"
            self.go_button.show_shortcut = show_sc
        if hasattr(self, "pause") and self.pause:
            self.pause.is_learning = learning_target == "playback.pause"
            self.pause.show_shortcut = show_sc

        for attr in (
            list(self.__dict__.values())
            + list(getattr(self, "faders", []))
            + list(getattr(self, "flashes", []))
            + list(getattr(self, "independent_widgets", []))
        ):
            if isinstance(
                attr,
                (
                    ButtonWidget,
                    ControllerWidget,
                    FaderWidget,
                    FlashWidget,
                    KnobWidget,
                    ToggleWidget,
                ),
            ):
                attr.is_learning = bool(
                    learning_target
                    and attr.text != "None"
                    and learning_target == attr.text
                )
            if isinstance(attr, ButtonWidget):
                attr.show_shortcut = show_sc

        super().queue_draw()

    def update_independent_display(self, number: int, level: float) -> None:
        """Update independent slider or button state in GUI."""
        self.updating_independent = True
        try:
            idx = number - 1
            if 0 <= idx < len(self.independent_widgets):
                widget = self.independent_widgets[idx]
                if isinstance(widget, KnobWidget):
                    widget.value = level * 255
                elif isinstance(widget, ToggleWidget):
                    widget.set_active(level > 0.5)
        finally:
            self.updating_independent = False

    def build_independents(self) -> None:
        """Dynamically build independent widgets based on model configuration."""
        for child in self.independents.get_children():
            self.independents.remove(child)

        self.independent_widgets = []
        indes = self.app.core.lightshow.independents.independents

        for idx, inde in enumerate(indes):
            name = f"inde_{inde.number}"
            if inde.inde_type == IndependentType.BUTTON:
                widget: KnobWidget | ToggleWidget = ToggleWidget(text=name)
                widget.connect("clicked", self._inde_clicked)
                if inde.level > 0.5:
                    widget.set_active(True)
            else:
                widget = KnobWidget(text=name)
                widget.connect("clicked", self._inde_clicked)
                widget.connect("changed", self._inde_changed)
                widget.value = inde.level * 255

            self.independent_widgets.append(widget)
            col = idx % 3
            row = idx // 3
            self.independents.attach(widget, col, row, 1, 1)

        self.independents.show_all()

    def rebuild_independent(self, number: int) -> None:
        """Rebuild a specific independent widget on type change.

        Args:
            number: The independent number (1 to 9).
        """
        idx = number - 1
        if not 0 <= idx < len(self.independent_widgets):
            return

        old_widget = self.independent_widgets[idx]
        self.independents.remove(old_widget)

        inde = self.app.core.lightshow.independents.independents[idx]
        name = f"inde_{inde.number}"

        if inde.inde_type == IndependentType.BUTTON:
            widget: KnobWidget | ToggleWidget = ToggleWidget(text=name)
            widget.connect("clicked", self._inde_clicked)
            if inde.level > 0.5:
                widget.set_active(True)
        else:
            widget = KnobWidget(text=name)
            widget.connect("clicked", self._inde_clicked)
            widget.connect("changed", self._inde_changed)
            widget.value = inde.level * 255

        self.independent_widgets[idx] = widget
        col = idx % 3
        row = idx // 3
        self.independents.attach(widget, col, row, 1, 1)
        widget.show_all()

    @property
    def independent1(self) -> KnobWidget:
        """Get independent 1 widget."""
        return typing.cast(KnobWidget, self.independent_widgets[0])

    @property
    def independent2(self) -> KnobWidget:
        """Get independent 2 widget."""
        return typing.cast(KnobWidget, self.independent_widgets[1])

    @property
    def independent3(self) -> KnobWidget:
        """Get independent 3 widget."""
        return typing.cast(KnobWidget, self.independent_widgets[2])

    @property
    def independent4(self) -> KnobWidget:
        """Get independent 4 widget."""
        return typing.cast(KnobWidget, self.independent_widgets[3])

    @property
    def independent5(self) -> KnobWidget:
        """Get independent 5 widget."""
        return typing.cast(KnobWidget, self.independent_widgets[4])

    @property
    def independent6(self) -> KnobWidget:
        """Get independent 6 widget."""
        return typing.cast(KnobWidget, self.independent_widgets[5])

    @property
    def independent7(self) -> ToggleWidget:
        """Get independent 7 widget."""
        return typing.cast(ToggleWidget, self.independent_widgets[6])

    @property
    def independent8(self) -> ToggleWidget:
        """Get independent 8 widget."""
        return typing.cast(ToggleWidget, self.independent_widgets[7])

    @property
    def independent9(self) -> ToggleWidget:
        """Get independent 9 widget."""
        return typing.cast(ToggleWidget, self.independent_widgets[8])
