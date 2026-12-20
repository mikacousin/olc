# -*- coding: utf-8 -*-
"""Tests for instanced SceneAsset / SceneObject model, .olc persistence, and actions."""

from __future__ import annotations

import pathlib

import pytest

from olc.files.file_type import FileType
from olc.files.import_file import ImportFile
from olc.files.olc.writer import OlcWriter
from olc.show.lightshow import LightShow
from olc.show.scene import (
    SceneAsset,
    SceneObject,
    classify_scene_object_kind,
    compute_scene_assets_hash,
    decode_scene_assets_b64,
    decode_scene_assets_bin,
    encode_scene_assets_b64,
    encode_scene_assets_bin,
    parse_obj_mesh,
)


def test_scene_asset_binary_and_b64_roundtrip() -> None:
    """OLCA v1 binary and zlib+b64 roundtrip preserve geometry and materials."""
    a1 = SceneAsset(
        asset_id="mesh_1",
        name="Chair",
        vertices=[[0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.5, 0.8]],
        normals=[[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        indices=[0, 1, 2],
        default_color=[0.8, 0.2, 0.1],
        default_material={"roughness": 0.4, "metallic": 0.1},
    )
    raw = encode_scene_assets_bin({"mesh_1": a1})
    assert raw[:4] == b"OLCA"
    decoded = decode_scene_assets_bin(raw)
    assert "mesh_1" in decoded
    assert decoded["mesh_1"].name == "Chair"
    assert len(decoded["mesh_1"].vertices) == 3
    for got_v, exp_v in zip(decoded["mesh_1"].vertices, a1.vertices, strict=True):
        assert got_v == pytest.approx(exp_v, abs=1e-5)
    assert decoded["mesh_1"].indices == [0, 1, 2]
    assert decoded["mesh_1"].default_color == pytest.approx([0.8, 0.2, 0.1], abs=1e-4)

    b64 = encode_scene_assets_b64({"mesh_1": a1})
    decoded_b64 = decode_scene_assets_b64(b64)
    assert "mesh_1" in decoded_b64
    assert compute_scene_assets_hash({"mesh_1": a1}) == compute_scene_assets_hash(
        decoded
    )


def test_olc_persistence_roundtrip_scene_objects_and_assets(
    tmp_path: pathlib.Path,
) -> None:
    """Saving and reopening an .olc file preserves SceneObjects and SceneAssets."""
    ls = LightShow()
    asset = SceneAsset(
        asset_id="a3d:chair",
        name="Chair",
        vertices=[[0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.5, 0.5, 0.5]],
        normals=[[0.0, 0.0, 1.0]] * 3,
        indices=[0, 1, 2],
        default_color=[0.3, 0.4, 0.5],
    )
    ls.scene_assets[asset.asset_id] = asset
    ls.scene_objects = [
        SceneObject(
            uid="obj-1",
            name="Chair 1",
            kind="prop",
            asset_id="a3d:chair",
            position=[1.5, -2.0, 0.0],
            rotation=[0.0, 0.0, 45.0],
            scale=[1.0, 1.0, 1.0],
            color=[0.9, 0.1, 0.2],
            layer="scenery",
        ),
        SceneObject(
            uid="obj-2",
            name="Riser 2x1",
            kind="riser",
            primitive="box",
            position=[-1.0, 3.0, 0.0],
            size=[2.0, 1.0, 0.4],
            color=[0.2, 0.2, 0.25],
            locked=True,
        ),
    ]

    olc_path = tmp_path / "scene_test.olc"
    OlcWriter(olc_path, ls).write()

    ls2 = LightShow()
    ImportFile(ls2, olc_path, FileType.OLC).parse_sync(auto_import=True)

    assert "a3d:chair" in ls2.scene_assets
    assert len(ls2.scene_objects) == 2
    o1, o2 = ls2.scene_objects
    assert o1.uid == "obj-1"
    assert o1.asset_id == "a3d:chair"
    assert o1.position == pytest.approx([1.5, -2.0, 0.0])
    assert o1.rotation == pytest.approx([0.0, 0.0, 45.0])
    assert o2.uid == "obj-2"
    assert o2.primitive == "box"
    assert o2.size == pytest.approx([2.0, 1.0, 0.4])
    assert o2.locked is True


def test_classify_kind_and_parse_obj_mesh() -> None:
    """Kind classifier and Wavefront .obj parser handle common stage elements."""
    assert classify_scene_object_kind("Figure Dance 21") == "person"
    assert classify_scene_object_kind("Wall - Upstage") == "architecture"
    assert classify_scene_object_kind("Praticable 2x1") == "riser"
    assert classify_scene_object_kind("Perche Courbe") == "truss"
    assert classify_scene_object_kind("Cylindre", size_xyz=(5.0, 5.0, 0.1)) == "riser"
    assert classify_scene_object_kind("Meyer MM-10AC") == "prop"

    obj_data = b"""
    # Simple quad
    v 0 0 1
    v 2 0 1
    v 2 2 3
    v 0 2 3
    f 1 2 3 4
    """
    asset = parse_obj_mesh(obj_data, name="Ramp")
    assert asset.asset_id.startswith("obj:")
    assert len(asset.vertices) == 6  # triangulated quad -> 2 triangles
    assert len(asset.indices) == 6
    # Centered in XY around 0 and base snapped to Z=0
    zs = [v[2] for v in asset.vertices]
    xs = [v[0] for v in asset.vertices]
    assert min(zs) == pytest.approx(0.0)
    assert (min(xs) + max(xs)) == pytest.approx(0.0)


def test_scene_actions_undo_redo_and_viz_commands(tmp_path: pathlib.Path) -> None:
    """scene.* actions support Undo/Redo, modified flag, and ZMQ commands."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication
    from olc.dmx_engine.patch_snapshot import build_snapshot

    app = CoreApplication(MagicMock())
    app.lightshow.set_not_modified()

    # 1. scene.create
    res = app.action_registry.execute(
        "scene.create",
        {
            "name": "Riser 1",
            "kind": "riser",
            "primitive": "box",
            "size": [2.0, 1.0, 0.4],
            "position": [1.0, 2.0, 0.0],
        },
    )
    assert isinstance(res, dict) and res["ok"] is True
    uid = res["uid"]
    assert app.lightshow.modified is True
    assert len(app.lightshow.scene_objects) == 1

    # 2. scene.update + Undo/Redo
    upd = app.action_registry.execute(
        "scene.update", uid, position=[3.0, -1.0, 0.5], locked=True
    )
    assert isinstance(upd, dict) and upd["ok"] is True
    assert app.lightshow.scene_objects[0].position == pytest.approx([3.0, -1.0, 0.5])
    assert app.lightshow.scene_objects[0].locked is True

    app.history.undo()
    assert app.lightshow.scene_objects[0].position == pytest.approx([1.0, 2.0, 0.0])
    assert app.lightshow.scene_objects[0].locked is False

    app.history.redo()
    assert app.lightshow.scene_objects[0].position == pytest.approx([3.0, -1.0, 0.5])

    # 3. scene.duplicate via viz_commands
    dup = app.viz_commands.handle(
        {"cmd": "duplicate_scene_object", "uid": uid, "offset": [1.0, 0.0, 0.0]}
    )
    assert isinstance(dup, dict) and dup["ok"] is True
    assert len(app.lightshow.scene_objects) == 2
    assert app.lightshow.scene_objects[1].position == pytest.approx([4.0, -1.0, 0.5])

    # 4. scene.import_model (.obj) + get_scene_assets_bin
    obj_path = tmp_path / "prop.obj"
    obj_path.write_text("v 0 0 0\nv 1 0 0\nv 0 1 1\nf 1 2 3\n", encoding="utf-8")
    imp_res = app.viz_commands.handle(
        {
            "cmd": "import_scene_model",
            "path": str(obj_path),
            "position": [0.0, 1.0, 0.0],
        }
    )
    assert isinstance(imp_res, dict) and imp_res["ok"] is True
    assert len(app.lightshow.scene_objects) == 3
    assert len(app.lightshow.scene_assets) == 1

    raw_bin = app.viz_commands.handle({"cmd": "get_scene_assets_bin"})
    assert isinstance(raw_bin, bytes) and raw_bin[:4] == b"OLCA"

    # Snapshot includes scene_objects & scene_assets_hash
    import json

    snap = json.loads(
        build_snapshot(
            [],
            1,
            scene_objects=app.lightshow.scene_objects,
            scene_assets=app.lightshow.scene_assets,
        ).decode("utf-8")
    )
    assert len(snap["scene_objects"]) == 3
    assert snap["scene_assets_count"] == 1
    assert snap["scene_assets_hash"]

    # 5. scene.delete + Undo
    del_res = app.viz_commands.handle(
        {"cmd": "delete_scene_object", "uid": imp_res["uid"]}
    )
    assert isinstance(del_res, dict) and del_res["ok"] is True
    assert len(app.lightshow.scene_objects) == 2
    assert len(app.lightshow.scene_assets) == 0  # pruned
    app.history.undo()
    assert len(app.lightshow.scene_objects) == 3
    assert len(app.lightshow.scene_assets) == 1
