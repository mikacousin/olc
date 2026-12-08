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
"""Minimal pure-Python 3D Studio (`.3ds`) mesh decoder for MVR scenery & trusses."""

from __future__ import annotations

import math
import struct

from olc.files.mvr.glb import DecodedPrimitive

_CHUNK_MAIN = 0x4D4D
_CHUNK_EDITOR = 0x3D3D
_CHUNK_MATERIAL = 0xAFFF
_CHUNK_MAT_NAME = 0xA000
_CHUNK_MAT_DIFFUSE = 0xA020
_CHUNK_RGB_F = 0x0010
_CHUNK_RGB_24 = 0x0011
_CHUNK_RGB_24_LIN = 0x0012
_CHUNK_RGB_F_LIN = 0x0013
_CHUNK_OBJECT = 0x4000
_CHUNK_TRIMESH = 0x4100
_CHUNK_VERTICES = 0x4110
_CHUNK_FACES = 0x4120
_CHUNK_MAT_GROUP = 0x4130

_DEFAULT_COLOR = (0.48, 0.48, 0.52)


def _read_cstr(data: bytes, pos: int, end: int) -> tuple[str, int]:
    nul = data.find(b"\x00", pos, end)
    if nul == -1:
        return data[pos:end].decode("latin-1", errors="ignore"), end
    return data[pos:nul].decode("latin-1", errors="ignore"), nul + 1


def _parse_color_chunk(
    data: bytes, start: int, end: int
) -> tuple[float, float, float] | None:
    pos = start
    while pos + 6 <= end:
        cid, clen = struct.unpack_from("<HI", data, pos)
        if clen < 6 or pos + clen > end:
            break
        body = pos + 6
        if cid in (_CHUNK_RGB_24, _CHUNK_RGB_24_LIN) and body + 3 <= pos + clen:
            r, g, b = struct.unpack_from("<BBB", data, body)
            return (r / 255.0, g / 255.0, b / 255.0)
        if cid in (_CHUNK_RGB_F, _CHUNK_RGB_F_LIN) and body + 12 <= pos + clen:
            r, g, b = struct.unpack_from("<fff", data, body)
            return (
                max(0.0, min(1.0, r)),
                max(0.0, min(1.0, g)),
                max(0.0, min(1.0, b)),
            )
        pos += clen
    return None


def _compute_smooth_normals(
    verts: list[tuple[float, float, float]],
    indices: list[int],
) -> list[tuple[float, float, float]]:
    acc = [[0.0, 0.0, 0.0] for _ in verts]
    for i in range(0, len(indices) - 2, 3):
        i0, i1, i2 = indices[i], indices[i + 1], indices[i + 2]
        v0, v1, v2 = verts[i0], verts[i1], verts[i2]
        e1x, e1y, e1z = v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]
        e2x, e2y, e2z = v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]
        nx = e1y * e2z - e1z * e2y
        ny = e1z * e2x - e1x * e2z
        nz = e1x * e2y - e1y * e2x
        for idx in (i0, i1, i2):
            acc[idx][0] += nx
            acc[idx][1] += ny
            acc[idx][2] += nz
    out: list[tuple[float, float, float]] = []
    for nx, ny, nz in acc:
        mag = math.sqrt(nx * nx + ny * ny + nz * nz)
        if mag > 1e-8:
            out.append((nx / mag, ny / mag, nz / mag))
        else:
            out.append((0.0, 0.0, 1.0))
    return out


def decode_3ds(data: bytes) -> list[DecodedPrimitive]:
    """Decode a `.3ds` binary mesh into Z-up meter `DecodedPrimitive` objects.

    Per MVR/GDTF convention, `.3ds` vertices are stored in millimeters (Z-up)
    and scaled to meters (`/ 1000.0`) to match `decode_glb`.
    """
    if len(data) < 6:
        return []
    root_id, root_len = struct.unpack_from("<HI", data, 0)
    if root_id != _CHUNK_MAIN:
        return []
    root_end = min(len(data), root_len)

    materials: dict[str, tuple[float, float, float]] = {}
    raw_meshes: list[tuple[list[tuple[float, float, float]], list[int], str]] = []

    def _parse_material(start: int, end: int) -> None:
        pos = start
        name = ""
        color: tuple[float, float, float] | None = None
        while pos + 6 <= end:
            cid, clen = struct.unpack_from("<HI", data, pos)
            if clen < 6 or pos + clen > end:
                break
            body = pos + 6
            cend = pos + clen
            if cid == _CHUNK_MAT_NAME:
                name, _ = _read_cstr(data, body, cend)
            elif cid == _CHUNK_MAT_DIFFUSE:
                color = _parse_color_chunk(data, body, cend)
            pos = cend
        if name and color is not None:
            materials[name] = color

    def _parse_trimesh(start: int, end: int) -> None:
        pos = start
        verts: list[tuple[float, float, float]] = []
        indices: list[int] = []
        mat_name = ""
        while pos + 6 <= end:
            cid, clen = struct.unpack_from("<HI", data, pos)
            if clen < 6 or pos + clen > end:
                break
            body = pos + 6
            cend = pos + clen
            if cid == _CHUNK_VERTICES and body + 2 <= cend:
                count = struct.unpack_from("<H", data, body)[0]
                vpos = body + 2
                for _ in range(count):
                    if vpos + 12 > cend:
                        break
                    x, y, z = struct.unpack_from("<fff", data, vpos)
                    vpos += 12
                    if math.isfinite(x) and math.isfinite(y) and math.isfinite(z):
                        verts.append((x / 1000.0, y / 1000.0, z / 1000.0))
                    else:
                        verts.append((0.0, 0.0, 0.0))
            elif cid == _CHUNK_FACES and body + 2 <= cend:
                count = struct.unpack_from("<H", data, body)[0]
                fpos = body + 2
                for _ in range(count):
                    if fpos + 8 > cend:
                        break
                    i0, i1, i2, _flags = struct.unpack_from("<HHHH", data, fpos)
                    fpos += 8
                    indices.extend((i0, i1, i2))
                # Parse face sub-chunks (e.g. material group)
                sub = fpos
                while sub + 6 <= cend:
                    scid, sclen = struct.unpack_from("<HI", data, sub)
                    if sclen < 6 or sub + sclen > cend:
                        break
                    if scid == _CHUNK_MAT_GROUP and not mat_name:
                        mat_name, _ = _read_cstr(data, sub + 6, sub + sclen)
                    sub += sclen
            pos = cend
        if verts and len(indices) >= 3:
            vlen = len(verts)
            valid: list[int] = []
            for i in range(0, len(indices) - 2, 3):
                a, b, c = indices[i], indices[i + 1], indices[i + 2]
                if a < vlen and b < vlen and c < vlen:
                    valid.extend((a, b, c))
            if valid:
                raw_meshes.append((verts, valid, mat_name))

    def _parse_object(start: int, end: int) -> None:
        _, pos = _read_cstr(data, start, end)
        while pos + 6 <= end:
            cid, clen = struct.unpack_from("<HI", data, pos)
            if clen < 6 or pos + clen > end:
                break
            if cid == _CHUNK_TRIMESH:
                _parse_trimesh(pos + 6, pos + clen)
            pos += clen

    pos = 6
    while pos + 6 <= root_end:
        cid, clen = struct.unpack_from("<HI", data, pos)
        if clen < 6 or pos + clen > root_end:
            break
        if cid == _CHUNK_EDITOR:
            epos = pos + 6
            eend = pos + clen
            while epos + 6 <= eend:
                ecid, eclen = struct.unpack_from("<HI", data, epos)
                if eclen < 6 or epos + eclen > eend:
                    break
                if ecid == _CHUNK_MATERIAL:
                    _parse_material(epos + 6, epos + eclen)
                elif ecid == _CHUNK_OBJECT:
                    _parse_object(epos + 6, epos + eclen)
                epos += eclen
        pos += clen

    out: list[DecodedPrimitive] = []
    for verts, indices, mat_name in raw_meshes:
        color = materials.get(mat_name, _DEFAULT_COLOR)
        normals = _compute_smooth_normals(verts, indices)
        out.append(
            DecodedPrimitive(
                color=color,
                vertices=verts,
                normals=normals,
                indices=indices,
            )
        )
    return out
