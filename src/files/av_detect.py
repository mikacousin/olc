# -*- coding: utf-8 -*-
# Open Lighting Console
# Copyright (c) 2026 Mika Cousin <mika.cousin@gmail.com>
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
# GNU General Public License for more details.
# You should have received a copy of the GNU General Public License
# along with this program. If not, see <http://www.gnu.org/licenses/>.
"""Heuristic detection of LED walls, video screens, line arrays, speakers, and
stage monitors in MVR and Eos ESF3D imports."""

from __future__ import annotations

import re
from typing import Any

from olc.files.stage_detect import _trs_transform_points
from olc.show.scene import SceneAsset, SceneObject

_SKIP_PRIMITIVES = frozenset(
    {
        "stage_deck",
        "stairs",
        "ramp",
        "led_wall",
        "video_screen",
        "line_array",
        "speaker",
        "monitor",
    }
)

_LED_RE = re.compile(
    r"\b(led\s*wall|video\s*wall|mur\s*led|led\b|roe\b|absen\b|unilumin\b|novastar\b)\b",
    re.IGNORECASE,
)
_SCREEN_RE = re.compile(
    r"\b(video\s*screen|videoscreen|projection\s*screen|projector\s*screen|"
    r"ecran|écran|screen)\b",
    re.IGNORECASE,
)
_SCREEN_EXCLUDE_RE = re.compile(r"\b(scrim|cyc|cyclorama|tulle)\b", re.IGNORECASE)
_LINE_ARRAY_RE = re.compile(
    r"\b(line\s*array|linearray|grappe|k1\b|k2\b|kara\b|kiva\b|l-?acoustics|"
    r"d&b\b|gsl\b|ksl\b|v-?series|j-?series|leopard|panther|lyon|"
    r"pa\s*hang|pa\s*(?:left|right|l|r)\b)\b",
    re.IGNORECASE,
)
_MONITOR_RE = re.compile(
    r"\b(wedge|floor\s*monitor|stage\s*monitor|monitor|retour|bain\s+de\s+pied)\b",
    re.IGNORECASE,
)
_SPEAKER_RE = re.compile(
    r"\b(speaker|haut[\s-]*parleur|enceinte|caisson|baffle|diffusion|"
    r"subwoofer|sub\b|ks28|sb28|b22|sl-?sub|"
    r"front\s*fill|frontfill|out\s*fill|outfill|side\s*fill|sidefill)\b",
    re.IGNORECASE,
)


def _asset_verts(asset: SceneAsset | dict[str, Any] | None) -> list[Any]:
    """Return raw vertex list from a SceneAsset or serialized asset dict."""
    if asset is None:
        return []
    if isinstance(asset, SceneAsset):
        return list(asset.vertices)
    if isinstance(asset, dict):
        return list(asset.get("vertices") or [])
    return []


def _object_world_bbox(
    obj: SceneObject | dict[str, Any],
    assets: dict[str, Any],
) -> tuple[float, float, float, float, float, float] | None:
    """Compute `(min_x, max_x, min_y, max_y, min_z, max_z)` in world space."""
    if isinstance(obj, SceneObject):
        aid = obj.asset_id
        pos = obj.position
        rot = obj.rotation
        scale = obj.scale
        size = obj.size
    else:
        aid = str(obj.get("asset_id") or "")
        pos = tuple(obj.get("position") or (0.0, 0.0, 0.0))
        rot = tuple(obj.get("rotation") or (0.0, 0.0, 0.0))
        scale = tuple(obj.get("scale") or (1.0, 1.0, 1.0))
        size = tuple(obj.get("size") or (1.0, 1.0, 1.0))

    verts = _asset_verts(assets.get(aid)) if aid else []
    if verts:
        wverts = _trs_transform_points(verts, pos, rot, scale)
        xs = [float(v[0]) for v in wverts]
        ys = [float(v[1]) for v in wverts]
        zs = [float(v[2]) for v in wverts]
        return min(xs), max(xs), min(ys), max(ys), min(zs), max(zs)

    w = abs(float(size[0]) * float(scale[0]))
    d = abs(float(size[1]) * float(scale[1]))
    h = abs(float(size[2]) * float(scale[2]))
    if w <= 0.0 or d <= 0.0 or h <= 0.0:
        return None
    px, py, pz = float(pos[0]), float(pos[1]), float(pos[2])
    return px - w * 0.5, px + w * 0.5, py - d * 0.5, py + d * 0.5, pz, pz + h


def _classify_av_primitive(
    name: str,
    layer: str,
    kind: str,
    bbox: tuple[float, float, float, float, float, float],
) -> tuple[str, str, tuple[float, float, float], float, list[float], int] | None:
    """Return `(kind, primitive, size_wdh, z_base, color, step_count)` or ``None``."""
    min_x, max_x, min_y, max_y, min_z, _max_z = bbox
    dx = max(0.02, max_x - min_x)
    dy = max(0.02, max_y - min_y)
    dz = max(0.02, _max_z - min_z)
    text = f"{name} {layer}".strip()

    # 1. LED Wall / Video Screen
    if _LED_RE.search(text) or (
        kind == "video" and min(dx, dy) <= 0.40 and max(dx, dy) >= 1.0 and dz >= 0.8
    ):
        w = max(dx, dy)
        d = min(dx, dy, 0.35)
        yaw = 90.0 if dy > dx else 0.0
        return ("video", "led_wall", (w, max(0.06, d), dz), yaw, [0.12, 0.13, 0.16], 0)

    if (_SCREEN_RE.search(text) and not _SCREEN_EXCLUDE_RE.search(text)) or (
        kind == "video" and max(dx, dy) >= 1.0 and dz >= 0.8
    ):
        w = max(dx, dy)
        d = min(dx, dy, 0.50)
        yaw = 90.0 if dy > dx else 0.0
        return (
            "video",
            "video_screen",
            (w, max(0.04, d), dz),
            yaw,
            [0.82, 0.84, 0.86],
            0,
        )

    # 2. Line Array (tall or elevated PA cluster)
    if (
        _LINE_ARRAY_RE.search(text)
        and (min_z >= 1.2 or dz >= 1.1)
        and max(dx, dy) <= 2.5
    ):
        boxes = max(3, min(16, round(dz / 0.35)))
        return ("audio", "line_array", (dx, dy, dz), 0.0, [0.14, 0.15, 0.17], boxes)

    # 3. Stage Monitor / Wedge (low on floor)
    if _MONITOR_RE.search(text) and min_z <= 0.45 and dz <= 0.70 and max(dx, dy) <= 1.3:
        return ("audio", "monitor", (dx, dy, dz), 0.0, [0.14, 0.15, 0.17], 0)

    # 4. Point-source Speaker / Sub
    if _SPEAKER_RE.search(text) and max(dx, dy, dz) <= 2.6:
        return ("audio", "speaker", (dx, dy, dz), 0.0, [0.14, 0.15, 0.17], 0)

    return None


def convert_imported_av_objects(
    objects: list[Any],
    assets: dict[str, Any],
) -> tuple[list[Any], dict[str, Any], int]:
    """Convert imported MVR/ESF3D A/V objects into parametric A/V primitives."""
    converted = 0
    out_objects: list[Any] = []

    for obj in objects:
        is_dc = isinstance(obj, SceneObject)
        prim = obj.primitive if is_dc else str(obj.get("primitive") or "")
        if prim in _SKIP_PRIMITIVES:
            out_objects.append(obj)
            continue

        name = obj.name if is_dc else str(obj.get("name") or "")
        layer = obj.layer if is_dc else str(obj.get("layer") or "")
        kind = obj.kind if is_dc else str(obj.get("kind") or "")
        bbox = _object_world_bbox(obj, assets)
        if bbox is None:
            out_objects.append(obj)
            continue

        match = _classify_av_primitive(name, layer, kind, bbox)
        if match is None:
            out_objects.append(obj)
            continue

        new_kind, new_prim, new_size, yaw_hint, new_color, step_count = match
        min_x, max_x, min_y, max_y, min_z, _max_z = bbox
        cx = 0.5 * (min_x + max_x)
        cy = 0.5 * (min_y + max_y)

        if is_dc:
            rot_z = obj.rotation[2] if abs(obj.rotation[2]) > 1e-3 else yaw_hint
            out_objects.append(
                SceneObject(
                    uid=obj.uid,
                    name=obj.name or new_prim.replace("_", " ").title(),
                    kind=new_kind,
                    primitive=new_prim,
                    asset_id="",
                    position=[cx, cy, min_z],
                    rotation=[0.0, 0.0, rot_z],
                    scale=[1.0, 1.0, 1.0],
                    size=list(new_size),
                    color=new_color,
                    layer="av",
                    visible=obj.visible,
                    locked=False,
                    step_count=step_count,
                )
            )
        else:
            orig_rot = list(obj.get("rotation") or [0.0, 0.0, 0.0])
            rot_z = float(orig_rot[2]) if abs(float(orig_rot[2])) > 1e-3 else yaw_hint
            updated = dict(obj)
            updated["kind"] = new_kind
            updated["primitive"] = new_prim
            updated["asset_id"] = ""
            updated["position"] = [cx, cy, min_z]
            updated["rotation"] = [0.0, 0.0, rot_z]
            updated["scale"] = [1.0, 1.0, 1.0]
            updated["size"] = list(new_size)
            updated["color"] = new_color
            updated["layer"] = "av"
            updated["locked"] = False
            if step_count > 0:
                updated["step_count"] = step_count
            out_objects.append(updated)
        converted += 1

    # Prune orphaned assets
    used_assets = {
        (o.asset_id if isinstance(o, SceneObject) else str(o.get("asset_id") or ""))
        for o in out_objects
    }
    used_assets.discard("")
    pruned_assets = {aid: a for aid, a in assets.items() if aid in used_assets}
    return out_objects, pruned_assets, converted
