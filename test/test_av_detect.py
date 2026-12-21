# -*- coding: utf-8 -*-
"""Tests for automatic A/V (LED wall, video screen, line array, speaker, monitor)."""

from __future__ import annotations

from olc.files.av_detect import convert_imported_av_objects
from olc.show.scene import SceneAsset, SceneObject


def _box_asset(aid: str, w: float, d: float, h: float) -> SceneAsset:
    hx, hy = w * 0.5, d * 0.5
    verts = [
        [-hx, -hy, 0.0],
        [hx, -hy, 0.0],
        [hx, hy, 0.0],
        [-hx, hy, 0.0],
        [-hx, -hy, h],
        [hx, -hy, h],
        [hx, hy, h],
        [-hx, hy, h],
    ]
    return SceneAsset(asset_id=aid, vertices=verts, indices=[0, 1, 2, 0, 2, 3])


def test_convert_imported_av_objects_detects_all_av_types() -> None:
    """LED walls, video screens, line arrays, speakers, and wedges are converted."""
    assets = {
        "a_led": _box_asset("a_led", 6.0, 0.12, 3.5),
        "a_scr": _box_asset("a_scr", 4.0, 0.10, 2.25),
        "a_la": _box_asset("a_la", 1.1, 0.65, 2.8),
        "a_spk": _box_asset("a_spk", 0.6, 0.55, 0.9),
        "a_mon": _box_asset("a_mon", 0.55, 0.45, 0.35),
        "a_wall": _box_asset("a_wall", 5.0, 0.25, 3.0),
    }
    objects = [
        SceneObject(
            uid="u1",
            name="ROE LED Wall",
            kind="architecture",
            asset_id="a_led",
            position=[0.0, 4.0, 1.0],
        ),
        SceneObject(
            uid="u2",
            name="VideoScreen Main",
            kind="architecture",
            asset_id="a_scr",
            position=[0.0, 5.0, 2.0],
        ),
        SceneObject(
            uid="u3",
            name="L-Acoustics K2 Left",
            kind="architecture",
            asset_id="a_la",
            position=[-6.0, 0.0, 5.0],
        ),
        SceneObject(
            uid="u4",
            name="KS28 Sub",
            kind="architecture",
            asset_id="a_spk",
            position=[-5.0, -1.0, 0.0],
        ),
        SceneObject(
            uid="u5",
            name="Stage Wedge 1",
            kind="architecture",
            asset_id="a_mon",
            position=[-2.0, -3.0, 0.0],
        ),
        SceneObject(
            uid="u6",
            name="Back Wall",
            kind="architecture",
            asset_id="a_wall",
            position=[0.0, 6.0, 0.0],
        ),
    ]

    out_objs, out_assets, count = convert_imported_av_objects(objects, assets)
    assert count == 5
    by_uid = {o.uid: o for o in out_objs}

    assert by_uid["u1"].primitive == "led_wall"
    assert by_uid["u1"].kind == "video"
    assert by_uid["u1"].layer == "av"
    assert by_uid["u1"].asset_id == ""

    assert by_uid["u2"].primitive == "video_screen"
    assert by_uid["u2"].kind == "video"

    assert by_uid["u3"].primitive == "line_array"
    assert by_uid["u3"].kind == "audio"
    assert by_uid["u3"].step_count >= 6

    assert by_uid["u4"].primitive == "speaker"
    assert by_uid["u4"].kind == "audio"

    assert by_uid["u5"].primitive == "monitor"
    assert by_uid["u5"].kind == "audio"

    # Unmatched scenery object and its asset remain intact
    assert by_uid["u6"].primitive == ""
    assert by_uid["u6"].asset_id == "a_wall"
    assert set(out_assets.keys()) == {"a_wall"}


def test_convert_imported_av_objects_supports_dict_objects() -> None:
    """Dict-serialized MVR objects are also converted and orphaned assets pruned."""
    assets = {"a1": {"vertices": [[-2.0, -0.05, 0.0], [2.0, 0.05, 2.5]]}}
    objects = [
        {
            "uid": "m1",
            "name": "Projection Screen",
            "kind": "architecture",
            "primitive": "",
            "asset_id": "a1",
            "position": [0.0, 3.0, 1.5],
            "rotation": [0.0, 0.0, 0.0],
            "scale": [1.0, 1.0, 1.0],
            "size": [1.0, 1.0, 1.0],
            "layer": "scenery",
            "visible": True,
        }
    ]
    out_objs, out_assets, count = convert_imported_av_objects(objects, assets)
    assert count == 1
    assert out_objs[0]["primitive"] == "video_screen"
    assert out_objs[0]["layer"] == "av"
    assert out_assets == {}


def test_convert_imported_av_objects_french_vectorworks_speaker() -> None:
    """French Vectorworks 'Haut-parleur' converts to speaker while pipes stay intact."""
    assets = {
        "a_hp": _box_asset("a_hp", 0.61, 0.61, 0.91),
        "a_pipe": _box_asset("a_pipe", 24.0, 0.05, 0.05),
    }
    objects = [
        SceneObject(
            uid="hp1",
            name="Haut-parleur",
            kind="prop",
            asset_id="a_hp",
            position=[-5.34, 8.89, -0.91],
            layer="son",
        ),
        SceneObject(
            uid="p1",
            name="Porteuse de lumière",
            kind="prop",
            asset_id="a_pipe",
            position=[0.0, 8.28, 0.0],
            layer="son",
        ),
    ]
    out_objs, out_assets, count = convert_imported_av_objects(objects, assets)
    assert count == 1
    by_uid = {o.uid: o for o in out_objs}
    assert by_uid["hp1"].kind == "audio"
    assert by_uid["hp1"].primitive == "speaker"
    assert by_uid["hp1"].layer == "av"
    assert by_uid["p1"].primitive == ""
    assert set(out_assets.keys()) == {"a_pipe"}
