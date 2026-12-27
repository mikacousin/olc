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

from gi.repository import Gdk, Gtk

from olc.core.channel_snapshot import build_step_channel_snapshot
from olc.core.tracking import (
    TrackingEngine,
    classify_channel_tracking_state,
    get_tracking_color,
)
from olc.define import MAX_CHANNELS, string_to_time, time_to_string
from olc.gtk3.widgets.channels_view import VIEW_MODES, ChannelsView
from olc.show.channel_time import format_channel_ranges

if typing.TYPE_CHECKING:
    from gi.repository import Gio

    from olc.core.channel_snapshot import ChannelDisplaySnapshot
    from olc.core.commandline import CoreCommandLine
    from olc.core.tracking import ResolvedState
    from olc.gtk3.application import Application
    from olc.gtk3.sequence import SequenceTab
    from olc.gtk3.tabs_manager import Tabs
    from olc.gtk3.widgets.channel import ChannelWidget
    from olc.gtk3.window import Window
    from olc.show.lightshow import LightShow
    from olc.show.sequence import Sequence


# pylint: disable=too-many-instance-attributes
class ChanneltimeTab(Gtk.Paned):
    """Channels time edition"""

    app: Application
    sequence: Sequence
    position: int
    lightshow: LightShow
    tabs: Tabs
    window: Window
    settings: Gio.Settings
    commandline: CoreCommandLine
    channels_view: CTChannelsView
    scrolled2: Gtk.ScrolledWindow
    liststore: Gtk.ListStore
    step: typing.Any
    treeview: Gtk.TreeView

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def __init__(
        self,
        sequence: Sequence,
        position: int,
        app: Application,
    ) -> None:
        self.sequence = sequence
        self.position = position
        self.app = app
        self.lightshow = app.core.lightshow
        self.tabs = app.tabs if app.tabs is not None else typing.cast(typing.Any, None)
        self.window = (
            app.window if app.window is not None else typing.cast(typing.Any, None)
        )
        self.settings = app.settings
        self.commandline = app.core.commandline

        Gtk.Paned.__init__(self, orientation=Gtk.Orientation.VERTICAL)
        self.set_position(300)

        self.channels_view = CTChannelsView(app=self.app)
        self.channels_view.ct_tab = self
        self.add1(self.channels_view)

        self.step = self.sequence.steps[int(position)]

        # Bottom split: Cue Parts editor (left) + Discrete Channel Times (right)
        self.bottom_paned = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL)
        self.bottom_paned.set_position(520)

        parts_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        parts_header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        parts_lbl = Gtk.Label(label=_("Cue Parts"))
        parts_lbl.set_xalign(0.0)
        parts_header.pack_start(parts_lbl, True, True, 4)

        self.btn_add_part = Gtk.Button(label=_("+ Add Part"))
        self.btn_add_part.connect("clicked", self._on_add_part_clicked)
        parts_header.pack_start(self.btn_add_part, False, False, 0)

        self.btn_assign_part = Gtk.Button(label=_("Assign Selected"))
        self.btn_assign_part.connect("clicked", self._on_assign_part_clicked)
        parts_header.pack_start(self.btn_assign_part, False, False, 0)

        self.btn_delete_part = Gtk.Button(label=_("Delete Part"))
        self.btn_delete_part.connect("clicked", self._on_delete_part_clicked)
        parts_header.pack_start(self.btn_delete_part, False, False, 0)
        parts_box.pack_start(parts_header, False, False, 2)

        # Columns: part_num, label, delay_in, time_in, delay_out, time_out, ch_summary
        self.parts_liststore = Gtk.ListStore(int, str, str, str, str, str, str)
        self.parts_treeview = Gtk.TreeView(model=self.parts_liststore)
        self.parts_treeview.set_enable_search(False)
        self.parts_treeview.connect("cursor-changed", self._on_part_cursor_changed)

        part_cols: list[tuple[str, int, typing.Callable[..., None] | None]] = [
            ("Part", 0, None),
            ("Label", 1, self._on_part_label_edited),
            ("Delay In", 2, self._on_part_delay_in_edited),
            ("In", 3, self._on_part_time_in_edited),
            ("Delay Out", 4, self._on_part_delay_out_edited),
            ("Out", 5, self._on_part_time_out_edited),
            ("Channels", 6, None),
        ]
        for title, col_idx, edit_cb in part_cols:
            rend = Gtk.CellRendererText()
            if edit_cb is not None:
                rend.set_property("editable", True)
                rend.connect("edited", edit_cb)
            col = Gtk.TreeViewColumn(title, rend)
            col.add_attribute(rend, "text", col_idx)
            if col_idx in (1, 6):
                col.set_resizable(True)
                col.set_min_width(110)
            self.parts_treeview.append_column(col)

        parts_scroll = Gtk.ScrolledWindow()
        parts_scroll.set_vexpand(True)
        parts_scroll.set_hexpand(True)
        parts_scroll.add(self.parts_treeview)
        parts_box.pack_start(parts_scroll, True, True, 0)
        self.repopulate_parts_liststore()

        self.scrolled2 = Gtk.ScrolledWindow()
        self.scrolled2.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.scrolled2.set_vexpand(True)
        self.scrolled2.set_hexpand(True)

        # List of Discrete Channel Times
        self.liststore = Gtk.ListStore(int, str, str)
        self.treeview = Gtk.TreeView(model=self.liststore)
        self.repopulate_liststore()
        self.treeview.set_enable_search(False)
        self.treeview.connect("cursor-changed", self.on_channeltime_changed)

        for i, column_title in enumerate(["Channel", "Delay", "Time"]):
            renderer = Gtk.CellRendererText()
            if i == 1:
                renderer.set_property("editable", True)
                renderer.connect("edited", self.delay_edited)
            elif i == 2:
                renderer.set_property("editable", True)
                renderer.connect("edited", self.time_edited)
            column = Gtk.TreeViewColumn(column_title, renderer)
            column.add_attribute(renderer, "text", i)
            self.treeview.append_column(column)

        self.scrolled2.add(self.treeview)
        self.bottom_paned.add1(parts_box)
        self.bottom_paned.add2(self.scrolled2)
        self.add2(self.bottom_paned)

    def refresh(self) -> None:
        """Refresh display"""
        self.repopulate_parts_liststore()
        self.repopulate_liststore()
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()

    def repopulate_parts_liststore(self) -> None:
        """Clear and repopulate the Cue Parts table."""
        self.parts_liststore.clear()
        step_parts = getattr(self.step, "parts", None) or {}
        for pnum in sorted(step_parts):
            part = step_parts[pnum]
            chs = sorted(part.channels)
            ch_txt = (
                f"{len(chs)} ch: {format_channel_ranges(chs, max_groups=4)}"
                if chs
                else ""
            )
            self.parts_liststore.append(
                [
                    pnum,
                    part.label,
                    time_to_string(part.delay_in),
                    time_to_string(part.time_in),
                    time_to_string(part.delay_out),
                    time_to_string(part.time_out),
                    ch_txt,
                ]
            )

    def _get_selected_part_number(self) -> int | None:
        path, _col = self.parts_treeview.get_cursor()
        if not path:
            return None
        return int(self.parts_liststore[path][0])

    def _on_part_cursor_changed(self, _treeview: Gtk.TreeView) -> None:
        """Select the channels belonging to the clicked Part in the grid."""
        pnum = self._get_selected_part_number()
        if pnum is None:
            return
        part = (getattr(self.step, "parts", None) or {}).get(pnum)
        if part is None:
            return
        self.channels_view.sync_selection_to_gui(sorted(part.channels))
        self.channels_view.update()

    def _on_add_part_clicked(self, _btn: Gtk.Button) -> None:
        parts = getattr(self.step, "parts", None) or {}
        next_p = 2
        while next_p in parts and next_p < 20:
            next_p += 1
        self.app.core.action_registry.execute(
            "step.part.create", self.sequence.index, int(self.position), next_p
        )
        self.repopulate_parts_liststore()
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()
        self._update_sequence_tab()
        self._update_main_playback()

    def _on_assign_part_clicked(self, _btn: Gtk.Button) -> None:
        pnum = self._get_selected_part_number()
        chs = self.channels_view.get_selected_channels()
        if pnum is None or not chs:
            return
        self.app.core.action_registry.execute(
            "step.part.assign_channels",
            self.sequence.index,
            int(self.position),
            pnum,
            chs,
        )
        self.repopulate_parts_liststore()
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()
        self._update_sequence_tab()
        self._update_main_playback()

    def _on_delete_part_clicked(self, _btn: Gtk.Button) -> None:
        pnum = self._get_selected_part_number()
        if pnum is None:
            return
        self.app.core.action_registry.execute(
            "step.part.delete", self.sequence.index, int(self.position), pnum
        )
        self.repopulate_parts_liststore()
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()
        self._update_sequence_tab()
        self._update_main_playback()

    def _update_part_field(self, path: Gtk.TreePath, field: str, value: object) -> None:
        pnum = int(self.parts_liststore[path][0])
        self.app.core.action_registry.execute(
            "step.part.update",
            self.sequence.index,
            int(self.position),
            pnum,
            **{field: value},
        )
        self.repopulate_parts_liststore()
        self._update_sequence_tab()
        self._update_main_playback()

    def _on_part_label_edited(
        self, _w: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        self._update_part_field(path, "label", text)

    def _on_part_delay_in_edited(
        self, _w: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        self._update_part_field(path, "delay_in", string_to_time(text))

    def _on_part_time_in_edited(
        self, _w: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        self._update_part_field(path, "time_in", string_to_time(text))

    def _on_part_delay_out_edited(
        self, _w: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        self._update_part_field(path, "delay_out", string_to_time(text))

    def _on_part_time_out_edited(
        self, _w: Gtk.CellRendererText, path: Gtk.TreePath, text: str
    ) -> None:
        self._update_part_field(path, "time_out", string_to_time(text))

    def repopulate_liststore(self) -> None:
        """Clear and repopulate the liststore data"""
        selected_channel = getattr(self, "last_inserted_channel", None)
        if selected_channel is not None:
            self.last_inserted_channel = None
        else:
            path, _focus_column = self.treeview.get_cursor()
            if path:
                selected_channel = self.liststore[path.get_indices()[0]][0]

        self.liststore.clear()
        selected_iter = None
        for channel, ct in self.step.channel_time.items():
            delay = str(int(ct.delay)) if ct.delay.is_integer() else str(ct.delay)
            if delay == "0":
                delay = ""
            time = str(int(ct.time)) if ct.time.is_integer() else str(ct.time)
            if time == "0":
                time = ""
            it = self.liststore.append([channel, delay, time])
            if channel == selected_channel:
                selected_iter = it

        if selected_iter is not None:
            path = self.liststore.get_path(selected_iter)
            self.treeview.set_cursor(path)

    def _update_sequence_tab(self) -> None:
        """Update Sequence Tab if open on the active sequence"""
        sequences_tab = typing.cast("SequenceTab", self.tabs.tabs["sequences"])
        if sequences_tab:
            seq_path, _ = sequences_tab.treeview1.get_cursor()
            if not seq_path:
                return
            selected = seq_path.get_indices()
            sequence = sequences_tab.liststore1[selected[0]][0]
            if sequence == self.sequence.index:
                from olc.gtk3.sequence import format_step_parts_and_ct_cell

                path = Gtk.TreePath.new_from_indices([int(self.position) - 1])
                sequences_tab.liststore2[path][11] = format_step_parts_and_ct_cell(
                    self.step
                )

    def _update_main_playback(self) -> None:
        """Redraw Main Playback metrics if necessary"""
        engine = getattr(self.window.app.core, "playback_engine", None)
        main_seq = (
            engine.main_sequence
            if engine is not None and engine.main_sequence is not None
            else self.lightshow.main_playback
        )
        if self.sequence == main_seq:
            from olc.gtk3.sequence import format_step_parts_and_ct_cell

            path1 = Gtk.TreePath.new_from_indices([int(self.position) + 2])
            self.window.playback.cues_liststore1[path1][8] = (
                format_step_parts_and_ct_cell(self.step)
            )
            if main_seq.position + 1 == int(self.position):
                self.window.playback.sequential.total_time = self.step.total_time
                self.window.playback.sequential.queue_draw()

    def delay_edited(self, _widget: Gtk.Widget, path_to_cell: str, text: str) -> None:
        """Delay changed

        Args:
            path_to_cell: selected channel
            text: new delay value
        """
        if text == "":
            text = "0"
        if text.replace(".", "", 1).isdigit():
            self.liststore[path_to_cell][1] = "" if text == "0" else text

        path, _focus_column = self.treeview.get_cursor()
        if path:
            channel = self.liststore[path.get_indices()[0]][0]
            delay_val = float(text)
            self.app.core.action_registry.execute(
                "step.update_channel_time",
                self.sequence.index,
                int(self.position),
                channel,
                delay=delay_val,
            )

        self.app.core.action_registry.execute("commandline.clear")

    def time_edited(self, _widget: Gtk.Widget, path_to_cell: str, text: str) -> None:
        """Time changed

        Args:
            path_to_cell: selected channel
            text: new time value
        """
        if text == "":
            text = "0"
        if text.replace(".", "", 1).isdigit():
            self.liststore[path_to_cell][2] = "" if text == "0" else text

        path, _focus_column = self.treeview.get_cursor()
        if path:
            channel = self.liststore[path.get_indices()[0]][0]
            time_val = float(text)
            self.app.core.action_registry.execute(
                "step.update_channel_time",
                self.sequence.index,
                int(self.position),
                channel,
                time=time_val,
            )

        self.app.core.action_registry.execute("commandline.clear")

    def on_channeltime_changed(self, _treeview: Gtk.TreeView) -> None:
        """Select a Channel Time and highlight its channel in the grid."""
        path, _focus_column = self.treeview.get_cursor()
        if path:
            ct_channel = int(self.liststore[path.get_indices()[0]][0])
            self.channels_view.sync_selection_to_gui([ct_channel])
        self.channels_view.update()

    def on_close_icon(self, _widget: Gtk.Widget) -> None:
        """Close Tab with the icon clicked"""
        self.tabs.close("channel_time")

    def cleanup(self) -> None:
        """Cleanup channel times with delay=0.0 and time=0.0."""
        keys = list(self.step.channel_time.keys())
        for channel in keys:
            delay = self.step.channel_time[channel].delay
            time = self.step.channel_time[channel].time
            if delay == 0.0 and time == 0.0:
                del self.step.channel_time[channel]

    def select_previous_item(self) -> None:
        """Previous Channel Time"""

        self.channels_view.flowbox.unselect_all()

        path, _focus_column = self.treeview.get_cursor()
        if path:
            if path.prev():
                self.treeview.set_cursor(path)
        else:
            path = Gtk.TreePath.new_first()
            self.treeview.set_cursor(path)

    def select_next_item(self) -> None:
        """Next Channel Time"""

        self.channels_view.flowbox.unselect_all()

        path, _focus_column = self.treeview.get_cursor()
        if path:
            path.next()
        else:
            path = Gtk.TreePath.new_first()

        self.treeview.set_cursor(path)

    def _keypress_insert(self) -> None:
        """Add Channel Time"""
        # Find selected channels
        sel = self.channels_view.flowbox.get_selected_children()
        for flowboxchild in sel:
            child = flowboxchild.get_child()
            if child is not None:
                channelwidget = typing.cast("ChannelWidget", child)
                channel = int(channelwidget.channel)
                if channel not in self.step.channel_time:
                    self.app.core.action_registry.execute(
                        "step.update_channel_time",
                        self.sequence.index,
                        int(self.position),
                        channel,
                        delay=0.0,
                        time=0.0,
                        keep_zero=True,
                    )
                    self.repopulate_liststore()
                    # select the newly added row at the end of liststore
                    path = Gtk.TreePath.new_from_indices([len(self.liststore) - 1])
                    self.treeview.set_cursor(path)


class CTChannelsView(ChannelsView):
    """Channels View isolated to the edited Step (Parts & Channel Times)."""

    ct_tab: ChanneltimeTab | None
    _cached_resolved_step: ResolvedState | None
    _cached_prev_resolved: ResolvedState | None
    _snapshot_step_key: tuple[float, int, bool, bool, int] | None

    def __init__(self, app: Application) -> None:
        self.ct_tab = None
        self._cached_resolved_step = None
        self._cached_prev_resolved = None
        self._snapshot_step_key = None
        super().__init__(app=app)

    def _get_ct_tab(self) -> ChanneltimeTab | None:
        if self.ct_tab is not None:
            return self.ct_tab
        if self.tabs and self.tabs.tabs.get("channel_time"):
            return typing.cast(ChanneltimeTab, self.tabs.tabs["channel_time"])
        return None

    def _invalidate_step_cache(self) -> None:
        self._snapshot_step_key = None
        self._cached_resolved_step = None
        self._cached_prev_resolved = None

    def _refresh_resolved_step_cache(
        self, seq: Sequence, step_idx: int
    ) -> tuple[ResolvedState | None, ResolvedState | None]:
        key = (
            float(seq.index),
            int(step_idx),
            bool(getattr(seq, "tracking_mode", False)),
            bool(getattr(seq, "mib_enabled", True)),
            len(seq.steps),
        )
        if self._snapshot_step_key != key:
            patch = getattr(self.lightshow, "patch", None)
            tracking_mode = bool(getattr(seq, "tracking_mode", False))
            self._cached_resolved_step = TrackingEngine.resolve_step_state(
                seq, step_idx, tracking_mode=tracking_mode, patch=patch
            )
            if step_idx > 1:
                self._cached_prev_resolved = TrackingEngine.resolve_step_state(
                    seq, step_idx - 1, tracking_mode=tracking_mode, patch=patch
                )
            else:
                self._cached_prev_resolved = None
            self._snapshot_cache.clear()
            self._snapshot_step_key = key
        return self._cached_resolved_step, self._cached_prev_resolved

    def get_channel_snapshot(self, channel: int) -> ChannelDisplaySnapshot | None:
        """Build or retrieve an isolated snapshot for *channel* at the edited step."""
        if self.lightshow is None or not 1 <= channel <= MAX_CHANNELS:
            return None
        tab = self._get_ct_tab()
        if tab is None:
            return None
        seq = tab.sequence
        step_idx = int(tab.position)
        if step_idx < 0 or step_idx >= len(seq.steps):
            return None
        curr_res, prev_res = self._refresh_resolved_step_cache(seq, step_idx)
        cached = self._snapshot_cache.get(channel)
        if cached is not None:
            return cached
        snap = build_step_channel_snapshot(
            self.lightshow,
            seq,
            step_idx,
            channel,
            resolved_step=curr_res,
            prev_resolved=prev_res,
        )
        self._snapshot_cache[channel] = snap
        return snap

    def wheel_level(self, step: int, direction: Gdk.ScrollDirection) -> None:
        """Change channels level with a wheel

        Args:
            step: Step level
            direction: Up or Down
        """

    def set_channel_level(self, channel: int, level: int | float) -> None:
        """Channel at level

        Args:
            channel: Channel number (1 - MAX_CHANNELS)
            level: DMX level (0 - 255)
        """

    def is_manual_channel(self, channel: int) -> bool:
        """Return True if *channel* has a discrete channel_time or explicit Part > 1."""
        tab = self._get_ct_tab()
        if tab is None:
            return False
        step = tab.step
        if channel in getattr(step, "channel_time", {}):
            return True
        step_parts = getattr(step, "parts", None) or {}
        return any(pnum > 1 and channel in p.channels for pnum, p in step_parts.items())

    def filter_channels(self, child: Gtk.FlowBoxChild, _user_data: object) -> bool:
        """Filter channels to display according to the active Flexi view mode."""
        tab = self._get_ct_tab()
        if tab is None:
            child.set_visible(False)
            return False
        widget = child.get_child()
        if widget is None:
            return False
        channel_widget = typing.cast("ChannelWidget", widget)
        channel_index = child.get_index()
        channel_num = channel_index + 1

        seq = tab.sequence
        step_idx = int(tab.position)
        step = tab.step
        cue = step.cue
        channels = cue.channels if cue is not None else {}

        curr_res, prev_res = self._refresh_resolved_step_cache(seq, step_idx)
        tracking_state, resolved_level = classify_channel_tracking_state(
            seq,
            step_idx,
            channel_num,
            curr_resolved=curr_res,
            prev_resolved=prev_res,
        )
        channel_widget.color_level = get_tracking_color(tracking_state)
        if getattr(seq, "tracking_mode", False):
            channel_level: int | float = resolved_level
        else:
            channel_level = channels.get(channel_num, 0)

        if self.view_mode == VIEW_MODES["Patched"]:
            visible = self.lightshow is not None and self.lightshow.patch.is_patched(
                channel_num
            )
        elif self.view_mode == VIEW_MODES["Active"]:
            visible = bool(channel_level) or child.is_selected()
        elif self.view_mode == VIEW_MODES["Devices"]:
            visible = self.is_device_channel(channel_num)
        elif self.view_mode == VIEW_MODES["Selected"]:
            visible = self.is_selected_channel(channel_num, child)
        elif self.view_mode == VIEW_MODES["Manual"]:
            visible = self.is_manual_channel(channel_num)
        else:  # VIEW_MODES["All"]
            visible = True

        if visible:
            channel_widget.level = channel_level
            channel_widget.next_level = channel_level
            child.set_visible(True)
            return True
        channel_widget.level = 0
        channel_widget.next_level = 0
        child.set_visible(False)
        return False
