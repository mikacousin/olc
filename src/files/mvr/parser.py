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
"""MVR archive parser (fixtures, GDTF, layers, focus points, colors)."""

from __future__ import annotations

import hashlib
import math
import pathlib
import re
import tempfile
import typing
import xml.etree.ElementTree as ET
import zipfile
from dataclasses import dataclass

from olc.devices.builtin import create_dimmer_definition
from olc.devices.channel import Channel, ChannelType
from olc.devices.device import (
    FixtureType,
    LightingDevice,
    compute_focus_point_from_orientation,
)
from olc.devices.gdtf import GdtfImporter
from olc.files.mvr.glb import DecodedPrimitive, decode_glb
from olc.show.lightshow import LightingPipe, PlanLayer, PlotFixture, default_plan_layers

if typing.TYPE_CHECKING:
    from olc.devices.fixture import FixtureDefinition
    from olc.files.import_file import ImportFile
    from olc.show.lightshow import LightShow

_MATRIX_RE = re.compile(r"\{([^}]+)\}")

# 4x3 affine matrix stored as 4 tuples: (u_col, v_col, w_col, translation_mm)
Mat4x3 = tuple[
    tuple[float, float, float],
    tuple[float, float, float],
    tuple[float, float, float],
    tuple[float, float, float],
]

_IDENTITY: Mat4x3 = (
    (1.0, 0.0, 0.0),
    (0.0, 1.0, 0.0),
    (0.0, 0.0, 1.0),
    (0.0, 0.0, 0.0),
)


def parse_mvr_matrix(text: str | None) -> Mat4x3:
    """Parse an MVR `{ux,uy,uz}{vx,vy,vz}{wx,wy,wz}{tx,ty,tz}` matrix string."""
    if not text:
        return _IDENTITY
    groups = _MATRIX_RE.findall(text)
    if len(groups) != 4:
        return _IDENTITY
    cols: list[tuple[float, float, float]] = []
    for grp in groups:
        parts = [p.strip() for p in grp.split(",")]
        if len(parts) != 3:
            return _IDENTITY
        try:
            cols.append((float(parts[0]), float(parts[1]), float(parts[2])))
        except ValueError:
            return _IDENTITY
    return (cols[0], cols[1], cols[2], cols[3])


def mul_mvr_matrix(parent: Mat4x3, child: Mat4x3) -> Mat4x3:
    """Compose two MVR 4x3 affine matrices (`parent @ child`)."""
    pu, pv, pw, pt = parent
    cu, cv, cw, ct = child

    def _rot(vec: tuple[float, float, float]) -> tuple[float, float, float]:
        return (
            pu[0] * vec[0] + pv[0] * vec[1] + pw[0] * vec[2],
            pu[1] * vec[0] + pv[1] * vec[1] + pw[1] * vec[2],
            pu[2] * vec[0] + pv[2] * vec[1] + pw[2] * vec[2],
        )

    ru = _rot(cu)
    rv = _rot(cv)
    rw = _rot(cw)
    rt_rot = _rot(ct)
    rt = (rt_rot[0] + pt[0], rt_rot[1] + pt[1], rt_rot[2] + pt[2])
    return (ru, rv, rw, rt)


def matrix_to_pos_ori(
    mat: Mat4x3,
) -> tuple[tuple[float, float, float], tuple[float, float, float]]:
    """Convert MVR matrix (mm, Z-up) to `(position_m, orientation_deg)`."""
    u, v, w, t = mat
    pos = (t[0] / 1000.0, t[1] / 1000.0, t[2] / 1000.0)
    # Yaw around Z, pitch around Y, roll around X
    yaw = math.degrees(math.atan2(u[1], u[0]))
    pitch = math.degrees(math.asin(max(-1.0, min(1.0, -u[2]))))
    roll = math.degrees(math.atan2(v[2], w[2]))
    return pos, (yaw, pitch, roll)


def cie_xyy_to_hex(text: str | None) -> str:
    """Convert MVR CIE xyY color string to `#RRGGBB`, or `""` for neutral D65 white."""
    if not text:
        return ""
    parts = [p.strip() for p in text.split(",")]
    if len(parts) < 2:
        return ""
    try:
        x = float(parts[0])
        y = float(parts[1])
    except ValueError:
        return ""
    if y <= 1e-5 or not (0.0 < x < 1.0 and 0.0 < y < 1.0):
        return ""
    # Skip neutral D65 white (open beam / no gel)
    if abs(x - 0.3127) < 0.015 and abs(y - 0.3290) < 0.015:
        return ""
    # CIE xyY (normalized Y=1.0) -> XYZ -> linear sRGB
    cap_x = x / y
    cap_y = 1.0
    cap_z = max(0.0, (1.0 - x - y) / y)
    r_lin = 3.2406 * cap_x - 1.5372 * cap_y - 0.4986 * cap_z
    g_lin = -0.9689 * cap_x + 1.8758 * cap_y + 0.0415 * cap_z
    b_lin = 0.0557 * cap_x - 0.2040 * cap_y + 1.0570 * cap_z
    r_lin = max(0.0, r_lin)
    g_lin = max(0.0, g_lin)
    b_lin = max(0.0, b_lin)
    peak = max(r_lin, g_lin, b_lin, 1e-6)
    r_lin /= peak
    g_lin /= peak
    b_lin /= peak

    def _gamma(c: float) -> int:
        srgb = 12.92 * c if c <= 0.0031308 else 1.055 * (c ** (1.0 / 2.4)) - 0.055
        return max(0, min(255, round(srgb * 255.0)))

    return f"#{_gamma(r_lin):02x}{_gamma(g_lin):02x}{_gamma(b_lin):02x}"


def _slugify_layer(name: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "_", name.strip().lower()).strip("_")
    return slug or "mvr_layer"


def _resolve_file_path(file_obj: typing.Any) -> pathlib.Path:  # noqa: ANN401
    if isinstance(file_obj, pathlib.Path):
        return file_obj
    if isinstance(file_obj, str):
        return pathlib.Path(file_obj)
    get_path = getattr(file_obj, "get_path", None)
    if callable(get_path):
        resolved = get_path()
        if resolved:
            return pathlib.Path(str(resolved))
    return pathlib.Path(str(file_obj))


@dataclass
class _RawMvrFixture:
    name: str
    fixture_id: int
    gdtf_spec: str
    gdtf_mode: str
    universe: int
    address: int
    pos: tuple[float, float, float]
    ori: tuple[float, float, float]
    focus_uuid: str
    gel_color: str
    layer_id: str
    layer_name: str


def _parse_dmx_address(fx_el: ET.Element) -> tuple[int, int]:
    """Parse first MVR `<Address>` into 1-based `(universe, address)` or `(0, 0)`."""
    for addr_el in fx_el.findall(".//Address"):
        raw = (addr_el.text or "").strip()
        if not raw:
            continue
        if "." in raw:
            parts = raw.split(".", 1)
            try:
                u = int(parts[0])
                a = int(parts[1])
                if u > 0 and 1 <= a <= 512:
                    return (u, a)
            except ValueError:
                continue
        else:
            try:
                abs_addr = int(raw)
            except ValueError:
                continue
            if abs_addr > 0:
                u = (abs_addr - 1) // 512 + 1
                a = (abs_addr - 1) % 512 + 1
                return (u, a)
    return (0, 0)


def _extract_embedded_gdtfs(
    zf: zipfile.ZipFile,
) -> dict[str, FixtureDefinition]:
    """Extract embedded `.gdtf` files to a cache dir and load via `GdtfImporter`."""
    importer = GdtfImporter()
    loaded: dict[str, FixtureDefinition] = {}
    cache_root = pathlib.Path(tempfile.gettempdir()) / "olc_mvr_gdtf"
    cache_root.mkdir(parents=True, exist_ok=True)

    for entry in zf.namelist():
        if not entry.lower().endswith(".gdtf"):
            continue
        try:
            raw = zf.read(entry)
        except KeyError:
            continue
        digest = hashlib.sha1(raw).hexdigest()[:12]  # noqa: S324
        safe_name = pathlib.Path(entry).name
        target = cache_root / f"{digest}_{safe_name}"
        if not target.exists():
            target.write_bytes(raw)
        try:
            fdef = importer.load(target)
        except Exception:  # pylint: disable=broad-exception-caught
            continue
        fdef.gdtf_path = str(target)
        loaded[entry] = fdef
        loaded[safe_name] = fdef
        loaded[safe_name.lower()] = fdef
    return loaded


def _build_device_channels(
    fdef: FixtureDefinition,
    mode_name: str,
    universe: int,
    address: int,
) -> tuple[list[Channel], str]:
    """Instantiate DMX channels from `fdef` for `mode_name`."""
    modes = list(getattr(fdef, "dmx_modes", ()) or ())
    chosen = None
    if mode_name:
        for m in modes:
            if m.name.lower() == mode_name.lower():
                chosen = m
                break
    if chosen is None and modes:
        chosen = modes[0]
    if chosen is None or not chosen.channel_defs:
        return [Channel(ChannelType.INTENSITY, universe, address)], mode_name
    channels: list[Channel] = []
    for ch_def in chosen.channel_defs:
        addr = (address + ch_def.offset) if (universe > 0 and address > 0) else 0
        channels.append(
            Channel(
                channel_type=ch_def.channel_type,
                universe=universe if addr > 0 else 0,
                address=addr,
                default_value=ch_def.default_value,
                label=ch_def.label,
                ranges=list(ch_def.ranges),
                physical_min=ch_def.physical_min,
                physical_max=ch_def.physical_max,
                physical_unit=ch_def.physical_unit,
            )
        )
    return channels, chosen.name


@dataclass
class _RawMvrSceneObj:
    name: str
    layer_name: str
    mat: Mat4x3
    files: list[str]


@dataclass
class _RawMvrTruss:
    name: str
    layer_id: str
    mat: Mat4x3
    files: list[str]


_SKIP_SCENERY_LAYERS = frozenset(
    {
        "cotations",
        "cotation",
        "legende",
        "légende",
        "traits de construction",
        "traits_de_construction",
        "points focus",
        "points_focus",
    }
)


def _is_annotation_layer(name: str) -> bool:
    norm = re.sub(r"\s+", " ", name.strip().lower())
    return norm in _SKIP_SCENERY_LAYERS


def _apply_mvr_mat_to_point(
    mat: Mat4x3,
    pt: tuple[float, float, float],
    dx: float,
    dy: float,
) -> list[float]:
    u, v, w, t = mat
    x = u[0] * pt[0] + v[0] * pt[1] + w[0] * pt[2] + t[0] / 1000.0 + dx
    y = u[1] * pt[0] + v[1] * pt[1] + w[1] * pt[2] + t[1] / 1000.0 + dy
    z = u[2] * pt[0] + v[2] * pt[1] + w[2] * pt[2] + t[2] / 1000.0
    return [round(x, 4), round(y, 4), round(z, 4)]


def _apply_mvr_mat_to_normal(
    mat: Mat4x3, nrm: tuple[float, float, float]
) -> list[float]:
    u, v, w, _ = mat
    nx = u[0] * nrm[0] + v[0] * nrm[1] + w[0] * nrm[2]
    ny = u[1] * nrm[0] + v[1] * nrm[1] + w[1] * nrm[2]
    nz = u[2] * nrm[0] + v[2] * nrm[1] + w[2] * nrm[2]
    mag = math.sqrt(nx * nx + ny * ny + nz * nz)
    if mag > 1e-6:
        return [round(nx / mag, 4), round(ny / mag, 4), round(nz / mag, 4)]
    return [0.0, 0.0, 1.0]


def _extract_geo_files(el: ET.Element) -> list[str]:
    files: list[str] = []
    for g in el.findall(".//Geometry3D"):
        fn = (g.attrib.get("fileName") or "").strip()
        if fn:
            files.append(fn)
    return files


@dataclass
class _SceneryBucket:
    name: str
    color: list[float]
    vertices: list[list[float]]
    normals: list[list[float]]
    indices: list[int]

    def to_dict(self) -> dict[str, typing.Any]:
        return {
            "name": self.name,
            "color": self.color,
            "vertices": self.vertices,
            "normals": self.normals,
            "indices": self.indices,
        }


def _build_merged_scenery(
    zf: zipfile.ZipFile,
    scene_objs: list[_RawMvrSceneObj],
    dx: float,
    dy: float,
    max_triangles: int,
) -> tuple[list[dict[str, typing.Any]], int]:
    """Decode GLB SceneObjects and merge into `(layer, color)` buckets under budget."""
    if not scene_objs or max_triangles <= 0:
        return [], 0

    zip_lookup = {name.lower(): name for name in zf.namelist()}
    glb_cache: dict[str, list[DecodedPrimitive]] = {}
    buckets: dict[tuple[str, tuple[int, int, int]], _SceneryBucket] = {}
    total_tris = 0

    # Prioritize smaller/decor layers before huge hall shell layers
    layer_counts: dict[str, int] = {}
    for ob in scene_objs:
        layer_counts[ob.layer_name] = layer_counts.get(ob.layer_name, 0) + 1
    ordered = sorted(scene_objs, key=lambda o: layer_counts.get(o.layer_name, 0))

    for ob in ordered:
        if total_tris >= max_triangles:
            break
        if _is_annotation_layer(ob.layer_name):
            continue
        for fn in ob.files:
            if not fn.lower().endswith(".glb"):
                continue
            zip_key = zip_lookup.get(fn.lower()) or zip_lookup.get(
                pathlib.Path(fn).name.lower()
            )
            if zip_key is None:
                continue
            prims = glb_cache.get(zip_key)
            if prims is None:
                try:
                    prims = decode_glb(zf.read(zip_key))
                except Exception:  # pylint: disable=broad-exception-caught
                    prims = []
                glb_cache[zip_key] = prims
            for prim in prims:
                tri_cnt = len(prim.indices) // 3
                if tri_cnt == 0:
                    continue
                if total_tris + tri_cnt > max_triangles:
                    continue
                qcol = (
                    round(prim.color[0] * 10),
                    round(prim.color[1] * 10),
                    round(prim.color[2] * 10),
                )
                bkey = (ob.layer_name, qcol)
                bucket = buckets.get(bkey)
                if bucket is None:
                    bucket = _SceneryBucket(
                        name=ob.layer_name,
                        color=[
                            round(prim.color[0], 3),
                            round(prim.color[1], 3),
                            round(prim.color[2], 3),
                        ],
                        vertices=[],
                        normals=[],
                        indices=[],
                    )
                    buckets[bkey] = bucket
                base_idx = len(bucket.vertices)
                bucket.vertices.extend(
                    _apply_mvr_mat_to_point(ob.mat, v, dx, dy) for v in prim.vertices
                )
                bucket.normals.extend(
                    _apply_mvr_mat_to_normal(ob.mat, n) for n in prim.normals
                )
                bucket.indices.extend(base_idx + idx for idx in prim.indices)
                total_tris += tri_cnt

    return [b.to_dict() for b in buckets.values()], total_tris


def _build_truss_pipes(
    zf: zipfile.ZipFile,
    trusses: list[_RawMvrTruss],
    dx: float,
    dy: float,
) -> list[dict[str, typing.Any]]:
    """Convert MVR `<Truss>` / `<Support>` elements into `LightingPipe` dicts."""
    zip_lookup = {name.lower(): name for name in zf.namelist()}
    out: list[dict[str, typing.Any]] = []
    for idx, tr in enumerate(trusses, start=1):
        pos, _ = matrix_to_pos_ori(tr.mat)
        cx = pos[0] + dx
        cy = pos[1] + dy
        cz = max(0.0, pos[2])
        min_x = float("inf")
        max_x = float("-inf")
        for fn in tr.files:
            if not fn.lower().endswith(".glb"):
                continue
            zip_key = zip_lookup.get(fn.lower()) or zip_lookup.get(
                pathlib.Path(fn).name.lower()
            )
            if zip_key is None:
                continue
            for prim in decode_glb(zf.read(zip_key)):
                for v in prim.vertices:
                    wp = _apply_mvr_mat_to_point(tr.mat, v, dx, dy)
                    min_x = min(min_x, wp[0])
                    max_x = max(max_x, wp[0])
        if not math.isfinite(min_x) or (max_x - min_x) < 0.3:
            min_x, max_x = cx - 4.0, cx + 4.0
        pipe = LightingPipe(
            name=tr.name or f"Truss {idx}",
            x_min=round(min_x, 3),
            x_max=round(max_x, 3),
            y=round(cy, 3),
            z=round(cz, 3),
            layer=tr.layer_id if tr.layer_id != "rigging" else "",
        )
        out.append(pipe.to_dict())
    return out


def parse_mvr_archive(
    path: pathlib.Path,
    recenter_xy: bool = True,
    include_scenery: bool = True,
    max_scenery_triangles: int = 45_000,
) -> dict[str, typing.Any]:
    """Parse an `.mvr` archive into OLC `ParsedData`-compatible dictionaries."""
    with zipfile.ZipFile(path, "r") as zf:
        xml_name = next(
            (n for n in zf.namelist() if n.lower() == "generalscenedescription.xml"),
            None,
        )
        if xml_name is None:
            raise ValueError(
                f"Archive {path} does not contain GeneralSceneDescription.xml"
            )
        root = ET.fromstring(zf.read(xml_name))
        gdtf_map = _extract_embedded_gdtfs(zf)

        focus_points: dict[str, tuple[float, float, float]] = {}
        raw_fixtures: list[_RawMvrFixture] = []
        raw_scene_objs: list[_RawMvrSceneObj] = []
        raw_trusses: list[_RawMvrTruss] = []
        used_layers: dict[str, str] = {}

        def _walk(
            el: ET.Element,
            parent_mat: Mat4x3,
            layer_id: str,
            layer_name: str,
        ) -> None:
            tag = el.tag.split("}")[-1]
            local_mat = parse_mvr_matrix(el.findtext("Matrix"))
            world_mat = mul_mvr_matrix(parent_mat, local_mat)

            if tag == "Layer":
                lname = (el.attrib.get("name") or "MVR").strip()
                lid = _slugify_layer(lname)
                child_list = el.find("ChildList")
                if child_list is not None:
                    for child in child_list:
                        _walk(child, world_mat, lid, lname)
                return

            if tag == "FocusPoint":
                uid = (el.attrib.get("uuid") or "").strip().lower()
                pos, _ = matrix_to_pos_ori(world_mat)
                if uid:
                    focus_points[uid] = pos
                return

            if tag == "SceneObject":
                files = _extract_geo_files(el)
                if files:
                    raw_scene_objs.append(
                        _RawMvrSceneObj(
                            name=(el.attrib.get("name") or layer_name).strip(),
                            layer_name=layer_name,
                            mat=world_mat,
                            files=files,
                        )
                    )
                child_list = el.find("ChildList")
                if child_list is not None:
                    for child in child_list:
                        _walk(child, world_mat, layer_id, layer_name)
                return

            if tag in ("Truss", "Support"):
                raw_trusses.append(
                    _RawMvrTruss(
                        name=(el.attrib.get("name") or tag).strip(),
                        layer_id=layer_id,
                        mat=world_mat,
                        files=_extract_geo_files(el),
                    )
                )
                child_list = el.find("ChildList")
                if child_list is not None:
                    for child in child_list:
                        _walk(child, world_mat, layer_id, layer_name)
                return

            if tag == "Fixture":
                name = (el.attrib.get("name") or "Fixture").strip()
                fid_raw = (el.findtext("FixtureID") or "").strip()
                try:
                    fid = int(fid_raw)
                except ValueError:
                    fid = 0
                spec = (el.findtext("GDTFSpec") or "").strip()
                mode = (el.findtext("GDTFMode") or "").strip()
                focus_uid = (el.findtext("Focus") or "").strip().lower()
                gel_hex = cie_xyy_to_hex(el.findtext("Color"))
                universe, address = _parse_dmx_address(el)
                pos, ori = matrix_to_pos_ori(world_mat)
                used_layers[layer_id] = layer_name
                raw_fixtures.append(
                    _RawMvrFixture(
                        name=name,
                        fixture_id=fid,
                        gdtf_spec=spec,
                        gdtf_mode=mode,
                        universe=universe,
                        address=address,
                        pos=pos,
                        ori=ori,
                        focus_uuid=focus_uid,
                        gel_color=gel_hex,
                        layer_id=layer_id,
                        layer_name=layer_name,
                    )
                )
                return

            child_list = el.find("ChildList")
            if child_list is not None:
                for child in child_list:
                    _walk(child, world_mat, layer_id, layer_name)

        layers_el = root.find(".//Layers")
        if layers_el is not None:
            for layer_el in layers_el.findall("Layer"):
                _walk(layer_el, _IDENTITY, "lighting", "Lighting")

        # Optional XY recentering when the MVR origin is far from (0, 0)
        dx, dy = 0.0, 0.0
        if recenter_xy and raw_fixtures:
            cx = sum(f.pos[0] for f in raw_fixtures) / len(raw_fixtures)
            cy = sum(f.pos[1] for f in raw_fixtures) / len(raw_fixtures)
            if math.hypot(cx, cy) > 5.0:
                dx, dy = -cx, -cy

        scenery_meshes: list[dict[str, typing.Any]] = []
        scenery_tris = 0
        if include_scenery and raw_scene_objs:
            scenery_meshes, scenery_tris = _build_merged_scenery(
                zf, raw_scene_objs, dx, dy, max_scenery_triangles
            )
        lighting_pipes_list = _build_truss_pipes(zf, raw_trusses, dx, dy)

    # Build PlanLayers (built-ins + one layer per MVR fixture layer)
    layers_out: list[PlanLayer] = default_plan_layers()
    existing_ids = {layer.id for layer in layers_out}
    next_order = 42
    for lid, lname in used_layers.items():
        if lid not in existing_ids:
            layers_out.append(
                PlanLayer(
                    id=lid,
                    name=lname,
                    visibility="visible",
                    locked=False,
                    printable=True,
                    opacity=1.0,
                    default_z=None,
                    order=next_order,
                    builtin=False,
                )
            )
            existing_ids.add(lid)
            next_order += 2

    # Deduplicate FixtureDefinitions
    unique_fdefs: dict[tuple[str, str], FixtureDefinition] = {}
    for fdef in gdtf_map.values():
        unique_fdefs[(fdef.manufacturer, fdef.model)] = fdef

    fallback_dimmer = create_dimmer_definition()
    devices_dict: dict[int, dict[str, typing.Any]] = {}
    plot_fixtures_list: list[dict[str, typing.Any]] = []
    seen_ids: set[int] = set()

    for rf in raw_fixtures:
        pos = (rf.pos[0] + dx, rf.pos[1] + dy, max(0.0, rf.pos[2]))
        if rf.focus_uuid and rf.focus_uuid in focus_points:
            fp_raw = focus_points[rf.focus_uuid]
            focus_pt = (fp_raw[0] + dx, fp_raw[1] + dy, fp_raw[2])
        else:
            focus_pt = compute_focus_point_from_orientation(pos, rf.ori)

        fdef = (
            gdtf_map.get(rf.gdtf_spec)
            or gdtf_map.get(pathlib.Path(rf.gdtf_spec).name)
            or gdtf_map.get(pathlib.Path(rf.gdtf_spec).name.lower())
            or fallback_dimmer
        )
        mfr = fdef.manufacturer or "Generic"
        model = fdef.model or rf.name
        ftype = getattr(fdef, "fixture_type", FixtureType.DIMMER)
        beam_angle = float(getattr(fdef, "default_beam_angle", 25.0))
        beam_min = getattr(fdef, "beam_angle_min", None)
        beam_max = getattr(fdef, "beam_angle_max", None)
        beam_ratio = float(getattr(fdef, "default_beam_ratio", 1.0))
        flux = getattr(fdef, "luminous_flux", None)
        gdtf_id = str(getattr(fdef, "gdtf_id", "") or "")

        if rf.fixture_id > 0 and rf.fixture_id not in seen_ids:
            seen_ids.add(rf.fixture_id)
            channels, mode_name = _build_device_channels(
                fdef, rf.gdtf_mode, rf.universe, rf.address
            )
            dev = LightingDevice(
                fixture_id=rf.fixture_id,
                label=rf.name,
                fixture_type=ftype,
                channels=channels,
                manufacturer=mfr,
                model=model,
                mode_name=mode_name,
                gdtf_id=gdtf_id,
                position=pos,
                focus_point=focus_pt,
                orientation=rf.ori,
                beam_angle=beam_angle,
                beam_angle_min=beam_min,
                beam_angle_max=beam_max,
                luminous_flux=flux,
                beam_ratio=beam_ratio,
                gel_color=rf.gel_color,
                layer=rf.layer_id,
            )
            devices_dict[rf.fixture_id] = dev.to_dict()
        else:
            lbl = f"#{rf.fixture_id} {rf.name}" if rf.fixture_id > 0 else rf.name
            pf = PlotFixture(
                label=lbl,
                manufacturer=mfr,
                model=model,
                mode=rf.gdtf_mode,
                gdtf=gdtf_id,
                fixture_type=ftype.value if hasattr(ftype, "value") else str(ftype),
                position=pos,
                focus_point=focus_pt,
                orientation=rf.ori,
                beam_angle=beam_angle,
                beam_angle_min=beam_min,
                beam_angle_max=beam_max,
                beam_ratio=beam_ratio,
                gel_color=rf.gel_color,
                layer=rf.layer_id,
            )
            plot_fixtures_list.append(pf.to_dict())

    return {
        "fixture_definitions": [fd.to_dict() for fd in unique_fdefs.values()],
        "plan_layers": [layer.to_dict() for layer in layers_out],
        "devices": devices_dict,
        "plot_fixtures": plot_fixtures_list,
        "lighting_pipes": lighting_pipes_list,
        "scenery": scenery_meshes,
        "summary": {
            "total_fixtures": len(raw_fixtures),
            "patched_devices": len(devices_dict),
            "plot_fixtures": len(plot_fixtures_list),
            "gdtf_count": len(unique_fdefs),
            "layer_count": len(used_layers),
            "lighting_pipes": len(lighting_pipes_list),
            "scenery_meshes": len(scenery_meshes),
            "scenery_triangles": scenery_tris,
        },
    }


def import_mvr_into_lightshow(
    lightshow: LightShow,
    path: str | pathlib.Path,
    recenter_xy: bool = True,
    include_scenery: bool = True,
    max_scenery_triangles: int = 45_000,
) -> dict[str, int]:
    """Import an `.mvr` archive directly into `lightshow` and return counts."""
    from olc.files.parsed_data import ParsedData  # pylint: disable=import-outside-toplevel

    parsed_dict = parse_mvr_archive(
        pathlib.Path(path),
        recenter_xy=recenter_xy,
        include_scenery=include_scenery,
        max_scenery_triangles=max_scenery_triangles,
    )
    pd = ParsedData(lightshow)
    pd.data["fixture_definitions"] = parsed_dict["fixture_definitions"]
    pd.data["plan_layers"] = parsed_dict["plan_layers"]
    pd.data["devices"] = parsed_dict["devices"]
    pd.data["plot_fixtures"] = parsed_dict["plot_fixtures"]
    pd.data["lighting_pipes"] = parsed_dict["lighting_pipes"]
    pd.data["scenery"] = parsed_dict["scenery"]
    pd.import_plan_layers()
    pd.import_lighting_pipes()
    pd.import_scenery()
    pd.import_plot_fixtures()
    pd.import_patch()
    return dict(parsed_dict["summary"])


class MvrParser:
    """ImportFile-compatible parser for `.mvr` archives."""

    def __init__(
        self,
        imported: ImportFile,
        importation: bool = False,
    ) -> None:
        self.imported = imported
        self.importation = importation

    def read(self) -> None:
        """Read and parse the `.mvr` file."""
        self.read_sync(auto_import=True)

    def read_sync(self, auto_import: bool = True) -> None:
        """Read and parse the `.mvr` archive synchronously."""
        path = _resolve_file_path(self.imported.file)
        parsed = parse_mvr_archive(path, recenter_xy=True, include_scenery=True)
        data = self.imported.data.data
        data["fixture_definitions"] = parsed["fixture_definitions"]
        data["plan_layers"] = parsed["plan_layers"]
        data["devices"] = parsed["devices"]
        data["plot_fixtures"] = parsed["plot_fixtures"]
        data["lighting_pipes"] = parsed["lighting_pipes"]
        data["scenery"] = parsed["scenery"]
        if auto_import:
            self.imported.do_import()
