# -*- coding: utf-8 -*-
"""Tests for GoBack per-sequence timing mode and Follow/Wait non-rearming."""

from __future__ import annotations

import time
from unittest.mock import MagicMock

import pytest

from olc.core.app import CoreApplication
from olc.show.cue import Cue
from olc.show.sequence import Sequence, normalize_goback_time_mode
from olc.show.step import Step


def _make_app(go_back_time: float = 2.0) -> CoreApplication:
    settings = MagicMock()
    settings.get_double.side_effect = lambda key: (
        go_back_time if key == "go-back-time" else 0.0
    )
    settings.get_int.return_value = 0
    settings.get_boolean.return_value = False
    settings.get_string.return_value = ""
    app = CoreApplication(settings)
    app.lightshow.patch.patch_empty()
    return app


def _populate_three_cues(
    seq: Sequence,
    *,
    cue1_time: float = 3.0,
    cue2_time: float = 4.0,
    cue2_wait: float = 0.0,
    cue3_time: float = 1.0,
) -> None:
    seq_int = int(seq.index)
    cue1 = Cue(seq_int, 1.0, channels={1: 100}, text="Cue 1")
    step1 = Step(seq.index, cue=cue1, time_in=cue1_time, time_out=cue1_time)
    seq.cues.add(cue1)
    seq.insert_step(1, step1)

    cue2 = Cue(seq_int, 2.0, channels={1: 200}, text="Cue 2")
    step2 = Step(
        seq.index, cue=cue2, time_in=cue2_time, time_out=cue2_time, wait=cue2_wait
    )
    seq.cues.add(cue2)
    seq.insert_step(2, step2)

    cue3 = Cue(seq_int, 3.0, channels={1: 255}, text="Cue 3")
    step3 = Step(seq.index, cue=cue3, time_in=cue3_time, time_out=cue3_time)
    seq.cues.add(cue3)
    seq.insert_step(3, step3)


def test_normalize_goback_time_mode() -> None:
    """Invalid or mixed-case values normalize cleanly."""
    assert normalize_goback_time_mode("default") == "default"
    assert normalize_goback_time_mode("CUT") == "cut"
    assert normalize_goback_time_mode("  Cue ") == "cue"
    assert normalize_goback_time_mode("unknown") == "default"
    assert normalize_goback_time_mode(None) == "default"


def test_resolve_goback_time_modes() -> None:
    """resolve_goback_time honors default, cut, and cue modes (excluding wait)."""
    app = _make_app(go_back_time=2.5)
    seq = app.lightshow.main_playback
    _populate_three_cues(seq, cue1_time=3.5, cue2_time=4.0, cue2_wait=5.0)

    seq.goback_time_mode = "default"
    assert seq.resolve_goback_time(1) == pytest.approx(2.5)

    seq.goback_time_mode = "cut"
    assert seq.resolve_goback_time(1) == pytest.approx(0.0)
    assert seq.resolve_goback_time(2) == pytest.approx(0.0)

    seq.goback_time_mode = "cue"
    assert seq.resolve_goback_time(1) == pytest.approx(3.5)
    # Step 2 has time=4.0 and wait=5.0 -> total_time=9.0, wait excluded => 4.0
    assert seq.resolve_goback_time(2) == pytest.approx(4.0)
    # Out-of-range step falls back to 0.0
    assert seq.resolve_goback_time(99) == pytest.approx(0.0)


def test_set_goback_mode_action_undo_redo() -> None:
    """sequence.set_goback_mode updates main & secondary sequences with Undo/Redo."""
    app = _make_app()
    main_seq = app.lightshow.main_playback
    assert main_seq.goback_time_mode == "default"

    events: list[float] = []
    app.subscribe("sequence.goback_mode_changed", lambda idx: events.append(float(idx)))

    app.action_registry.execute("sequence.set_goback_mode", 1.0, "cut")
    assert main_seq.goback_time_mode == "cut"
    assert events[-1] == pytest.approx(1.0)

    app.history.undo()
    assert main_seq.goback_time_mode == "default"

    app.history.redo()
    assert main_seq.goback_time_mode == "cut"

    # Secondary sequence
    sec = Sequence(2.0, text="Secondary", lightshow=app.lightshow)
    app.lightshow.sequences.append(sec)

    app.action_registry.execute("sequence.set_goback_mode", 2.0, "cue")
    assert sec.goback_time_mode == "cue"
    assert events[-1] == pytest.approx(2.0)

    app.history.undo()
    assert sec.goback_time_mode == "default"


@pytest.mark.parametrize(
    ("mode", "expected_time"),
    [
        ("default", 2.5),
        ("cut", 0.0),
        ("cue", 3.2),
    ],
)
def test_go_back_emits_resolved_goback_time(mode: str, expected_time: float) -> None:
    """Sequence.go_back emits playback.go_back_started with the resolved time."""
    app = _make_app(go_back_time=2.5)
    seq = app.lightshow.main_playback
    _populate_three_cues(seq, cue1_time=3.2, cue2_time=1.0)
    seq.goback_time_mode = mode
    seq.position = 2

    started_payloads: list[dict[str, object]] = []
    app.subscribe("playback.go_back_started", started_payloads.append)

    try:
        assert seq.go_back(None, None) is True
        assert len(started_payloads) == 1
        assert started_payloads[0]["goback_time"] == pytest.approx(expected_time)
    finally:
        seq.stop()
        if seq.thread is not None:
            seq.thread.join(timeout=1.0)


def test_go_back_never_rearms_follow_or_wait() -> None:
    """GoBack onto step 1 does NOT re-arm Follow/Wait on step 2."""
    app = _make_app(go_back_time=0.0)
    seq = app.lightshow.main_playback
    _populate_three_cues(seq, cue1_time=0.0, cue2_time=0.0, cue2_wait=0.05)
    seq.goback_time_mode = "cut"
    seq.position = 2

    try:
        assert seq.go_back(None, None) is True
        thread = seq.thread
        if thread is not None:
            thread.join(timeout=1.0)
        # Wait longer than step2.wait (0.05s) to prove no Follow/Wait timer fires.
        time.sleep(0.15)
        assert seq.position == 1
        assert seq.on_go is False
    finally:
        seq.stop()
        if seq.thread is not None:
            seq.thread.join(timeout=1.0)
