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
import math
import struct
import typing
from dataclasses import dataclass

_GLB_MAGIC = b"glTF"
_CHUNK_JSON = 0x4E4F534A
_CHUNK_BIN = 0x004E4942

_COMP_TYPES: dict[int, tuple[str, int]] = {
    5120: ("b", 1),  # BYTE
    5121: ("B", 1),  # UNSIGNED_BYTE
    5122: ("h", 2),  # SHORT
    5123: ("H", 2),  # UNSIGNED_SHORT
    5125: ("I", 4),  # UNSIGNED_INT
    5126: ("f", 4),  # FLOAT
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


@dataclass
class DecodedPrimitive:
    """One decoded triangle primitive in Z-up meters."""

    color: tuple[float, float, float]
    vertices: list[tuple[float, float, float]]
    normals: list[tuple[float, float, float]]
    indices: list[int]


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


def _transform_point_yup_to_zup(
    m: Mat4, x: float, y: float, z: float
) -> tuple[float, float, float]:
    gx = m[0] * x + m[4] * y + m[8] * z + m[12]
    gy = m[1] * x + m[5] * y + m[9] * z + m[13]
    gz = m[2] * x + m[6] * y + m[10] * z + m[14]
    # glTF Y-up -> MVR/OLC Z-up: (x, -z, y)
    return (gx, -gz, gy)


def _transform_normal_yup_to_zup(
    m: Mat4, nx: float, ny: float, nz: float
) -> tuple[float, float, float]:
    gx = m[0] * nx + m[4] * ny + m[8] * nz
    gy = m[1] * nx + m[5] * ny + m[9] * nz
    gz = m[2] * nx + m[6] * ny + m[10] * nz
    # glTF Y-up -> MVR/OLC Z-up
    ox, oy, oz = gx, -gz, gy
    mag = math.sqrt(ox * ox + oy * oy + oz * oz)
    if mag > 1e-6:
        return (ox / mag, oy / mag, oz / mag)
    return (0.0, 0.0, 1.0)


def _read_accessor(
    gltf: dict[str, typing.Any], bin_data: bytes, acc_idx: int
) -> list[tuple[float, ...]] | None:
    accessors = gltf.get("accessors") or []
    views = gltf.get("bufferViews") or []
    if not (0 <= acc_idx < len(accessors)):
        return None
    acc = accessors[acc_idx]
    bv_idx = acc.get("bufferView")
    if bv_idx is None or not (0 <= bv_idx < len(views)):
        return None
    bv = views[bv_idx]
    comp = _COMP_TYPES.get(int(acc.get("componentType", 0)))
    elem_count = _TYPE_COUNTS.get(str(acc.get("type", "")))
    if comp is None or elem_count is None:
        return None
    fmt_char, comp_size = comp
    count = int(acc.get("count", 0))
    if count <= 0:
        return []
    offset = int(bv.get("byteOffset", 0)) + int(acc.get("byteOffset", 0))
    elem_bytes = comp_size * elem_count
    stride = int(bv.get("byteStride") or elem_bytes)
    if offset + (count - 1) * stride + elem_bytes > len(bin_data):
        return None

    packer = struct.Struct(f"<{elem_count}{fmt_char}")
    if stride == elem_bytes:
        chunk = bin_data[offset : offset + count * elem_bytes]
        return [tuple(float(v) for v in row) for row in packer.iter_unpack(chunk)]
    out: list[tuple[float, ...]] = []
    pos = offset
    for _ in range(count):
        out.append(tuple(float(v) for v in packer.unpack_from(bin_data, pos)))
        pos += stride
    return out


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
        for prim in meshes[midx].get("primitives") or []:
            # mode 4 == TRIANGLES (default when omitted)
            if int(prim.get("mode", 4)) != 4:
                continue
            attrs = prim.get("attributes") or {}
            pos_acc = attrs.get("POSITION")
            if pos_acc is None:
                continue
            raw_pos = _read_accessor(gltf, bin_data, int(pos_acc))
            if not raw_pos:
                continue

            raw_nrm = (
                _read_accessor(gltf, bin_data, int(attrs["NORMAL"]))
                if "NORMAL" in attrs
                else None
            )
            verts = [
                _transform_point_yup_to_zup(world_m, p[0], p[1], p[2]) for p in raw_pos
            ]
            if raw_nrm and len(raw_nrm) == len(verts):
                nrms = [
                    _transform_normal_yup_to_zup(world_m, n[0], n[1], n[2])
                    for n in raw_nrm
                ]
            else:
                nrms = [(0.0, 0.0, 1.0)] * len(verts)

            if "indices" in prim and prim["indices"] is not None:
                raw_idx = _read_accessor(gltf, bin_data, int(prim["indices"]))
                if not raw_idx:
                    continue
                indices = [int(row[0]) for row in raw_idx]
            else:
                indices = list(range(len(verts)))

            tri_len = (len(indices) // 3) * 3
            if tri_len < 3:
                continue
            indices = indices[:tri_len]
            if any(idx < 0 or idx >= len(verts) for idx in indices):
                continue

            color = _material_color(
                gltf,
                int(prim["material"]) if prim.get("material") is not None else None,
            )
            out.append(
                DecodedPrimitive(
                    color=color,
                    vertices=verts,
                    normals=nrms,
                    indices=indices,
                )
            )
    return out
