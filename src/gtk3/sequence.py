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
from __future__ import annotations

import typing
from gettext import gettext as _
from typing import Optional

from gi.repository import Gdk, Gtk, Pango

from olc.core.playback_arbitrator import PlaybackPriority
from olc.core.tracking import (
    TRACKING_COLORS,
    TrackingDisplayState,
    TrackingEngine,
    classify_channel_tracking_state,
    get_tracking_color,
)
from olc.define import string_to_time, time_to_string
from olc.gtk3.widgets.curve import get_curve_display_name
from olc.gtk3.widgets.curve_popover import CurveSelectionPopover
from olc.gtk3.widgets.seq_channels_view import SeqChannelsView
from olc.show.channel_time import format_channel_ranges, group_channel_times
from olc.show.effect import effect_ref_has_override
from olc.show.sequence import Sequence

if typing.TYPE_CHECKING:
    from gi.repository import Gio

    from olc.core.commandline import CoreCommandLine
    from olc.gtk3.application import Application
    from olc.gtk3.tabs_manager import Tabs
    from olc.gtk3.window import Window
    from olc.show.lightshow import LightShow
    from olc.show.step import Step

__all__ = [
    "TRACKING_COLORS",
    "SeqChannelsView",
    "SequenceTab",
    "TrackingDisplayState",
    "classify_channel_tracking_state",
    "get_tracking_color",
]


def format_step_parts_and_ct_cell(step_obj: Step) -> str:
    """Format the Channel Time / Parts cell label (e.g. '6P', '6P +2', '3', or '')."""
    n_parts = len(getattr(step_obj, "parts", {}) or {})
    n_ct = len(step_obj.channel_time) if step_obj.channel_time else 0
    if n_parts and n_ct:
        return f"{n_parts}P +{n_ct}"
    if n_parts:
        return f"{n_parts}P"
    if n_ct:
        return str(n_ct)
    return ""


def format_step_tooltip(
    step_obj: Step,
    title: str,
    lightshow: typing.Any = None,  # noqa: ANN401
) -> str | None:
    """Return detailed tooltip text for a step column, or None if not applicable."""
    step_parts = getattr(step_obj, "parts", None) or {}
    if title == "Channel Time" and (step_parts or step_obj.channel_time):
        lines: list[str] = []
        for pnum in sorted(step_parts):
            part = step_parts[pnum]
            d_str = time_to_string(part.delay_in)
            t_str = time_to_string(part.time_in)
            timing = f"{d_str}/{t_str}s" if part.delay_in else f"{t_str}s"
            lbl = f" ({part.label})" if part.label else ""
            chs = sorted(part.channels)
            if chs:
                ranges = format_channel_ranges(chs, max_groups=6)
                lines.append(f"Part {pnum}{lbl}: {timing} ({len(chs)} ch): {ranges}")
            else:
                lines.append(f"Part {pnum}{lbl}: {timing}")
        for delay, time_val, channels in group_channel_times(step_obj.channel_time):
            d_str = time_to_string(delay)
            t_str = time_to_string(time_val)
            timing = f"{d_str}/{t_str}s" if delay else f"{t_str}s"
            if len(channels) == 1:
                lines.append(f"Ch {channels[0]}: {timing}")
            else:
                ranges = format_channel_ranges(channels, max_groups=6)
                lines.append(f"{timing} ({len(channels)} ch): {ranges}")
        return "\n".join(lines[:20])

    family_map = {"Pos": "position", "Color": "color", "Beam": "beam"}
    if title in family_map:
        fam = family_map[title]
        d_val = getattr(step_obj, f"delay_{fam}")
        t_val = getattr(step_obj, f"time_{fam}")
        if d_val is not None or t_val is not None:
            d_txt = SequenceTab._format_family_time(d_val) or "inherited"
            t_txt = SequenceTab._format_family_time(t_val) or "inherited"
            return f"{title} — Delay: {d_txt}  Time: {t_txt}"

    cue = step_obj.cue
    if title == "Flags" and cue is not None:
        names = []
        if cue.is_block:
            names.append("Block (B)")
        if cue.is_int_block:
            names.append("Intensity Block (IB)")
        if cue.is_assert:
            names.append("Assert (A)")
        if names:
            return ", ".join(names)

    if title == "Link":
        parts: list[str] = []
        if cue is not None and cue.execute_preset is not None:
            parts.append(f"Preset P{cue.execute_preset:g}")
        link_cue = getattr(step_obj, "link_cue", None)
        if link_cue is not None:
            loops = int(getattr(step_obj, "loop_count", 0))
            loop_txt = "∞" if loops == 0 else str(loops)
            suffix = "" if loops == 1 else "s"
            parts.append(f"Link → Cue {link_cue:g} ({loop_txt} loop{suffix})")
        if parts:
            return "\n".join(parts)

    if title == "Curve":
        cid = int(getattr(step_obj, "curve_id", 0))
        if cid > 0:
            curves = getattr(lightshow, "curves", None) if lightshow else None
            curve = (
                curves.get_curve(cid)
                if curves is not None and hasattr(curves, "get_curve")
                else None
            )
            c_name = getattr(curve, "name", "") if curve is not None else ""
            return f"Curve C{cid}: {c_name}" if c_name else f"Curve C{cid}"

    if title == "Notes" and cue is not None and cue.notes:
        return cue.notes

    if title == "FX" and cue is not None:
        raw_refs = getattr(cue, "effect_refs", None)
        if isinstance(raw_refs, dict) and raw_refs:
            return _format_fx_tooltip(raw_refs)

    return None


def _format_fx_spec_details(spec: dict[str, typing.Any]) -> list[str]:
    """Return human-readable override strings for an effect_refs entry."""
    details: list[str] = []
    rate = float(spec.get("rate_scale", 1.0))
    if abs(rate - 1.0) > 1e-4:
        details.append(f"Rate {round(rate * 100)}%")
    size = float(spec.get("size_scale", 1.0))
    if abs(size - 1.0) > 1e-4:
        details.append(f"Size {round(size * 100)}%")
    groups = spec.get("groups", spec.get("groups_override"))
    if groups is not None:
        details.append(f"Groups {int(groups)}")
    blocks = spec.get("blocks", spec.get("blocks_override"))
    if blocks is not None:
        details.append(f"Blocks {int(blocks)}")
    wings = spec.get("wings", spec.get("wings_override"))
    if wings is not None:
        details.append(f"Wings {int(wings)}")
    direction = spec.get("direction", spec.get("direction_override"))
    if direction is not None:
        details.append(f"Dir {direction}")
    delay = float(spec.get("delay", 0.0) or 0.0)
    if delay > 1e-4:
        details.append(f"Delay {delay:g}s")
    offset = float(spec.get("phase_offset_deg", 0.0) or 0.0)
    if abs(offset) > 1e-4:
        details.append(f"Offset {offset:g}°")
    axis = spec.get("axis_deg", spec.get("axis_deg_override"))
    if axis is not None:
        details.append(f"Axis {float(axis):g}°")
    return details


def _format_fx_tooltip(
    raw_refs: dict[int, list[dict[str, typing.Any]]],
) -> str | None:
    """Format detailed tooltip lines for Cue.effect_refs."""
    stopped: list[int] = []
    grouped: dict[tuple[float, tuple[str, ...]], list[int]] = {}
    for ch_raw, specs in raw_refs.items():
        if not isinstance(specs, list):
            continue
        ch = int(ch_raw)
        for spec in specs:
            if not isinstance(spec, dict):
                continue
            if spec.get("stop"):
                stopped.append(ch)
                continue
            fx_num = spec.get("effect", spec.get("effect_number"))
            if fx_num is None:
                continue
            fx_id = float(fx_num)
            details = tuple(_format_fx_spec_details(spec))
            grouped.setdefault((fx_id, details), []).append(ch)

    lines: list[str] = []
    for (fx_id, details), chs in sorted(grouped.items()):
        fx_str = str(int(fx_id)) if fx_id.is_integer() else f"{fx_id:g}"
        star = "*" if details else ""
        ch_txt = format_channel_ranges(sorted(chs), max_groups=6)
        if details:
            lines.append(f"FX {fx_str}{star} (ch {ch_txt}): {', '.join(details)}")
        else:
            lines.append(f"FX {fx_str} (ch {ch_txt})")
    if stopped:
        ch_txt = format_channel_ranges(sorted(stopped), max_groups=6)
        lines.append(f"Stop FX (ch {ch_txt})")
    return "\n".join(lines[:20]) if lines else None


# pylint: disable=too-many-instance-attributes, too-many-lines, too-many-public-methods
class SequenceTab(Gtk.Grid):
    """Tab to edit sequences"""

    app: Application
    lightshow: LightShow
    tabs: Tabs
    window: Window
    settings: Gio.Settings
    commandline: CoreCommandLine

    def __init__(self, app: Application) -> None:
        self.app = app
        self.lightshow = app.core.lightshow
        self.tabs = app.tabs if app.tabs is not None else typing.cast(typing.Any, None)
        self.window = (
            app.window if app.window is not None else typing.cast(typing.Any, None)
        )
        self.settings = app.settings
        self.commandline = app.core.commandline

        Gtk.Grid.__init__(self)
        self.set_column_homogeneous(True)
        self._updating_flag_btns: bool = False
        self._setup_header_bar()
        self._setup_sequences_list()
        self._setup_cues_list()
        header_scroll = Gtk.ScrolledWindow()
        header_scroll.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.NEVER)
        header_scroll.set_shadow_type(Gtk.ShadowType.NONE)
        header_scroll.add(self.header_box)

        seq_scroll = Gtk.ScrolledWindow()
        seq_scroll.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        seq_scroll.set_min_content_height(90)
        seq_scroll.add(self.treeview1)

        self.attach(header_scroll, 0, 0, 1, 1)
        self.attach_next_to(seq_scroll, header_scroll, Gtk.PositionType.BOTTOM, 1, 1)
        self.attach_next_to(self.paned, seq_scroll, Gtk.PositionType.BOTTOM, 1, 1)

    def _setup_header_bar(self) -> None:
        """Create two-row top bar for sequence management, modes, flags & playback."""
        self.header_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.header_box.set_margin_start(6)
        self.header_box.set_margin_end(6)
        self.header_box.set_margin_top(4)
        self.header_box.set_margin_bottom(2)

        row1 = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)

        self.new_seq_btn = Gtk.Button(label=_("+ New"))
        self.new_seq_btn.set_tooltip_text(_("Create a new secondary sequence"))
        self.new_seq_btn.connect("clicked", lambda *_: self.create_new_sequence())
        row1.pack_start(self.new_seq_btn, False, False, 0)

        self.delete_seq_btn = Gtk.Button(label=_("Delete"))
        self.delete_seq_btn.set_tooltip_text(
            _("Delete the selected secondary sequence")
        )
        self.delete_seq_btn.connect(
            "clicked", lambda *_: self.delete_selected_sequence()
        )
        row1.pack_start(self.delete_seq_btn, False, False, 0)

        row1.pack_start(
            Gtk.Separator(orientation=Gtk.Orientation.VERTICAL), False, False, 2
        )

        initial_tracking = getattr(self.lightshow.main_playback, "tracking_mode", False)
        self.tracking_mode_btn = Gtk.ToggleButton(
            label=_("Tracking") if initial_tracking else _("Cue-Only")
        )
        self.tracking_mode_btn.set_tooltip_text(_("Toggle Tracking vs Cue-Only mode"))
        self.tracking_mode_btn.set_active(initial_tracking)
        self.tracking_mode_btn.connect("toggled", self._on_tracking_mode_toggled)
        row1.pack_start(self.tracking_mode_btn, False, False, 0)

        initial_mib = getattr(self.lightshow.main_playback, "mib_enabled", True)
        self.mib_btn = Gtk.ToggleButton(
            label=_("MIB: ON") if initial_mib else _("MIB: OFF")
        )
        self.mib_btn.set_tooltip_text(_("Toggle Move In Black (MIB)"))
        self.mib_btn.set_active(initial_mib)
        self.mib_btn.connect("toggled", self._on_mib_toggled)
        row1.pack_start(self.mib_btn, False, False, 0)

        self.seq_priority_combo = Gtk.ComboBoxText()
        self.seq_priority_combo.set_tooltip_text(
            _("Selected sequence playback priority")
        )
        for prio_val, prio_lbl in (
            (PlaybackPriority.LOW, _("Low")),
            (PlaybackPriority.NORMAL, _("Normal")),
            (PlaybackPriority.HIGH, _("High")),
            (PlaybackPriority.SUPER, _("Super")),
        ):
            self.seq_priority_combo.append(str(int(prio_val)), prio_lbl)
        self.seq_priority_combo.set_active_id(str(int(PlaybackPriority.NORMAL)))
        self.seq_priority_combo.connect("changed", self._on_seq_priority_changed)
        row1.pack_start(self.seq_priority_combo, False, False, 0)

        self.goback_mode_combo = Gtk.ComboBoxText()
        self.goback_mode_combo.set_tooltip_text(
            _("GoBack timing mode for selected sequence")
        )
        for mode_id, mode_lbl in (
            ("default", _("GoBack: Default")),
            ("cut", _("GoBack: Cut (0s)")),
            ("cue", _("GoBack: Cue Time")),
        ):
            self.goback_mode_combo.append(mode_id, mode_lbl)
        initial_goback_mode = getattr(
            self.lightshow.main_playback, "goback_time_mode", "default"
        )
        self.goback_mode_combo.set_active_id(
            initial_goback_mode
            if initial_goback_mode in ("default", "cut", "cue")
            else "default"
        )
        self.goback_mode_combo.connect("changed", self._on_goback_mode_changed)
        row1.pack_start(self.goback_mode_combo, False, False, 0)

        row1.pack_start(
            Gtk.Separator(orientation=Gtk.Orientation.VERTICAL), False, False, 2
        )

        self.block_btn = Gtk.ToggleButton(label=_("Block"))
        self.block_btn.set_tooltip_text(_("Toggle Block flag (B) on selected cue"))
        self.block_btn.connect("toggled", self._on_flag_toggled, "cue.set_block")
        row1.pack_start(self.block_btn, False, False, 0)

        self.int_block_btn = Gtk.ToggleButton(label=_("Int Block"))
        self.int_block_btn.set_tooltip_text(
            _("Toggle Intensity Block flag (IB) on selected cue")
        )
        self.int_block_btn.connect(
            "toggled", self._on_flag_toggled, "cue.set_int_block"
        )
        row1.pack_start(self.int_block_btn, False, False, 0)

        self.assert_btn = Gtk.ToggleButton(label=_("Assert"))
        self.assert_btn.set_tooltip_text(_("Toggle Assert flag (A) on selected cue"))
        self.assert_btn.connect("toggled", self._on_flag_toggled, "cue.set_assert")
        row1.pack_start(self.assert_btn, False, False, 0)

        row2 = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)

        self.seq_go_btn = Gtk.Button(label=_("Go"))
        self.seq_go_btn.connect(
            "clicked",
            lambda *_: self.app.core.action_registry.execute(
                "sequence.go", self.get_selected_sequence_index()
            ),
        )
        row2.pack_start(self.seq_go_btn, False, False, 0)

        self.seq_pause_btn = Gtk.Button(label=_("Pause"))
        self.seq_pause_btn.connect(
            "clicked",
            lambda *_: self.app.core.action_registry.execute(
                "sequence.pause", self.get_selected_sequence_index()
            ),
        )
        row2.pack_start(self.seq_pause_btn, False, False, 0)

        self.seq_assert_btn = Gtk.Button(label=_("Assert Seq"))
        self.seq_assert_btn.connect(
            "clicked",
            lambda *_: self.app.core.action_registry.execute(
                "sequence.assert", self.get_selected_sequence_index()
            ),
        )
        row2.pack_start(self.seq_assert_btn, False, False, 0)

        self.seq_release_btn = Gtk.Button(label=_("Release"))
        self.seq_release_btn.connect(
            "clicked",
            lambda *_: self.app.core.action_registry.execute(
                "sequence.release", self.get_selected_sequence_index()
            ),
        )
        row2.pack_start(self.seq_release_btn, False, False, 0)

        self.seq_release_all_btn = Gtk.Button(label=_("Release All"))
        self.seq_release_all_btn.connect(
            "clicked",
            lambda *_: self.app.core.action_registry.execute("sequence.release_all"),
        )
        row2.pack_start(self.seq_release_all_btn, False, False, 0)

        self.header_box.pack_start(row1, False, False, 0)
        self.header_box.pack_start(row2, False, False, 0)

    def get_selected_sequence_index(self) -> float:
        """Return currently selected sequence index in treeview1 (default 1.0)."""
        if not hasattr(self, "treeview1"):
            return 1.0
        model, tree_iter = self.treeview1.get_selection().get_selected()
        if tree_iter is not None:
            return float(model.get_value(tree_iter, 0))
        return 1.0

    def _sync_seq_priority_combo(self) -> None:
        seq_idx = self.get_selected_sequence_index()
        seq = (
            self.lightshow.main_playback
            if seq_idx == 1.0
            else self.lightshow.get_sequence(seq_idx)
        )
        if seq is None:
            return
        self._updating_flag_btns = True
        try:
            self.seq_priority_combo.set_active_id(str(int(seq.priority)))
        finally:
            self._updating_flag_btns = False

    def _on_seq_priority_changed(self, combo: Gtk.ComboBoxText) -> None:
        if self._updating_flag_btns:
            return
        active_id = combo.get_active_id()
        if active_id is None:
            return
        self.app.core.action_registry.execute(
            "sequence.set_playback_options",
            self.get_selected_sequence_index(),
            priority=int(active_id),
        )

    def _sync_goback_mode_combo(self) -> None:
        seq_idx = self.get_selected_sequence_index()
        seq = (
            self.lightshow.main_playback
            if seq_idx == 1.0
            else self.lightshow.get_sequence(seq_idx)
        )
        if seq is None or not hasattr(self, "goback_mode_combo"):
            return
        mode = getattr(seq, "goback_time_mode", "default")
        if mode not in ("default", "cut", "cue"):
            mode = "default"
        self._updating_flag_btns = True
        try:
            if self.goback_mode_combo.get_active_id() != mode:
                self.goback_mode_combo.set_active_id(mode)
        finally:
            self._updating_flag_btns = False

    def _on_goback_mode_changed(self, combo: Gtk.ComboBoxText) -> None:
        if self._updating_flag_btns:
            return
        active_id = combo.get_active_id()
        if active_id is None:
            return
        self.set_goback_time_mode(active_id)

    def set_goback_time_mode(self, mode: str) -> None:
        """Set GoBack timing mode ('default', 'cut', or 'cue') on active sequence."""
        seq = self.get_selected_sequence() or self.lightshow.main_playback
        self.window.app.core.action_registry.execute(
            "sequence.set_goback_mode", seq.index, mode
        )

    def _on_flag_toggled(self, button: Gtk.ToggleButton, action_name: str) -> None:
        if self._updating_flag_btns:
            return
        sequence = self.get_selected_sequence()
        step = self.get_selected_step()
        if sequence is None or step is None or step >= len(sequence.steps):
            return
        cue = sequence.steps[step].cue
        if cue is None:
            return
        self.window.app.core.action_registry.execute(
            action_name, cue.number, button.get_active(), int(sequence.index)
        )

    def _sync_flag_buttons(self) -> None:
        """Synchronize Block / Int Block / Assert toggle buttons with selected cue."""
        if not hasattr(self, "block_btn"):
            return
        sequence = self.get_selected_sequence()
        step = self.get_selected_step()
        cue = (
            sequence.steps[step].cue
            if sequence is not None and step is not None and step < len(sequence.steps)
            else None
        )
        self._updating_flag_btns = True
        try:
            has_cue = cue is not None
            for btn, attr in (
                (self.block_btn, "is_block"),
                (self.int_block_btn, "is_int_block"),
                (self.assert_btn, "is_assert"),
            ):
                btn.set_sensitive(has_cue)
                btn.set_active(bool(getattr(cue, attr, False)) if cue else False)
        finally:
            self._updating_flag_btns = False

    def _on_tracking_mode_toggled(self, button: Gtk.ToggleButton) -> None:
        self.set_tracking_mode(button.get_active())

    def set_tracking_mode(self, enabled: bool) -> None:
        """Set Tracking mode (True) or Cue-Only mode (False) on active sequence."""
        seq = self.get_selected_sequence() or self.lightshow.main_playback
        self.window.app.core.action_registry.execute(
            "sequence.set_tracking_mode", seq.index, enabled
        )
        if self.tracking_mode_btn.get_active() != enabled:
            self.tracking_mode_btn.set_active(enabled)
        self.tracking_mode_btn.set_label(_("Tracking") if enabled else _("Cue-Only"))
        self.channels_view.flowbox.invalidate_filter()
        self.channels_view.flowbox.queue_draw()
        if hasattr(self, "liststore2"):
            self.on_sequence_changed(step_idx=self.get_selected_step())

    def toggle_tracking_mode(self) -> bool:
        """Toggle between Cue-Only and Tracking mode and return new state."""
        seq = self.get_selected_sequence() or self.lightshow.main_playback
        new_state = not getattr(seq, "tracking_mode", False)
        self.set_tracking_mode(new_state)
        return new_state

    def _on_mib_toggled(self, button: Gtk.ToggleButton) -> None:
        self.set_mib_enabled(button.get_active())

    def set_mib_enabled(self, enabled: bool) -> None:
        """Enable or disable Move In Black (MIB) on active sequence."""
        seq = self.get_selected_sequence() or self.lightshow.main_playback
        self.window.app.core.action_registry.execute(
            "sequence.set_mib_enabled", seq.index, enabled
        )
        if self.mib_btn.get_active() != enabled:
            self.mib_btn.set_active(enabled)
        self.mib_btn.set_label(_("MIB: ON") if enabled else _("MIB: OFF"))
        self.channels_view.flowbox.invalidate_filter()
        self.channels_view.flowbox.queue_draw()

    def toggle_mib_mode(self) -> bool:
        """Toggle Move In Black (MIB) mode and return new state."""
        seq = self.get_selected_sequence() or self.lightshow.main_playback
        new_state = not getattr(seq, "mib_enabled", True)
        self.set_mib_enabled(new_state)
        return new_state

    def _populate_sequences_list(self) -> None:
        """Populate liststore1 sorted by ascending sequence number."""
        sequences = [self.lightshow.main_playback, *self.lightshow.sequences]
        sequences.sort(key=lambda seq: seq.index)
        for seq in sequences:
            self.liststore1.append([seq.index, seq.text])

    def _setup_sequences_list(self) -> None:
        """Setup the sequence selection list"""
        self.liststore1 = Gtk.ListStore(int, str)
        self._populate_sequences_list()

        self.treeview1 = Gtk.TreeView(model=self.liststore1)
        self.treeview1.set_enable_search(False)
        self.treeview1.get_selection().connect("changed", self.on_sequence_changed)

        for i, column_title in enumerate(["Seq", "Name"]):
            renderer = Gtk.CellRendererText()
            if i == 1:
                renderer.set_property("editable", True)
                renderer.set_property("ellipsize", Pango.EllipsizeMode.END)
                renderer.connect("edited", self._on_sequence_name_edited)
            column = Gtk.TreeViewColumn(column_title, renderer)
            column.add_attribute(renderer, "text", i)
            self.treeview1.append_column(column)

    def _on_sequence_name_edited(
        self, _widget: Gtk.CellRendererText, path: str, new_text: str
    ) -> None:
        """Rename the edited sequence via sequence.rename action."""
        seq_idx = float(self.liststore1[path][0])
        self.window.app.core.action_registry.execute(
            "sequence.rename", seq_idx, new_text
        )

    def _setup_cues_list(self) -> None:
        """Setup the cues layout"""
        self.paned = Gtk.Paned(orientation=Gtk.Orientation.VERTICAL)
        self.paned.set_position(300)

        self.channels_view = SeqChannelsView(app=self.window.app)
        self.paned.add1(self.channels_view)

        self.liststore2 = Gtk.TreeStore(
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            str,
            bool,
            str,
            str,
            str,
            str,
            str,
            int,
            int,
        )
        self.link_column: Gtk.TreeViewColumn | None = None
        self.curve_column: Gtk.TreeViewColumn | None = None
        self._active_curve_step: tuple[float, int, int] | None = None
        self.step_curve_popover = CurveSelectionPopover(
            self.lightshow, self._on_step_curve_selected
        )
        self.treeview2 = Gtk.TreeView(model=self.liststore2)
        self.treeview2.set_enable_search(False)
        self.treeview2.set_has_tooltip(True)
        self.treeview2.connect("cursor-changed", self.on_cue_changed)
        self.treeview2.connect("row-activated", self.on_row_activated)
        self.treeview2.connect("query-tooltip", self._on_treeview2_query_tooltip)
        self.treeview2.connect("button-press-event", self._on_treeview2_button_press)

        column_specs: list[tuple[str, int, typing.Callable[..., None] | None]] = [
            ("Step", 0, None),
            ("Cue", 1, None),
            ("Text", 2, self.text_edited),
            ("Wait", 3, self.wait_edited),
            ("Delay Out", 4, self.delay_out_edited),
            ("Out", 5, self.out_edited),
            ("Delay In", 6, self.delay_in_edited),
            ("In", 7, self.in_edited),
            ("Pos", 8, self.pos_edited),
            ("Color", 9, self.color_edited),
            ("Beam", 10, self.beam_edited),
            ("Channel Time", 11, None),
            ("FX", 12, None),
            ("Flags", 15, None),
            ("Total", 16, None),
            ("Link", 17, None),
            ("Curve", 19, None),
            ("Notes", 18, self.notes_edited),
        ]
        for view_idx, (column_title, model_idx, edit_cb) in enumerate(column_specs):
            renderer = Gtk.CellRendererText()
            if view_idx % 2 == 0:
                renderer.set_property("background-rgba", Gdk.RGBA(alpha=0.03))

            if edit_cb is not None:
                renderer.set_property("editable", True)
                renderer.connect("edited", edit_cb)
                renderer.connect("editing-started", self._on_editing_started)

            column = Gtk.TreeViewColumn(column_title, renderer)
            column.add_attribute(renderer, "text", model_idx)
            if model_idx == 2:
                column.set_min_width(200)
                column.set_resizable(True)
            elif model_idx == 12:
                column.add_attribute(renderer, "foreground", 13)
                column.add_attribute(renderer, "foreground-set", 14)
            elif model_idx == 17:
                self.link_column = column
            elif model_idx == 19:
                self.curve_column = column
            elif model_idx == 18:
                column.set_min_width(150)
                column.set_resizable(True)

            self.treeview2.append_column(column)

        self.scrollable2 = Gtk.ScrolledWindow()
        self.scrollable2.set_vexpand(True)
        self.scrollable2.set_hexpand(True)
        self.scrollable2.add(self.treeview2)
        self.paned.add2(self.scrollable2)

    def refresh(self) -> None:
        """Refresh display while preserving selected sequence and step."""
        selected_seq_index = None
        selected_step = self.get_selected_step()
        path, _focus_column = self.treeview1.get_cursor()
        if path:
            row = path.get_indices()[0]
            if row < len(self.liststore1):
                selected_seq_index = self.liststore1[row][0]

        self.liststore1.clear()
        self._populate_sequences_list()
        self.treeview1.set_model(self.liststore1)

        selected_iter = None
        if selected_seq_index is not None:
            for row in self.liststore1:
                if row[0] == selected_seq_index:
                    selected_iter = row.iter
                    break

        if selected_iter is not None:
            path = self.liststore1.get_path(selected_iter)
            self.treeview1.set_cursor(path, None, False)
        else:
            path = Gtk.TreePath.new_first()
            self.treeview1.set_cursor(path, None, False)
            selected_step = None
        self.on_sequence_changed(step_idx=selected_step)
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()
        if self.window is not None and hasattr(self.window, "sync_edit_context"):
            self.window.sync_edit_context()

    def refresh_cue_row_in_place(self, sequence_id: int, cue_number: float) -> None:
        """Update a single cue row's metadata cells in-place without rebuilding."""
        seq = self.get_selected_sequence()
        if seq is None or int(seq.index) != int(sequence_id):
            return
        step_idx = next(
            (
                idx
                for idx, s in enumerate(seq.steps)
                if idx >= 1 and s.cue is not None and s.cue.number == cue_number
            ),
            None,
        )
        if step_idx is None:
            return
        row_idx = step_idx - 1
        if row_idx < 0 or row_idx >= len(self.liststore2):
            return
        step_obj = seq.steps[step_idx]
        cue = step_obj.cue
        row_iter = self.liststore2.get_iter(Gtk.TreePath.new_from_indices([row_idx]))
        fx_text, fx_color = self._format_step_fx_status(seq, step_idx)
        self.liststore2[row_iter][12] = fx_text
        self.liststore2[row_iter][13] = fx_color or ""
        self.liststore2[row_iter][14] = fx_color is not None
        self.liststore2[row_iter][15] = self._format_cue_flags(cue)
        self.liststore2[row_iter][16] = time_to_string(step_obj.total_time)
        self.liststore2[row_iter][18] = cue.notes if cue is not None else ""
        self._sync_flag_buttons()

    def get_selected_sequence(self) -> Optional[Sequence]:
        """Get selected sequence

        Returns:
            Selected sequence or None
        """
        sequence = None
        path, _focus_column = self.treeview1.get_cursor()
        if path:
            row = path.get_indices()[0]
            sequence_number = self.liststore1[row][0]
            if sequence_number == 1:
                sequence = self.lightshow.main_playback
            else:
                sequence = self.lightshow.get_sequence(sequence_number)
        return sequence

    def _resolve_row_step_and_part(self, path: Gtk.TreePath | str) -> tuple[int, int]:
        """Return ``(step_index, part_number)`` for a row in ``liststore2``."""
        row = self.liststore2[path]
        return int(row[21]), int(row[20])

    def get_selected_step(self) -> Optional[int]:
        """Get selected step (works on both Step rows and child Part rows).

        Returns:
            Selected step or None
        """
        tree_selection = self.treeview2.get_selection()
        model, treeiter = tree_selection.get_selected()
        if not treeiter:
            return None
        try:
            step = int(model[treeiter][21])
            sequence = self.get_selected_sequence()
            if sequence and 0 <= step < len(sequence.steps):
                return step
        except (IndexError, ValueError, TypeError):
            pass
        return None

    def on_row_activated(
        self, _treeview: Gtk.TreeView, path: Gtk.TreePath, column: Gtk.TreeViewColumn
    ) -> None:
        """Open Channel Time Edition if double clicked

        Args:
            path: Gtk.TreePath
            column: Column number
        """
        # Find double clicked cell
        columns = self.treeview2.get_columns()
        col_nb = 0
        for col in columns:
            if col == column:
                break
            col_nb += 1
        # Double click on Channel Time
        if col_nb == 11:
            sequence = self.get_selected_sequence()
            step, _part_num = self._resolve_row_step_and_part(path)
            if sequence and 0 <= step < len(sequence.steps):
                self.window.app.channeltime(sequence, step)

    def wait_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Wait edited"""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        if part_num > 0:
            return
        time = string_to_time(text)
        self.window.app.core.action_registry.execute(
            "step.update_times", sequence.index, step, wait=time
        )

    def out_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Time Out edited"""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        time = string_to_time(text)
        if part_num > 0:
            self.window.app.core.action_registry.execute(
                "step.part.update", sequence.index, step, part_num, time_out=time
            )
        else:
            self.window.app.core.action_registry.execute(
                "step.update_times", sequence.index, step, time_out=time
            )

    def in_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Time in edited"""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        time = string_to_time(text)
        if part_num > 0:
            self.window.app.core.action_registry.execute(
                "step.part.update", sequence.index, step, part_num, time_in=time
            )
        else:
            self.window.app.core.action_registry.execute(
                "step.update_times", sequence.index, step, time_in=time
            )

    def delay_out_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Delay Out edited"""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        time = string_to_time(text)
        if part_num > 0:
            self.window.app.core.action_registry.execute(
                "step.part.update", sequence.index, step, part_num, delay_out=time
            )
        else:
            self.window.app.core.action_registry.execute(
                "step.update_times", sequence.index, step, delay_out=time
            )

    def delay_in_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Delay In edited"""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        time = string_to_time(text)
        if part_num > 0:
            self.window.app.core.action_registry.execute(
                "step.part.update", sequence.index, step, part_num, delay_in=time
            )
        else:
            self.window.app.core.action_registry.execute(
                "step.update_times", sequence.index, step, delay_in=time
            )

    def _edit_family_timing(self, path: Gtk.TreePath, text: str, family: str) -> None:
        """Update family delay/fade timing ('delay/time', 'time', or '' to reset)."""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        raw = text.strip()
        if part_num > 0:
            part_kwargs: dict[str, float | None]
            if raw == "":
                part_kwargs = {f"time_{family}": None, f"delay_{family}": None}
            elif "/" in raw:
                d_part, t_part = (p.strip() for p in raw.split("/", 1))
                d_val_p = None if d_part in ("", "-") else string_to_time(d_part)
                t_val_p = None if t_part in ("", "-") else string_to_time(t_part)
                part_kwargs = {f"delay_{family}": d_val_p, f"time_{family}": t_val_p}
            else:
                part_kwargs = {f"time_{family}": string_to_time(raw)}
            self.window.app.core.action_registry.execute(
                "step.part.update", sequence.index, step, part_num, **part_kwargs
            )
            return

        kwargs: dict[str, float]
        if raw == "":
            kwargs = {f"time_{family}": -1.0, f"delay_{family}": -1.0}
        elif "/" in raw:
            d_part, t_part = (p.strip() for p in raw.split("/", 1))
            d_val = -1.0 if d_part in ("", "-") else string_to_time(d_part)
            t_val = -1.0 if t_part in ("", "-") else string_to_time(t_part)
            kwargs = {f"delay_{family}": d_val, f"time_{family}": t_val}
        else:
            kwargs = {f"time_{family}": string_to_time(raw)}
        self.window.app.core.action_registry.execute(
            "step.update_times", sequence.index, step, **kwargs
        )

    def pos_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Position family time edited (empty string resets to inherited None)."""
        self._edit_family_timing(path, text, "position")

    def color_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Color family time edited (empty string resets to inherited None)."""
        self._edit_family_timing(path, text, "color")

    def beam_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Beam family time edited (empty string resets to inherited None)."""
        self._edit_family_timing(path, text, "beam")

    def notes_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Cue notes edited inline."""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        if part_num > 0:
            return
        cue = sequence.steps[step].cue
        if cue is None:
            return
        self.window.app.core.action_registry.execute(
            "cue.set_notes", cue.number, text, int(sequence.index)
        )

    def text_edited(
        self, _widget: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        """Step or Cue Part Text edited"""
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step, part_num = self._resolve_row_step_and_part(path)
        if part_num > 0:
            self.window.app.core.action_registry.execute(
                "step.part.update", sequence.index, step, part_num, label=text
            )
        else:
            self.window.app.core.action_registry.execute(
                "step.update_text", sequence.index, step, text
            )

    def _on_editing_started(
        self,
        _renderer: Gtk.CellRenderer,
        editable: Gtk.CellEditable,
        _path: str,
    ) -> None:
        """Grab focus on editable when cell editing begins."""
        if isinstance(editable, Gtk.Widget):
            editable.grab_focus()

    def on_cue_changed(self, _treeview: Gtk.TreeView) -> None:
        """Select cue"""
        self._sync_flag_buttons()
        self.channels_view.update()
        if self.window is not None and hasattr(self.window, "sync_edit_context"):
            self.window.sync_edit_context()

    def on_sequence_changed(
        self, _selection: Gtk.TreeSelection | None = None, step_idx: int | None = None
    ) -> None:
        """Select Sequence"""
        if step_idx is None:
            step_idx = self.get_selected_step()
        if step_idx is None:
            step_idx = 1
        # Detach model to avoid multiple layout updates during population
        self.treeview2.set_model(None)
        # Empty ListStore
        self.liststore2.clear()
        # Display Sequence
        self.populate_liststore(step_idx)
        self._sync_seq_priority_combo()
        self._sync_goback_mode_combo()

    def on_close_icon(self, _widget: Gtk.Widget) -> None:
        """Close Tab on close clicked"""
        self.tabs.close("sequences")

    def select_previous_item(self) -> None:
        """Previous Cue"""
        path, _focus_column = self.treeview2.get_cursor()
        if path:
            if path.prev():
                self.treeview2.set_cursor(path)
        else:
            path = Gtk.TreePath.new_first()
            self.treeview2.set_cursor(path)

    def select_next_item(self) -> None:
        """Next Cue"""
        path, _focus_column = self.treeview2.get_cursor()
        if path:
            path.next()
        else:
            path = Gtk.TreePath.new_first()

        self.treeview2.set_cursor(path)

    def _keypress_delete(self) -> None:
        """Delete selected Step"""
        sequence = self.get_selected_sequence()
        step = self.get_selected_step()
        if sequence and step is not None:
            self.window.app.core.action_registry.execute(
                "sequence.delete_step", sequence.index, step
            )

    def rename_selected(self) -> None:
        """Start editing the text cell of the selected step."""
        path, _focus_column = self.treeview2.get_cursor()
        col = self.treeview2.get_column(2)
        if path is not None and col is not None:
            self.treeview2.grab_focus()
            self.treeview2.set_cursor(path, col, True)

    def create_new_sequence(self) -> None:
        """Create a new secondary sequence using the next available index."""
        next_idx = max((int(s.index) for s in self.lightshow.sequences), default=1) + 1
        self.window.app.core.action_registry.execute("sequence.new", float(next_idx))

    def delete_selected_sequence(self) -> None:
        """Delete the currently selected secondary sequence."""
        seq_idx = self.get_selected_sequence_index()
        if seq_idx <= 1.0:
            return
        self.window.app.core.action_registry.execute("sequence.delete", seq_idx)

    @staticmethod
    def _format_family_time(val: Optional[float]) -> str:
        """Format an optional family transition time for TreeView display."""
        if val is None:
            return ""
        if val == 0.0:
            return "0"
        return time_to_string(val)

    @classmethod
    def _format_family_timing(
        cls, delay: Optional[float], fade: Optional[float]
    ) -> str:
        """Format optional family delay and fade time ('time' or 'delay/time')."""
        fade_str = cls._format_family_time(fade)
        if delay is None:
            return fade_str
        delay_str = cls._format_family_time(delay)
        return f"{delay_str}/{fade_str or '-'}"

    @staticmethod
    def _format_cue_flags(cue: object | None) -> str:
        """Return compact flag string ('B', 'IB', 'A') for a Cue."""
        if cue is None:
            return ""
        flags: list[str] = []
        if getattr(cue, "is_block", False):
            flags.append("B")
        if getattr(cue, "is_int_block", False):
            flags.append("IB")
        if getattr(cue, "is_assert", False):
            flags.append("A")
        return " ".join(flags)

    def _on_treeview2_query_tooltip(
        self,
        treeview: Gtk.TreeView,
        x: int,
        y: int,
        keyboard_mode: bool,
        tooltip: Gtk.Tooltip,
    ) -> bool:
        """Provide tooltips for Channel Time, IFCB timings, Flags, and Notes."""
        if keyboard_mode:
            return False
        bx, by = treeview.convert_widget_to_bin_window_coords(x, y)
        hit = treeview.get_path_at_pos(bx, by)
        if hit is None:
            return False
        path, col, _cx, _cy = hit
        if path is None or col is None:
            return False
        sequence = self.get_selected_sequence()
        if sequence is None:
            return False
        step_idx, _part_num = self._resolve_row_step_and_part(path)
        if step_idx < 0 or step_idx >= len(sequence.steps):
            return False
        text = format_step_tooltip(
            sequence.steps[step_idx],
            col.get_title() or "",
            lightshow=self.lightshow,
        )
        if not text:
            return False
        tooltip.set_text(text)
        return True

    @staticmethod
    def _format_step_fx_status(sequence: Sequence, step: int) -> tuple[str, str | None]:
        """Return (label, foreground_hex) summarizing effects for a sequence step."""
        cue = sequence.steps[step].cue
        if cue is None:
            return "", None

        raw_refs = getattr(cue, "effect_refs", None)
        started_fx: set[float] = set()
        overridden_fx: set[float] = set()
        has_stop = False
        if isinstance(raw_refs, dict):
            for specs in raw_refs.values():
                if not isinstance(specs, list):
                    continue
                for spec in specs:
                    if not isinstance(spec, dict):
                        continue
                    if spec.get("stop"):
                        has_stop = True
                        continue
                    fx_num = spec.get("effect")
                    if fx_num is None:
                        fx_num = spec.get("effect_number")
                    if fx_num is not None:
                        fx_val = float(fx_num)
                        started_fx.add(fx_val)
                        if effect_ref_has_override(spec):
                            overridden_fx.add(fx_val)

        tracked_only_fx: set[float] = set()
        tracked_overridden_fx: set[float] = set()
        if getattr(sequence, "tracking_mode", False):
            resolved = TrackingEngine.resolve_step_effects(
                sequence, step, tracking_mode=True
            )
            resolved_fx: set[float] = set()
            for specs in resolved.values():
                if not isinstance(specs, list):
                    continue
                for spec in specs:
                    if not isinstance(spec, dict) or spec.get("stop"):
                        continue
                    fx_num = spec.get("effect")
                    if fx_num is None:
                        fx_num = spec.get("effect_number")
                    if fx_num is not None:
                        fx_val = float(fx_num)
                        resolved_fx.add(fx_val)
                        if effect_ref_has_override(spec):
                            tracked_overridden_fx.add(fx_val)
            tracked_only_fx = resolved_fx - started_fx

        def _fmt_fx(nums: set[float], ov: set[float]) -> str:
            items: list[str] = []
            for n in sorted(nums):
                num_str = str(int(n)) if n.is_integer() else f"{n:g}"
                items.append(f"{num_str}*" if n in ov else num_str)
            return ",".join(items)

        parts: list[str] = []
        if started_fx:
            parts.append(f"FX {_fmt_fx(started_fx, overridden_fx)}")
        if tracked_only_fx:
            parts.append(f"FX {_fmt_fx(tracked_only_fx, tracked_overridden_fx)} (T)")
        if has_stop:
            parts.append("Stop FX")

        if not parts:
            return "", None
        label = " / ".join(parts)
        if started_fx:
            return label, "#E59933"
        if tracked_only_fx and not has_stop:
            return label, "#33D9F2"
        return label, "#F25959"

    def add_step_to_liststore(self, step: int) -> None:
        """Add Step to the list

        Args:
            step: Step
        """
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        step_obj = sequence.steps[step]
        wait = time_to_string(step_obj.wait)
        t_out = time_to_string(step_obj.time_out)
        d_out = time_to_string(step_obj.delay_out)
        t_in = time_to_string(step_obj.time_in)
        d_in = time_to_string(step_obj.delay_in)
        t_pos = self._format_family_timing(
            step_obj.delay_position, step_obj.time_position
        )
        t_color = self._format_family_timing(step_obj.delay_color, step_obj.time_color)
        t_beam = self._format_family_timing(step_obj.delay_beam, step_obj.time_beam)
        channel_time = format_step_parts_and_ct_cell(step_obj)
        cue = step_obj.cue
        cue_number = str(cue.number) if cue is not None else ""
        fx_text, fx_color = self._format_step_fx_status(sequence, step)
        flags_text = self._format_cue_flags(cue)
        total_str = time_to_string(step_obj.total_time)
        link_parts: list[str] = []
        if cue is not None and cue.execute_preset is not None:
            link_parts.append(f"P{cue.execute_preset:g}")
        link_cue = getattr(step_obj, "link_cue", None)
        if link_cue is not None:
            loop_cnt = int(getattr(step_obj, "loop_count", 0))
            suffix = f" ×{loop_cnt}" if loop_cnt > 0 else ""
            link_parts.append(f"→ Q{link_cue:g}{suffix}")
        link_str = " / ".join(link_parts)

        step_cid = int(getattr(step_obj, "curve_id", 0))
        if step_cid > 0:
            c_obj = self.lightshow.curves.get_curve(step_cid)
            curve_str = (
                get_curve_display_name(c_obj)
                if c_obj is not None
                else f"Curve #{step_cid}"
            )
        else:
            curve_str = ""

        notes_str = cue.notes if cue is not None else ""
        parent_iter = self.liststore2.insert(
            None,
            step - 1,
            [
                str(step),
                cue_number,
                step_obj.text,
                wait,
                d_out,
                t_out,
                d_in,
                t_in,
                t_pos,
                t_color,
                t_beam,
                channel_time,
                fx_text,
                fx_color,
                fx_color is not None,
                flags_text,
                total_str,
                link_str,
                notes_str,
                curve_str,
                0,
                step,
            ],
        )
        step_parts = getattr(step_obj, "parts", None) or {}
        for pnum in sorted(step_parts):
            part = step_parts[pnum]
            p_cid = int(getattr(part, "curve_id", 0))
            if p_cid > 0:
                pc_obj = self.lightshow.curves.get_curve(p_cid)
                p_curve_str = (
                    get_curve_display_name(pc_obj)
                    if pc_obj is not None
                    else f"Curve #{p_cid}"
                )
            else:
                p_curve_str = ""
            p_ch_str = f"{len(part.channels)} ch" if part.channels else ""
            self.liststore2.append(
                parent_iter,
                [
                    "",
                    f"P{pnum}",
                    part.label,
                    "",
                    time_to_string(part.delay_out),
                    time_to_string(part.time_out),
                    time_to_string(part.delay_in),
                    time_to_string(part.time_in),
                    self._format_family_timing(part.delay_position, part.time_position),
                    self._format_family_timing(part.delay_color, part.time_color),
                    self._format_family_timing(part.delay_beam, part.time_beam),
                    p_ch_str,
                    "",
                    None,
                    False,
                    "",
                    time_to_string(part.max_end_time()),
                    "",
                    "",
                    p_curve_str,
                    pnum,
                    step,
                ],
            )

    def _get_cell_pointing_rect(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> Gdk.Rectangle:
        rect = treeview.get_cell_area(path, col)
        rx, ry = treeview.convert_bin_window_to_widget_coords(rect.x, rect.y)
        out = Gdk.Rectangle()
        out.x = rx
        out.y = ry
        out.width = rect.width
        out.height = rect.height
        return out

    def _on_treeview2_button_press(
        self, treeview: Gtk.TreeView, event: Gdk.EventButton
    ) -> bool:
        path_info = treeview.get_path_at_pos(int(event.x), int(event.y))
        if not path_info:
            return False
        path, col, _cx, _cy = path_info
        if path is None or col is None:
            return False
        seq = self.get_selected_sequence()
        if seq is None:
            return False
        step_idx, part_num = self._resolve_row_step_and_part(path)
        if not (0 <= step_idx < len(seq.steps)):
            return False
        step_obj = seq.steps[step_idx]

        if event.button == 3:
            treeview.set_cursor(path, None, False)
            self._show_step_context_menu(event, seq, step_idx, part_num)
            return True

        if event.button != 1:
            return False
        if col == self.curve_column:
            self._active_curve_step = (seq.index, step_idx, part_num)
            rect = self._get_cell_pointing_rect(treeview, path, col)
            cur_cid = (
                int(getattr(step_obj.parts[part_num], "curve_id", 0))
                if part_num > 0 and part_num in step_obj.parts
                else int(getattr(step_obj, "curve_id", 0))
            )
            self.step_curve_popover.open_for_curve(
                cur_cid,
                relative_to=treeview,
                pointing_to=rect,
            )
            return True
        if col == self.link_column and part_num == 0:
            self._open_link_popover(treeview, path, col, seq, step_idx, step_obj)
            return True
        return False

    def _show_step_context_menu(
        self,
        event: Gdk.EventButton,
        seq: Sequence,
        step_idx: int,
        part_num: int,
    ) -> None:
        """Show right-click menu for Cue Parts management on a Step or Part row."""
        step_obj = seq.steps[step_idx]
        menu = Gtk.Menu()

        next_pnum = 2
        while next_pnum in step_obj.parts and next_pnum < 20:
            next_pnum += 1
        item_add = Gtk.MenuItem(label=f"Add Part {next_pnum}")
        item_add.connect(
            "activate",
            lambda _w: self._ctx_add_part(seq.index, step_idx, next_pnum),
        )
        menu.append(item_add)

        selected_chs = list(getattr(self.app.core, "selected_channels", []) or [])
        if part_num > 0:
            assign_lbl = (
                f"Assign Selected Channels ({len(selected_chs)}) to Part {part_num}"
            )
            item_assign = Gtk.MenuItem(label=assign_lbl)
            item_assign.set_sensitive(bool(selected_chs))
            item_assign.connect(
                "activate",
                lambda _w: self.app.core.action_registry.execute(
                    "step.part.assign_channels",
                    seq.index,
                    step_idx,
                    part_num,
                    selected_chs,
                ),
            )
            menu.append(item_assign)

            item_del = Gtk.MenuItem(label=f"Delete Part {part_num}")
            item_del.connect(
                "activate",
                lambda _w: self.app.core.action_registry.execute(
                    "step.part.delete", seq.index, step_idx, part_num
                ),
            )
            menu.append(item_del)

        menu.append(Gtk.SeparatorMenuItem())
        item_expand = Gtk.MenuItem(label="Expand All Parts")
        item_expand.connect("activate", lambda _w: self.treeview2.expand_all())
        menu.append(item_expand)
        item_collapse = Gtk.MenuItem(label="Collapse All Parts")
        item_collapse.connect("activate", lambda _w: self.treeview2.collapse_all())
        menu.append(item_collapse)

        menu.show_all()
        menu.popup_at_pointer(event)

    def _ctx_add_part(self, seq_index: float, step_idx: int, part_num: int) -> None:
        """Create a new Part on *step_idx* and expand its parent row."""
        self.app.core.action_registry.execute(
            "step.part.create", seq_index, step_idx, part_num
        )
        parent_path = Gtk.TreePath.new_from_indices([step_idx - 1])
        self.treeview2.expand_row(parent_path, False)

    def _on_step_curve_selected(self, curve_id: int) -> None:
        if self._active_curve_step is None:
            return
        seq_idx, step_idx, part_num = self._active_curve_step
        if part_num > 0:
            self.app.core.action_registry.execute(
                "step.part.update", seq_idx, step_idx, part_num, curve_id=curve_id
            )
        else:
            self.app.core.action_registry.execute(
                "step.set_curve", seq_idx, step_idx, curve_id
            )
        self.refresh()
        seq = self.get_selected_sequence()
        engine = getattr(self.app.core, "playback_engine", None)
        is_main = (
            engine.is_main_sequence(seq.index)
            if (seq is not None and engine is not None)
            else (seq is self.lightshow.main_playback)
        )
        if is_main and seq is not None and seq.position + 1 == step_idx:
            self.window.playback.update_xfade_display(step_idx - 1)

    def _open_link_popover(
        self,
        treeview: Gtk.TreeView,
        path: Gtk.TreePath,
        col: Gtk.TreeViewColumn,
        seq: Sequence,
        step_idx: int,
        step_obj: Step,
    ) -> None:
        popover = Gtk.Popover()
        popover.set_relative_to(treeview)
        popover.set_pointing_to(self._get_cell_pointing_rect(treeview, path, col))
        popover.set_position(Gtk.PositionType.BOTTOM)
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        vbox.set_border_width(8)

        combo = Gtk.ComboBoxText()
        combo.append("", _("None"))
        cur_link = getattr(step_obj, "link_cue", None)
        active_id = ""
        for idx in range(1, len(seq.steps)):
            cue = seq.steps[idx].cue
            if cue is None or cue.number == 0.0:
                continue
            cid = f"{cue.number:g}"
            combo.append(cid, f"Q{cid}")
            if cur_link is not None and abs(float(cue.number) - float(cur_link)) < 1e-4:
                active_id = cid
        combo.set_active_id(active_id)
        vbox.add(combo)

        loop_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        loop_row.pack_start(Gtk.Label(label=_("Loops (0 = ∞)")), False, False, 0)
        spin_loops = Gtk.SpinButton(
            adjustment=Gtk.Adjustment(
                value=int(getattr(step_obj, "loop_count", 0)),
                lower=0,
                upper=99,
                step_increment=1,
                page_increment=5,
                page_size=0,
            )
        )
        spin_loops.set_digits(0)
        loop_row.pack_end(spin_loops, False, False, 0)
        vbox.add(loop_row)

        btn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        btn_apply = Gtk.Button(label=_("Apply"))
        btn_clear = Gtk.Button(label=_("Clear"))

        def _apply(_btn: Gtk.Button) -> None:
            sel = combo.get_active_id()
            target_cue = float(sel) if sel else None
            self.app.core.action_registry.execute(
                "step.set_link",
                seq.index,
                step_idx,
                target_cue,
                int(spin_loops.get_value()),
            )
            popover.popdown()
            self.refresh()

        def _clear(_btn: Gtk.Button) -> None:
            self.app.core.action_registry.execute(
                "step.set_link", seq.index, step_idx, None, 0
            )
            popover.popdown()
            self.refresh()

        btn_apply.connect("clicked", _apply)
        btn_clear.connect("clicked", _clear)
        btn_row.pack_start(btn_apply, True, True, 0)
        btn_row.pack_start(btn_clear, True, True, 0)
        vbox.add(btn_row)

        vbox.show_all()
        popover.add(vbox)
        popover.popup()

    def populate_liststore(self, step: int) -> None:
        """Populate liststore with steps

        Args:
            step: Step
        """
        if sequence := self.get_selected_sequence():
            if sequence == self.lightshow.main_playback:
                for i in range(sequence.last)[1:-1]:
                    self.add_step_to_liststore(i)
            else:
                for i in range(sequence.last)[1:]:
                    self.add_step_to_liststore(i)

        self.treeview2.set_model(self.liststore2)
        # Select new step
        path = Gtk.TreePath.new_from_indices([step - 1])
        self.treeview2.set_cursor(path, None, False)
        self._sync_flag_buttons()

    def update_sequence_display(self, step: int) -> None:
        """Update Sequence display

        Args:
            step: Step
        """
        self.add_step_to_liststore(step)
        sequence = self.get_selected_sequence()
        if not sequence:
            return
        # Update Main Playback
        engine = getattr(self.app.core, "playback_engine", None)
        is_main = (
            engine.is_main_sequence(sequence.index)
            if engine is not None
            else (sequence is self.lightshow.main_playback)
        )
        has_trailing_sentinel = (
            len(sequence.steps) >= 2
            and sequence.steps[-1].cue is not None
            and sequence.steps[-1].cue.number == 0.0
        )
        end_idx = sequence.last - 2 if has_trailing_sentinel else sequence.last - 1
        for i in range(step, end_idx):
            new_step_idx = int(self.liststore2[i][21]) + 1
            self.liststore2[i][0] = str(new_step_idx)
            self.liststore2[i][21] = new_step_idx
            parent_it = self.liststore2.get_iter(Gtk.TreePath.new_from_indices([i]))
            child_it = self.liststore2.iter_children(parent_it)
            while child_it is not None:
                self.liststore2[child_it][21] = new_step_idx
                child_it = self.liststore2.iter_next(child_it)
        if is_main:
            # Update Main Tab
            self.window.playback.update_sequence_display()
            if sequence.position + 1 == step:
                # Update Crossfade
                self.window.playback.update_xfade_display(step - 1)
                # Update Channels Tab
                self.window.update_channels_display(step - 1)
        # Select new step
        path = Gtk.TreePath.new_from_indices([step - 1])
        self.treeview2.set_cursor(path, None, False)
