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
"""Instanced 3D scene objects and reusable mesh assets for OLC and olc-viz."""

from __future__ import annotations

import base64
import hashlib
import json
import math
import struct
import typing
import uuid
import zlib
from collections.abc import Mapping
from dataclasses import dataclass, field
from typing import Any

import numpy as np

VALID_SCENE_KINDS: tuple[str, ...] = (
    "primitive",
    "prop",
    "person",
    "riser",
    "architecture",
    "truss",
    "video",
    "audio",
    "mesh",
)

VALID_SCENE_PRIMITIVES: tuple[str, ...] = (
    "",
    "box",
    "wall",
    "cylinder",
    "cone",
    "sphere",
    "plane",
    "ramp",
    "stairs",
    "stage_deck",
    "led_wall",
    "video_screen",
    "line_array",
    "speaker",
    "monitor",
    "person_standing",
    "person_seated",
    "chair",
    "table",
)

DEFAULT_SCENE_COLOR: tuple[float, float, float] = (0.45, 0.45, 0.50)


def _vec3_floats(
    val: Any,  # noqa: ANN401
    default: tuple[float, float, float],
    decimals: int = 4,
) -> list[float]:
    if isinstance(val, (list, tuple)) and len(val) >= 3:
        try:
            return [
                round(float(val[0]), decimals),
                round(float(val[1]), decimals),
                round(float(val[2]), decimals),
            ]
        except (TypeError, ValueError):
            pass
    return [default[0], default[1], default[2]]


def _rgb_floats(
    val: Any,  # noqa: ANN401
    default: tuple[float, float, float] = DEFAULT_SCENE_COLOR,
) -> list[float]:
    if isinstance(val, str) and val.strip().startswith("#") and len(val.strip()) == 7:
        s = val.strip().lstrip("#")
        try:
            return [
                round(int(s[0:2], 16) / 255.0, 4),
                round(int(s[2:4], 16) / 255.0, 4),
                round(int(s[4:6], 16) / 255.0, 4),
            ]
        except ValueError:
            pass
    if isinstance(val, (list, tuple)) and len(val) >= 3:
        try:
            return [
                max(0.0, min(1.0, round(float(val[0]), 4))),
                max(0.0, min(1.0, round(float(val[1]), 4))),
                max(0.0, min(1.0, round(float(val[2]), 4))),
            ]
        except (TypeError, ValueError):
            pass
    return [default[0], default[1], default[2]]


def mat3_to_euler_xyz_deg(
    u: tuple[float, float, float],
    v: tuple[float, float, float],
    w: tuple[float, float, float],
) -> list[float]:
    """Extract extrinsic XYZ Euler angles in degrees from orthonormal columns (u, v, w).

    Matches ``Rz(rz) * Ry(ry) * Rx(rx)``.
    """
    sy = max(-1.0, min(1.0, -u[2]))
    ry = math.asin(sy)
    if abs(sy) < 0.99999:
        rx = math.atan2(v[2], w[2])
        rz = math.atan2(u[1], u[0])
    else:
        rx = 0.0
        rz = math.atan2(-v[0], v[1])
    return [
        round(math.degrees(rx), 3),
        round(math.degrees(ry), 3),
        round(math.degrees(rz), 3),
    ]


def quat_to_euler_xyz_deg(qx: float, qy: float, qz: float, qw: float) -> list[float]:
    """Convert quaternion ``(x, y, z, w)`` to extrinsic XYZ Euler degrees."""
    xx, yy, zz = qx * qx, qy * qy, qz * qz
    xy, xz, yz = qx * qy, qx * qz, qy * qz
    wx, wy, wz = qw * qx, qw * qy, qw * qz
    u = (1.0 - 2.0 * (yy + zz), 2.0 * (xy + wz), 2.0 * (xz - wy))
    v = (2.0 * (xy - wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz + wx))
    w = (2.0 * (xz + wy), 2.0 * (yz - wx), 1.0 - 2.0 * (xx + yy))
    return mat3_to_euler_xyz_deg(u, v, w)


def classify_scene_object_kind(
    name: str,
    layer: str = "",
    size_xyz: tuple[float, float, float] = (1.0, 1.0, 1.0),
) -> str:
    """Infer semantic ``SceneObject.kind`` from name, layer, and dimensions."""
    low = f"{name} {layer}".strip().lower()
    if any(
        kw in low
        for kw in (
            "person",
            "figure",
            "actor",
            "mannequin",
            "silhouette",
            "dancer",
            "human",
            "comedien",
            "comédien",
            "personnage",
        )
    ):
        return "person"
    if any(
        kw in low
        for kw in (
            "truss",
            "pont",
            "perche",
            "bridge",
            "pipe",
            "cerce",
            "ladder",
            "echelle",
            "échelle",
        )
    ):
        return "truss"
    if any(
        kw in low
        for kw in (
            "wall",
            "floor",
            "ground",
            "ceiling",
            "proscenium",
            "salle",
            "hall",
            "building",
            "mur",
            "sol",
            "plafond",
            "architecture",
        )
    ):
        return "architecture"
    if any(
        kw in low
        for kw in (
            "riser",
            "praticable",
            "stair",
            "escalier",
            "ramp",
            "podium",
            "platform",
            "plateau",
        )
    ):
        return "riser"
    # Flat wide low cylinder/slab on floor is typically a stage riser
    sx, sy, sz = size_xyz
    if "cylind" in low and min(sx, sy) >= 1.5 and 0.01 <= sz <= 1.2:
        return "riser"
    return "prop"


@dataclass
class SceneAsset:
    """Reusable local-space 3D mesh asset referenced by one or more ``SceneObject``s."""

    asset_id: str
    name: str = ""
    vertices: list[list[float]] = field(default_factory=list)
    normals: list[list[float]] = field(default_factory=list)
    indices: list[int] = field(default_factory=list)
    uvs: list[list[float]] = field(default_factory=list)
    default_color: list[float] = field(
        default_factory=lambda: list(DEFAULT_SCENE_COLOR)
    )
    default_material: dict[str, Any] | None = None

    def to_dict(self) -> dict[str, Any]:
        """Serialize asset to a JSON-friendly dictionary."""
        out: dict[str, Any] = {
            "asset_id": self.asset_id,
            "name": self.name,
            "vertices": self.vertices,
            "normals": self.normals,
            "indices": self.indices,
            "default_color": list(self.default_color),
        }
        if self.uvs:
            out["uvs"] = self.uvs
        if self.default_material is not None:
            out["default_material"] = dict(self.default_material)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> SceneAsset:
        """Deserialize a ``SceneAsset`` from a dictionary."""
        return cls(
            asset_id=str(data.get("asset_id") or str(uuid.uuid4())),
            name=str(data.get("name") or ""),
            vertices=[
                [float(v[0]), float(v[1]), float(v[2])]
                for v in (data.get("vertices") or [])
            ],
            normals=[
                [float(n[0]), float(n[1]), float(n[2])]
                for n in (data.get("normals") or [])
            ],
            indices=[int(i) for i in (data.get("indices") or [])],
            uvs=[[float(u[0]), float(u[1])] for u in (data.get("uvs") or [])],
            default_color=_rgb_floats(data.get("default_color")),
            default_material=(
                dict(data["default_material"])
                if isinstance(data.get("default_material"), dict)
                else None
            ),
        )


@dataclass
class SceneObject:
    """Editable 3D stage scenery object (primitive or ``SceneAsset`` instance)."""

    uid: str = field(default_factory=lambda: str(uuid.uuid4()))
    name: str = "Object"
    kind: str = "prop"
    primitive: str = ""
    asset_id: str = ""
    position: list[float] = field(default_factory=lambda: [0.0, 0.0, 0.0])
    rotation: list[float] = field(default_factory=lambda: [0.0, 0.0, 0.0])
    scale: list[float] = field(default_factory=lambda: [1.0, 1.0, 1.0])
    size: list[float] = field(default_factory=lambda: [1.0, 1.0, 1.0])
    color: list[float] = field(default_factory=lambda: list(DEFAULT_SCENE_COLOR))
    material: dict[str, Any] | None = None
    layer: str = ""
    group_id: str = ""
    visible: bool = True
    locked: bool = False
    skirt: bool = False
    railings: str = ""
    step_count: int = 0

    def __post_init__(self) -> None:
        if not self.uid:
            self.uid = str(uuid.uuid4())
        if self.kind not in VALID_SCENE_KINDS:
            self.kind = "prop"
        if self.primitive not in VALID_SCENE_PRIMITIVES:
            self.primitive = ""
        self.position = _vec3_floats(self.position, (0.0, 0.0, 0.0))
        self.rotation = _vec3_floats(self.rotation, (0.0, 0.0, 0.0), decimals=3)
        self.scale = _vec3_floats(self.scale, (1.0, 1.0, 1.0))
        self.size = [
            max(0.01, abs(v)) for v in _vec3_floats(self.size, (1.0, 1.0, 1.0))
        ]
        self.color = _rgb_floats(self.color)
        self.skirt = bool(self.skirt)
        self.railings = "".join(
            ch for ch in str(self.railings or "").upper() if ch in "NSEWLR"
        )
        self.step_count = max(0, int(self.step_count or 0))

    def to_dict(self) -> dict[str, Any]:
        """Serialize scene object to a compact JSON-friendly dictionary."""
        out: dict[str, Any] = {
            "uid": self.uid,
            "name": self.name,
            "kind": self.kind,
            "position": list(self.position),
            "rotation": list(self.rotation),
            "scale": list(self.scale),
            "color": list(self.color),
        }
        if self.primitive:
            out["primitive"] = self.primitive
            out["size"] = list(self.size)
        if self.asset_id:
            out["asset_id"] = self.asset_id
        if self.material is not None:
            out["material"] = dict(self.material)
        if self.layer:
            out["layer"] = self.layer
        if self.group_id:
            out["group_id"] = self.group_id
        if not self.visible:
            out["visible"] = False
        if self.locked:
            out["locked"] = True
        if self.skirt:
            out["skirt"] = True
        if self.railings:
            out["railings"] = self.railings
        if self.step_count > 0:
            out["step_count"] = int(self.step_count)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> SceneObject:
        """Deserialize a ``SceneObject`` from a dictionary."""
        return cls(
            uid=str(data.get("uid") or str(uuid.uuid4())),
            name=str(data.get("name") or "Object"),
            kind=str(data.get("kind") or "prop"),
            primitive=str(data.get("primitive") or ""),
            asset_id=str(data.get("asset_id") or ""),
            position=_vec3_floats(data.get("position"), (0.0, 0.0, 0.0)),
            rotation=_vec3_floats(data.get("rotation"), (0.0, 0.0, 0.0), decimals=3),
            scale=_vec3_floats(data.get("scale"), (1.0, 1.0, 1.0)),
            size=_vec3_floats(data.get("size"), (1.0, 1.0, 1.0)),
            color=_rgb_floats(data.get("color")),
            material=(
                dict(data["material"])
                if isinstance(data.get("material"), dict)
                else None
            ),
            layer=str(data.get("layer") or ""),
            group_id=str(data.get("group_id") or ""),
            visible=bool(data.get("visible", True)),
            locked=bool(data.get("locked", False)),
            skirt=bool(data.get("skirt", False)),
            railings=str(data.get("railings") or ""),
            step_count=int(data.get("step_count") or 0),
        )


def encode_scene_assets_bin(assets: Mapping[str, SceneAsset]) -> bytes:
    """Encode ``SceneAsset`` mapping into compact little-endian ``OLCA`` v1 binary."""
    items = [assets[k] for k in sorted(assets.keys())]
    chunks: list[bytes] = [struct.pack("<4sII", b"OLCA", 1, len(items))]
    for asset in items:
        meta: dict[str, Any] = {
            "asset_id": asset.asset_id,
            "name": asset.name,
            "default_color": list(asset.default_color),
        }
        if asset.default_material is not None:
            meta["default_material"] = asset.default_material
        meta_bytes = json.dumps(meta, separators=(",", ":")).encode("utf-8")

        v_arr = (
            np.asarray(asset.vertices, dtype="<f4").reshape(-1, 3)
            if asset.vertices
            else np.empty((0, 3), dtype="<f4")
        )
        n_arr = (
            np.asarray(asset.normals, dtype="<f4").reshape(-1, 3)
            if asset.normals
            else np.empty((0, 3), dtype="<f4")
        )
        i_arr = (
            np.asarray(asset.indices, dtype="<u4").reshape(-1)
            if asset.indices
            else np.empty((0,), dtype="<u4")
        )
        chunks.append(struct.pack("<I", len(meta_bytes)))
        chunks.append(meta_bytes)
        chunks.append(struct.pack("<I", int(v_arr.shape[0])))
        chunks.append(v_arr.tobytes())
        chunks.append(struct.pack("<I", int(n_arr.shape[0])))
        chunks.append(n_arr.tobytes())
        chunks.append(struct.pack("<I", int(i_arr.shape[0])))
        chunks.append(i_arr.tobytes())
    return b"".join(chunks)


def decode_scene_assets_bin(data: bytes) -> dict[str, SceneAsset]:
    """Decode little-endian ``OLCA`` v1 binary into ``{asset_id: SceneAsset}``."""
    if len(data) < 12 or data[:4] != b"OLCA":
        return {}
    _magic, version, count = struct.unpack_from("<4sII", data, 0)
    if version != 1:
        return {}
    offset = 12
    out: dict[str, SceneAsset] = {}
    for _ in range(count):
        if offset + 4 > len(data):
            break
        (meta_len,) = struct.unpack_from("<I", data, offset)
        offset += 4
        if offset + meta_len > len(data):
            break
        meta = json.loads(data[offset : offset + meta_len].decode("utf-8"))
        offset += meta_len

        if offset + 4 > len(data):
            break
        (n_verts,) = struct.unpack_from("<I", data, offset)
        offset += 4
        v_bytes = n_verts * 12
        if offset + v_bytes > len(data):
            break
        v_arr = np.frombuffer(
            data, dtype="<f4", count=n_verts * 3, offset=offset
        ).reshape(-1, 3)
        offset += v_bytes

        if offset + 4 > len(data):
            break
        (n_norms,) = struct.unpack_from("<I", data, offset)
        offset += 4
        n_bytes = n_norms * 12
        if offset + n_bytes > len(data):
            break
        n_arr = np.frombuffer(
            data, dtype="<f4", count=n_norms * 3, offset=offset
        ).reshape(-1, 3)
        offset += n_bytes

        if offset + 4 > len(data):
            break
        (n_idx,) = struct.unpack_from("<I", data, offset)
        offset += 4
        i_bytes = n_idx * 4
        if offset + i_bytes > len(data):
            break
        i_arr = np.frombuffer(data, dtype="<u4", count=n_idx, offset=offset)
        offset += i_bytes

        aid = str(meta.get("asset_id") or "")
        if not aid:
            continue
        out[aid] = SceneAsset(
            asset_id=aid,
            name=str(meta.get("name") or ""),
            vertices=v_arr.astype(float).tolist(),
            normals=n_arr.astype(float).tolist(),
            indices=i_arr.astype(int).tolist(),
            default_color=_rgb_floats(meta.get("default_color")),
            default_material=(
                dict(meta["default_material"])
                if isinstance(meta.get("default_material"), dict)
                else None
            ),
        )
    return out


def encode_scene_assets_b64(assets: Mapping[str, SceneAsset]) -> str:
    """Compress and base64-encode ``SceneAsset`` mapping for `.olc` JSON storage."""
    if not assets:
        return ""
    raw = encode_scene_assets_bin(assets)
    return base64.b64encode(zlib.compress(raw, level=6)).decode("ascii")


def decode_scene_assets_b64(b64_str: str) -> dict[str, SceneAsset]:
    """Decode base64+zlib ``OLCA`` v1 payload from `.olc` JSON storage."""
    if not b64_str:
        return {}
    try:
        raw = zlib.decompress(base64.b64decode(b64_str.encode("ascii")))
    except (ValueError, zlib.error):
        return {}
    return decode_scene_assets_bin(raw)


def compute_scene_assets_hash(assets: Mapping[str, SceneAsset]) -> str:
    """Return a short deterministic digest for *assets* to gate ZMQ binary syncs."""
    if not assets:
        return ""
    h = hashlib.sha1()
    for aid in sorted(assets.keys()):
        a = assets[aid]
        h.update(aid.encode("utf-8"))
        h.update(
            struct.pack(
                "<III",
                len(a.vertices),
                len(a.normals),
                len(a.indices),
            )
        )
    return h.hexdigest()[:16]


def legacy_scenery_to_scene_objects(
    scenery: list[dict[str, typing.Any]],
) -> tuple[dict[str, SceneAsset], list[SceneObject]]:
    """Convert legacy scenery dicts into ``SceneAsset`` and ``SceneObject``."""
    assets: dict[str, SceneAsset] = {}
    objects: list[SceneObject] = []
    for idx, mesh in enumerate(scenery):
        raw_v = mesh.get("vertices") or []
        raw_i = mesh.get("indices") or []
        if not raw_v or not raw_i:
            continue
        pts = np.asarray(raw_v, dtype=np.float64).reshape(-1, 3)
        cx = float((pts[:, 0].min() + pts[:, 0].max()) * 0.5)
        cy = float((pts[:, 1].min() + pts[:, 1].max()) * 0.5)
        cz = float(pts[:, 2].min())
        local_pts = pts - np.array([cx, cy, cz], dtype=np.float64)
        sx = float(pts[:, 0].max() - pts[:, 0].min())
        sy = float(pts[:, 1].max() - pts[:, 1].min())
        sz = float(pts[:, 2].max() - pts[:, 2].min())
        name = str(mesh.get("name") or f"Scenery {idx + 1}").strip()
        layer = str(mesh.get("layer") or "").strip()
        color = _rgb_floats(mesh.get("color"))
        mat = dict(mesh["material"]) if isinstance(mesh.get("material"), dict) else None
        aid = f"legacy:{idx}_{hashlib.sha1(local_pts.tobytes()).hexdigest()[:10]}"
        assets[aid] = SceneAsset(
            asset_id=aid,
            name=name,
            vertices=np.round(local_pts, 5).tolist(),
            normals=[
                [float(n[0]), float(n[1]), float(n[2])]
                for n in (mesh.get("normals") or [])
            ],
            indices=[int(i) for i in raw_i],
            default_color=color,
            default_material=mat,
        )
        objects.append(
            SceneObject(
                uid=str(mesh.get("uid") or str(uuid.uuid4())),
                name=name,
                kind=classify_scene_object_kind(name, layer, (sx, sy, sz)),
                asset_id=aid,
                position=[cx, cy, cz],
                rotation=[0.0, 0.0, 0.0],
                scale=[1.0, 1.0, 1.0],
                color=color,
                material=mat,
                layer=layer,
            )
        )
    return assets, objects


def parse_obj_mesh(obj_bytes: bytes, name: str = "Model") -> SceneAsset:
    """Parse a Wavefront ``.obj`` mesh into a centered, floor-snapped ``SceneAsset``."""
    raw_verts: list[list[float]] = []
    raw_norms: list[list[float]] = []
    out_verts: list[list[float]] = []
    out_norms: list[list[float]] = []
    out_indices: list[int] = []

    text = obj_bytes.decode("utf-8", errors="replace")
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        tag = parts[0]
        if tag == "v" and len(parts) >= 4:
            try:
                raw_verts.append([float(parts[1]), float(parts[2]), float(parts[3])])
            except ValueError:
                continue
        elif tag == "vn" and len(parts) >= 4:
            try:
                raw_norms.append([float(parts[1]), float(parts[2]), float(parts[3])])
            except ValueError:
                continue
        elif tag == "f" and len(parts) >= 4:
            face_refs: list[tuple[int, int | None]] = []
            for tok in parts[1:]:
                comps = tok.split("/")
                try:
                    vi = int(comps[0])
                except ValueError:
                    continue
                vi = vi - 1 if vi > 0 else len(raw_verts) + vi
                ni: int | None = None
                if len(comps) >= 3 and comps[2]:
                    try:
                        n_raw = int(comps[2])
                        ni = n_raw - 1 if n_raw > 0 else len(raw_norms) + n_raw
                    except ValueError:
                        ni = None
                if 0 <= vi < len(raw_verts):
                    face_refs.append((vi, ni))
            if len(face_refs) < 3:
                continue
            for tri_i in range(1, len(face_refs) - 1):
                tri = (face_refs[0], face_refs[tri_i], face_refs[tri_i + 1])
                p0 = raw_verts[tri[0][0]]
                p1 = raw_verts[tri[1][0]]
                p2 = raw_verts[tri[2][0]]
                ux, uy, uz = p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]
                vx, vy, vz = p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]
                fnx = uy * vz - uz * vy
                fny = uz * vx - ux * vz
                fnz = ux * vy - uy * vx
                mag = math.sqrt(fnx * fnx + fny * fny + fnz * fnz)
                flat_n = (
                    [fnx / mag, fny / mag, fnz / mag] if mag > 1e-8 else [0.0, 0.0, 1.0]
                )
                for vi, ni in tri:
                    out_indices.append(len(out_verts))
                    out_verts.append(list(raw_verts[vi]))
                    if ni is not None and 0 <= ni < len(raw_norms):
                        out_norms.append(list(raw_norms[ni]))
                    else:
                        out_norms.append(list(flat_n))

    if out_verts:
        pts = np.asarray(out_verts, dtype=np.float64)
        cx = float((pts[:, 0].min() + pts[:, 0].max()) * 0.5)
        cy = float((pts[:, 1].min() + pts[:, 1].max()) * 0.5)
        cz = float(pts[:, 2].min())
        pts -= np.array([cx, cy, cz], dtype=np.float64)
        out_verts = np.round(pts, 5).tolist()

    digest = hashlib.sha1(obj_bytes).hexdigest()[:12]
    return SceneAsset(
        asset_id=f"obj:{digest}",
        name=name,
        vertices=out_verts,
        normals=out_norms,
        indices=out_indices,
    )
