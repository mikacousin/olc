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

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Mapping, Sequence


def group_channel_times(
    channel_time: Mapping[int, ChannelTime] | None,
    max_channel: int | None = None,
) -> list[tuple[float, float, list[int]]]:
    """Group channels sharing the same ``(delay, time)`` pair.

    Args:
        channel_time: Mapping of channel number to ``ChannelTime``.
        max_channel: Optional upper bound on channel numbers to include.

    Returns:
        Sorted list of ``(delay, time, sorted_channels)`` tuples.
    """
    if not channel_time:
        return []
    grouped: dict[tuple[float, float], list[int]] = {}
    for ch, ct in channel_time.items():
        if max_channel is not None and ch > max_channel:
            continue
        key = (round(float(ct.delay), 3), round(float(ct.time), 3))
        grouped.setdefault(key, []).append(ch)
    result: list[tuple[float, float, list[int]]] = []
    for (delay, time_val), channels in grouped.items():
        channels.sort()
        result.append((delay, time_val, channels))
    result.sort(key=lambda item: (item[0], item[1], item[2][0]))
    return result


def format_channel_ranges(
    channels: Sequence[int],
    max_groups: int | None = None,
) -> str:
    """Format a sequence of channel numbers into compact ranges (e.g. ``1-4, 7``).

    Args:
        channels: Channel numbers (will be sorted and deduplicated).
        max_groups: Optional cap on the number of range tokens shown before ``...``.

    Returns:
        Human-readable compact range string.
    """
    unique = sorted(set(channels))
    if not unique:
        return ""
    tokens: list[str] = []
    start = prev = unique[0]
    for ch in unique[1:]:
        if ch == prev + 1:
            prev = ch
        else:
            tokens.append(f"{start}-{prev}" if start != prev else str(start))
            start = prev = ch
    tokens.append(f"{start}-{prev}" if start != prev else str(start))
    if max_groups is not None and len(tokens) > max_groups:
        return ", ".join(tokens[:max_groups]) + ", ..."
    return ", ".join(tokens)


class ChannelTime:
    """Give a specific time to some channels in a step

    Attributes:
        delay (float): specific delay in seconds
        time (float): specific time in seconds
    """

    def __init__(self, delay: float = 0.0, time: float = 0.0) -> None:
        self.delay = delay
        self.time = time

    def get_delay(self) -> float:
        """Get specific delay

        Returns:
            Delay in seconds
        """
        return self.delay

    def get_time(self) -> float:
        """Get specific time

        Returns:
            Time in seconds
        """
        return self.time

    def set_delay(self, delay: float) -> None:
        """Set specific delay

        Args:
            delay: Delay in seconds
        """
        if isinstance(delay, float) and delay >= 0:
            self.delay = delay

    def set_time(self, time: float) -> None:
        """Set specific time

        Args:
            time: Time in seconds
        """
        if isinstance(time, float) and time >= 0:
            self.time = time
