# -*- coding: utf-8 -*-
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
"""Automatic detection & conversion of imported MVR/ESF3D rigging structures.

Detects:
- Curved pipes & curved trusses (*cerces* / *perches courbes*) via 2D Kåsa circle fit
- Straight box / triangular / flat trusses (cross-section measurement)
- Vertical ladders and booms
"""

from __future__ import annotations

import math
from collections.abc import Mapping, Sequence
from typing import Any

import numpy as np

from olc.files.stage_detect import _trs_transform_points
from olc.show.lightshow import LightingPipe

_RIGGING_KEYWORDS = (
    "perche",
    "courbe",
    "cerce",
    "curved",
    "circle",
    "truss",
    "pont",
    "ladder",
    "echelle",
    "échelle",
    "boom",
    "totem",
    "pipe",
    "rigging",
)
_CURVED_KEYWORDS = ("courbe", "cerce", "curved", "circle", "arc", "ring", "halfring")
_LADDER_KEYWORDS = ("ladder", "echelle", "échelle")
_BOOM_KEYWORDS = ("boom", "totem", "mât", "mat ")


def _fit_circle_2d_kasa(
    xs: np.ndarray, ys: np.ndarray
) -> tuple[float, float, float, float] | None:
    """Fit a 2D circle ``(cx, cy, radius, rms_error)`` to XY points using Kåsa."""
    if xs.size < 6:
        return None
    xm = float(xs.mean())
    ym = float(ys.mean())
    u = xs - xm
    v = ys - ym
    suu = float(np.sum(u * u))
    suv = float(np.sum(u * v))
    svv = float(np.sum(v * v))
    suuu = float(np.sum(u * u * u))
    svvv = float(np.sum(v * v * v))
    suvv = float(np.sum(u * v * v))
    svuu = float(np.sum(v * u * u))

    det = suu * svv - suv * suv
    if abs(det) < 1e-9:
        return None
    rhs1 = 0.5 * (suuu + suvv)
    rhs2 = 0.5 * (svvv + svuu)
    uc = (rhs1 * svv - rhs2 * suv) / det
    vc = (suu * rhs2 - suv * rhs1) / det
    cx = xm + uc
    cy = ym + vc
    radii = np.sqrt((xs - cx) ** 2 + (ys - cy) ** 2)
    r_mean = float(radii.mean())
    if not math.isfinite(r_mean) or r_mean < 1e-4:
        return None
    rms = float(np.sqrt(np.mean((radii - r_mean) ** 2)))
    return cx, cy, r_mean, rms


def _circular_arc_span(angles_rad: np.ndarray) -> tuple[float, float]:
    """Return ``(start_deg, sweep_deg)`` covering the contiguous angular arc."""
    if angles_rad.size == 0:
        return 0.0, 360.0
    ang = np.sort(np.mod(angles_rad, 2.0 * math.pi))
    diffs = np.diff(ang)
    wrap_gap = float((2.0 * math.pi) - ang[-1] + ang[0])
    all_gaps = np.append(diffs, wrap_gap)
    max_gap_idx = int(np.argmax(all_gaps))
    max_gap = float(all_gaps[max_gap_idx])

    if max_gap < math.radians(25.0):
        return 0.0, 360.0

    start_idx = (max_gap_idx + 1) % ang.size
    start_rad = float(ang[start_idx])
    sweep_rad = (2.0 * math.pi) - max_gap
    start_deg = math.degrees(start_rad)
    sweep_deg = math.degrees(sweep_rad)
    if start_deg > 180.0:
        start_deg -= 360.0
    for target in (90.0, 180.0, 270.0):
        if abs(sweep_deg - target) <= 6.0:
            sweep_deg = target
            break
    for target_s in (-180.0, -90.0, 0.0, 90.0, 180.0):
        if abs(start_deg - target_s) <= 5.0:
            start_deg = target_s
            break
    return round(start_deg, 2), round(sweep_deg, 2)


def detect_curved_pipe_from_vertices(
    verts: np.ndarray | Sequence[Sequence[float]],
    *,
    name: str = "",
    layer: str = "",
    mvr_uuid: str = "",
) -> dict[str, Any] | None:
    """Detect if *verts* (world-space Nx3) represent a curved pipe or curved truss."""
    pts = np.asarray(verts, dtype=np.float64)
    if pts.ndim != 2 or pts.shape[0] < 12 or pts.shape[1] < 3:
        return None
    z_min, z_max = float(pts[:, 2].min()), float(pts[:, 2].max())
    z_span = z_max - z_min
    if z_span > 0.80:
        return None

    fit = _fit_circle_2d_kasa(pts[:, 0], pts[:, 1])
    if fit is None:
        return None
    cx, cy, r_mean, rms = fit
    if not (0.35 <= r_mean <= 20.0):
        return None
    if rms / r_mean > 0.14:
        return None

    radii = np.sqrt((pts[:, 0] - cx) ** 2 + (pts[:, 1] - cy) ** 2)
    radial_span = float(radii.max() - radii.min())
    angles = np.arctan2(pts[:, 1] - cy, pts[:, 0] - cx)
    start_deg, sweep_deg = _circular_arc_span(angles)

    # Reject short straight-ish segments that happen to fit a huge circle
    arc_len = r_mean * math.radians(sweep_deg)
    if arc_len < 0.60:
        return None

    is_truss = radial_span > 0.14 or z_span > 0.14
    kind = "curved_truss" if is_truss else "curved_pipe"
    z_center = max(0.0, 0.5 * (z_min + z_max))
    low = f"{name} {layer}".lower()
    color = "#1c1d22" if ("black" in low or "noir" in low) else ""

    pipe = LightingPipe(
        name=name or ("Curved Truss" if is_truss else "Curved Pipe"),
        x_min=round(cx, 3),
        x_max=round(cx, 3),
        y=round(cy, 3),
        z=round(z_center, 3),
        diameter=0.05,
        layer=layer if layer and layer != "rigging" else "",
        mvr_uuid=mvr_uuid,
        kind=kind,
        truss_width=round(max(0.20, min(0.80, radial_span)), 3) if is_truss else 0.29,
        truss_height=round(max(0.20, min(0.80, z_span)), 3) if is_truss else 0.29,
        arc_radius=round(r_mean, 3),
        arc_start_deg=start_deg,
        arc_sweep_deg=sweep_deg,
        color=color,
    )
    return pipe.to_dict()


def classify_straight_truss(
    verts: np.ndarray | Sequence[Sequence[float]],
    axis: Sequence[float],
    *,
    name: str = "",
) -> tuple[str, float, float]:
    """Classify a straight rigging mesh into ``(kind, truss_width, truss_height)``."""
    pts = np.asarray(verts, dtype=np.float64)
    if pts.ndim != 2 or pts.shape[0] < 4:
        return "pipe", 0.29, 0.29
    ax = np.asarray(axis, dtype=np.float64)
    mag = float(np.linalg.norm(ax))
    if mag < 1e-6:
        return "pipe", 0.29, 0.29
    ax = ax / mag
    ref = np.array([0.0, 0.0, 1.0]) if abs(ax[2]) < 0.9 else np.array([1.0, 0.0, 0.0])
    u = np.cross(ax, ref)
    u_mag = float(np.linalg.norm(u))
    if u_mag < 1e-6:
        return "pipe", 0.29, 0.29
    u /= u_mag
    v = np.cross(u, ax)

    centered = pts - pts.mean(axis=0)
    su = float((centered @ u).max() - (centered @ u).min())
    sv = float((centered @ v).max() - (centered @ v).min())
    sec_max = max(su, sv)
    if 0.14 <= sec_max <= 0.85:
        low = name.lower()
        kind = "truss_tri" if ("tri" in low or "3pt" in low) else "truss_box"
        tw = round(max(0.15, min(0.80, su)), 3)
        th = round(max(0.15, min(0.80, sv)), 3)
        return kind, tw, th
    return "pipe", 0.29, 0.29


def _should_inspect_as_rigging(name: str, layer: str, obj_kind: str) -> bool:
    if obj_kind == "truss":
        return True
    low = f"{name} {layer}".lower()
    return any(kw in low for kw in _RIGGING_KEYWORDS)


def convert_imported_rigging_objects(
    scene_objects: Sequence[Any],
    scene_assets: Mapping[str, Any],
) -> tuple[list[Any], dict[str, Any], list[dict[str, Any]]]:
    """Extract curved pipes, trusses, ladders and booms from imported ``scene_objects``.

    Returns ``(remaining_scene_objects, pruned_scene_assets, detected_pipes)``.
    """
    remaining: list[Any] = []
    detected_pipes: list[dict[str, Any]] = []

    for obj in scene_objects:
        is_dict = isinstance(obj, dict)
        name = (
            str(obj.get("name") or "")
            if is_dict
            else str(getattr(obj, "name", "") or "")
        )
        layer = (
            str(obj.get("layer") or "")
            if is_dict
            else str(getattr(obj, "layer", "") or "")
        )
        obj_kind = (
            str(obj.get("kind") or "")
            if is_dict
            else str(getattr(obj, "kind", "") or "")
        )
        prim = (
            str(obj.get("primitive") or "")
            if is_dict
            else str(getattr(obj, "primitive", "") or "")
        )
        asset_id = (
            str(obj.get("asset_id") or "")
            if is_dict
            else str(getattr(obj, "asset_id", "") or "")
        )
        uid = (
            str(obj.get("uid") or "") if is_dict else str(getattr(obj, "uid", "") or "")
        )

        if not _should_inspect_as_rigging(name, layer, obj_kind):
            remaining.append(obj)
            continue

        pos = (
            list(obj.get("position") or [0.0, 0.0, 0.0])
            if is_dict
            else list(getattr(obj, "position", [0.0, 0.0, 0.0]))
        )
        rot = (
            list(obj.get("rotation") or [0.0, 0.0, 0.0])
            if is_dict
            else list(getattr(obj, "rotation", [0.0, 0.0, 0.0]))
        )
        scale = (
            list(obj.get("scale") or [1.0, 1.0, 1.0])
            if is_dict
            else list(getattr(obj, "scale", [1.0, 1.0, 1.0]))
        )
        size = (
            list(obj.get("size") or [1.0, 1.0, 1.0])
            if is_dict
            else list(getattr(obj, "size", [1.0, 1.0, 1.0]))
        )

        world_verts: list[list[float]] = []
        if asset_id and asset_id in scene_assets:
            asset = scene_assets[asset_id]
            raw_v = (
                asset.get("vertices") or ()
                if isinstance(asset, dict)
                else getattr(asset, "vertices", ()) or ()
            )
            if raw_v:
                world_verts = _trs_transform_points(raw_v, pos, rot, scale)

        low = f"{name} {layer}".lower()

        # 1. Curved pipe / cerce
        if world_verts and any(kw in low for kw in _CURVED_KEYWORDS):
            curved = detect_curved_pipe_from_vertices(
                world_verts,
                name=name,
                layer="rigging" if layer in ("", "scenery") else layer,
                mvr_uuid=uid,
            )
            if curved is not None:
                detected_pipes.append(curved)
                continue

        # 2. Ladder / Boom (vertical rigging)
        if any(kw in low for kw in _LADDER_KEYWORDS) or any(
            kw in low for kw in _BOOM_KEYWORDS
        ):
            if world_verts:
                pts = np.asarray(world_verts, dtype=np.float64)
                x0, x1 = float(pts[:, 0].min()), float(pts[:, 0].max())
                y0, y1 = float(pts[:, 1].min()), float(pts[:, 1].max())
                z0, z1 = float(pts[:, 2].min()), float(pts[:, 2].max())
                span_xy = math.hypot(x1 - x0, y1 - y0)
                span_z = z1 - z0
                if span_z >= 0.80 and span_xy <= 1.50:
                    is_boom = any(kw in low for kw in _BOOM_KEYWORDS) or z0 <= 0.25
                    pipe = LightingPipe(
                        name=name or ("Boom" if is_boom else "Ladder"),
                        x_min=round(x0, 3),
                        x_max=round(x1, 3),
                        y=round(0.5 * (y0 + y1), 3),
                        z=round(max(0.0, z1), 3),
                        kind="boom" if is_boom else "ladder",
                        truss_width=round(max(0.25, min(1.2, span_xy)), 3),
                        ladder_height=round(max(0.5, span_z), 3),
                        rung_count=4,
                        mvr_uuid=uid,
                    )
                    detected_pipes.append(pipe.to_dict())
                    continue

        # 3. Straight truss / pipe
        if world_verts:
            pts = np.asarray(world_verts, dtype=np.float64)
            centered = pts - pts.mean(axis=0)
            _, _, vh = np.linalg.svd(centered, full_matrices=False)
            axis = vh[0]
            proj = centered @ axis
            lo, hi = float(proj.min()), float(proj.max())
            span = hi - lo
            if span >= 0.50:
                p0 = pts.mean(axis=0) + axis * lo
                p1 = pts.mean(axis=0) + axis * hi
                rkind, tw, th = classify_straight_truss(pts, axis, name=name)
                if (
                    rkind != "pipe"
                    or "perche" in low
                    or "pipe" in low
                    or obj_kind == "truss"
                ):
                    y0_r, y1_r = round(float(p0[1]), 3), round(float(p1[1]), 3)
                    z0_r, z1_r = (
                        round(max(0.0, float(p0[2])), 3),
                        round(max(0.0, float(p1[2])), 3),
                    )
                    pipe = LightingPipe(
                        name=name or "Truss",
                        x_min=round(float(p0[0]), 3),
                        x_max=round(float(p1[0]), 3),
                        y=y0_r,
                        z=z0_r,
                        y2=y1_r if abs(y1_r - y0_r) > 1e-3 else None,
                        z2=z1_r if abs(z1_r - z0_r) > 1e-3 else None,
                        kind=rkind,
                        truss_width=tw,
                        truss_height=th,
                        mvr_uuid=uid,
                    )
                    detected_pipes.append(pipe.to_dict())
                    continue
        elif prim == "box" and obj_kind == "truss":
            w = float(size[0]) * abs(float(scale[0]))
            d = float(size[1]) * abs(float(scale[1]))
            h = float(size[2]) * abs(float(scale[2]))
            if max(w, d) >= 0.50 and min(w, d, h) <= 0.85:
                rkind = "truss_tri" if "tri" in low else "truss_box"
                if w >= d:
                    p0x, p1x = float(pos[0]) - w * 0.5, float(pos[0]) + w * 0.5
                    p0y, p1y = float(pos[1]), float(pos[1])
                    tw = d
                else:
                    p0x, p1x = float(pos[0]), float(pos[0])
                    p0y, p1y = float(pos[1]) - d * 0.5, float(pos[1]) + d * 0.5
                    tw = w
                pipe = LightingPipe(
                    name=name or "Truss",
                    x_min=round(p0x, 3),
                    x_max=round(p1x, 3),
                    y=round(p0y, 3),
                    z=round(max(0.0, float(pos[2])), 3),
                    y2=round(p1y, 3) if abs(p1y - p0y) > 1e-3 else None,
                    kind=rkind,
                    truss_width=round(max(0.15, tw), 3),
                    truss_height=round(max(0.15, h), 3),
                    mvr_uuid=uid,
                )
                detected_pipes.append(pipe.to_dict())
                continue

        remaining.append(obj)

    used_assets = {
        str(o.get("asset_id") or "")
        if isinstance(o, dict)
        else str(getattr(o, "asset_id", "") or "")
        for o in remaining
    }
    pruned_assets = {
        aid: asset for aid, asset in scene_assets.items() if aid in used_assets
    }
    return remaining, pruned_assets, detected_pipes
