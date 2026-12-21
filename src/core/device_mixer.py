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
"""Layered non-destructive mixer for multi-parameter LightingDevice values."""

from __future__ import annotations

import threading
from collections.abc import Iterable, Mapping
from typing import Any

from olc.devices.channel import ChannelType

BASE_LAYERS: tuple[str, ...] = ("sequence", "faders", "user", "sneak")
ALL_LAYERS: tuple[str, ...] = (*BASE_LAYERS, "park")


def normalize_device_param(name: str) -> str:
    """Normalize parameter aliases to canonical mixer keys."""
    p = str(name).strip().lower()
    if p == "colour":
        return "color"
    if p in ("color_temp", "colortemp"):
        return "cct"
    if p == "shutter":
        return "strobe"
    return p


def _parse_color_value(val: Any) -> tuple[float, float, float] | None:  # noqa: ANN401
    if isinstance(val, (tuple, list)) and len(val) >= 3:
        try:
            r, g, b = float(val[0]), float(val[1]), float(val[2])
            if max(r, g, b) > 1.0:
                return (
                    max(0.0, min(1.0, r / 255.0)),
                    max(0.0, min(1.0, g / 255.0)),
                    max(0.0, min(1.0, b / 255.0)),
                )
            return (
                max(0.0, min(1.0, r)),
                max(0.0, min(1.0, g)),
                max(0.0, min(1.0, b)),
            )
        except (TypeError, ValueError):
            return None
    if isinstance(val, str):
        s = val.strip().lstrip("#")
        if len(s) == 6:
            try:
                return (
                    int(s[0:2], 16) / 255.0,
                    int(s[2:4], 16) / 255.0,
                    int(s[4:6], 16) / 255.0,
                )
            except ValueError:
                return None
    return None


def _values_equal(a: Any, b: Any, tol: float = 1e-4) -> bool:  # noqa: ANN401
    if a is None or b is None:
        return a is b
    if isinstance(a, tuple) and isinstance(b, tuple) and len(a) == len(b):
        return all(abs(float(x) - float(y)) <= tol for x, y in zip(a, b, strict=False))
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(float(a) - float(b)) <= tol
    return bool(a == b)


def read_device_parameter(dev: Any, param: str) -> Any:  # noqa: ANN401
    """Read current physical/normalized parameter value from a LightingDevice."""
    p = normalize_device_param(param)
    if p == "pan":
        if (
            hasattr(dev, "get_channel")
            and dev.get_channel(ChannelType.PAN) is not None
            and getattr(dev, "pan_degrees", None) is not None
        ):
            return float(dev.pan_degrees)
        return None
    if p == "tilt":
        if (
            hasattr(dev, "get_channel")
            and dev.get_channel(ChannelType.TILT) is not None
            and getattr(dev, "tilt_degrees", None) is not None
        ):
            return float(dev.tilt_degrees)
        return None
    if p == "color":
        if getattr(dev, "has_color_capability", False) and hasattr(
            dev, "get_preview_rgb"
        ):
            rgb = dev.get_preview_rgb()
            if rgb is not None:
                return (float(rgb[0]), float(rgb[1]), float(rgb[2]))
        return None
    if p == "zoom":
        z_val = getattr(dev, "zoom_degrees", None)
        return float(z_val) if z_val is not None else None
    if p == "focus":
        f_val = getattr(dev, "focus_meters", None)
        return float(f_val) if f_val is not None else None
    if p == "iris":
        iris_phys = getattr(dev, "iris", None)
        if iris_phys is not None:
            return float(iris_phys)
        if hasattr(dev, "get_parameter_normalized"):
            iris_norm = dev.get_parameter_normalized(ChannelType.IRIS)
            return float(iris_norm) if iris_norm is not None else None
        return None
    if p == "strobe":
        s_val = getattr(dev, "strobe_hz", None)
        return float(s_val) if s_val is not None else None
    if p == "cct":
        c_val = getattr(dev, "color_temp_kelvin", None)
        return float(c_val) if c_val is not None else None
    if hasattr(dev, "get_parameter_normalized"):
        try:
            ctype = ChannelType(p)
            if hasattr(dev, "get_channel") and dev.get_channel(ctype) is not None:
                n_val = dev.get_parameter_normalized(ctype)
                return float(n_val) if n_val is not None else None
        except ValueError:
            pass
    return None


def apply_device_parameter_value(dev: Any, param: str, val: Any) -> None:  # noqa: ANN401
    """Write a composed parameter value onto a LightingDevice."""
    p = normalize_device_param(param)
    if p == "pan" and hasattr(dev, "set_pan_degrees"):
        dev.set_pan_degrees(float(val))
        return
    if p == "tilt" and hasattr(dev, "set_tilt_degrees"):
        dev.set_tilt_degrees(float(val))
        return
    if p == "zoom" and hasattr(dev, "set_zoom_degrees"):
        dev.set_zoom_degrees(float(val))
        return
    if p == "color":
        rgb = _parse_color_value(val)
        if rgb is not None:
            if hasattr(dev, "get_channel"):
                c_ch = dev.get_channel(ChannelType.CYAN)
                m_ch = dev.get_channel(ChannelType.MAGENTA)
                y_ch = dev.get_channel(ChannelType.YELLOW)
                r_ch = dev.get_channel(ChannelType.RED)
                if (
                    c_ch is not None
                    and m_ch is not None
                    and y_ch is not None
                    and r_ch is None
                ):
                    dev.set_parameter_normalized(ChannelType.CYAN, 1.0 - rgb[0])
                    dev.set_parameter_normalized(ChannelType.MAGENTA, 1.0 - rgb[1])
                    dev.set_parameter_normalized(ChannelType.YELLOW, 1.0 - rgb[2])
                    return
            if hasattr(dev, "set_color_srgb"):
                dev.set_color_srgb(rgb[0], rgb[1], rgb[2])
                return
    if hasattr(dev, "apply_device_parameter"):
        dev.apply_device_parameter(p, val)
    elif hasattr(dev, "apply_device_values"):
        dev.apply_device_values({p: val})


class DeviceParameterMixer:
    """Thread-safe layered mixer for device parameters:

    Priority (lowest -> highest):
      sequence < faders < user < sneak < effects (non-destructive) < park
    """

    def __init__(self) -> None:
        self._lock = threading.RLock()
        self._layers: dict[str, dict[int, dict[str, Any]]] = {
            name: {} for name in ALL_LAYERS
        }
        self._implicit_base: dict[int, dict[str, Any]] = {}
        self._last_applied: dict[int, dict[str, Any]] = {}
        self._dirty: set[int] = set()

    def set_layer_param(
        self,
        layer: str,
        channel: int,
        param: str,
        value: Any,  # noqa: ANN401
    ) -> None:
        """Set a single parameter in *layer* for *channel* and mark it dirty."""
        if layer not in self._layers:
            raise ValueError(f"Unknown device mixer layer: {layer!r}")
        p = normalize_device_param(param)
        if not p or p == "intensity":
            return
        if p == "color":
            rgb = _parse_color_value(value)
            if rgb is not None:
                value = rgb
        ch = int(channel)
        with self._lock:
            self._layers[layer].setdefault(ch, {})[p] = value
            self._dirty.add(ch)

    def set_layer_values(
        self, layer: str, channel: int, values: Mapping[str, Any]
    ) -> None:
        """Set multiple parameters in *layer* for *channel*."""
        if not values:
            return
        for k, v in values.items():
            self.set_layer_param(layer, channel, k, v)

    def clear_layer(
        self,
        layer: str,
        channels: Iterable[int] | None = None,
        params: Iterable[str] | None = None,
    ) -> None:
        """Remove entries from *layer* and mark affected channels dirty."""
        if layer not in self._layers:
            raise ValueError(f"Unknown device mixer layer: {layer!r}")
        param_set = (
            {normalize_device_param(p) for p in params} if params is not None else None
        )
        with self._lock:
            layer_map = self._layers[layer]
            target_chs = (
                [int(c) for c in channels]
                if channels is not None
                else list(layer_map.keys())
            )
            for ch in target_chs:
                ch_map = layer_map.get(ch)
                if not ch_map:
                    continue
                if param_set is None:
                    layer_map.pop(ch, None)
                    self._dirty.add(ch)
                else:
                    removed = False
                    for p in param_set:
                        if p in ch_map:
                            del ch_map[p]
                            removed = True
                    if not ch_map:
                        layer_map.pop(ch, None)
                    if removed:
                        self._dirty.add(ch)

    def clear_all(self) -> None:
        """Reset all layers, implicit base, and dirty state."""
        with self._lock:
            for layer_map in self._layers.values():
                layer_map.clear()
            self._implicit_base.clear()
            self._last_applied.clear()
            self._dirty.clear()

    def mark_dirty(self, channels: Iterable[int]) -> None:
        """Mark *channels* as needing re-composition on the next pass."""
        with self._lock:
            for ch in channels:
                self._dirty.add(int(ch))

    def has_dirty(self) -> bool:
        """Return True if any channels are pending composition."""
        with self._lock:
            return bool(self._dirty)

    def get_base_value(
        self,
        channel: int,
        param: str,
        dev: Any = None,  # noqa: ANN401
    ) -> Any:  # noqa: ANN401
        """Resolve base value across sequence < faders < user < sneak."""
        p = normalize_device_param(param)
        ch = int(channel)
        with self._lock:
            for layer_name in reversed(BASE_LAYERS):
                ch_map = self._layers[layer_name].get(ch)
                if ch_map and p in ch_map:
                    return ch_map[p]
            imp = self._implicit_base.get(ch)
            if imp and p in imp:
                return imp[p]
            if dev is not None:
                return read_device_parameter(dev, p)
        return None

    def get_base_state(
        self,
        channel: int,
        dev: Any = None,  # noqa: ANN401
    ) -> dict[str, Any]:
        """Return merged base parameters (without effect modulation) for *channel*."""
        ch = int(channel)
        with self._lock:
            result: dict[str, Any] = dict(self._implicit_base.get(ch, {}))
            for layer_name in BASE_LAYERS:
                ch_map = self._layers[layer_name].get(ch)
                if ch_map:
                    result.update(ch_map)
            if dev is not None:
                for p in (
                    "pan",
                    "tilt",
                    "zoom",
                    "focus",
                    "iris",
                    "strobe",
                    "cct",
                    "color",
                ):
                    if p not in result:
                        val = read_device_parameter(dev, p)
                        if val is not None:
                            result[p] = val
            return result

    def _sync_external_edits_locked(
        self,
        ch: int,
        dev: Any,  # noqa: ANN401
        param_names: set[str],
    ) -> None:
        """Sync direct external device mutations into _implicit_base when unlayered."""
        imp = self._implicit_base.setdefault(ch, {})
        last = self._last_applied.setdefault(ch, {})
        for p in param_names:
            has_explicit = any(
                p in self._layers[layer_name].get(ch, {}) for layer_name in BASE_LAYERS
            )
            curr = read_device_parameter(dev, p)
            if curr is None:
                continue
            if p not in last:
                if not has_explicit and p not in imp:
                    imp[p] = curr
                last[p] = curr
                continue
            if not _values_equal(curr, last[p], tol=1e-2):
                # Device was modified externally outside the mixer
                if not has_explicit:
                    imp[p] = curr

    def compose_and_apply(
        self,
        patch: Any,  # noqa: ANN401
        effects_engine: Any = None,  # noqa: ANN401
        now: float | None = None,
    ) -> tuple[set[int], set[int]]:
        """Compose layers + effects + park for dirty/effected devices."""
        if patch is None:
            return set(), set()

        changed_devs: set[int] = set()
        color_changed: set[int] = set()

        with self._lock:
            target_channels = set(self._dirty)
            if effects_engine is not None and hasattr(
                effects_engine, "get_active_device_effect_channels"
            ):
                target_channels.update(
                    effects_engine.get_active_device_effect_channels()
                )
            if not target_channels:
                return changed_devs, color_changed

            for ch in sorted(target_channels):
                self._dirty.discard(ch)
                dev = (
                    patch.get_device(ch)
                    if hasattr(patch, "get_device")
                    else getattr(patch, "devices", {}).get(ch)
                )
                if dev is None:
                    continue

                param_names: set[str] = set()
                for layer_name in ALL_LAYERS:
                    param_names.update(self._layers[layer_name].get(ch, {}).keys())
                param_names.update(self._implicit_base.get(ch, {}).keys())
                if effects_engine is not None and hasattr(
                    effects_engine, "get_active_device_effect_params"
                ):
                    fx_params = effects_engine.get_active_device_effect_params(ch)
                    param_names.update(fx_params)
                    if fx_params.intersection({"pan", "tilt"}):
                        param_names.update({"pan", "tilt"})

                if not param_names:
                    continue

                self._sync_external_edits_locked(ch, dev, param_names)

                base_params: dict[str, Any] = {}
                for p in param_names:
                    val = self.get_base_value(ch, p, dev=dev)
                    if val is not None:
                        base_params[p] = val

                if effects_engine is not None and hasattr(
                    effects_engine, "apply_device_modulation"
                ):
                    composed, _touched_col = effects_engine.apply_device_modulation(
                        ch, dev, base_params, now=now
                    )
                else:
                    composed = dict(base_params)

                # Apply Park layer above effects
                park_map = self._layers["park"].get(ch)
                if park_map:
                    composed.update(park_map)

                last_ch = self._last_applied.setdefault(ch, {})
                for p, final_val in composed.items():
                    if p in last_ch and _values_equal(final_val, last_ch[p]):
                        continue
                    apply_device_parameter_value(dev, p, final_val)
                    written = read_device_parameter(dev, p)
                    last_ch[p] = written if written is not None else final_val
                    changed_devs.add(ch)
                    if p == "color":
                        color_changed.add(ch)

        return changed_devs, color_changed


__all__ = [
    "ALL_LAYERS",
    "BASE_LAYERS",
    "DeviceParameterMixer",
    "apply_device_parameter_value",
    "normalize_device_param",
    "read_device_parameter",
]
