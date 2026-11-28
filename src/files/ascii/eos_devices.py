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
"""Helpers for importing ETC Eos personalities, patches, and cue parameters."""

from __future__ import annotations

import re
import typing

from olc.define import NB_UNIVERSES, UNIVERSES
from olc.devices.channel import COLOR_CHANNEL_TYPES, ChannelType, FixtureType
from olc.devices.color import (
    CIExyY,
    EmitterProfile,
    FixtureColorProfile,
    default_cmy_profile,
)
from olc.devices.fixture import FixtureDefinition
from olc.devices.gobo import BUILTIN_GOBO_IDS, BUILTIN_GOBO_LABELS, resolve_builtin_gobo

_PALETTE_REF_RE = re.compile(r"^(ip|fp|cp|bp|pr)(\d+(?:\.\d+)?)$")
_PALETTE_PREFIX_TO_CATEGORY: dict[str, str] = {
    "ip": "intensity",
    "fp": "focus",
    "cp": "color",
    "bp": "beam",
    "pr": "preset",
}

EOS_PARAM_TO_CHANNEL_TYPE: dict[str, ChannelType] = {
    "intens": ChannelType.INTENSITY,
    "pan": ChannelType.PAN,
    "tilt": ChannelType.TILT,
    "red": ChannelType.RED,
    "green": ChannelType.GREEN,
    "blue": ChannelType.BLUE,
    "white": ChannelType.WHITE,
    "amber": ChannelType.AMBER,
    "lime": ChannelType.LIME,
    "cyan": ChannelType.CYAN,
    "indigo": ChannelType.INDIGO,
    "magenta": ChannelType.MAGENTA,
    "yellow": ChannelType.YELLOW,
    "color_select": ChannelType.COLOR_WHEEL,
    "gobo_select": ChannelType.GOBO_WHEEL,
    "shutter_strobe": ChannelType.STROBE,
    "zoom": ChannelType.ZOOM,
    "edge": ChannelType.FOCUS,
    "iris": ChannelType.IRIS,
    "beam_fx_select": ChannelType.PRISM,
    "diffusion": ChannelType.FROST,
    "_macros": ChannelType.MACRO,
    "fixture_global_reset": ChannelType.RESET,
    "color_temperature": ChannelType.COLOR_TEMP,
    "cto": ChannelType.COLOR_TEMP,
}

# Standard Eos optical/framing/control parameter names kept as ChannelType.GENERIC
# channels keyed by their lowercased personality label.
EOS_GENERIC_PARAM_NAMES: frozenset[str] = frozenset(
    {
        "gobo_select_2",
        "gobo_index/speed",
        "gobo_index/speed_2",
        "beam_fx_index/speed",
        "beam_fx_index/speed_2",
        "animation_select",
        "animation_index/speed",
        "medium_diffusion",
        "frame_assembly",
        "frame_a_1",
        "frame_b_1",
        "frame_a_2",
        "frame_b_2",
        "frame_a_3",
        "frame_b_3",
        "frame_a_4",
        "frame_b_4",
        "edge_mode",
        "position_mspeed",
        "lamp_control",
        "color_mix",
        "color_mix_crossfade_rate",
        "chase",
        "chase_rate",
        "chase_level",
        "pwm_frequency",
        "dimmer_curve",
        "tint",
        "led_engine_effects",
        "led_engine_effect_rate",
        "led_engine_effect_step_time",
    }
)

# Parameter names expected by LightingDevice.apply_device_parameter()
_PHYSICAL_PARAM_NAMES: dict[str, str] = {
    "pan": "pan",
    "tilt": "tilt",
    "zoom": "zoom",
    "edge": "focus",
    "color_temperature": "color_temp",
    "cto": "color_temp",
}


def parse_eos_param_token(
    token: str,
) -> tuple[float | None, tuple[str, float] | None]:
    """Parse an Eos $$Param token into a numeric value or a palette reference.

    Handles standard numbers, gel/library prefixed values (``GL106#65535``),
    by-type / untyped markers (``t255``, ``u255``), and palette/preset
    references (``IP<n>``, ``FP<n>``, ``CP<n>``, ``BP<n>``, ``PR<n>``).
    """
    tok = token.strip().lower()
    if not tok:
        return None, None
    if match := _PALETTE_REF_RE.match(tok):
        prefix, num_str = match.groups()
        return None, (_PALETTE_PREFIX_TO_CATEGORY[prefix], float(num_str))
    if "#" in tok:
        _, raw_part = tok.rsplit("#", 1)
        try:
            return float(raw_part), None
        except ValueError:
            return None, None
    if tok[0] in ("t", "u") and len(tok) > 1:
        try:
            return float(tok[1:]), None
        except ValueError:
            return None, None
    try:
        return float(tok), None
    except ValueError:
        return None, None


def eos_param_id_to_olc_key(
    p_id: int,
    param_types: dict[int, str],
    *,
    pers: dict[str, typing.Any] | None = None,
) -> str | None:
    """Map an Eos parameter ID to its OLC channel/device_values key."""
    p_name = param_types.get(p_id, "").lower()
    if not p_name:
        return "intensity" if p_id == 1 else None
    if p_name == "intens":
        return "intensity"
    if p_name in _PHYSICAL_PARAM_NAMES:
        return _PHYSICAL_PARAM_NAMES[p_name]
    if p_name in ("red", "green", "blue", "cyan", "magenta", "yellow"):
        return "color"
    ctype = map_eos_param_type(p_name)
    if ctype is not ChannelType.GENERIC:
        return ctype.value
    if p_name in EOS_GENERIC_PARAM_NAMES:
        return p_name
    if pers is not None and any(
        int(pc["param_id"]) == p_id for pc in pers.get("channels", [])
    ):
        return p_name
    return None


def map_eos_param_type(eos_name: str) -> ChannelType:
    """Map an Eos $ParamType name to an OLC ChannelType."""
    return EOS_PARAM_TO_CHANNEL_TYPE.get(eos_name.lower(), ChannelType.GENERIC)


def is_dimmer_personality(
    pers: dict[str, typing.Any], param_types: dict[int, str]
) -> bool:
    """Return True if *pers* represents a simple 1-channel dimmer."""
    channels = pers.get("channels", [])
    footprint = int(pers.get("footprint", len(channels) or 1))
    if footprint != 1 or len(channels) != 1:
        return False
    p_name = param_types.get(channels[0]["param_id"], "").lower()
    return p_name in ("intens", "")


def infer_fixture_type(channel_types: list[ChannelType]) -> FixtureType:
    """Infer FixtureType from a personality's channel types."""
    ctype_set = set(channel_types)
    if ChannelType.PAN in ctype_set or ChannelType.TILT in ctype_set:
        return FixtureType.MOVING_HEAD
    if ctype_set & COLOR_CHANNEL_TYPES:
        return FixtureType.LED_PAR
    if ChannelType.STROBE in ctype_set and len(ctype_set) <= 2:
        return FixtureType.STROBE
    if ctype_set == {ChannelType.INTENSITY}:
        return FixtureType.DIMMER
    return FixtureType.GENERIC


_ADDITIVE_EMITTER_DEFAULTS: dict[
    ChannelType, tuple[str, float, float, float, float, str]
] = {
    ChannelType.RED: ("Red", 0.6400, 0.3300, 21.26, 625.0, "ColorAdd_R"),
    ChannelType.GREEN: ("Green", 0.3000, 0.6000, 71.52, 525.0, "ColorAdd_G"),
    ChannelType.BLUE: ("Blue", 0.1500, 0.0600, 7.22, 465.0, "ColorAdd_B"),
    ChannelType.WHITE: ("White", 0.3127, 0.3290, 100.0, 0.0, "ColorAdd_W"),
    ChannelType.AMBER: ("Amber", 0.5900, 0.4000, 50.0, 590.0, "ColorAdd_A"),
    ChannelType.LIME: ("Lime", 0.3225, 0.3870, 80.0, 560.0, "ColorAdd_GY"),
    ChannelType.CYAN: ("Cyan", 0.0454, 0.2950, 25.0, 490.0, "ColorAdd_C"),
    ChannelType.INDIGO: ("Indigo", 0.1689, 0.0069, 5.0, 430.0, "ColorAdd_BC"),
}

_REQUIRED_RGB_TYPES: frozenset[ChannelType] = frozenset(
    {ChannelType.RED, ChannelType.GREEN, ChannelType.BLUE}
)

_CHANNEL_TYPE_UNIT_DEFAULTS: dict[ChannelType, str] = {
    ChannelType.PAN: "deg",
    ChannelType.TILT: "deg",
    ChannelType.ZOOM: "deg",
    ChannelType.INTENSITY: "%",
    ChannelType.IRIS: "%",
    ChannelType.FROST: "%",
    ChannelType.COLOR_TEMP: "K",
    ChannelType.STROBE: "Hz",
}


def _extract_physical_unit(
    slot_list: list[dict[str, typing.Any]], ctype: ChannelType
) -> str:
    """Infer physical unit string from Eos $$PersSlot labels or ChannelType."""
    for slot in slot_list:
        lbl = str(slot.get("label", "")).strip()
        if not lbl:
            continue
        lbl_lower = lbl.lower()
        if lbl.endswith("%"):
            return "%"
        if lbl == "D" or lbl.endswith(" D"):
            return "deg"
        if lbl_lower.endswith(" sec"):
            return "s"
        if "temp" in lbl_lower or lbl.endswith(" K"):
            return "K"
    return _CHANNEL_TYPE_UNIT_DEFAULTS.get(ctype, "")


def _resolve_channel_physical_bounds(
    pc: dict[str, typing.Any],
) -> tuple[float, float]:
    """Return (phys_min, phys_max), inverting bounds on reversed 1-slot channels."""
    slot_list: list[dict[str, typing.Any]] = pc.get("slot_list", [])
    if len(slot_list) == 1:
        s0 = slot_list[0]
        if int(s0["dmx_min"]) > int(s0["dmx_max"]):
            return float(s0["phys_max"]), float(s0["phys_min"])
    return float(pc.get("phys_min", 0.0)), float(pc.get("phys_max", 1.0))


def _build_channel_ranges(
    slot_list: list[dict[str, typing.Any]],
    num_bytes: int,
    ctype: ChannelType,
    unit: str,
    resolve_gobos: bool = False,
) -> list[dict[str, typing.Any]]:
    """Convert multi-slot Eos $$PersSlot definitions into ChannelRange dicts."""
    if len(slot_list) <= 1:
        return []

    is_16bit = num_bytes == 2 or any(
        max(int(s["dmx_min"]), int(s["dmx_max"])) > 255 for s in slot_list
    )
    parsed: list[tuple[int, int, int, float, float, str, str]] = []
    for idx, slot in enumerate(slot_list, start=1):
        d0 = int(slot["dmx_min"])
        d1 = int(slot["dmx_max"])
        dsnap = int(slot["dmx_snap"])
        p0 = float(slot["phys_min"])
        p1 = float(slot["phys_max"])
        if d0 > d1:
            d0, d1 = d1, d0
            p0, p1 = p1, p0

        if is_16bit:
            lo, hi, snap = d0 >> 8, d1 >> 8, dsnap >> 8
        else:
            lo, hi, snap = d0, d1, dsnap

        lo = max(0, min(255, lo))
        hi = max(0, min(255, hi))
        if lo > hi:
            lo, hi = hi, lo

        label = str(slot.get("label", "")).strip() or f"Slot {idx}"
        gobo_id = str(slot.get("gobo_id", "")).strip()
        if (ctype is ChannelType.GOBO_WHEEL or resolve_gobos) and not gobo_id:
            gobo_id = resolve_builtin_gobo(label, idx - 1)
        parsed.append((lo, hi, snap, p0, p1, label, gobo_id))

    parsed.sort(key=lambda item: (item[0], item[1]))
    ranges: list[dict[str, typing.Any]] = []
    prev_hi = -1
    for lo, hi, snap, p0, p1, label, gobo_id in parsed:
        if lo <= prev_hi:
            lo = prev_hi + 1
        if lo > hi:
            continue
        snap_clamped = max(lo, min(hi, snap))
        entry: dict[str, typing.Any] = {
            "label": label,
            "channel_type": ctype.value,
            "value_min": lo,
            "value_max": hi,
            "snap_value": snap_clamped,
            "physical_min": p0,
            "physical_max": p1,
            "physical_unit": unit,
        }
        if gobo_id:
            entry["gobo_id"] = gobo_id
        ranges.append(entry)
        prev_hi = hi

    return ranges


def _default_gobo_wheel_ranges(
    channel_type_value: str = ChannelType.GOBO_WHEEL.value,
) -> list[dict[str, typing.Any]]:
    """Build fallback 9-slot gobo wheel ranges when Eos omits $$PersSlot."""
    slots = BUILTIN_GOBO_IDS[:9]
    ranges: list[dict[str, typing.Any]] = []
    step = 256 // len(slots)
    for idx, gid in enumerate(slots):
        lo = idx * step
        hi = 255 if idx == len(slots) - 1 else (idx + 1) * step - 1
        ranges.append(
            {
                "label": BUILTIN_GOBO_LABELS.get(gid, f"Gobo {idx}"),
                "channel_type": channel_type_value,
                "value_min": lo,
                "value_max": hi,
                "snap_value": (lo + hi) // 2,
                "gobo_id": gid,
            }
        )
    return ranges


def build_default_color_profile(
    fixture_name: str, channel_types: list[ChannelType]
) -> FixtureColorProfile | None:
    """Build a generic CIE 1931 color profile for RGB+ LED or CMY(+CTO) fixtures.

    Returns ``None`` for fixtures without a full RGB or CMY mixing set.
    """
    ctype_set = set(channel_types)
    if not _REQUIRED_RGB_TYPES.issubset(ctype_set):
        if {
            ChannelType.CYAN,
            ChannelType.MAGENTA,
            ChannelType.YELLOW,
        }.issubset(ctype_set):
            return default_cmy_profile(
                fixture_name,
                include_cto=ChannelType.COLOR_TEMP in ctype_set,
            )
        return None

    emitters: list[EmitterProfile] = []
    seen: set[ChannelType] = set()
    for ctype in channel_types:
        if ctype in seen or ctype not in _ADDITIVE_EMITTER_DEFAULTS:
            continue
        seen.add(ctype)
        name, cie_x, cie_y, cie_lum, wavelength, gdtf_attr = _ADDITIVE_EMITTER_DEFAULTS[
            ctype
        ]
        emitters.append(
            EmitterProfile(
                name=name,
                cie=CIExyY(x=cie_x, y=cie_y, Y=cie_lum),
                dominant_wavelength=wavelength,
                gdtf_attribute=gdtf_attr,
            )
        )

    return FixtureColorProfile(fixture_name=fixture_name, emitters=emitters)


def build_fixture_definition(
    pers_id: int,
    pers: dict[str, typing.Any],
    param_types: dict[int, str],
    mode_name: str | None = None,
) -> dict[str, typing.Any] | None:
    """Build a serialized FixtureDefinition dict from an Eos $Personality."""
    manuf = str(pers.get("manufacturer") or "Generic")
    model = str(pers.get("model") or f"Personality {pers_id}")
    footprint = int(pers.get("footprint", 1))
    pers_channels: list[dict[str, typing.Any]] = pers.get("channels", [])

    channel_defs: list[dict[str, typing.Any]] = []
    ctypes: list[ChannelType] = []

    for idx, pc in enumerate(pers_channels, start=1):
        p_id = int(pc["param_id"])
        p_name = param_types.get(p_id, f"param_{p_id}")
        ctype = map_eos_param_type(p_name)

        num_bytes = int(pc.get("bytes", 1))
        off_c = int(pc.get("offset_coarse", idx))
        if off_c < 1:
            continue
        off_f = int(pc.get("offset_fine", 0))
        def_val = int(pc.get("default", 0))
        slot_list: list[dict[str, typing.Any]] = pc.get("slot_list", [])
        phys_min, phys_max = _resolve_channel_physical_bounds(pc)
        phys_unit = _extract_physical_unit(slot_list, ctype)
        is_gobo_wheel = (
            ctype is ChannelType.GOBO_WHEEL or p_name.lower() == "gobo_select_2"
        )
        ranges = _build_channel_ranges(
            slot_list, num_bytes, ctype, phys_unit, resolve_gobos=is_gobo_wheel
        )
        if is_gobo_wheel and not ranges:
            ranges = _default_gobo_wheel_ranges(ctype.value)

        ctypes.append(ctype)
        offset_0 = off_c - 1
        fine_offset_0: int | None = (
            (off_f - 1) if (num_bytes == 2 and off_f > 0) else None
        )
        default_value = (
            (def_val & 0xFFFF) if fine_offset_0 is not None else (def_val & 0xFF)
        )

        channel_defs.append(
            {
                "channel_type": ctype.value,
                "offset": offset_0,
                "label": p_name,
                "default_value": default_value,
                "fine_offset": fine_offset_0,
                "physical_min": phys_min,
                "physical_max": phys_max,
                "physical_unit": phys_unit,
                "ranges": ranges,
            }
        )

    if not channel_defs:
        return None

    ftype = infer_fixture_type(ctypes)
    resolved_mode = mode_name or f"{footprint}ch"
    fdef_dict: dict[str, typing.Any] = {
        "manufacturer": manuf,
        "model": model,
        "fixture_type": ftype.value,
        "gdtf_id": str(pers.get("dcid", "")),
        "notes": str(pers.get("notes", "")).strip(),
        "dmx_modes": [
            {
                "name": resolved_mode,
                "channel_defs": channel_defs,
            }
        ],
    }

    color_profile = build_default_color_profile(f"{manuf} {model}".strip(), ctypes)
    if color_profile is not None:
        fdef_dict["color_profile"] = color_profile.to_dict()

    return fdef_dict


def build_device_from_definition(
    channel: int,
    dmx_addr: int,
    curve_id: int,
    fdef_dict: dict[str, typing.Any],
    mode_name: str | None = None,
) -> dict[str, typing.Any] | None:
    """Instantiate a LightingDevice dict from *fdef_dict* and a patch address."""
    fdef = FixtureDefinition.from_dict(fdef_dict)
    if dmx_addr <= 0:
        device = fdef.instantiate(
            fixture_id=channel,
            label=f"{fdef.model} {channel}",
            universe=1,
            address=1,
            mode_name=mode_name,
        )
        for ch_obj in device.channels:
            ch_obj.universe = 0
            ch_obj.address = 0
    else:
        univ_index = (dmx_addr - 1) // 512
        if univ_index < 0 or univ_index >= NB_UNIVERSES:
            return None
        universe = UNIVERSES[univ_index]
        base_address = dmx_addr - (512 * univ_index)

        device = fdef.instantiate(
            fixture_id=channel,
            label=f"{fdef.model} {channel}",
            universe=universe,
            address=base_address,
            mode_name=mode_name,
        )
        if not device.channels:
            return None

    device.set_curve_id(curve_id)
    device_dict = device.to_dict()
    # Keep default DMX channel values intact instead of triggering sRGB/intensity
    # re-solving inside LightingDevice.from_dict() during show import.
    device_dict.pop("intensity", None)
    device_dict.pop("target_color", None)
    device_dict.pop("base_emitters", None)
    return device_dict


def build_device_and_definition(
    channel: int,
    pers_id: int,
    dmx_addr: int,
    curve_id: int,
    pers: dict[str, typing.Any],
    param_types: dict[int, str],
) -> tuple[dict[str, typing.Any], dict[str, typing.Any]] | None:
    """Build (device_dict, fixture_definition_dict) from an Eos $Patch entry."""
    fdef_dict = build_fixture_definition(pers_id, pers, param_types)
    if fdef_dict is None:
        return None
    device_dict = build_device_from_definition(channel, dmx_addr, curve_id, fdef_dict)
    if device_dict is None:
        return None
    return device_dict, fdef_dict


def decode_eos_cue_params(
    raw_params: list[tuple[int, float]],
    pers: dict[str, typing.Any] | None,
    param_types: dict[int, str],
    *,
    gdtf_offset_map: dict[int, typing.Any] | None = None,
) -> tuple[dict[str, typing.Any], float | None]:
    """Convert Eos $$Param pairs into OLC cue device_values and optional intensity."""
    chan_by_param: dict[int, dict[str, typing.Any]] = {}
    if pers is not None:
        for pc in pers.get("channels", []):
            chan_by_param[int(pc["param_id"])] = pc

    dev_vals: dict[str, typing.Any] = {}
    intensity_val: float | None = None
    rgb: dict[str, float] = {}
    cmy: dict[str, float] = {}

    for p_id, raw_val in raw_params:
        p_name = param_types.get(p_id, "").lower()
        pc = chan_by_param.get(p_id)
        num_bytes = int(pc.get("bytes", 1)) if pc else (2 if raw_val > 255 else 1)
        max_raw = 65535.0 if (num_bytes == 2 or raw_val > 255.0) else 255.0
        norm = max(0.0, min(1.0, raw_val / max_raw))

        gdtf_ch = None
        if gdtf_offset_map is not None and pc is not None:
            off_c = int(pc.get("offset_coarse", 0))
            if off_c >= 1:
                gdtf_ch = gdtf_offset_map.get(off_c - 1)

        if p_name == "intens":
            intensity_val = norm
            dev_vals["intensity"] = norm
        elif p_name in _PHYSICAL_PARAM_NAMES:
            olcname = _PHYSICAL_PARAM_NAMES[p_name]
            if gdtf_ch is not None and (
                float(getattr(gdtf_ch, "physical_min", 0.0)),
                float(getattr(gdtf_ch, "physical_max", 1.0)),
            ) != (0.0, 1.0):
                phys_min = float(gdtf_ch.physical_min)
                phys_max = float(gdtf_ch.physical_max)
            elif pc is not None:
                phys_min, phys_max = _resolve_channel_physical_bounds(pc)
            else:
                phys_min, phys_max = 0.0, 1.0
            dev_vals[olcname] = phys_min + norm * (phys_max - phys_min)
        elif p_name in ("red", "green", "blue"):
            rgb[p_name] = norm
        elif p_name in ("cyan", "magenta", "yellow"):
            cmy[p_name] = norm
        else:
            ctype = map_eos_param_type(p_name)
            if ctype is not ChannelType.GENERIC:
                key = ctype.value
                existing = dev_vals.get(key)
                if not isinstance(existing, (int, float)) or norm > float(existing):
                    dev_vals[key] = norm
            elif p_name and (pc is not None or p_name in EOS_GENERIC_PARAM_NAMES):
                g_lbl = str(getattr(gdtf_ch, "label", "") or "").strip().lower()
                dev_vals[g_lbl or p_name] = norm

    if rgb:
        r = round(rgb.get("red", 0.0) * 255)
        g = round(rgb.get("green", 0.0) * 255)
        b = round(rgb.get("blue", 0.0) * 255)
        dev_vals["color"] = f"#{r:02x}{g:02x}{b:02x}"
        for comp, val in rgb.items():
            dev_vals[comp] = val
    elif cmy:
        r = round((1.0 - cmy.get("cyan", 0.0)) * 255)
        g = round((1.0 - cmy.get("magenta", 0.0)) * 255)
        b = round((1.0 - cmy.get("yellow", 0.0)) * 255)
        dev_vals["color"] = f"#{r:02x}{g:02x}{b:02x}"
        for comp in ("cyan", "magenta", "yellow"):
            dev_vals[comp] = cmy.get(comp, 0.0)

    return dev_vals, intensity_val


def apply_eos_patch_options(dev: dict[str, typing.Any], flags: str) -> None:
    """Apply Eos patch option flags (p=flip pan, t=flip tilt, s=swap pan/tilt)."""
    channels = dev.get("channels", [])
    if "p" in flags:
        for ch_dict in channels:
            if ch_dict.get("channel_type") == "pan":
                ch_dict["physical_min"], ch_dict["physical_max"] = (
                    ch_dict["physical_max"],
                    ch_dict["physical_min"],
                )
    if "t" in flags:
        for ch_dict in channels:
            if ch_dict.get("channel_type") == "tilt":
                ch_dict["physical_min"], ch_dict["physical_max"] = (
                    ch_dict["physical_max"],
                    ch_dict["physical_min"],
                )
    if "s" in flags:
        pan_chs = {
            (bool(c.get("fine")), bool(c.get("ultra_fine"))): c
            for c in channels
            if c.get("channel_type") == "pan"
        }
        tilt_chs = {
            (bool(c.get("fine")), bool(c.get("ultra_fine"))): c
            for c in channels
            if c.get("channel_type") == "tilt"
        }
        swapped = False
        for res_key, p_ch in pan_chs.items():
            if (t_ch := tilt_chs.get(res_key)) is not None:
                p_ch["universe"], t_ch["universe"] = (
                    t_ch["universe"],
                    p_ch["universe"],
                )
                p_ch["address"], t_ch["address"] = (
                    t_ch["address"],
                    p_ch["address"],
                )
                swapped = True
        if swapped:
            dev["swap_pan_tilt"] = not bool(dev.get("swap_pan_tilt", False))


def _eval_raw_curve_dict(curve_dict: dict[str, typing.Any], x: float) -> float:
    """Evaluate a serialized curve dictionary at normalized x in [0.0, 1.0]."""
    xc = max(0.0, min(1.0, float(x)))
    ctype = curve_dict.get("type")
    if ctype == "LimitCurve":
        lim = float(curve_dict.get("limit", 255))
        lim_norm = lim if 0.0 <= lim <= 1.0 and isinstance(lim, float) else lim / 255.0
        return xc * max(0.0, min(1.0, lim_norm))
    pts = curve_dict.get("points") or []
    if not pts:
        return xc
    is_norm = bool(curve_dict.get("normalized")) or any(
        isinstance(p[0], float) and 0.0 < p[0] < 1.0 for p in pts
    )
    scale = 1.0 if is_norm else 255.0
    xs = [max(0.0, min(1.0, float(p[0]) / scale)) for p in pts]
    ys = [max(0.0, min(1.0, float(p[1]) / scale)) for p in pts]
    if ctype == "SteppedCurve":
        val = ys[0]
        for px, py in zip(xs, ys, strict=False):
            if xc >= px:
                val = py
            else:
                break
        return val
    # Linear interpolation (SegmentsCurve / InterpolateCurve)
    if xc <= xs[0]:
        return ys[0]
    if xc >= xs[-1]:
        return ys[-1]
    for i in range(len(xs) - 1):
        if xs[i] <= xc <= xs[i + 1]:
            dx = xs[i + 1] - xs[i]
            t = (xc - xs[i]) / dx if dx > 1e-9 else 0.0
            return ys[i] + (ys[i + 1] - ys[i]) * t
    return xc


def ensure_proportion_preheat_curve(
    curves_dict: dict[int, typing.Any],
    *,
    base_curve_id: int = 0,
    proportion_pct: float = 100.0,
    preheat_pct: float = 0.0,
    cache: dict[tuple[int, int, int], int] | None = None,
) -> int:
    """Create or reuse a curve encoding Eos Proportion (0-200%) & Preheat (0-100%)."""
    prop = max(0.0, min(200.0, float(proportion_pct)))
    pre = max(0.0, min(100.0, float(preheat_pct)))
    base_cid = int(base_curve_id)
    if abs(prop - 100.0) < 1e-3 and pre < 1e-3:
        return base_cid

    cache_key = (base_cid, round(prop * 10), round(pre * 10))
    if cache is not None and cache_key in cache:
        return cache[cache_key]

    cid = 1000
    while cid in curves_dict:
        cid += 1

    parts: list[str] = []
    if abs(prop - 100.0) >= 1e-3:
        parts.append(f"Prop {prop:g}%")
    if pre >= 1e-3:
        parts.append(f"Pre {pre:g}%")
    label = " / ".join(parts)
    if base_cid > 0:
        label = f"{label} (C{base_cid})"

    if base_cid == 0 and pre < 1e-3 and prop <= 100.0:
        curves_dict[cid] = {
            "type": "LimitCurve",
            "label": label,
            "limit": max(0, min(255, round((prop / 100.0) * 255.0))),
        }
    else:
        prop_f = prop / 100.0
        pre_f = pre / 100.0
        base_dict = curves_dict.get(base_cid) if base_cid > 0 else None
        if isinstance(base_dict, dict):
            pts = [
                (
                    i / 64.0,
                    max(
                        pre_f,
                        _eval_raw_curve_dict(base_dict, min(1.0, (i / 64.0) * prop_f)),
                    ),
                )
                for i in range(65)
            ]
        else:
            xs = [0.0, 1.0]
            if 1e-6 < pre_f < prop_f:
                xs.append(min(1.0, pre_f / prop_f))
            if prop_f > 1.0 + 1e-6:
                xs.append(1.0 / prop_f)
            by_slot: dict[int, tuple[float, float]] = {}
            for x in sorted(xs):
                y = max(pre_f, min(1.0, x * prop_f))
                by_slot[int(round(x * 255.0))] = (x, y)
            pts = [by_slot[k] for k in sorted(by_slot)]

        curves_dict[cid] = {
            "type": "SegmentsCurve",
            "label": label,
            "points": pts,
            "normalized": True,
        }

    if cache is not None:
        cache[cache_key] = cid
    return cid
