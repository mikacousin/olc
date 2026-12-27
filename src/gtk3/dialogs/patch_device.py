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
"""GTK3 dialogs for adding a LightingDevice and performing Fixture Exchange."""

from __future__ import annotations

from gettext import gettext as _
from typing import TYPE_CHECKING, Any, Optional

from gi.repository import Gtk

from olc.actions.patch import plan_batch_patch
from olc.define import MAX_CHANNELS

if TYPE_CHECKING:
    from olc.devices.fixture import FixtureDefinition, FixtureLibrary
    from olc.show.patch import PatchManager


# pylint: disable=too-many-instance-attributes
class AddDeviceDialog(Gtk.Dialog):
    """Interactive dialog to patch a new LightingDevice with collision preview."""

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def __init__(
        self,
        parent: Optional[Gtk.Window],
        patch: PatchManager,
        library: FixtureLibrary,
        default_device_id: int = 1,
        default_universe: Optional[int] = None,
        default_address: Optional[int] = None,
    ) -> None:
        super().__init__(
            title=_("Add Lighting Device"),
            transient_for=parent,
        )
        self.add_buttons(
            Gtk.STOCK_CANCEL,
            Gtk.ResponseType.CANCEL,
            Gtk.STOCK_OK,
            Gtk.ResponseType.OK,
        )
        self.patch = patch
        self.library = library

        self._build_grid(default_device_id, default_universe, default_address)
        self.id_spin.connect("value-changed", self._update_collision_preview)
        self._populate_modes()
        self._update_collision_preview()
        self.show_all()

    def _build_grid(
        self,
        default_device_id: int,
        default_universe: Optional[int],
        default_address: Optional[int],
    ) -> None:
        """Create and attach dialog input controls in grid layout."""
        box = self.get_content_area()
        grid = Gtk.Grid(column_spacing=10, row_spacing=8, margin=12)
        box.add(grid)

        # Device ID & Quantity
        grid.attach(Gtk.Label(label=_("Device ID:"), xalign=0), 0, 0, 1, 1)
        self.id_spin = Gtk.SpinButton.new_with_range(1, MAX_CHANNELS, 1)
        self.id_spin.set_value(default_device_id)
        grid.attach(self.id_spin, 1, 0, 1, 1)

        grid.attach(Gtk.Label(label=_("Quantity:"), xalign=0), 0, 1, 1, 1)
        self.quantity_spin = Gtk.SpinButton.new_with_range(1, 512, 1)
        self.quantity_spin.set_value(1)
        self.quantity_spin.connect("value-changed", self._on_quantity_changed)
        grid.attach(self.quantity_spin, 1, 1, 1, 1)

        # Label
        grid.attach(Gtk.Label(label=_("Label:"), xalign=0), 0, 2, 1, 1)
        self.label_entry = Gtk.Entry()
        self.label_entry.set_placeholder_text("Optional custom name")
        grid.attach(self.label_entry, 1, 2, 1, 1)

        # Fixture profile
        grid.attach(Gtk.Label(label=_("Fixture Profile:"), xalign=0), 0, 3, 1, 1)
        self.profile_combo = Gtk.ComboBoxText()
        sorted_keys = sorted(self.library.keys(), key=str.casefold)
        for key in sorted_keys:
            self.profile_combo.append_text(key)
        if "Generic:Dimmer" in sorted_keys:
            self.profile_combo.set_active(sorted_keys.index("Generic:Dimmer"))
        elif sorted_keys:
            self.profile_combo.set_active(0)
        self.profile_combo.connect("changed", self._on_profile_changed)
        grid.attach(self.profile_combo, 1, 3, 1, 1)

        # DMX Mode
        grid.attach(Gtk.Label(label=_("DMX Mode:"), xalign=0), 0, 4, 1, 1)
        self.mode_combo = Gtk.ComboBoxText()
        self.mode_combo.connect("changed", self._on_mode_changed)
        grid.attach(self.mode_combo, 1, 4, 1, 1)

        # Universe
        grid.attach(Gtk.Label(label=_("Universe:"), xalign=0), 0, 5, 1, 1)
        max_univ = max(self.patch.universes) if self.patch.universes else 4
        self.universe_spin = Gtk.SpinButton.new_with_range(1, max(16, max_univ), 1)
        univ_val = (
            default_universe
            if default_universe is not None
            else (self.patch.universes[0] if self.patch.universes else 1)
        )
        self.universe_spin.set_value(univ_val)
        self.universe_spin.connect("value-changed", self._update_collision_preview)
        grid.attach(self.universe_spin, 1, 5, 1, 1)

        # Address
        grid.attach(Gtk.Label(label=_("DMX Address:"), xalign=0), 0, 6, 1, 1)
        self.address_spin = Gtk.SpinButton.new_with_range(1, 512, 1)
        addr_val = default_address if default_address is not None else 1
        self.address_spin.set_value(addr_val)
        self.address_spin.connect("value-changed", self._update_collision_preview)
        grid.attach(self.address_spin, 1, 6, 1, 1)

        # DMX Offset (console step between consecutive fixture start addresses)
        grid.attach(Gtk.Label(label=_("DMX Offset (step):"), xalign=0), 0, 7, 1, 1)
        self.offset_spin = Gtk.SpinButton.new_with_range(1, 512, 1)
        self.offset_spin.set_value(1)
        self.offset_spin.set_tooltip_text(
            "DMX step between consecutive fixtures "
            "(defaults to footprint; e.g. 20 for 1, 21, 41…)"
        )
        self.offset_spin.set_sensitive(False)
        self.offset_spin.connect("value-changed", self._update_collision_preview)
        grid.attach(self.offset_spin, 1, 7, 1, 1)

        # Curve ID
        grid.attach(Gtk.Label(label=_("Curve ID (0=Linear):"), xalign=0), 0, 8, 1, 1)
        self.curve_spin = Gtk.SpinButton.new_with_range(0, 99, 1)
        self.curve_spin.set_value(0)
        grid.attach(self.curve_spin, 1, 8, 1, 1)

        self.unpatched_check = Gtk.CheckButton(label=_("Unpatched (no DMX address)"))
        self.unpatched_check.connect("toggled", self._on_unpatched_toggled)
        grid.attach(self.unpatched_check, 0, 9, 2, 1)

        self.force_check = Gtk.CheckButton(
            label=_("Force overwrite on address collision")
        )
        self.force_check.connect("toggled", self._update_collision_preview)
        grid.attach(self.force_check, 0, 10, 2, 1)

        # Collision status label
        self.collision_label = Gtk.Label(label="", xalign=0)
        grid.attach(self.collision_label, 0, 11, 2, 1)

    def _get_selected_definition(self) -> Optional[FixtureDefinition]:
        key = self.profile_combo.get_active_text()
        if not key:
            return None
        return self.library.get_by_key(key)

    def _get_selected_footprint(self) -> int:
        fdef = self._get_selected_definition()
        if fdef is None:
            return 1
        mode_name = self.mode_combo.get_active_text()
        mode = fdef.get_mode(mode_name) if mode_name else fdef.default_mode()
        return max(1, mode.footprint())

    def _sync_offset_to_footprint(self) -> None:
        fp = self._get_selected_footprint()
        self.offset_spin.set_range(fp, 512)
        self.offset_spin.set_value(fp)

    def _sync_offset_sensitivity(self) -> None:
        is_unpatched = self.unpatched_check.get_active()
        qty = int(self.quantity_spin.get_value())
        self.offset_spin.set_sensitive((not is_unpatched) and qty > 1)

    def _populate_modes(self) -> None:
        self.mode_combo.remove_all()
        fdef = self._get_selected_definition()
        if fdef is not None:
            for mode in fdef.dmx_modes:
                self.mode_combo.append_text(mode.name)
            self.mode_combo.set_active(0)
        self._sync_offset_to_footprint()

    def _on_profile_changed(self, _widget: Gtk.Widget) -> None:
        self._populate_modes()
        self._update_collision_preview()

    def _on_mode_changed(self, _widget: Gtk.Widget) -> None:
        self._sync_offset_to_footprint()
        self._update_collision_preview()

    def _on_quantity_changed(self, _widget: Gtk.Widget) -> None:
        self._sync_offset_sensitivity()
        self._update_collision_preview()

    def _on_unpatched_toggled(self, _widget: Gtk.Widget) -> None:
        is_unpatched = self.unpatched_check.get_active()
        self.universe_spin.set_sensitive(not is_unpatched)
        self.address_spin.set_sensitive(not is_unpatched)
        self.force_check.set_sensitive(not is_unpatched)
        self._sync_offset_sensitivity()
        self._update_collision_preview()

    def _update_collision_preview(self, *_args: object) -> None:
        qty = int(self.quantity_spin.get_value())
        start_id = int(self.id_spin.get_value())
        end_id = start_id + qty - 1
        if end_id > MAX_CHANNELS:
            self.collision_label.set_markup(
                f"<span foreground='#FF5555'>Channel ID #{end_id} exceeds max "
                f"({MAX_CHANNELS})</span>"
            )
            self.set_response_sensitive(Gtk.ResponseType.OK, False)
            return

        if getattr(self, "unpatched_check", None) is not None and (
            self.unpatched_check.get_active()
        ):
            txt = (
                "Unpatched (no DMX address)"
                if qty == 1
                else f"{qty}× unpatched devices (#{start_id}–#{end_id})"
            )
            self.collision_label.set_markup(f"<span foreground='#88AAFF'>{txt}</span>")
            self.set_response_sensitive(Gtk.ResponseType.OK, True)
            return

        fdef = self._get_selected_definition()
        if fdef is None:
            self.collision_label.set_text("")
            return
        footprint = self._get_selected_footprint()
        univ = int(self.universe_spin.get_value())
        addr = int(self.address_spin.get_value())
        offset = int(self.offset_spin.get_value())

        plan = plan_batch_patch(
            start_device_id=start_id,
            quantity=qty,
            footprint=footprint,
            universe=univ,
            start_address=addr,
            offset=offset,
        )

        all_collisions: list[tuple[int, int, int]] = []
        for dev_id, u, a, _lbl in plan:
            all_collisions.extend(
                self.patch.check_collision(u, a, footprint, ignore_device_id=dev_id)
            )

        if all_collisions:
            c_univ, c_addr, occ_id = all_collisions[0]
            extra = (
                f" (+{len(all_collisions) - 1} more)" if len(all_collisions) > 1 else ""
            )
            self.collision_label.set_markup(
                f"<span foreground='#FF5555'>Collision at U{c_univ}:{c_addr} "
                f"(Device #{occ_id}){extra}</span>"
            )
        elif qty == 1:
            _, u0, a0, _ = plan[0]
            self.collision_label.set_markup(
                f"<span foreground='#55CC55'>Address range U{u0}:{a0}-"
                f"{a0 + footprint - 1} is free ({footprint} ch)</span>"
            )
        else:
            _, u0, a0, _ = plan[0]
            _, u1, a1, _ = plan[-1]
            a1_end = a1 + footprint - 1
            gap = offset - footprint
            gap_txt = f" (+{gap} gap)" if gap > 0 else ""
            self.collision_label.set_markup(
                f"<span foreground='#55CC55'>{qty}× "
                f"({footprint} ch, offset {offset}{gap_txt}) · "
                f"#{start_id}–#{end_id} · U{u0}:{a0} → U{u1}:{a1_end}</span>"
            )
        self.set_response_sensitive(
            Gtk.ResponseType.OK, not all_collisions or self.force_check.get_active()
        )

    def get_values(self) -> dict[str, Any]:
        """Return user-configured device patch parameters."""
        is_unpatched = self.unpatched_check.get_active()
        return {
            "device_id": int(self.id_spin.get_value()),
            "quantity": int(self.quantity_spin.get_value()),
            "label": self.label_entry.get_text().strip(),
            "fixture_key": self.profile_combo.get_active_text() or "Generic:Dimmer",
            "mode_name": self.mode_combo.get_active_text(),
            "universe": 0 if is_unpatched else int(self.universe_spin.get_value()),
            "address": 0 if is_unpatched else int(self.address_spin.get_value()),
            "offset": int(self.offset_spin.get_value()),
            "curve_id": int(self.curve_spin.get_value()),
            "force": self.force_check.get_active(),
        }


# pylint: disable=too-many-instance-attributes
class FixtureExchangeDialog(Gtk.Dialog):
    """Interactive dialog to replace an existing device's fixture profile."""

    def __init__(
        self,
        parent: Optional[Gtk.Window],
        patch: PatchManager,
        library: FixtureLibrary,
        device_id: int,
    ) -> None:
        super().__init__(
            title=f"Fixture Exchange — Device #{device_id}",
            transient_for=parent,
        )
        self.add_buttons(
            Gtk.STOCK_CANCEL,
            Gtk.ResponseType.CANCEL,
            Gtk.STOCK_OK,
            Gtk.ResponseType.OK,
        )
        self.patch = patch
        self.library = library
        self.device_id = device_id

        existing = self.patch.devices.get(device_id)
        default_univ = existing.universe if existing else 1
        default_addr = existing.address if existing else 1

        box = self.get_content_area()
        grid = Gtk.Grid(column_spacing=10, row_spacing=8, margin=12)
        box.add(grid)

        info_text = (
            f"Exchanging profile for #{device_id} "
            f"({existing.label if existing else 'Unknown'})"
        )
        grid.attach(Gtk.Label(label=info_text, xalign=0), 0, 0, 2, 1)

        # New Fixture Profile
        grid.attach(Gtk.Label(label=_("New Profile:"), xalign=0), 0, 1, 1, 1)
        self.profile_combo = Gtk.ComboBoxText()
        sorted_keys = sorted(self.library.keys(), key=str.casefold)
        for key in sorted_keys:
            self.profile_combo.append_text(key)
        if sorted_keys:
            self.profile_combo.set_active(0)
        self.profile_combo.connect("changed", self._on_profile_changed)
        grid.attach(self.profile_combo, 1, 1, 1, 1)

        # New DMX Mode
        grid.attach(Gtk.Label(label=_("New DMX Mode:"), xalign=0), 0, 2, 1, 1)
        self.mode_combo = Gtk.ComboBoxText()
        self.mode_combo.connect("changed", self._update_collision_preview)
        grid.attach(self.mode_combo, 1, 2, 1, 1)

        # Universe
        grid.attach(Gtk.Label(label=_("Universe:"), xalign=0), 0, 3, 1, 1)
        max_univ = max(self.patch.universes) if self.patch.universes else 4
        self.universe_spin = Gtk.SpinButton.new_with_range(1, max(16, max_univ), 1)
        self.universe_spin.set_value(default_univ)
        self.universe_spin.connect("value-changed", self._update_collision_preview)
        grid.attach(self.universe_spin, 1, 3, 1, 1)

        # Address
        grid.attach(Gtk.Label(label=_("DMX Address:"), xalign=0), 0, 4, 1, 1)
        self.address_spin = Gtk.SpinButton.new_with_range(1, 512, 1)
        self.address_spin.set_value(default_addr)
        self.address_spin.connect("value-changed", self._update_collision_preview)
        grid.attach(self.address_spin, 1, 4, 1, 1)

        # Force overwrite
        self.force_check = Gtk.CheckButton(
            label=_("Force overwrite on address collision")
        )
        self.force_check.connect("toggled", self._update_collision_preview)
        grid.attach(self.force_check, 0, 5, 2, 1)

        # Collision preview
        self.collision_label = Gtk.Label(label="", xalign=0)
        grid.attach(self.collision_label, 0, 6, 2, 1)

        # Clamping warning preview
        self.clamping_warning_label = Gtk.Label(label="", xalign=0)
        grid.attach(self.clamping_warning_label, 0, 7, 2, 1)

        self._populate_modes()
        self._update_collision_preview()
        self.show_all()

    def _get_selected_definition(self) -> Optional[FixtureDefinition]:
        key = self.profile_combo.get_active_text()
        if not key:
            return None
        return self.library.get_by_key(key)

    def _populate_modes(self) -> None:
        self.mode_combo.remove_all()
        fdef = self._get_selected_definition()
        if fdef is not None:
            for mode in fdef.dmx_modes:
                self.mode_combo.append_text(mode.name)
            self.mode_combo.set_active(0)

    def _on_profile_changed(self, _widget: Gtk.Widget) -> None:
        self._populate_modes()
        self._update_collision_preview()

    def _update_collision_preview(self, *_args: object) -> None:
        fdef = self._get_selected_definition()
        if fdef is None:
            self.collision_label.set_text("")
            return
        mode_name = self.mode_combo.get_active_text()
        mode = fdef.get_mode(mode_name) if mode_name else fdef.default_mode()
        footprint = mode.footprint()
        univ = int(self.universe_spin.get_value())
        addr = int(self.address_spin.get_value())

        collisions = self.patch.check_collision(
            univ, addr, footprint, ignore_device_id=self.device_id
        )
        if collisions:
            c_univ, c_addr, occ_id = collisions[0]
            self.collision_label.set_markup(
                f"<span foreground='#FF5555'>Collision at U{c_univ}:{c_addr} "
                f"(occupied by Device #{occ_id})</span>"
            )
        else:
            self.collision_label.set_markup(
                f"<span foreground='#55CC55'>Address range U{univ}:{addr}-"
                f"{addr + footprint - 1} is free ({footprint} ch)</span>"
            )

        # Clamping preview
        if hasattr(self.patch, "check_clamped_cue_parameters"):
            clamp_warnings = self.patch.check_clamped_cue_parameters(
                self.device_id, fdef, mode.name
            )
            if clamp_warnings:
                count = len(clamp_warnings)
                self.clamping_warning_label.set_markup(
                    f"<span foreground='#FF8000'>⚠ {count} cue value(s) "
                    f"exceed physical bounds and will be clamped</span>"
                )
            else:
                self.clamping_warning_label.set_markup(
                    "<span foreground='#888888'>No cue physical bounds exceeded</span>"
                )
        else:
            self.clamping_warning_label.set_text("")

        self.set_response_sensitive(
            Gtk.ResponseType.OK, not collisions or self.force_check.get_active()
        )

    def get_values(self) -> dict[str, Any]:
        """Return user-configured fixture exchange parameters."""
        return {
            "device_id": self.device_id,
            "fixture_key": self.profile_combo.get_active_text() or "Generic:Dimmer",
            "mode_name": self.mode_combo.get_active_text(),
            "universe": int(self.universe_spin.get_value()),
            "address": int(self.address_spin.get_value()),
            "force": self.force_check.get_active(),
        }
