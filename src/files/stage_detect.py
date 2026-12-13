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
from typing import Any, Sequence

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


def detect_scenery_stage_floor(
    scenery: Sequence[dict[str, Any]],
    base_width: float = 12.0,
    base_depth: float = 10.0,
) -> DetectedStageFloor:
    """Detect whether *scenery* already contains a stage floor overlapping OLC's
    default stage.

    Works identically across all 3D import formats (MVR, ETC Eos Augment3d, etc.) and
    for both dedicated floor slabs and combined venue meshes (floor + walls + ceiling
    in one mesh).
    """
    bw = max(1.0, float(base_width))
    bd = max(1.0, float(base_depth))
    half_w = bw * 0.5
    half_d = bd * 0.5
    base_area = bw * bd

    if not scenery:
        return DetectedStageFloor(False, bw, bd, 0.0, 0.0)

    floor_area_in_stage = 0.0
    total_floor_area = 0.0
    min_x = math.inf
    max_x = -math.inf
    min_y = math.inf
    max_y = -math.inf

    for mesh in scenery:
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
) -> tuple[dict[str, Any] | None, DetectedStageFloor]:
    """Return an updated StageConfig dict (``enabled=False``) when *scenery* includes
    a floor."""
    base = dict(current_stage) if isinstance(current_stage, dict) else {}
    bw = float(base.get("width", 12.0))
    bd = float(base.get("depth", 10.0))
    res = detect_scenery_stage_floor(scenery, base_width=bw, base_depth=bd)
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
