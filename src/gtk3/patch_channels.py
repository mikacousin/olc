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
"""Device-centric DMX patch view for GTK3."""

from __future__ import annotations

import re
import typing
from gettext import gettext as _
from typing import Any, Optional

from gi.repository import Gdk, GLib, Gtk

from olc.define import MAX_CHANNELS
from olc.devices.builtin import create_dimmer_definition, populate_builtin_library
from olc.devices.color_pick.gels import resolve_gel_hex
from olc.devices.device import FixtureType
from olc.gtk3.dialogs.patch_device import AddDeviceDialog, FixtureExchangeDialog
from olc.gtk3.widgets.curve import get_curve_display_name
from olc.gtk3.widgets.curve_popover import CurveSelectionPopover
from olc.gtk3.widgets.patch_popovers import (
    FixtureSelectionPopover,
    GelSelectionPopover,
    ModeSelectionPopover,
)
from olc.show.patch import PatchCollisionError

if typing.TYPE_CHECKING:
    from gi.repository import Gio

    from olc.core.commandline import CoreCommandLine
    from olc.core.dmx_backend import DMXBackend
    from olc.devices.device import LightingDevice
    from olc.devices.fixture import FixtureLibrary
    from olc.gtk3.application import Application
    from olc.gtk3.tabs_manager import Tabs
    from olc.gtk3.window import Window
    from olc.show.lightshow import LightShow
    from olc.show.patch import PatchManager

# Column indices for the devices ListStore
COL_ID = 0
COL_NAME = 1
COL_TYPE = 2
COL_MODE = 3
COL_UNIVERSE = 4
COL_ADDRESS = 5
COL_FOOTPRINT = 6
COL_CURVE = 7
COL_GEL = 8
COL_COLOR = 9
COL_IS_PATCHED = 10
COL_RAW_ID = 11
COL_RAW_UNIV = 12
COL_RAW_ADDR = 13
COL_GEL_BG = 14
COL_GEL_BG_SET = 15
COL_PT_OPTS = 16
COL_NOTES = 17
COL_PART_NUM = 18

# Visual column order depending on sort mode
_LOGICAL_COL_ORDER = [
    COL_ID,
    COL_NAME,
    COL_TYPE,
    COL_MODE,
    COL_UNIVERSE,
    COL_ADDRESS,
    COL_FOOTPRINT,
    COL_CURVE,
    COL_GEL,
    COL_PT_OPTS,
    COL_NOTES,
]
_PHYSICAL_COL_ORDER = [
    COL_UNIVERSE,
    COL_ADDRESS,
    COL_ID,
    COL_NAME,
    COL_TYPE,
    COL_MODE,
    COL_FOOTPRINT,
    COL_CURVE,
    COL_GEL,
    COL_PT_OPTS,
    COL_NOTES,
]


# pylint: disable=too-many-instance-attributes, too-many-public-methods
def compute_sequential_dmx_addresses(
    footprints: list[int],
    start_universe: int,
    start_address: int,
) -> list[tuple[int, int]]:
    """Compute sequential (universe, address) pairs for a list of footprints.

    Advances to `(universe + 1, 1)` whenever `cur_addr + fp - 1 > 512`.
    """
    result: list[tuple[int, int]] = []
    cur_univ = max(1, int(start_universe))
    cur_addr = max(1, min(512, int(start_address)))
    for raw_fp in footprints:
        fp = max(1, int(raw_fp))
        if cur_addr + fp - 1 > 512:
            cur_univ += 1
            cur_addr = 1
        result.append((cur_univ, cur_addr))
        cur_addr += fp
    return result


class PatchChannelsTab(Gtk.Box):
    """Tab to patch lighting devices."""

    app: Application
    patch: PatchManager
    lightshow: LightShow
    tabs: Tabs
    window: Window
    settings: Gio.Settings
    backend: DMXBackend
    commandline: CoreCommandLine
    _fallback_fixture_library: FixtureLibrary
    sort_mode: str
    scope_mode: str
    devices_store: Gtk.ListStore
    devices_treeview: Gtk.TreeView
    devices_scroll: Gtk.ScrolledWindow
    toolbar: Gtk.Box
    sort_toggle_btn: Gtk.ToggleButton
    scope_toggle_btn: Gtk.ToggleButton
    add_device_btn: Gtk.Button
    remove_device_btn: Gtk.Button
    exchange_btn: Gtk.Button
    curve_column: Optional[Gtk.TreeViewColumn]
    gel_column: Optional[Gtk.TreeViewColumn]
    mode_column: Optional[Gtk.TreeViewColumn]
    type_column: Optional[Gtk.TreeViewColumn]
    curve_popover: CurveSelectionPopover
    gel_popover: GelSelectionPopover
    mode_popover: ModeSelectionPopover
    fixture_popover: FixtureSelectionPopover
    _active_curve_device_id: Optional[int]
    _active_gel_device_id: Optional[int]
    _active_popover_device_id: Optional[int]
    tree_columns: dict[int, Gtk.TreeViewColumn]
    cell_renderers: dict[int, Gtk.CellRendererText]

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def __init__(self, app: Application) -> None:
        self.app = app
        self.patch = app.core.lightshow.patch
        self.lightshow = app.core.lightshow
        self.tabs = app.tabs if app.tabs is not None else typing.cast(typing.Any, None)
        self.window = (
            app.window if app.window is not None else typing.cast(typing.Any, None)
        )
        self.settings = app.settings
        self.backend = (
            app.core.backend
            if app.core.backend is not None
            else typing.cast(typing.Any, None)
        )
        self.commandline = app.core.commandline
        self._fallback_fixture_library = (
            getattr(self.lightshow, "fixture_library", None)
            or populate_builtin_library()
        )
        self.sort_mode = "logical"
        self.scope_mode = "patched"
        self.curve_column = None
        self.gel_column = None
        self.pt_opts_column = None
        self.mode_column = None
        self.type_column = None
        self._active_curve_device_id = None
        self._active_gel_device_id = None
        self._active_pt_device_id = None
        self._active_popover_device_id = None
        self._updating_pt_popover: bool = False
        self._needs_idle_refresh: bool = False
        self.tree_columns = {}
        self.cell_renderers = {}
        self.curve_popover = CurveSelectionPopover(
            self.lightshow, self._on_curve_selected
        )
        self.gel_popover = GelSelectionPopover(self._on_gel_selected)
        self.mode_popover = ModeSelectionPopover(self._on_mode_selected)
        self.fixture_popover = FixtureSelectionPopover(
            self.fixture_library,
            self._on_fixture_selected,
            self._on_fixture_advanced_selected,
        )

        Gtk.Box.__init__(self, orientation=Gtk.Orientation.VERTICAL, spacing=4)

        self._setup_toolbar()
        self._setup_views()
        self.populate_devices_store()

    @property
    def fixture_library(self) -> FixtureLibrary:
        """Return the active lightshow FixtureLibrary dynamically."""
        return (
            getattr(self.lightshow, "fixture_library", None)
            or self._fallback_fixture_library
        )

    def _setup_toolbar(self) -> None:
        """Create top action toolbar for device patch management."""
        self.toolbar = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.toolbar.set_margin_start(6)
        self.toolbar.set_margin_end(6)
        self.toolbar.set_margin_top(4)

        row1 = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.sort_toggle_btn = Gtk.ToggleButton(label="Sort by Channels")
        self.sort_toggle_btn.connect("toggled", self._on_sort_toggled)
        row1.pack_start(self.sort_toggle_btn, False, False, 0)

        self.scope_toggle_btn = Gtk.ToggleButton(label="Patched only")
        self.scope_toggle_btn.connect("toggled", self._on_scope_toggled)
        row1.pack_start(self.scope_toggle_btn, False, False, 0)

        self.add_device_btn = Gtk.Button(label="Add Device")
        self.add_device_btn.connect("clicked", self._on_add_device_clicked)
        row1.pack_start(self.add_device_btn, False, False, 0)

        self.remove_device_btn = Gtk.Button(label="Remove Device")
        self.remove_device_btn.connect("clicked", self._on_remove_device_clicked)
        row1.pack_start(self.remove_device_btn, False, False, 0)

        self.add_part_btn = Gtk.Button(label=_("Add Part"))
        self.add_part_btn.set_tooltip_text(
            _("Add another physical fixture on the same channel")
        )
        self.add_part_btn.connect("clicked", self._on_add_part_clicked)
        row1.pack_start(self.add_part_btn, False, False, 0)

        self.exchange_btn = Gtk.Button(label="Fixture Exchange")
        self.exchange_btn.connect("clicked", self._on_exchange_clicked)
        row1.pack_start(self.exchange_btn, False, False, 0)
        self.toolbar.pack_start(row1, False, False, 0)

        row2 = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.edit_3d_btn = Gtk.Button(label=_("3D / Focus…"))
        self.edit_3d_btn.set_tooltip_text(
            _("Edit 3D position, focus point, orientation, and beam angle")
        )
        self.edit_3d_btn.connect("clicked", self._on_edit_3d_clicked)
        row2.pack_start(self.edit_3d_btn, False, False, 0)

        self.stage_3d_btn = Gtk.Button(label=_("Stage / Fog…"))
        self.stage_3d_btn.set_tooltip_text(
            _("Configure 3D stage floor dimensions, grid, color, and fog")
        )
        self.stage_3d_btn.connect("clicked", self._on_stage_3d_clicked)
        row2.pack_start(self.stage_3d_btn, False, False, 0)

        # Global patch operations (packed on the right)
        self.unpatch_all_btn = Gtk.Button(label="Unpatch all")
        self.unpatch_all_btn.connect("clicked", self._on_unpatch_all_clicked)
        row2.pack_end(self.unpatch_all_btn, False, False, 0)

        self.patch_1on1_btn = Gtk.Button(label="Patch 1:1")
        self.patch_1on1_btn.connect("clicked", self._on_patch_1on1_clicked)
        row2.pack_end(self.patch_1on1_btn, False, False, 0)
        self.toolbar.pack_start(row2, False, False, 0)

        toolbar_scroll = Gtk.ScrolledWindow()
        toolbar_scroll.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.NEVER)
        toolbar_scroll.set_propagate_natural_width(False)
        toolbar_scroll.set_propagate_natural_height(True)
        toolbar_scroll.add(self.toolbar)
        self.pack_start(toolbar_scroll, False, False, 2)

    def _setup_views(self) -> None:
        """Create the Devices TreeView and add it to the tab."""
        self.devices_store = Gtk.ListStore(
            str,  # COL_ID (Channel / Device ID string or "-")
            str,  # COL_NAME
            str,  # COL_TYPE
            str,  # COL_MODE
            str,  # COL_UNIVERSE
            str,  # COL_ADDRESS
            str,  # COL_FOOTPRINT
            str,  # COL_CURVE
            str,  # COL_GEL
            str,  # COL_COLOR ("#dedede" or "#777777")
            bool,  # COL_IS_PATCHED
            int,  # COL_RAW_ID
            int,  # COL_RAW_UNIV
            int,  # COL_RAW_ADDR
            str,  # COL_GEL_BG
            bool,  # COL_GEL_BG_SET
            str,  # COL_PT_OPTS
            str,  # COL_NOTES
            int,  # COL_PART_NUM (1 for Part 1, >=2 for PatchPart, 0 for vacant)
        )
        self.devices_treeview = Gtk.TreeView(model=self.devices_store)
        self.devices_treeview.set_enable_search(True)
        selection = self.devices_treeview.get_selection()
        selection.set_mode(Gtk.SelectionMode.MULTIPLE)
        selection.connect("changed", self._on_selection_changed)

        edit_callbacks = {
            COL_ID: self._on_channel_edited,
            COL_NAME: self._on_label_edited,
            COL_UNIVERSE: self._on_universe_edited,
            COL_ADDRESS: self._on_address_edited,
            COL_NOTES: self._on_notes_edited,
        }

        columns_spec = [
            ("Channel", COL_ID, 70),
            ("Label / Name", COL_NAME, 180),
            ("Fixture", COL_TYPE, 150),
            ("Mode", COL_MODE, 120),
            ("Universe", COL_UNIVERSE, 80),
            ("Address", COL_ADDRESS, 90),
            ("Footprint", COL_FOOTPRINT, 80),
            ("Curve", COL_CURVE, 100),
            ("Gel", COL_GEL, 95),
            ("Pan/Tilt", COL_PT_OPTS, 85),
            ("Notes", COL_NOTES, 160),
        ]
        for title, col_idx, min_width in columns_spec:
            renderer = Gtk.CellRendererText()
            if col_idx == COL_GEL:
                column = Gtk.TreeViewColumn(title)
                swatch_renderer = Gtk.CellRendererText()
                swatch_renderer.set_fixed_size(14, -1)
                column.pack_start(swatch_renderer, False)
                column.set_cell_data_func(swatch_renderer, self._gel_swatch_data_func)
                column.pack_start(renderer, True)
                column.add_attribute(renderer, "text", col_idx)
                column.add_attribute(renderer, "foreground", COL_COLOR)
                self.gel_column = column
            else:
                column = Gtk.TreeViewColumn(title, renderer)
                column.add_attribute(renderer, "text", col_idx)
                column.add_attribute(renderer, "foreground", COL_COLOR)
            column.set_min_width(min_width)
            column.set_resizable(True)
            if col_idx in edit_callbacks:
                column.set_cell_data_func(renderer, self._cell_data_func, col_idx)
                renderer.connect("edited", edit_callbacks[col_idx])
                renderer.connect(
                    "editing-started", self._on_cell_editing_started, col_idx
                )
            if col_idx == COL_CURVE:
                self.curve_column = column
            elif col_idx == COL_PT_OPTS:
                self.pt_opts_column = column
            elif col_idx == COL_MODE:
                self.mode_column = column
            elif col_idx == COL_TYPE:
                self.type_column = column
            self.cell_renderers[col_idx] = renderer
            self.tree_columns[col_idx] = column
            self.devices_treeview.append_column(column)

        self._reorder_columns_for_mode(self.sort_mode)

        self.devices_treeview.connect(
            "button-press-event", self._on_treeview_button_press
        )
        self.devices_treeview.connect("key-press-event", self._on_treeview_key_press)

        self.devices_scroll = Gtk.ScrolledWindow()
        self.devices_scroll.set_policy(
            Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC
        )
        self.devices_scroll.add(self.devices_treeview)
        self.pack_start(self.devices_scroll, True, True, 0)

    # -------------------------------------------------------------------------
    # Device Table Data & Sorting
    # -------------------------------------------------------------------------

    def select_row_index(self, index: int) -> None:
        """Set cursor to the specified row index and scroll into view."""
        if 0 <= index < len(self.devices_store):
            path = Gtk.TreePath.new_from_indices([index])
            self.devices_treeview.set_cursor(path)
            self.devices_treeview.scroll_to_cell(path, None, False, 0.0, 0.0)

    def grab_focus(self) -> None:
        """Delegate focus to the devices TreeView."""
        self.devices_treeview.grab_focus()

    def populate_devices_store(self, restore_index: Optional[int] = None) -> None:
        """Populate devices ListStore while preserving scroll and multi-selection."""
        prev_idx = restore_index
        if prev_idx is None:
            curr_path, _ = self.devices_treeview.get_cursor()
            if curr_path is not None:
                prev_idx = curr_path.get_indices()[0]

        saved_selected_rows = (
            set(self.get_selected_row_targets()) if restore_index is None else set()
        )
        vadj = self.devices_treeview.get_vadjustment()
        saved_scroll = vadj.get_value() if vadj is not None else None

        self.devices_treeview.set_model(None)
        try:
            self.devices_store.clear()
            if self.scope_mode == "all":
                if self.sort_mode == "physical":
                    self._populate_all_addresses()
                else:
                    self._populate_all_channels()
            else:
                self._populate_patched_devices()
        finally:
            self.devices_treeview.set_model(self.devices_store)

        if len(self.devices_store) == 0:
            return

        if restore_index is not None:
            target_idx = restore_index if restore_index < len(self.devices_store) else 0
            self.select_row_index(target_idx)
            return

        # Restore cursor and multi-selection without forcing a scroll jump
        selection = self.devices_treeview.get_selection()
        restored_paths: list[Gtk.TreePath] = []
        if saved_selected_rows:
            for row_idx in range(len(self.devices_store)):
                row = self.devices_store[row_idx]
                if (
                    bool(row[COL_IS_PATCHED])
                    and (
                        int(row[COL_RAW_ID]),
                        int(row[COL_PART_NUM]),
                    )
                    in saved_selected_rows
                ):
                    restored_paths.append(Gtk.TreePath.new_from_indices([row_idx]))

        if restored_paths:
            cursor_path = (
                Gtk.TreePath.new_from_indices([prev_idx])
                if (prev_idx is not None and prev_idx < len(self.devices_store))
                else restored_paths[0]
            )
            self.devices_treeview.set_cursor(cursor_path, None, False)
            selection.unselect_all()
            for p in restored_paths:
                selection.select_path(p)
        else:
            target_idx = (
                prev_idx
                if (prev_idx is not None and prev_idx < len(self.devices_store))
                else 0
            )
            self.devices_treeview.set_cursor(
                Gtk.TreePath.new_from_indices([target_idx]), None, False
            )

        if vadj is not None and saved_scroll is not None:
            scroll_val = saved_scroll

            def _restore_scroll() -> bool:
                max_val = max(0.0, vadj.get_upper() - vadj.get_page_size())
                vadj.set_value(min(scroll_val, max_val))
                return False

            _restore_scroll()
            GLib.idle_add(_restore_scroll)

    @staticmethod
    def _gel_swatch_data_func(
        _column: Gtk.TreeViewColumn,
        cell: Gtk.CellRenderer,
        model: Gtk.TreeModel,
        treeiter: Gtk.TreeIter,
        _data: object = None,
    ) -> None:
        """Render gel color swatch only when a gel is defined (avoid black box)."""
        if bool(model.get_value(treeiter, COL_GEL_BG_SET)):
            cell.set_property("cell-background", model.get_value(treeiter, COL_GEL_BG))
        else:
            cell.set_property("cell-background-set", False)

    @staticmethod
    def _gel_row_values(dev: Optional[LightingDevice]) -> tuple[str, str, bool]:
        """Return (label, background_hex, background_set) for the Gel column."""
        if dev is None:
            return ("-", "#000000", False)
        if dev.has_color_capability:
            return ("—", "#000000", False)
        hex_col = dev.effective_gel_color
        label = dev.gel or (hex_col if hex_col else "-")
        return (label, hex_col or "#000000", bool(hex_col))

    @staticmethod
    def _format_pan_tilt_options(dev: Optional[LightingDevice]) -> str:
        """Return a concise summary of Pan/Tilt invert & swap options."""
        if dev is None or not dev.has_pan_tilt:
            return ""
        tags: list[str] = []
        if dev.is_pan_inverted:
            tags.append("Inv P")
        if dev.is_tilt_inverted:
            tags.append("Inv T")
        if dev.swap_pan_tilt:
            tags.append("Swap")
        return ", ".join(tags) if tags else "-"

    def _append_part_row(self, dev: LightingDevice, part: Any) -> None:  # noqa: ANN401
        """Append a PatchPart (>= 2) row to devices_store."""
        curve = self.lightshow.curves.get_curve(part.curve_id)
        curve_str = (
            get_curve_display_name(curve)
            if curve is not None
            else (_("Linear") if part.curve_id == 0 else f"Curve #{part.curve_id}")
        )
        is_two_fer = part.is_two_fer(dev.universe, dev.address)
        mode_str = _("Two-fer") if is_two_fer else (dev.mode_name or "-")
        univ_str = f"= {dev.universe}" if is_two_fer else str(part.universe or "-")
        addr_str = f"= {dev.address}" if is_two_fer else str(part.address or "-")
        gel_code = str(part.gel or "").strip()
        gel_hex = str(part.effective_gel_color or "").strip()
        gel_str = gel_code if gel_code else "-"
        gel_bg = gel_hex if gel_hex else "#000000"
        gel_bg_set = bool(gel_hex)
        self.devices_store.append(
            [
                f"  ↳ {dev.fixture_id} · P{part.part_number}",
                part.label or dev.label or f"Device {dev.fixture_id}",
                dev.fixture_name,
                mode_str,
                univ_str,
                addr_str,
                str(dev.channel_count()),
                curve_str,
                gel_str,
                "#a8c4e0",
                True,
                dev.fixture_id,
                part.universe if not is_two_fer and part.universe else dev.universe,
                part.address if not is_two_fer and part.address else dev.address,
                gel_bg,
                gel_bg_set,
                "-",
                part.notes,
                part.part_number,
            ]
        )

    def _populate_patched_devices(self) -> None:
        """Populate only patched devices (and their PatchParts), sorted by sort_mode."""
        devices = list(self.patch.devices.values())
        if self.sort_mode == "physical":
            entries: list[tuple[int, int, int, int, LightingDevice, Any]] = []
            for dev in devices:
                entries.append(
                    (dev.universe, dev.address, dev.fixture_id, 1, dev, None)
                )
                for part in dev.parts:
                    eff_u = (
                        dev.universe
                        if part.is_two_fer(dev.universe, dev.address)
                        else (part.universe or 0)
                    )
                    eff_a = (
                        dev.address
                        if part.is_two_fer(dev.universe, dev.address)
                        else (part.address or 0)
                    )
                    entries.append(
                        (eff_u, eff_a, dev.fixture_id, part.part_number, dev, part)
                    )
            entries.sort(key=lambda e: (e[0], e[1], e[2], e[3]))
            for _u, _a, _fid, _pnum, dev, part in entries:
                if part is not None:
                    self._append_part_row(dev, part)
                    continue
                curve = self.lightshow.curves.get_curve(dev.curve_id)
                curve_str = (
                    get_curve_display_name(curve)
                    if curve is not None
                    else (
                        _("Linear") if dev.curve_id == 0 else f"Curve #{dev.curve_id}"
                    )
                )
                mode_str = dev.mode_name if dev.mode_name else "-"
                gel_str, gel_bg, gel_bg_set = self._gel_row_values(dev)
                self.devices_store.append(
                    [
                        str(dev.fixture_id),
                        dev.label or f"Device {dev.fixture_id}",
                        dev.fixture_name,
                        mode_str,
                        str(dev.universe_display_str) if dev.channels else "-",
                        dev.address_range_str,
                        str(dev.channel_count()),
                        curve_str,
                        gel_str,
                        "#dedede",
                        True,
                        dev.fixture_id,
                        dev.universe if dev.channels else 0,
                        dev.address if dev.channels else 0,
                        gel_bg,
                        gel_bg_set,
                        self._format_pan_tilt_options(dev),
                        dev.notes,
                        1,
                    ]
                )
            return

        devices.sort(key=lambda d: d.fixture_id)
        for dev in devices:
            curve = self.lightshow.curves.get_curve(dev.curve_id)
            curve_str = (
                get_curve_display_name(curve)
                if curve is not None
                else (_("Linear") if dev.curve_id == 0 else f"Curve #{dev.curve_id}")
            )
            mode_str = dev.mode_name if dev.mode_name else "-"
            gel_str, gel_bg, gel_bg_set = self._gel_row_values(dev)
            self.devices_store.append(
                [
                    str(dev.fixture_id),
                    dev.label or f"Device {dev.fixture_id}",
                    dev.fixture_name,
                    mode_str,
                    str(dev.universe_display_str) if dev.channels else "-",
                    dev.address_range_str,
                    str(dev.channel_count()),
                    curve_str,
                    gel_str,
                    "#dedede",
                    True,
                    dev.fixture_id,
                    dev.universe if dev.channels else 0,
                    dev.address if dev.channels else 0,
                    gel_bg,
                    gel_bg_set,
                    self._format_pan_tilt_options(dev),
                    dev.notes,
                    1,
                ]
            )
            for part in dev.parts:
                self._append_part_row(dev, part)

    def _populate_all_channels(self) -> None:
        """Populate channels 1..MAX_CHANNELS with patched devices or vacant slots."""
        for ch in range(1, MAX_CHANNELS + 1):
            dev = self.patch.get_device(ch)
            if dev is not None:
                curve = self.lightshow.curves.get_curve(dev.curve_id)
                curve_str = (
                    get_curve_display_name(curve)
                    if curve is not None
                    else (
                        _("Linear") if dev.curve_id == 0 else f"Curve #{dev.curve_id}"
                    )
                )
                mode_str = dev.mode_name if dev.mode_name else "-"
                gel_str, gel_bg, gel_bg_set = self._gel_row_values(dev)
                self.devices_store.append(
                    [
                        str(dev.fixture_id),
                        dev.label or f"Device {dev.fixture_id}",
                        dev.fixture_name,
                        mode_str,
                        str(dev.universe_display_str) if dev.channels else "-",
                        dev.address_range_str,
                        str(dev.channel_count()),
                        curve_str,
                        gel_str,
                        "#dedede",
                        True,
                        dev.fixture_id,
                        dev.universe if dev.channels else 0,
                        dev.address if dev.channels else 0,
                        gel_bg,
                        gel_bg_set,
                        self._format_pan_tilt_options(dev),
                        dev.notes,
                        1,
                    ]
                )
                for part in dev.parts:
                    self._append_part_row(dev, part)
            else:
                self.devices_store.append(
                    [
                        str(ch),
                        "-",
                        "-",
                        "-",
                        "-",
                        "-",
                        "-",
                        "-",
                        "-",
                        "#777777",
                        False,
                        ch,
                        0,
                        0,
                        "#000000",
                        False,
                        "",
                        "",
                        0,
                    ]
                )

    def _populate_all_addresses(self) -> None:
        """Populate all 512 DMX addresses per active universe."""
        for u in self.patch.universes:
            for addr in range(1, 513):
                info = self.patch.get_address_parameter_info(u, addr)
                if info is not None:
                    dev = self.patch.get_device(info.device_id)
                    if dev is not None:
                        curve = self.lightshow.curves.get_curve(dev.curve_id)
                        curve_str = (
                            get_curve_display_name(curve)
                            if curve is not None
                            else (
                                _("Linear")
                                if dev.curve_id == 0
                                else f"Curve #{dev.curve_id}"
                            )
                        )
                        param_suffix = (
                            f" ({info.short_name})"
                            if not info.is_simple_dimmer and info.short_name
                            else ""
                        )
                        label_str = (
                            f"{dev.label or f'Device {dev.fixture_id}'}{param_suffix}"
                        )
                        fixture_str = dev.fixture_name
                        mode_str = dev.mode_name if dev.mode_name else "-"
                        footprint_str = str(dev.channel_count())
                        raw_id = dev.fixture_id
                        gel_str, gel_bg, gel_bg_set = self._gel_row_values(dev)
                        pt_str = self._format_pan_tilt_options(dev)
                        notes_str = dev.notes
                    else:
                        output_info = self.patch.get_output_info(u, addr)
                        dim_curve_id = output_info[1] if output_info is not None else 0
                        curve = self.lightshow.curves.get_curve(dim_curve_id)
                        curve_str = (
                            get_curve_display_name(curve)
                            if curve is not None
                            else (
                                _("Linear")
                                if dim_curve_id == 0
                                else f"Curve #{dim_curve_id}"
                            )
                        )
                        label_str = f"Channel {info.device_id}"
                        fixture_str = "Dimmer" if info.is_simple_dimmer else "-"
                        mode_str = "-"
                        footprint_str = "1"
                        raw_id = info.device_id
                        gel_str, gel_bg, gel_bg_set = "-", "#000000", False
                        pt_str = ""
                        notes_str = ""

                    self.devices_store.append(
                        [
                            str(raw_id),
                            label_str,
                            fixture_str,
                            mode_str,
                            str(u),
                            str(addr),
                            footprint_str,
                            curve_str,
                            gel_str,
                            "#dedede",
                            True,
                            raw_id,
                            u,
                            addr,
                            gel_bg,
                            gel_bg_set,
                            pt_str,
                            notes_str,
                            1,
                        ]
                    )
                else:
                    self.devices_store.append(
                        [
                            "-",
                            "-",
                            "-",
                            "-",
                            str(u),
                            str(addr),
                            "-",
                            "-",
                            "-",
                            "#777777",
                            False,
                            0,
                            u,
                            addr,
                            "#000000",
                            False,
                            "",
                            "",
                            0,
                        ]
                    )

    def _get_cell_pointing_rect(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> Gdk.Rectangle:
        rect = treeview.get_cell_area(path, col)
        rect_x, rect_y = treeview.convert_bin_window_to_widget_coords(rect.x, rect.y)
        pointing_rect = Gdk.Rectangle()
        pointing_rect.x = rect_x
        pointing_rect.y = rect_y
        pointing_rect.width = rect.width
        pointing_rect.height = rect.height
        return pointing_rect

    def _open_curve_popover_at_cell(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> bool:
        """Open curve popover pointing to the specified cell."""
        model = treeview.get_model()
        if model is None:
            return False
        treeiter = model.get_iter(path)
        if not bool(model.get_value(treeiter, COL_IS_PATCHED)):
            return False
        device_id = int(model.get_value(treeiter, COL_RAW_ID))
        part_num = int(model.get_value(treeiter, COL_PART_NUM))
        dev = self.patch.devices.get(device_id)
        if dev is None:
            return False

        self._active_curve_device_id = device_id
        self._active_curve_part_num = part_num
        active_curve = dev.curve_id
        if part_num >= 2:
            part = dev.get_part(part_num)
            if part is not None:
                active_curve = part.curve_id
        selection = treeview.get_selection()
        if not selection.path_is_selected(path):
            selection.unselect_all()
            selection.select_path(path)

        pointing_rect = self._get_cell_pointing_rect(treeview, path, col)
        self.curve_popover.open_for_curve(
            active_curve, relative_to=treeview, pointing_to=pointing_rect
        )
        return True

    def _open_gel_popover_at_cell(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> bool:
        """Open gel popover pointing to the specified cell (dimmers only)."""
        model = treeview.get_model()
        if model is None:
            return False
        treeiter = model.get_iter(path)
        if not bool(model.get_value(treeiter, COL_IS_PATCHED)):
            return False
        device_id = int(model.get_value(treeiter, COL_RAW_ID))
        part_num = int(model.get_value(treeiter, COL_PART_NUM))
        dev = self.patch.devices.get(device_id)
        if dev is None or dev.has_color_capability:
            return False

        self._active_gel_device_id = device_id
        self._active_gel_part_num = part_num
        target_obj: Any = dev.get_part(part_num) if part_num >= 2 else dev
        if target_obj is None:
            target_obj = dev
        selection = treeview.get_selection()
        if not selection.path_is_selected(path):
            selection.unselect_all()
            selection.select_path(path)

        pointing_rect = self._get_cell_pointing_rect(treeview, path, col)
        self.gel_popover.open_for_device(
            target_obj, relative_to=treeview, pointing_to=pointing_rect
        )
        return True

    def _open_pan_tilt_popover_at_cell(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> bool:
        """Open Pan/Tilt invert & swap popover pointing to the specified cell."""
        model = treeview.get_model()
        if model is None:
            return False
        treeiter = model.get_iter(path)
        if not bool(model.get_value(treeiter, COL_IS_PATCHED)):
            return False
        device_id = int(model.get_value(treeiter, COL_RAW_ID))
        dev = self.patch.devices.get(device_id)
        if dev is None or not dev.has_pan_tilt:
            return False

        self._active_pt_device_id = device_id
        selection = treeview.get_selection()
        if not selection.path_is_selected(path):
            selection.unselect_all()
            selection.select_path(path)

        pointing_rect = self._get_cell_pointing_rect(treeview, path, col)
        popover = Gtk.Popover()
        popover.set_relative_to(treeview)
        popover.set_pointing_to(pointing_rect)
        popover.set_position(Gtk.PositionType.BOTTOM)
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        vbox.set_border_width(8)

        self._updating_pt_popover = True
        try:
            chk_pan = Gtk.CheckButton(label=_("Invert Pan"))
            chk_pan.set_active(dev.is_pan_inverted)
            chk_pan.connect("toggled", self._on_pt_option_toggled, "invert_pan")
            vbox.add(chk_pan)

            chk_tilt = Gtk.CheckButton(label=_("Invert Tilt"))
            chk_tilt.set_active(dev.is_tilt_inverted)
            chk_tilt.connect("toggled", self._on_pt_option_toggled, "invert_tilt")
            vbox.add(chk_tilt)

            chk_swap = Gtk.CheckButton(label=_("Swap Pan / Tilt"))
            chk_swap.set_active(dev.swap_pan_tilt)
            chk_swap.connect("toggled", self._on_pt_option_toggled, "swap_pan_tilt")
            vbox.add(chk_swap)
        finally:
            self._updating_pt_popover = False

        vbox.show_all()
        popover.add(vbox)
        popover.popup()
        return True

    def _resolve_edit_targets(self, device_id: int) -> list[int]:
        """Return multi-selected device IDs if *device_id* is part of selection."""
        selected_ids = self.get_selected_device_ids()
        if len(selected_ids) > 1 and device_id in selected_ids:
            return selected_ids
        return [device_id]

    def _resolve_row_targets(
        self, device_id: int, part_num: int
    ) -> list[tuple[int, int]]:
        """Return ``[(device_id, part_num), ...]`` for single or multi-row edits."""
        key = (device_id, part_num)
        selected = self.get_selected_row_targets()
        if len(selected) > 1 and key in selected:
            return selected
        return [key]

    def _on_pt_option_toggled(self, widget: Gtk.CheckButton, option_key: str) -> None:
        """Apply Pan/Tilt option toggle across single or multi-selected devices."""
        if self._updating_pt_popover or self._active_pt_device_id is None:
            return
        targets = self._resolve_edit_targets(self._active_pt_device_id)
        val = widget.get_active()
        with self.app.core.history.batch(_("Edit Pan/Tilt options")):
            for dev_id in targets:
                dev = self.patch.devices.get(dev_id)
                if dev is None or not dev.has_pan_tilt:
                    continue
                self.app.core.action_registry.execute(
                    "patch.set_device_pan_tilt_options", dev_id, **{option_key: val}
                )
        self.refresh()

    def _open_mode_popover_at_cell(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> bool:
        """Open mode selection popover pointing to the specified cell."""
        model = treeview.get_model()
        if model is None:
            return False
        treeiter = model.get_iter(path)
        if not bool(model.get_value(treeiter, COL_IS_PATCHED)):
            return False
        device_id = int(model.get_value(treeiter, COL_RAW_ID))
        dev = self.patch.devices.get(device_id)
        if dev is None:
            return False
        fdef = self.fixture_library.get(dev.manufacturer, dev.model)
        if fdef is None:
            return False

        self._active_popover_device_id = device_id
        selection = treeview.get_selection()
        selection.unselect_all()
        selection.select_path(path)

        pointing_rect = self._get_cell_pointing_rect(treeview, path, col)
        self.mode_popover.open_for_device(
            dev, fdef, relative_to=treeview, pointing_to=pointing_rect
        )
        return True

    def _open_fixture_popover_at_cell(
        self, treeview: Gtk.TreeView, path: Gtk.TreePath, col: Gtk.TreeViewColumn
    ) -> bool:
        """Open fixture selection popover pointing to the specified cell."""
        model = treeview.get_model()
        if model is None:
            return False
        treeiter = model.get_iter(path)
        if not bool(model.get_value(treeiter, COL_IS_PATCHED)):
            return False
        device_id = int(model.get_value(treeiter, COL_RAW_ID))
        dev = self.patch.devices.get(device_id)
        if dev is None:
            return False

        self._active_popover_device_id = device_id
        selection = treeview.get_selection()
        selection.unselect_all()
        selection.select_path(path)

        pointing_rect = self._get_cell_pointing_rect(treeview, path, col)
        self.fixture_popover.set_library(self.fixture_library)
        self.fixture_popover.open_for_device(
            dev, relative_to=treeview, pointing_to=pointing_rect
        )
        return True

    def _on_treeview_button_press(
        self, treeview: Gtk.TreeView, event: Gdk.EventButton
    ) -> bool:
        """Handle button press on devices TreeView.

        Opens popovers when clicking Curve, Mode, or Fixture columns on patched rows.
        """
        if event.button != 1:
            return False

        path_info = treeview.get_path_at_pos(int(event.x), int(event.y))
        if not path_info:
            return False

        path, col, _cell_x, _cell_y = path_info
        if path is None or col is None:
            return False

        model = treeview.get_model()
        if model is not None:
            treeiter = model.get_iter(path)
            if not bool(model.get_value(treeiter, COL_IS_PATCHED)):
                return False

        if col == self.curve_column:
            return self._open_curve_popover_at_cell(treeview, path, col)
        if col == self.gel_column:
            return self._open_gel_popover_at_cell(treeview, path, col)
        if col == self.pt_opts_column:
            return self._open_pan_tilt_popover_at_cell(treeview, path, col)
        if col == self.mode_column:
            return self._open_mode_popover_at_cell(treeview, path, col)
        if col == self.type_column:
            return self._open_fixture_popover_at_cell(treeview, path, col)
        return False

    def _on_curve_selected(self, curve_id: int) -> None:
        """Handle curve selection from popover (single or multi-selection)."""
        if self._active_curve_device_id is None:
            return
        part_num = getattr(self, "_active_curve_part_num", 1)
        targets = self._resolve_row_targets(self._active_curve_device_id, part_num)
        with self.app.core.history.batch(_("Set fixture curve")):
            for dev_id, pnum in targets:
                if pnum >= 2:
                    self.app.core.action_registry.execute(
                        "patch.update_part", dev_id, pnum, {"curve_id": curve_id}
                    )
                else:
                    self.app.core.action_registry.execute(
                        "patch.set_device_curve", dev_id, curve_id
                    )
        self.refresh()

    def _on_gel_selected(self, gel: str, gel_color: str) -> None:
        """Handle gel selection from popover (single or multi-selection)."""
        if self._active_gel_device_id is None:
            return
        part_num = getattr(self, "_active_gel_part_num", 1)
        targets = self._resolve_row_targets(self._active_gel_device_id, part_num)
        with self.app.core.history.batch(_("Set fixture gel")):
            for dev_id, pnum in targets:
                dev = self.patch.devices.get(dev_id)
                if dev is None or dev.has_color_capability:
                    continue
                if pnum >= 2:
                    self.app.core.action_registry.execute(
                        "patch.update_part",
                        dev_id,
                        pnum,
                        {"gel": gel, "gel_color": gel_color},
                    )
                else:
                    self.app.core.action_registry.execute(
                        "patch.set_device_gel", dev_id, gel, gel_color
                    )
        self.refresh()

    def _on_mode_selected(self, mode_name: str) -> None:
        """Handle mode selection from popover (single or multi-selection)."""
        dev_id = self._active_popover_device_id
        if dev_id is None:
            return
        targets = self._resolve_edit_targets(dev_id)
        with self.app.core.history.batch(_("Change DMX mode")):
            for tid in targets:
                dev = self.patch.get_device(tid)
                if dev is None or dev.mode_name == mode_name:
                    continue
                fixture_key = f"{dev.manufacturer}:{dev.model}"
                fdef = self.fixture_library.get_by_key(fixture_key)
                if fdef is not None and mode_name not in getattr(fdef, "modes", {}):
                    continue
                self._apply_exchange_fixture(tid, fixture_key, mode_name)

    def _on_fixture_selected(self, fixture_key: str) -> None:
        """Handle fixture selection from popover (single or multi-selection)."""
        dev_id = self._active_popover_device_id
        if dev_id is None:
            return
        targets = self._resolve_edit_targets(dev_id)
        with self.app.core.history.batch(_("Exchange fixtures")):
            for tid in targets:
                self._apply_exchange_fixture(tid, fixture_key, None)

    def _on_fixture_advanced_selected(self) -> None:
        """Open FixtureExchangeDialog for the active popover device."""
        dev_id = self._active_popover_device_id
        if dev_id is None:
            return
        dialog = FixtureExchangeDialog(
            parent=self.window,
            patch=self.patch,
            library=self.fixture_library,
            device_id=dev_id,
        )
        response = dialog.run()
        if response == Gtk.ResponseType.OK:
            vals = dialog.get_values()
            try:
                self.exchange_device_fixture(
                    device_id=vals["device_id"],
                    new_fixture_key=vals["fixture_key"],
                    new_mode_name=vals["mode_name"],
                    universe=vals["universe"],
                    address=vals["address"],
                    force=vals["force"],
                )
                warnings = getattr(self.patch, "last_exchange_warnings", [])
                if warnings:
                    self._show_clamping_warning_dialog(warnings)
            except Exception:  # pylint: disable=broad-exception-caught
                pass
        dialog.destroy()

    def _is_device_address_editable(self, device_id: int) -> bool:
        """Return True if the device's address can be edited inline."""
        dev = self.patch.get_device(device_id)
        if dev is None:
            return False
        if dev.fixture_type == FixtureType.DIMMER and len(dev.channels) > 1:
            univs = {ch.universe for ch in dev.channels}
            if len(univs) > 1:
                return False
            addrs = sorted(ch.address for ch in dev.channels)
            if addrs != list(range(addrs[0], addrs[0] + len(addrs))):
                return False
        return True

    def _is_cell_editable(
        self, model: Gtk.TreeModel, treeiter: Gtk.TreeIter, col_idx: int
    ) -> bool:
        """Determine if the specified cell is inline-editable."""
        is_patched = bool(model.get_value(treeiter, COL_IS_PATCHED))
        if col_idx in (COL_NAME, COL_NOTES):
            return is_patched
        if col_idx == COL_UNIVERSE:
            if not is_patched:
                return False
            return self._is_device_address_editable(
                int(model.get_value(treeiter, COL_RAW_ID))
            )
        if col_idx == COL_ADDRESS:
            if is_patched:
                return self._is_device_address_editable(
                    int(model.get_value(treeiter, COL_RAW_ID))
                )
            return self.scope_mode == "all" and self.sort_mode == "logical"
        if col_idx == COL_ID:
            return (
                not is_patched
                and self.scope_mode == "all"
                and self.sort_mode == "physical"
            )
        return False

    def _cell_data_func(
        self,
        _column: Gtk.TreeViewColumn,
        cell: Gtk.CellRenderer,
        model: Gtk.TreeModel,
        treeiter: Gtk.TreeIter,
        col_idx: int,
    ) -> None:
        """Set per-row editable property on CellRendererText."""
        cell.set_property("editable", self._is_cell_editable(model, treeiter, col_idx))

    def _editable_column_order(self) -> list[int]:
        """Return inline-editable column indices in current visual order."""
        order = (
            _PHYSICAL_COL_ORDER if self.sort_mode == "physical" else _LOGICAL_COL_ORDER
        )
        return [
            c
            for c in order
            if c in (COL_ID, COL_NAME, COL_UNIVERSE, COL_ADDRESS, COL_NOTES)
        ]

    def _start_editing_cell(self, row_idx: int, col_idx: int) -> bool:
        """Start inline editing at *row_idx* and *col_idx*."""
        if not 0 <= row_idx < len(self.devices_store):
            return False
        col = self.tree_columns.get(col_idx)
        if col is None:
            return False
        path = Gtk.TreePath.new_from_indices([row_idx])
        self.devices_treeview.set_cursor(path, col, True)
        return False

    def _on_cell_editing_started(
        self,
        _renderer: Gtk.CellRendererText,
        editable: Gtk.CellEditable,
        path_str: str,
        col_idx: int,
    ) -> None:
        """Handle Tab / Shift+Tab navigation during inline cell editing."""
        if not isinstance(editable, Gtk.Widget):
            return
        editable.grab_focus()
        editable.connect(
            "key-press-event", self._on_cell_entry_key_press, path_str, col_idx
        )

    def _on_cell_entry_key_press(
        self,
        editable: Gtk.Widget,
        event: Gdk.EventKey,
        path_str: str,
        col_idx: int,
    ) -> bool:
        """Commit and move to next/previous editable column on Tab / Shift+Tab."""
        if event.keyval not in (Gdk.KEY_Tab, Gdk.KEY_ISO_Left_Tab):
            return False

        row_idx = int(path_str)
        treeiter = self.devices_store.get_iter(Gtk.TreePath.new_from_string(path_str))
        editable_cols = [
            c
            for c in self._editable_column_order()
            if self._is_cell_editable(self.devices_store, treeiter, c)
        ]
        if col_idx not in editable_cols:
            return False

        pos = editable_cols.index(col_idx)
        step = -1 if event.keyval == Gdk.KEY_ISO_Left_Tab else 1
        next_pos = (pos + step) % len(editable_cols)
        next_col = editable_cols[next_pos]

        if isinstance(editable, Gtk.Entry):
            editable.activate()
        GLib.idle_add(self._start_editing_cell, row_idx, next_col)
        return True

    def _on_treeview_key_press(
        self, _treeview: Gtk.TreeView, event: Gdk.EventKey
    ) -> bool:
        """Handle F2 (edit cell) and Delete (unpatch selected) in TreeView."""
        if event.keyval == Gdk.KEY_F2:
            path, focus_col = self.devices_treeview.get_cursor()
            if path is None:
                return False
            treeiter = self.devices_store.get_iter(path)
            col_idx = next(
                (idx for idx, c in self.tree_columns.items() if c == focus_col),
                COL_NAME,
            )
            if col_idx == COL_CURVE and self.curve_column is not None:
                return self._open_curve_popover_at_cell(
                    self.devices_treeview, path, self.curve_column
                )
            if col_idx == COL_GEL and self.gel_column is not None:
                return self._open_gel_popover_at_cell(
                    self.devices_treeview, path, self.gel_column
                )
            if col_idx == COL_PT_OPTS and self.pt_opts_column is not None:
                return self._open_pan_tilt_popover_at_cell(
                    self.devices_treeview, path, self.pt_opts_column
                )
            if col_idx == COL_MODE and self.mode_column is not None:
                return self._open_mode_popover_at_cell(
                    self.devices_treeview, path, self.mode_column
                )
            if col_idx == COL_TYPE and self.type_column is not None:
                return self._open_fixture_popover_at_cell(
                    self.devices_treeview, path, self.type_column
                )
            if not self._is_cell_editable(self.devices_store, treeiter, col_idx):
                if self._is_cell_editable(self.devices_store, treeiter, COL_NAME):
                    col_idx = COL_NAME
                elif self._is_cell_editable(self.devices_store, treeiter, COL_ADDRESS):
                    col_idx = COL_ADDRESS
                elif self._is_cell_editable(self.devices_store, treeiter, COL_ID):
                    col_idx = COL_ID
                else:
                    return False
            target_col = self.tree_columns.get(col_idx)
            if target_col is not None:
                self.devices_treeview.set_cursor(path, target_col, True)
                return True
            return False

        if event.keyval in (Gdk.KEY_Delete, Gdk.KEY_KP_Delete):
            ids = self.get_selected_device_ids()
            if ids:
                self._remove_device_ids(ids)
                return True
        return False

    def _confirm_collision(self, message: str) -> bool:
        """Prompt confirmation to overwrite colliding DMX addresses."""
        dialog = Gtk.MessageDialog(
            transient_for=self.window,
            modal=True,
            destroy_with_parent=True,
            message_type=Gtk.MessageType.WARNING,
            buttons=Gtk.ButtonsType.OK_CANCEL,
            text=message,
        )
        dialog.set_title(_("Address Collision"))
        response = dialog.run()
        dialog.destroy()
        return response == Gtk.ResponseType.OK

    def _apply_move_address(self, device_id: int, universe: int, address: int) -> None:
        """Execute patch.move_device_address with collision confirmation."""
        try:
            self.app.core.action_registry.execute(
                "patch.move_device_address", device_id, universe, address, force=False
            )
            self.refresh()
        except PatchCollisionError as err:
            if self._confirm_collision(
                f"{err}\n\n{_('Overwrite colliding DMX address(es)?')}"
            ):
                self.app.core.action_registry.execute(
                    "patch.move_device_address",
                    device_id,
                    universe,
                    address,
                    force=True,
                )
                self.refresh()
        except ValueError:
            pass

    def _apply_exchange_fixture(
        self,
        device_id: int,
        fixture_key: str,
        mode_name: Optional[str],
    ) -> None:
        """Execute patch.exchange_fixture with collision confirmation and warnings."""
        try:
            self.exchange_device_fixture(
                device_id=device_id,
                new_fixture_key=fixture_key,
                new_mode_name=mode_name,
                force=False,
            )
        except PatchCollisionError as err:
            if not self._confirm_collision(
                f"{err}\n\n{_('Overwrite colliding DMX address(es)?')}"
            ):
                return
            self.exchange_device_fixture(
                device_id=device_id,
                new_fixture_key=fixture_key,
                new_mode_name=mode_name,
                force=True,
            )
        except Exception:  # pylint: disable=broad-exception-caught
            return

        warnings = getattr(self.patch, "last_exchange_warnings", [])
        if warnings:
            self._show_clamping_warning_dialog(warnings)

    def _patch_vacant_dimmer(self, device_id: int, universe: int, address: int) -> None:
        """Patch an 8-bit Dimmer on the fly from a vacant row."""
        if device_id < 1 or device_id > MAX_CHANNELS:
            return
        if address < 1 or address > 512:
            return
        if self.patch.universes and universe not in self.patch.universes:
            return
        dim_def = create_dimmer_definition(fine=False)
        try:
            self.app.core.action_registry.execute(
                "patch.device",
                device_id,
                dim_def,
                universe,
                address,
                force=False,
            )
            self.refresh()
        except PatchCollisionError as err:
            if self._confirm_collision(
                f"{err}\n\n{_('Overwrite colliding DMX address(es)?')}"
            ):
                self.app.core.action_registry.execute(
                    "patch.device",
                    device_id,
                    dim_def,
                    universe,
                    address,
                    force=True,
                )
                self.refresh()

    @staticmethod
    def _parse_universe_address(
        text: str, default_universe: int
    ) -> Optional[tuple[int, int]]:
        """Parse '101' or '2/101' or '2.101' into (universe, address)."""
        cleaned = text.strip()
        if not cleaned:
            return None
        match = re.match(r"^(\d+)\s*[/.]\s*(\d+)$", cleaned)
        if match:
            return int(match.group(1)), int(match.group(2))
        if cleaned.isdigit():
            return default_universe, int(cleaned)
        return None

    def _apply_move_part_address(
        self, device_id: int, part_num: int, universe: int | None, address: int | None
    ) -> None:
        """Move a PatchPart (>= 2) DMX address (or switch to Two-fer if None/0)."""
        try:
            self.app.core.action_registry.execute(
                "patch.update_part",
                device_id,
                part_num,
                {"universe": universe, "address": address},
            )
        except PatchCollisionError as exc:
            dlg = Gtk.MessageDialog(
                transient_for=self.window,
                modal=True,
                message_type=Gtk.MessageType.WARNING,
                buttons=Gtk.ButtonsType.OK,
                text=_("Patch Collision"),
            )
            dlg.format_secondary_text(str(exc))
            dlg.run()
            dlg.destroy()

    def _on_label_edited(
        self, _renderer: Gtk.CellRendererText, path_str: str, new_text: str
    ) -> None:
        """Handle inline label editing with incremental multi-selection naming."""
        treeiter = self.devices_store.get_iter(Gtk.TreePath.new_from_string(path_str))
        if not bool(self.devices_store.get_value(treeiter, COL_IS_PATCHED)):
            return
        device_id = int(self.devices_store.get_value(treeiter, COL_RAW_ID))
        part_num = int(self.devices_store.get_value(treeiter, COL_PART_NUM))
        cleaned = new_text.strip()
        if not cleaned:
            return

        targets = self._resolve_row_targets(device_id, part_num)
        num_match = re.match(r"^(.*?)(\d+)$", cleaned) if len(targets) > 1 else None
        with self.app.core.history.batch(_("Rename fixtures")):
            for idx, (dev_id, pnum) in enumerate(targets):
                if num_match:
                    prefix, digits = num_match.group(1), num_match.group(2)
                    label = f"{prefix}{int(digits) + idx:0{len(digits)}d}"
                else:
                    label = cleaned
                if pnum >= 2:
                    self.app.core.action_registry.execute(
                        "patch.update_part", dev_id, pnum, {"label": label}
                    )
                else:
                    self.app.core.action_registry.execute(
                        "patch.set_device_label", dev_id, label
                    )
        self.refresh()

    def _on_notes_edited(
        self, _renderer: Gtk.CellRendererText, path_str: str, new_text: str
    ) -> None:
        """Handle inline notes editing for single or multi-selected devices/parts."""
        treeiter = self.devices_store.get_iter(Gtk.TreePath.new_from_string(path_str))
        if not bool(self.devices_store.get_value(treeiter, COL_IS_PATCHED)):
            return
        device_id = int(self.devices_store.get_value(treeiter, COL_RAW_ID))
        part_num = int(self.devices_store.get_value(treeiter, COL_PART_NUM))
        cleaned = new_text.strip()
        targets = self._resolve_row_targets(device_id, part_num)
        with self.app.core.history.batch(_("Edit fixture notes")):
            for dev_id, pnum in targets:
                if pnum >= 2:
                    self.app.core.action_registry.execute(
                        "patch.update_part", dev_id, pnum, {"notes": cleaned}
                    )
                else:
                    self.app.core.action_registry.execute(
                        "patch.set_device_notes", dev_id, cleaned
                    )
        self.refresh()

    def _on_universe_edited(
        self, _renderer: Gtk.CellRendererText, path_str: str, new_text: str
    ) -> None:
        """Handle inline universe editing (single or multi-selection)."""
        treeiter = self.devices_store.get_iter(Gtk.TreePath.new_from_string(path_str))
        if not bool(self.devices_store.get_value(treeiter, COL_IS_PATCHED)):
            return
        cleaned = new_text.strip()
        if not cleaned.isdigit():
            return
        new_univ = int(cleaned)
        device_id = int(self.devices_store.get_value(treeiter, COL_RAW_ID))
        part_num = int(self.devices_store.get_value(treeiter, COL_PART_NUM))
        targets = self._resolve_row_targets(device_id, part_num)
        with self.app.core.history.batch(_("Move fixtures universe")):
            for tid, pnum in targets:
                dev = self.patch.get_device(tid)
                if pnum >= 2 and dev is not None:
                    part = dev.get_part(pnum)
                    addr = (
                        int(part.address)
                        if part is not None and part.address
                        else (dev.address if dev.address > 0 else 1)
                    )
                    self._apply_move_part_address(tid, pnum, new_univ, addr)
                else:
                    addr = (
                        int(dev.address)
                        if dev is not None and dev.address > 0
                        else int(self.devices_store.get_value(treeiter, COL_RAW_ADDR))
                    )
                    self._apply_move_address(tid, new_univ, addr)
        self.refresh()

    def _on_address_edited(
        self, _renderer: Gtk.CellRendererText, path_str: str, new_text: str
    ) -> None:
        """Handle inline address editing (single, multi-select, part, or vacant)."""
        treeiter = self.devices_store.get_iter(Gtk.TreePath.new_from_string(path_str))
        is_patched = bool(self.devices_store.get_value(treeiter, COL_IS_PATCHED))
        raw_id = int(self.devices_store.get_value(treeiter, COL_RAW_ID))
        part_num = int(self.devices_store.get_value(treeiter, COL_PART_NUM))
        raw_univ = int(self.devices_store.get_value(treeiter, COL_RAW_UNIV))
        default_univ = (
            raw_univ
            if raw_univ > 0
            else (self.patch.universes[0] if self.patch.universes else 1)
        )

        if is_patched and new_text.strip() in ("", "-", "0"):
            targets = self._resolve_row_targets(raw_id, part_num)
            with self.app.core.history.batch(_("Clear DMX addresses")):
                for tid, pnum in targets:
                    if pnum >= 2:
                        self._apply_move_part_address(tid, pnum, None, None)
                    else:
                        self._apply_move_address(tid, 0, 0)
            self.refresh()
            return

        parsed = self._parse_universe_address(new_text, default_univ)
        if parsed is None:
            return
        univ, addr = parsed
        if is_patched:
            targets = self._resolve_row_targets(raw_id, part_num)
            if len(targets) > 1:
                footprints: list[int] = []
                for tid, _pnum in targets:
                    dev = self.patch.get_device(tid)
                    fp = len(dev.channels) if dev is not None and dev.channels else 1
                    footprints.append(fp)
                seq_addrs = compute_sequential_dmx_addresses(footprints, univ, addr)
                with self.app.core.history.batch(_("Repatch DMX addresses")):
                    for (tid, pnum), (t_univ, t_addr) in zip(
                        targets, seq_addrs, strict=True
                    ):
                        if pnum >= 2:
                            self._apply_move_part_address(tid, pnum, t_univ, t_addr)
                        else:
                            self._apply_move_address(tid, t_univ, t_addr)
            elif part_num >= 2:
                self._apply_move_part_address(raw_id, part_num, univ, addr)
            else:
                self._apply_move_address(raw_id, univ, addr)
            self.refresh()
        elif raw_id > 0:
            self._patch_vacant_dimmer(raw_id, univ, addr)

    def _on_channel_edited(
        self, _renderer: Gtk.CellRendererText, path_str: str, new_text: str
    ) -> None:
        """Handle inline channel ID editing on vacant physical address rows."""
        treeiter = self.devices_store.get_iter(Gtk.TreePath.new_from_string(path_str))
        if bool(self.devices_store.get_value(treeiter, COL_IS_PATCHED)):
            return
        cleaned = new_text.strip()
        if not cleaned.isdigit():
            return
        device_id = int(cleaned)
        univ = int(self.devices_store.get_value(treeiter, COL_RAW_UNIV))
        addr = int(self.devices_store.get_value(treeiter, COL_RAW_ADDR))
        self._patch_vacant_dimmer(device_id, univ, addr)

    def _reorder_columns_for_mode(self, mode: str) -> None:
        """Reorder TreeView columns visually according to sort mode."""
        col_order = _PHYSICAL_COL_ORDER if mode == "physical" else _LOGICAL_COL_ORDER
        prev_col: Optional[Gtk.TreeViewColumn] = None
        for col_idx in col_order:
            col = self.tree_columns.get(col_idx)
            if col is not None:
                self.devices_treeview.move_column_after(col, prev_col)
                prev_col = col

    def set_sort_mode(self, mode: str) -> None:
        """Set device table sort mode ('logical' or 'physical')."""
        if mode not in ("logical", "physical"):
            raise ValueError(f"Unsupported sort mode: {mode}")
        self.sort_mode = mode
        is_phys = mode == "physical"
        if self.sort_toggle_btn.get_active() != is_phys:
            self.sort_toggle_btn.set_active(is_phys)
        self.sort_toggle_btn.set_label(
            "Sort by Addresses" if is_phys else "Sort by Channels"
        )
        self._reorder_columns_for_mode(mode)
        self.populate_devices_store(restore_index=0)

    def toggle_sort_mode(self) -> str:
        """Toggle between logical and physical sort modes and return the new mode."""
        new_mode = "physical" if self.sort_mode == "logical" else "logical"
        self.set_sort_mode(new_mode)
        return new_mode

    def set_scope_mode(self, mode: str) -> None:
        """Set device table scope mode ('patched' or 'all')."""
        if mode not in ("patched", "all"):
            raise ValueError(f"Unsupported scope mode: {mode}")
        self.scope_mode = mode
        is_all = mode == "all"
        if self.scope_toggle_btn.get_active() != is_all:
            self.scope_toggle_btn.set_active(is_all)
        self.scope_toggle_btn.set_label("Show All" if is_all else "Patched only")
        self.populate_devices_store(restore_index=0)

    def toggle_scope_mode(self) -> str:
        """Toggle between patched and all scope modes and return the new mode."""
        new_mode = "all" if self.scope_mode == "patched" else "patched"
        self.set_scope_mode(new_mode)
        return new_mode

    def _on_scope_toggled(self, button: Gtk.ToggleButton) -> None:
        mode = "all" if button.get_active() else "patched"
        if self.scope_mode != mode:
            self.set_scope_mode(mode)

    def _on_selection_changed(self, selection: Gtk.TreeSelection) -> None:
        """Update button sensitivity depending on whether selection is patched."""
        model, paths = selection.get_selected_rows()
        if model is None or not paths:
            self.remove_device_btn.set_sensitive(True)
            self.add_part_btn.set_sensitive(False)
            self.exchange_btn.set_sensitive(True)
            return
        patched_count = sum(
            1 for p in paths if bool(model.get_value(model.get_iter(p), COL_IS_PATCHED))
        )
        self.remove_device_btn.set_sensitive(patched_count > 0)
        self.add_part_btn.set_sensitive(patched_count >= 1)
        self.exchange_btn.set_sensitive(patched_count >= 1)

    def get_selected_row_targets(self) -> list[tuple[int, int]]:
        """Return ``[(device_id, part_num), ...]`` for selected patched rows."""
        selection = self.devices_treeview.get_selection()
        model, paths = selection.get_selected_rows()
        if model is None or not paths:
            return []
        rows: list[tuple[int, int]] = []
        for path in paths:
            treeiter = model.get_iter(path)
            if bool(model.get_value(treeiter, COL_IS_PATCHED)):
                rows.append(
                    (
                        int(model.get_value(treeiter, COL_RAW_ID)),
                        int(model.get_value(treeiter, COL_PART_NUM)),
                    )
                )
        return rows

    def get_selected_parts(self) -> list[tuple[int, int]]:
        """Return ``(device_id, part_number)`` pairs for selected Part rows."""
        selection = self.devices_treeview.get_selection()
        model, paths = selection.get_selected_rows()
        if model is None or not paths:
            return []
        parts: list[tuple[int, int]] = []
        for path in paths:
            treeiter = model.get_iter(path)
            pnum = int(model.get_value(treeiter, COL_PART_NUM))
            if pnum >= 2 and bool(model.get_value(treeiter, COL_IS_PATCHED)):
                parts.append((int(model.get_value(treeiter, COL_RAW_ID)), pnum))
        return parts

    def get_selected_device_ids(self) -> list[int]:
        """Return list of currently selected patched device IDs in the TreeView."""
        selection = self.devices_treeview.get_selection()
        model, paths = selection.get_selected_rows()
        if model is None or not paths:
            return []
        ids: list[int] = []
        for path in paths:
            treeiter = model.get_iter(path)
            if bool(model.get_value(treeiter, COL_IS_PATCHED)):
                ids.append(int(model.get_value(treeiter, COL_RAW_ID)))
        return ids

    def get_selected_device_id(self) -> Optional[int]:
        """Return currently selected device_id in the devices TreeView, or None."""
        ids = self.get_selected_device_ids()
        return ids[0] if ids else None

    # -------------------------------------------------------------------------
    # Device Patch Operations (Programmatic & Interactive)
    # -------------------------------------------------------------------------

    def add_patched_device(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        device_id: int,
        fixture_key: str,
        universe: int,
        address: int,
        mode_name: Optional[str] = None,
        label: str = "",
        curve_id: int = 0,
        force: bool = False,
    ) -> LightingDevice:
        """Patch a new LightingDevice from the fixture library and refresh display."""
        fdef = self.fixture_library.get_by_key(fixture_key)
        if fdef is None:
            raise KeyError(f"Fixture profile '{fixture_key}' not found in library")

        self.app.core.action_registry.execute(
            "patch.device",
            device_id,
            fdef,
            universe,
            address,
            mode_name,
            label,
            force=force,
        )
        if curve_id > 0:
            self.app.core.action_registry.execute(
                "patch.set_device_curve", device_id, curve_id
            )
        dev = self.patch.get_device(device_id)
        if dev is None:
            raise RuntimeError(f"Device {device_id} could not be patched")
        self.refresh()
        return dev

    def remove_patched_device(self, device_id: int) -> bool:
        """Unpatch a device by ID and refresh the table."""
        existed = self.patch.get_device(device_id) is not None
        if existed:
            self.app.core.action_registry.execute("patch.unpatch_device", device_id)
            self.refresh()
            return True
        self.refresh()
        return False

    def exchange_device_fixture(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        device_id: int,
        new_fixture_key: str,
        new_mode_name: Optional[str] = None,
        universe: Optional[int] = None,
        address: Optional[int] = None,
        force: bool = False,
    ) -> LightingDevice:
        """Replace the fixture definition for an existing device (Fixture Exchange)."""
        self.app.core.action_registry.execute(
            "patch.exchange_fixture",
            device_id,
            new_fixture_key,
            new_mode_name=new_mode_name,
            universe=universe,
            address=address,
            force=force,
        )
        dev = self.patch.get_device(device_id)
        if dev is None:
            raise RuntimeError(f"Device {device_id} not found after fixture exchange")
        self.refresh()
        return dev

    # -------------------------------------------------------------------------
    # Toolbar Callbacks
    # -------------------------------------------------------------------------

    def _on_sort_toggled(self, button: Gtk.ToggleButton) -> None:
        mode = "physical" if button.get_active() else "logical"
        if self.sort_mode != mode:
            self.set_sort_mode(mode)

    def _get_first_unpatched_channel_id(self) -> int:
        """Find the lowest available channel ID <= MAX_CHANNELS, or 1."""
        next_id = 1
        while next_id <= MAX_CHANNELS and self.patch.is_patched(next_id):
            next_id += 1
        return 1 if next_id > MAX_CHANNELS else next_id

    def _get_add_device_defaults(
        self,
    ) -> tuple[int, Optional[int], Optional[int]]:
        """Determine default device_id, universe and address from selection."""
        selection = self.devices_treeview.get_selection()
        model, paths = selection.get_selected_rows()
        if model is None or not paths:
            return self._get_first_unpatched_channel_id(), None, None
        treeiter = model.get_iter(paths[0])

        raw_id = int(model.get_value(treeiter, COL_RAW_ID))
        raw_univ = int(model.get_value(treeiter, COL_RAW_UNIV))
        raw_addr = int(model.get_value(treeiter, COL_RAW_ADDR))
        is_patched = bool(model.get_value(treeiter, COL_IS_PATCHED))

        default_univ = raw_univ if raw_univ > 0 else None
        default_addr = raw_addr if raw_addr > 0 else None

        if self.sort_mode == "physical":
            if is_patched and raw_id > 0:
                next_id = raw_id
            else:
                next_id = self._get_first_unpatched_channel_id()
        else:
            if not is_patched and raw_id > 0:
                next_id = raw_id
            else:
                next_id = self._get_first_unpatched_channel_id()

        return next_id, default_univ, default_addr

    def _on_add_device_clicked(self, _button: Gtk.Button) -> None:
        next_id, default_univ, default_addr = self._get_add_device_defaults()
        dialog = AddDeviceDialog(
            parent=self.window,
            patch=self.patch,
            library=self.fixture_library,
            default_device_id=next_id,
            default_universe=default_univ,
            default_address=default_addr,
        )
        response = dialog.run()
        if response == Gtk.ResponseType.OK:
            vals = dialog.get_values()
            try:
                qty = int(vals.get("quantity", 1))
                if qty > 1:
                    fdef = self.fixture_library.get_by_key(vals["fixture_key"])
                    if fdef is not None:
                        self.app.core.action_registry.execute(
                            "patch.devices_batch",
                            start_device_id=vals["device_id"],
                            quantity=qty,
                            fixture_def=fdef,
                            universe=vals["universe"],
                            address=vals["address"],
                            offset=vals["offset"],
                            mode_name=vals["mode_name"],
                            label=vals["label"],
                            curve_id=vals["curve_id"],
                            force=vals["force"],
                        )
                        self.refresh()
                else:
                    self.add_patched_device(
                        device_id=vals["device_id"],
                        fixture_key=vals["fixture_key"],
                        universe=vals["universe"],
                        address=vals["address"],
                        mode_name=vals["mode_name"],
                        label=vals["label"],
                        curve_id=vals["curve_id"],
                        force=vals["force"],
                    )
            except Exception:  # pylint: disable=broad-exception-caught
                pass
        dialog.destroy()

    def _remove_device_ids(self, ids: list[int]) -> None:
        """Unpatch one or multiple selected devices."""
        if len(ids) == 1:
            self.remove_patched_device(ids[0])
        elif len(ids) > 1:
            self.app.core.action_registry.execute("patch.unpatch_batch", device_ids=ids)
            self.refresh()

    def add_part_two_fer(self, device_id: int) -> object:
        """Add a Two-fer PatchPart (same DMX address as Part 1) to *device_id*."""
        part = self.app.core.action_registry.execute("patch.add_part", device_id)
        self.refresh()
        return part

    def add_part_multi_dimmer(
        self,
        device_id: int,
        universe: int | None = None,
        address: int | None = None,
    ) -> object:
        """Add a Multi-Dimmer / Multi-Patch PatchPart to *device_id*."""
        dev = self.patch.get_device(device_id)
        if dev is None:
            return None
        if universe is None or address is None:
            footprint = max(1, dev.channel_count())
            start_u = dev.universe if dev.universe > 0 else 1
            start_a = (dev.address + footprint) if dev.address > 0 else 1
            found_u, found_a = start_u, start_a
            for u in self.patch.universes:
                if u < start_u:
                    continue
                first_a = start_a if u == start_u else 1
                for a in range(first_a, 513 - footprint + 1):
                    if all(
                        self.patch.is_address_free(u, a + off)
                        for off in range(footprint)
                    ):
                        found_u, found_a = u, a
                        break
                else:
                    continue
                break
            universe, address = found_u, found_a
        part = self.app.core.action_registry.execute(
            "patch.add_part", device_id, universe, address
        )
        self.refresh()
        return part

    def _on_add_part_clicked(self, button: Gtk.Button) -> None:
        ids = self.get_selected_device_ids()
        if not ids:
            return
        dev_id = ids[0]
        popover = Gtk.Popover.new(button)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        box.set_margin_top(6)
        box.set_margin_bottom(6)
        box.set_margin_start(6)
        box.set_margin_end(6)

        btn_twofer = Gtk.Button(label=_("Two-fer (same DMX address)"))
        btn_twofer.connect(
            "clicked",
            lambda _b: (popover.popdown(), self.add_part_two_fer(dev_id)),
        )
        box.pack_start(btn_twofer, False, False, 0)

        btn_multi = Gtk.Button(label=_("Multi-Dimmer (next free DMX address)"))
        btn_multi.connect(
            "clicked",
            lambda _b: (popover.popdown(), self.add_part_multi_dimmer(dev_id)),
        )
        box.pack_start(btn_multi, False, False, 0)

        popover.add(box)
        box.show_all()
        popover.popup()

    def _on_remove_device_clicked(self, _button: Gtk.Button) -> None:
        selected_parts = self.get_selected_parts()
        if selected_parts:
            with self.app.core.history.batch(_("Remove Patch Parts")):
                for dev_id, pnum in sorted(selected_parts, reverse=True):
                    self.app.core.action_registry.execute(
                        "patch.remove_part", dev_id, pnum
                    )
            self.refresh()
            return
        ids = self.get_selected_device_ids()
        if ids:
            self._remove_device_ids(ids)

    def _on_exchange_clicked(self, _button: Gtk.Button) -> None:
        ids = self.get_selected_device_ids()
        if not ids:
            return
        first_id = ids[0]
        first_dev = self.patch.get_device(first_id)
        orig_univ = first_dev.universe if first_dev is not None else 1
        orig_addr = first_dev.address if first_dev is not None else 1
        dialog = FixtureExchangeDialog(
            parent=self.window,
            patch=self.patch,
            library=self.fixture_library,
            device_id=first_id,
        )
        if len(ids) > 1:
            dialog.set_title(_("Exchange {count} Fixtures").format(count=len(ids)))
        response = dialog.run()
        if response == Gtk.ResponseType.OK:
            vals = dialog.get_values()
            all_warnings: list[Any] = []
            try:
                if len(ids) == 1:
                    self.exchange_device_fixture(
                        device_id=vals["device_id"],
                        new_fixture_key=vals["fixture_key"],
                        new_mode_name=vals["mode_name"],
                        universe=vals["universe"],
                        address=vals["address"],
                        force=vals["force"],
                    )
                    all_warnings.extend(
                        getattr(self.patch, "last_exchange_warnings", [])
                    )
                else:
                    addr_changed = (
                        vals["universe"] != orig_univ or vals["address"] != orig_addr
                    )
                    fdef = self.fixture_library.get_by_key(vals["fixture_key"])
                    mode_fp = 1
                    if fdef is not None:
                        mname = vals["mode_name"] or getattr(fdef, "default_mode", "")
                        mode_obj = getattr(fdef, "modes", {}).get(mname)
                        if mode_obj is not None:
                            mode_fp = max(1, int(getattr(mode_obj, "footprint", 1)))
                    seq_addrs = (
                        compute_sequential_dmx_addresses(
                            [mode_fp] * len(ids),
                            int(vals["universe"]),
                            int(vals["address"]),
                        )
                        if addr_changed
                        else None
                    )
                    with self.app.core.history.batch(_("Exchange fixtures")):
                        for idx, tid in enumerate(ids):
                            t_univ = seq_addrs[idx][0] if seq_addrs else None
                            t_addr = seq_addrs[idx][1] if seq_addrs else None
                            self.exchange_device_fixture(
                                device_id=tid,
                                new_fixture_key=vals["fixture_key"],
                                new_mode_name=vals["mode_name"],
                                universe=t_univ,
                                address=t_addr,
                                force=vals["force"],
                            )
                            all_warnings.extend(
                                getattr(self.patch, "last_exchange_warnings", [])
                            )
                if all_warnings:
                    self._show_clamping_warning_dialog(all_warnings)
            except Exception:  # pylint: disable=broad-exception-caught
                pass
        dialog.destroy()

    def _show_clamping_warning_dialog(self, warnings: list[Any]) -> None:
        """Display an informational dialog summarizing clamped cue parameters."""
        count = len(warnings)
        preview_lines = [w.format_message() for w in warnings[:6]]
        if count > 6:
            preview_lines.append(
                _("... and {count} more parameter(s)").format(count=count - 6)
            )
        body = "\n".join(preview_lines)

        msg_dialog = Gtk.MessageDialog(
            transient_for=self.window,
            message_type=Gtk.MessageType.WARNING,
            buttons=Gtk.ButtonsType.OK,
            text=_("Warning: {count} value(s) exceed mechanical range").format(
                count=count
            ),
        )
        msg_dialog.format_secondary_text(body)
        msg_dialog.run()
        msg_dialog.destroy()

    def _on_patch_1on1_clicked(self, _button: Gtk.Button) -> None:
        """Prompt confirmation and execute 1:1 patch."""
        dialog = Gtk.MessageDialog(
            transient_for=self.window,
            modal=True,
            destroy_with_parent=True,
            message_type=Gtk.MessageType.WARNING,
            buttons=Gtk.ButtonsType.OK_CANCEL,
            text="Do you really want to reset and set patch to 1:1?\n"
            "All current devices and custom patch settings will be replaced.",
        )
        dialog.set_title("Patch 1:1 confirmation")
        response = dialog.run()
        dialog.destroy()
        if response == Gtk.ResponseType.OK:
            self.app.core.action_registry.execute("patch.set_1on1")
            self.refresh()

    def _on_unpatch_all_clicked(self, _button: Gtk.Button) -> None:
        """Prompt confirmation and clear all patch allocations."""
        dialog = Gtk.MessageDialog(
            transient_for=self.window,
            modal=True,
            destroy_with_parent=True,
            message_type=Gtk.MessageType.WARNING,
            buttons=Gtk.ButtonsType.OK_CANCEL,
            text="Do you really want to unpatch all devices and outputs?",
        )
        dialog.set_title("Unpatch all confirmation")
        response = dialog.run()
        dialog.destroy()
        if response == Gtk.ResponseType.OK:
            self.app.core.action_registry.execute("patch.clear")
            self.refresh()

    def refresh(self) -> None:
        """Refresh display."""
        self._needs_idle_refresh = False
        if self.fixture_popover._library is not self.fixture_library:
            self.fixture_popover.set_library(self.fixture_library)
        self.populate_devices_store()

    def on_close_icon(self, _widget: Gtk.Widget) -> None:
        """Close Tab on close clicked."""
        self.tabs.close("patch_channels")

    def _keypress_down(self) -> None:
        """Navigate to the next row in the devices TreeView, or select first row."""
        sel = self.devices_treeview.get_selection()
        path, _col = self.devices_treeview.get_cursor()
        if path is None or sel.count_selected_rows() == 0:
            self.select_row_index(0)
        else:
            curr = path.get_indices()[0]
            if curr + 1 < len(self.devices_store):
                self.select_row_index(curr + 1)
        self.devices_treeview.grab_focus()

    def _keypress_up(self) -> None:
        """Navigate to the previous row in the devices TreeView, or select first row."""
        sel = self.devices_treeview.get_selection()
        path, _col = self.devices_treeview.get_cursor()
        if path is None or sel.count_selected_rows() == 0:
            self.select_row_index(0)
        else:
            curr = path.get_indices()[0]
            if curr - 1 >= 0:
                self.select_row_index(curr - 1)
        self.devices_treeview.grab_focus()

    def _keypress_page_down(self) -> None:
        """Jump forward by a page of rows (15 rows)."""
        sel = self.devices_treeview.get_selection()
        path, _col = self.devices_treeview.get_cursor()
        curr = (
            path.get_indices()[0]
            if (path is not None and sel.count_selected_rows() > 0)
            else -1
        )
        target = min(len(self.devices_store) - 1, curr + 15)
        self.select_row_index(max(0, target))
        self.devices_treeview.grab_focus()

    def _keypress_page_up(self) -> None:
        """Jump backward by a page of rows (15 rows)."""
        sel = self.devices_treeview.get_selection()
        path, _col = self.devices_treeview.get_cursor()
        curr = (
            path.get_indices()[0]
            if (path is not None and sel.count_selected_rows() > 0)
            else 0
        )
        target = max(0, curr - 15)
        self.select_row_index(target)
        self.devices_treeview.grab_focus()

    def _on_edit_3d_clicked(self, _button: Gtk.Button) -> None:  # pylint: disable=too-many-locals,too-many-branches,too-many-statements
        """Open dialog to edit 3D position, focus point, orientation, and beam."""
        row_targets = self.get_selected_row_targets()
        if not row_targets:
            return
        dev_id, first_part_num = row_targets[0]
        dev = self.patch.devices.get(dev_id)
        if dev is None:
            return
        first_src: Any = (
            dev.get_part(first_part_num) if first_part_num >= 2 else dev
        ) or dev
        is_multi = len(row_targets) > 1
        part_suffix = f" · P{first_part_num}" if first_part_num >= 2 else ""
        title = (
            _("3D & Focus — {count} fixtures").format(count=len(row_targets))
            if is_multi
            else _("3D & Focus — #{id}{part} {label}").format(
                id=dev_id, part=part_suffix, label=first_src.label or dev.label
            )
        )
        dialog = Gtk.Dialog(
            title=title,
            transient_for=self.window,
            modal=True,
            destroy_with_parent=True,
        )
        dialog.add_buttons(
            Gtk.STOCK_CANCEL,
            Gtk.ResponseType.CANCEL,
            Gtk.STOCK_OK,
            Gtk.ResponseType.OK,
        )
        grid = Gtk.Grid(column_spacing=8, row_spacing=6, margin=12)

        def _make_spin(
            val: float, lo: float, hi: float, step: float, digits: int
        ) -> Gtk.SpinButton:
            sb = Gtk.SpinButton.new_with_range(lo, hi, step)
            sb.set_digits(digits)
            sb.set_value(val)
            return sb

        pos_spins = [
            _make_spin(first_src.position[i], -50.0, 50.0, 0.1, 2) for i in range(3)
        ]
        foc_spins = [
            _make_spin(first_src.focus_point[i], -50.0, 50.0, 0.1, 2) for i in range(3)
        ]
        ori_spins = [
            _make_spin(first_src.orientation[i], -360.0, 360.0, 1.0, 1)
            for i in range(3)
        ]
        beam_spin = _make_spin(first_src.beam_angle, 1.0, 180.0, 1.0, 1)

        pos_dirty = [False, False, False]
        foc_dirty = [False, False, False]
        ori_dirty = [False, False, False]
        beam_dirty = False

        for idx in range(3):
            pos_spins[idx].connect(
                "value-changed", lambda _s, i=idx: pos_dirty.__setitem__(i, True)
            )
            foc_spins[idx].connect(
                "value-changed", lambda _s, i=idx: foc_dirty.__setitem__(i, True)
            )
            ori_spins[idx].connect(
                "value-changed", lambda _s, i=idx: ori_dirty.__setitem__(i, True)
            )

        def _mark_beam_dirty(_s: Gtk.SpinButton) -> None:
            nonlocal beam_dirty
            beam_dirty = True

        beam_spin.connect("value-changed", _mark_beam_dirty)

        for col, axis in enumerate(("X (m)", "Y (m)", "Z (m)"), start=1):
            grid.attach(Gtk.Label(label=axis), col, 0, 1, 1)
        grid.attach(Gtk.Label(label=_("Position"), xalign=0.0), 0, 1, 1, 1)
        grid.attach(Gtk.Label(label=_("Focus"), xalign=0.0), 0, 2, 1, 1)
        grid.attach(Gtk.Label(label=_("Orientation (°)"), xalign=0.0), 0, 3, 1, 1)
        for col in range(3):
            grid.attach(pos_spins[col], col + 1, 1, 1, 1)
            grid.attach(foc_spins[col], col + 1, 2, 1, 1)
            grid.attach(ori_spins[col], col + 1, 3, 1, 1)
        grid.attach(Gtk.Label(label=_("Beam Angle (°)"), xalign=0.0), 0, 4, 1, 1)
        grid.attach(beam_spin, 1, 4, 1, 1)

        gel_entry: Optional[Gtk.Entry] = None
        gel_color_btn: Optional[Gtk.ColorButton] = None
        color_picked = False
        gel_cleared = False
        gel_text_dirty = False
        has_dimmer_target = any(
            (d := self.patch.devices.get(tid)) is not None
            and not d.has_color_capability
            for tid, _pnum in row_targets
        )
        if has_dimmer_target:
            gel_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            gel_entry = Gtk.Entry()
            gel_entry.set_placeholder_text(_("L201, R80..."))
            gel_entry.set_text(first_src.gel)

            def _on_gel_entry_changed(_e: Gtk.Entry) -> None:
                nonlocal gel_cleared, gel_text_dirty
                gel_cleared = False
                gel_text_dirty = True

            gel_entry.connect("changed", _on_gel_entry_changed)
            gel_rgba = Gdk.RGBA()
            if not gel_rgba.parse(first_src.effective_gel_color or "#ffffff"):
                gel_rgba.parse("#ffffff")
            gel_color_btn = Gtk.ColorButton.new_with_rgba(gel_rgba)
            clear_gel_btn = Gtk.Button(label=_("Clear"))

            def _on_gel_color_set(_btn: Gtk.ColorButton) -> None:
                nonlocal color_picked, gel_cleared
                color_picked = True
                gel_cleared = False

            def _on_clear_gel(_btn: Gtk.Button) -> None:
                nonlocal color_picked, gel_cleared
                if gel_entry is not None:
                    gel_entry.set_text("")
                if gel_color_btn is not None:
                    white = Gdk.RGBA()
                    white.parse("#ffffff")
                    gel_color_btn.set_rgba(white)
                color_picked = False
                gel_cleared = True

            gel_color_btn.connect("color-set", _on_gel_color_set)
            clear_gel_btn.connect("clicked", _on_clear_gel)
            gel_box.pack_start(gel_entry, True, True, 0)
            gel_box.pack_start(gel_color_btn, False, False, 0)
            gel_box.pack_start(clear_gel_btn, False, False, 0)
            grid.attach(Gtk.Label(label=_("Gel"), xalign=0.0), 0, 5, 1, 1)
            grid.attach(gel_box, 1, 5, 3, 1)

        if is_multi:
            hint = Gtk.Label(
                label=_(
                    "Only modified fields will be applied to all selected fixtures."
                )
            )
            hint.set_xalign(0.0)
            grid.attach(hint, 0, 6, 4, 1)

        dialog.get_content_area().add(grid)
        dialog.show_all()
        resp = dialog.run()
        if resp == Gtk.ResponseType.OK:
            new_pos_vals = [s.get_value() for s in pos_spins]
            new_foc_vals = [s.get_value() for s in foc_spins]
            new_ori_vals = [s.get_value() for s in ori_spins]
            new_beam = beam_spin.get_value()

            with self.app.core.history.batch(_("Edit 3D & Focus")):
                for tid, pnum in row_targets:
                    tdev = self.patch.devices.get(tid)
                    if tdev is None:
                        continue
                    tsrc: Any = tdev.get_part(pnum) if pnum >= 2 else tdev
                    if tsrc is None:
                        continue
                    pos_out = tuple(
                        new_pos_vals[i]
                        if (not is_multi or pos_dirty[i])
                        else tsrc.position[i]
                        for i in range(3)
                    )
                    foc_out = tuple(
                        new_foc_vals[i]
                        if (not is_multi or foc_dirty[i])
                        else tsrc.focus_point[i]
                        for i in range(3)
                    )
                    ori_out = tuple(
                        new_ori_vals[i]
                        if (not is_multi or ori_dirty[i])
                        else tsrc.orientation[i]
                        for i in range(3)
                    )
                    beam_out = (
                        new_beam if (not is_multi or beam_dirty) else tsrc.beam_angle
                    )
                    geom_changed = (
                        not is_multi
                        or any(pos_dirty)
                        or any(foc_dirty)
                        or any(ori_dirty)
                        or beam_dirty
                    )
                    if pnum >= 2:
                        part_upd: dict[str, Any] = {}
                        if geom_changed:
                            part_upd.update(
                                {
                                    "position": pos_out,
                                    "focus_point": foc_out,
                                    "orientation": ori_out,
                                    "beam_angle": beam_out,
                                }
                            )
                        if (
                            gel_entry is not None
                            and gel_color_btn is not None
                            and not tdev.has_color_capability
                        ):
                            new_gel = gel_entry.get_text().strip()
                            if gel_cleared or (
                                not is_multi and not new_gel and not color_picked
                            ):
                                if tsrc.gel or tsrc.gel_color:
                                    part_upd["gel"] = ""
                                    part_upd["gel_color"] = ""
                            elif color_picked:
                                chosen = gel_color_btn.get_rgba()
                                new_color = (
                                    f"#{round(chosen.red * 255):02x}"
                                    f"{round(chosen.green * 255):02x}"
                                    f"{round(chosen.blue * 255):02x}"
                                )
                                if new_gel != tsrc.gel or new_color != tsrc.gel_color:
                                    part_upd["gel"] = new_gel
                                    part_upd["gel_color"] = new_color
                            elif gel_text_dirty and new_gel != tsrc.gel:
                                part_upd["gel"] = new_gel
                                part_upd["gel_color"] = resolve_gel_hex(new_gel)
                        if part_upd:
                            self.app.core.action_registry.execute(
                                "patch.update_part", tid, pnum, part_upd
                            )
                        continue

                    if geom_changed:
                        self.app.core.action_registry.execute(
                            "device.set_3d",
                            tid,
                            position=pos_out,
                            focus_point=foc_out,
                            orientation=ori_out,
                            beam_angle=beam_out,
                        )

                    if (
                        gel_entry is not None
                        and gel_color_btn is not None
                        and not tdev.has_color_capability
                    ):
                        new_gel = gel_entry.get_text().strip()
                        if gel_cleared or (
                            not is_multi and not new_gel and not color_picked
                        ):
                            if tdev.gel or tdev.gel_color:
                                self.app.core.action_registry.execute(
                                    "patch.set_device_gel", tid, "", ""
                                )
                        elif color_picked:
                            chosen = gel_color_btn.get_rgba()
                            new_color = (
                                f"#{round(chosen.red * 255):02x}"
                                f"{round(chosen.green * 255):02x}"
                                f"{round(chosen.blue * 255):02x}"
                            )
                            if new_gel != tdev.gel or new_color != tdev.gel_color:
                                self.app.core.action_registry.execute(
                                    "patch.set_device_gel", tid, new_gel, new_color
                                )
                        elif gel_text_dirty and new_gel != tdev.gel:
                            resolved = resolve_gel_hex(new_gel)
                            self.app.core.action_registry.execute(
                                "patch.set_device_gel", tid, new_gel, resolved
                            )
            self.refresh()
        dialog.destroy()

    def _on_stage_3d_clicked(self, _button: Gtk.Button) -> None:
        """Open dialog to configure 3D stage floor and atmospheric fog."""
        stage = self.lightshow.stage
        dialog = Gtk.Dialog(
            title=_("Stage & Fog Settings"),
            transient_for=self.window,
            modal=True,
            destroy_with_parent=True,
        )
        dialog.add_buttons(
            Gtk.STOCK_CANCEL,
            Gtk.ResponseType.CANCEL,
            Gtk.STOCK_OK,
            Gtk.ResponseType.OK,
        )
        grid = Gtk.Grid(column_spacing=8, row_spacing=8, margin=12)

        enabled_switch = Gtk.Switch(halign=Gtk.Align.START)
        enabled_switch.set_active(bool(getattr(stage, "enabled", True)))

        width_spin = Gtk.SpinButton.new_with_range(1.0, 100.0, 0.5)
        width_spin.set_digits(1)
        width_spin.set_value(stage.width)

        depth_spin = Gtk.SpinButton.new_with_range(1.0, 100.0, 0.5)
        depth_spin.set_digits(1)
        depth_spin.set_value(stage.depth)

        grid_spin = Gtk.SpinButton.new_with_range(0.0, 10.0, 0.25)
        grid_spin.set_digits(2)
        grid_spin.set_value(stage.grid_spacing)

        rgba = Gdk.RGBA()
        if not rgba.parse(stage.color):
            rgba.parse("#222226")
        color_btn = Gtk.ColorButton.new_with_rgba(rgba)

        fog_scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0.0, 1.0, 0.01)
        fog_scale.set_value(stage.fog_density)
        fog_scale.set_hexpand(True)

        floor_widgets: tuple[Gtk.Widget, ...] = (
            width_spin,
            depth_spin,
            grid_spin,
            color_btn,
        )

        def _sync_floor_sensitivity(*_args: object) -> None:
            active = enabled_switch.get_active()
            for w in floor_widgets:
                w.set_sensitive(active)

        enabled_switch.connect("notify::active", _sync_floor_sensitivity)
        _sync_floor_sensitivity()

        rows: list[tuple[str, Gtk.Widget]] = [
            (_("Show Stage"), enabled_switch),
            (_("Width (m)"), width_spin),
            (_("Depth (m)"), depth_spin),
            (_("Grid Spacing (m)"), grid_spin),
            (_("Floor Color"), color_btn),
            (_("Fog Density"), fog_scale),
        ]
        for idx, (lbl, widget) in enumerate(rows):
            grid.attach(Gtk.Label(label=lbl, xalign=0.0), 0, idx, 1, 1)
            grid.attach(widget, 1, idx, 1, 1)

        syncing = False
        closed = False

        def _apply_external_stage(payload: dict[str, Any]) -> bool:
            nonlocal syncing
            if closed:
                return False
            syncing = True
            try:
                if "enabled" in payload:
                    enabled_switch.set_active(bool(payload["enabled"]))
                if "width" in payload:
                    width_spin.set_value(float(payload["width"]))
                if "depth" in payload:
                    depth_spin.set_value(float(payload["depth"]))
                if "grid_spacing" in payload:
                    grid_spin.set_value(float(payload["grid_spacing"]))
                if "color" in payload:
                    ext_rgba = Gdk.RGBA()
                    if ext_rgba.parse(str(payload["color"])):
                        color_btn.set_rgba(ext_rgba)
                if "fog_density" in payload:
                    fog_scale.set_value(float(payload["fog_density"]))
            finally:
                syncing = False
            return False

        def _on_stage_changed(payload: dict[str, Any]) -> None:
            if not syncing and not closed and isinstance(payload, dict):
                GLib.idle_add(_apply_external_stage, dict(payload))

        self.app.core.subscribe("stage.changed", _on_stage_changed)
        stage_update_kwargs: dict[str, Any] | None = None
        try:
            dialog.get_content_area().add(grid)
            dialog.show_all()
            resp = dialog.run()
            if resp == Gtk.ResponseType.OK:
                chosen = color_btn.get_rgba()
                hex_color = (
                    f"#{round(chosen.red * 255):02x}"
                    f"{round(chosen.green * 255):02x}"
                    f"{round(chosen.blue * 255):02x}"
                )
                stage_update_kwargs = {
                    "enabled": enabled_switch.get_active(),
                    "width": width_spin.get_value(),
                    "depth": depth_spin.get_value(),
                    "grid_spacing": grid_spin.get_value(),
                    "color": hex_color,
                    "fog_density": fog_scale.get_value(),
                }
        finally:
            closed = True
            self.app.core.unsubscribe("stage.changed", _on_stage_changed)
            dialog.destroy()

        if stage_update_kwargs is not None:
            self.app.core.action_registry.execute("stage.update", **stage_update_kwargs)
