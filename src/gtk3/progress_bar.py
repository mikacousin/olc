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
"""Reusable passive GTK3 progress widget driven by Core ``task.progress`` events."""

from __future__ import annotations

import typing
from typing import Callable, Optional

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk, Pango  # noqa: E402

from olc.core.progress import TASK_PROGRESS_EVENT, ProgressEvent  # noqa: E402

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication


class TaskProgressBar(Gtk.Box):
    """Passive GTK3 progress bar & spinner subscribed to ``task.progress``."""

    def __init__(
        self,
        core: CoreApplication,
        *,
        task_id: Optional[str] = None,
        on_event: Optional[Callable[[ProgressEvent], None]] = None,
    ) -> None:
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self._core = core
        self._task_id = task_id
        self._on_event = on_event
        self._destroyed = False
        self._pulse_source_id: int = 0

        status_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.spinner = Gtk.Spinner()
        status_row.pack_start(self.spinner, False, False, 0)

        self.label = Gtk.Label(label="", xalign=0.0)
        self.label.set_ellipsize(Pango.EllipsizeMode.END)
        self.label.get_style_context().add_class("dim-label")
        status_row.pack_start(self.label, True, True, 0)
        self.pack_start(status_row, False, False, 0)

        self.progress_bar = Gtk.ProgressBar()
        self.progress_bar.set_show_text(True)
        self.progress_bar.set_no_show_all(True)
        self.progress_bar.hide()
        self.pack_start(self.progress_bar, False, False, 0)

        self._core.subscribe(TASK_PROGRESS_EVENT, self._handle_core_event)
        self.connect("destroy", self._on_destroy)

    def _on_destroy(self, *_args: object) -> None:
        self._destroyed = True
        self._stop_pulse()
        self._core.unsubscribe(TASK_PROGRESS_EVENT, self._handle_core_event)

    def _handle_core_event(self, event: object) -> None:
        if self._destroyed or not isinstance(event, ProgressEvent):
            return
        if self._task_id is not None and event.task_id != self._task_id:
            return
        GLib.idle_add(self._apply_event, event)

    def _start_pulse(self) -> None:
        if self._pulse_source_id != 0:
            return
        self._pulse_source_id = GLib.timeout_add(80, self._on_pulse_tick)

    def _stop_pulse(self) -> None:
        if self._pulse_source_id != 0:
            GLib.source_remove(self._pulse_source_id)
            self._pulse_source_id = 0

    def _on_pulse_tick(self) -> bool:
        if self._destroyed:
            self._pulse_source_id = 0
            return False
        self.progress_bar.pulse()
        return True

    def _apply_event(self, event: ProgressEvent) -> bool:
        if self._destroyed:
            return False
        if event.message:
            self.label.set_text(event.message)
        if event.active:
            self.spinner.start()
            self.progress_bar.show()
            if event.fraction is None:
                self.progress_bar.set_text(event.message)
                self._start_pulse()
            else:
                self._stop_pulse()
                self.progress_bar.set_fraction(max(0.0, min(1.0, event.fraction)))
                pct = int(round(event.fraction * 100.0))
                txt = f"{pct}% — {event.message}" if event.message else f"{pct}%"
                self.progress_bar.set_text(txt)
        else:
            self._stop_pulse()
            self.spinner.stop()
            self.progress_bar.hide()

        if self._on_event is not None:
            self._on_event(event)
        return False


class TaskProgressDialog(Gtk.Dialog):
    """Reusable modal GTK3 progress dialog embedding a :class:`TaskProgressBar`."""

    def __init__(
        self,
        parent: Optional[Gtk.Window],
        core: CoreApplication,
        *,
        task_id: str,
        title: str = "Working…",
    ) -> None:
        super().__init__(
            title=title,
            transient_for=parent,
            modal=True,
        )
        self.set_default_size(360, -1)
        self.set_deletable(False)
        self.set_resizable(False)
        area = self.get_content_area()
        area.set_border_width(14)
        area.set_spacing(8)
        self.task_bar = TaskProgressBar(core, task_id=task_id)
        area.pack_start(self.task_bar, True, True, 0)
        self.show_all()
