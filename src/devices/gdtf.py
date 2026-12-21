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
"""GDTF (General Device Type Format, DIN SPEC 15800) import adapter."""

from __future__ import annotations

import base64
import datetime
import os
import re
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from typing import Any, Optional

from .color import FixtureColorProfile, extract_color_profile
from .device import ChannelRange, ChannelType, FixtureType
from .fixture import ChannelDefinition, DmxModeDefinition, FixtureDefinition
from .gobo import GoboAsset, resolve_builtin_gobo

try:
    import pygdtf

    HAS_PYGDTF = True
except ImportError:
    pygdtf = None  # type: ignore[assignment]
    HAS_PYGDTF = False

GDTF_ATTRIBUTE_MAP: dict[str, ChannelType] = {
    "Dimmer": ChannelType.INTENSITY,
    "Shutter1": ChannelType.STROBE,
    "Shutter1Strobe": ChannelType.STROBE,
    "Shutter1StrobePulse": ChannelType.STROBE,
    "Shutter1StrobeRandom": ChannelType.STROBE,
    "StrobeRate": ChannelType.STROBE,
    "StrobeDuration": ChannelType.STROBE_DURATION,
    "Shutter2": ChannelType.STROBE,
    "Pan": ChannelType.PAN,
    "Tilt": ChannelType.TILT,
    "ColorAdd_R": ChannelType.RED,
    "ColorRGB_Red": ChannelType.RED,
    "ColorAdd_RY": ChannelType.RED,
    "ColorAdd_G": ChannelType.GREEN,
    "ColorRGB_Green": ChannelType.GREEN,
    "ColorAdd_B": ChannelType.BLUE,
    "ColorRGB_Blue": ChannelType.BLUE,
    "ColorAdd_W": ChannelType.WHITE,
    "ColorAdd_WW": ChannelType.WHITE,
    "ColorAdd_CW": ChannelType.WHITE,
    "ColorAdd_A": ChannelType.AMBER,
    "ColorAdd_GY": ChannelType.LIME,
    "ColorAdd_L": ChannelType.LIME,
    "ColorAdd_C": ChannelType.CYAN,
    "ColorSub_C": ChannelType.CYAN,
    "ColorAdd_BC": ChannelType.INDIGO,
    "ColorAdd_M": ChannelType.MAGENTA,
    "ColorSub_M": ChannelType.MAGENTA,
    "ColorAdd_Y": ChannelType.YELLOW,
    "ColorSub_Y": ChannelType.YELLOW,
    "ColorAdd_UV": ChannelType.GENERIC,
    "Color1": ChannelType.COLOR_WHEEL,
    "Color1WheelSpin": ChannelType.COLOR_WHEEL,
    "Color2": ChannelType.COLOR_WHEEL,
    "Gobo1": ChannelType.GOBO_WHEEL,
    "Gobo1SelectShake": ChannelType.GOBO_WHEEL,
    "Gobo1SelectSpin": ChannelType.GOBO_WHEEL,
    "Gobo1WheelSpin": ChannelType.GOBO_WHEEL,
    "Gobo1WheelIndex": ChannelType.GOBO_WHEEL,
    "Gobo1WheelAudio": ChannelType.GOBO_WHEEL,
    "Gobo1WheelRandom": ChannelType.GOBO_WHEEL,
    "Gobo2": ChannelType.GOBO_WHEEL,
    "Gobo2SelectShake": ChannelType.GOBO_WHEEL,
    "Gobo2SelectSpin": ChannelType.GOBO_WHEEL,
    "Gobo2WheelSpin": ChannelType.GOBO_WHEEL,
    "Gobo2WheelIndex": ChannelType.GOBO_WHEEL,
    "Gobo2WheelAudio": ChannelType.GOBO_WHEEL,
    "Gobo2WheelRandom": ChannelType.GOBO_WHEEL,
    "Gobo3": ChannelType.GOBO_WHEEL,
    "Gobo3SelectShake": ChannelType.GOBO_WHEEL,
    "Gobo3SelectSpin": ChannelType.GOBO_WHEEL,
    "Gobo3WheelSpin": ChannelType.GOBO_WHEEL,
    "Gobo3WheelIndex": ChannelType.GOBO_WHEEL,
    "Gobo3WheelAudio": ChannelType.GOBO_WHEEL,
    "Gobo3WheelRandom": ChannelType.GOBO_WHEEL,
    "Zoom": ChannelType.ZOOM,
    "Focus1": ChannelType.FOCUS,
    "Iris": ChannelType.IRIS,
    "Prism1": ChannelType.PRISM,
    "Frost": ChannelType.FROST,
    "Frost1": ChannelType.FROST,
    "Frost2": ChannelType.FROST,
    "Control": ChannelType.MACRO,
    "Effects1": ChannelType.MACRO,
    "ColorMacro1": ChannelType.MACRO,
    "Reset": ChannelType.RESET,
    "ColorTemperature": ChannelType.COLOR_TEMP,
    "CTC": ChannelType.COLOR_TEMP,
    "CTC1": ChannelType.COLOR_TEMP,
    "CTO": ChannelType.COLOR_TEMP,
    "CTO1": ChannelType.COLOR_TEMP,
}

GDTF_PHYSICAL_DEFAULTS: dict[ChannelType, tuple[float, float, str]] = {
    ChannelType.PAN: (-270.0, 270.0, "deg"),
    ChannelType.TILT: (-135.0, 135.0, "deg"),
    ChannelType.ZOOM: (10.0, 40.0, "deg"),
    ChannelType.STROBE: (1.0, 25.0, "Hz"),
    ChannelType.STROBE_DURATION: (0.007, 0.65, "s"),
    ChannelType.FOCUS: (1.0, 50.0, "m"),
    ChannelType.COLOR_TEMP: (2700.0, 6500.0, "K"),
    ChannelType.INTENSITY: (0.0, 1.0, "%"),
    ChannelType.IRIS: (0.0, 100.0, "%"),
    ChannelType.FROST: (0.0, 100.0, "%"),
}

_FIXTURE_TYPE_KEYWORDS: list[tuple[str, FixtureType]] = [
    ("moving head", FixtureType.MOVING_HEAD),
    ("movinghead", FixtureType.MOVING_HEAD),
    ("spot", FixtureType.MOVING_HEAD),
    ("beam", FixtureType.MOVING_HEAD),
    ("wash", FixtureType.MOVING_HEAD),
    ("led par", FixtureType.LED_PAR),
    ("par", FixtureType.LED_PAR),
    ("strobe", FixtureType.STROBE),
    ("laser", FixtureType.LASER),
    ("dimmer", FixtureType.DIMMER),
]


def _attr_to_channel_type(attr: str) -> ChannelType:
    return GDTF_ATTRIBUTE_MAP.get(attr, ChannelType.GENERIC)


_COLOR_MIX_CHANNEL_TYPES: frozenset[ChannelType] = frozenset(
    {
        ChannelType.RED,
        ChannelType.GREEN,
        ChannelType.BLUE,
        ChannelType.WHITE,
        ChannelType.AMBER,
        ChannelType.CYAN,
        ChannelType.MAGENTA,
        ChannelType.YELLOW,
    }
)


def _infer_fixture_type(
    name: str,
    description: str = "",
    dmx_modes: Optional[list[DmxModeDefinition]] = None,
) -> FixtureType:
    ctypes = (
        {ch.channel_type for m in dmx_modes for ch in m.channel_defs}
        if dmx_modes
        else set()
    )
    if ChannelType.PAN in ctypes or ChannelType.TILT in ctypes:
        return FixtureType.MOVING_HEAD

    text = f"{name} {description}".lower()
    for keyword, ftype in _FIXTURE_TYPE_KEYWORDS:
        if re.search(rf"\b{re.escape(keyword)}\b", text):
            return ftype

    if ctypes:
        if ctypes <= {ChannelType.INTENSITY}:
            return FixtureType.DIMMER
        if ctypes & _COLOR_MIX_CHANNEL_TYPES:
            return FixtureType.LED_PAR
    return FixtureType.GENERIC


def _resolve_physical_bounds(
    ch_type: ChannelType, p_from: object, p_to: object
) -> tuple[float, float, str]:
    def_min, def_max, def_unit = GDTF_PHYSICAL_DEFAULTS.get(ch_type, (0.0, 1.0, ""))
    if isinstance(p_from, (int, float, str)) and isinstance(p_to, (int, float, str)):
        try:
            f_from = float(p_from)
            f_to = float(p_to)
            if (
                ch_type in (ChannelType.PAN, ChannelType.TILT)
                and f_from == 0.0
                and f_to == 1.0
            ):
                return def_min, def_max, def_unit
            if f_from != f_to:
                return f_from, f_to, def_unit
        except (ValueError, TypeError):
            pass
    return def_min, def_max, def_unit


def _resolve_bit_shift(functions: list[dict[str, Any]]) -> int:
    """Determine bit shift needed to downscale GDTF channel functions to 8-bit."""
    max_val = 0
    for cf in functions:
        for key in ("dmx_from", "dmx_to", "default"):
            val = cf.get(key)
            if isinstance(val, int) and val > max_val:
                max_val = val
    if max_val > 0xFFFFFF:
        return 24
    if max_val > 0xFFFF:
        return 16
    if max_val > 0xFF:
        return 8
    return 0


def _normalize_ranges(ranges: list[ChannelRange]) -> list[ChannelRange]:
    """Sort, deduplicate labels, and clamp overlapping ChannelRanges."""
    if not ranges:
        return ranges
    sorted_ranges = sorted(ranges, key=lambda r: (r.value_min, r.value_max))
    normalized: list[ChannelRange] = []
    seen_labels: dict[str, int] = {}
    prev_hi = -1
    for r in sorted_ranges:
        lo = r.value_min
        hi = r.value_max
        if lo <= prev_hi:
            lo = prev_hi + 1
        if lo > hi:
            continue
        snap = max(lo, min(hi, r.snap_value)) if r.snap_value is not None else None
        key = r.label.lower()
        count = seen_labels.get(key, 0) + 1
        seen_labels[key] = count
        label = r.label if count == 1 else f"{r.label} ({count})"
        if (
            lo != r.value_min
            or hi != r.value_max
            or snap != r.snap_value
            or label != r.label
        ):
            normalized.append(
                ChannelRange(
                    label=label,
                    channel_type=r.channel_type,
                    value_min=lo,
                    value_max=hi,
                    snap_value=snap,
                    description=r.description,
                    physical_min=r.physical_min,
                    physical_max=r.physical_max,
                    physical_unit=r.physical_unit,
                    gobo_id=r.gobo_id,
                )
            )
        else:
            normalized.append(r)
        prev_hi = hi
    return normalized


def _extract_gdtf_luminous_flux(gdtf_obj: Any) -> float | None:  # noqa: ANN401
    """Walk GDTF geometry tree and sum positive `<Beam LuminousFlux>` values (lm)."""
    total = 0.0

    def _walk(nodes: Any) -> None:  # noqa: ANN401
        nonlocal total
        if not nodes:
            return
        for node in nodes:
            flux = getattr(node, "luminous_flux", None)
            if flux is not None:
                try:
                    val = float(flux)
                    if val > 0.0:
                        total += val
                except (TypeError, ValueError):
                    pass
            _walk(getattr(node, "geometries", None))

    _walk(getattr(gdtf_obj, "geometries", None))
    return total if total > 0.0 else None


class GdtfImporter:
    """Imports GDTF archives and creates FixtureDefinition instances."""

    def __init__(self) -> None:
        self.last_gobo_assets: dict[str, GoboAsset] = {}
        self._cf_wheel_map: dict[tuple[str, str], str] = {}

    def load(self, path: str | Path) -> FixtureDefinition:
        """Load a .gdtf file from disk."""
        if not HAS_PYGDTF or pygdtf is None:
            raise ImportError(
                "pygdtf is required to import GDTF files. "
                "Install it with 'pip install pygdtf'."
            )
        path = Path(path)
        if not path.exists():
            raise FileNotFoundError(f"GDTF file not found: {path}")
        gdtf_obj = pygdtf.FixtureType(str(path))
        thumbnail = self._read_thumbnail(path)
        self.last_gobo_assets = self._read_wheel_gobos(path, gdtf_obj)
        rev_date, rev_text = read_gdtf_revision_info(path)
        return self._adapt(
            gdtf_obj,
            thumbnail,
            gdtf_path=str(path.resolve()),
            gdtf_revision_date=rev_date,
            gdtf_revision_text=rev_text,
        )

    def load_from_bytes(self, data: bytes) -> FixtureDefinition:
        """Load a .gdtf file from raw bytes."""
        if not HAS_PYGDTF:
            raise ImportError(
                "pygdtf is required to import GDTF files. "
                "Install it with 'pip install pygdtf'."
            )
        with tempfile.NamedTemporaryFile(suffix=".gdtf", delete=False) as f:
            f.write(data)
            tmp_path = f.name
        try:
            defn = self.load(tmp_path)
            defn.gdtf_path = ""
            return defn
        finally:
            if os.path.exists(tmp_path):
                os.unlink(tmp_path)

    def _adapt(
        self,
        gdtf_obj: Any,  # noqa: ANN401
        thumbnail: Optional[bytes],
        *,
        gdtf_path: str = "",
        gdtf_revision_date: int = 0,
        gdtf_revision_text: str = "",
    ) -> FixtureDefinition:
        dmx_modes = [self._adapt_mode(m) for m in getattr(gdtf_obj, "dmx_modes", [])]

        fixture_type = _infer_fixture_type(
            getattr(gdtf_obj, "name", None) or "",
            getattr(gdtf_obj, "description", None) or "",
            dmx_modes=dmx_modes,
        )

        color_profile: Optional[FixtureColorProfile] = None
        try:
            color_profile = extract_color_profile(gdtf_obj)
        except ValueError:
            pass

        luminous_flux = _extract_gdtf_luminous_flux(gdtf_obj)

        return FixtureDefinition(
            manufacturer=getattr(gdtf_obj, "manufacturer", None) or "Unknown",
            model=getattr(gdtf_obj, "name", None) or "Unknown",
            fixture_type=fixture_type,
            dmx_modes=dmx_modes,
            color_profile=color_profile,
            gdtf_id=str(getattr(gdtf_obj, "fixture_type_id", None) or ""),
            gdtf_path=gdtf_path,
            gdtf_revision_date=gdtf_revision_date,
            gdtf_revision_text=gdtf_revision_text,
            thumbnail=thumbnail,
            notes=getattr(gdtf_obj, "description", None) or "",
            luminous_flux=luminous_flux,
        )

    def _adapt_mode(self, mode: Any) -> DmxModeDefinition:  # noqa: ANN401
        channel_defs: list[ChannelDefinition] = []
        self._cf_wheel_map = {}
        dmx_channels = getattr(mode, "dmx_channels", None)
        if dmx_channels is not None:
            try:
                for ch_obj in dmx_channels:
                    for lc in getattr(ch_obj, "logical_channels", []) or []:
                        for cf in getattr(lc, "channel_functions", []) or []:
                            w_ref = getattr(cf, "wheel", None)
                            w_name = str(getattr(w_ref, "str_link", None) or "").strip()
                            if w_name:
                                cf_name = str(getattr(cf, "name", "") or "")
                                cf_attr = str(getattr(cf, "attribute", "") or "")
                                self._cf_wheel_map[(cf_name, cf_attr)] = w_name
                                self._cf_wheel_map.setdefault((cf_attr, ""), w_name)
            except TypeError:
                pass
        if dmx_channels and hasattr(dmx_channels, "as_dict"):
            for ch_dict in dmx_channels.as_dict():
                if ch_dict.get("attribute", "").startswith("+"):
                    continue  # Fine 16-bit channel, handled by coarse offset
                ch_def = self._adapt_channel(ch_dict)
                if ch_def:
                    channel_defs.append(ch_def)
        return DmxModeDefinition(
            name=getattr(mode, "name", None) or "Default", channel_defs=channel_defs
        )

    def _adapt_channel(  # pylint: disable=too-many-locals
        self, ch: dict[str, Any]
    ) -> Optional[ChannelDefinition]:
        attr_name = ch.get("attribute", "NoFeature")
        if attr_name in ("NoFeature", ""):
            return None

        offsets = ch.get("offset")
        if not offsets or offsets[0] is None or offsets[0] <= 0:
            return None
        offset = offsets[0] - 1  # 0-based
        fine_offset = offsets[1] - 1 if len(offsets) > 1 else None
        ultra_fine_offset = offsets[2] - 1 if len(offsets) > 2 else None
        default_val = ch.get("default", 0)
        highlight_val = ch.get("highlight")

        all_functions: list[dict[str, Any]] = []
        for lc in ch.get("logical_channels", []):
            all_functions.extend(lc.get("channel_functions", []))

        real_functions = [
            cf
            for cf in all_functions
            if cf.get("attribute", "NoFeature") not in ("NoFeature", "")
            and not (
                cf.get("dmx_from", 0) == 0
                and cf.get("dmx_to", 0) == 0
                and len(all_functions) > 1
            )
        ]

        target_cf = (
            real_functions[0]
            if real_functions
            else (all_functions[0] if all_functions else {})
        )
        p_from = target_cf.get("physical_from")
        p_to = target_cf.get("physical_to")

        if len(real_functions) <= 1:
            ch_type = _attr_to_channel_type(attr_name)
            phys_min, phys_max, phys_unit = _resolve_physical_bounds(
                ch_type, p_from, p_to
            )
            return ChannelDefinition(
                channel_type=ch_type,
                offset=offset,
                label=attr_name,
                default_value=default_val,
                highlight_value=highlight_val,
                fine_offset=fine_offset,
                ultra_fine_offset=ultra_fine_offset,
                physical_min=phys_min,
                physical_max=phys_max,
                physical_unit=phys_unit,
            )

        bit_shift = _resolve_bit_shift(real_functions)
        raw_ranges: list[ChannelRange] = []
        for cf in real_functions:
            raw_ranges.extend(self._adapt_function_ranges(cf, bit_shift))
        ranges = _normalize_ranges(raw_ranges)
        if not ranges:
            return None

        types = {r.channel_type for r in ranges}
        ch_type = types.pop() if len(types) == 1 else ChannelType.GENERIC
        phys_min, phys_max, phys_unit = _resolve_physical_bounds(ch_type, p_from, p_to)

        return ChannelDefinition(
            channel_type=ch_type,
            offset=offset,
            label=attr_name,
            default_value=default_val,
            highlight_value=highlight_val,
            fine_offset=fine_offset,
            ultra_fine_offset=ultra_fine_offset,
            ranges=ranges,
            physical_min=phys_min,
            physical_max=phys_max,
            physical_unit=phys_unit,
        )

    def _adapt_function(
        self, cf: dict[str, Any], bit_shift: int = 0
    ) -> Optional[ChannelRange]:
        attr = cf.get("attribute", "NoFeature")
        if attr in ("NoFeature", ""):
            return None

        name = cf.get("name") or attr
        raw_from = int(cf.get("dmx_from", 0))
        raw_to = int(cf.get("dmx_to", (256 << bit_shift) - 1))
        raw_default = cf.get("default")
        dmx_from = max(0, min(255, raw_from >> bit_shift))
        dmx_to = max(0, min(255, raw_to >> bit_shift))
        lo, hi = (dmx_from, dmx_to) if dmx_from <= dmx_to else (dmx_to, dmx_from)
        snap = (
            max(lo, min(hi, raw_default >> bit_shift))
            if isinstance(raw_default, int)
            else lo
        )
        ch_type = _attr_to_channel_type(attr)

        p_from = cf.get("physical_from")
        p_to = cf.get("physical_to")
        phys_min, phys_max, phys_unit = _resolve_physical_bounds(ch_type, p_from, p_to)

        snap_names = [cs["name"] for cs in cf.get("channel_sets", []) if cs.get("name")]
        gobo_id = ""
        if ch_type is ChannelType.GOBO_WHEEL:
            gobo_id = self._resolve_cf_gobo_id(cf, name)

        return ChannelRange(
            label=name,
            channel_type=ch_type,
            value_min=lo,
            value_max=hi,
            snap_value=snap,
            description=", ".join(snap_names) if snap_names else name,
            physical_min=phys_min,
            physical_max=phys_max,
            physical_unit=phys_unit,
            gobo_id=gobo_id,
        )

    def _resolve_wheel_name(self, cf: dict[str, Any]) -> str:
        raw_wheel = str(cf.get("wheel") or "").strip()
        if raw_wheel and raw_wheel != "None":
            return raw_wheel
        name = str(cf.get("name") or "")
        attr = str(cf.get("attribute") or "")
        return self._cf_wheel_map.get((name, attr)) or self._cf_wheel_map.get(
            (attr, ""), ""
        )

    def _adapt_function_ranges(
        self, cf: dict[str, Any], bit_shift: int = 0
    ) -> list[ChannelRange]:
        attr = cf.get("attribute", "NoFeature")
        if attr in ("NoFeature", ""):
            return []
        ch_type = _attr_to_channel_type(attr)
        slot_sets = [
            cs for cs in cf.get("channel_sets", []) if cs.get("wheel_slot_index")
        ]
        if ch_type is ChannelType.GOBO_WHEEL and slot_sets:
            wheel = self._resolve_wheel_name(cf)
            p_from = cf.get("physical_from")
            p_to = cf.get("physical_to")
            phys_min, phys_max, phys_unit = _resolve_physical_bounds(
                ch_type, p_from, p_to
            )
            is_shake = "shake" in str(attr).lower()
            out: list[ChannelRange] = []
            for cs in slot_sets:
                slot_idx = int(cs["wheel_slot_index"])
                raw_from = int(cs.get("dmx_from", 0))
                raw_to = int(cs.get("dmx_to", raw_from))
                dmx_from = max(0, min(255, raw_from >> bit_shift))
                dmx_to = max(0, min(255, raw_to >> bit_shift))
                lo, hi = (
                    (dmx_from, dmx_to) if dmx_from <= dmx_to else (dmx_to, dmx_from)
                )
                cs_name = str(cs.get("name") or f"Slot {slot_idx}").strip()
                label = (
                    f"{cs_name} (Shake)"
                    if is_shake and "shake" not in cs_name.lower()
                    else cs_name
                )
                key = f"{wheel}:{slot_idx}"
                if key in self.last_gobo_assets:
                    gobo_id = self.last_gobo_assets[key].gobo_id
                else:
                    gobo_id = resolve_builtin_gobo(cs_name, max(0, slot_idx - 1))
                out.append(
                    ChannelRange(
                        label=label,
                        channel_type=ch_type,
                        value_min=lo,
                        value_max=hi,
                        snap_value=(lo + hi) // 2,
                        description=cs_name,
                        physical_min=phys_min,
                        physical_max=phys_max,
                        physical_unit=phys_unit,
                        gobo_id=gobo_id,
                    )
                )
            return out

        single = self._adapt_function(cf, bit_shift)
        return [single] if single is not None else []

    def _resolve_cf_gobo_id(self, cf: dict[str, Any], fallback_name: str) -> str:
        wheel = self._resolve_wheel_name(cf)
        for cs in cf.get("channel_sets", []):
            slot_idx = cs.get("wheel_slot_index")
            if slot_idx:
                key = f"{wheel}:{slot_idx}"
                if key in self.last_gobo_assets:
                    return self.last_gobo_assets[key].gobo_id
        return resolve_builtin_gobo(fallback_name, 0)

    @staticmethod
    def _read_wheel_gobos(
        gdtf_path: Path,
        gdtf_obj: Any,  # noqa: ANN401
    ) -> dict[str, GoboAsset]:
        assets: dict[str, GoboAsset] = {}
        ft_id = str(getattr(gdtf_obj, "fixture_type_id", None) or gdtf_path.stem)
        try:
            with zipfile.ZipFile(gdtf_path) as zf:
                names = set(zf.namelist())
                for wheel in getattr(gdtf_obj, "wheels", []) or []:
                    w_name = str(getattr(wheel, "name", "") or "")
                    for idx, slot in enumerate(
                        getattr(wheel, "wheel_slots", []) or [], start=1
                    ):
                        raw_media = getattr(slot, "media_file_name", None)
                        if raw_media is None:
                            continue
                        media_name = str(
                            getattr(raw_media, "name", None)
                            if hasattr(raw_media, "name")
                            else raw_media
                        ).strip()
                        if not media_name:
                            continue
                        ext_hint = str(
                            getattr(raw_media, "extension", None) or ""
                        ).strip()
                        exts = [e for e in (ext_hint, "png", "svg", "jpg") if e]
                        for ext in dict.fromkeys(exts):
                            cand = f"wheels/{media_name}.{ext}"
                            if cand in names:
                                gid = f"gdtf:{ft_id}:{media_name}"
                                assets[f"{w_name}:{idx}"] = GoboAsset(
                                    gobo_id=gid,
                                    name=str(getattr(slot, "name", "") or media_name),
                                    data=zf.read(cand),
                                    ext=ext,
                                )
                                break
        except Exception:  # pylint: disable=broad-exception-caught
            pass
        return assets

    @staticmethod
    def _read_thumbnail(gdtf_path: Path) -> Optional[bytes]:
        try:
            with zipfile.ZipFile(gdtf_path) as zf:
                for name in ("thumbnail.png", "thumbnail.svg"):
                    if name in zf.namelist():
                        return zf.read(name)
        except Exception:  # pylint: disable=broad-exception-caught
            pass
        return None


def read_gdtf_revision_info(gdtf_path: str | Path) -> tuple[int, str]:
    """Read the latest ``<Revision Date="..." Text="..."/>`` from a ``.gdtf`` file.

    Returns:
        ``(unix_timestamp, revision_text)``, or ``(0, "")`` if unavailable.
    """
    path = Path(gdtf_path)
    if not path.is_file():
        return (0, "")
    try:
        with zipfile.ZipFile(path) as zf:
            names_lower = {n.lower(): n for n in zf.namelist()}
            desc_name = names_lower.get("description.xml")
            if desc_name is None:
                return (0, "")
            root = ET.fromstring(zf.read(desc_name))
    except (OSError, zipfile.BadZipFile, ET.ParseError):
        return (0, "")

    best_ts = 0
    best_text = ""
    for rev in root.findall(".//Revisions/Revision"):
        raw_date = (rev.get("Date") or "").strip()
        raw_text = (rev.get("Text") or "").strip()
        ts = 0
        if raw_date:
            iso = raw_date[:-1] + "+00:00" if raw_date.endswith("Z") else raw_date
            try:
                dt = datetime.datetime.fromisoformat(iso)
                if dt.tzinfo is None:
                    dt = dt.replace(tzinfo=datetime.timezone.utc)
                ts = int(dt.timestamp())
            except ValueError:
                ts = 0
        if ts >= best_ts:
            best_ts = ts
            if raw_text:
                best_text = raw_text
    return (best_ts, best_text)


def extract_gdtf_geometry_payload(
    gdtf_path: str | Path,
    *,
    quality: str = "standard",
) -> Optional[dict[str, Any]]:
    """Extract description.xml and referenced GLB meshes from a .gdtf archive.

    Args:
        gdtf_path: Path to the .gdtf ZIP archive on disk.
        quality: ``"standard"`` (prefers ``models/gltf/``) or ``"high"``
            (prefers ``models/gltf_high/`` with fallback to ``models/gltf/``).

    Returns:
        Dictionary ``{"ok": True, "description_xml": str, "models_glb": {...},
        "quality": str}`` or ``None`` if the file cannot be read.
    """
    path = Path(gdtf_path)
    if not path.is_file():
        return None

    eff_quality = "high" if str(quality).strip().lower() == "high" else "standard"
    try:
        with zipfile.ZipFile(path) as zf:
            names_lower = {n.lower(): n for n in zf.namelist()}
            desc_name = names_lower.get("description.xml")
            if desc_name is None:
                return None
            xml_bytes = zf.read(desc_name)
            description_xml = xml_bytes.decode("utf-8", errors="replace")

            # Collect referenced model File attributes from <Models><Model>
            file_stems: list[str] = []
            try:
                root = ET.fromstring(xml_bytes)
                for model_el in root.findall(".//Models/Model"):
                    fstem = (model_el.get("File") or "").strip()
                    if fstem and fstem not in file_stems:
                        file_stems.append(fstem)
            except ET.ParseError:
                pass

            folders = (
                ("models/gltf_high", "models/gltf")
                if eff_quality == "high"
                else ("models/gltf", "models/gltf_high")
            )
            models_glb: dict[str, str] = {}
            models_svg: dict[str, str] = {}
            for stem in file_stems:
                low = stem.lower()
                if low.endswith(".glb") or low.endswith(".3ds") or low.endswith(".svg"):
                    clean = stem[:-4]
                else:
                    clean = stem
                found_entry: Optional[str] = None
                for folder in folders:
                    cand = f"{folder}/{clean}.glb".lower()
                    actual = names_lower.get(cand)
                    if actual is not None:
                        found_entry = actual
                        break
                if found_entry is None:
                    found_entry = names_lower.get(f"models/3ds/{clean}.3ds".lower())
                if found_entry is not None:
                    models_glb[stem] = base64.b64encode(zf.read(found_entry)).decode(
                        "ascii"
                    )

                for suffix, key_suffix in (
                    ("", ""),
                    ("_front", "_front"),
                    ("_side", "_side"),
                ):
                    svg_entry = names_lower.get(
                        f"models/svg/{clean}{suffix}.svg".lower()
                    )
                    if svg_entry is not None:
                        models_svg[f"{stem}{key_suffix}"] = zf.read(svg_entry).decode(
                            "utf-8", errors="replace"
                        )

            thumbnail_svg: Optional[str] = None
            thumb_entry = names_lower.get("thumbnail.svg")
            if thumb_entry is not None:
                thumbnail_svg = zf.read(thumb_entry).decode("utf-8", errors="replace")

            return {
                "ok": True,
                "description_xml": description_xml,
                "models_glb": models_glb,
                "models_svg": models_svg,
                "thumbnail_svg": thumbnail_svg,
                "quality": eff_quality,
            }
    except (OSError, zipfile.BadZipFile):
        return None


_VW_SYNTHETIC_4CH_TYPES = [
    ChannelType.INTENSITY,
    ChannelType.PAN,
    ChannelType.TILT,
    ChannelType.ZOOM,
]


def _is_vw_synthetic_4ch_mode(mode: DmxModeDefinition) -> bool:
    """Return True if ``mode`` matches Vectorworks' synthetic 4ch DMX template."""
    chs = mode.channel_defs
    if len(chs) != 4:
        return False
    if [c.offset for c in chs] != [0, 1, 2, 3]:
        return False
    if [c.channel_type for c in chs] != _VW_SYNTHETIC_4CH_TYPES:
        return False
    if any(c.fine_offset is not None or c.ultra_fine_offset is not None for c in chs):
        return False
    if chs[1].default_value != 0 or chs[2].default_value != 0:
        return False
    return chs[3].physical_min == 0.0 and chs[3].physical_max == 1.0


def detect_synthetic_vw_gdtf(fdef: FixtureDefinition) -> Optional[str]:
    """Detect Vectorworks auto-generated ``Custom@*.gdtf`` templates.

    Returns:
        ``"vw_synthetic_4ch"`` for Vectorworks' generic 4-channel
        (Dimmer/Pan/Tilt/Zoom with dummy 0..1 bounds) template,
        ``"vw_synthetic_0ch"`` for 0-channel templates (DMX Footprint = 0),
        or ``None`` for real manufacturer GDTFs and valid 1ch fixtures.
    """
    if (fdef.manufacturer or "").strip().lower() != "custom":
        return None
    if "vectorworks" not in (fdef.gdtf_revision_text or "").lower():
        return None

    modes = list(fdef.dmx_modes or ())
    if not modes:
        return "vw_synthetic_0ch"

    if all(len(m.channel_defs) == 0 for m in modes):
        return "vw_synthetic_0ch"

    target: Optional[DmxModeDefinition] = None
    for m in modes:
        if m.name.strip().lower() == "dmx mode":
            target = m
            break
    if target is None:
        for m in modes:
            if m.channel_defs:
                target = m
                break

    if target is not None and _is_vw_synthetic_4ch_mode(target):
        return "vw_synthetic_4ch"

    return None


def normalize_synthetic_vw_gdtf(
    fdef: FixtureDefinition,
) -> tuple[FixtureDefinition, Optional[str]]:
    """Normalize a Vectorworks synthetic 4ch/0ch GDTF into a 1ch Dimmer.

    Preserves ``gdtf_id``, ``gdtf_path``, ``thumbnail`` and all photometric
    metadata intact so 3D GDTF models and 2D SVG symbols remain unchanged.
    """
    kind = detect_synthetic_vw_gdtf(fdef)
    if kind is None:
        return fdef, None

    new_modes: list[DmxModeDefinition] = []
    populated_0ch = False
    for m in fdef.dmx_modes:
        if kind == "vw_synthetic_4ch" and _is_vw_synthetic_4ch_mode(m):
            new_modes.append(
                DmxModeDefinition(name=m.name, channel_defs=[m.channel_defs[0]])
            )
        elif kind == "vw_synthetic_0ch" and m.name.strip().lower() == "dmx mode":
            new_modes.append(
                DmxModeDefinition(
                    name=m.name,
                    channel_defs=[
                        ChannelDefinition(
                            channel_type=ChannelType.INTENSITY,
                            offset=0,
                            label="Dimmer",
                        )
                    ],
                )
            )
            populated_0ch = True
        else:
            new_modes.append(
                DmxModeDefinition(name=m.name, channel_defs=list(m.channel_defs))
            )

    if kind == "vw_synthetic_0ch" and not populated_0ch:
        dimmer_ch = ChannelDefinition(
            channel_type=ChannelType.INTENSITY,
            offset=0,
            label="Dimmer",
        )
        if new_modes:
            new_modes[0] = DmxModeDefinition(
                name=new_modes[0].name, channel_defs=[dimmer_ch]
            )
        else:
            new_modes.append(
                DmxModeDefinition(name="DMX Mode", channel_defs=[dimmer_ch])
            )

    normalized = FixtureDefinition(
        manufacturer=fdef.manufacturer,
        model=fdef.model,
        fixture_type=FixtureType.DIMMER,
        dmx_modes=new_modes,
        color_profile=fdef.color_profile,
        gdtf_id=fdef.gdtf_id,
        gdtf_path=fdef.gdtf_path,
        gdtf_rid=fdef.gdtf_rid,
        gdtf_revision_date=fdef.gdtf_revision_date,
        gdtf_revision_text=fdef.gdtf_revision_text,
        thumbnail=fdef.thumbnail,
        notes=fdef.notes,
        is_builtin=fdef.is_builtin,
        default_beam_angle=fdef.default_beam_angle,
        default_beam_ratio=fdef.default_beam_ratio,
        beam_angle_min=fdef.beam_angle_min,
        beam_angle_max=fdef.beam_angle_max,
        luminous_flux=fdef.luminous_flux,
    )
    return normalized, kind
