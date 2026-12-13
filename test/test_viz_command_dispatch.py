"""Tests for atomic cancellation of timed-out GTK viz commands."""

from __future__ import annotations

import threading
import time
import typing
from unittest.mock import patch

from olc.gtk3.application import Application


def test_dispatch_on_main_thread_cancels_pending_callback_on_timeout() -> None:
    """When GTK is busy past timeout, the callback is cancelled and never executes."""
    queued: list[typing.Callable[[], bool]] = []
    removed: list[int] = []
    executed = False

    def fake_idle_add(cb: typing.Callable[[], bool]) -> int:
        queued.append(cb)
        return 42

    def fake_source_remove(src_id: int) -> bool:
        removed.append(src_id)
        return True

    def action() -> dict[str, typing.Any]:
        nonlocal executed
        executed = True
        return {"ok": True}

    result_box: dict[str, typing.Any] = {}

    def worker() -> None:
        result_box["res"] = Application._dispatch_on_main_thread(
            action, timeout=0.05, grace_timeout=0.05
        )

    with (
        patch("olc.gtk3.application.GLib.idle_add", side_effect=fake_idle_add),
        patch(
            "olc.gtk3.application.GLib.source_remove",
            side_effect=fake_source_remove,
        ),
    ):
        t = threading.Thread(target=worker)
        t.start()
        t.join(timeout=2.0)

    assert not t.is_alive()
    assert result_box["res"] == {"ok": False, "error": "UI busy (command cancelled)"}
    assert removed == [42]
    assert len(queued) == 1

    # Even if GLib still invokes the queued callback after the race, action must NOT run
    assert queued[0]() is False
    assert executed is False


def test_dispatch_on_main_thread_waits_grace_period_if_already_started() -> None:
    """Wait grace_timeout for the real result if GTK already started the callback."""
    started_ev = threading.Event()
    queued: list[typing.Callable[[], bool]] = []

    def fake_idle_add(cb: typing.Callable[[], bool]) -> int:
        queued.append(cb)
        return 99

    def slow_action() -> dict[str, typing.Any]:
        started_ev.set()
        time.sleep(0.12)
        return {"ok": True, "uid": "p1"}

    result_box: dict[str, typing.Any] = {}

    def worker() -> None:
        result_box["res"] = Application._dispatch_on_main_thread(
            slow_action, timeout=0.05, grace_timeout=0.5
        )

    with patch("olc.gtk3.application.GLib.idle_add", side_effect=fake_idle_add):
        t = threading.Thread(target=worker)
        t.start()
        # Wait for idle_add to queue the callback, then run it on this (main) thread
        deadline = time.monotonic() + 1.0
        while not queued and time.monotonic() < deadline:
            time.sleep(0.005)
        assert len(queued) == 1
        assert queued[0]() is False
        t.join(timeout=2.0)

    assert not t.is_alive()
    assert started_ev.is_set()
    assert result_box["res"] == {"ok": True, "uid": "p1"}
