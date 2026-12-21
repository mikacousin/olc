# Open Lighting Console
# Copyright (c) 2026 Mika Cousin <mika.cousin@gmail.com>
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program. If not, see <http://www.gnu.org/licenses/>.
"""Format-agnostic detection of an imported 3D stage floor overlapping OLC's default
stage."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Any, Mapping, Sequence

# Minimum |normal.z| to classify a triangle as quasi-horizontal (~25° slope tolerance)
_MIN_HORIZONTAL_NZ = 0.90
# Vertical window around Z = 0.0 m considered stage-floor level
_FLOOR_Z_MIN = -0.35
_FLOOR_Z_MAX = 0.25
# Minimum fraction of the default OLC stage footprint covered to flag a duplicate floor
_MIN_COVERAGE_RATIO = 0.35
# Reasonable bounds (meters) for calibrating StageConfig width/depth to the detected
# floor
_MIN_STAGE_DIM = 4.0
_MAX_STAGE_DIM = 80.0


@dataclass(frozen=True)
class DetectedStageFloor:
    """Result of scanning imported 3D scenery meshes for an existing stage floor."""

    detected: bool
    width: float
    depth: float
    coverage_ratio: float
    floor_area_m2: float


def _iter_mesh_triangles(
    mesh: dict[str, Any],
) -> list[tuple[Sequence[float], Sequence[float], Sequence[float]]]:
    """Return triangle vertex triples from a scenery mesh dict."""
    verts = mesh.get("vertices")
    if not isinstance(verts, (list, tuple)) or len(verts) < 3:
        return []
    indices = mesh.get("indices")
    n_verts = len(verts)
    tris: list[tuple[Sequence[float], Sequence[float], Sequence[float]]] = []
    if isinstance(indices, (list, tuple)) and len(indices) >= 3:
        limit = len(indices) - (len(indices) % 3)
        for i in range(0, limit, 3):
            i0, i1, i2 = int(indices[i]), int(indices[i + 1]), int(indices[i + 2])
            if 0 <= i0 < n_verts and 0 <= i1 < n_verts and 0 <= i2 < n_verts:
                tris.append((verts[i0], verts[i1], verts[i2]))
    else:
        limit = n_verts - (n_verts % 3)
        for i in range(0, limit, 3):
            tris.append((verts[i], verts[i + 1], verts[i + 2]))
    return tris


def _trs_transform_points(
    verts: Sequence[Sequence[float]],
    pos: Sequence[float],
    rot_deg: Sequence[float],
    scale: Sequence[float],
) -> list[list[float]]:
    """Transform local *verts* into world space using T(pos)*Rz*Ry*Rx*S(scale)."""
    px, py, pz = float(pos[0]), float(pos[1]), float(pos[2])
    sx, sy, sz = float(scale[0]), float(scale[1]), float(scale[2])
    rx, ry, rz = (
        math.radians(float(rot_deg[0])),
        math.radians(float(rot_deg[1])),
        math.radians(float(rot_deg[2])),
    )
    if abs(rx) < 1e-6 and abs(ry) < 1e-6 and abs(rz) < 1e-6:
        return [
            [float(v[0]) * sx + px, float(v[1]) * sy + py, float(v[2]) * sz + pz]
            for v in verts
        ]
    cx, sx_r = math.cos(rx), math.sin(rx)
    cy, sy_r = math.cos(ry), math.sin(ry)
    cz, sz_r = math.cos(rz), math.sin(rz)
    # R = Rz * Ry * Rx
    m00 = cy * cz
    m01 = cz * sx_r * sy_r - cx * sz_r
    m02 = cx * cz * sy_r + sx_r * sz_r
    m10 = cy * sz_r
    m11 = cx * cz + sx_r * sy_r * sz_r
    m12 = -cz * sx_r + cx * sy_r * sz_r
    m20 = -sy_r
    m21 = cy * sx_r
    m22 = cx * cy
    out: list[list[float]] = []
    for v in verts:
        lx = float(v[0]) * sx
        ly = float(v[1]) * sy
        lz = float(v[2]) * sz
        out.append(
            [
                m00 * lx + m01 * ly + m02 * lz + px,
                m10 * lx + m11 * ly + m12 * lz + py,
                m20 * lx + m21 * ly + m22 * lz + pz,
            ]
        )
    return out


def _scene_objects_to_world_meshes(
    scene_objects: Sequence[Any] | None,
    scene_assets: Mapping[str, Any] | None,
) -> list[dict[str, Any]]:
    """Materialize visible *scene_objects* into world-space mesh dicts."""
    if not scene_objects:
        return []
    assets = scene_assets or {}
    meshes: list[dict[str, Any]] = []
    for obj in scene_objects:
        if isinstance(obj, dict):
            vis = obj.get("visible", True)
            asset_id = str(obj.get("asset_id") or "")
            prim = str(obj.get("primitive") or "")
            pos = obj.get("position") or (0.0, 0.0, 0.0)
            rot = obj.get("rotation") or (0.0, 0.0, 0.0)
            scale = obj.get("scale") or (1.0, 1.0, 1.0)
            size = obj.get("size") or (1.0, 1.0, 1.0)
        else:
            vis = getattr(obj, "visible", True)
            asset_id = str(getattr(obj, "asset_id", "") or "")
            prim = str(getattr(obj, "primitive", "") or "")
            pos = getattr(obj, "position", (0.0, 0.0, 0.0))
            rot = getattr(obj, "rotation", (0.0, 0.0, 0.0))
            scale = getattr(obj, "scale", (1.0, 1.0, 1.0))
            size = getattr(obj, "size", (1.0, 1.0, 1.0))
        if not vis:
            continue
        if asset_id and asset_id in assets:
            asset = assets[asset_id]
            verts = (
                asset.get("vertices")
                if isinstance(asset, dict)
                else getattr(asset, "vertices", None)
            )
            indices = (
                asset.get("indices")
                if isinstance(asset, dict)
                else getattr(asset, "indices", None)
            )
            if verts:
                meshes.append(
                    {
                        "vertices": _trs_transform_points(verts, pos, rot, scale),
                        "indices": list(indices) if indices else [],
                    }
                )
        elif prim in ("box", "plane", "ramp", "stairs", "cylinder"):
            hx = max(0.01, float(size[0])) * 0.5
            hy = max(0.01, float(size[1])) * 0.5
            hz = max(0.0, float(size[2]))
            local_verts = [
                [-hx, -hy, 0.0],
                [hx, -hy, 0.0],
                [hx, hy, 0.0],
                [-hx, hy, 0.0],
                [-hx, -hy, hz],
                [hx, -hy, hz],
                [hx, hy, hz],
                [-hx, hy, hz],
            ]
            meshes.append(
                {
                    "vertices": _trs_transform_points(local_verts, pos, rot, scale),
                    "indices": [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
                }
            )
    return meshes


def detect_scenery_stage_floor(
    scenery: Sequence[dict[str, Any]],
    base_width: float = 12.0,
    base_depth: float = 10.0,
    *,
    scene_objects: Sequence[Any] | None = None,
    scene_assets: Mapping[str, Any] | None = None,
) -> DetectedStageFloor:
    """Detect whether *scenery* (or *scene_objects*) already contains a stage floor
    overlapping OLC's default stage.

    Works identically across all 3D import formats (MVR, ETC Eos Augment3d, etc.) and
    for both dedicated floor slabs and combined venue meshes (floor + walls + ceiling
    in one mesh).
    """
    bw = max(1.0, float(base_width))
    bd = max(1.0, float(base_depth))
    half_w = bw * 0.5
    half_d = bd * 0.5
    base_area = bw * bd

    all_meshes = list(scenery or []) + _scene_objects_to_world_meshes(
        scene_objects, scene_assets
    )
    if not all_meshes:
        return DetectedStageFloor(False, bw, bd, 0.0, 0.0)

    floor_area_in_stage = 0.0
    total_floor_area = 0.0
    min_x = math.inf
    max_x = -math.inf
    min_y = math.inf
    max_y = -math.inf

    for mesh in all_meshes:
        if not isinstance(mesh, dict):
            continue
        for v0, v1, v2 in _iter_mesh_triangles(mesh):
            z0, z1, z2 = float(v0[2]), float(v1[2]), float(v2[2])
            z_mid = (z0 + z1 + z2) / 3.0
            if z_mid < _FLOOR_Z_MIN or z_mid > _FLOOR_Z_MAX:
                continue

            x0, y0 = float(v0[0]), float(v0[1])
            x1, y1 = float(v1[0]), float(v1[1])
            x2, y2 = float(v2[0]), float(v2[1])

            ax, ay, az = x1 - x0, y1 - y0, z1 - z0
            bx, by, bz = x2 - x0, y2 - y0, z2 - z0
            cx = ay * bz - az * by
            cy = az * bx - ax * bz
            cz = ax * by - ay * bx
            norm = math.sqrt(cx * cx + cy * cy + cz * cz)
            if norm < 1e-8:
                continue
            if abs(cz) / norm < _MIN_HORIZONTAL_NZ:
                continue

            tri_area = 0.5 * norm
            total_floor_area += tri_area
            if x0 < min_x:
                min_x = x0
            if x1 < min_x:
                min_x = x1
            if x2 < min_x:
                min_x = x2
            if x0 > max_x:
                max_x = x0
            if x1 > max_x:
                max_x = x1
            if x2 > max_x:
                max_x = x2
            if y0 < min_y:
                min_y = y0
            if y1 < min_y:
                min_y = y1
            if y2 < min_y:
                min_y = y2
            if y0 > max_y:
                max_y = y0
            if y1 > max_y:
                max_y = y1
            if y2 > max_y:
                max_y = y2

            # Count horizontal area overlapping the default OLC stage footprint.
            # Use triangle XY bounding-box overlap fraction so large floor quads
            # (only 2 triangles spanning 25x17 m) are accurately accounted for.
            tx_min = min(x0, x1, x2)
            tx_max = max(x0, x1, x2)
            ty_min = min(y0, y1, y2)
            ty_max = max(y0, y1, y2)
            ox = min(tx_max, half_w) - max(tx_min, -half_w)
            oy = min(ty_max, half_d) - max(ty_min, -half_d)
            if ox > 0.0 and oy > 0.0:
                bbox_area = (tx_max - tx_min) * (ty_max - ty_min)
                if bbox_area > 1e-6:
                    overlap_frac = min(1.0, (ox * oy) / bbox_area)
                    floor_area_in_stage += tri_area * overlap_frac
                else:
                    floor_area_in_stage += tri_area

    coverage = floor_area_in_stage / base_area if base_area > 0.0 else 0.0
    if coverage < _MIN_COVERAGE_RATIO or not math.isfinite(min_x):
        return DetectedStageFloor(
            False, bw, bd, round(coverage, 3), round(total_floor_area, 2)
        )

    det_w = round(max(_MIN_STAGE_DIM, min(_MAX_STAGE_DIM, max_x - min_x)), 1)
    det_d = round(max(_MIN_STAGE_DIM, min(_MAX_STAGE_DIM, max_y - min_y)), 1)
    return DetectedStageFloor(
        detected=True,
        width=det_w,
        depth=det_d,
        coverage_ratio=round(coverage, 3),
        floor_area_m2=round(total_floor_area, 2),
    )


def resolve_stage_from_scenery(
    scenery: Sequence[dict[str, Any]],
    current_stage: dict[str, Any] | None = None,
    *,
    scene_objects: Sequence[Any] | None = None,
    scene_assets: Mapping[str, Any] | None = None,
) -> tuple[dict[str, Any] | None, DetectedStageFloor]:
    """Return an updated StageConfig dict (``enabled=False``) when *scenery* includes
    a floor."""
    base = dict(current_stage) if isinstance(current_stage, dict) else {}
    bw = float(base.get("width", 12.0))
    bd = float(base.get("depth", 10.0))
    res = detect_scenery_stage_floor(
        scenery,
        base_width=bw,
        base_depth=bd,
        scene_objects=scene_objects,
        scene_assets=scene_assets,
    )
    if not res.detected:
        return None, res
    updated = {
        "width": res.width,
        "depth": res.depth,
        "color": str(base.get("color", "#222226")),
        "grid_spacing": float(base.get("grid_spacing", 1.0)),
        "fog_density": float(base.get("fog_density", 0.35)),
        "enabled": False,
    }
    return updated, res
