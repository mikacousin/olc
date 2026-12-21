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

from gi.repository import Gdk, GObject, Gtk, Pango, PangoCairo

from olc.gtk3.widgets.common import (
    create_pango_layout_for_widget,
    create_system_font_description,
    register_system_font_listener,
    rounded_rectangle,
    rounded_rectangle_fill,
)

if typing.TYPE_CHECKING:
    import cairo

    from olc.core.crossfade import CrossFade


# pylint: disable=too-many-instance-attributes
class FaderWidget(Gtk.Scale):
    """Fader widget, inherits from Gtk.scale"""

    __gtype_name__ = "FaderWidget"

    __gsignals__ = {
        "clicked": (GObject.SIGNAL_ACTION, None, ()),
        "double-clicked": (GObject.SIGNAL_ACTION, None, ()),
        "context-menu": (GObject.SIGNAL_ACTION, None, ()),
    }

    DEFAULT_WIDTH = 56

    # pylint: disable=too-many-arguments
    def __init__(
        self,
        *args: typing.Any,  # noqa: ANN401
        text: str = "None",
        red: float = 0.2,
        green: float = 0.2,
        blue: float = 0.2,
        midi: object = None,
        crossfade: "CrossFade | None" = None,
        is_crossfade: bool = False,
        **kwds: typing.Any,  # noqa: ANN401
    ) -> None:
        super().__init__(*args, **kwds)
        self.midi = midi
        self.crossfade = crossfade
        self.is_crossfade = is_crossfade
        self.is_learning = False

        self.red = red
        self.green = green
        self.blue = blue
        self.led = True
        self.pressed = False
        self.led_color: tuple[float, float, float] = (0.85, 0.52, 0.08)
        self.center_detent: bool = False
        self.is_empty: bool = False
        self.detents: list[float] = []
        self.detent_radius: float = 6.0
        self._shift_held: bool = False

        self.text = text

        self.set_size_request(self.DEFAULT_WIDTH, -1)

        self.connect("button-press-event", self.on_press)
        self.add_events(
            Gdk.EventMask.BUTTON_RELEASE_MASK | Gdk.EventMask.POINTER_MOTION_MASK
        )
        self.connect("button-release-event", self.on_release)
        self.connect("motion-notify-event", self._on_motion)
        self.connect("change-value", self._on_change_value)

    def _active_detents(self) -> list[float]:
        if self.detents:
            return self.detents
        return [127.5] if self.center_detent else []

    def _on_motion(self, _tgt: Gtk.Widget, ev: Gdk.EventMotion) -> bool:
        self._shift_held = bool(ev.state & Gdk.ModifierType.SHIFT_MASK)
        return False

    def _on_change_value(
        self, _range: Gtk.Range, _scroll: Gtk.ScrollType, value: float
    ) -> bool:
        """Snap near configured detents unless Shift is held for fine adjustment."""
        detents = self._active_detents()
        if detents and not self._shift_held:
            clamped = max(0.0, min(255.0, float(value)))
            for d in detents:
                if abs(clamped - d) <= self.detent_radius:
                    self.set_value(d)
                    return True
        return False

    def on_press(self, _tgt: Gtk.Widget, ev: Gdk.EventButton) -> bool:
        """Fader pressed"""
        self._shift_held = bool(ev.state & Gdk.ModifierType.SHIFT_MASK)
        if ev.button == 3:
            self.emit("context-menu")
            return True
        if ev.type == Gdk.EventType.DOUBLE_BUTTON_PRESS and ev.button == 1:
            self.emit("double-clicked")
            return True
        self.pressed = True
        self.queue_draw()

        if self.is_crossfade and self.crossfade:
            self.crossfade.manual = True
        return False

    def on_release(self, _tgt: Gtk.Widget, _ev: Gdk.EventButton) -> None:
        """Fader released"""
        self.pressed = False
        self.queue_draw()
        self.emit("clicked")

    def do_draw(self, cr: cairo.Context) -> bool:
        """Draw Fader

        Args:
            cr: Cairo context
        """
        allocation = self.get_allocation()
        width = allocation.width
        height = allocation.height
        radius = 10

        layout = self.get_layout()
        layout_h = layout.get_pixel_size()[1] if layout else 0

        # Draw vertical track
        track_top = layout_h + 10.0
        track_bot = height - 10.0
        track_span = max(1.0, track_bot - track_top - 10.0)

        # Cursor height
        value = self.get_value()
        is_snapped = any(abs(value - d) < 0.25 for d in self._active_detents())

        # Draw lateral graduations (0%, 25%, 50%, 75%, 100%)
        cr.set_line_width(1.0)
        for pct in (0.0, 0.25, 0.5, 0.75, 1.0):
            y_tick = track_bot - 10.0 - pct * track_span
            is_mid = pct == 0.5 and self.center_detent
            if is_mid:
                if is_snapped:
                    cr.set_source_rgba(1.0, 0.85, 0.25, 1.0)
                    tick_len = 10.0
                else:
                    cr.set_source_rgba(0.95, 0.78, 0.25, 0.9)
                    tick_len = 8.0
            else:
                cr.set_source_rgba(0.45, 0.45, 0.48, 0.55)
                tick_len = 5.0 if pct in (0.0, 0.5, 1.0) else 3.0
            cr.move_to((width / 2.0) - 5.0 - tick_len, y_tick)
            cr.line_to((width / 2.0) - 5.0, y_tick)
            cr.move_to((width / 2.0) + 5.0, y_tick)
            cr.line_to((width / 2.0) + 5.0 + tick_len, y_tick)
            cr.stroke()

        if self.is_empty:
            cr.set_source_rgb(0.14, 0.14, 0.15)
        else:
            cr.set_source_rgb(self.red, self.green, self.blue)
        area = ((width / 2) - 3, (width / 2) + 3, track_top, track_bot)
        rounded_rectangle_fill(cr, area, radius / 2)
        cr.set_source_rgb(0.1, 0.1, 0.1)
        rounded_rectangle(cr, area, radius / 2)

        if self.get_inverted():
            h = height - (((height - layout_h - 10 - (20 / 2)) / 255) * value)
        else:
            h = (
                layout_h
                + 10
                + (20 / 2)
                + (((height - layout_h - 10 - (20 / 2)) / 255) * value)
            )

        # Draw LED bar
        if self.led and not self.is_empty:
            lr, lg, lb = self.led_color
            cr.set_source_rgba(lr, lg, lb, 0.95)
            area = ((width / 2) - 2, (width / 2) + 2, h - 10, height - 10)
            rounded_rectangle_fill(cr, area, radius / 2)

        # Draw Cursor
        margin = 3.0
        max_half = max(10.0, (width - (2 * margin)) / 2)
        half_knob = min(18.0, max_half)
        knob_radius = min(6.0, half_knob)
        area = ((width / 2) - half_knob, (width / 2) + half_knob, h - 20, h)

        is_learning = self.is_learning or (
            self.midi is not None and getattr(self.midi, "learning", "") == self.text
        )
        if is_learning:
            if self.pressed:
                cr.set_source_rgb(0.2, 0.1, 0.1)
            else:
                cr.set_source_rgb(0.3, 0.2, 0.2)
        elif self.pressed:
            cr.set_source_rgb(0.5, 0.3, 0.0)
        elif self.is_empty:
            cr.set_source_rgb(0.16, 0.16, 0.17)
        else:
            cr.set_source_rgb(0.24, 0.24, 0.26)
        rounded_rectangle_fill(cr, area, knob_radius)
        cr.set_source_rgb(0.08, 0.08, 0.09)
        rounded_rectangle(cr, area, knob_radius)

        # Center indicator line on fader cap
        cr.set_line_width(1.5)
        if self.is_empty:
            cr.set_source_rgb(0.32, 0.32, 0.34)
        elif is_snapped:
            cr.set_source_rgb(1.0, 0.85, 0.25)
        else:
            cr.set_source_rgb(0.92, 0.92, 0.92)
        cr.move_to((width / 2.0) - half_knob + 4.0, h - 10.0)
        cr.line_to((width / 2.0) + half_knob - 4.0, h - 10.0)
        cr.stroke()
        return False


# pylint: disable=too-many-instance-attributes
class FaderScribbleStrip(Gtk.DrawingArea):
    """Pro-console scribble strip LCD readout placed above each fader."""

    __gtype_name__ = "FaderScribbleStrip"

    __gsignals__ = {
        "double-clicked": (GObject.SIGNAL_ACTION, None, ()),
        "context-menu": (GObject.SIGNAL_ACTION, None, ()),
    }

    WIDTH = 56
    HEIGHT = 54

    def __init__(self, index: int) -> None:
        super().__init__()
        self.index = index
        self.title = ""
        self.value_text = "0%"
        self.badges: list[str] = []
        self.accent_color: tuple[float, float, float] = (0.28, 0.28, 0.30)
        self.is_empty = True
        self.is_active = False

        self.set_size_request(self.WIDTH, self.HEIGHT)
        self.add_events(
            Gdk.EventMask.BUTTON_PRESS_MASK
            | Gdk.EventMask.BUTTON_RELEASE_MASK
            | Gdk.EventMask.TOUCH_MASK
        )
        self.connect("button-press-event", self._on_press)
        register_system_font_listener(self.queue_draw)

    def _on_press(self, _tgt: Gtk.Widget, ev: Gdk.EventButton) -> bool:
        if ev.button == 3:
            self.emit("context-menu")
            return True
        if ev.type == Gdk.EventType.DOUBLE_BUTTON_PRESS and ev.button == 1:
            self.emit("double-clicked")
            return True
        return False

    def do_draw(self, cr: cairo.Context) -> bool:
        """Draw the scribble strip LCD box."""
        alloc = self.get_allocation()
        w = float(alloc.width if alloc.width > 1 else self.WIDTH)
        h = float(alloc.height if alloc.height > 1 else self.HEIGHT)

        # Background LCD panel
        if self.is_empty:
            cr.set_source_rgb(0.11, 0.11, 0.12)
        elif self.is_active:
            cr.set_source_rgb(0.16, 0.17, 0.20)
        else:
            cr.set_source_rgb(0.13, 0.13, 0.15)
        rounded_rectangle_fill(cr, (1, w - 2, 1, h - 2), 6)

        # Top colored category bar
        ar, ag, ab = self.accent_color
        cr.set_source_rgb(ar, ag, ab)
        rounded_rectangle_fill(cr, (2, w - 3, 2, 6), 2)

        # Border
        cr.set_source_rgb(0.06, 0.06, 0.07)
        rounded_rectangle(cr, (1, w - 2, 1, h - 2), 6)

        # Top row: Fader # (left) and Value readout (right)
        idx_layout = create_pango_layout_for_widget(cr, str(self.index))
        idesc = create_system_font_description()
        idesc.set_weight(Pango.Weight.BOLD)
        idesc.set_size(int(7.5 * Pango.SCALE))
        idx_layout.set_font_description(idesc)
        cr.set_source_rgb(0.55, 0.55, 0.58)
        cr.move_to(5.0, 8.0)
        PangoCairo.show_layout(cr, idx_layout)

        if not self.is_empty and self.value_text:
            val_layout = create_pango_layout_for_widget(cr, self.value_text)
            vdesc = create_system_font_description()
            vdesc.set_weight(Pango.Weight.BOLD)
            vdesc.set_size(int(7.5 * Pango.SCALE))
            val_layout.set_font_description(vdesc)
            _vink, vlogical = val_layout.get_pixel_extents()
            cr.set_source_rgb(0.95, 0.85, 0.45)
            cr.move_to(max(18.0, w - vlogical.width - 4.0), 8.0)
            PangoCairo.show_layout(cr, val_layout)

        # Middle: Title (up to 2 lines)
        if self.title:
            t_layout = create_pango_layout_for_widget(cr, self.title)
            tdesc = create_system_font_description()
            tdesc.set_weight(Pango.Weight.BOLD)
            tdesc.set_size(int(7.5 * Pango.SCALE))
            t_layout.set_font_description(tdesc)
            t_layout.set_alignment(Pango.Alignment.CENTER)
            t_layout.set_width(int((w - 6.0) * Pango.SCALE))
            t_layout.set_wrap(Pango.WrapMode.WORD_CHAR)
            t_layout.set_height(-2)
            t_layout.set_ellipsize(Pango.EllipsizeMode.END)
            cr.set_source_rgb(0.90, 0.90, 0.92)
            cr.move_to(3.0, 20.0)
            PangoCairo.show_layout(cr, t_layout)

        # Bottom: Compact badges (SOLO, INHIB, GM, LOCK)
        if self.badges:
            badge_str = " ".join(self.badges)
            b_layout = create_pango_layout_for_widget(cr, badge_str)
            bdesc = create_system_font_description()
            bdesc.set_weight(Pango.Weight.BOLD)
            bdesc.set_size(int(6.5 * Pango.SCALE))
            b_layout.set_font_description(bdesc)
            b_layout.set_alignment(Pango.Alignment.CENTER)
            b_layout.set_width(int((w - 6.0) * Pango.SCALE))
            b_layout.set_ellipsize(Pango.EllipsizeMode.END)
            cr.set_source_rgb(1.0, 0.65, 0.25)
            cr.move_to(3.0, h - 12.0)
            PangoCairo.show_layout(cr, b_layout)

        return False
