# -*- coding: utf-8 -*-
"""Unit tests for automatic rigging detection (truss, cerces, ladders, booms) & .olc."""

from __future__ import annotations

import math
import pathlib

import pytest

from olc.files.file_type import FileType
from olc.files.import_file import ImportFile
from olc.files.olc.writer import OlcWriter
from olc.files.rigging_detect import (
    classify_straight_truss,
    convert_imported_rigging_objects,
    detect_curved_pipe_from_vertices,
)
from olc.show.lightshow import LightingPipe, LightShow
from olc.show.scene import SceneAsset, SceneObject


def _make_arc_tube_verts(
    cx: float,
    cy: float,
    z: float,
    radius: float,
    start_deg: float,
    sweep_deg: float,
    radial_thick: float = 0.05,
    n_seg: int = 36,
) -> list[list[float]]:
    verts: list[list[float]] = []
    for i in range(n_seg + 1):
        a = math.radians(start_deg + sweep_deg * (i / n_seg))
        for dr in (-radial_thick * 0.5, radial_thick * 0.5):
            r = radius + dr
            verts.append([cx + r * math.cos(a), cy + r * math.sin(a), z])
    return verts


def test_detect_curved_pipe_and_curved_truss_kasa() -> None:
    """Detect half-circle 180° curved pipe and full 360° curved truss."""
    verts_180 = _make_arc_tube_verts(1.0, -2.0, 7.0, 2.0, 0.0, 180.0, 0.05)
    res_pipe = detect_curved_pipe_from_vertices(verts_180, name="Perche Courbe")
    assert res_pipe is not None
    assert res_pipe["kind"] == "curved_pipe"
    assert res_pipe["x_min"] == pytest.approx(1.0, abs=0.05)
    assert res_pipe["y"] == pytest.approx(-2.0, abs=0.05)
    assert res_pipe["z"] == pytest.approx(7.0, abs=0.05)
    assert res_pipe["arc_radius"] == pytest.approx(2.0, abs=0.05)
    assert res_pipe["arc_sweep_deg"] == pytest.approx(180.0, abs=1.0)

    verts_360 = _make_arc_tube_verts(0.0, 0.0, 6.5, 3.0, 0.0, 355.0, 0.30)
    res_truss = detect_curved_pipe_from_vertices(verts_360, name="Cerce 6m")
    assert res_truss is not None
    assert res_truss["kind"] == "curved_truss"
    assert res_truss["arc_radius"] == pytest.approx(3.0, abs=0.05)
    assert res_truss["arc_sweep_deg"] == pytest.approx(360.0, abs=1.0)


def test_classify_straight_truss_box_tri_and_pipe() -> None:
    """Cross-section measurement distinguishes 290mm box/tri trusses from 50mm pipe."""
    box_verts = [
        [x, y, z] for x in (-3.0, 3.0) for y in (-0.145, 0.145) for z in (-0.145, 0.145)
    ]
    kind, tw, th = classify_straight_truss(box_verts, [1.0, 0.0, 0.0], name="Pont Face")
    assert kind == "truss_box"
    assert tw == pytest.approx(0.29, abs=0.01)
    assert th == pytest.approx(0.29, abs=0.01)

    kind_tri, _, _ = classify_straight_truss(
        box_verts, [1.0, 0.0, 0.0], name="Tri Truss 290"
    )
    assert kind_tri == "truss_tri"

    pipe_verts = [
        [x, y, z] for x in (-3.0, 3.0) for y in (-0.025, 0.025) for z in (-0.025, 0.025)
    ]
    kind_p, _, _ = classify_straight_truss(pipe_verts, [1.0, 0.0, 0.0], name="LX 1")
    assert kind_p == "pipe"


def test_convert_imported_rigging_objects_and_anti_false_positive() -> None:
    """Convert curved pipes & booms while leaving non-rigging props untouched."""
    arc_asset = SceneAsset(
        asset_id="a3d:arc",
        name="Perche Courbe",
        vertices=_make_arc_tube_verts(0.0, 0.0, 0.0, 1.5, 0.0, 180.0, 0.05),
    )
    boom_asset = SceneAsset(
        asset_id="a3d:boom",
        name="Boom SL",
        vertices=[
            [x, y, z] for x in (-0.25, 0.25) for y in (-0.25, 0.25) for z in (0.0, 2.5)
        ],
    )
    table_asset = SceneAsset(
        asset_id="a3d:table",
        name="Table",
        vertices=[
            [x, y, z] for x in (-0.8, 0.8) for y in (-0.4, 0.4) for z in (0.0, 0.75)
        ],
    )
    objs = [
        SceneObject(
            uid="u1",
            name="Perche Courbe",
            kind="truss",
            asset_id="a3d:arc",
            position=[0.0, 0.0, 7.0],
        ),
        SceneObject(
            uid="u2",
            name="Boom SL",
            kind="truss",
            asset_id="a3d:boom",
            position=[-4.0, 0.0, 0.0],
        ),
        SceneObject(uid="u3", name="Table", kind="prop", asset_id="a3d:table"),
    ]
    rem, pruned, pipes = convert_imported_rigging_objects(
        objs, {"a3d:arc": arc_asset, "a3d:boom": boom_asset, "a3d:table": table_asset}
    )
    assert len(pipes) == 2
    assert pipes[0]["kind"] == "curved_pipe"
    assert pipes[1]["kind"] == "boom"
    assert len(rem) == 1
    assert rem[0].name == "Table"
    assert set(pruned.keys()) == {"a3d:table"}


def test_olc_persistence_roundtrip_for_all_pipe_kinds(tmp_path: pathlib.Path) -> None:
    """Save and reload LightingPipe truss, curved_pipe, ladder, and boom in .olc."""
    show = LightShow()
    show.lighting_pipes = [
        LightingPipe(uid="p1", name="Pipe", kind="pipe"),
        LightingPipe(
            uid="p2", name="Truss", kind="truss_box", truss_width=0.40, color="#1c1d22"
        ),
        LightingPipe(
            uid="p3",
            name="Cerce",
            kind="curved_pipe",
            arc_radius=2.5,
            arc_sweep_deg=360.0,
        ),
        LightingPipe(
            uid="p4", name="Ladder", kind="ladder", ladder_height=3.0, rung_count=5
        ),
        LightingPipe(
            uid="p5", name="Boom", kind="boom", ladder_height=2.2, rung_count=3
        ),
    ]
    olc_path = tmp_path / "rigging_test.olc"
    OlcWriter(olc_path, show).write()

    reloaded = LightShow()
    ImportFile(reloaded, olc_path, FileType.OLC).parse_sync()
    by_uid = {p.uid: p for p in reloaded.lighting_pipes}
    assert by_uid["p1"].kind == "pipe"
    assert by_uid["p2"].kind == "truss_box"
    assert by_uid["p2"].truss_width == pytest.approx(0.40)
    assert by_uid["p2"].color == "#1c1d22"
    assert by_uid["p3"].kind == "curved_pipe"
    assert by_uid["p3"].arc_radius == pytest.approx(2.5)
    assert by_uid["p3"].arc_sweep_deg == pytest.approx(360.0)
    assert by_uid["p4"].kind == "ladder"
    assert by_uid["p4"].rung_count == 5
    assert by_uid["p5"].kind == "boom"
