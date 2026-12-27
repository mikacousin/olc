"""Tests for ActionRegistry undo/redo across all olc-viz plot & rigging commands."""

from __future__ import annotations

from typing import Any

from olc.core.app import CoreApplication
from olc.devices.device import Channel, ChannelType, FixtureType, LightingDevice


def _cmd(app: CoreApplication, payload: dict[str, Any]) -> dict[str, Any]:
    res = app._handle_viz_command(payload)  # pylint: disable=protected-access
    assert isinstance(res, dict)
    return res


def test_plot_fixture_crud_and_drag_coalescing_undo_redo() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow

    r_add = _cmd(
        app,
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "Dimmer",
            "label": "Spot A",
            "position": [1.0, 2.0, 5.0],
        },
    )
    assert r_add["ok"] is True
    uid = str(r_add["uid"])
    assert len(ls.plot_fixtures) == 1

    # Simulate an interactive drag: 3 commit=False steps followed by 1 commit=True
    for x in (2.0, 3.0, 4.0):
        r_drag = _cmd(
            app,
            {
                "cmd": "plot_update",
                "uid": uid,
                "position": [x, 2.0, 5.0],
                "commit": False,
            },
        )
        assert r_drag["ok"] is True
    # Only the initial plot_add is on the undo stack so far
    assert len(app.history.undo_stack) == 1

    r_commit = _cmd(
        app,
        {
            "cmd": "plot_update",
            "uid": uid,
            "position": [5.0, 2.0, 5.0],
            "commit": True,
        },
    )
    assert r_commit["ok"] is True
    assert len(app.history.undo_stack) == 2
    assert ls.plot_fixtures[0].position == (5.0, 2.0, 5.0)

    # Delete the fixture
    r_del = _cmd(app, {"cmd": "plot_delete", "uid": uid})
    assert r_del["ok"] is True
    assert len(ls.plot_fixtures) == 0

    # Undo delete -> fixture returns at committed drag position
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert len(ls.plot_fixtures) == 1
    assert ls.plot_fixtures[0].position == (5.0, 2.0, 5.0)

    # Single undo of the coalesced drag -> returns to original pre-drag position (1.0)
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert ls.plot_fixtures[0].position == (1.0, 2.0, 5.0)

    # Undo add -> plot_fixtures empty again
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert len(ls.plot_fixtures) == 0

    # Redo x2 -> fixture added and moved to 5.0
    assert _cmd(app, {"cmd": "redo"}) == {"ok": True, "changed": True}
    assert _cmd(app, {"cmd": "redo"}) == {"ok": True, "changed": True}
    assert len(ls.plot_fixtures) == 1
    assert ls.plot_fixtures[0].position == (5.0, 2.0, 5.0)


def test_plot_assign_channel_undo_and_redo() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow

    r_add = _cmd(
        app,
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "Dimmer",
            "label": "Face 10",
            "position": [0.0, -3.0, 5.0],
        },
    )
    uid = str(r_add["uid"])

    r_assign = _cmd(app, {"cmd": "plot_assign_channel", "uid": uid, "channel": 10})
    assert r_assign["ok"] is True
    assert 10 in ls.patch.devices
    assert len(ls.plot_fixtures) == 0

    # Undo promotion -> channel 10 removed, PlotFixture restored
    app.history.undo()
    assert 10 not in ls.patch.devices
    assert len(ls.plot_fixtures) == 1
    assert ls.plot_fixtures[0].uid == uid

    # Redo promotion -> channel 10 restored, PlotFixture removed
    app.history.redo()
    assert 10 in ls.patch.devices
    assert len(ls.plot_fixtures) == 0


def test_pipe_drapery_focus_annotation_layer_underlay_undo_redo() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow

    # Add a console device to test linked re-aiming & pipe move undo
    dev = LightingDevice(
        fixture_id=1,
        label="Spot 1",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=1)],
        position=(0.0, 0.0, 6.0),
        focus_point=(0.0, 0.0, 0.0),
    )
    ls.patch.devices[1] = dev

    # 1. Pipe add + update with move_fixtures + delete -> undo
    r_pipe = _cmd(
        app,
        {
            "cmd": "pipe_add",
            "name": "LX1",
            "x_min": -4.0,
            "x_max": 4.0,
            "y": 0.0,
            "z": 6.0,
        },
    )
    pipe_uid = str(r_pipe["uid"])
    assert _cmd(
        app,
        {
            "cmd": "pipe_update",
            "uid": pipe_uid,
            "y": 1.5,
            "z": 7.0,
            "move_fixtures": True,
            "commit": True,
        },
    )["ok"]
    assert dev.position == (0.0, 1.5, 7.0)
    app.history.undo()
    assert dev.position == (0.0, 0.0, 6.0)
    assert ls.lighting_pipes[0].y == 0.0

    assert _cmd(app, {"cmd": "pipe_delete", "uid": pipe_uid})["ok"]
    assert len(ls.lighting_pipes) == 0
    app.history.undo()
    assert len(ls.lighting_pipes) == 1

    # 2. Drapery add + delete -> undo
    r_dr = _cmd(
        app,
        {
            "cmd": "drapery_add",
            "name": "Fond",
            "x1": -5.0,
            "y1": 4.0,
            "x2": 5.0,
            "y2": 4.0,
        },
    )
    dr_uid = str(r_dr["uid"])
    assert _cmd(app, {"cmd": "drapery_delete", "uid": dr_uid})["ok"]
    assert len(ls.draperies) == 0
    app.history.undo()
    assert len(ls.draperies) == 1

    # 3. FocusPoint add + link + move -> undo restores device focus_point
    r_fp = _cmd(
        app,
        {"cmd": "focus_point_add", "name": "A", "x": 1.0, "y": 1.0, "z": 1.5},
    )
    fp_uid = str(r_fp["uid"])
    dev.focus_point_uid = fp_uid
    dev.focus_point = (1.0, 1.0, 1.5)
    assert _cmd(
        app,
        {
            "cmd": "focus_point_update",
            "uid": fp_uid,
            "x": 3.0,
            "y": 2.0,
            "commit": True,
        },
    )["ok"]
    assert dev.focus_point == (3.0, 2.0, 1.5)
    app.history.undo()
    assert dev.focus_point == (1.0, 1.0, 1.5)

    # 4. Annotation add + delete -> undo
    r_ann = _cmd(
        app,
        {
            "cmd": "annotation_add",
            "kind": "linear",
            "points": [[0.0, 0.0], [2.0, 0.0]],
            "projection": "top",
        },
    )
    ann_uid = str(r_ann["uid"])
    assert _cmd(app, {"cmd": "annotation_delete", "uid": ann_uid})["ok"]
    assert len(ls.annotations) == 0
    app.history.undo()
    assert len(ls.annotations) == 1

    # 5. Layer upsert + delete -> undo restores custom layer & object assignment
    assert _cmd(
        app,
        {"cmd": "layer_upsert", "layer": {"id": "custom_lx", "name": "Custom LX"}},
    )["ok"]
    dev.layer = "custom_lx"
    assert _cmd(app, {"cmd": "layer_delete", "id": "custom_lx"})["ok"]
    assert dev.layer != "custom_lx"
    app.history.undo()
    assert dev.layer == "custom_lx"
    assert any(lay.id == "custom_lx" for lay in ls.plan_layers)

    # 6. Underlay upsert + delete -> undo restores underlay
    assert _cmd(
        app,
        {
            "cmd": "underlay_upsert",
            "underlay": {
                "uid": "ul_1",
                "name": "Stage Plan",
                "path": "/tmp/stage.pdf",
                "plane": "top",
                "elevation": 0.0,
            },
        },
    )["ok"]
    assert len(ls.plan_underlays) == 1
    assert _cmd(app, {"cmd": "underlay_delete", "uid": "ul_1"})["ok"]
    assert len(ls.plan_underlays) == 0
    app.history.undo()
    assert len(ls.plan_underlays) == 1
    assert ls.plan_underlays[0].path == "/tmp/stage.pdf"


def test_failed_viz_command_is_not_pushed_to_history() -> None:
    app = CoreApplication(settings=None)
    assert len(app.history.undo_stack) == 0
    res = _cmd(app, {"cmd": "pipe_delete", "uid": "nonexistent"})
    assert res["ok"] is False
    assert len(app.history.undo_stack) == 0
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": False}


def test_device_delete_single_and_batch_with_undo() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow
    for ch in (1, 2, 3):
        ls.patch.devices[ch] = LightingDevice(
            fixture_id=ch,
            label=f"Spot {ch}",
            fixture_type=FixtureType.DIMMER,
            channels=[Channel(ChannelType.INTENSITY, universe=1, address=ch)],
            position=(float(ch), 0.0, 5.0),
        )

    # Single device delete + undo
    res1 = _cmd(app, {"cmd": "device_delete", "channels": [1]})
    assert res1 == {"ok": True, "deleted": [1]}
    assert 1 not in ls.patch.devices
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert 1 in ls.patch.devices
    assert ls.patch.devices[1].position == (1.0, 0.0, 5.0)

    # Batch device delete + undo
    res2 = _cmd(app, {"cmd": "device_delete", "channels": [2, 3, 999]})
    assert res2 == {"ok": True, "deleted": [2, 3]}
    assert 2 not in ls.patch.devices and 3 not in ls.patch.devices
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert 2 in ls.patch.devices and 3 in ls.patch.devices

    # Deleting non-existent channel returns ok=False
    res3 = _cmd(app, {"cmd": "device_delete", "channels": [999]})
    assert res3["ok"] is False


def test_fixture_notes_sync_and_undo_for_patched_and_plot() -> None:
    import json

    from olc.dmx_engine.patch_snapshot import build_snapshot

    app = CoreApplication(settings=None)
    ls = app.lightshow
    ls.patch.devices[1] = LightingDevice(
        fixture_id=1,
        label="Face 1",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=1, address=1)],
    )

    # Patched device notes via set_3d -> undoable
    res = _cmd(
        app, {"cmd": "set_3d", "device_id": 1, "notes": "Soft edge, cut proscenium"}
    )
    assert res["ok"] is True
    assert ls.patch.devices[1].notes == "Soft edge, cut proscenium"
    snap = json.loads(
        build_snapshot(
            ls.patch.devices.values(), 1, plot_fixtures=ls.plot_fixtures
        ).decode("utf-8")
    )
    assert snap["devices"][0]["notes"] == "Soft edge, cut proscenium"

    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert ls.patch.devices[1].notes == ""

    # Plot fixture notes via plot_update -> undoable + preserved on channel promotion
    r_add = _cmd(
        app,
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "Dimmer",
            "position": [0.0, -3.0, 5.0],
        },
    )
    uid = str(r_add["uid"])
    assert _cmd(
        app, {"cmd": "plot_update", "uid": uid, "notes": "Sharp gobo", "commit": True}
    )["ok"]
    assert ls.plot_fixtures[0].notes == "Sharp gobo"
    snap2 = json.loads(
        build_snapshot(
            ls.patch.devices.values(), 2, plot_fixtures=ls.plot_fixtures
        ).decode("utf-8")
    )
    assert snap2["plot_fixtures"][0]["notes"] == "Sharp gobo"

    assert _cmd(app, {"cmd": "plot_assign_channel", "uid": uid, "channel": 5})["ok"]
    assert ls.patch.devices[5].notes == "Sharp gobo"
    assert ls.patch.devices[5].placed is True


def test_plot_add_with_channel_patches_directly_and_falls_back_on_conflict() -> None:
    app = CoreApplication(settings=None)
    ls = app.lightshow
    # Direct patch via plot_add with channel=12 (no DMX address)
    r1 = _cmd(
        app,
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "PAR 64 CP62 (MFL)",
            "position": [1.5, -2.0, 6.2],
            "gel": "L201",
            "layer": "lighting",
            "channel": 12,
        },
    )
    assert r1 == {"ok": True, "channel": 12}
    assert 12 in ls.patch.devices
    dev12 = ls.patch.devices[12]
    assert dev12.universe == 0
    assert dev12.address == 0
    assert dev12.placed is True
    assert dev12.position == (1.5, -2.0, 6.2)
    assert dev12.gel == "L201"
    assert dev12.layer == "lighting"
    assert len(ls.plot_fixtures) == 0

    # Duplicate channel=12 falls back cleanly to plot_fixtures without overwriting ch 12
    r2 = _cmd(
        app,
        {
            "cmd": "plot_add",
            "manufacturer": "Generic",
            "model": "PAR 64 CP62 (MFL)",
            "position": [2.5, -2.0, 6.2],
            "channel": 12,
        },
    )
    assert r2["ok"] is True
    assert "uid" in r2
    assert len(ls.plot_fixtures) == 1
    assert ls.patch.devices[12].position == (1.5, -2.0, 6.2)

    # Undo/Redo restores both plot_fixtures and patch.devices
    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert len(ls.plot_fixtures) == 0
    assert 12 in ls.patch.devices

    assert _cmd(app, {"cmd": "undo"}) == {"ok": True, "changed": True}
    assert 12 not in ls.patch.devices

    assert _cmd(app, {"cmd": "redo"}) == {"ok": True, "changed": True}
    assert 12 in ls.patch.devices
