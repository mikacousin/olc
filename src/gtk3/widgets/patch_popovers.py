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
"""Popovers for quick inline selection of fixture modes and profiles in Patch."""

from __future__ import annotations

import typing
from gettext import gettext as _
from typing import Callable

from gi.repository import Gdk, Gtk

from olc.devices.color_pick.gels import (
    GEL_MANUFACTURERS,
    append_gel_code,
    filter_gels,
    remove_gel_at,
    resolve_gel_stack,
    split_gel_tokens,
)

if typing.TYPE_CHECKING:
    from olc.devices.device import LightingDevice
    from olc.devices.fixture import FixtureDefinition, FixtureLibrary


def _make_search_entry(placeholder: str) -> Gtk.Entry:
    """Create a search Gtk.Entry with static find/clear icons.

    Avoids the GTK 3.24 ``GtkSearchEntry`` bug where dynamically showing the
    secondary clear icon inside a ``Gtk.Popover`` draws an unallocated
    ``node image`` gadget with negative dimensions.
    """
    entry = Gtk.Entry()
    entry.set_width_chars(12)
    entry.set_placeholder_text(placeholder)
    entry.set_icon_from_icon_name(Gtk.EntryIconPosition.PRIMARY, "edit-find-symbolic")
    entry.set_icon_activatable(Gtk.EntryIconPosition.PRIMARY, False)
    entry.set_icon_from_icon_name(
        Gtk.EntryIconPosition.SECONDARY, "edit-clear-symbolic"
    )
    entry.set_icon_sensitive(Gtk.EntryIconPosition.SECONDARY, False)
    entry.set_icon_tooltip_text(Gtk.EntryIconPosition.SECONDARY, _("Clear search"))

    def _on_changed(e: Gtk.Entry) -> None:
        e.set_icon_sensitive(Gtk.EntryIconPosition.SECONDARY, bool(e.get_text()))

    def _on_icon_press(
        e: Gtk.Entry, pos: Gtk.EntryIconPosition, _event: Gdk.Event
    ) -> None:
        if pos == Gtk.EntryIconPosition.SECONDARY and e.get_text():
            e.set_text("")
            e.grab_focus()

    entry.connect("changed", _on_changed)
    entry.connect("icon-press", _on_icon_press)
    return entry


def _handle_listbox_nav(listbox: Gtk.ListBox, keyval: int) -> bool:
    """Move ListBox selection up or down on arrow key press."""
    if keyval not in (Gdk.KEY_Down, Gdk.KEY_Up):
        return False
    rows = listbox.get_children()
    if not rows:
        return True
    selected = listbox.get_selected_row()
    curr_idx = selected.get_index() if selected is not None else -1
    step = 1 if keyval == Gdk.KEY_Down else -1
    next_idx = max(0, min(len(rows) - 1, curr_idx + step))
    target_row = listbox.get_row_at_index(next_idx)
    if target_row is not None:
        listbox.select_row(target_row)
        adj = listbox.get_adjustment()
        if adj is not None:
            alloc = target_row.get_allocation()
            if alloc.y < adj.get_value():
                adj.set_value(alloc.y)
            elif alloc.y + alloc.height > adj.get_value() + adj.get_page_size():
                adj.set_value(alloc.y + alloc.height - adj.get_page_size())
    return True


class ModeSelectionPopover(Gtk.Popover):
    """Popover listing DMX modes of a fixture definition for quick switching."""

    def __init__(self, on_mode_selected: Callable[[str], None]) -> None:
        super().__init__()
        self._on_mode_selected = on_mode_selected
        self._row_modes: dict[Gtk.ListBoxRow, str] = {}
        self.set_position(Gtk.PositionType.BOTTOM)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        box.set_margin_start(6)
        box.set_margin_end(6)
        box.set_margin_top(6)
        box.set_margin_bottom(6)

        self._listbox = Gtk.ListBox()
        self._listbox.set_selection_mode(Gtk.SelectionMode.SINGLE)
        self._listbox.connect("row-activated", self._on_row_activated)
        box.pack_start(self._listbox, True, True, 0)

        self.add(box)

    def open_for_device(
        self,
        device: LightingDevice,
        fdef: FixtureDefinition,
        relative_to: Gtk.Widget,
        pointing_to: Gdk.Rectangle,
    ) -> None:
        """Populate modes for *device* and open the popover at *pointing_to*."""
        for child in self._listbox.get_children():
            child.destroy()
        self._row_modes.clear()

        current_mode = device.mode_name
        selected_row: Gtk.ListBoxRow | None = None
        for mode_name in fdef.mode_names():
            mode = fdef.get_mode(mode_name)
            row = Gtk.ListBoxRow()
            self._row_modes[row] = mode_name
            lbl = Gtk.Label(
                label=f"{mode_name} ({mode.footprint()} DMX)",
                xalign=0.0,
            )
            lbl.set_margin_start(8)
            lbl.set_margin_end(8)
            lbl.set_margin_top(4)
            lbl.set_margin_bottom(4)
            row.add(lbl)
            self._listbox.add(row)
            if mode_name == current_mode:
                selected_row = row

        self.set_relative_to(relative_to)
        self.set_pointing_to(pointing_to)
        self.show_all()
        if selected_row is not None:
            self._listbox.select_row(selected_row)
            selected_row.grab_focus()

    def _on_row_activated(self, _listbox: Gtk.ListBox, row: Gtk.ListBoxRow) -> None:
        mode_name = self._row_modes.get(row)
        self.popdown()
        if mode_name:
            self._on_mode_selected(mode_name)


class FixtureSelectionPopover(Gtk.Popover):
    """Searchable popover for quick fixture profile selection from library."""

    def __init__(
        self,
        library: FixtureLibrary,
        on_fixture_selected: Callable[[str], None],
        on_advanced_clicked: Callable[[], None],
    ) -> None:
        super().__init__()
        self._library = library
        self._on_fixture_selected = on_fixture_selected
        self._on_advanced_clicked = on_advanced_clicked
        self._row_keys: dict[Gtk.ListBoxRow, str] = {}
        self.set_position(Gtk.PositionType.BOTTOM)
        self.set_size_request(300, 320)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        box.set_margin_start(6)
        box.set_margin_end(6)
        box.set_margin_top(6)
        box.set_margin_bottom(6)

        self._search_entry = _make_search_entry(_("Search fixture..."))
        self._search_entry.connect("changed", self._on_search_changed)
        self._search_entry.connect("activate", self._on_search_activate)
        self._search_entry.connect("key-press-event", self._on_search_key_press)
        box.pack_start(self._search_entry, False, False, 0)

        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self._listbox = Gtk.ListBox()
        self._listbox.set_selection_mode(Gtk.SelectionMode.SINGLE)
        self._listbox.connect("row-activated", self._on_row_activated)
        scroll.add(self._listbox)
        box.pack_start(scroll, True, True, 0)

        adv_btn = Gtk.Button(label=_("Advanced Exchange..."))
        adv_btn.connect("clicked", self._on_advanced_btn_clicked)
        box.pack_end(adv_btn, False, False, 0)
        box.show_all()

        self.add(box)

    def set_library(self, library: FixtureLibrary) -> None:
        """Update the FixtureLibrary instance used for fixture lookups."""
        self._library = library

    def _populate_list(self, query: str) -> None:
        for child in self._listbox.get_children():
            child.destroy()
        self._row_keys.clear()

        matches: list[FixtureDefinition] = sorted(
            self._library.search(query),
            key=lambda d: (d.manufacturer.casefold(), d.model.casefold()),
        )
        for fdef in matches[:50]:
            row = Gtk.ListBoxRow()
            key = f"{fdef.manufacturer}:{fdef.model}"
            self._row_keys[row] = key
            footprint = fdef.default_mode().footprint()
            lbl = Gtk.Label(
                label=f"{fdef.full_name} ({footprint} DMX)",
                xalign=0.0,
            )
            lbl.set_margin_start(6)
            lbl.set_margin_end(6)
            lbl.set_margin_top(3)
            lbl.set_margin_bottom(3)
            row.add(lbl)
            self._listbox.add(row)
        self._listbox.show_all()
        first_row = self._listbox.get_row_at_index(0)
        if first_row is not None:
            self._listbox.select_row(first_row)

    def open_for_device(
        self,
        _device: LightingDevice,
        relative_to: Gtk.Widget,
        pointing_to: Gdk.Rectangle,
    ) -> None:
        """Reset search, populate fixtures, and open popover at *pointing_to*."""
        self._search_entry.set_text("")
        self._populate_list("")
        self.set_relative_to(relative_to)
        self.set_pointing_to(pointing_to)
        self.popup()
        self._search_entry.grab_focus()

    def _on_search_changed(self, entry: Gtk.Entry) -> None:
        self._populate_list(entry.get_text().strip())

    def _on_search_activate(self, _entry: Gtk.Entry) -> None:
        row = self._listbox.get_selected_row()
        if row is not None:
            self._on_row_activated(self._listbox, row)

    def _on_search_key_press(self, _entry: Gtk.Entry, event: Gdk.EventKey) -> bool:
        return _handle_listbox_nav(self._listbox, event.keyval)

    def _on_row_activated(self, _listbox: Gtk.ListBox, row: Gtk.ListBoxRow) -> None:
        fixture_key = self._row_keys.get(row)
        self.popdown()
        if fixture_key:
            self._on_fixture_selected(fixture_key)

    def _on_advanced_btn_clicked(self, _btn: Gtk.Button) -> None:
        self.popdown()
        self._on_advanced_clicked()


class GelSelectionPopover(Gtk.Popover):
    """Searchable popover for quick Lee/Rosco or custom gel selection."""

    def __init__(self, on_gel_selected: Callable[[str, str], None]) -> None:
        super().__init__()
        self._on_gel_selected = on_gel_selected
        self._current_gel: str = ""
        self._custom_color_edited: bool = False
        self.set_position(Gtk.PositionType.BOTTOM)
        self.set_size_request(340, 390)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        box.set_margin_start(6)
        box.set_margin_end(6)
        box.set_margin_top(6)
        box.set_margin_bottom(6)

        search_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        self._search_entry = _make_search_entry(_("Search gel (L201, R80, Amber)..."))
        self._search_entry.connect("changed", self._on_filter_changed)
        self._search_entry.connect("activate", self._on_search_activate)
        self._search_entry.connect("key-press-event", self._on_search_key_press)
        search_row.pack_start(self._search_entry, True, True, 0)

        self._mfg_combo = Gtk.ComboBoxText()
        self._mfg_combo.append("All", _("All"))
        for mfg_name in GEL_MANUFACTURERS:
            self._mfg_combo.append(mfg_name, mfg_name)
        self._mfg_combo.set_active_id("All")
        self._mfg_combo.connect("changed", self._on_filter_changed)
        search_row.pack_start(self._mfg_combo, False, False, 0)
        box.pack_start(search_row, False, False, 0)

        action_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        open_btn = Gtk.Button(label=_("Open / Clear Gel"))
        open_btn.connect("clicked", lambda _b: self.select_gel("", ""))
        action_row.pack_start(open_btn, True, True, 0)

        self._stack_toggle = Gtk.ToggleButton(label=_("+ Stack"))
        self._stack_toggle.set_tooltip_text(
            _("Append clicked gels to the holder instead of replacing")
        )
        action_row.pack_end(self._stack_toggle, False, False, 0)
        box.pack_start(action_row, False, False, 0)

        # Active gel holder chips + combined optical summary
        self._stack_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        self._chips_box = Gtk.FlowBox()
        self._chips_box.set_selection_mode(Gtk.SelectionMode.NONE)
        self._chips_box.set_homogeneous(False)
        self._chips_box.set_column_spacing(4)
        self._chips_box.set_row_spacing(2)
        self._chips_box.set_max_children_per_line(6)
        self._stack_box.pack_start(self._chips_box, False, False, 0)

        self._optical_label = Gtk.Label()
        self._optical_label.set_xalign(0.0)
        self._optical_label.get_style_context().add_class("dim-label")
        self._stack_box.pack_start(self._optical_label, False, False, 0)
        box.pack_start(self._stack_box, False, False, 0)

        # Virtualized Gtk.TreeView displays all 1,200+ gels instantaneously with zero
        # truncation
        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self._store = Gtk.ListStore(str, str, str)  # code, label, hex_color
        self._treeview = Gtk.TreeView(model=self._store)
        self._treeview.set_headers_visible(False)
        self._treeview.set_activate_on_single_click(True)
        self._treeview.get_selection().set_mode(Gtk.SelectionMode.SINGLE)
        self._treeview.connect("row-activated", self._on_row_activated)

        swatch_renderer = Gtk.CellRendererText()
        swatch_renderer.set_property("width", 22)
        swatch_col = Gtk.TreeViewColumn("", swatch_renderer)
        swatch_col.add_attribute(swatch_renderer, "cell-background", 2)
        self._treeview.append_column(swatch_col)

        label_renderer = Gtk.CellRendererText()
        label_col = Gtk.TreeViewColumn("", label_renderer)
        label_col.add_attribute(label_renderer, "text", 1)
        label_col.set_expand(True)
        self._treeview.append_column(label_col)

        scroll.add(self._treeview)
        box.pack_start(scroll, True, True, 0)

        custom_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        self._custom_color_btn = Gtk.ColorButton()
        self._custom_color_btn.connect("color-set", self._on_custom_color_set)
        self._custom_code_entry = Gtk.Entry()
        self._custom_code_entry.set_placeholder_text(_("L201 + R119..."))
        apply_btn = Gtk.Button(label=_("Apply"))
        apply_btn.connect("clicked", self._on_custom_apply_clicked)
        custom_row.pack_start(self._custom_color_btn, False, False, 0)
        custom_row.pack_start(self._custom_code_entry, True, True, 0)
        custom_row.pack_start(apply_btn, False, False, 0)
        box.pack_end(custom_row, False, False, 0)
        box.show_all()
        self._stack_box.hide()

        self.add(box)

    def _populate_list(self) -> None:
        self._treeview.set_model(None)
        self._store.clear()

        query = self._search_entry.get_text().strip()
        mfg = self._mfg_combo.get_active_id() or "All"
        for gel in filter_gels(query=query, manufacturer=mfg):
            r = round(gel.rgb[0] * 255)
            g = round(gel.rgb[1] * 255)
            b = round(gel.rgb[2] * 255)
            hex_col = f"#{r:02x}{g:02x}{b:02x}"
            self._store.append([gel.code, f"{gel.code} — {gel.name}", hex_col])

        self._treeview.set_model(self._store)
        if len(self._store) > 0:
            first_path = Gtk.TreePath.new_first()
            self._treeview.get_selection().select_path(first_path)
            self._treeview.scroll_to_cell(first_path, None, False, 0.0, 0.0)

    def select_gel(self, gel: str, gel_color: str = "") -> None:
        """Close popover and notify callback with chosen gel and hex color."""
        self._current_gel = gel
        self.popdown()
        self._on_gel_selected(gel, gel_color)

    def _apply_stack(self, gel_expr: str) -> None:
        """Update current gel stack live without closing the popover."""
        self._current_gel = gel_expr
        self._custom_color_edited = False
        stack = resolve_gel_stack(gel_expr)
        self._custom_code_entry.set_text(gel_expr)
        rgba = Gdk.RGBA()
        if not rgba.parse(stack.hex_color or "#ffffff"):
            rgba.parse("#ffffff")
        self._custom_color_btn.set_rgba(rgba)
        self._refresh_stack_chips()
        self._on_gel_selected(gel_expr, stack.hex_color)

    def _refresh_stack_chips(self) -> None:
        for child in list(self._chips_box.get_children()):
            self._chips_box.remove(child)
        slots = split_gel_tokens(self._current_gel)
        if not slots:
            self._stack_box.hide()
            return
        for idx, (tok, sw) in enumerate(slots):
            prefix = "░ " if (sw is not None and sw.diffusion is not None) else ""
            chip = Gtk.Button(label=f"{prefix}{tok} ×")
            chip.set_relief(Gtk.ReliefStyle.HALF)
            if sw is not None:
                chip.set_tooltip_text(
                    f"{sw.code} — {sw.name} ({sw.transmission_y:.0f}%)\n"
                    + _("Click to remove from holder")
                )
            else:
                chip.set_tooltip_text(_("Click to remove from holder"))
            chip.connect("clicked", self._on_remove_chip_clicked, idx)
            self._chips_box.add(chip)

        stack = resolve_gel_stack(self._current_gel)
        parts: list[str] = []
        if stack.transmission_y is not None:
            parts.append(f"T={stack.transmission_y:.0f}%")
        if stack.diffusion is not None:
            spread, _soft, _blur, aniso = stack.diffusion
            kind = "Silk" if aniso >= 1.5 else "Frost"
            parts.append(f"+{spread:.0f}° {kind}")
        self._optical_label.set_text(" · ".join(parts))
        self._stack_box.show_all()
        if not parts:
            self._optical_label.hide()

    def _on_remove_chip_clicked(self, _btn: Gtk.Button, idx: int) -> None:
        new_gel = remove_gel_at(self._current_gel, idx)
        self._apply_stack(new_gel)

    def _on_custom_color_set(self, _btn: Gtk.ColorButton) -> None:
        self._custom_color_edited = True

    def open_for_device(
        self,
        device: LightingDevice,
        relative_to: Gtk.Widget,
        pointing_to: Gdk.Rectangle,
    ) -> None:
        """Reset search, pre-fill current device gel, and open at *pointing_to*."""
        self._search_entry.set_text("")
        self._mfg_combo.set_active_id("All")
        self._stack_toggle.set_active(False)
        self._current_gel = device.gel
        self._custom_color_edited = False
        self._populate_list()
        self._custom_code_entry.set_text(device.gel)
        rgba = Gdk.RGBA()
        if not rgba.parse(device.effective_gel_color or "#ffffff"):
            rgba.parse("#ffffff")
        self._custom_color_btn.set_rgba(rgba)
        self._refresh_stack_chips()
        self.set_relative_to(relative_to)
        self.set_pointing_to(pointing_to)
        self.popup()
        self._search_entry.grab_focus()

    def _on_filter_changed(self, _widget: Gtk.Widget) -> None:
        self._populate_list()

    def _pick_catalog_gel(self, code: str, hex_col: str) -> None:
        if self._stack_toggle.get_active():
            self._apply_stack(append_gel_code(self._current_gel, code))
        else:
            self.select_gel(code, hex_col)

    def _on_search_activate(self, _entry: Gtk.Entry) -> None:
        model, tree_iter = self._treeview.get_selection().get_selected()
        if tree_iter is not None:
            self._pick_catalog_gel(model[tree_iter][0], model[tree_iter][2])

    def _on_search_key_press(self, _entry: Gtk.Entry, event: Gdk.EventKey) -> bool:
        if event.keyval not in (Gdk.KEY_Down, Gdk.KEY_Up):
            return False
        count = len(self._store)
        if count == 0:
            return True
        _model, tree_iter = self._treeview.get_selection().get_selected()
        cur = self._store.get_path(tree_iter).get_indices()[0] if tree_iter else -1
        delta = 1 if event.keyval == Gdk.KEY_Down else -1
        nxt = max(0, min(count - 1, cur + delta))
        path = Gtk.TreePath.new_from_indices([nxt])
        self._treeview.get_selection().select_path(path)
        self._treeview.scroll_to_cell(path, None, False, 0.0, 0.0)
        return True

    def _on_row_activated(
        self,
        _treeview: Gtk.TreeView,
        path: Gtk.TreePath,
        _column: Gtk.TreeViewColumn,
    ) -> None:
        tree_iter = self._store.get_iter(path)
        if tree_iter is not None:
            self._pick_catalog_gel(self._store[tree_iter][0], self._store[tree_iter][2])

    def _on_custom_apply_clicked(self, _btn: Gtk.Button) -> None:
        code = self._custom_code_entry.get_text().strip()
        if not self._custom_color_edited:
            resolved = resolve_gel_stack(code).hex_color
            if resolved:
                self.select_gel(code, resolved)
                return
        rgba = self._custom_color_btn.get_rgba()
        hex_col = (
            f"#{round(rgba.red * 255):02x}"
            f"{round(rgba.green * 255):02x}"
            f"{round(rgba.blue * 255):02x}"
        )
        self.select_gel(code, hex_col)
