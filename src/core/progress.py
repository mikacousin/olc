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
"""UI-agnostic task progress engine for long-running Core operations.

Any long operation (file import, GDTF Share download, heavy calculation, export)
can obtain a :class:`ProgressReporter` via ``app.progress.start(task_id)`` and
emit :class:`ProgressEvent` snapshots on the Core event bus (``"task.progress"``).
UI frontends (GTK3, CLI, Web) simply subscribe and render events passively.
"""

from __future__ import annotations

import threading
from dataclasses import dataclass
from types import TracebackType
from typing import Callable, Optional

TASK_PROGRESS_EVENT = "task.progress"


@dataclass(frozen=True)
class ProgressEvent:
    """Immutable snapshot of a background or long-running task's progress."""

    task_id: str
    phase: str = "running"
    current: int = 0
    total: int = 0
    fraction: Optional[float] = None
    message: str = ""
    active: bool = True


class ProgressReporter:
    """Context manager reporting progress for a single task_id."""

    def __init__(
        self,
        manager: ProgressManager,
        task_id: str,
        *,
        initial_message: str = "",
        initial_phase: str = "running",
    ) -> None:
        self._manager = manager
        self.task_id = task_id
        self._initial_message = initial_message
        self._initial_phase = initial_phase
        self._cancelled = threading.Event()
        self._closed = False
        self._lock = threading.Lock()

    @property
    def is_cancelled(self) -> bool:
        """Return True if cooperative cancellation was requested."""
        return self._cancelled.is_set()

    def request_cancel(self) -> None:
        """Request cooperative cancellation of this task."""
        self._cancelled.set()

    def pulse(self, message: str = "", *, phase: str = "running") -> None:
        """Emit an indeterminate (pulsing) progress update."""
        self._emit(
            ProgressEvent(
                task_id=self.task_id,
                phase=phase,
                current=0,
                total=0,
                fraction=None,
                message=message,
                active=True,
            )
        )

    def update(  # pylint: disable=too-many-arguments
        self,
        current: int,
        total: int,
        message: str = "",
        *,
        phase: str = "running",
        range_start: float = 0.0,
        range_end: float = 1.0,
    ) -> None:
        """Emit a determinate progress update mapped to ``[range_start, range_end]``."""
        if total > 0:
            ratio = max(0.0, min(1.0, float(current) / float(total)))
            lo = max(0.0, min(1.0, float(range_start)))
            hi = max(lo, min(1.0, float(range_end)))
            frac: Optional[float] = lo + (hi - lo) * ratio
        else:
            frac = None
        self._emit(
            ProgressEvent(
                task_id=self.task_id,
                phase=phase,
                current=max(0, int(current)),
                total=max(0, int(total)),
                fraction=frac,
                message=message,
                active=True,
            )
        )

    def finish(self, message: str = "") -> None:
        """Mark the task as completed successfully (``active=False``)."""
        with self._lock:
            if self._closed:
                return
            self._closed = True
        self._manager._publish(  # pylint: disable=protected-access
            ProgressEvent(
                task_id=self.task_id,
                phase="done",
                current=1,
                total=1,
                fraction=1.0,
                message=message,
                active=False,
            )
        )

    def fail(self, message: str) -> None:
        """Mark the task as failed (``active=False``)."""
        with self._lock:
            if self._closed:
                return
            self._closed = True
        self._manager._publish(  # pylint: disable=protected-access
            ProgressEvent(
                task_id=self.task_id,
                phase="error",
                current=0,
                total=0,
                fraction=None,
                message=message,
                active=False,
            )
        )

    def cancel(self, message: str = "") -> None:
        """Mark the task as cancelled (``active=False``)."""
        self._cancelled.set()
        with self._lock:
            if self._closed:
                return
            self._closed = True
        self._manager._publish(  # pylint: disable=protected-access
            ProgressEvent(
                task_id=self.task_id,
                phase="cancelled",
                current=0,
                total=0,
                fraction=None,
                message=message,
                active=False,
            )
        )

    def _emit(self, event: ProgressEvent) -> None:
        with self._lock:
            if self._closed:
                return
        self._manager._publish(event)  # pylint: disable=protected-access

    def __enter__(self) -> ProgressReporter:
        if self._initial_message:
            self.pulse(self._initial_message, phase=self._initial_phase)
        return self

    def __exit__(
        self,
        exc_type: Optional[type[BaseException]],
        exc_val: Optional[BaseException],
        _exc_tb: Optional[TracebackType],
    ) -> None:
        if not self._closed:
            if exc_val is not None:
                self.fail(str(exc_val))
            elif self.is_cancelled:
                self.cancel()
            else:
                self.finish()


class ProgressManager:
    """Thread-safe registry and publisher of :class:`ProgressEvent` snapshots."""

    def __init__(
        self,
        emitter: Optional[Callable[[ProgressEvent], None]] = None,
    ) -> None:
        self._emitter = emitter
        self._lock = threading.RLock()
        self._active: dict[str, ProgressEvent] = {}
        self._reporters: dict[str, ProgressReporter] = {}

    def start(
        self,
        task_id: str,
        *,
        message: str = "",
        phase: str = "running",
    ) -> ProgressReporter:
        """Create a :class:`ProgressReporter` tracked under *task_id*."""
        reporter = ProgressReporter(
            self, task_id, initial_message=message, initial_phase=phase
        )
        with self._lock:
            self._reporters[task_id] = reporter
        return reporter

    def cancel(self, task_id: str) -> bool:
        """Request cancellation of an active task by *task_id*."""
        with self._lock:
            rep = self._reporters.get(task_id)
        if rep is None:
            return False
        rep.request_cancel()
        return True

    def active_tasks(self) -> dict[str, ProgressEvent]:
        """Return a shallow snapshot of currently active tasks."""
        with self._lock:
            return dict(self._active)

    def _publish(self, event: ProgressEvent) -> None:
        with self._lock:
            if event.active:
                self._active[event.task_id] = event
            else:
                self._active.pop(event.task_id, None)
                self._reporters.pop(event.task_id, None)
        if self._emitter is not None:
            self._emitter(event)
