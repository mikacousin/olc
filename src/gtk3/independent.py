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

import numpy as np
from gi.repository import Gdk, Gtk

from olc.core.channel_snapshot import build_independent_channel_snapshot
from olc.define import MAX_CHANNELS
from olc.gtk3.widgets.channels_view import VIEW_MODES, ChannelsView
from olc.show.independent import IndependentType

if typing.TYPE_CHECKING:
    from gi.repository import Gio

    from olc.core.channel_snapshot import ChannelDisplaySnapshot
    from olc.core.commandline import CoreCommandLine
    from olc.gtk3.application import Application
    from olc.gtk3.tabs_manager import Tabs
    from olc.gtk3.widgets.channel import ChannelWidget
    from olc.gtk3.window import Window
    from olc.show.lightshow import LightShow


# pylint: disable=too-many-instance-attributes
class IndependentsTab(Gtk.Paned):
    """Tab to edit independents"""

    app: Application
    lightshow: LightShow
    tabs: Tabs
    window: Window
    settings: Gio.Settings
    commandline: CoreCommandLine
    user_channels: np.ndarray
    liststore: Gtk.ListStore
    treeview: Gtk.TreeView
    channels_view: IndeChannelsView

    def __init__(self, app: Application) -> None:
        self.app = app
        self.lightshow = app.core.lightshow
        self.tabs = app.tabs if app.tabs is not None else typing.cast(typing.Any, None)
        self.window = (
            app.window if app.window is not None else typing.cast(typing.Any, None)
        )
        self.settings = app.settings
        self.commandline = app.core.commandline

        # Channels modified by user (normalized 0.0..1.0, -1.0 = unmodified)
        self.user_channels = np.full(MAX_CHANNELS, -1.0, dtype=np.float64)

        Gtk.Paned.__init__(self, orientation=Gtk.Orientation.VERTICAL)
        self.set_position(600)

        self.channels_view = IndeChannelsView(app=self.app)
        self.channels_view.inde_tab = self
        self.add(self.channels_view)

        # List of independents
        self.liststore = Gtk.ListStore(int, str, str)
        for inde in self.lightshow.independents.independents:
            self.liststore.append([inde.number, inde.inde_type, inde.text])
        self.treeview = Gtk.TreeView(model=self.liststore)
        self.treeview.set_enable_search(False)
        self.treeview.connect("cursor-changed", self.on_changed)
        # Model for independent type combo box
        liststore_types = Gtk.ListStore(str)
        liststore_types.append(["knob"])
        liststore_types.append(["button"])

        for i, column_title in enumerate(["Number", "Type", "Text"]):
            if i == 1:
                renderer = Gtk.CellRendererCombo()
                renderer.set_property("editable", True)
                renderer.set_property("model", liststore_types)
                renderer.set_property("text-column", 0)
                renderer.set_property("has-entry", False)
                renderer.connect("edited", self.type_edited)
            else:
                renderer = Gtk.CellRendererText()
                if i == 2:
                    renderer.set_property("editable", True)
                    renderer.connect("edited", self.text_edited)
            column = Gtk.TreeViewColumn(column_title, renderer)
            column.add_attribute(renderer, "text", i)
            self.treeview.append_column(column)
        bottom_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        header_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        header_lbl = Gtk.Label(label=_("Independents"))
        header_lbl.set_xalign(0.0)
        header_box.pack_start(header_lbl, True, True, 4)

        self.btn_update = Gtk.Button(label=_("Update"))
        self.btn_update.set_tooltip_text(
            "Commit channel level edits to the selected Independent"
        )
        self.btn_update.connect("clicked", self._on_update_clicked)
        header_box.pack_start(self.btn_update, False, False, 0)

        self.btn_clear = Gtk.Button(label=_("Clear"))
        self.btn_clear.set_tooltip_text(
            "Clear all channel levels from the selected Independent"
        )
        self.btn_clear.connect("clicked", self._on_clear_clicked)
        header_box.pack_start(self.btn_clear, False, False, 0)
        bottom_box.pack_start(header_box, False, False, 2)

        scrollable = Gtk.ScrolledWindow()
        scrollable.set_vexpand(True)
        scrollable.set_hexpand(True)
        scrollable.add(self.treeview)
        bottom_box.pack_start(scrollable, True, True, 0)
        self.add(bottom_box)

        if len(self.liststore) > 0:
            self.treeview.set_cursor(Gtk.TreePath.new_first(), None, False)

    def on_changed(self, _treeview: Gtk.TreeView) -> None:
        """Select independent"""
        self.channels_view.flowbox.unselect_all()
        self.user_channels = np.full(MAX_CHANNELS, -1.0, dtype=np.float64)
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()
        if self.window is not None and hasattr(self.window, "sync_edit_context"):
            self.window.sync_edit_context()

    def refresh(self) -> None:
        """Refresh display"""
        self.liststore.clear()
        for inde in self.lightshow.independents.independents:
            self.liststore.append([inde.number, inde.inde_type, inde.text])
        if len(self.liststore) > 0:
            path = Gtk.TreePath.new_first()
            self.treeview.set_cursor(path, None, False)
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()

    def on_close_icon(self, _widget: Gtk.Widget) -> None:
        """Close Tab on close clicked"""
        self.tabs.close("indes")

    def text_edited(self, _widget: Gtk.Widget, path: int, text: str) -> None:
        """Independent text edited

        Args:
            path: Path to object
            text: New text
        """
        self.liststore[path][2] = text
        number = self.liststore[path][0]
        if self.app is not None:
            self.app.core.action_registry.execute("independent.rename", number, text)

    def type_edited(self, _widget: Gtk.Widget, path: str, text: str) -> None:
        """Independent type edited

        Args:
            _widget: Widget clicked
            path: Path to object
            text: New type (knob or button)
        """
        self.liststore[path][1] = text
        number = self.liststore[path][0]
        if self.app is not None and hasattr(self.app.core, "action_registry"):
            self.app.core.action_registry.execute(
                "independent.change_type", number, text
            )
        else:
            self.lightshow.independents.independents[
                number - 1
            ].inde_type = IndependentType(text)

    def select_previous_item(self) -> None:
        """Previous Independent."""
        path, _focus_column = self.treeview.get_cursor()
        if path:
            if path.prev():
                self.treeview.set_cursor(path)
        elif len(self.liststore) > 0:
            self.treeview.set_cursor(Gtk.TreePath.new_first())

    def select_next_item(self) -> None:
        """Next Independent."""
        path, _focus_column = self.treeview.get_cursor()
        if path:
            path.next()
            if path.get_indices()[0] < len(self.liststore):
                self.treeview.set_cursor(path)
        elif len(self.liststore) > 0:
            self.treeview.set_cursor(Gtk.TreePath.new_first())

    def rename_selected(self) -> None:
        """Start editing the text cell of the selected independent."""
        path, _focus_column = self.treeview.get_cursor()
        col = self.treeview.get_column(2)
        if path is not None and col is not None:
            self.treeview.grab_focus()
            self.treeview.set_cursor(path, col, True)

    def _on_update_clicked(self, _btn: Gtk.Button) -> None:
        """Commit channel edits to the selected Independent."""
        path, _focus_column = self.treeview.get_cursor()
        if not path:
            return
        row = path.get_indices()[0]
        number = int(self.liststore[row][0])
        channels: dict[int, int | float] = {}
        for channel in range(MAX_CHANNELS):
            channel_widget = self.channels_view.get_channel_widget(channel + 1)
            if channel_widget is not None and channel_widget.level:
                channels[channel + 1] = channel_widget.level
        self.app.core.action_registry.execute(
            "independent.update_channels", number, channels
        )
        self.window.live_view.channels_view.flowbox.queue_draw()
        self.user_channels = np.full(MAX_CHANNELS, -1.0, dtype=np.float64)
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()

    def _on_clear_clicked(self, _btn: Gtk.Button) -> None:
        """Clear all channel levels from the selected Independent."""
        path, _focus_column = self.treeview.get_cursor()
        if not path:
            return
        row = path.get_indices()[0]
        number = int(self.liststore[row][0])
        self.app.core.action_registry.execute("independent.update_channels", number, {})
        self.window.live_view.channels_view.flowbox.queue_draw()
        self.user_channels = np.full(MAX_CHANNELS, -1.0, dtype=np.float64)
        self.channels_view.invalidate_all_snapshots()
        self.channels_view.update()


class IndeChannelsView(ChannelsView):
    """Channels View isolated to the selected Independent."""

    inde_tab: IndependentsTab | None

    def __init__(self, app: Application) -> None:
        self.inde_tab = None
        super().__init__(app=app)

    def _get_inde_tab(self) -> IndependentsTab | None:
        if self.inde_tab is not None:
            return self.inde_tab
        if self.tabs is not None and self.tabs.tabs.get("indes"):
            return typing.cast(IndependentsTab, self.tabs.tabs["indes"])
        return None

    def get_channel_snapshot(self, channel: int) -> ChannelDisplaySnapshot | None:
        """Build or retrieve an isolated snapshot for *channel* in the Independent."""
        if self.lightshow is None or not 1 <= channel <= MAX_CHANNELS:
            return None
        tab = self._get_inde_tab()
        if tab is None:
            return None
        path, _focus_column = tab.treeview.get_cursor()
        if not path:
            return None
        row = path.get_indices()[0]
        if row < 0 or row >= len(self.lightshow.independents.independents):
            return None
        cached = self._snapshot_cache.get(channel)
        if cached is not None:
            return cached
        inde = self.lightshow.independents.independents[row]
        raw_override = float(tab.user_channels[channel - 1])
        override = raw_override if raw_override >= 0.0 else None
        snap = build_independent_channel_snapshot(
            self.lightshow, inde, channel, override_level=override
        )
        self._snapshot_cache[channel] = snap
        return snap

    def set_channel_level(self, channel: int, level: int | float) -> None:
        """Set normalized channel level (0.0..1.0; accepts 0..255 legacy input)."""
        tab = self._get_inde_tab()
        if tab is not None and 1 <= channel <= MAX_CHANNELS:
            raw = float(level)
            norm = raw / 255.0 if raw > 1.0 else max(0.0, min(1.0, raw))
            tab.user_channels[channel - 1] = norm
            self.invalidate_channel_snapshot(channel)

    def wheel_level(self, step: int, direction: Gdk.ScrollDirection) -> None:
        """Change channels level with a wheel (normalized 0.0..1.0)."""
        delta = float(step) / 255.0
        channels = self.get_selected_channels()
        for channel in channels:
            channel_widget = self.get_channel_widget(channel)
            if channel_widget is not None:
                widget = channel_widget
                level = float(widget.level)
                if direction == Gdk.ScrollDirection.UP:
                    level = min(level + delta, 1.0)
                elif direction == Gdk.ScrollDirection.DOWN:
                    level = max(level - delta, 0.0)
                widget.level = level
                widget.next_level = level
                widget.queue_draw()
                self.set_channel_level(channel, level)

    def is_manual_channel(self, channel: int) -> bool:
        """Return True if *channel* has an uncommitted independent override."""
        tab = self._get_inde_tab()
        if tab is None or not 1 <= channel <= MAX_CHANNELS:
            return False
        return bool(tab.user_channels[channel - 1] >= 0.0)

    def filter_channels(self, child: Gtk.FlowBoxChild, _user_data: object) -> bool:
        """Filter channels to display."""
        tab = self._get_inde_tab()
        if (
            self.lightshow is None
            or not self.lightshow.independents.independents
            or tab is None
        ):
            child.set_visible(False)
            return False
        path, _focus_column = tab.treeview.get_cursor()
        if path:
            row = path.get_indices()[0]
            if self.view_mode == VIEW_MODES["Active"]:
                return self._filter_active(row, child)
            if self.view_mode == VIEW_MODES["Patched"]:
                return self._filter_patched(row, child)
            channel = child.get_index() + 1
            if self.view_mode == VIEW_MODES["Devices"] and not self.is_device_channel(
                channel
            ):
                child.set_visible(False)
                return False
            if self.view_mode == VIEW_MODES[
                "Selected"
            ] and not self.is_selected_channel(channel, child):
                child.set_visible(False)
                return False
            if self.view_mode == VIEW_MODES["Manual"] and not self.is_manual_channel(
                channel
            ):
                child.set_visible(False)
                return False
            return self._filter_all(row, child)
        child.set_visible(False)
        return False

    def _filter_active(self, row: int, child: Gtk.FlowBoxChild) -> bool:
        """Filter in Active mode."""
        tab = self._get_inde_tab()
        if tab is None or self.lightshow is None:
            return False
        channel_index = child.get_index()
        channel_widget = child.get_child()
        if channel_widget is None:
            return False
        widget = typing.cast("ChannelWidget", channel_widget)

        user_channels = tab.user_channels
        channels = self.lightshow.independents.independents[row].levels
        if channels.get(channel_index + 1) or child.is_selected():
            if user_channels[channel_index] < 0.0:
                widget.level = float(channels.get(channel_index + 1, 0.0))
                widget.next_level = widget.level
            else:
                widget.level = float(user_channels[channel_index])
                widget.next_level = widget.level
            child.set_visible(True)
            return True
        if user_channels[channel_index] >= 0.0:
            widget.level = float(user_channels[channel_index])
            widget.next_level = widget.level
            child.set_visible(True)
            return True
        widget.level = 0.0
        widget.next_level = 0.0
        child.set_visible(False)
        return False

    def _filter_patched(self, row: int, child: Gtk.FlowBoxChild) -> bool:
        """Filter in Patched mode."""
        if self.lightshow is None:
            return False
        channel = child.get_index() + 1
        if not self.lightshow.patch.is_patched(channel):
            child.set_visible(False)
            return False
        return self._filter_all(row, child)

    def _filter_all(self, row: int, child: Gtk.FlowBoxChild) -> bool:
        """Filter in All channels mode."""
        tab = self._get_inde_tab()
        if tab is None or self.lightshow is None:
            return False
        channel_index = child.get_index()
        channel_widget = child.get_child()
        if channel_widget is None:
            return False
        widget = typing.cast("ChannelWidget", channel_widget)

        user_channels = tab.user_channels
        channels = self.lightshow.independents.independents[row].levels
        if channels.get(channel_index + 1) or child.is_selected():
            if user_channels[channel_index] < 0.0:
                widget.level = float(channels.get(channel_index + 1, 0.0))
                widget.next_level = widget.level
            else:
                widget.level = float(user_channels[channel_index])
                widget.next_level = widget.level
            child.set_visible(True)
            return True
        if user_channels[channel_index] >= 0.0:
            widget.level = float(user_channels[channel_index])
            widget.next_level = widget.level
            child.set_visible(True)
            return True
        widget.level = 0.0
        widget.next_level = 0.0
        child.set_visible(True)
        return True
