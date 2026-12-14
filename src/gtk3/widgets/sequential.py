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

import math
import typing

import cairo
from gi.repository import Gdk, Gtk, Pango

from olc.define import MAX_CHANNELS, time_to_string
from olc.gtk3.widgets.common import (
    TextAnchor,
    draw_cached_numeric_text,
    register_system_font_listener,
)
from olc.show.channel_time import group_channel_times

if typing.TYPE_CHECKING:
    from collections.abc import Callable

    from olc.show.lightshow import LightShow
    from olc.show.sequence import Sequence


# pylint: disable=too-many-instance-attributes
class SequentialWidget(Gtk.Widget):
    """Crossfade widget"""

    __gtype_name__ = "SequentialWidget"

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def __init__(
        self,
        lightshow: LightShow | None,
        main_sequence_getter: Callable[[], Sequence | None] | None = None,
    ) -> None:
        if lightshow is None:
            return
        self.lightshow = lightshow
        self._main_sequence_getter = main_sequence_getter
        self.position_a = 0
        self.position_b = 0
        self.total_time = 5.0
        self.time_in = 5.0
        self.time_out = 5.0
        self.delay_in = 0.0
        self.delay_out = 0.0
        self.wait = 0.0
        self.curve_id: int = 0
        self.channel_time: dict[typing.Any, typing.Any] = {}
        self.parts: dict[int, typing.Any] = {}
        self.sync_from_sequence(self._get_main_sequence(), redraw=False)

        Gtk.Widget.__init__(self)
        self.set_size_request(240, 260)
        register_system_font_listener(self.queue_draw)

    def _get_main_sequence(self) -> Sequence | None:
        """Return the active Main Sequence."""
        if self._main_sequence_getter is not None:
            seq = self._main_sequence_getter()
            if seq is not None:
                return seq
        return getattr(self.lightshow, "main_playback", None)

    def sync_from_sequence(
        self,
        seq: Sequence | None = None,
        *,
        redraw: bool = True,
    ) -> None:
        """Reload crossfade timing display from *seq*."""
        target = seq if seq is not None else self._get_main_sequence()
        if target is not None and target.last > 1:
            position = target.position
            next_idx = position + 1 if position + 1 < len(target.steps) else position
            step = target.steps[next_idx]
            self.total_time = step.total_time
            self.time_in = step.time_in
            self.time_out = step.time_out
            self.delay_in = step.delay_in
            self.delay_out = step.delay_out
            self.wait = step.wait
            self.curve_id = int(getattr(step, "curve_id", 0))
            self.channel_time = step.channel_time
            self.parts = getattr(step, "parts", {}) or {}
        else:
            self.total_time = 5.0
            self.time_in = 5.0
            self.time_out = 5.0
            self.delay_in = 0.0
            self.delay_out = 0.0
            self.wait = 0.0
            self.curve_id = 0
            self.channel_time = {}
            self.parts = {}
        self.position_a = 0
        self.position_b = 0
        if redraw:
            self.queue_draw()

    def _calculate_times(self) -> tuple[float, float]:
        if self.time_in + self.delay_in > self.time_out + self.delay_out:
            time_max = self.time_in + self.delay_in
            time_min = self.time_out + self.delay_out
        else:
            time_max = self.time_out + self.delay_out
            time_min = self.time_in + self.delay_in

        # Add Wait Time
        time_max = time_max + self.wait
        time_min = time_min + self.wait
        return time_max, time_min

    # pylint: disable=too-many-locals
    def _grouped_channel_times(
        self,
    ) -> list[tuple[float, float, list[int], str, bool]]:
        """Return rows ``(delay, time, channels, label, is_part)`` for Parts & CTs."""
        rows: list[tuple[float, float, list[int], str, bool]] = []
        if self.parts:
            for pnum in sorted(self.parts):
                if pnum <= 1:
                    continue
                part = self.parts[pnum]
                chs = sorted(ch for ch in part.channels if ch <= MAX_CHANNELS)
                lbl = f"P{pnum}"
                rows.append((float(part.delay_in), float(part.time_in), chs, lbl, True))
        if self.channel_time:
            for delay, time_val, channels in group_channel_times(
                self.channel_time, max_channel=MAX_CHANNELS
            ):
                lbl = str(channels[0]) if len(channels) == 1 else f"{len(channels)}ch"
                rows.append((delay, time_val, channels, lbl, False))
        return rows

    def _channel_time_band_height(self, group_count: int | None = None) -> int:
        """Vertical space reserved at the bottom for grouped channel-time rows."""
        count = (
            group_count
            if group_count is not None
            else len(self._grouped_channel_times())
        )
        return count * 12

    def do_draw(self, cr: cairo.Context) -> bool:
        """Draw crossfade widget

        Args:
            cr: Cairo context
        """
        time_max, time_min = self._calculate_times()
        allocation = self.get_allocation()
        ct_groups = self._grouped_channel_times()
        ct_height = self._channel_time_band_height(len(ct_groups))

        # Change height to draw grouped channel times without forcing excessive height
        target_h = 260 + ct_height
        if self.get_size_request() != (240, target_h):
            self.set_size_request(240, target_h)

        if self.total_time != 0:
            inter = (allocation.width - 32) / self.total_time
        else:
            inter = 0
        wait_x = inter * self.wait if self.wait > 0 else 0

        self._draw_background_frame(cr, allocation)
        self._draw_time_line(cr, allocation, inter)

        if self.wait > 0:
            self._draw_wait(cr, allocation, inter)

        if self.delay_out:
            self._draw_delay_out(cr, inter, wait_x)

        if self.delay_in:
            self._draw_delay_in(cr, allocation, inter, wait_x)

        self._draw_channel_times(cr, allocation, inter, wait_x)

        # Calculate coords for lines and cursors
        out_start_x, out_start_y, out_end_x, out_end_y, out_angle = (
            self._calc_out_coords(allocation, inter, wait_x)
        )
        in_start_x, in_start_y, in_end_x, in_end_y, in_angle = self._calc_in_coords(
            allocation, inter, wait_x
        )

        self._draw_out_line(
            cr, out_start_x, out_start_y, out_end_x, out_end_y, allocation
        )
        self._draw_x1_cursor(
            cr, inter, wait_x, out_start_x, out_start_y, out_end_x, out_end_y, out_angle
        )

        self._draw_in_line(cr, in_start_x, in_start_y, in_end_x, in_end_y, allocation)
        self._draw_x2_cursor(
            cr, inter, wait_x, in_start_x, in_start_y, in_end_x, in_end_y, in_angle
        )

        self._draw_times_number(cr, allocation, inter, time_max, time_min)
        if self.curve_id > 0:
            curve = self._get_active_curve()
            if curve is not None:
                c_name = getattr(curve, "name", "") or f"C{self.curve_id}"
                cr.set_source_rgb(0.45, 0.85, 0.55)
                draw_cached_numeric_text(
                    cr,
                    allocation.width - 10,
                    16,
                    f"C{self.curve_id}: {c_name}",
                    10,
                    weight=Pango.Weight.BOLD,
                    anchor=TextAnchor.BASELINE_RIGHT,
                )

        return False

    def _draw_background_frame(
        self, cr: cairo.Context, allocation: Gdk.Rectangle
    ) -> None:
        bg_color = self.get_style_context().get_background_color(Gtk.StateFlags.NORMAL)
        cr.set_source_rgba(bg_color.red, bg_color.green, bg_color.blue, bg_color.alpha)
        cr.paint()

        if self.position_a or self.position_b:  # Red filter in fades
            cr.set_source_rgba(1, 0, 0, 0.1)
        cr.rectangle(0, 0, allocation.width, allocation.height)
        cr.fill()

        cr.set_source_rgb(0.3, 0.3, 0.3)
        cr.rectangle(0, 0, allocation.width, allocation.height)
        cr.stroke()

    def _draw_time_line(
        self, cr: cairo.Context, allocation: Gdk.Rectangle, inter: float
    ) -> None:
        fg_color = self.get_style_context().get_color(Gtk.StateFlags.NORMAL)
        cr.set_source_rgba(fg_color.red, fg_color.green, fg_color.blue, fg_color.alpha)
        cr.set_line_width(1)

        cr.move_to(16, 24)
        cr.line_to(allocation.width - 16, 24)
        cr.line_to(allocation.width - 16, 18)

        cr.move_to(16, 24)
        cr.line_to(16, 18)

        for i in range(int(self.total_time - 1)):
            cr.move_to(16 + (inter * (i + 1)), 24)
            cr.line_to(16 + (inter * (i + 1)), 18)
        cr.stroke()

    def _draw_wait(
        self, cr: cairo.Context, allocation: Gdk.Rectangle, inter: float
    ) -> None:
        cr.set_source_rgb(0.2, 0.2, 0.2)
        if self.position_a or self.position_b:
            cr.set_source_rgba(1, 0, 0, 0.1)
        cr.set_line_width(1)
        cr.rectangle(
            16,
            40,
            (inter * self.wait),
            allocation.height - 70 - self._channel_time_band_height(),
        )
        cr.fill()

        cr.set_source_rgb(0.5, 0.5, 0.9)
        cr.set_line_width(3)
        cr.move_to(16, 40)
        cr.line_to(16 + (inter * self.wait), 40)
        cr.stroke()

        cr.set_source_rgb(0.9, 0.5, 0.5)
        cr.set_line_width(3)
        base_y = allocation.height - 32 - self._channel_time_band_height()
        cr.move_to(16, base_y)
        cr.line_to(16 + (inter * self.wait), base_y)
        cr.stroke()

        cr.set_source_rgb(0.9, 0.9, 0.9)
        draw_cached_numeric_text(
            cr,
            12 + (inter * self.wait),
            16,
            time_to_string(self.wait),
            12,
            weight=Pango.Weight.BOLD,
            anchor=TextAnchor.BASELINE_LEFT,
        )

    def _draw_delay_out(self, cr: cairo.Context, inter: float, wait_x: float) -> None:
        cr.set_source_rgb(0.5, 0.5, 0.9)
        cr.set_line_width(3)
        cr.move_to(16 + wait_x, 40)
        cr.line_to(16 + wait_x + (inter * self.delay_out), 40)
        cr.stroke()
        cr.set_source_rgb(0.9, 0.9, 0.9)
        draw_cached_numeric_text(
            cr,
            12 + wait_x + (inter * self.delay_out),
            16,
            time_to_string(self.delay_out + self.wait),
            12,
            weight=Pango.Weight.BOLD,
            anchor=TextAnchor.BASELINE_LEFT,
        )

    def _draw_delay_in(
        self, cr: cairo.Context, allocation: Gdk.Rectangle, inter: float, wait_x: float
    ) -> None:
        cr.set_source_rgb(0.9, 0.5, 0.5)
        cr.set_line_width(3)
        base_y = allocation.height - 32 - self._channel_time_band_height()
        cr.move_to(16 + wait_x, base_y)
        cr.line_to(16 + wait_x + (inter * self.delay_in), base_y)
        cr.stroke()
        cr.set_source_rgb(0.9, 0.9, 0.9)
        draw_cached_numeric_text(
            cr,
            12 + wait_x + (inter * self.delay_in),
            16,
            time_to_string(self.delay_in + self.wait),
            12,
            weight=Pango.Weight.BOLD,
            anchor=TextAnchor.BASELINE_LEFT,
        )

    def _draw_channel_times(
        self, cr: cairo.Context, allocation: Gdk.Rectangle, inter: float, wait_x: float
    ) -> None:
        groups = self._grouped_channel_times()
        drawn_times: set[float] = {round(self.total_time, 3)}
        if self.wait > 0:
            drawn_times.add(round(self.wait, 3))
        if self.delay_in:
            drawn_times.add(round(self.delay_in + self.wait, 3))
        if self.delay_out:
            drawn_times.add(round(self.delay_out + self.wait, 3))

        for ct_nb, (delay, time, channels, label, is_part) in enumerate(
            reversed(groups)
        ):
            self._draw_channel_info(
                cr,
                allocation,
                inter,
                wait_x,
                ct_nb,
                label,
                delay,
                time,
                is_part=is_part,
            )
            self._draw_channel_cursor(
                cr,
                allocation,
                inter,
                wait_x,
                ct_nb,
                channels,
                delay,
                time,
                is_part=is_part,
            )

            t = delay + time + self.wait
            t_key = round(t, 3)
            if t_key not in drawn_times:
                drawn_times.add(t_key)
                cr.set_source_rgb(0.9, 0.9, 0.9)
                draw_cached_numeric_text(
                    cr,
                    12 + (inter * delay) + (inter * time) + wait_x,
                    16,
                    time_to_string(t),
                    12,
                    weight=Pango.Weight.BOLD,
                    anchor=TextAnchor.BASELINE_LEFT,
                )

            if delay:
                d_key = round(delay + self.wait, 3)
                if d_key not in drawn_times:
                    drawn_times.add(d_key)
                    cr.set_source_rgb(0.9, 0.9, 0.9)
                    draw_cached_numeric_text(
                        cr,
                        12 + (inter * delay) + wait_x,
                        16,
                        time_to_string(delay + self.wait),
                        12,
                        weight=Pango.Weight.BOLD,
                        anchor=TextAnchor.BASELINE_LEFT,
                    )

    def _draw_channel_info(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        cr: cairo.Context,
        allocation: Gdk.Rectangle,
        inter: float,
        wait_x: float,
        ct_nb: int,
        label: str,
        delay: float,
        time: float,
        *,
        is_part: bool = False,
    ) -> None:
        if is_part:
            cr.set_source_rgb(0.35, 0.78, 0.95)
        else:
            cr.set_source_rgb(0.9, 0.6, 0.2)
        draw_cached_numeric_text(
            cr,
            (inter * delay) + wait_x,
            allocation.height - 4 - (ct_nb * 12),
            label,
            10,
            weight=Pango.Weight.BOLD,
            anchor=TextAnchor.BASELINE_LEFT,
        )

        cr.set_source_rgb(0.5, 0.5, 0.5)
        cr.set_line_width(1)
        cr.move_to(16 + (inter * delay) + wait_x, allocation.height - 8 - (ct_nb * 12))
        cr.line_to(
            16 + (inter * delay) + (inter * time) + wait_x,
            allocation.height - 8 - (ct_nb * 12),
        )
        cr.stroke()

        cr.set_dash([8.0, 6.0])
        cr.move_to(16 + (inter * delay) + wait_x, 24)
        cr.line_to(16 + (inter * delay) + wait_x, allocation.height)
        cr.move_to(16 + (inter * delay) + (inter * time) + wait_x, 24)
        cr.line_to(16 + (inter * delay) + (inter * time) + wait_x, allocation.height)
        cr.stroke()
        cr.set_dash([])

    def _draw_channel_cursor(  # pylint: disable=too-many-arguments, too-many-positional-arguments
        self,
        cr: cairo.Context,
        allocation: Gdk.Rectangle,
        inter: float,
        wait_x: float,
        ct_nb: int,
        channels: list[int],
        delay: float,
        time: float,
        *,
        is_part: bool = False,
    ) -> None:
        main_seq = self._get_main_sequence()
        if main_seq is None:
            return
        position = main_seq.position
        if position < 0 or position + 1 >= len(main_seq.steps):
            return
        step_a = main_seq.steps[position]
        step_b = main_seq.steps[position + 1]
        all_down = bool(channels) and all(
            (step_b.cue.channels.get(ch, 0) if step_b.cue is not None else 0)
            < (step_a.cue.channels.get(ch, 0) if step_a.cue is not None else 0)
            for ch in channels
        )
        pos_time = self.position_a if all_down else self.position_b

        if pos_time > inter * delay + wait_x:
            if pos_time > (inter * delay) + (inter * time) + wait_x:
                position_channeltime = (inter * delay) + (inter * time) + wait_x
            else:
                position_channeltime = pos_time
            if is_part:
                cr.set_source_rgb(0.35, 0.78, 0.95)
            else:
                cr.set_source_rgb(0.9, 0.6, 0.2)
            cr.move_to(16 + position_channeltime, allocation.height - 12 - (ct_nb * 12))
            cr.line_to(16 + position_channeltime, allocation.height - 4 - (ct_nb * 12))
            cr.stroke()
        else:
            if is_part:
                cr.set_source_rgb(0.35, 0.78, 0.95)
            else:
                cr.set_source_rgb(0.9, 0.6, 0.2)
            cr.move_to(
                16 + (inter * delay) + wait_x, allocation.height - 12 - (ct_nb * 12)
            )
            cr.line_to(
                16 + (inter * delay) + wait_x, allocation.height - 4 - (ct_nb * 12)
            )
            cr.stroke()

    def _calc_out_coords(
        self, allocation: Gdk.Rectangle, inter: float, wait_x: float
    ) -> tuple[float, float, float, float, float]:
        start_x = wait_x + (inter * self.delay_out) + 16
        start_y = 40.0
        end_x = 16 + wait_x + (inter * self.delay_out) + (inter * self.time_out)
        end_y = float(allocation.height - 32 - self._channel_time_band_height())
        angle = math.atan2(end_y - start_y, end_x - start_x)
        return start_x, start_y, end_x, end_y, angle

    def _calc_in_coords(
        self, allocation: Gdk.Rectangle, inter: float, wait_x: float
    ) -> tuple[float, float, float, float, float]:
        start_x = wait_x + 16 + (inter * self.delay_in)
        start_y = float(allocation.height - 32 - self._channel_time_band_height())
        end_x = 16 + wait_x + (inter * self.delay_in) + (inter * self.time_in)
        end_y = 40.0
        angle = math.atan2(end_y - start_y, end_x - start_x)
        return start_x, start_y, end_x, end_y, angle

    def _get_active_curve(self) -> typing.Any:  # noqa: ANN401
        """Return the Curve object for self.curve_id if > 0 and present."""
        if self.curve_id <= 0 or self.lightshow is None:
            return None
        curves = getattr(self.lightshow, "curves", None)
        if curves is None or not hasattr(curves, "get_curve"):
            return None
        return curves.get_curve(self.curve_id)

    def _eval_curve(self, t: float) -> float:
        """Evaluate normalized curve progress in [0.0, 1.0]."""
        tc = max(0.0, min(1.0, float(t)))
        curve = self._get_active_curve()
        if curve is None:
            return tc
        try:
            return max(0.0, min(1.0, float(curve.evaluate_normalized(tc))))
        except NotImplementedError:
            idx = max(0, min(255, round(tc * 255.0)))
            return max(0.0, min(1.0, float(curve.values_array[idx]) / 255.0))

    def _draw_curved_ramp(
        self,
        cr: cairo.Context,
        start_x: float,
        start_y: float,
        end_x: float,
        end_y: float,
    ) -> float:
        """Draw linear or curved ramp and return final tangent angle."""
        if self._get_active_curve() is None:
            cr.move_to(start_x, start_y)
            cr.line_to(end_x, end_y)
            cr.stroke()
            return math.atan2(end_y - start_y, end_x - start_x)

        steps = 48
        dx = end_x - start_x
        dy = end_y - start_y
        cr.move_to(start_x, start_y + self._eval_curve(0.0) * dy)
        prev_x, prev_y = start_x, start_y + self._eval_curve(0.0) * dy
        last_x, last_y = prev_x, prev_y
        for idx in range(1, steps + 1):
            t = idx / float(steps)
            px = start_x + t * dx
            py = start_y + self._eval_curve(t) * dy
            cr.line_to(px, py)
            prev_x, prev_y = last_x, last_y
            last_x, last_y = px, py
        cr.stroke()
        return math.atan2(last_y - prev_y, last_x - prev_x)

    def _draw_out_line(
        self,
        cr: cairo.Context,
        start_x: float,
        start_y: float,
        end_x: float,
        end_y: float,
        allocation: Gdk.Rectangle,
    ) -> None:
        cr.set_source_rgb(0.5, 0.5, 0.9)
        cr.set_line_width(3)
        angle = self._draw_curved_ramp(cr, start_x, start_y, end_x, end_y)

        cr.move_to(end_x, 24)
        cr.line_to(end_x, allocation.height)
        cr.set_dash([8.0, 6.0])
        cr.stroke()
        cr.set_dash([])

        self._draw_arrow(cr, end_x, end_y, angle)

    def _draw_in_line(
        self,
        cr: cairo.Context,
        start_x: float,
        start_y: float,
        end_x: float,
        end_y: float,
        allocation: Gdk.Rectangle,
    ) -> None:
        cr.set_source_rgb(0.9, 0.5, 0.5)
        cr.set_line_width(3)
        angle = self._draw_curved_ramp(cr, start_x, start_y, end_x, end_y)

        cr.move_to(end_x, 24)
        cr.line_to(end_x, allocation.height)
        cr.set_dash([8.0, 6.0])
        cr.stroke()
        cr.set_dash([])

        self._draw_arrow(cr, end_x, end_y, angle)

    def _draw_arrow(
        self, cr: cairo.Context, end_x: float, end_y: float, angle: float
    ) -> None:
        arrow_lenght = 12
        arrow_degrees = 10
        x1 = end_x + arrow_lenght * math.cos(angle - arrow_degrees)
        y1 = end_y + arrow_lenght * math.sin(angle - arrow_degrees)
        x2 = end_x + arrow_lenght * math.cos(angle + arrow_degrees)
        y2 = end_y + arrow_lenght * math.sin(angle + arrow_degrees)
        cr.move_to(end_x, end_y)
        cr.line_to(x1, y1)
        cr.line_to(x2, y2)
        cr.close_path()
        cr.fill()

    def _draw_x1_cursor(
        self,
        cr: cairo.Context,
        inter: float,
        wait_x: float,
        start_x: float,
        start_y: float,
        end_x: float,
        end_y: float,
        _angle: float,
    ) -> None:
        x1 = start_x + self.position_a - wait_x - (inter * self.delay_out)
        if (not wait_x or self.position_a > wait_x) and (
            not self.delay_out or self.position_a > (inter * self.delay_out) + wait_x
        ):
            span = end_x - start_x
            t = (x1 - start_x) / span if span > 1e-6 else 1.0
            y1 = start_y + self._eval_curve(t) * (end_y - start_y)
        else:
            y1 = start_y

        if x1 > end_x:
            x1 = end_x
            y1 = start_y + self._eval_curve(1.0) * (end_y - start_y)

        cr.set_source_rgb(0.9, 0.6, 0.2)
        cr.arc(x1, y1, 8, 0, 2 * math.pi)
        cr.fill()

        cr.set_source_rgb(0.9, 0.9, 0.9)
        draw_cached_numeric_text(
            cr, x1, y1, "A", 10, weight=Pango.Weight.BOLD, anchor=TextAnchor.CENTER
        )

    def _draw_x2_cursor(
        self,
        cr: cairo.Context,
        inter: float,
        wait_x: float,
        start_x: float,
        start_y: float,
        end_x: float,
        end_y: float,
        _angle: float,
    ) -> None:
        x1 = start_x + self.position_b - wait_x - (inter * self.delay_in)
        if (not wait_x or self.position_b > wait_x) and (
            not self.delay_in or self.position_b > ((inter * self.delay_in) + wait_x)
        ):
            span = end_x - start_x
            t = (x1 - start_x) / span if span > 1e-6 else 1.0
            y1 = start_y + self._eval_curve(t) * (end_y - start_y)
        else:
            y1 = start_y

        if x1 > end_x:
            x1 = end_x
            y1 = start_y + self._eval_curve(1.0) * (end_y - start_y)

        cr.set_source_rgb(0.9, 0.6, 0.2)
        cr.arc(x1, y1, 8, 0, 2 * math.pi)
        cr.fill()

        cr.set_source_rgb(0.9, 0.9, 0.9)
        draw_cached_numeric_text(
            cr, x1, y1, "B", 10, weight=Pango.Weight.BOLD, anchor=TextAnchor.CENTER
        )

    def _draw_times_number(
        self,
        cr: cairo.Context,
        allocation: Gdk.Rectangle,
        inter: float,
        time_max: float,
        time_min: float,
    ) -> None:
        cr.set_source_rgb(0.9, 0.9, 0.9)
        draw_cached_numeric_text(
            cr,
            12,
            16,
            "0",
            12,
            weight=Pango.Weight.BOLD,
            anchor=TextAnchor.BASELINE_LEFT,
        )
        draw_cached_numeric_text(
            cr,
            allocation.width - 24,
            16,
            time_to_string(self.total_time),
            12,
            weight=Pango.Weight.BOLD,
            anchor=TextAnchor.BASELINE_LEFT,
        )

        if time_max != self.total_time:
            draw_cached_numeric_text(
                cr,
                12 + (inter * time_max),
                16,
                time_to_string(time_max),
                12,
                weight=Pango.Weight.BOLD,
                anchor=TextAnchor.BASELINE_LEFT,
            )

        if time_min != time_max:
            draw_cached_numeric_text(
                cr,
                12 + (inter * time_min),
                16,
                time_to_string(time_min),
                12,
                weight=Pango.Weight.BOLD,
                anchor=TextAnchor.BASELINE_LEFT,
            )

    def do_realize(self) -> None:
        """Realize widget"""
        allocation = self.get_allocation()
        attr = Gdk.WindowAttr()
        attr.window_type = Gdk.WindowType.CHILD
        attr.x = allocation.x
        attr.y = allocation.y
        attr.width = allocation.width
        attr.height = allocation.height
        attr.visual = self.get_visual()
        attr.event_mask = self.get_events() | Gdk.EventMask.EXPOSURE_MASK
        wat = Gdk.WindowAttributesType
        mask = wat.X | wat.Y | wat.VISUAL
        window = Gdk.Window(self.get_parent_window(), attr, mask)
        self.set_window(window)
        self.register_window(window)
        self.set_realized(True)
        window.set_background_pattern(None)
