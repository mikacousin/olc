"""Tests for GLib-free Core scheduling, viz command locking, and UI emit throttling."""

from __future__ import annotations

import inspect
import threading
import time
import typing
from types import SimpleNamespace
from unittest.mock import MagicMock

from olc.core.app import CoreApplication
from olc.core.effects_engine import EffectsEngine
from olc.core.scheduler import ThreadingScheduler
from olc.gtk3.application import Application
from olc.show.effect import EffectDefinition, EffectLayer, WaveformType


def test_core_viz_action_serializes_concurrent_workers_without_glib() -> None:
    """CoreApplication._run_viz_action serializes concurrent calls via _viz_lock."""
    core = CoreApplication.__new__(CoreApplication)
    core._viz_lock = threading.RLock()

    in_flight = 0
    max_in_flight = 0
    guard = threading.Lock()
    results: list[dict[str, typing.Any]] = []

    def action(idx: int) -> dict[str, typing.Any]:
        nonlocal in_flight, max_in_flight
        with guard:
            in_flight += 1
            max_in_flight = max(max_in_flight, in_flight)
        time.sleep(0.015)
        with guard:
            in_flight -= 1
        return {"ok": True, "idx": idx}

    def worker(idx: int) -> None:
        results.append(core._run_viz_action(lambda: action(idx)))

    threads = [threading.Thread(target=worker, args=(i,)) for i in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join(timeout=2.0)

    assert all(not t.is_alive() for t in threads)
    assert max_in_flight == 1
    assert sorted(r["idx"] for r in results) == [0, 1, 2, 3]


def test_threading_scheduler_runs_stops_and_cancels() -> None:
    """ThreadingScheduler invokes callbacks periodically and stops on False/remove."""
    scheduler = ThreadingScheduler()
    calls = 0
    done = threading.Event()

    def cb() -> bool:
        nonlocal calls
        calls += 1
        if calls >= 3:
            done.set()
            return False
        return True

    handle = scheduler.timeout_add(10, cb)
    assert done.wait(timeout=1.5)
    time.sleep(0.03)
    assert calls == 3
    scheduler.source_remove(handle)

    # Also verify source_remove cancels before callback returns False
    calls2 = 0
    first_seen = threading.Event()

    def cb2() -> bool:
        nonlocal calls2
        calls2 += 1
        first_seen.set()
        return True

    handle2 = scheduler.timeout_add(10, cb2)
    assert first_seen.wait(timeout=1.5)
    scheduler.source_remove(handle2)
    count_at_cancel = calls2
    time.sleep(0.04)
    assert calls2 <= count_at_cancel + 1


def test_effects_engine_throttles_ui_emits_while_keeping_dmx_cadence() -> None:
    """Live ticks push DMX every tick but throttle UI events to ~30 Hz."""
    eff = EffectDefinition(
        number=1.0,
        cycle_time=1.0,
        layers=[
            EffectLayer(
                parameter="pan",
                waveform=WaveformType.SINE,
                size=10.0,
            )
        ],
    )
    dev = SimpleNamespace(
        fixture_id=1,
        pan=0.0,
        tilt=0.0,
        zoom=0.0,
        focus=0.0,
        iris=0.0,
        frost=0.0,
        dimmer=1.0,
        color="#ffffff",
    )
    patch = MagicMock()
    patch.get_device.return_value = dev
    show = SimpleNamespace(effects={1.0: eff}, patch=patch)
    dmx = MagicMock()
    app = SimpleNamespace(
        lightshow=show,
        backend=SimpleNamespace(dmx=dmx),
        emit=MagicMock(),
        live_state=None,
    )

    eng = EffectsEngine(
        app=typing.cast("typing.Any", app),
        lightshow=typing.cast("typing.Any", show),
    )
    eng.start_effect(1.0, [1])
    app.emit.reset_mock()
    dmx.set_levels.reset_mock()

    # Rapid live ticks (< 33 ms) should push DMX each time but emit UI at most once
    eng.tick()
    eng.tick()
    eng.tick()
    assert dmx.set_levels.call_count == 3
    assert app.emit.call_count <= 1

    # Completing a fade-out in tick() flushes UI events immediately
    eng.stop_effect(channels=[1], fade_out=0.01)
    app.emit.reset_mock()
    time.sleep(0.02)
    eng.tick()
    assert any(c.args[0] == "device.parameter_changed" for c in app.emit.call_args_list)


def test_gtk_application_no_longer_binds_core_to_glib_scheduler_or_dispatch() -> None:
    """Non-UI subsystems must not use _GLibScheduler or _dispatch_on_main_thread."""
    source = inspect.getsource(Application)
    assert "_GLibScheduler" not in source
    assert "_dispatch_on_main_thread" not in source
    assert "viz_command_dispatch" not in source
