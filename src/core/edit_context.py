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
"""Active editing context (Live vs Blind Cue / Independent / Parts / Groups)."""

from __future__ import annotations

import dataclasses
from typing import Literal

EditMode = Literal["live", "blind_cue", "blind_independent", "channel_time", "group"]


@dataclasses.dataclass(frozen=True)
class EditContext:
    """Describes the currently active editing target for CLI commands."""

    mode: EditMode = "live"
    sequence_id: int = 1
    step_index: int | None = None
    cue_number: float | None = None
    independent_number: int | None = None
    group_number: float | None = None

    @property
    def is_live(self) -> bool:
        """Return True when commands target Live stage output."""
        return self.mode == "live"

    def format_badge(self) -> tuple[str, str]:
        """Return (display_label, hex_color) for the CLI prompt and Virtual Console."""
        if self.mode == "blind_cue":
            if self.cue_number is not None:
                cue_txt = (
                    f"{int(self.cue_number)}"
                    if float(self.cue_number).is_integer()
                    else f"{self.cue_number:g}"
                )
                return f"Blind · Seq {self.sequence_id} Cue {cue_txt}", "#4FC3F7"
            return f"Blind · Seq {self.sequence_id}", "#4FC3F7"
        if self.mode == "blind_independent":
            if self.independent_number is not None:
                return f"Blind · Inde {self.independent_number}", "#4DD0E1"
            return "Blind · Independents", "#4DD0E1"
        if self.mode == "channel_time":
            if self.cue_number is not None:
                cue_txt = (
                    f"{int(self.cue_number)}"
                    if float(self.cue_number).is_integer()
                    else f"{self.cue_number:g}"
                )
                return f"Parts · Cue {cue_txt}", "#80CBC4"
            return "Parts", "#80CBC4"
        if self.mode == "group":
            if self.group_number is not None:
                grp_txt = (
                    f"{int(self.group_number)}"
                    if float(self.group_number).is_integer()
                    else f"{self.group_number:g}"
                )
                return f"Groups · {grp_txt}", "#CE93D8"
            return "Groups", "#CE93D8"
        return "Live", "#FFD54F"


__all__ = ["EditContext", "EditMode"]
