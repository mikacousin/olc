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

from olc.core.action import Action
from olc.devices.color_pick.gels import resolve_gel_hex
from olc.devices.device import FixtureType, LightingDevice
from olc.devices.fixture import FixtureDefinition
from olc.show.patch import PatchCollisionError

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication


class PatchAddOutputsAction(Action):
    """Action to atomically associate multiple DMX outputs with channels."""

    name = "patch.add_outputs"
    history_label = _("Patch DMX outputs")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.assignments: list[tuple[int, int, int, int]] = []
        self._previous_outputs: list[tuple[int, int, int | None, int]] = []
        self._previous_non_dimmers: dict[int, dict[str, typing.Any]] = {}

    def configure(self, assignments: list[tuple[int, int, int, int]]) -> None:
        """Configure with a list of (channel, output, universe, curve) tuples."""
        self.assignments = list(assignments)

    def execute(self) -> None:
        """Execute all output assignments as one atomic undoable step."""
        patch = self.app.lightshow.patch
        self._previous_outputs = []
        self._previous_non_dimmers = {}

        for _ch, output, univ, _curve in self.assignments:
            info = patch.get_output_info(univ, output)
            if info is not None:
                old_ch, old_curve = info
                self._previous_outputs.append((univ, output, old_ch, old_curve))
                old_dev = patch.get_device(old_ch)
                if (
                    old_dev is not None
                    and old_dev.fixture_type != FixtureType.DIMMER
                    and old_ch not in self._previous_non_dimmers
                ):
                    self._previous_non_dimmers[old_ch] = old_dev.to_dict()
            else:
                self._previous_outputs.append((univ, output, None, 0))

        for ch, output, univ, curve in self.assignments:
            if patch.get_address_occupant(univ, output) is not None:
                patch.unpatch_address(univ, output)
            patch.add_output(ch, output, univ, curve)

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        """Restore all affected DMX addresses to their previous state."""
        patch = self.app.lightshow.patch
        for univ, output, old_ch, old_curve in reversed(self._previous_outputs):
            patch.unpatch_address(univ, output)
            if old_ch is not None and old_ch not in self._previous_non_dimmers:
                patch.add_output(old_ch, output, univ, old_curve)

        for dev_id, dev_dict in self._previous_non_dimmers.items():
            patch.unpatch_device(dev_id)
            patch.restore_device(LightingDevice.from_dict(dev_dict))

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        """Re-apply all output assignments."""
        patch = self.app.lightshow.patch
        for ch, output, univ, curve in self.assignments:
            if patch.get_address_occupant(univ, output) is not None:
                patch.unpatch_address(univ, output)
            patch.add_output(ch, output, univ, curve)

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")


class PatchClearAction(Action):
    """Action to clear the entire DMX patch."""

    name = "patch.clear"
    history_label = _("Clear all patch")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.saved_devices: list[dict[str, typing.Any]] = []

    def execute(self) -> None:
        patch = self.app.lightshow.patch

        # Save all patched devices
        self.saved_devices = [
            dev.to_dict() for dev in getattr(patch, "devices", {}).values()
        ]

        patch.patch_empty()

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        patch = self.app.lightshow.patch
        patch.patch_empty()
        for dev_data in self.saved_devices:
            patch.restore_device(LightingDevice.from_dict(dev_data))

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        patch = self.app.lightshow.patch
        patch.patch_empty()

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")


class PatchSet1on1Action(Action):
    """Action to set default 1:1 patch."""

    name = "patch.set_1on1"
    history_label = _("Set 1:1 patch")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.saved_devices: list[dict[str, typing.Any]] = []

    def execute(self) -> None:
        patch = self.app.lightshow.patch

        # Save all patched devices
        self.saved_devices = [
            dev.to_dict() for dev in getattr(patch, "devices", {}).values()
        ]

        patch.patch_1on1()

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        patch = self.app.lightshow.patch
        patch.patch_empty()
        for dev_data in self.saved_devices:
            patch.restore_device(LightingDevice.from_dict(dev_data))

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        patch = self.app.lightshow.patch
        patch.patch_1on1()

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")


class PatchSetDeviceCurveAction(Action):
    """Action to set the transfer curve of a lighting device."""

    name = "patch.set_device_curve"
    history_label = _("Set device curve")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.curve: int = 0
        self.old_curve: int = 0

    def configure(self, device_id: int, curve: int) -> None:
        """Configure the action with the device ID and new curve.

        Args:
            device_id: The lighting device ID.
            curve: The new transfer curve index.
        """
        self.device_id = device_id
        self.curve = curve

    def _apply_curve(self, curve_id: int) -> None:
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        dev.set_curve_id(curve_id)
        patch.invalidate_cache()
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def execute(self) -> None:
        """Execute the action, setting the curve on the device and intensity outputs."""
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        self.old_curve = dev.curve_id
        self._apply_curve(self.curve)

    def undo(self) -> None:
        """Undo the action, restoring the previous curve."""
        self._apply_curve(self.old_curve)

    def redo(self) -> None:
        """Redo the action, re-applying the configured curve."""
        self._apply_curve(self.curve)

    def get_history_details(self) -> str:
        """Return device and target curve details."""
        return f"Ch {self.device_id} → Curve #{self.curve}"


class PatchSetDeviceGelAction(Action):
    """Action to set or clear the gel filter and color on a lighting device."""

    name = "patch.set_device_gel"
    history_label = _("Set device gel")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.gel: str = ""
        self.gel_color: str = ""
        self.old_gel: str = ""
        self.old_gel_color: str = ""

    def configure(self, device_id: int, gel: str, gel_color: str = "") -> None:
        """Configure the action with device ID, gel code/name, and optional hex color.

        Args:
            device_id: The lighting device ID.
            gel: Gel code or label (empty string clears the gel).
            gel_color: Explicit ``#rrggbb`` color; resolved from ``gel`` if empty.
        """
        self.device_id = int(device_id)
        self.gel = gel.strip()
        cleaned_color = gel_color.strip()
        if self.gel and not cleaned_color:
            cleaned_color = resolve_gel_hex(self.gel)
        self.gel_color = cleaned_color

    def _apply_gel(self, gel: str, gel_color: str) -> None:
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        dev.gel = gel
        dev.gel_color = gel_color
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def execute(self) -> None:
        """Execute the action, setting the gel on the device."""
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        self.old_gel = dev.gel
        self.old_gel_color = dev.gel_color
        self._apply_gel(self.gel, self.gel_color)

    def undo(self) -> None:
        """Undo the action, restoring the previous gel."""
        self._apply_gel(self.old_gel, self.old_gel_color)

    def redo(self) -> None:
        """Redo the action, re-applying the configured gel."""
        self._apply_gel(self.gel, self.gel_color)

    def get_history_details(self) -> str:
        """Return device and target gel details."""
        return f"Ch {self.device_id} → Gel {self.gel or self.gel_color or 'Open'}"


class PatchDeviceAction(Action):
    """Action to patch a lighting device."""

    name = "patch.device"
    history_label = _("Patch device")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.fixture_def: typing.Optional[FixtureDefinition] = None
        self.universe: int = 1
        self.address: int = 1
        self.mode_name: typing.Optional[str] = None
        self.label: str = ""
        self.force: bool = False
        self.old_device_dict: typing.Optional[dict[str, typing.Any]] = None

    def configure(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        device_id: int,
        fixture_def: FixtureDefinition,
        universe: int,
        address: int,
        mode_name: typing.Optional[str] = None,
        label: str = "",
        force: bool = False,
    ) -> None:
        """Configure the action with fixture patching parameters."""
        self.device_id = device_id
        self.fixture_def = fixture_def
        self.universe = universe
        self.address = address
        self.mode_name = mode_name
        self.label = label
        self.force = force

    def execute(self) -> None:
        patch = self.app.lightshow.patch
        old_dev = patch.get_device(self.device_id)
        self.old_device_dict = old_dev.to_dict() if old_dev else None

        if self.fixture_def is not None:
            if self.address <= 0 or self.universe <= 0:
                dev = self.fixture_def.instantiate(
                    fixture_id=self.device_id,
                    label=self.label or f"{self.fixture_def.model} {self.device_id}",
                    universe=1,
                    address=1,
                    mode_name=self.mode_name,
                )
                for ch_obj in dev.channels:
                    ch_obj.universe = 0
                    ch_obj.address = 0
                patch.restore_device(dev)
            else:
                patch.patch_device(
                    device_id=self.device_id,
                    fixture_def=self.fixture_def,
                    universe=self.universe,
                    address=self.address,
                    mode_name=self.mode_name,
                    label=self.label,
                    force=self.force,
                )
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        patch = self.app.lightshow.patch
        patch.unpatch_device(self.device_id)
        if self.old_device_dict is not None:
            restored = LightingDevice.from_dict(self.old_device_dict)
            patch.restore_device(restored)
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        self.execute()

    def get_history_details(self) -> str:
        """Return patched channel, model, and DMX address."""
        model = self.fixture_def.model if self.fixture_def is not None else ""
        addr_txt = (
            "Unpatched"
            if self.address <= 0 or self.universe <= 0
            else f"{self.universe}/{self.address}"
        )
        if model:
            return f"Ch {self.device_id} ({model}) → {addr_txt}"
        return f"Ch {self.device_id} → {addr_txt}"


class PatchUnpatchDeviceAction(Action):
    """Action to unpatch a lighting device."""

    name = "patch.unpatch_device"
    history_label = _("Unpatch device")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.old_device_dict: typing.Optional[dict[str, typing.Any]] = None

    def configure(self, device_id: int) -> None:
        """Configure the action with the device ID to unpatch."""
        self.device_id = device_id

    def execute(self) -> None:
        patch = self.app.lightshow.patch
        old_dev = patch.get_device(self.device_id)
        if old_dev is not None:
            self.old_device_dict = old_dev.to_dict()
            patch.unpatch_device(self.device_id)
            self.app.lightshow.set_modified()
            self.app.emit("patch.changed")

    def undo(self) -> None:
        if self.old_device_dict is not None:
            patch = self.app.lightshow.patch
            restored = LightingDevice.from_dict(self.old_device_dict)
            patch.restore_device(restored)
            self.app.lightshow.set_modified()
            self.app.emit("patch.changed")

    def redo(self) -> None:
        patch = self.app.lightshow.patch
        patch.unpatch_device(self.device_id)
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")


class PatchExchangeFixtureAction(Action):
    """Action to exchange the fixture definition of an already patched device."""

    name = "patch.exchange_fixture"
    history_label = _("Exchange fixture")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.new_fixture_key: str = ""
        self.new_mode_name: typing.Optional[str] = None
        self.universe: typing.Optional[int] = None
        self.address: typing.Optional[int] = None
        self.force: bool = False
        self.old_device_dict: typing.Optional[dict[str, typing.Any]] = None

    def configure(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        device_id: int,
        new_fixture_key: str,
        new_mode_name: typing.Optional[str] = None,
        universe: typing.Optional[int] = None,
        address: typing.Optional[int] = None,
        force: bool = False,
    ) -> None:
        """Configure the fixture exchange action."""
        self.device_id = device_id
        self.new_fixture_key = new_fixture_key
        self.new_mode_name = new_mode_name
        self.universe = universe
        self.address = address
        self.force = force

    def execute(self) -> None:
        lightshow = self.app.lightshow
        patch = lightshow.patch
        fdef = lightshow.fixture_library.get_by_key(self.new_fixture_key)
        if fdef is None:
            raise KeyError(
                f"Fixture profile '{self.new_fixture_key}' not found in library"
            )
        old_dev = patch.get_device(self.device_id)
        self.old_device_dict = old_dev.to_dict() if old_dev is not None else None
        patch.exchange_fixture(
            device_id=self.device_id,
            new_fixture_def=fdef,
            new_mode_name=self.new_mode_name,
            universe=self.universe,
            address=self.address,
            force=self.force,
        )
        lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        patch = self.app.lightshow.patch
        patch.unpatch_device(self.device_id)
        if self.old_device_dict is not None:
            restored = LightingDevice.from_dict(self.old_device_dict)
            patch.restore_device(restored)
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        self.execute()

    def get_history_details(self) -> str:
        """Return exchanged channel, fixture key, and mode."""
        mode_part = f" ({self.new_mode_name})" if self.new_mode_name else ""
        return f"Ch {self.device_id} → {self.new_fixture_key}{mode_part}"


class PatchUnpatchBatchAction(Action):
    """Action to atomically unpatch multiple devices or DMX addresses."""

    name = "patch.unpatch_batch"
    history_label = _("Unpatch selection")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_ids: list[int] = []
        self.addresses: list[tuple[int, int]] = []
        self._saved_devices: dict[int, dict[str, typing.Any]] = {}
        self._saved_outputs: list[tuple[int, int, int, int]] = []

    def configure(
        self,
        device_ids: list[int] | None = None,
        addresses: list[tuple[int, int]] | None = None,
    ) -> None:
        """Configure device IDs and/or (universe, output) addresses to unpatch."""
        self.device_ids = list(device_ids) if device_ids is not None else []
        self.addresses = list(addresses) if addresses is not None else []

    def execute(self) -> None:
        """Unpatch all configured devices/addresses as one atomic undoable step."""
        patch = self.app.lightshow.patch
        self._saved_devices = {}
        self._saved_outputs = []

        for dev_id in self.device_ids:
            dev = patch.get_device(dev_id)
            if dev is not None and dev_id not in self._saved_devices:
                self._saved_devices[dev_id] = dev.to_dict()
                patch.unpatch_device(dev_id)

        for univ, output in self.addresses:
            info = patch.get_output_info(univ, output)
            if info is not None:
                old_ch, old_curve = info
                old_dev = patch.get_device(old_ch)
                if (
                    old_dev is not None
                    and old_dev.fixture_type != FixtureType.DIMMER
                    and old_ch not in self._saved_devices
                ):
                    self._saved_devices[old_ch] = old_dev.to_dict()
                else:
                    self._saved_outputs.append((univ, output, old_ch, old_curve))
                patch.unpatch_address(univ, output)

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        """Restore all unpatched devices and addresses."""
        patch = self.app.lightshow.patch
        for univ, output, old_ch, old_curve in reversed(self._saved_outputs):
            if old_ch not in self._saved_devices:
                patch.add_output(old_ch, output, univ, old_curve)

        for dev_id, dev_dict in self._saved_devices.items():
            patch.unpatch_device(dev_id)
            patch.restore_device(LightingDevice.from_dict(dev_dict))

        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        """Re-apply the batch unpatch."""
        patch = self.app.lightshow.patch
        for dev_id in self.device_ids:
            patch.unpatch_device(dev_id)
        for univ, output in self.addresses:
            patch.unpatch_address(univ, output)
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")


class PatchSetDeviceLabelAction(Action):
    """Action to set the user label of a patched lighting device."""

    name = "patch.set_device_label"
    history_label = _("Rename patched device")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.label: str = ""
        self.old_label: str = ""

    def configure(self, device_id: int, label: str) -> None:
        """Configure the action with the device ID and new label."""
        self.device_id = device_id
        self.label = label

    def _apply_label(self, label: str) -> None:
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        dev.label = label
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def execute(self) -> None:
        """Execute the label update and save previous label for undo."""
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        self.old_label = dev.label
        self._apply_label(self.label)

    def undo(self) -> None:
        """Restore the previous device label."""
        self._apply_label(self.old_label)

    def redo(self) -> None:
        """Re-apply the new device label."""
        self._apply_label(self.label)

    def get_history_details(self) -> str:
        """Return renamed channel and new label."""
        return f'Ch {self.device_id} → "{self.label}"'


class PatchMoveDeviceAddressAction(Action):
    """Action to move a patched lighting device to a new universe/address."""

    name = "patch.move_device_address"
    history_label = _("Move DMX address")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.universe: int = 1
        self.address: int = 1
        self.force: bool = False
        self._old_device_dict: typing.Optional[dict[str, typing.Any]] = None
        self._overwritten_devices: dict[int, dict[str, typing.Any]] = {}

    def configure(
        self,
        device_id: int,
        universe: int,
        address: int,
        force: bool = False,
    ) -> None:
        """Configure the action with target device ID, universe, and address."""
        self.device_id = device_id
        self.universe = universe
        self.address = address
        self.force = force

    def execute(self) -> None:
        """Move the device to the target universe and address."""
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        if self.address == 0 or self.universe == 0:
            self._old_device_dict = dev.to_dict()
            self._overwritten_devices = {}
            moved = LightingDevice.from_dict(self._old_device_dict)
            for ch_obj in moved.channels:
                ch_obj.universe = 0
                ch_obj.address = 0
            patch.unpatch_device(self.device_id)
            patch.restore_device(moved)
            self.app.lightshow.set_modified()
            self.app.emit("patch.changed")
            return
        if self.address < 1 or self.address > 512:
            raise ValueError(
                f"DMX address must be between 1 and 512, got {self.address}"
            )
        if patch.universes and self.universe not in patch.universes:
            raise ValueError(f"Universe {self.universe} is not configured.")

        footprint = dev.channel_count()
        instantiated_channels: list[typing.Any] | None = None
        if footprint == 0:
            from olc.devices.builtin import create_dimmer_definition

            fdef = None
            if (
                dev.fixture_type is not FixtureType.DIMMER
                and dev.manufacturer
                and dev.model
                and hasattr(self.app.lightshow, "fixture_library")
            ):
                fdef = self.app.lightshow.fixture_library.get_by_key(
                    f"{dev.manufacturer}:{dev.model}"
                )
            if fdef is None:
                fdef = create_dimmer_definition()
            inst = fdef.instantiate(
                fixture_id=self.device_id,
                label=dev.label,
                universe=self.universe,
                address=self.address,
                mode_name=dev.mode_name or None,
            )
            instantiated_channels = inst.channels
            footprint = len(instantiated_channels)

        if footprint > 0 and self.address + footprint - 1 > 512:
            raise ValueError(
                f"Device footprint ({footprint}) exceeds DMX 512 "
                f"from address {self.address}."
            )

        self._old_device_dict = dev.to_dict()
        self._overwritten_devices = {}

        collisions = (
            patch.check_collision(
                self.universe,
                self.address,
                footprint,
                ignore_device_id=self.device_id,
            )
            if footprint > 0
            else []
        )
        if collisions:
            if not self.force:
                c = collisions[0]
                raise PatchCollisionError(
                    universe=c[0],
                    address=c[1],
                    colliding_device_id=c[2],
                    new_device_id=self.device_id,
                )
            for c_univ, c_addr, occ_id in collisions:
                if occ_id not in self._overwritten_devices:
                    occ_dev = patch.get_device(occ_id)
                    if occ_dev is not None:
                        self._overwritten_devices[occ_id] = occ_dev.to_dict()
                patch.unpatch_address(c_univ, c_addr)

        moved = LightingDevice.from_dict(self._old_device_dict)
        if instantiated_channels is not None:
            moved.channels = instantiated_channels
            if moved.curve_id > 0:
                moved.set_curve_id(moved.curve_id)
        else:
            for idx, ch in enumerate(moved.channels):
                ch.universe = self.universe
                ch.address = self.address + idx

        patch.unpatch_device(self.device_id)
        patch.restore_device(moved)
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        """Restore the moved device and any overwritten devices."""
        patch = self.app.lightshow.patch
        patch.unpatch_device(self.device_id)
        if self._old_device_dict is not None:
            patch.restore_device(LightingDevice.from_dict(self._old_device_dict))
        for occ_dict in self._overwritten_devices.values():
            patch.restore_device(LightingDevice.from_dict(occ_dict))
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        """Re-apply the address move."""
        self.execute()

    def get_history_details(self) -> str:
        """Return moved channel and target DMX address."""
        return f"Ch {self.device_id} → {self.universe}/{self.address}"


class PatchSetDeviceNotesAction(Action):
    """Action to set the notes of a patched lighting device."""

    name = "patch.set_device_notes"
    history_label = _("Edit device notes")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.notes: str = ""
        self.old_notes: str = ""

    def configure(self, device_id: int, notes: str) -> None:
        """Configure the action with the device ID and new notes."""
        self.device_id = int(device_id)
        self.notes = str(notes)

    def _apply_notes(self, notes: str) -> None:
        dev = self.app.lightshow.patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        dev.notes = notes
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def execute(self) -> None:
        """Execute the notes update and save previous notes for undo."""
        dev = self.app.lightshow.patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        self.old_notes = dev.notes
        self._apply_notes(self.notes)

    def undo(self) -> None:
        """Restore the previous device notes."""
        self._apply_notes(self.old_notes)

    def redo(self) -> None:
        """Re-apply the new device notes."""
        self._apply_notes(self.notes)

    def get_history_details(self) -> str:
        """Return channel ID for notes edit."""
        return f"Ch {self.device_id} notes"


class PatchSetDevicePanTiltOptionsAction(Action):
    """Action to set Invert Pan / Invert Tilt / Swap Pan-Tilt on a device."""

    name = "patch.set_device_pan_tilt_options"
    history_label = _("Set Pan/Tilt patch options")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 1
        self.invert_pan: bool | None = None
        self.invert_tilt: bool | None = None
        self.swap_pan_tilt: bool | None = None
        self._old_state: tuple[bool, bool, bool] = (False, False, False)

    def configure(
        self,
        device_id: int,
        *,
        invert_pan: bool | None = None,
        invert_tilt: bool | None = None,
        swap_pan_tilt: bool | None = None,
    ) -> None:
        """Configure target device and Pan/Tilt option overrides."""
        self.device_id = int(device_id)
        self.invert_pan = bool(invert_pan) if invert_pan is not None else None
        self.invert_tilt = bool(invert_tilt) if invert_tilt is not None else None
        self.swap_pan_tilt = bool(swap_pan_tilt) if swap_pan_tilt is not None else None

    def _apply_options(
        self,
        invert_pan: bool | None,
        invert_tilt: bool | None,
        swap_pan_tilt: bool | None,
    ) -> None:
        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        dev.set_pan_tilt_options(
            invert_pan=invert_pan,
            invert_tilt=invert_tilt,
            swap_pan_tilt=swap_pan_tilt,
        )
        patch.invalidate_cache()
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")
        if hasattr(self.app, "backend") and self.app.backend:
            self.app.backend.dmx.set_levels()

    def execute(self) -> None:
        """Snapshot current Pan/Tilt flags and apply new ones."""
        dev = self.app.lightshow.patch.get_device(self.device_id)
        if dev is None:
            raise ValueError(f"Device {self.device_id} is not patched.")
        self._old_state = (
            dev.is_pan_inverted,
            dev.is_tilt_inverted,
            dev.swap_pan_tilt,
        )
        self._apply_options(self.invert_pan, self.invert_tilt, self.swap_pan_tilt)

    def undo(self) -> None:
        """Restore previous Pan/Tilt flags."""
        old_p, old_t, old_s = self._old_state
        self._apply_options(
            old_p if self.invert_pan is not None else None,
            old_t if self.invert_tilt is not None else None,
            old_s if self.swap_pan_tilt is not None else None,
        )

    def redo(self) -> None:
        """Re-apply configured Pan/Tilt flags."""
        self._apply_options(self.invert_pan, self.invert_tilt, self.swap_pan_tilt)


def plan_batch_patch(  # pylint: disable=too-many-arguments, too-many-positional-arguments
    start_device_id: int,
    quantity: int,
    footprint: int,
    universe: int,
    start_address: int,
    offset: int,
    label: str = "",
) -> list[tuple[int, int, int, str]]:
    """Compute ``(device_id, universe, address, item_label)`` tuples for a batch patch.

    Follows console patch-offset convention: ``offset`` is the total DMX step
    between consecutive fixture start addresses (min = ``footprint``).
    When ``address + footprint - 1 > 512``, wraps to ``universe + 1, address 1``.
    When ``universe <= 0`` or ``start_address <= 0``, returns unpatched entries.
    """
    qty = max(1, int(quantity))
    fp = max(1, int(footprint))
    step = max(fp, int(offset)) if int(offset) > 0 else fp
    unpatched = universe <= 0 or start_address <= 0
    cur_u = int(universe)
    cur_a = int(start_address)
    base_lbl = label.strip()
    plan: list[tuple[int, int, int, str]] = []

    for i in range(qty):
        dev_id = int(start_device_id) + i
        item_lbl = f"{base_lbl} {i + 1}" if (base_lbl and qty > 1) else base_lbl
        if unpatched:
            plan.append((dev_id, 0, 0, item_lbl))
        else:
            if cur_a + fp - 1 > 512:
                cur_u += 1
                cur_a = 1
            plan.append((dev_id, cur_u, cur_a, item_lbl))
            cur_a += step
    return plan


class PatchDevicesBatchAction(Action):  # pylint: disable=too-many-instance-attributes
    """Atomic undoable action to patch multiple identical fixtures with DMX offset."""

    name = "patch.devices_batch"
    history_label = _("Patch devices")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.start_device_id: int = 1
        self.quantity: int = 1
        self.fixture_def: typing.Optional[FixtureDefinition] = None
        self.universe: int = 1
        self.address: int = 1
        self.offset: int = 1
        self.mode_name: typing.Optional[str] = None
        self.label: str = ""
        self.curve_id: int = 0
        self.force: bool = False
        self._created_ids: list[int] = []
        self._saved_devices: dict[int, dict[str, typing.Any]] = {}

    def configure(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        start_device_id: int,
        quantity: int,
        fixture_def: FixtureDefinition,
        universe: int,
        address: int,
        offset: int = 0,
        mode_name: typing.Optional[str] = None,
        label: str = "",
        curve_id: int = 0,
        force: bool = False,
    ) -> None:
        """Configure batch fixture patching parameters."""
        self.start_device_id = int(start_device_id)
        self.quantity = max(1, int(quantity))
        self.fixture_def = fixture_def
        self.universe = int(universe)
        self.address = int(address)
        self.offset = int(offset)
        self.mode_name = mode_name
        self.label = label
        self.curve_id = int(curve_id)
        self.force = bool(force)

    def _build_plan(self) -> list[tuple[int, int, int, str]]:
        if self.fixture_def is None:
            return []
        mode = (
            self.fixture_def.get_mode(self.mode_name)
            if self.mode_name
            else self.fixture_def.default_mode()
        )
        return plan_batch_patch(
            start_device_id=self.start_device_id,
            quantity=self.quantity,
            footprint=mode.footprint(),
            universe=self.universe,
            start_address=self.address,
            offset=self.offset,
            label=self.label,
        )

    def execute(self) -> None:
        """Patch all planned devices in one atomic undoable step."""
        if self.fixture_def is None:
            return
        patch = self.app.lightshow.patch
        mode = (
            self.fixture_def.get_mode(self.mode_name)
            if self.mode_name
            else self.fixture_def.default_mode()
        )
        fp = mode.footprint()
        plan = self._build_plan()

        self._created_ids = [item[0] for item in plan]
        self._saved_devices = {}

        # Snapshot any existing devices that will be replaced or collided with
        for dev_id, univ, addr, _lbl in plan:
            existing = patch.get_device(dev_id)
            if existing is not None and dev_id not in self._saved_devices:
                self._saved_devices[dev_id] = existing.to_dict()
            if univ > 0 and addr > 0:
                for _cu, _ca, occ_id in patch.check_collision(
                    univ, addr, fp, ignore_device_id=dev_id
                ):
                    occ_dev = patch.get_device(occ_id)
                    if occ_dev is not None and occ_id not in self._saved_devices:
                        self._saved_devices[occ_id] = occ_dev.to_dict()

        for dev_id, univ, addr, item_lbl in plan:
            if univ <= 0 or addr <= 0:
                dev = self.fixture_def.instantiate(
                    fixture_id=dev_id,
                    label=item_lbl or f"{self.fixture_def.model} {dev_id}",
                    universe=1,
                    address=1,
                    mode_name=self.mode_name,
                )
                for ch_obj in dev.channels:
                    ch_obj.universe = 0
                    ch_obj.address = 0
                patch.restore_device(dev)
            else:
                dev = patch.patch_device(
                    device_id=dev_id,
                    fixture_def=self.fixture_def,
                    universe=univ,
                    address=addr,
                    mode_name=self.mode_name,
                    label=item_lbl,
                    force=self.force,
                )
            if self.curve_id > 0:
                dev.set_curve_id(self.curve_id)

        patch.invalidate_cache()
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def undo(self) -> None:
        """Unpatch all devices created by this batch and restore displaced devices."""
        patch = self.app.lightshow.patch
        for dev_id in reversed(self._created_ids):
            patch.unpatch_device(dev_id)
        for dev_dict in self._saved_devices.values():
            patch.restore_device(LightingDevice.from_dict(dev_dict))
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def redo(self) -> None:
        """Re-apply batch device patching."""
        self.execute()

    def get_history_details(self) -> str:
        """Return summary of patched channel range, model, and starting address."""
        model = self.fixture_def.model if self.fixture_def is not None else ""
        end_id = self.start_device_id + self.quantity - 1
        addr_txt = (
            "Unpatched"
            if self.address <= 0 or self.universe <= 0
            else f"{self.universe}/{self.address} (offset {self.offset})"
        )
        return (
            f"{self.quantity}× {model} (#{self.start_device_id}-#{end_id}) → {addr_txt}"
        )


class PatchAddPartAction(Action):
    """Action to add a physical PatchPart (two-fer or multi-dimmer) to a channel."""

    name = "patch.add_part"
    history_label = _("Add Patch Part")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 0
        self.universe: int | None = None
        self.address: int | None = None
        self.curve_id: int | None = None
        self.proportion: float = 1.0
        self.label: str = ""
        self.position: tuple[float, float, float] | None = None
        self.focus_point: tuple[float, float, float] | None = None
        self.orientation: tuple[float, float, float] | None = None
        self.beam_angle: float | None = None
        self.gel: str | None = None
        self.created_part_number: int | None = None

    def configure(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        device_id: int,
        universe: int | None = None,
        address: int | None = None,
        curve_id: int | None = None,
        proportion: float = 1.0,
        label: str = "",
        position: tuple[float, float, float] | None = None,
        focus_point: tuple[float, float, float] | None = None,
        orientation: tuple[float, float, float] | None = None,
        beam_angle: float | None = None,
        gel: str | None = None,
    ) -> None:
        """Configure the PatchPart parameters."""
        self.device_id = int(device_id)
        self.universe = universe
        self.address = address
        self.curve_id = curve_id
        self.proportion = float(proportion)
        self.label = label
        self.position = position
        self.focus_point = focus_point
        self.orientation = orientation
        self.beam_angle = beam_angle
        self.gel = gel
        self.created_part_number = None

    def execute(self) -> object:
        part = self.app.lightshow.patch.add_patch_part(
            self.device_id,
            part_number=self.created_part_number,
            universe=self.universe,
            address=self.address,
            curve_id=self.curve_id,
            proportion=self.proportion,
            label=self.label,
            position=self.position,
            focus_point=self.focus_point,
            orientation=self.orientation,
            beam_angle=self.beam_angle,
            gel=self.gel,
        )
        self.created_part_number = part.part_number
        if self.app.backend is not None:
            self.app.backend.dmx.set_levels()
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")
        return part

    def undo(self) -> None:
        if self.created_part_number is not None:
            self.app.lightshow.patch.remove_patch_part(
                self.device_id, self.created_part_number
            )
            if self.app.backend is not None:
                self.app.backend.dmx.set_levels()
            self.app.lightshow.set_modified()
            self.app.emit("patch.changed")

    def redo(self) -> None:
        self.execute()

    def get_history_details(self) -> str:
        pnum = self.created_part_number or 2
        if self.universe and self.address:
            return f"Ch {self.device_id} Part {pnum} @ {self.universe}.{self.address}"
        return f"Ch {self.device_id} Part {pnum} (Two-fer)"


class PatchRemovePartAction(Action):
    """Action to remove a PatchPart from a channel."""

    name = "patch.remove_part"
    history_label = _("Remove Patch Part")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 0
        self.part_number: int = 2
        self._removed_snapshot: dict[str, typing.Any] | None = None

    def configure(self, device_id: int, part_number: int) -> None:
        """Configure the channel and part number to remove."""
        self.device_id = int(device_id)
        self.part_number = int(part_number)
        self._removed_snapshot = None

    def execute(self) -> bool:
        removed = self.app.lightshow.patch.remove_patch_part(
            self.device_id, self.part_number
        )
        if removed is not None:
            self._removed_snapshot = removed.to_dict()
            if self.app.backend is not None:
                self.app.backend.dmx.set_levels()
            self.app.lightshow.set_modified()
            self.app.emit("patch.changed")
        return removed is not None

    def undo(self) -> None:
        if self._removed_snapshot is None:
            return
        from olc.devices.device import PatchPart  # pylint: disable=import-outside-toplevel

        part = PatchPart.from_dict(self._removed_snapshot)
        dev = self.app.lightshow.patch.get_device(self.device_id)
        if dev is not None:
            dev.parts.append(part)
            dev.parts.sort(key=lambda p: p.part_number)
            self.app.lightshow.patch._register_device_in_grid(dev)  # pylint: disable=protected-access
            if self.app.backend is not None:
                self.app.backend.dmx.set_levels()
            self.app.lightshow.set_modified()
            self.app.emit("patch.changed")

    def redo(self) -> None:
        self.execute()

    def get_history_details(self) -> str:
        return f"Ch {self.device_id} Part {self.part_number}"


class PatchUpdatePartAction(Action):
    """Action to update fields of a PatchPart (address, curve, 3D, gel, notes)."""

    name = "patch.update_part"
    history_label = _("Update Patch Part")
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.device_id: int = 0
        self.part_number: int = 2
        self.updates: dict[str, typing.Any] = {}
        self._prev_snapshot: dict[str, typing.Any] | None = None

    def configure(
        self,
        device_id: int,
        part_number: int,
        updates: dict[str, typing.Any] | None = None,
        commit: bool = True,
    ) -> None:
        """Configure the target part and field updates."""
        self.device_id = int(device_id)
        self.part_number = int(part_number)
        self.updates = dict(updates) if updates is not None else {}
        self.can_undo = bool(commit)
        self._prev_snapshot = None

    def _apply_snapshot(self, snap: dict[str, typing.Any]) -> None:
        from olc.devices.device import PatchPart  # pylint: disable=import-outside-toplevel

        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            return
        patch.remove_patch_part(self.device_id, self.part_number)
        restored = PatchPart.from_dict(snap)
        dev.parts.append(restored)
        dev.parts.sort(key=lambda p: p.part_number)
        patch._register_device_in_grid(dev)  # pylint: disable=protected-access
        if self.app.backend is not None:
            self.app.backend.dmx.set_levels()
        self.app.lightshow.set_modified()
        self.app.emit("patch.changed")

    def execute(self) -> bool:
        from olc.devices.device import (  # pylint: disable=import-outside-toplevel
            normalize_accessories,
            normalize_shutters,
        )

        patch = self.app.lightshow.patch
        dev = patch.get_device(self.device_id)
        if dev is None:
            return False
        part = dev.get_part(self.part_number)
        if part is None:
            return False
        if self._prev_snapshot is None:
            self._prev_snapshot = part.to_dict()

        addr_changed = "universe" in self.updates or "address" in self.updates
        if addr_changed:
            # Free old grid slots before validating new address
            for pu, pa, _ch in patch._part_channel_addresses(dev, part):  # pylint: disable=protected-access
                patch._address_param_cache.pop((pu, pa), None)  # pylint: disable=protected-access
                if pu in patch._grid and patch._grid[pu][pa - 1] == self.device_id:  # pylint: disable=protected-access
                    patch._grid[pu][pa - 1] = 0  # pylint: disable=protected-access
            new_u = self.updates.get("universe", part.universe)
            new_a = self.updates.get("address", part.address)
            if (
                new_u is None
                or new_a is None
                or int(new_u) <= 0
                or int(new_a) <= 0
                or (int(new_u) == dev.universe and int(new_a) == dev.address)
            ):
                part.universe = None
                part.address = None
            else:
                footprint = max(1, len([c for c in dev.channels if c.is_patched]))
                collisions = patch.check_collision(
                    int(new_u), int(new_a), count=footprint, ignore_device_id=None
                )
                if collisions:
                    cu, ca, occ = collisions[0]
                    raise PatchCollisionError(cu, ca, occ, self.device_id)
                part.universe = int(new_u)
                part.address = int(new_a)

        for key, val in self.updates.items():
            if key in ("universe", "address"):
                continue
            if key == "shutters":
                part.shutters = normalize_shutters(val)
            elif key == "accessories":
                part.accessories = normalize_accessories(val)
            elif key == "static_iris":
                part.static_iris = max(5.0, min(100.0, float(val)))
            elif key == "beam_softness":
                part.beam_softness = max(0.0, min(1.0, float(val)))
            elif key == "static_gobo_rotation":
                part.static_gobo_rotation = max(-180.0, min(180.0, float(val)))
            elif key == "curve_id":
                part.curve_id = int(val)
            elif key == "proportion":
                part.proportion = max(0.0, min(1.0, float(val)))
            elif key == "beam_angle":
                part.beam_angle = max(1.0, min(180.0, float(val)))
            elif key == "beam_ratio":
                part.beam_ratio = max(1.0, min(4.0, float(val)))
            elif key == "beam_rotation":
                part.beam_rotation = max(-180.0, min(180.0, float(val)))
            elif key in ("position", "focus_point", "orientation"):
                setattr(part, key, (float(val[0]), float(val[1]), float(val[2])))
            elif hasattr(part, key):
                setattr(part, key, val)

        patch._register_device_in_grid(dev)  # pylint: disable=protected-access
        if (
            addr_changed or "curve_id" in self.updates or "proportion" in self.updates
        ) and self.app.backend is not None:
            self.app.backend.dmx.set_levels()
        if self.can_undo:
            self.app.lightshow.set_modified()
        self.app.emit("patch.changed")
        return True

    def undo(self) -> None:
        if self._prev_snapshot is not None:
            self._apply_snapshot(self._prev_snapshot)

    def redo(self) -> None:
        self.execute()

    def get_history_details(self) -> str:
        return f"Ch {self.device_id} Part {self.part_number}"


__all__ = [
    "PatchAddOutputsAction",
    "PatchAddPartAction",
    "PatchClearAction",
    "PatchDeviceAction",
    "PatchDevicesBatchAction",
    "PatchExchangeFixtureAction",
    "PatchMoveDeviceAddressAction",
    "PatchRemovePartAction",
    "PatchSet1on1Action",
    "PatchSetDeviceCurveAction",
    "PatchSetDeviceGelAction",
    "PatchSetDeviceLabelAction",
    "PatchSetDeviceNotesAction",
    "PatchSetDevicePanTiltOptionsAction",
    "PatchUnpatchBatchAction",
    "PatchUnpatchDeviceAction",
    "PatchUpdatePartAction",
    "plan_batch_patch",
]
