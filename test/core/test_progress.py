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
"""Headless unit tests for the generic Core task progress engine."""

from __future__ import annotations

from unittest.mock import MagicMock

import pytest

from olc.core.app import CoreApplication
from olc.core.progress import TASK_PROGRESS_EVENT, ProgressEvent, ProgressManager


def test_progress_manager_pulse_weighted_phases_and_finish() -> None:
    """ProgressReporter emits pulse, weighted fractions, and clean completion."""
    events: list[ProgressEvent] = []
    mgr = ProgressManager(emitter=events.append)

    with mgr.start("file.import", message="Reading…", phase="reading") as prog:
        assert "file.import" in mgr.active_tasks()
        prog.update(1, 2, "Halfway", phase="parsing", range_start=0.0, range_end=0.5)
        prog.update(2, 2, "Parsed", phase="parsing", range_start=0.0, range_end=0.5)
        prog.update(1, 1, "Applied", phase="apply", range_start=0.5, range_end=1.0)
        prog.finish("Import complete")

    assert mgr.active_tasks() == {}
    assert events[0].fraction is None
    assert events[0].active is True
    assert events[1].fraction == pytest.approx(0.25)
    assert events[2].fraction == pytest.approx(0.5)
    assert events[3].fraction == pytest.approx(1.0)
    assert events[-1].active is False
    assert events[-1].phase == "done"
    assert events[-1].message == "Import complete"


def test_progress_manager_auto_fails_on_exception_and_supports_cancel() -> None:
    """Exiting context with error emits active=False; cancel sets is_cancelled."""
    events: list[ProgressEvent] = []
    mgr = ProgressManager(emitter=events.append)

    with pytest.raises(RuntimeError, match="boom"):
        with mgr.start("calc.heavy", message="Working…"):
            raise RuntimeError("boom")

    assert mgr.active_tasks() == {}
    assert events[-1].active is False
    assert events[-1].phase == "error"
    assert events[-1].message == "boom"

    # Cooperative cancellation
    events.clear()
    with mgr.start("export.pdf", message="Exporting…") as prog:
        assert mgr.cancel("export.pdf") is True
        assert prog.is_cancelled is True
        prog.cancel("Cancelled by user")

    assert events[-1].active is False
    assert events[-1].phase == "cancelled"


def test_core_application_emits_task_progress_event() -> None:
    """CoreApplication.progress publishes ProgressEvent on 'task.progress'."""
    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app = CoreApplication(settings)

    received: list[ProgressEvent] = []
    app.subscribe(TASK_PROGRESS_EVENT, received.append)

    with app.progress.start("custom.task", message="Starting") as prog:
        prog.update(1, 4, "Step 1")
        prog.finish("Done")

    assert len(received) == 3
    assert [e.task_id for e in received] == ["custom.task"] * 3
    assert received[1].fraction == pytest.approx(0.25)
    assert received[2].active is False
