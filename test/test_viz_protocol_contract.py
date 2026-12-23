"""Cross-language protocol contract tests against doc/protocol/golden/."""

from __future__ import annotations

import json
import pathlib
from types import SimpleNamespace

from olc.core.app import CoreApplication
from olc.core.viz_commands import VizCommandHandler
from olc.devices.device import (
    Channel,
    ChannelRange,
    ChannelType,
    FixtureType,
    LightingDevice,
)
from olc.dmx_engine.patch_snapshot import build_snapshot
from olc.show.lightshow import (
    Drapery,
    FocusPoint,
    LightingPipe,
    PlanAnnotation,
    PlanLayer,
    PlanUnderlay,
    PlotFixture,
    StageConfig,
)

GOLDEN_DIR = pathlib.Path(__file__).resolve().parent.parent / "doc/protocol/golden"


def _build_reference_snapshot() -> dict[str, object]:
    dev_mh = LightingDevice(
        fixture_id=101,
        label="Face Jardin",
        manufacturer="Robe",
        model="Robin 600",
        mode_name="Mode 1",
        gdtf_id="Robe@Robin600",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, universe=1, address=1, label="Dimmer"),
            Channel(
                ChannelType.PAN,
                universe=1,
                address=2,
                label="Pan",
                physical_min=-270.0,
                physical_max=270.0,
            ),
            Channel(
                ChannelType.TILT,
                universe=1,
                address=3,
                label="Tilt",
                physical_min=-135.0,
                physical_max=135.0,
            ),
            Channel(
                ChannelType.GOBO_WHEEL,
                universe=1,
                address=4,
                label="Gobo 1",
                ranges=[
                    ChannelRange(
                        channel_type=ChannelType.GOBO_WHEEL,
                        label="Open",
                        value_min=0,
                        value_max=15,
                        gobo_id="builtin:open",
                    ),
                    ChannelRange(
                        channel_type=ChannelType.GOBO_WHEEL,
                        label="Breakup",
                        value_min=16,
                        value_max=47,
                        gobo_id="custom:breakup1",
                    ),
                ],
            ),
        ],
        position=(-2.5, -3.0, 6.0),
        focus_point=(1.0, 2.0, 1.6),
        focus_point_uid="fp_1",
        orientation=(0.0, 0.0, 0.0),
        beam_angle=22.0,
        beam_angle_min=10.0,
        beam_angle_max=45.0,
        beam_ratio=1.25,
        beam_rotation=15.0,
        gel="L201",
        static_gobo="builtin:dots",
        layer="custom_lx",
    )
    dev_virtual = LightingDevice(
        fixture_id=201,
        label="Touring Dimmer",
        manufacturer="Generic",
        model="Dimmer",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, universe=0, address=0)],
        position=(0.0, -2.0, 5.5),
        focus_point=(0.0, 0.0, 0.0),
    )
    plot_fix = PlotFixture(
        uid="pf_1",
        manufacturer="ETC",
        model="Source Four 26",
        mode="1ch",
        label="Decoupe 1",
        position=(2.0, -3.5, 6.0),
        focus_point=(1.0, 2.0, 1.6),
        focus_point_uid="fp_1",
        orientation=(0.0, 0.0, 0.0),
        beam_angle=26.0,
        beam_ratio=1.0,
        beam_rotation=0.0,
        gel="R02",
        layer="custom_lx",
    )
    pipe = LightingPipe(
        uid="pipe_1",
        name="LX 1",
        x_min=-5.0,
        x_max=5.0,
        y=-2.0,
        z=6.5,
        y2=-2.0,
        z2=7.0,
        layer="rigging",
    )
    draperies = [
        Drapery(
            uid="dr_leg",
            name="Pendrillon C",
            kind="leg",
            x1=-5.0,
            y1=0.0,
            x2=-3.0,
            y2=0.0,
            z_top=7.0,
            height=7.0,
        ),
        Drapery(
            uid="dr_border",
            name="Frise 1",
            kind="border",
            x1=-6.0,
            y1=1.0,
            x2=6.0,
            y2=1.0,
            z_top=7.5,
            height=1.5,
        ),
        Drapery(
            uid="dr_curtain",
            name="Rideau",
            kind="curtain",
            x1=-6.0,
            y1=-4.0,
            x2=6.0,
            y2=-4.0,
            z_top=7.5,
            height=7.5,
            opening=0.25,
        ),
        Drapery(
            uid="dr_cyc",
            name="Cyclo",
            kind="cyc",
            x1=-6.0,
            y1=5.0,
            x2=6.0,
            y2=5.0,
            z_top=7.0,
            height=7.0,
            pleated=False,
            color="#e8e8ec",
        ),
        Drapery(
            uid="dr_scrim",
            name="Tulle",
            kind="scrim",
            x1=-6.0,
            y1=3.0,
            x2=6.0,
            y2=3.0,
            z_top=7.0,
            height=7.0,
            opacity=0.45,
        ),
    ]
    focus_pt = FocusPoint(
        uid="fp_1",
        name="A1",
        x=1.0,
        y=2.0,
        z=1.6,
        radius=0.4,
        color="#ffb84d",
        layer="focus_points",
    )
    ann_specs = [
        ("ann_01", "dim_linear", [(0.0, 0.0), (4.0, 0.0)], 0.8, False, None, ""),
        ("ann_02", "dim_aligned", [(0.0, 0.0), (3.0, 2.0)], 0.5, False, None, ""),
        (
            "ann_03",
            "dim_chain",
            [(0.0, 0.0), (2.0, 0.0), (5.0, 0.0)],
            0.6,
            False,
            None,
            "",
        ),
        (
            "ann_04",
            "dim_baseline",
            [(0.0, 0.0), (2.0, 0.0), (5.0, 0.0)],
            0.6,
            False,
            None,
            "",
        ),
        (
            "ann_05",
            "dim_angular",
            [(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)],
            1.2,
            False,
            None,
            "",
        ),
        ("ann_06", "dim_radial", [(0.0, 0.0), (1.5, 0.0)], 0.0, True, None, ""),
        ("ann_07", "dim_elevation", [(1.0, -2.0)], 0.0, False, 6.5, ""),
        ("ann_08", "center_line", [(0.0, -5.0), (0.0, 5.0)], 0.0, False, None, "CL"),
        ("ann_09", "plaster_line", [(-6.0, -4.0), (6.0, -4.0)], 0.0, False, None, "PL"),
        ("ann_10", "ref_marker", [(0.0, 0.0), (1.0, 0.0)], 0.0, False, None, "A"),
        ("ann_11", "callout", [(1.0, 1.0), (2.5, 2.5)], 0.0, False, None, "Check trim"),
        ("ann_12", "note", [(-3.0, 3.0)], 0.0, False, None, "Stage Left"),
    ]
    annotations = [
        PlanAnnotation(
            uid=uid,
            kind=kind,
            points=pts,
            offset=off,
            diameter=diam,
            elevation_z=ez,
            text=txt,
            projection="top",
            color="#f0c040",
            layer="annotations",
        )
        for uid, kind, pts, off, diam, ez, txt in ann_specs
    ]
    layers = [
        PlanLayer(id="lighting", name="Lighting", order=10, builtin=True),
        PlanLayer(
            id="custom_lx",
            name="Custom LX",
            visibility="visible",
            opacity=0.85,
            default_z=6.5,
            order=20,
            builtin=False,
        ),
    ]
    underlay = PlanUnderlay(
        uid="ul_1",
        name="Floorplan",
        path="/tmp/theatre.pdf",
        page=1,
        dpi=200,
        plane="top",
        elevation=0.0,
        origin=(0.5, -0.25),
        scale_x=0.01,
        scale_y=0.01,
        rotation_deg=2.5,
        flip_x=False,
        invert=False,
        grayscale=True,
        hidden_dxf_layers=["GRID"],
        visible=True,
        visible_in_3d=True,
        opacity_3d=0.55,
    )
    stage = StageConfig(
        width=14.0,
        depth=10.0,
        color="#1c1d22",
        grid_spacing=1.0,
        fog_density=0.45,
        enabled=True,
    )
    catalog = [
        SimpleNamespace(
            manufacturer="Robe",
            model="Robin 600",
            dmx_modes=[SimpleNamespace(name="Mode 1")],
            fixture_type=FixtureType.MOVING_HEAD,
            gdtf_id="Robe@Robin600",
            default_beam_angle=22.0,
            default_beam_ratio=1.25,
            beam_angle_min=10.0,
            beam_angle_max=45.0,
            luminous_flux=12000.0,
        )
    ]
    raw = build_snapshot(
        [dev_mh, dev_virtual],
        version=42,
        stage=stage,
        scenery_count=1,
        plot_fixtures=[plot_fix],
        catalog=catalog,
        lighting_pipes=[pipe],
        draperies=draperies,
        focus_points=[focus_pt],
        annotations=annotations,
        plan_layers=layers,
        plan_underlays=[underlay],
    )
    return dict(json.loads(raw))


def test_golden_patch_snapshot_matches_python_serializer() -> None:
    golden = json.loads((GOLDEN_DIR / "patch_snapshot.json").read_text("utf-8"))
    actual = _build_reference_snapshot()
    assert actual == golden


def test_golden_scenery_bin_matches_python_encoder() -> None:
    golden_bytes = (GOLDEN_DIR / "scenery_v1.olcs").read_bytes()
    scenery_meshes = [
        {
            "name": "StageBox",
            "layer": "scenery",
            "color": [0.4, 0.45, 0.5],
            "material": {
                "base_color": [0.4, 0.45, 0.5],
                "emissive": [0.0, 0.0, 0.0],
                "metallic": 0.1,
                "roughness": 0.7,
                "opacity": 1.0,
                "transparent": False,
            },
            "vertices": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            "normals": [[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
            "indices": [0, 1, 2],
        }
    ]
    assert VizCommandHandler.encode_scenery_bin(scenery_meshes) == golden_bytes


def test_golden_viz_commands_are_all_dispatched_by_olc() -> None:
    doc = json.loads((GOLDEN_DIR / "viz_commands.json").read_text("utf-8"))
    commands = doc["commands"]
    assert len(commands) == 28

    app = CoreApplication(settings=None)
    for payload in commands:
        res = app._handle_viz_command(payload)  # pylint: disable=protected-access
        assert isinstance(res, dict), f"Expected dict reply for {payload['cmd']}"
        assert "ok" in res, f"Missing 'ok' key for {payload['cmd']}"
        err = str(res.get("error") or "")
        assert not err.startswith("Unknown command"), (
            f"OLC does not recognize golden command {payload['cmd']!r}"
        )


def test_golden_dmx_meta_has_valid_topics() -> None:
    doc = json.loads((GOLDEN_DIR / "dmx_meta.json").read_text("utf-8"))
    assert doc["active_frame"]["topic"].startswith("universe:")
    assert doc["virtual_frame"]["topic"].startswith("viz_universe:")
    assert doc["deleted_universe"]["meta"]["deleted"] is True
    assert doc["shutdown"]["topic"] == "system"
    assert doc["shutdown"]["meta"]["status"] == "shutdown"


def test_viz_batch_groups_multiple_commands_into_single_undo() -> None:
    """Batch viz command executes N sub-commands under 1 atomic Undo/Redo step."""
    app = CoreApplication(settings=None)
    assert len(app.history.undo_stack) == 0

    cmds = [
        {
            "cmd": "create_scene_object",
            "name": f"Deck {i}",
            "kind": "riser",
            "primitive": "stage_deck",
            "position": [float(i) * 2.0, 0.0, 0.0],
            "size": [2.0, 1.0, 0.4],
        }
        for i in range(3)
    ]
    reply = app._handle_viz_command(  # pylint: disable=protected-access
        {"cmd": "batch", "label": "Insert Decks", "commands": cmds}
    )
    assert isinstance(reply, dict) and reply.get("ok") is True
    assert len(app.lightshow.scene_objects) == 3
    assert len(app.history.undo_stack) == 1

    app.history.undo()
    assert len(app.lightshow.scene_objects) == 0

    app.history.redo()
    assert len(app.lightshow.scene_objects) == 3


def test_viz_scene_update_drag_restores_initial_position_on_undo() -> None:
    """Dragging a SceneObject (commit=False then commit=True) restores initial pos."""
    app = CoreApplication(settings=None)
    created = app._handle_viz_command(  # pylint: disable=protected-access
        {
            "cmd": "create_scene_object",
            "name": "Wall",
            "kind": "architecture",
            "primitive": "wall",
            "position": [1.0, 2.0, 0.0],
            "size": [4.0, 0.15, 3.5],
        }
    )
    assert isinstance(created, dict) and created.get("ok") is True
    uid = created["uid"]
    base_undo_len = len(app.history.undo_stack)

    for x in (1.5, 2.5, 4.0):
        app._handle_viz_command(  # pylint: disable=protected-access
            {
                "cmd": "update_scene_object",
                "uid": uid,
                "position": [x, 2.0, 0.0],
                "commit": False,
            }
        )
    assert len(app.history.undo_stack) == base_undo_len

    app._handle_viz_command(  # pylint: disable=protected-access
        {
            "cmd": "update_scene_object",
            "uid": uid,
            "position": [5.0, 2.0, 0.0],
            "commit": True,
        }
    )
    assert len(app.history.undo_stack) == base_undo_len + 1
    assert app.lightshow.scene_objects[0].position == [5.0, 2.0, 0.0]

    app.history.undo()
    assert app.lightshow.scene_objects[0].position == [1.0, 2.0, 0.0]

    app.history.redo()
    assert app.lightshow.scene_objects[0].position == [5.0, 2.0, 0.0]


def test_device_placed_flag_round_trip_and_set_3d() -> None:
    """Verify placed flag defaults to False, auto-sets on set_3d, and supports undo."""
    from olc.devices.device import PatchPart

    dev = LightingDevice(
        fixture_id=10,
        label="Wash",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[Channel(ChannelType.INTENSITY, 1, 1)],
    )
    assert dev.placed is False
    part = PatchPart(part_number=2)
    assert part.placed is False
    part.placed = True
    assert PatchPart.from_dict(part.to_dict()).placed is True

    app = CoreApplication(SimpleNamespace())
    app.lightshow.patch.patch_empty()
    app.lightshow.patch.restore_device(dev)

    snap0 = json.loads(build_snapshot([dev], version=1))
    assert snap0["devices"][0]["placed"] is False

    app.action_registry.execute("device.set_3d", 10, position=(1.0, 2.0, 5.0))
    assert dev.placed is True
    assert dev.position == (1.0, 2.0, 5.0)
    snap1 = json.loads(build_snapshot([dev], version=2))
    assert snap1["devices"][0]["placed"] is True

    app.history.undo()
    assert dev.placed is False

    app.history.redo()
    assert dev.placed is True

    app.action_registry.execute("device.set_3d", 10, placed=False)
    assert dev.placed is False
    app.history.undo()
    assert dev.placed is True


def test_accessories_and_static_optics_roundtrip_and_undo() -> None:
    """Verify accessories, static_iris, and static_gobo_rotation round-trip & undo."""
    from olc.devices.device import PatchPart, normalize_accessories
    from olc.show.lightshow import PlotFixture

    norm = normalize_accessories(["Volets", "barndoors", "Top Hat", "iris", "IRIS"])
    assert norm == [
        "barndoor",
        "top_hat",
        "iris",
    ]

    dev = LightingDevice(
        fixture_id=20,
        label="PC 1kW",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 1, 5)],
        static_gobo="builtin:dots",
        static_gobo_rotation=45.0,
        static_iris=60.0,
        accessories=["Volets", "Top Hat"],
    )
    rt_dev = LightingDevice.from_dict(dev.to_dict())
    assert rt_dev.accessories == ["barndoor", "top_hat"]
    assert rt_dev.static_iris == 60.0
    assert rt_dev.static_gobo_rotation == 45.0

    part = PatchPart(
        part_number=2,
        static_gobo="builtin:bars",
        static_gobo_rotation=-30.0,
        static_iris=50.0,
        accessories=["Barndoor"],
    )
    rt_part = PatchPart.from_dict(part.to_dict())
    assert rt_part.static_gobo == "builtin:bars"
    assert rt_part.static_gobo_rotation == -30.0
    assert rt_part.static_iris == 50.0
    assert rt_part.accessories == ["barndoor"]

    pf = PlotFixture(
        label="Plot PC",
        static_iris=75.0,
        static_gobo_rotation=15.0,
        accessories=["color_frame"],
    )
    rt_pf = PlotFixture.from_dict(pf.to_dict())
    assert rt_pf.static_iris == 75.0
    assert rt_pf.static_gobo_rotation == 15.0
    assert rt_pf.accessories == ["color_frame"]

    app = CoreApplication(SimpleNamespace())
    app.lightshow.patch.patch_empty()
    app.lightshow.patch.restore_device(dev)
    snap = json.loads(build_snapshot([dev], version=1))
    assert snap["devices"][0]["accessories"] == ["barndoor", "top_hat"]
    assert snap["devices"][0]["static_iris"] == 60.0
    assert snap["devices"][0]["static_gobo_rotation"] == 45.0

    app.action_registry.execute(
        "device.set_3d",
        20,
        accessories=["barndoor", "iris"],
        static_iris=40.0,
        beam_softness=0.75,
        static_gobo_rotation=90.0,
    )
    assert dev.accessories == ["barndoor", "iris"]
    assert dev.static_iris == 40.0
    assert dev.beam_softness == 0.75
    assert dev.static_gobo_rotation == 90.0
    app.history.undo()
    assert dev.accessories == ["barndoor", "top_hat"]
    assert dev.static_iris == 60.0
    assert dev.beam_softness == 0.0
    assert dev.static_gobo_rotation == 45.0
