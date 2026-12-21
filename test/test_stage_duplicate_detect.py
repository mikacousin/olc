"""Unit tests for format-agnostic stage floor duplicate detection on import."""

from __future__ import annotations

import pathlib

from olc.files.file_type import FileType
from olc.files.import_file import ImportFile
from olc.files.stage_detect import (
    detect_scenery_stage_floor,
    resolve_stage_from_scenery,
)
from olc.show.lightshow import LightShow, StageConfig


def _quad_mesh(
    x0: float,
    x1: float,
    y0: float,
    y1: float,
    z: float = 0.0,
    name: str = "Floor",
) -> dict:
    return {
        "name": name,
        "vertices": [
            [x0, y0, z],
            [x1, y0, z],
            [x1, y1, z],
            [x0, y1, z],
        ],
        "indices": [0, 1, 2, 0, 2, 3],
    }


def _vertical_wall_mesh(
    x0: float,
    x1: float,
    y: float,
    z0: float = 0.0,
    z1: float = 8.0,
    name: str = "Wall",
) -> dict:
    return {
        "name": name,
        "vertices": [
            [x0, y, z0],
            [x1, y, z0],
            [x1, y, z1],
            [x0, y, z1],
        ],
        "indices": [0, 1, 2, 0, 2, 3],
    }


def test_detects_dedicated_floor_slab_at_z_zero() -> None:
    scenery = [_quad_mesh(-12.5, 13.0, -5.0, 12.0, z=-0.02, name="VenueFloor")]
    res = detect_scenery_stage_floor(scenery, base_width=12.0, base_depth=10.0)
    assert res.detected is True
    assert res.width == 25.5
    assert res.depth == 17.0
    assert res.coverage_ratio >= 0.95


def test_detects_floor_inside_combined_venue_mesh_ignoring_walls_and_ceiling() -> None:
    # Single mesh combining floor (Z=0), tall back wall (Z=0..14), and ceiling (Z=14)
    combined = {
        "name": "TheatreMonolith",
        "vertices": [
            # Floor 16x12 at Z=0
            [-8.0, -6.0, 0.0],
            [8.0, -6.0, 0.0],
            [8.0, 6.0, 0.0],
            [-8.0, 6.0, 0.0],
            # Back wall at Y=6, Z=0..14
            [-8.0, 6.0, 0.0],
            [8.0, 6.0, 0.0],
            [8.0, 6.0, 14.0],
            [-8.0, 6.0, 14.0],
            # Ceiling 16x12 at Z=14
            [-8.0, -6.0, 14.0],
            [8.0, -6.0, 14.0],
            [8.0, 6.0, 14.0],
            [-8.0, 6.0, 14.0],
        ],
        "indices": [
            0,
            1,
            2,
            0,
            2,
            3,
            4,
            5,
            6,
            4,
            6,
            7,
            8,
            9,
            10,
            8,
            10,
            11,
        ],
    }
    res = detect_scenery_stage_floor([combined])
    assert res.detected is True
    assert res.width == 16.0
    assert res.depth == 12.0


def test_ignores_walls_ceilings_and_small_risers() -> None:
    scenery = [
        _vertical_wall_mesh(-10.0, 10.0, 5.0, 0.0, 10.0, name="BackWall"),
        _quad_mesh(-10.0, 10.0, -6.0, 6.0, z=9.0, name="GridCeiling"),
        # Small 2x1 m riser at Z=0.2 m (only 2 m² vs 120 m² default stage)
        _quad_mesh(-1.0, 1.0, -0.5, 0.5, z=0.2, name="SmallRiser"),
    ]
    res = detect_scenery_stage_floor(scenery)
    assert res.detected is False
    updated, _ = resolve_stage_from_scenery(scenery)
    assert updated is None


def test_import_file_disables_default_stage_for_mvr_and_esf3d_but_not_olc() -> None:
    floor_scenery = [_quad_mesh(-9.0, 9.0, -6.0, 6.0, z=0.0)]

    # MVR with floor -> disables default stage & calibrates dimensions
    ls_mvr = LightShow()
    assert ls_mvr.stage.enabled is True
    imp_mvr = ImportFile(ls_mvr, pathlib.Path("dummy.mvr"), FileType.MVR)
    imp_mvr.data.data["scenery"] = floor_scenery
    imp_mvr.do_import()
    assert ls_mvr.stage.enabled is False
    assert ls_mvr.stage.width == 18.0
    assert ls_mvr.stage.depth == 12.0

    # Eos .esf3d with floor & option disabled -> keeps default stage enabled
    ls_eos = LightShow()
    imp_eos = ImportFile(ls_eos, pathlib.Path("dummy.esf3d"), FileType.ESF3D)
    imp_eos.actions["auto_disable_duplicate_stage"] = False
    imp_eos.data.data["scenery"] = floor_scenery
    imp_eos.do_import()
    assert ls_eos.stage.enabled is True

    # Native .olc file -> never overrides saved stage.enabled
    ls_olc = LightShow()
    ls_olc.stage = StageConfig(width=12.0, depth=10.0, enabled=True)
    imp_olc = ImportFile(ls_olc, pathlib.Path("dummy.olc"), FileType.OLC)
    imp_olc.data.data["scenery"] = floor_scenery
    imp_olc.do_import()
    assert ls_olc.stage.enabled is True


def test_detect_stage_floor_from_scene_objects_and_primitives() -> None:
    """Floor detection works on instanced SceneObject + SceneAsset and primitives."""
    from olc.show.scene import SceneAsset, SceneObject

    # 1. Instanced SceneAsset shifted in XY via TRS
    asset = SceneAsset(
        asset_id="a3d:floor",
        name="Floor Slab",
        vertices=[
            [-8.0, -5.0, 0.0],
            [8.0, -5.0, 0.0],
            [8.0, 5.0, 0.0],
            [-8.0, 5.0, 0.0],
        ],
        indices=[0, 1, 2, 0, 2, 3],
    )
    obj = SceneObject(
        uid="so-floor",
        name="Stage Floor",
        kind="architecture",
        asset_id="a3d:floor",
        position=[0.0, 0.0, 0.0],
    )
    res = detect_scenery_stage_floor(
        [], scene_objects=[obj], scene_assets={"a3d:floor": asset}
    )
    assert res.detected is True
    assert res.width == 16.0
    assert res.depth == 10.0

    # 2. Procedural box primitive at Z=0
    prim_floor = SceneObject(
        uid="so-prim-floor",
        name="Deck",
        kind="primitive",
        primitive="box",
        size=[14.0, 12.0, 0.1],
        position=[0.0, 0.0, -0.1],
    )
    ls = LightShow()
    assert ls.stage.enabled is True
    imp = ImportFile(ls, pathlib.Path("dummy.esf3d"), FileType.ESF3D)
    imp.data.data["scene_objects"] = [prim_floor]
    imp.do_import()
    assert ls.stage.enabled is False
    assert ls.stage.width == 14.0
    assert ls.stage.depth == 12.0
