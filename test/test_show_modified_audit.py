# -*- coding: utf-8 -*-
"""Regression tests for lightshow.set_modified() across OLC and olc-viz actions."""

from __future__ import annotations

from olc.core.app import CoreApplication


def test_viz_commands_mark_show_modified_on_commit_only() -> None:
    """olc-viz 3D, focus, stage, pipe, drapery, and part edits mark show modified."""
    app = CoreApplication(settings=None)
    ls = app.lightshow
    ls.patch.patch_empty()
    ls.patch.patch_dimmer(1, universe=1, address=10)
    ls.patch.add_patch_part(1)

    # Preview drags (commit=False) must NOT prematurely mark show modified
    ls.set_not_modified()
    app._handle_viz_command(  # noqa: SLF001
        {"cmd": "set_3d", "device_id": 1, "position": [1.0, 2.0, 5.0], "commit": False}
    )
    assert not ls.modified

    app._handle_viz_command(  # noqa: SLF001
        {"cmd": "set_focus", "device_id": 1, "target": [0.5, 0.5, 0.0], "commit": False}
    )
    assert not ls.modified

    app._handle_viz_command(  # noqa: SLF001
        {"cmd": "set_stage", "width": 14.0, "commit": False}
    )
    assert not ls.modified

    # Committed edits MUST mark show modified
    for payload in (
        {"cmd": "set_3d", "device_id": 1, "position": [1.0, 2.0, 5.0], "commit": True},
        {"cmd": "set_3d", "device_id": 1, "beam_angle": 18.0, "commit": True},
        {
            "cmd": "set_3d",
            "device_id": 1,
            "part": 2,
            "position": [2.0, 2.0, 5.0],
            "commit": True,
        },
        {"cmd": "set_focus", "device_id": 1, "target": [1.0, 1.0, 0.0], "commit": True},
        {"cmd": "set_stage", "user_origin": [1.5, -0.5], "commit": True},
        {
            "cmd": "pipe_add",
            "name": "LX 1",
            "x_min": -4.0,
            "x_max": 4.0,
            "y": 0.0,
            "z": 6.0,
        },
        {
            "cmd": "drapery_add",
            "name": "Fond",
            "kind": "backdrop",
            "x1": -5.0,
            "y1": 4.0,
            "x2": 5.0,
            "y2": 4.0,
            "z_top": 6.0,
            "height": 6.0,
        },
    ):
        ls.set_not_modified()
        res = app._handle_viz_command(payload)  # noqa: SLF001
        assert isinstance(res, dict) and res.get("ok") is True, f"Failed: {payload}"
        assert ls.modified, f"Show not marked modified for {payload}"


def test_park_and_main_sequence_actions_mark_show_modified() -> None:
    """Park actions and main-sequence selection mark lightshow modified."""
    app = CoreApplication(settings=None)
    ls = app.lightshow
    ls.patch.patch_empty()
    ls.patch.patch_dimmer(1, universe=1, address=10)

    ls.set_not_modified()
    app.action_registry.execute("channel.park", [1], 0.5)
    assert ls.modified

    ls.set_not_modified()
    app.action_registry.execute("channel.unpark", [1])
    assert ls.modified

    ls.set_not_modified()
    app.action_registry.execute("address.park", [(1, 10)], 128)
    assert ls.modified

    ls.set_not_modified()
    app.action_registry.execute("park.unpark_all")
    assert ls.modified

    # Second sequence -> switching main sequence marks show modified
    app.action_registry.execute("sequence.new", 2.0)
    ls.set_not_modified()
    app.action_registry.execute("playback.set_main_sequence", 2.0)
    assert ls.modified
