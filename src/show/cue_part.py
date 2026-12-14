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
"""Eos-compatible Cue Part model."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

MAX_CUE_PARTS = 20


@dataclass
class CuePart:
    """Sub-timing group inside a ``Step`` (fully compatible with ETC Eos Parts).

    In Eos, a cue can be split into up to 20 Parts (``Part 1..20``). Each Part
    owns a label, independent Up/Down/IFCB fade & delay times, an optional
    curve, and a disjoint set of channel/parameter assignments.

    ``channels`` maps ``channel_number -> set[str]`` of parameter names:
    - An empty ``set()`` means *all* parameters of that channel belong to this Part.
    - A non-empty set (e.g. ``{"pan", "tilt"}``) means only those parameters
      belong to this Part.
    """

    part_number: int
    label: str = ""
    time_in: float = 5.0
    time_out: float = 5.0
    delay_in: float = 0.0
    delay_out: float = 0.0
    time_position: float | None = None
    delay_position: float | None = None
    time_color: float | None = None
    delay_color: float | None = None
    time_beam: float | None = None
    delay_beam: float | None = None
    curve_id: int = 0
    channels: dict[int, set[str]] = field(default_factory=dict)

    def __post_init__(self) -> None:
        self.part_number = max(1, min(MAX_CUE_PARTS, int(self.part_number)))
        self.time_in = max(0.0, float(self.time_in))
        self.time_out = max(0.0, float(self.time_out))
        self.delay_in = max(0.0, float(self.delay_in))
        self.delay_out = max(0.0, float(self.delay_out))
        self.curve_id = max(0, int(self.curve_id))
        normalized: dict[int, set[str]] = {}
        for ch, params in self.channels.items():
            normalized[int(ch)] = {str(p).lower() for p in params}
        self.channels = normalized

    @property
    def effective_time_position(self) -> float:
        """Return Position fade time (inherits ``time_in`` when ``None``)."""
        return self.time_in if self.time_position is None else self.time_position

    @property
    def effective_delay_position(self) -> float:
        """Return Position delay time (inherits ``delay_in`` when ``None``)."""
        return self.delay_in if self.delay_position is None else self.delay_position

    @property
    def effective_time_color(self) -> float:
        """Return Color fade time (inherits ``time_in`` when ``None``)."""
        return self.time_in if self.time_color is None else self.time_color

    @property
    def effective_delay_color(self) -> float:
        """Return Color delay time (inherits ``delay_in`` when ``None``)."""
        return self.delay_in if self.delay_color is None else self.delay_color

    @property
    def effective_time_beam(self) -> float:
        """Return Beam/Optics fade time (inherits ``time_in`` when ``None``)."""
        return self.time_in if self.time_beam is None else self.time_beam

    @property
    def effective_delay_beam(self) -> float:
        """Return Beam/Optics delay time (inherits ``delay_in`` when ``None``)."""
        return self.delay_in if self.delay_beam is None else self.delay_beam

    def has_explicit_family_timing(self, family: str) -> bool:
        """Return True if the given IFCB family has an explicit time or delay."""
        fam = family.lower()
        if fam == "position":
            return self.time_position is not None or self.delay_position is not None
        if fam == "color":
            return self.time_color is not None or self.delay_color is not None
        if fam == "beam":
            return self.time_beam is not None or self.delay_beam is not None
        return False

    def contains(self, channel: int, param: str = "intensity") -> bool:
        """Return True if ``(channel, param)`` is assigned to this Part."""
        if channel not in self.channels:
            return False
        params = self.channels[channel]
        if not params:
            return True
        return param.lower() in params

    def max_end_time(self) -> float:
        """Return the latest fade completion time (excluding Step wait)."""
        return max(
            self.delay_in + self.time_in,
            self.delay_out + self.time_out,
            self.effective_delay_position + self.effective_time_position,
            self.effective_delay_color + self.effective_time_color,
            self.effective_delay_beam + self.effective_time_beam,
        )

    def to_dict(self) -> dict[str, Any]:
        """Serialize to a JSON-compatible dictionary."""
        data: dict[str, Any] = {
            "part_number": self.part_number,
            "label": self.label,
            "time_in": self.time_in,
            "time_out": self.time_out,
            "delay_in": self.delay_in,
            "delay_out": self.delay_out,
        }
        if self.time_position is not None:
            data["time_position"] = self.time_position
        if self.delay_position is not None:
            data["delay_position"] = self.delay_position
        if self.time_color is not None:
            data["time_color"] = self.time_color
        if self.delay_color is not None:
            data["delay_color"] = self.delay_color
        if self.time_beam is not None:
            data["time_beam"] = self.time_beam
        if self.delay_beam is not None:
            data["delay_beam"] = self.delay_beam
        if self.curve_id > 0:
            data["curve_id"] = self.curve_id
        if self.channels:
            data["channels"] = {
                str(ch): sorted(params) for ch, params in sorted(self.channels.items())
            }
        return data

    @classmethod
    def from_dict(
        cls,
        data: dict[str, Any],
        part_number: int | None = None,
    ) -> CuePart:
        """Deserialize from a dictionary (``.olc`` or parsed import dict)."""
        pnum = int(
            part_number if part_number is not None else data.get("part_number", 1)
        )
        raw_channels = data.get("channels", {})
        channels: dict[int, set[str]] = {}
        if isinstance(raw_channels, dict):
            for ch_key, params in raw_channels.items():
                try:
                    ch_int = int(ch_key)
                except (TypeError, ValueError):
                    continue
                if isinstance(params, (list, set, tuple)):
                    channels[ch_int] = {str(p).lower() for p in params}
                else:
                    channels[ch_int] = set()
        elif isinstance(raw_channels, (list, set, tuple)):
            for ch_val in raw_channels:
                try:
                    channels[int(ch_val)] = set()
                except (TypeError, ValueError):
                    continue

        def _opt_float(key: str) -> float | None:
            val = data.get(key)
            return float(val) if val is not None else None

        t_in = float(data.get("time_in", 5.0))
        t_out = float(data.get("time_out", t_in))
        d_in = float(data.get("delay_in", 0.0))
        d_out = float(data.get("delay_out", d_in))

        return cls(
            part_number=pnum,
            label=str(data.get("label", "")),
            time_in=t_in,
            time_out=t_out,
            delay_in=d_in,
            delay_out=d_out,
            time_position=_opt_float("time_position"),
            delay_position=_opt_float("delay_position"),
            time_color=_opt_float("time_color"),
            delay_color=_opt_float("delay_color"),
            time_beam=_opt_float("time_beam"),
            delay_beam=_opt_float("delay_beam"),
            curve_id=int(data.get("curve_id", 0)),
            channels=channels,
        )
