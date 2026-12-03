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
"""Fixture templates: channel definitions, DMX modes, fixture definitions.

Also provides the FixtureLibrary registry.
"""

from __future__ import annotations

import base64
import json
import os
from dataclasses import dataclass, field
from pathlib import Path
from typing import TYPE_CHECKING, Any, Optional

import platformdirs

from .color import FixtureColorProfile
from .device import (
    Channel,
    ChannelRange,
    ChannelType,
    FixtureType,
    LightingDevice,
    MergeMode,
    get_default_merge_mode,
)

if TYPE_CHECKING:
    from .color import ColorMatcher


@dataclass
class ChannelDefinition:  # pylint: disable=too-many-instance-attributes
    """Relative channel template in a DMX mode.

    Uses a relative 0-based offset. The absolute address is determined
    at instantiation time based on the selected patch address.

    fine_offset: Offset of the 16-bit fine channel (None if 8-bit only).
    ranges: Semantic sub-ranges (for multi-function channels).
    """

    channel_type: ChannelType
    offset: int
    label: str = ""
    default_value: int = 0
    highlight_value: Optional[int] = None
    fine_offset: Optional[int] = None
    ultra_fine_offset: Optional[int] = None
    ranges: list[ChannelRange] = field(default_factory=list)
    physical_min: float = 0.0
    physical_max: float = 1.0
    physical_unit: str = ""
    merge_mode: Optional[MergeMode] = None

    def __post_init__(self) -> None:
        self.label = self.label or self.channel_type.value
        if self.merge_mode is None:
            self.merge_mode = get_default_merge_mode(self.channel_type)

    def to_channel(self, universe: int, base_address: int) -> list[Channel]:
        """Instantiate this template into absolute Channel instance(s).

        Returns 2 channels if fine_offset is specified (16-bit coarse + fine),
        or 3 channels if ultra_fine_offset is also specified (24-bit).
        Automatically handles universe overflows when address exceeds 512.
        """

        def resolve(univ: int, addr: int) -> tuple[int, int]:
            """1-based address -> (corrected universe, address 1-512)."""
            if addr > 512:
                univ += (addr - 1) // 512
                addr = ((addr - 1) % 512) + 1
            return univ, addr

        is_24bit = self.ultra_fine_offset is not None
        is_16bit = self.fine_offset is not None and not is_24bit

        if is_24bit:
            coarse_def = (self.default_value >> 16) & 0xFF
            fine_def = (self.default_value >> 8) & 0xFF
            ultra_def = self.default_value & 0xFF
            if self.highlight_value is not None:
                coarse_hl: Optional[int] = (self.highlight_value >> 16) & 0xFF
                fine_hl: Optional[int] = (self.highlight_value >> 8) & 0xFF
                ultra_hl: Optional[int] = self.highlight_value & 0xFF
            else:
                coarse_hl = fine_hl = ultra_hl = None
        elif is_16bit:
            if self.default_value > 255:
                coarse_def = (self.default_value >> 8) & 0xFF
                fine_def = self.default_value & 0xFF
            else:
                coarse_def = self.default_value & 0xFF
                fine_def = 0
            if self.highlight_value is not None:
                if self.highlight_value > 255:
                    coarse_hl = (self.highlight_value >> 8) & 0xFF
                    fine_hl = self.highlight_value & 0xFF
                else:
                    coarse_hl = self.highlight_value & 0xFF
                    fine_hl = 0
            else:
                coarse_hl = fine_hl = None
            ultra_def = 0
            ultra_hl = None
        else:
            coarse_def = self.default_value & 0xFF
            fine_def = 0
            ultra_def = 0
            coarse_hl = (
                self.highlight_value & 0xFF
                if self.highlight_value is not None
                else None
            )
            fine_hl = None
            ultra_hl = None

        u, a = resolve(universe, base_address + self.offset)
        channels = [
            Channel(
                channel_type=self.channel_type,
                universe=u,
                address=a,
                value=coarse_def,
                default_value=coarse_def,
                highlight_value=coarse_hl,
                label=self.label,
                ranges=list(self.ranges),
                physical_min=self.physical_min,
                physical_max=self.physical_max,
                physical_unit=self.physical_unit,
                merge_mode=self.merge_mode,
            )
        ]

        if self.fine_offset is not None:
            uf, af = resolve(universe, base_address + self.fine_offset)
            channels.append(
                Channel(
                    channel_type=self.channel_type,
                    universe=uf,
                    address=af,
                    value=fine_def,
                    default_value=fine_def,
                    highlight_value=fine_hl,
                    fine=True,
                    label=f"{self.label}_fine",
                    physical_min=self.physical_min,
                    physical_max=self.physical_max,
                    physical_unit=self.physical_unit,
                    merge_mode=self.merge_mode,
                )
            )

        if self.ultra_fine_offset is not None:
            uu, au = resolve(universe, base_address + self.ultra_fine_offset)
            channels.append(
                Channel(
                    channel_type=self.channel_type,
                    universe=uu,
                    address=au,
                    value=ultra_def,
                    default_value=ultra_def,
                    highlight_value=ultra_hl,
                    fine=False,
                    ultra_fine=True,
                    label=f"{self.label}_ultra_fine",
                    physical_min=self.physical_min,
                    physical_max=self.physical_max,
                    physical_unit=self.physical_unit,
                    merge_mode=self.merge_mode,
                )
            )

        return channels

    def to_dict(self) -> dict[str, Any]:
        """Serialize ChannelDefinition to dictionary."""
        return {
            "channel_type": self.channel_type.value,
            "offset": self.offset,
            "label": self.label,
            "default_value": self.default_value,
            "highlight_value": self.highlight_value,
            "fine_offset": self.fine_offset,
            "ultra_fine_offset": self.ultra_fine_offset,
            "physical_min": self.physical_min,
            "physical_max": self.physical_max,
            "physical_unit": self.physical_unit,
            "merge_mode": self.merge_mode.value if self.merge_mode else "htp",
            "ranges": [r.to_dict() for r in self.ranges],
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> ChannelDefinition:
        """Deserialize ChannelDefinition from dictionary."""
        ctype = ChannelType(data["channel_type"])
        mm = (
            MergeMode(data["merge_mode"])
            if "merge_mode" in data
            else get_default_merge_mode(ctype)
        )
        return cls(
            channel_type=ctype,
            offset=int(data["offset"]),
            label=str(data.get("label", "")),
            default_value=int(data.get("default_value", 0)),
            highlight_value=(
                int(data["highlight_value"])
                if data.get("highlight_value") is not None
                else None
            ),
            fine_offset=(
                int(data["fine_offset"])
                if data.get("fine_offset") is not None
                else None
            ),
            ultra_fine_offset=(
                int(data["ultra_fine_offset"])
                if data.get("ultra_fine_offset") is not None
                else None
            ),
            ranges=[ChannelRange.from_dict(r) for r in data.get("ranges", [])],
            physical_min=float(data.get("physical_min", 0.0)),
            physical_max=float(data.get("physical_max", 1.0)),
            physical_unit=str(data.get("physical_unit", "")),
            merge_mode=mm,
        )


@dataclass
class DmxModeDefinition:
    """A specific DMX mode of a fixture (e.g. 'Basic 8ch', 'Extended 16ch')."""

    name: str
    channel_defs: list[ChannelDefinition] = field(default_factory=list)
    description: str = ""

    def channel_count(self) -> int:
        """Total number of channels including fine and ultra-fine channels."""
        count = len(self.channel_defs)
        count += sum(1 for cd in self.channel_defs if cd.fine_offset is not None)
        count += sum(1 for cd in self.channel_defs if cd.ultra_fine_offset is not None)
        return count

    def footprint(self) -> int:
        """Footprint: highest offset + 1 (including fine and ultra-fine channels)."""
        offsets = [cd.offset for cd in self.channel_defs]
        offsets += [
            cd.fine_offset for cd in self.channel_defs if cd.fine_offset is not None
        ]
        offsets += [
            cd.ultra_fine_offset
            for cd in self.channel_defs
            if cd.ultra_fine_offset is not None
        ]
        return max(offsets) + 1 if offsets else 0

    def to_dict(self) -> dict[str, Any]:
        """Serialize DmxModeDefinition to dictionary."""
        return {
            "name": self.name,
            "description": self.description,
            "channel_defs": [cd.to_dict() for cd in self.channel_defs],
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> DmxModeDefinition:
        """Deserialize DmxModeDefinition from dictionary."""
        return cls(
            name=str(data["name"]),
            description=str(data.get("description", "")),
            channel_defs=[
                ChannelDefinition.from_dict(cd) for cd in data.get("channel_defs", [])
            ],
        )

    def __repr__(self) -> str:
        return f"<DmxMode '{self.name}' {self.channel_count()}ch>"


class FixtureDefinition:  # pylint: disable=too-many-instance-attributes
    """Complete specification of a lighting fixture model."""

    def __init__(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        manufacturer: str,
        model: str,
        fixture_type: FixtureType = FixtureType.GENERIC,
        dmx_modes: Optional[list[DmxModeDefinition]] = None,
        color_profile: Optional[FixtureColorProfile] = None,
        gdtf_id: str = "",
        gdtf_path: str = "",
        gdtf_rid: int = 0,
        gdtf_revision_date: int = 0,
        gdtf_revision_text: str = "",
        thumbnail: Optional[bytes] = None,
        notes: str = "",
        is_builtin: bool = False,
        default_beam_angle: float = 25.0,
        default_beam_ratio: float = 1.0,
        beam_angle_min: float | None = None,
        beam_angle_max: float | None = None,
        luminous_flux: float | None = None,
    ) -> None:
        self.manufacturer = manufacturer
        self.model = model
        self.fixture_type = fixture_type
        self.dmx_modes: list[DmxModeDefinition] = dmx_modes or []
        self.color_profile = color_profile
        self.gdtf_id = gdtf_id
        self.gdtf_path = gdtf_path
        self.gdtf_rid = int(gdtf_rid or 0)
        self.gdtf_revision_date = int(gdtf_revision_date or 0)
        self.gdtf_revision_text = str(gdtf_revision_text or "")
        self.thumbnail = thumbnail
        self.notes = notes
        self.is_builtin = bool(is_builtin)
        self.default_beam_angle = max(1.0, min(180.0, float(default_beam_angle)))
        self.default_beam_ratio = max(1.0, min(4.0, float(default_beam_ratio)))
        self.beam_angle_min: float | None = (
            max(1.0, min(180.0, float(beam_angle_min)))
            if beam_angle_min is not None
            else None
        )
        self.beam_angle_max: float | None = (
            max(1.0, min(180.0, float(beam_angle_max)))
            if beam_angle_max is not None
            else None
        )
        self.luminous_flux: float | None = (
            max(0.0, float(luminous_flux)) if luminous_flux is not None else None
        )

    @property
    def full_name(self) -> str:
        """Return 'Manufacturer Model'."""
        return f"{self.manufacturer} {self.model}".strip()

    def get_mode(self, name: str) -> DmxModeDefinition:
        """Get DMX mode by name."""
        for m in self.dmx_modes:
            if m.name == name:
                return m
        available = [m.name for m in self.dmx_modes]
        raise KeyError(f"Mode '{name}' not found. Available modes: {available}")

    def default_mode(self) -> DmxModeDefinition:
        """Get the default (first) DMX mode."""
        if not self.dmx_modes:
            raise ValueError(f"No DMX modes defined for '{self.full_name}'")
        return self.dmx_modes[0]

    def mode_names(self) -> list[str]:
        """List all available DMX mode names."""
        return [m.name for m in self.dmx_modes]

    def instantiate(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        fixture_id: int,
        label: str,
        universe: int,
        address: int,
        mode_name: Optional[str] = None,
        group: str = "",
    ) -> LightingDevice:
        """Instantiate a patched LightingDevice from this definition."""
        mode = self.get_mode(mode_name) if mode_name else self.default_mode()

        channels: list[Channel] = []
        for ch_def in mode.channel_defs:
            channels.extend(ch_def.to_channel(universe, address))

        return LightingDevice(
            fixture_id=fixture_id,
            label=label,
            fixture_type=self.fixture_type,
            channels=channels,
            group=group,
            notes=f"{self.full_name} — {mode.name}",
            color_profile=self.color_profile,
            manufacturer=self.manufacturer,
            model=self.model,
            mode_name=mode.name,
            gdtf_id=self.gdtf_id,
            beam_angle=self.default_beam_angle,
            beam_angle_min=self.beam_angle_min,
            beam_angle_max=self.beam_angle_max,
            luminous_flux=self.luminous_flux,
            beam_ratio=self.default_beam_ratio,
        )

    def to_dict(self) -> dict[str, Any]:
        """Serialize FixtureDefinition to dictionary."""
        result: dict[str, Any] = {
            "manufacturer": self.manufacturer,
            "model": self.model,
            "fixture_type": self.fixture_type.value,
            "gdtf_id": self.gdtf_id,
            "notes": self.notes,
            "is_builtin": self.is_builtin,
            "dmx_modes": [m.to_dict() for m in self.dmx_modes],
        }
        if self.gdtf_path:
            result["gdtf_path"] = self.gdtf_path
        if self.gdtf_rid:
            result["gdtf_rid"] = self.gdtf_rid
        if self.gdtf_revision_date:
            result["gdtf_revision_date"] = self.gdtf_revision_date
        if self.gdtf_revision_text:
            result["gdtf_revision_text"] = self.gdtf_revision_text
        if self.color_profile is not None:
            result["color_profile"] = self.color_profile.to_dict()
        if self.thumbnail is not None:
            result["thumbnail"] = base64.b64encode(self.thumbnail).decode("ascii")
        return result

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> FixtureDefinition:
        """Deserialize FixtureDefinition from dictionary."""
        color_prof_data = data.get("color_profile")
        color_profile = (
            FixtureColorProfile.from_dict(color_prof_data)
            if isinstance(color_prof_data, dict)
            else None
        )
        thumb_str = data.get("thumbnail")
        thumbnail = (
            base64.b64decode(thumb_str.encode("ascii"))
            if isinstance(thumb_str, str) and thumb_str
            else None
        )
        return cls(
            manufacturer=str(data["manufacturer"]),
            model=str(data["model"]),
            fixture_type=FixtureType(data.get("fixture_type", "generic")),
            dmx_modes=[
                DmxModeDefinition.from_dict(md) for md in data.get("dmx_modes", [])
            ],
            color_profile=color_profile,
            gdtf_id=str(data.get("gdtf_id", "")),
            gdtf_path=str(data.get("gdtf_path", "")),
            gdtf_rid=int(data.get("gdtf_rid", 0) or 0),
            gdtf_revision_date=int(data.get("gdtf_revision_date", 0) or 0),
            gdtf_revision_text=str(data.get("gdtf_revision_text", "")),
            thumbnail=thumbnail,
            notes=str(data.get("notes", "")),
            is_builtin=bool(data.get("is_builtin", False)),
        )

    def clone(
        self,
        new_manufacturer: Optional[str] = None,
        new_model: Optional[str] = None,
    ) -> FixtureDefinition:
        """Create a deep clone with is_builtin=False."""
        data = self.to_dict()
        if new_manufacturer is not None:
            data["manufacturer"] = str(new_manufacturer).strip()
        if new_model is not None:
            data["model"] = str(new_model).strip()
        data["is_builtin"] = False
        return FixtureDefinition.from_dict(data)

    @property
    def has_color_profile(self) -> bool:
        """True if colorimetric profile is available."""
        return self.color_profile is not None

    def get_color_matcher(self) -> Optional[ColorMatcher]:
        """Return a ColorMatcher pre-configured for this fixture."""
        if self.color_profile is None:
            return None
        from .color import ColorMatcher  # pylint: disable=import-outside-toplevel

        return ColorMatcher([self.color_profile])

    def __repr__(self) -> str:
        modes = ", ".join(f"'{m.name}'" for m in self.dmx_modes)
        color = " +color" if self.has_color_profile else ""
        return f"<FixtureDefinition '{self.full_name}' modes=[{modes}]{color}>"


class FixtureLibrary:
    """Registry of FixtureDefinition templates indexed by manufacturer and model."""

    def __init__(self) -> None:
        self._definitions: dict[str, FixtureDefinition] = {}

    @staticmethod
    def _key(manufacturer: str, model: str) -> str:
        return f"{manufacturer.lower()}::{model.lower()}"

    def register(self, defn: FixtureDefinition) -> FixtureDefinition:
        """Register a fixture definition."""
        self._definitions[self._key(defn.manufacturer, defn.model)] = defn
        return defn

    def get(self, manufacturer: str, model: str) -> FixtureDefinition:
        """Get fixture definition by exact manufacturer and model name."""
        key = self._key(manufacturer, model)
        if key not in self._definitions:
            raise KeyError(f"'{manufacturer} {model}' not found in fixture library.")
        return self._definitions[key]

    def search(self, query: str) -> list[FixtureDefinition]:
        """Search definitions by substring in manufacturer or model."""
        q = query.lower()
        return [
            d
            for d in self._definitions.values()
            if q in d.manufacturer.lower() or q in d.model.lower()
        ]

    def instantiate(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        manufacturer: str,
        model: str,
        fixture_id: int,
        label: str,
        universe: int,
        address: int,
        mode_name: Optional[str] = None,
        group: str = "",
    ) -> LightingDevice:
        """Lookup definition and instantiate directly."""
        return self.get(manufacturer, model).instantiate(
            fixture_id, label, universe, address, mode_name, group
        )

    def color_matcher(self) -> ColorMatcher:
        """Return ColorMatcher for all registered fixtures with color profiles."""
        from .color import ColorMatcher  # pylint: disable=import-outside-toplevel

        profiles = [
            d.color_profile
            for d in self._definitions.values()
            if d.color_profile is not None
        ]
        return ColorMatcher(profiles)

    def keys(self) -> list[str]:
        """Return 'Manufacturer:Model' display keys for all registered definitions."""
        return [f"{d.manufacturer}:{d.model}" for d in self._definitions.values()]

    def get_by_key(self, key: str) -> Optional[FixtureDefinition]:
        """Lookup a fixture definition by 'Manufacturer:Model' or key string."""
        if "::" in key:
            parts = key.split("::", 1)
            return self._definitions.get(self._key(parts[0], parts[1]))
        if ":" in key:
            parts = key.split(":", 1)
            return self._definitions.get(self._key(parts[0], parts[1]))
        for d in self._definitions.values():
            if (
                d.full_name.lower() == key.strip().lower()
                or d.model.lower() == key.strip().lower()
            ):
                return d
        return None

    def unregister(self, manufacturer: str, model: str) -> Optional[FixtureDefinition]:
        """Unregister a fixture definition. Raises ValueError if it is built-in."""
        key = self._key(manufacturer, model)
        defn = self._definitions.get(key)
        if defn is None:
            return None
        if defn.is_builtin:
            raise ValueError(
                f"Cannot delete built-in fixture definition '{defn.full_name}'."
            )
        return self._definitions.pop(key, None)

    def all(self) -> list[FixtureDefinition]:
        """Return all registered fixture definitions."""
        return list(self._definitions.values())

    def __len__(self) -> int:
        return len(self._definitions)

    def __repr__(self) -> str:
        return f"<FixtureLibrary {len(self)} fixtures>"


def get_user_fixtures_dir() -> Path:
    """Return the directory path for local user fixtures (XDG data dir)."""
    env_dir = os.environ.get("OLC_USER_FIXTURES_DIR")
    if env_dir:
        return Path(env_dir)
    return Path(platformdirs.user_data_dir("olc")) / "fixtures"


def _fixture_filename(manufacturer: str, model: str) -> str:
    """Generate safe filename for a fixture definition."""
    clean_m = "".join(
        c if c.isalnum() or c in ("-", "_") else "_" for c in manufacturer
    )
    clean_mod = "".join(c if c.isalnum() or c in ("-", "_") else "_" for c in model)
    return f"{clean_m}__{clean_mod}.json"


def save_user_fixture(defn: FixtureDefinition) -> Optional[Path]:
    """Save a user fixture definition to local disk. Built-in fixtures are ignored."""
    if defn.is_builtin:
        return None
    try:
        fixtures_dir = get_user_fixtures_dir()
        fixtures_dir.mkdir(parents=True, exist_ok=True)
        file_path = fixtures_dir / _fixture_filename(defn.manufacturer, defn.model)
        with open(file_path, "w", encoding="utf-8") as f:
            json.dump(defn.to_dict(), f, indent=2)
        return file_path
    except OSError:
        return None


def delete_user_fixture(manufacturer: str, model: str) -> bool:
    """Delete a user fixture file from local disk."""
    try:
        fixtures_dir = get_user_fixtures_dir()
        file_path = fixtures_dir / _fixture_filename(manufacturer, model)
        if file_path.exists():
            file_path.unlink()
            return True
        return False
    except OSError:
        return False


def load_user_fixtures(library: FixtureLibrary) -> int:
    """Load all saved user fixtures from the local user fixtures directory."""
    fixtures_dir = get_user_fixtures_dir()
    if not fixtures_dir.exists() or not fixtures_dir.is_dir():
        return 0
    loaded = 0
    try:
        for file_path in fixtures_dir.glob("*.json"):
            try:
                with open(file_path, "r", encoding="utf-8") as f:
                    data = json.load(f)
                data["is_builtin"] = False
                fdef = FixtureDefinition.from_dict(data)
                library.register(fdef)
                loaded += 1
            except Exception:
                continue
    except OSError:
        pass
    return loaded
