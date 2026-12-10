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
"""Pure-Python binary glTF 2.0 (`.glb`) mesh decoder for MVR SceneObjects."""

from __future__ import annotations

import base64
import json
import struct
import typing

import numpy as np

_GLB_MAGIC = b"glTF"
_CHUNK_JSON = 0x4E4F534A
_CHUNK_BIN = 0x004E4942

_NP_DTYPES: dict[int, tuple[np.dtype[typing.Any], int]] = {
    5120: (np.dtype("<i1"), 1),  # BYTE
    5121: (np.dtype("<u1"), 1),  # UNSIGNED_BYTE
    5122: (np.dtype("<i2"), 2),  # SHORT
    5123: (np.dtype("<u2"), 2),  # UNSIGNED_SHORT
    5125: (np.dtype("<u4"), 4),  # UNSIGNED_INT
    5126: (np.dtype("<f4"), 4),  # FLOAT
}

_TYPE_COUNTS: dict[str, int] = {
    "SCALAR": 1,
    "VEC2": 2,
    "VEC3": 3,
    "VEC4": 4,
    "MAT4": 16,
}

# Column-major 4x4 matrix (16 floats, glTF convention)
Mat4 = tuple[float, ...]

_MAT4_ID: Mat4 = (
    1.0,
    0.0,
    0.0,
    0.0,
    0.0,
    1.0,
    0.0,
    0.0,
    0.0,
    0.0,
    1.0,
    0.0,
    0.0,
    0.0,
    0.0,
    1.0,
)


class DecodedPrimitive:
    """One decoded triangle primitive in Z-up meters (NumPy-backed for speed)."""

    __slots__ = (
        "color",
        "_vertices",
        "_normals",
        "_indices",
        "_vertices_np",
        "_normals_np",
        "_indices_np",
    )

    def __init__(
        self,
        color: tuple[float, float, float],
        vertices: list[tuple[float, float, float]] | None = None,
        normals: list[tuple[float, float, float]] | None = None,
        indices: list[int] | None = None,
        *,
        vertices_np: np.ndarray | None = None,
        normals_np: np.ndarray | None = None,
        indices_np: np.ndarray | None = None,
    ) -> None:
        self.color = color
        self._vertices = vertices
        self._normals = normals
        self._indices = indices
        self._vertices_np = vertices_np
        self._normals_np = normals_np
        self._indices_np = indices_np

    @property
    def vertices(self) -> list[tuple[float, float, float]]:
        if self._vertices is None:
            if self._vertices_np is None or len(self._vertices_np) == 0:
                self._vertices = []
            else:
                self._vertices = [
                    (float(r[0]), float(r[1]), float(r[2]))
                    for r in self._vertices_np.tolist()
                ]
        return self._vertices

    @property
    def normals(self) -> list[tuple[float, float, float]]:
        if self._normals is None:
            if self._normals_np is None or len(self._normals_np) == 0:
                self._normals = []
            else:
                self._normals = [
                    (float(r[0]), float(r[1]), float(r[2]))
                    for r in self._normals_np.tolist()
                ]
        return self._normals

    @property
    def indices(self) -> list[int]:
        if self._indices is None:
            if self._indices_np is None or len(self._indices_np) == 0:
                self._indices = []
            else:
                self._indices = self._indices_np.tolist()
        return self._indices

    @property
    def triangle_count(self) -> int:
        if self._indices_np is not None:
            return int(self._indices_np.shape[0]) // 3
        if self._indices is not None:
            return len(self._indices) // 3
        return 0

    def as_numpy(self) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
        """Return `(vertices, normals, indices)` as contiguous NumPy arrays."""
        if self._vertices_np is None:
            v = self._vertices or []
            self._vertices_np = (
                np.asarray(v, dtype=np.float32)
                if v
                else np.empty((0, 3), dtype=np.float32)
            )
        if self._normals_np is None:
            n = self._normals or []
            self._normals_np = (
                np.asarray(n, dtype=np.float32)
                if n
                else np.empty((0, 3), dtype=np.float32)
            )
        if self._indices_np is None:
            idx = self._indices or []
            self._indices_np = (
                np.asarray(idx, dtype=np.int32)
                if idx
                else np.empty((0,), dtype=np.int32)
            )
        return self._vertices_np, self._normals_np, self._indices_np


def _mat4_mul(a: Mat4, b: Mat4) -> Mat4:
    """Multiply two column-major 4x4 matrices (`a @ b`)."""
    out = [0.0] * 16
    for col in range(4):
        for row in range(4):
            out[col * 4 + row] = (
                a[0 * 4 + row] * b[col * 4 + 0]
                + a[1 * 4 + row] * b[col * 4 + 1]
                + a[2 * 4 + row] * b[col * 4 + 2]
                + a[3 * 4 + row] * b[col * 4 + 3]
            )
    return tuple(out)


def _node_matrix(node: dict[str, typing.Any]) -> Mat4:
    raw_m = node.get("matrix")
    if isinstance(raw_m, list) and len(raw_m) == 16:
        return tuple(float(v) for v in raw_m)
    t = node.get("translation") or [0.0, 0.0, 0.0]
    r = node.get("rotation") or [0.0, 0.0, 0.0, 1.0]
    s = node.get("scale") or [1.0, 1.0, 1.0]
    tx, ty, tz = float(t[0]), float(t[1]), float(t[2])
    qx, qy, qz, qw = float(r[0]), float(r[1]), float(r[2]), float(r[3])
    sx, sy, sz = float(s[0]), float(s[1]), float(s[2])

    xx, yy, zz = qx * qx, qy * qy, qz * qz
    xy, xz, yz = qx * qy, qx * qz, qy * qz
    wx, wy, wz = qw * qx, qw * qy, qw * qz

    return (
        (1.0 - 2.0 * (yy + zz)) * sx,
        (2.0 * (xy + wz)) * sx,
        (2.0 * (xz - wy)) * sx,
        0.0,
        (2.0 * (xy - wz)) * sy,
        (1.0 - 2.0 * (xx + zz)) * sy,
        (2.0 * (yz + wx)) * sy,
        0.0,
        (2.0 * (xz + wy)) * sz,
        (2.0 * (yz - wx)) * sz,
        (1.0 - 2.0 * (xx + yy)) * sz,
        0.0,
        tx,
        ty,
        tz,
        1.0,
    )


def _zup_transform_matrices(m: Mat4) -> tuple[np.ndarray, np.ndarray]:
    """Return `(rot_t, trans)` mapping glTF Y-up `(x, y, z)` to Z-up `(x, -z, y)`."""
    rot_t = np.array(
        [
            [m[0], -m[2], m[1]],
            [m[4], -m[6], m[5]],
            [m[8], -m[10], m[9]],
        ],
        dtype=np.float32,
    )
    trans = np.array([m[12], -m[14], m[13]], dtype=np.float32)
    return rot_t, trans


def _read_accessor_np(
    gltf: dict[str, typing.Any], bin_data: bytes, acc_idx: int
) -> np.ndarray | None:
    accessors = gltf.get("accessors") or []
    views = gltf.get("bufferViews") or []
    if not (0 <= acc_idx < len(accessors)):
        return None
    acc = accessors[acc_idx]
    bv_idx = acc.get("bufferView")
    if bv_idx is None or not (0 <= bv_idx < len(views)):
        return None
    bv = views[bv_idx]
    comp = _NP_DTYPES.get(int(acc.get("componentType", 0)))
    elem_count = _TYPE_COUNTS.get(str(acc.get("type", "")))
    if comp is None or elem_count is None:
        return None
    dt, comp_size = comp
    count = int(acc.get("count", 0))
    if count <= 0:
        return np.empty((0, elem_count) if elem_count > 1 else (0,), dtype=dt)
    offset = int(bv.get("byteOffset", 0)) + int(acc.get("byteOffset", 0))
    elem_bytes = comp_size * elem_count
    stride = int(bv.get("byteStride") or elem_bytes)
    total_span = (count - 1) * stride + elem_bytes
    if offset < 0 or offset + total_span > len(bin_data):
        return None

    if stride == elem_bytes:
        arr = np.frombuffer(bin_data, dtype=dt, count=count * elem_count, offset=offset)
        return arr.reshape(count, elem_count) if elem_count > 1 else arr

    raw = np.frombuffer(bin_data, dtype=np.uint8, count=total_span, offset=offset)
    rows = np.lib.stride_tricks.as_strided(
        raw, shape=(count, elem_bytes), strides=(stride, 1)
    )
    arr = np.ascontiguousarray(rows).view(dt)
    return arr.reshape(count, elem_count) if elem_count > 1 else arr.reshape(count)


def _material_color(
    gltf: dict[str, typing.Any], mat_idx: int | None
) -> tuple[float, float, float]:
    mats = gltf.get("materials") or []
    if mat_idx is not None and 0 <= mat_idx < len(mats):
        pbr = mats[mat_idx].get("pbrMetallicRoughness") or {}
        bcf = pbr.get("baseColorFactor")
        if isinstance(bcf, list) and len(bcf) >= 3:
            return (
                max(0.0, min(1.0, float(bcf[0]))),
                max(0.0, min(1.0, float(bcf[1]))),
                max(0.0, min(1.0, float(bcf[2]))),
            )
    return (0.48, 0.48, 0.52)


def decode_glb(data: bytes) -> list[DecodedPrimitive]:
    """Decode binary glTF 2.0 bytes into Z-up meter triangle primitives."""
    if len(data) < 20 or data[:4] != _GLB_MAGIC:
        return []
    _magic, version, _total_len = struct.unpack_from("<4sII", data, 0)
    if version != 2:
        return []

    pos = 12
    gltf: dict[str, typing.Any] | None = None
    bin_data = b""
    while pos + 8 <= len(data):
        chunk_len, chunk_type = struct.unpack_from("<II", data, pos)
        pos += 8
        if pos + chunk_len > len(data):
            break
        payload = data[pos : pos + chunk_len]
        pos += chunk_len
        if chunk_type == _CHUNK_JSON and gltf is None:
            try:
                gltf = json.loads(payload.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError):
                return []
        elif chunk_type == _CHUNK_BIN:
            bin_data = payload

    if not isinstance(gltf, dict) or not bin_data:
        return []
    return _decode_gltf_json(gltf, bin_data)


def decode_gltf(
    data: bytes,
    external_loader: typing.Callable[[str], bytes | None] | None = None,
) -> list[DecodedPrimitive]:
    """Decode JSON glTF 2.0 (`.gltf`) bytes with base64 or external `.bin` buffer."""
    try:
        gltf = json.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return []
    if not isinstance(gltf, dict):
        return []

    buffers = gltf.get("buffers") or []
    if not buffers or not isinstance(buffers[0], dict):
        return []
    uri = str(buffers[0].get("uri") or "")
    bin_data: bytes | None = None
    if uri.startswith("data:"):
        comma = uri.find(",")
        if comma != -1:
            try:
                bin_data = base64.b64decode(uri[comma + 1 :])
            except ValueError:
                return []
    elif uri and external_loader is not None:
        bin_data = external_loader(uri)

    if not bin_data:
        return []
    return _decode_gltf_json(gltf, bin_data)


def _decode_gltf_json(
    gltf: dict[str, typing.Any], bin_data: bytes
) -> list[DecodedPrimitive]:
    """Decode parsed glTF 2.0 JSON + primary binary buffer into Z-up primitives."""
    meshes = gltf.get("meshes") or []
    nodes = gltf.get("nodes") or []
    if not meshes:
        return []

    # Collect (mesh_idx, world_mat) pairs by traversing scene roots
    instances: list[tuple[int, Mat4]] = []
    if nodes:
        scenes = gltf.get("scenes") or []
        scene_idx = int(gltf.get("scene", 0))
        if 0 <= scene_idx < len(scenes):
            roots = scenes[scene_idx].get("nodes") or []
        else:
            children_set = {int(c) for nd in nodes for c in (nd.get("children") or [])}
            roots = [i for i in range(len(nodes)) if i not in children_set]

        def _walk_node(nidx: int, parent_m: Mat4, depth: int) -> None:
            if depth > 16 or not (0 <= nidx < len(nodes)):
                return
            nd = nodes[nidx]
            cur_m = _mat4_mul(parent_m, _node_matrix(nd))
            if "mesh" in nd and nd["mesh"] is not None:
                instances.append((int(nd["mesh"]), cur_m))
            for child in nd.get("children") or []:
                _walk_node(int(child), cur_m, depth + 1)

        for r in roots:
            _walk_node(int(r), _MAT4_ID, 0)
    else:
        for midx in range(len(meshes)):
            instances.append((midx, _MAT4_ID))

    out: list[DecodedPrimitive] = []
    for midx, world_m in instances:
        if not (0 <= midx < len(meshes)):
            continue
        rot_t, trans = _zup_transform_matrices(world_m)
        for prim in meshes[midx].get("primitives") or []:
            # mode 4 == TRIANGLES (default when omitted)
            if int(prim.get("mode", 4)) != 4:
                continue
            attrs = prim.get("attributes") or {}
            pos_acc = attrs.get("POSITION")
            if pos_acc is None:
                continue
            raw_pos = _read_accessor_np(gltf, bin_data, int(pos_acc))
            if raw_pos is None or raw_pos.shape[0] == 0 or raw_pos.ndim != 2:
                continue

            verts_np = raw_pos[:, :3].astype(np.float32, copy=False) @ rot_t + trans
            n_verts = int(verts_np.shape[0])

            raw_nrm = (
                _read_accessor_np(gltf, bin_data, int(attrs["NORMAL"]))
                if "NORMAL" in attrs
                else None
            )
            if (
                raw_nrm is not None
                and raw_nrm.ndim == 2
                and raw_nrm.shape[0] == n_verts
            ):
                nrms_np = raw_nrm[:, :3].astype(np.float32, copy=False) @ rot_t
                mags = np.linalg.norm(nrms_np, axis=1)
                valid = mags > 1e-6
                nrms_np[valid] /= mags[valid, None]
                nrms_np[~valid] = (0.0, 0.0, 1.0)
            else:
                nrms_np = np.tile(
                    np.array([0.0, 0.0, 1.0], dtype=np.float32), (n_verts, 1)
                )

            if "indices" in prim and prim["indices"] is not None:
                raw_idx = _read_accessor_np(gltf, bin_data, int(prim["indices"]))
                if raw_idx is None or raw_idx.size == 0:
                    continue
                idx_np = raw_idx.reshape(-1).astype(np.int32, copy=False)
            else:
                idx_np = np.arange(n_verts, dtype=np.int32)

            tri_len = (int(idx_np.shape[0]) // 3) * 3
            if tri_len < 3:
                continue
            idx_np = idx_np[:tri_len]
            if int(idx_np.min()) < 0 or int(idx_np.max()) >= n_verts:
                continue

            color = _material_color(
                gltf,
                int(prim["material"]) if prim.get("material") is not None else None,
            )
            out.append(
                DecodedPrimitive(
                    color=color,
                    vertices_np=verts_np,
                    normals_np=nrms_np,
                    indices_np=idx_np,
                )
            )
    return out
