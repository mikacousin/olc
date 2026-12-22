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
from dataclasses import dataclass, field

import numpy as np

from olc.devices.builtin import create_dimmer_definition
from olc.devices.channel import Channel, ChannelType
from olc.devices.color_pick.gels import resolve_gel_hex
from olc.devices.device import (
    FixtureType,
    LightingDevice,
    compute_focus_point_from_orientation,
)
from olc.devices.gdtf import (
    GdtfImporter,
    detect_synthetic_vw_gdtf,
    normalize_synthetic_vw_gdtf,
)
from olc.files.mvr.glb import DecodedPrimitive, decode_glb, decode_gltf
from olc.files.mvr.mesh3ds import decode_3ds
from olc.show.lightshow import (
    Drapery,
    FocusPoint,
    LightingPipe,
    PlanLayer,
    PlotFixture,
    default_plan_layers,
)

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
    uuid: str
    multipatch_uuid: str
    name: str
    fixture_id: int
    gdtf_spec: str
    gdtf_mode: str
    universe: int
    address: int
    addresses: dict[int, tuple[int, int]]
    pos: tuple[float, float, float]
    ori: tuple[float, float, float]
    world_mat: Mat4x3
    focus_uuid: str
    align_dir: tuple[float, float, float] | None
    gel_name: str
    gel_color: str
    static_gobo: str
    position_name: str
    function: str
    unit_number: str
    layer_id: str
    layer_name: str
    custom: dict[str, float] = field(default_factory=dict)
    accessories: list[str] = field(default_factory=list)


_MVR_ACCESSORY_PATTERNS: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("barndoor", ("barndoor", "barn door", "volet")),
    ("top_hat", ("top hat", "tophat", "snoot")),
    ("half_hat", ("half hat", "halfhat")),
    ("eggcrate", ("eggcrate", "egg crate", "louver", "nid d'abeille")),
    ("gobo_holder", ("gobo holder", "porte-gobo", "porte gobo")),
    ("color_frame", ("color frame", "gel frame", "porte-filtre", "porte filtre")),
    ("iris", ("iris",)),
    ("safety_bond", ("safety bond", "safety cable", "elingue", "élingue")),
)


def _classify_mvr_accessory(name: str, gdtf_spec: str) -> str | None:
    """Classify an MVR ChildList fixture as a passive accessory key, if matched."""
    hay = f"{name} {gdtf_spec}".lower()
    for key, needles in _MVR_ACCESSORY_PATTERNS:
        if any(n in hay for n in needles):
            return key
    return None


_DIGITS_RE = re.compile(r"\d+")


def _parse_fixture_id(fx_el: ET.Element) -> int:
    """Parse MVR 1.6 `FixtureIDNumeric` first, falling back to `FixtureID` digits."""
    for tag in ("FixtureIDNumeric", "FixtureID"):
        raw = (fx_el.findtext(tag) or "").strip()
        if not raw:
            continue
        try:
            val = int(raw)
            if val > 0:
                return val
        except ValueError:
            match = _DIGITS_RE.search(raw)
            if match:
                val = int(match.group(0))
                if val > 0:
                    return val
    return 0


def _parse_alignment_dir(fx_el: ET.Element) -> tuple[float, float, float] | None:
    """Read first `<Alignments><Alignment direction='x,y,z'/>` vector if present."""
    align_el = fx_el.find(".//Alignments/Alignment")
    if align_el is None:
        return None
    raw = (align_el.attrib.get("direction") or "").strip()
    parts = [p.strip() for p in raw.split(",")]
    if len(parts) != 3:
        return None
    try:
        dx, dy, dz = float(parts[0]), float(parts[1]), float(parts[2])
    except ValueError:
        return None
    mag = math.sqrt(dx * dx + dy * dy + dz * dz)
    if mag < 1e-5:
        return None
    return (dx / mag, dy / mag, dz / mag)


def _focus_from_alignment(
    pos: tuple[float, float, float],
    world_mat: Mat4x3,
    local_dir: tuple[float, float, float],
) -> tuple[float, float, float]:
    """Transform local alignment direction by `world_mat` and intersect `z = 0`."""
    u, v, w, _ = world_mat
    wx = u[0] * local_dir[0] + v[0] * local_dir[1] + w[0] * local_dir[2]
    wy = u[1] * local_dir[0] + v[1] * local_dir[1] + w[1] * local_dir[2]
    wz = u[2] * local_dir[0] + v[2] * local_dir[1] + w[2] * local_dir[2]
    mag = math.sqrt(wx * wx + wy * wy + wz * wz)
    if mag < 1e-5:
        return (pos[0], pos[1], 0.0)
    wx, wy, wz = wx / mag, wy / mag, wz / mag
    if wz < -0.05 and pos[2] > 0.05:
        t = -pos[2] / wz
        t = min(t, 40.0)
        return (pos[0] + wx * t, pos[1] + wy * t, 0.0)
    return (pos[0] + wx * 5.0, pos[1] + wy * 5.0, max(0.0, pos[2] + wz * 5.0))


def _parse_dmx_addresses(fx_el: ET.Element) -> dict[int, tuple[int, int]]:
    """Parse MVR `<Address break='N'>` nodes into `{break_num: (universe, addr)}`."""
    result: dict[int, tuple[int, int]] = {}
    for addr_el in fx_el.findall(".//Address"):
        raw = (addr_el.text or "").strip()
        if not raw:
            continue
        try:
            brk = max(1, int((addr_el.attrib.get("break") or "1").strip()))
        except ValueError:
            brk = 1
        if brk in result:
            continue
        if "." in raw:
            parts = raw.split(".", 1)
            try:
                u = int(parts[0])
                a = int(parts[1])
                if u > 0 and 1 <= a <= 512:
                    result[brk] = (u, a)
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
                result[brk] = (u, a)
    return result


def _parse_dmx_address(fx_el: ET.Element) -> tuple[int, int]:
    """Parse primary MVR `<Address>` into 1-based `(universe, address)` or `(0, 0)`."""
    addrs = _parse_dmx_addresses(fx_el)
    if not addrs:
        return (0, 0)
    if 1 in addrs:
        return addrs[1]
    return addrs[min(addrs)]


def _parse_gel_name(fx_el: ET.Element) -> str:
    """Extract named gel/filter from `<Filter>` or `<UserData>` if present."""
    filt = (fx_el.findtext("Filter") or "").strip()
    if filt:
        return filt
    user_data = fx_el.find("UserData")
    if user_data is not None:
        for tag in ("Gel", "Color", "Filter"):
            val = (user_data.findtext(f".//{tag}") or "").strip()
            if val and "," not in val:
                return val
    return ""


def _parse_custom_commands(fx_el: ET.Element) -> dict[str, float]:
    """Parse `<CustomCommands>` into ``{attribute: value}``.

    Vectorworks stores per-fixture settings that have no dedicated MVR node
    (zoom, pan, tilt, shutter blades) as
    ``<CustomCommand>Geometry.Attribute.Function,f 12.5</CustomCommand>``.
    Entries are keyed by the GDTF attribute (second path segment), so
    ``Yoke_Pan.Pan.Pan 1,f 21.5`` gives ``{"Pan": 21.5}``. Only numeric
    (``f`` / ``i``) values are kept; malformed entries are ignored.
    """
    out: dict[str, float] = {}
    for cc in fx_el.findall("./CustomCommands/CustomCommand"):
        path, sep, raw = (cc.text or "").strip().partition(",")
        if not sep:
            continue
        segments = path.strip().split(".")
        if len(segments) < 2 or not segments[1].strip():
            continue
        kind, _, value = raw.strip().partition(" ")
        if kind.lower() not in ("f", "i"):
            continue
        try:
            number = float(value.strip())
        except ValueError:
            continue
        if math.isfinite(number):
            out[segments[1].strip()] = number
    return out


def _pan_tilt_local_dir(pan_deg: float, tilt_deg: float) -> tuple[float, float, float]:
    """Beam direction in the fixture frame for a Pan/Tilt pair (degrees).

    The beam starts along local ``-Z``, is tilted about local ``X`` (positive
    tilt moves it toward ``+Y``), then panned about local ``Z``. Checked
    against the Focus points of a Vectorworks export (residual < 1.2 deg).
    """
    pan = math.radians(pan_deg)
    tilt = math.radians(tilt_deg)
    return (
        -math.sin(tilt) * math.sin(pan),
        math.sin(tilt) * math.cos(pan),
        -math.cos(tilt),
    )


def _extract_wheels_slot(raw: str) -> str:
    """Extract slot/gel label from Vectorworks `Wheels.<wheel>.<slot>` strings."""
    body = raw[7:] if raw.lower().startswith("wheels.") else raw
    parts = [p.strip() for p in body.split(".") if p.strip()]
    if not parts:
        return ""
    slot = parts[-1]
    if slot.lower() in ("open", "clear", "none"):
        return ""
    return slot


def _resolve_mvr_gel_hex(gel_name: str, cie_hex: str) -> str:
    """Resolve display hex color from `gel_name` when `<Color>` is absent or neutral."""
    if cie_hex and cie_hex.upper() not in ("#FFFFFF", "#FEFEFE"):
        return cie_hex
    if not gel_name:
        return cie_hex
    resolved = resolve_gel_hex(gel_name)
    return resolved or cie_hex


def _parse_overwrites(fx_el: ET.Element) -> tuple[str, str]:
    """Parse MVR 1.6 `<Overwrites><Overwrite universal='...' target='...'/>`.

    Returns `(gobo_overwrite, gel_overwrite)`.
    """
    gobo_ow = ""
    gel_ow = ""
    for ow in fx_el.findall("./Overwrites/Overwrite"):
        universal = (ow.attrib.get("universal") or "").strip()
        raw_target = (ow.attrib.get("target") or "").strip()
        target = raw_target.lower()
        if not universal and not raw_target:
            continue
        low_u = universal.lower()
        if not gobo_ow and (
            "gobo" in target
            or low_u.endswith((".png", ".svg", ".jpg", ".jpeg", ".bmp"))
        ):
            gobo_ow = universal
        elif not gel_ow and any(k in target for k in ("filter", "gel", "color")):
            gel_ow = universal
        elif not gel_ow and target.startswith("wheels."):
            slot = _extract_wheels_slot(universal or raw_target)
            if slot:
                gel_ow = slot
    return gobo_ow, gel_ow


def _parse_protocols(
    fx_el: ET.Element, fixture_id: int
) -> tuple[list[dict[str, str]], bool]:
    """Parse MVR 1.6 `<Protocols>` and `<Addresses>/<Network>` declarations."""
    entries: list[dict[str, str]] = []
    has_rdm = False
    protocols_el = fx_el.find("Protocols")
    if protocols_el is not None:
        for child in protocols_el:
            tag = child.tag.split("}")[-1]
            if tag == "FTRDM":
                has_rdm = True
            elif tag == "Protocol":
                pname = (
                    child.attrib.get("name") or child.attrib.get("type") or ""
                ).strip()
                if pname:
                    entries.append(
                        {
                            "fixture_id": str(fixture_id),
                            "protocol": pname,
                            "type": (child.attrib.get("type") or "").strip(),
                            "version": (child.attrib.get("version") or "").strip(),
                            "geometry": (child.attrib.get("geometry") or "").strip(),
                            "ipv4": "",
                        }
                    )
    for net_el in fx_el.findall(".//Addresses/Network"):
        pname = (
            net_el.attrib.get("dmxprotocol") or net_el.attrib.get("protocol") or ""
        ).strip()
        ipv4 = (net_el.attrib.get("ipv4") or "").strip()
        if pname or ipv4:
            entries.append(
                {
                    "fixture_id": str(fixture_id),
                    "protocol": pname or "Network",
                    "type": "Network",
                    "version": "",
                    "geometry": (net_el.attrib.get("geometry") or "").strip(),
                    "ipv4": ipv4,
                }
            )
    return entries, has_rdm


def _extract_embedded_gdtfs(
    zf: zipfile.ZipFile,
    normalize_vw_synthetic_gdtf: bool = True,
    vw_synthetic_kinds: dict[tuple[str, str], str] | None = None,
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
        if normalize_vw_synthetic_gdtf:
            fdef, syn_kind = normalize_synthetic_vw_gdtf(fdef)
        else:
            syn_kind = detect_synthetic_vw_gdtf(fdef)
        if syn_kind is not None and vw_synthetic_kinds is not None:
            vw_synthetic_kinds[(fdef.manufacturer, fdef.model)] = syn_kind
        loaded[entry] = fdef
        loaded[safe_name] = fdef
        loaded[safe_name.lower()] = fdef
    return loaded


def _build_device_channels(
    fdef: FixtureDefinition,
    mode_name: str,
    universe: int,
    address: int,
    addresses_by_break: dict[int, tuple[int, int]] | None = None,
) -> tuple[list[Channel], str]:
    """Instantiate DMX channels from `fdef` for `mode_name` (supports multi-break)."""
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
        brk = int(getattr(ch_def, "dmx_break", 1) or 1)
        if addresses_by_break and brk in addresses_by_break:
            u, base_a = addresses_by_break[brk]
        else:
            u, base_a = universe, address
        addr = (base_a + ch_def.offset) if (u > 0 and base_a > 0) else 0
        channels.append(
            Channel(
                channel_type=ch_def.channel_type,
                universe=u if addr > 0 else 0,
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
    geoms: list[tuple[Mat4x3, str]]
    layer_id: str = "scenery"
    layer_uuid: str = ""
    uuid: str = ""
    mat: Mat4x3 = (
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (0.0, 0.0, 0.0),
    )


@dataclass
class _RawMvrTruss:
    uuid: str
    name: str
    layer_id: str
    mat: Mat4x3
    geoms: list[tuple[Mat4x3, str]]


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
        "dimensions",
        "dimension",
        "legend",
        "annotations",
        "annotation",
        "focus points",
        "focus_points",
        "construction",
        "construction lines",
        "title block",
        "title_block",
    }
)


def _decode_geometry_file(
    zf: zipfile.ZipFile,
    zip_lookup: dict[str, str],
    fn: str,
    cache: dict[str, list[DecodedPrimitive]],
) -> list[DecodedPrimitive]:
    """Decode `.glb`, `.gltf`, or `.3ds` geometry embedded in an MVR ZIP archive."""
    low = fn.lower()
    if not low.endswith((".glb", ".gltf", ".3ds")):
        return []
    zip_key = zip_lookup.get(low) or zip_lookup.get(pathlib.Path(fn).name.lower())
    if zip_key is None:
        return []
    cached = cache.get(zip_key)
    if cached is not None:
        return cached
    try:
        raw = zf.read(zip_key)
        if low.endswith(".glb"):
            prims = decode_glb(raw)
        elif low.endswith(".3ds"):
            prims = decode_3ds(raw)
        else:
            parent_dir = pathlib.PurePosixPath(zip_key).parent

            def _load_ext(uri: str) -> bytes | None:
                cand1 = str(parent_dir / uri).lower()
                cand2 = uri.lower()
                cand3 = pathlib.Path(uri).name.lower()
                ext_key = (
                    zip_lookup.get(cand1)
                    or zip_lookup.get(cand2)
                    or zip_lookup.get(cand3)
                )
                return zf.read(ext_key) if ext_key else None

            prims = decode_gltf(raw, external_loader=_load_ext)
    except Exception:  # pylint: disable=broad-exception-caught
        prims = []
    cache[zip_key] = prims
    return prims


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


def _resolve_geometries(
    container_el: ET.Element,
    parent_mat: Mat4x3,
    symdefs: dict[str, ET.Element],
    depth: int = 0,
) -> list[tuple[Mat4x3, str]]:
    """Resolve `<Geometries>` (`Geometry3D/Matrix` and `Symbol` -> `Symdef`)."""
    if depth > 6:
        return []
    out: list[tuple[Mat4x3, str]] = []
    geoms_el = container_el.find("Geometries")
    if geoms_el is None:
        geoms_el = container_el.find("ChildList") if depth > 0 else None
    if geoms_el is None:
        return out
    for child in geoms_el:
        tag = child.tag.split("}")[-1]
        local_mat = parse_mvr_matrix(child.findtext("Matrix"))
        cur_mat = mul_mvr_matrix(parent_mat, local_mat)
        if tag == "Geometry3D":
            fn = (child.attrib.get("fileName") or "").strip()
            if fn:
                out.append((cur_mat, fn))
        elif tag == "Symbol":
            sym_uid = (child.attrib.get("symdef") or "").strip().lower()
            sym_el = symdefs.get(sym_uid)
            if sym_el is not None:
                out.extend(_resolve_geometries(sym_el, cur_mat, symdefs, depth + 1))
    return out


_DRAPERY_LAYER_KEYWORDS: tuple[str, ...] = (
    "draperie",
    "drapery",
    "soft good",
    "softgood",
    "masking",
    "rideau",
    "pendrillon",
    "frise",
    "curtain",
    "velour",
    "cyclo",
)

_DRAPERY_NAME_KEYWORDS: tuple[str, ...] = (
    "rideau",
    "soft good",
    "softgood",
    "curtain",
    "drape",
    "leg",
    "border",
    "pendrillon",
    "frise",
    "backdrop",
    "cyclorama",
    "cyclo",
    "scrim",
    "tulle",
)


def _is_drapery_candidate(obj: _RawMvrSceneObj) -> bool:
    """Return True if an MVR SceneObject's layer or name indicates drapery."""
    lname = obj.layer_name.strip().lower()
    oname = obj.name.strip().lower()
    if any(kw in lname for kw in _DRAPERY_LAYER_KEYWORDS):
        return True
    return any(kw in oname for kw in _DRAPERY_NAME_KEYWORDS)


def _classify_drapery_kind(
    name: str,
    length: float,
    dx_span: float,
    dy_span: float,
    mid_y: float,
    stage_w: float,
    max_y: float,
) -> str:
    """Classify a detected drapery (`leg`, `border`, `curtain`, `cyc`, `scrim`)."""
    low = name.strip().lower()
    if any(kw in low for kw in ("frise", "border", "teaser")):
        return "border"
    if any(kw in low for kw in ("pendrillon", "tormentor")) or re.search(
        r"\blegs?\b", low
    ):
        return "leg"
    if any(kw in low for kw in ("cyclo", "cyclorama")) or re.search(r"\bcyc\b", low):
        return "cyc"
    if any(kw in low for kw in ("tulle", "scrim", "gauze")):
        return "scrim"
    if any(kw in low for kw in ("fond", "backdrop")):
        return "curtain"

    # Generic name (e.g. Vectorworks "Rideau cintré" / "Soft Goods"): 2D plan heuristics
    w_ref = max(stage_w, 6.0)
    if length <= 0.35 * w_ref or dy_span > dx_span * 1.5:
        return "leg"
    if length >= 0.45 * w_ref and mid_y >= max_y - 1.5:
        return "curtain"
    if length >= 0.55 * w_ref:
        return "border"
    return "curtain"


def _extract_mvr_draperies(
    zf: zipfile.ZipFile,
    raw_scene_objs: list[_RawMvrSceneObj],
    dx: float,
    dy: float,
    ref_trim_z: float,
    normalize_heights: bool = True,
) -> tuple[list[dict[str, typing.Any]], list[_RawMvrSceneObj], int]:
    """Extract editable `Drapery` dicts from drapery SceneObjects in an MVR archive.

    Non-drapery objects and bulky props (failing thin-panel checks) are returned in
    `remaining` so they still flow into `_build_merged_scenery`.
    """
    zip_lookup = {n.lower(): n for n in zf.namelist()}
    geom_cache: dict[str, list[DecodedPrimitive]] = {}
    remaining: list[_RawMvrSceneObj] = []
    extracted: list[dict[str, typing.Any]] = []

    for obj in raw_scene_objs:
        if not obj.geoms or not _is_drapery_candidate(obj):
            remaining.append(obj)
            continue

        pts_chunks: list[np.ndarray] = []
        for gmat, fn in obj.geoms:
            prims = _decode_geometry_file(zf, zip_lookup, fn, geom_cache)
            if not prims:
                continue
            rot_t, trans = _mvr_mat_to_np(gmat, dx, dy)
            for prim in prims:
                if prim.vertices:
                    v_arr = np.asarray(prim.vertices, dtype=np.float32)
                    pts_chunks.append(v_arr @ rot_t + trans)

        if not pts_chunks:
            remaining.append(obj)
            continue

        pts = np.concatenate(pts_chunks, axis=0)
        if pts.shape[0] < 3:
            remaining.append(obj)
            continue

        # Principal 2D axis via covariance eigenvectors (handles any rotation angle)
        xy = pts[:, :2].astype(np.float64)
        mean_xy = xy.mean(axis=0)
        centered = xy - mean_xy
        cov = (centered.T @ centered) / max(len(xy), 1)
        eigvals, eigvecs = np.linalg.eigh(cov)
        major = eigvecs[:, 1]
        minor = eigvecs[:, 0]
        proj_maj = centered @ major
        proj_min = centered @ minor
        min_maj, max_maj = float(proj_maj.min()), float(proj_maj.max())
        length = max_maj - min_maj
        thickness = float(proj_min.max() - proj_min.min())

        # Validate thin drapery signature (reject bulky props on the same layer)
        if not (
            0.015 <= thickness <= 0.55
            and length >= 0.5
            and length / max(thickness, 0.01) >= 3.5
        ):
            remaining.append(obj)
            continue

        p1 = mean_xy + major * min_maj
        p2 = mean_xy + major * max_maj
        # Canonical endpoint ordering (left-to-right in X, or front-to-back in Y)
        if p1[0] > p2[0] + 1e-3 or (abs(p1[0] - p2[0]) <= 1e-3 and p1[1] > p2[1]):
            p1, p2 = p2, p1

        z_min = float(pts[:, 2].min())
        z_max = float(pts[:, 2].max())
        dx_span = float(xy[:, 0].max() - xy[:, 0].min())
        dy_span = float(xy[:, 1].max() - xy[:, 1].min())
        extracted.append(
            {
                "name": obj.name.strip() or "Drapery",
                "x1": float(p1[0]),
                "y1": float(p1[1]),
                "x2": float(p2[0]),
                "y2": float(p2[1]),
                "length": length,
                "thickness": thickness,
                "dx_span": dx_span,
                "dy_span": dy_span,
                "mid_y": float((p1[1] + p2[1]) * 0.5),
                "z_min": z_min,
                "z_max": z_max,
            }
        )

    if not extracted:
        return [], remaining, 0

    all_xs = [d["x1"] for d in extracted] + [d["x2"] for d in extracted]
    all_ys = [d["y1"] for d in extracted] + [d["y2"] for d in extracted]
    stage_w = max(all_xs) - min(all_xs)
    max_y = max(all_ys)

    drapery_dicts: list[dict[str, typing.Any]] = []
    heights_normalized = 0
    counts_by_kind: dict[str, int] = {}

    for item in extracted:
        kind = _classify_drapery_kind(
            item["name"],
            item["length"],
            item["dx_span"],
            item["dy_span"],
            item["mid_y"],
            stage_w,
            max_y,
        )
        counts_by_kind[kind] = counts_by_kind.get(kind, 0) + 1
        z_min = item["z_min"]
        z_max = item["z_max"]
        raw_h = max(0.1, z_max - z_min)
        z_top = max(0.0, z_max)
        height = raw_h

        if normalize_heights:
            if kind == "border":
                if z_max < 3.0:
                    z_top = ref_trim_z
                    height = max(1.0, min(3.0, raw_h if raw_h >= 0.8 else 1.5))
                    heights_normalized += 1
            else:
                if z_min < -0.10 or z_min > 0.50 or raw_h < 3.0:
                    z_top = z_max if z_max >= 4.0 else ref_trim_z
                    height = max(0.5, z_top)
                    heights_normalized += 1

        pleated = kind not in ("cyc", "scrim") and item["thickness"] >= 0.05
        pleat_depth = (
            max(0.05, min(0.5, round(item["thickness"], 3))) if pleated else 0.0
        )
        color = "#e8e8ec" if kind == "cyc" else "#141418"
        opacity = 0.45 if kind == "scrim" else 1.0
        raw_name = item["name"]
        if raw_name.lower() in (
            "rideau cintré",
            "rideau cintre",
            "soft goods",
            "drape",
        ):
            label_map = {
                "leg": "Leg",
                "border": "Border",
                "curtain": "Curtain",
                "cyc": "Cyclorama",
                "scrim": "Scrim",
            }
            display_name = f"{label_map.get(kind, 'Drapery')} {counts_by_kind[kind]}"
        else:
            display_name = raw_name

        drap = Drapery(
            name=display_name,
            kind=kind,
            x1=round(item["x1"], 3),
            y1=round(item["y1"], 3),
            x2=round(item["x2"], 3),
            y2=round(item["y2"], 3),
            z_top=round(z_top, 3),
            height=round(height, 3),
            pleated=pleated,
            pleat_depth=pleat_depth,
            opening=0.0,
            color=color,
            opacity=opacity,
            layer="",
        )
        drapery_dicts.append(drap.to_dict())

    return drapery_dicts, remaining, heights_normalized


def _rgb_floats_to_hex(color: typing.Any, fallback: str) -> str:  # noqa: ANN401
    """Convert a 3-float [0..1] RGB list to '#rrggbb', or return *fallback*."""
    if isinstance(color, str) and color.startswith("#") and len(color) == 7:
        return color
    if isinstance(color, (list, tuple)) and len(color) >= 3:
        try:
            r = max(0, min(255, round(float(color[0]) * 255.0)))
            g = max(0, min(255, round(float(color[1]) * 255.0)))
            b = max(0, min(255, round(float(color[2]) * 255.0)))
            return f"#{r:02x}{g:02x}{b:02x}"
        except (TypeError, ValueError):
            pass
    return fallback


def extract_draperies_from_scenery_meshes(
    scenery_meshes: list[dict[str, typing.Any]],
) -> tuple[list[dict[str, typing.Any]], list[dict[str, typing.Any]]]:
    """Extract editable `Drapery` dicts from already-placed scenery mesh dicts.

    Used by ESF3D (Augment3d) imports where scenery meshes already contain world-space
    `vertices` and `name`. Non-drapery objects and bulky props remain in `remaining`.
    """
    remaining: list[dict[str, typing.Any]] = []
    extracted: list[dict[str, typing.Any]] = []

    for mesh in scenery_meshes:
        raw_name = str(mesh.get("name") or "").strip()
        raw_layer = str(mesh.get("layer") or "").strip()
        lname = raw_layer.lower()
        oname = raw_name.lower()
        is_cand = any(kw in lname for kw in _DRAPERY_LAYER_KEYWORDS) or any(
            kw in oname for kw in _DRAPERY_NAME_KEYWORDS
        )
        verts = mesh.get("vertices") or []
        if not is_cand or len(verts) < 3:
            remaining.append(mesh)
            continue

        pts = np.asarray(verts, dtype=np.float64)
        if pts.ndim != 2 or pts.shape[1] < 3:
            remaining.append(mesh)
            continue

        xy = pts[:, :2]
        mean_xy = xy.mean(axis=0)
        centered = xy - mean_xy
        cov = (centered.T @ centered) / max(len(xy), 1)
        _eigvals, eigvecs = np.linalg.eigh(cov)
        major = eigvecs[:, 1]
        minor = eigvecs[:, 0]
        proj_maj = centered @ major
        proj_min = centered @ minor
        min_maj, max_maj = float(proj_maj.min()), float(proj_maj.max())
        length = max_maj - min_maj
        thickness = float(proj_min.max() - proj_min.min())
        z_min = float(pts[:, 2].min())
        z_max = float(pts[:, 2].max())
        raw_h = z_max - z_min

        # Thin vertical drapery panel check (allow 0-thickness flat curtains from A3D)
        if not (
            thickness <= 0.60
            and length >= 0.5
            and raw_h >= 0.4
            and length / max(thickness, 0.01) >= 3.0
        ):
            remaining.append(mesh)
            continue

        p1 = mean_xy + major * min_maj
        p2 = mean_xy + major * max_maj
        if p1[0] > p2[0] + 1e-3 or (abs(p1[0] - p2[0]) <= 1e-3 and p1[1] > p2[1]):
            p1, p2 = p2, p1

        dx_span = float(xy[:, 0].max() - xy[:, 0].min())
        dy_span = float(xy[:, 1].max() - xy[:, 1].min())
        extracted.append(
            {
                "name": raw_name or "Drapery",
                "x1": float(p1[0]),
                "y1": float(p1[1]),
                "x2": float(p2[0]),
                "y2": float(p2[1]),
                "length": length,
                "thickness": thickness,
                "dx_span": dx_span,
                "dy_span": dy_span,
                "mid_y": float((p1[1] + p2[1]) * 0.5),
                "z_min": z_min,
                "z_max": z_max,
                "raw_color": mesh.get("color"),
                "layer": raw_layer,
            }
        )

    if not extracted:
        return [], remaining

    all_xs = [d["x1"] for d in extracted] + [d["x2"] for d in extracted]
    all_ys = [d["y1"] for d in extracted] + [d["y2"] for d in extracted]
    stage_w = max(all_xs) - min(all_xs)
    max_y = max(all_ys)

    drapery_dicts: list[dict[str, typing.Any]] = []
    for item in extracted:
        kind = _classify_drapery_kind(
            item["name"],
            item["length"],
            item["dx_span"],
            item["dy_span"],
            item["mid_y"],
            stage_w,
            max_y,
        )
        z_top = max(0.0, item["z_max"])
        height = max(0.1, item["z_max"] - item["z_min"])
        pleated = kind not in ("cyc", "scrim") and item["thickness"] >= 0.05
        pleat_depth = (
            max(0.05, min(0.5, round(item["thickness"], 3))) if pleated else 0.0
        )
        default_col = "#e8e8ec" if kind == "cyc" else "#141418"
        color = _rgb_floats_to_hex(item["raw_color"], default_col)
        opacity = 0.45 if kind == "scrim" else 1.0

        drap = Drapery(
            name=item["name"],
            kind=kind,
            x1=round(item["x1"], 3),
            y1=round(item["y1"], 3),
            x2=round(item["x2"], 3),
            y2=round(item["y2"], 3),
            z_top=round(z_top, 3),
            height=round(height, 3),
            pleated=pleated,
            pleat_depth=pleat_depth,
            opening=0.0,
            color=color,
            opacity=opacity,
            layer=item["layer"],
        )
        drapery_dicts.append(drap.to_dict())

    return drapery_dicts, remaining


def _mvr_mat_to_np(
    mat: Mat4x3, dx: float = 0.0, dy: float = 0.0
) -> tuple[np.ndarray, np.ndarray]:
    """Convert MVR `Mat4x3` into `(rot_t, trans)` float32 NumPy arrays in meters."""
    u, v, w, t = mat
    rot_t = np.array(
        [
            [u[0], u[1], u[2]],
            [v[0], v[1], v[2]],
            [w[0], w[1], w[2]],
        ],
        dtype=np.float32,
    )
    trans = np.array(
        [t[0] / 1000.0 + dx, t[1] / 1000.0 + dy, t[2] / 1000.0],
        dtype=np.float32,
    )
    return rot_t, trans


@dataclass
class _SceneryBucket:
    name: str
    layer: str
    color: list[float]
    v_chunks: list[np.ndarray]
    n_chunks: list[np.ndarray]
    i_chunks: list[np.ndarray]
    vertex_count: int = 0

    def to_dict(self) -> dict[str, typing.Any]:
        if not self.v_chunks:
            return {
                "name": self.name,
                "layer": self.layer,
                "color": self.color,
                "vertices": [],
                "normals": [],
                "indices": [],
            }
        verts = np.round(np.concatenate(self.v_chunks, axis=0), 4).tolist()
        nrms = np.round(np.concatenate(self.n_chunks, axis=0), 4).tolist()
        idxs = np.concatenate(self.i_chunks, axis=0).tolist()
        return {
            "name": self.name,
            "layer": self.layer,
            "color": self.color,
            "vertices": verts,
            "normals": nrms,
            "indices": idxs,
        }


def _mvr_mat_to_trs(
    mat: Mat4x3, dx: float, dy: float
) -> tuple[list[float], list[float], list[float]]:
    """Decompose an MVR world matrix (mm, Z-up) into ``(pos_m, rot_deg, scale)``."""
    from olc.show.scene import mat3_to_euler_xyz_deg  # pylint: disable=import-outside-toplevel

    u, v, w, t = mat
    sx = math.sqrt(u[0] * u[0] + u[1] * u[1] + u[2] * u[2]) or 1.0
    sy = math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) or 1.0
    sz = math.sqrt(w[0] * w[0] + w[1] * w[1] + w[2] * w[2]) or 1.0
    det = (
        u[0] * (v[1] * w[2] - v[2] * w[1])
        - u[1] * (v[0] * w[2] - v[2] * w[0])
        + u[2] * (v[0] * w[1] - v[1] * w[0])
    )
    if det < 0.0:
        sx = -sx
    un = (u[0] / sx, u[1] / sx, u[2] / sx)
    vn = (v[0] / sy, v[1] / sy, v[2] / sy)
    wn = (w[0] / sz, w[1] / sz, w[2] / sz)
    rot = mat3_to_euler_xyz_deg(un, vn, wn)
    pos = [
        round(t[0] / 1000.0 + dx, 4),
        round(t[1] / 1000.0 + dy, 4),
        round(t[2] / 1000.0, 4),
    ]
    return pos, rot, [round(sx, 4), round(sy, 4), round(sz, 4)]


def _build_mvr_scene_objects(  # pylint: disable=too-many-locals,too-many-branches
    zf: zipfile.ZipFile,
    scene_objs: list[_RawMvrSceneObj],
    dx: float,
    dy: float,
    max_triangles: int | None,
    skip_annotation_layers: bool = True,
    progress: typing.Any = None,  # noqa: ANN401
) -> tuple[dict[str, typing.Any], list[dict[str, typing.Any]], int, int, int]:
    """Decode GLB/3DS SceneObjects into instanced ``SceneAsset``/``SceneObject`` dicts.

    Returns ``(assets_dict, objects_list, total_tris, skipped_layers, skipped_budget)``.
    """
    from olc.show.scene import (  # pylint: disable=import-outside-toplevel
        SceneAsset,
        SceneObject,
        classify_scene_object_kind,
    )

    if not scene_objs or (max_triangles is not None and max_triangles <= 0):
        return {}, [], 0, 0, 0

    zip_lookup = {name.lower(): name for name in zf.namelist()}
    glb_cache: dict[str, list[DecodedPrimitive]] = {}
    assets: dict[str, SceneAsset] = {}
    objects: list[dict[str, typing.Any]] = []
    total_tris = 0
    skipped_layers_cnt = 0
    skipped_budget_cnt = 0
    budget_exhausted = False
    consecutive_budget_skips = 0
    budget_margin = max(16, max_triangles // 100) if max_triangles is not None else 0

    layer_counts: dict[str, int] = {}
    for ob in scene_objs:
        layer_counts[ob.layer_name] = layer_counts.get(ob.layer_name, 0) + 1
    ordered = sorted(scene_objs, key=lambda o: layer_counts.get(o.layer_name, 0))
    total_objs = len(ordered)

    # Overflow buckets only when a huge architecture layer exceeds 500 micro-objects
    per_layer_emitted: dict[str, int] = {}
    overflow_buckets: dict[tuple[str, tuple[int, int, int]], _SceneryBucket] = {}

    for obj_idx, ob in enumerate(ordered):
        if progress is not None and (obj_idx % 50 == 0 or obj_idx == total_objs - 1):
            progress.update(
                obj_idx + 1,
                total_objs,
                f"Decoding 3D scenery ({obj_idx + 1}/{total_objs})…",
                phase="scenery",
            )
        if skip_annotation_layers and _is_annotation_layer(ob.layer_name):
            skipped_layers_cnt += 1
            continue
        if max_triangles is not None and (
            budget_exhausted or total_tris >= max_triangles
        ):
            skipped_budget_cnt += 1
            continue

        layer_id = ob.layer_id or "scenery"
        emitted_in_layer = per_layer_emitted.get(layer_id, 0)
        is_overflow = emitted_in_layer >= 500

        # Fast-path: single geometry file with 1 primitive -> shared SceneAsset + TRS
        if not is_overflow and len(ob.geoms) == 1:
            geom_mat, fn = ob.geoms[0]
            prims = _decode_geometry_file(zf, zip_lookup, fn, glb_cache)
            if prims and len(prims) == 1:
                prim = prims[0]
                tri_cnt = prim.triangle_count
                v_np, n_np, i_np = prim.as_numpy()
                if tri_cnt > 0 and v_np.shape[0] > 0:
                    aid = f"mvr:{fn.lower()}"
                    if (
                        max_triangles is not None
                        and total_tris + tri_cnt > max_triangles
                    ):
                        skipped_budget_cnt += 1
                        consecutive_budget_skips += 1
                        if (
                            consecutive_budget_skips >= 8
                            or (max_triangles - total_tris) <= budget_margin
                        ):
                            budget_exhausted = True
                        continue
                    if aid not in assets:
                        assets[aid] = SceneAsset(
                            asset_id=aid,
                            name=ob.name or fn,
                            vertices=np.round(v_np, 5).tolist(),
                            normals=np.round(n_np, 5).tolist(),
                            indices=i_np.astype(int).tolist(),
                            default_color=[round(float(c), 4) for c in prim.color[:3]],
                        )
                    total_tris += tri_cnt
                    consecutive_budget_skips = 0
                    pos, rot, scale = _mvr_mat_to_trs(geom_mat, dx, dy)
                    span_x = float(v_np[:, 0].max() - v_np[:, 0].min()) * abs(scale[0])
                    span_y = float(v_np[:, 1].max() - v_np[:, 1].min()) * abs(scale[1])
                    span_z = float(v_np[:, 2].max() - v_np[:, 2].min()) * abs(scale[2])
                    col = [round(float(c), 4) for c in prim.color[:3]]
                    objects.append(
                        SceneObject(
                            uid=ob.uuid or "",
                            name=ob.name or fn,
                            kind=classify_scene_object_kind(
                                ob.name, ob.layer_name, (span_x, span_y, span_z)
                            ),
                            asset_id=aid,
                            position=pos,
                            rotation=rot,
                            scale=scale,
                            color=col,
                            layer=layer_id,
                        ).to_dict()
                    )
                    per_layer_emitted[layer_id] = emitted_in_layer + 1
                    continue

        # Multi-primitive object or overflow architecture bucket
        ob_budget_skipped = False
        ob_added_any = False
        if not is_overflow:
            v_chunks: list[np.ndarray] = []
            n_chunks: list[np.ndarray] = []
            i_chunks: list[np.ndarray] = []
            v_count = 0
            first_col: list[float] | None = None
            pos, rot, scale = _mvr_mat_to_trs(ob.mat, dx, dy)
            inv_ob = np.linalg.inv(
                np.array(
                    [
                        [
                            ob.mat[0][0],
                            ob.mat[1][0],
                            ob.mat[2][0],
                            ob.mat[3][0] / 1000.0 + dx,
                        ],
                        [
                            ob.mat[0][1],
                            ob.mat[1][1],
                            ob.mat[2][1],
                            ob.mat[3][1] / 1000.0 + dy,
                        ],
                        [
                            ob.mat[0][2],
                            ob.mat[1][2],
                            ob.mat[2][2],
                            ob.mat[3][2] / 1000.0,
                        ],
                        [0.0, 0.0, 0.0, 1.0],
                    ],
                    dtype=np.float64,
                )
            )
            for geom_mat, fn in ob.geoms:
                prims = _decode_geometry_file(zf, zip_lookup, fn, glb_cache)
                if not prims:
                    continue
                rot_t, trans = _mvr_mat_to_np(geom_mat, dx, dy)
                for prim in prims:
                    tri_cnt = prim.triangle_count
                    if tri_cnt == 0:
                        continue
                    if (
                        max_triangles is not None
                        and total_tris + tri_cnt > max_triangles
                    ):
                        ob_budget_skipped = True
                        continue
                    v_np, n_np, i_np = prim.as_numpy()
                    if v_np.shape[0] == 0:
                        continue
                    v_world = v_np @ rot_t + trans
                    v_hom = np.column_stack([v_world, np.ones(len(v_world))])
                    v_local = (v_hom @ inv_ob.T)[:, :3]
                    n_world = n_np @ rot_t
                    n_local = n_world @ inv_ob[:3, :3].T
                    mags = np.linalg.norm(n_local, axis=1)
                    valid = mags > 1e-6
                    n_local[valid] /= mags[valid, None]
                    n_local[~valid] = (0.0, 0.0, 1.0)
                    v_chunks.append(v_local)
                    n_chunks.append(n_local)
                    i_chunks.append(i_np + v_count)
                    v_count += int(v_local.shape[0])
                    if first_col is None:
                        first_col = [round(float(c), 4) for c in prim.color[:3]]
                    total_tris += tri_cnt
                    ob_added_any = True
            if v_chunks:
                v_all = np.concatenate(v_chunks, axis=0)
                n_all = np.concatenate(n_chunks, axis=0)
                i_all = np.concatenate(i_chunks, axis=0)
                aid = f"mvr:obj_{ob.uuid or obj_idx}"
                col = first_col or [0.45, 0.45, 0.50]
                assets[aid] = SceneAsset(
                    asset_id=aid,
                    name=ob.name or f"Object {obj_idx + 1}",
                    vertices=np.round(v_all, 5).tolist(),
                    normals=np.round(n_all, 5).tolist(),
                    indices=i_all.astype(int).tolist(),
                    default_color=col,
                )
                sx_b = float(v_all[:, 0].max() - v_all[:, 0].min()) * abs(scale[0])
                sy_b = float(v_all[:, 1].max() - v_all[:, 1].min()) * abs(scale[1])
                sz_b = float(v_all[:, 2].max() - v_all[:, 2].min()) * abs(scale[2])
                objects.append(
                    SceneObject(
                        uid=ob.uuid or "",
                        name=ob.name or f"Object {obj_idx + 1}",
                        kind=classify_scene_object_kind(
                            ob.name, ob.layer_name, (sx_b, sy_b, sz_b)
                        ),
                        asset_id=aid,
                        position=pos,
                        rotation=rot,
                        scale=scale,
                        color=col,
                        layer=layer_id,
                    ).to_dict()
                )
                per_layer_emitted[layer_id] = emitted_in_layer + 1
        else:
            for geom_mat, fn in ob.geoms:
                prims = _decode_geometry_file(zf, zip_lookup, fn, glb_cache)
                if not prims:
                    continue
                rot_t, trans = _mvr_mat_to_np(geom_mat, dx, dy)
                for prim in prims:
                    tri_cnt = prim.triangle_count
                    if tri_cnt == 0:
                        continue
                    if (
                        max_triangles is not None
                        and total_tris + tri_cnt > max_triangles
                    ):
                        ob_budget_skipped = True
                        continue
                    v_np, n_np, i_np = prim.as_numpy()
                    if v_np.shape[0] == 0:
                        continue
                    qcol = (
                        round(prim.color[0] * 10),
                        round(prim.color[1] * 10),
                        round(prim.color[2] * 10),
                    )
                    bkey = (layer_id, qcol)
                    bucket = overflow_buckets.get(bkey)
                    if bucket is None:
                        bucket = _SceneryBucket(
                            name=ob.layer_name or "Architecture",
                            layer=layer_id,
                            color=[
                                round(prim.color[0], 3),
                                round(prim.color[1], 3),
                                round(prim.color[2], 3),
                            ],
                            v_chunks=[],
                            n_chunks=[],
                            i_chunks=[],
                        )
                        overflow_buckets[bkey] = bucket
                    base_idx = bucket.vertex_count
                    v_world = v_np @ rot_t + trans
                    n_world = n_np @ rot_t
                    mags = np.linalg.norm(n_world, axis=1)
                    valid = mags > 1e-6
                    n_world[valid] /= mags[valid, None]
                    n_world[~valid] = (0.0, 0.0, 1.0)
                    bucket.v_chunks.append(v_world)
                    bucket.n_chunks.append(n_world)
                    bucket.i_chunks.append(i_np + base_idx)
                    bucket.vertex_count = base_idx + int(v_world.shape[0])
                    total_tris += tri_cnt
                    ob_added_any = True

        if ob_budget_skipped:
            skipped_budget_cnt += 1
            if not ob_added_any:
                consecutive_budget_skips += 1
                if max_triangles is not None and (
                    consecutive_budget_skips >= 8
                    or (max_triangles - total_tris) <= budget_margin
                ):
                    budget_exhausted = True
        elif ob_added_any:
            consecutive_budget_skips = 0

    for b_idx, bucket in enumerate(overflow_buckets.values()):
        bdict = bucket.to_dict()
        aid = f"mvr:bucket_{bucket.layer}_{b_idx}"
        assets[aid] = SceneAsset(
            asset_id=aid,
            name=bucket.name,
            vertices=bdict["vertices"],
            normals=bdict["normals"],
            indices=bdict["indices"],
            default_color=list(bucket.color),
        )
        objects.append(
            SceneObject(
                name=bucket.name,
                kind="architecture",
                asset_id=aid,
                color=list(bucket.color),
                layer=bucket.layer,
            ).to_dict()
        )

    from olc.files.av_detect import (  # pylint: disable=import-outside-toplevel
        convert_imported_av_objects,
    )
    from olc.files.stage_detect import (  # pylint: disable=import-outside-toplevel
        convert_imported_stage_decks,
    )

    objects, assets, _converted = convert_imported_stage_decks(objects, assets)
    objects, assets, _av_converted = convert_imported_av_objects(objects, assets)
    return assets, objects, total_tris, skipped_layers_cnt, skipped_budget_cnt


def _build_merged_scenery(
    zf: zipfile.ZipFile,
    scene_objs: list[_RawMvrSceneObj],
    dx: float,
    dy: float,
    max_triangles: int | None,
    skip_annotation_layers: bool = True,
    progress: typing.Any = None,  # noqa: ANN401
) -> tuple[list[dict[str, typing.Any]], int, int, int]:
    """Decode GLB/3DS SceneObjects and merge into `(layer, color)` buckets under budget.

    Returns `(meshes, total_tris, skipped_layers_cnt, skipped_budget_cnt)`.
    """
    if not scene_objs or (max_triangles is not None and max_triangles <= 0):
        return [], 0, 0, 0

    zip_lookup = {name.lower(): name for name in zf.namelist()}
    glb_cache: dict[str, list[DecodedPrimitive]] = {}
    buckets: dict[tuple[str, tuple[int, int, int]], _SceneryBucket] = {}
    total_tris = 0
    skipped_layers_cnt = 0
    skipped_budget_cnt = 0
    budget_exhausted = False
    consecutive_budget_skips = 0
    budget_margin = max(16, max_triangles // 100) if max_triangles is not None else 0

    # Prioritize smaller/decor layers before huge hall shell layers
    layer_counts: dict[str, int] = {}
    for ob in scene_objs:
        layer_counts[ob.layer_name] = layer_counts.get(ob.layer_name, 0) + 1
    ordered = sorted(scene_objs, key=lambda o: layer_counts.get(o.layer_name, 0))
    total_objs = len(ordered)

    for obj_idx, ob in enumerate(ordered):
        if progress is not None and (obj_idx % 50 == 0 or obj_idx == total_objs - 1):
            progress.update(
                obj_idx + 1,
                total_objs,
                f"Decoding 3D scenery ({obj_idx + 1}/{total_objs})…",
                phase="scenery",
            )
        if skip_annotation_layers and _is_annotation_layer(ob.layer_name):
            skipped_layers_cnt += 1
            continue
        if max_triangles is not None and (
            budget_exhausted or total_tris >= max_triangles
        ):
            skipped_budget_cnt += 1
            continue
        ob_budget_skipped = False
        ob_added_any = False
        for geom_mat, fn in ob.geoms:
            prims = _decode_geometry_file(zf, zip_lookup, fn, glb_cache)
            if not prims:
                continue
            rot_t, trans = _mvr_mat_to_np(geom_mat, dx, dy)
            for prim in prims:
                tri_cnt = prim.triangle_count
                if tri_cnt == 0:
                    continue
                if max_triangles is not None and total_tris + tri_cnt > max_triangles:
                    ob_budget_skipped = True
                    continue
                v_np, n_np, i_np = prim.as_numpy()
                if v_np.shape[0] == 0:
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
                        layer=ob.layer_id or "scenery",
                        color=[
                            round(prim.color[0], 3),
                            round(prim.color[1], 3),
                            round(prim.color[2], 3),
                        ],
                        v_chunks=[],
                        n_chunks=[],
                        i_chunks=[],
                    )
                    buckets[bkey] = bucket
                base_idx = bucket.vertex_count
                v_world = v_np @ rot_t + trans
                n_world = n_np @ rot_t
                mags = np.linalg.norm(n_world, axis=1)
                valid = mags > 1e-6
                n_world[valid] /= mags[valid, None]
                n_world[~valid] = (0.0, 0.0, 1.0)
                bucket.v_chunks.append(v_world)
                bucket.n_chunks.append(n_world)
                bucket.i_chunks.append(i_np + base_idx)
                bucket.vertex_count = base_idx + int(v_world.shape[0])
                total_tris += tri_cnt
                ob_added_any = True
        if ob_budget_skipped:
            skipped_budget_cnt += 1
            if not ob_added_any:
                consecutive_budget_skips += 1
                if max_triangles is not None and (
                    consecutive_budget_skips >= 8
                    or (max_triangles - total_tris) <= budget_margin
                ):
                    budget_exhausted = True
        elif ob_added_any:
            consecutive_budget_skips = 0

    return (
        [b.to_dict() for b in buckets.values()],
        total_tris,
        skipped_layers_cnt,
        skipped_budget_cnt,
    )


def _build_truss_pipes(
    zf: zipfile.ZipFile,
    trusses: list[_RawMvrTruss],
    dx: float,
    dy: float,
) -> list[dict[str, typing.Any]]:
    """Convert MVR `<Truss>` / `<Support>` nodes into oriented `LightingPipe` dicts."""
    zip_lookup = {name.lower(): name for name in zf.namelist()}
    geom_cache: dict[str, list[DecodedPrimitive]] = {}
    out: list[dict[str, typing.Any]] = []
    for idx, tr in enumerate(trusses, start=1):
        pos, _ = matrix_to_pos_ori(tr.mat)
        cx = pos[0] + dx
        cy = pos[1] + dy
        cz = max(0.0, pos[2])
        # Collect world vertices to find principal axis along the truss's local u/v/w
        pts_chunks: list[np.ndarray] = []
        for geom_mat, fn in tr.geoms:
            prims = _decode_geometry_file(zf, zip_lookup, fn, geom_cache)
            if not prims:
                continue
            rot_t, trans = _mvr_mat_to_np(geom_mat, dx, dy)
            for prim in prims:
                v_np, _, _ = prim.as_numpy()
                if v_np.shape[0] > 0:
                    pts_chunks.append(v_np @ rot_t + trans)

        u_col, v_col, w_col, _ = tr.mat
        axes = []
        for ax in (u_col, v_col, w_col):
            mag = math.sqrt(ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2])
            if mag > 1e-5:
                axes.append((ax[0] / mag, ax[1] / mag, ax[2] / mag))
        if not axes:
            axes = [(1.0, 0.0, 0.0)]

        if pts_chunks:
            pts_all = np.concatenate(pts_chunks, axis=0)
            from olc.files.rigging_detect import (  # pylint: disable=import-outside-toplevel
                classify_straight_truss,
                detect_curved_pipe_from_vertices,
            )

            curved = detect_curved_pipe_from_vertices(
                pts_all,
                name=tr.name or f"Truss {idx}",
                layer=tr.layer_id if tr.layer_id != "rigging" else "",
                mvr_uuid=tr.uuid,
            )
            if curved is not None:
                out.append(curved)
                continue

            mx = float(pts_all[:, 0].mean())
            my = float(pts_all[:, 1].mean())
            mz = max(0.0, float(pts_all[:, 2].mean()))
            centered = pts_all - np.array([mx, my, mz], dtype=np.float32)
            best_axis = axes[0]
            best_span = -1.0
            best_lo, best_hi = -4.0, 4.0
            for ax in axes:
                projs = centered @ np.array(ax, dtype=np.float32)
                lo, hi = float(projs.min()), float(projs.max())
                if hi - lo > best_span:
                    best_span = hi - lo
                    best_axis = ax
                    best_lo, best_hi = lo, hi
            if best_span < 0.3:
                best_lo, best_hi = -4.0, 4.0
            p0 = (
                mx + best_axis[0] * best_lo,
                my + best_axis[1] * best_lo,
                max(0.0, mz + best_axis[2] * best_lo),
            )
            p1 = (
                mx + best_axis[0] * best_hi,
                my + best_axis[1] * best_hi,
                max(0.0, mz + best_axis[2] * best_hi),
            )
            rkind, tw, th = classify_straight_truss(
                pts_all, best_axis, name=tr.name or ""
            )
        else:
            ax = axes[0]
            p0 = (cx - ax[0] * 4.0, cy - ax[1] * 4.0, max(0.0, cz - ax[2] * 4.0))
            p1 = (cx + ax[0] * 4.0, cy + ax[1] * 4.0, max(0.0, cz + ax[2] * 4.0))
            rkind, tw, th = "pipe", 0.29, 0.29

        y0_r, y1_r = round(p0[1], 3), round(p1[1], 3)
        z0_r, z1_r = round(p0[2], 3), round(p1[2], 3)
        pipe = LightingPipe(
            name=tr.name or f"Truss {idx}",
            x_min=round(p0[0], 3),
            x_max=round(p1[0], 3),
            y=y0_r,
            z=z0_r,
            y2=y1_r if abs(y1_r - y0_r) > 1e-3 else None,
            z2=z1_r if abs(z1_r - z0_r) > 1e-3 else None,
            layer=tr.layer_id if tr.layer_id != "rigging" else "",
            mvr_uuid=tr.uuid,
            kind=rkind,
            truss_width=tw,
            truss_height=th,
        )
        out.append(pipe.to_dict())
    return out


def _norm_gdtf_token(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", text.strip().lower()).strip()


def _resolve_gdtf_definition(
    spec: str,
    gdtf_map: dict[str, FixtureDefinition],
    fixture_library: typing.Any = None,  # noqa: ANN401
) -> tuple[FixtureDefinition | None, str]:
    """Resolve a `GDTFSpec` from embedded MVR GDTFs, then local `fixture_library`."""
    if not spec:
        return None, "missing"
    base_name = pathlib.Path(spec).name
    embedded = (
        gdtf_map.get(spec) or gdtf_map.get(base_name) or gdtf_map.get(base_name.lower())
    )
    if embedded is not None:
        return embedded, "embedded"

    if fixture_library is None or not hasattr(fixture_library, "all"):
        return None, "missing"

    stem = base_name[:-5] if base_name.lower().endswith(".gdtf") else base_name
    spec_mfr = ""
    spec_model = stem
    if "@" in stem:
        parts = stem.split("@", 1)
        spec_mfr = _norm_gdtf_token(parts[0])
        spec_model = _norm_gdtf_token(parts[1])
    else:
        spec_model = _norm_gdtf_token(stem)

    all_defs = list(fixture_library.all())
    # 1. Exact GDTF filename match
    for fdef in all_defs:
        gpath = str(getattr(fdef, "gdtf_path", "") or "")
        if gpath and pathlib.Path(gpath).name.lower() == base_name.lower():
            return fdef, "local_library"
    # 2. Normalized (manufacturer, model) match
    if spec_mfr and spec_model:
        for fdef in all_defs:
            fm = _norm_gdtf_token(str(getattr(fdef, "manufacturer", "") or ""))
            fmod = _norm_gdtf_token(str(getattr(fdef, "model", "") or ""))
            if fm == spec_mfr and fmod == spec_model:
                return fdef, "local_library"
    # 3. Normalized model-only match
    if spec_model:
        for fdef in all_defs:
            fmod = _norm_gdtf_token(str(getattr(fdef, "model", "") or ""))
            if fmod == spec_model:
                return fdef, "local_library"
    return None, "missing"


def parse_mvr_archive(
    path: pathlib.Path,
    recenter_xy: bool = True,
    include_scenery: bool = True,
    max_scenery_triangles: int | None = 45_000,
    skip_annotation_layers: bool = True,
    normalize_vw_synthetic_gdtf: bool = True,
    detect_drapery: bool = True,
    normalize_drapery_heights: bool = True,
    fixture_library: typing.Any = None,  # noqa: ANN401
    progress: typing.Any = None,  # noqa: ANN401
) -> dict[str, typing.Any]:
    """Parse an `.mvr` archive into OLC `ParsedData`-compatible dictionaries."""
    if progress is not None:
        progress.pulse("Reading MVR archive…", phase="parse")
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
        vw_synthetic_kinds: dict[tuple[str, str], str] = {}
        gdtf_map = _extract_embedded_gdtfs(
            zf,
            normalize_vw_synthetic_gdtf=normalize_vw_synthetic_gdtf,
            vw_synthetic_kinds=vw_synthetic_kinds,
        )

        # Index AUXData: Symdefs, Positions (rigging groups), and Classes
        symdefs: dict[str, ET.Element] = {}
        positions_by_uuid: dict[str, str] = {}
        classes_by_uuid: dict[str, str] = {}
        aux_el = root.find(".//AUXData")
        if aux_el is not None:
            for sd in aux_el.findall("Symdef"):
                uid = (sd.attrib.get("uuid") or "").strip().lower()
                if uid:
                    symdefs[uid] = sd
            for pos_el in aux_el.findall("Position"):
                uid = (pos_el.attrib.get("uuid") or "").strip().lower()
                pname = (pos_el.attrib.get("name") or "").strip()
                if uid and pname:
                    positions_by_uuid[uid] = pname
            for cls_el in aux_el.findall("Class"):
                uid = (cls_el.attrib.get("uuid") or "").strip().lower()
                cname = (cls_el.attrib.get("name") or "").strip()
                if uid and cname:
                    classes_by_uuid[uid] = cname

        focus_points: dict[str, tuple[str, tuple[float, float, float]]] = {}
        raw_fixtures: list[_RawMvrFixture] = []
        raw_scene_objs: list[_RawMvrSceneObj] = []
        raw_trusses: list[_RawMvrTruss] = []
        used_layers: dict[str, tuple[str, str]] = {}
        scenery_layer_meta: dict[str, tuple[str, str]] = {}
        protocol_entries: list[dict[str, str]] = []
        rdm_fixtures_cnt = 0
        overwrites_applied = 0

        def _walk(
            el: ET.Element,
            parent_mat: Mat4x3,
            layer_id: str,
            layer_name: str,
            layer_uuid: str,
        ) -> None:
            nonlocal overwrites_applied, rdm_fixtures_cnt
            tag = el.tag.split("}")[-1]
            local_mat = parse_mvr_matrix(el.findtext("Matrix"))
            world_mat = mul_mvr_matrix(parent_mat, local_mat)

            if tag == "Layer":
                lname = (el.attrib.get("name") or "MVR").strip()
                luuid = (el.attrib.get("uuid") or "").strip()
                lid = _slugify_layer(lname)
                child_list = el.find("ChildList")
                if child_list is not None:
                    for child in child_list:
                        _walk(child, world_mat, lid, lname, luuid)
                return

            if tag == "FocusPoint":
                uid = (el.attrib.get("uuid") or "").strip().lower()
                fp_name = (el.attrib.get("name") or "").strip()
                pos, _ = matrix_to_pos_ori(world_mat)
                if uid:
                    focus_points[uid] = (fp_name, pos)
                return

            if tag in ("SceneObject", "VideoScreen", "Projector"):
                geoms = _resolve_geometries(el, world_mat, symdefs)
                if geoms:
                    raw_name = (el.attrib.get("name") or "").strip()
                    if not raw_name:
                        raw_name = tag if tag == "VideoScreen" else layer_name
                    raw_scene_objs.append(
                        _RawMvrSceneObj(
                            name=raw_name,
                            layer_name=layer_name,
                            geoms=geoms,
                            layer_id=layer_id,
                            layer_uuid=layer_uuid,
                            uuid=str(el.attrib.get("uuid") or "").strip(),
                            mat=world_mat,
                        )
                    )
                    if layer_id and layer_id not in scenery_layer_meta:
                        scenery_layer_meta[layer_id] = (layer_name, layer_uuid)
                child_list = el.find("ChildList")
                if child_list is not None:
                    for child in child_list:
                        _walk(child, world_mat, layer_id, layer_name, layer_uuid)
                return

            if tag in ("Truss", "Support"):
                raw_trusses.append(
                    _RawMvrTruss(
                        uuid=(el.attrib.get("uuid") or "").strip(),
                        name=(el.attrib.get("name") or tag).strip(),
                        layer_id=layer_id,
                        mat=world_mat,
                        geoms=_resolve_geometries(el, world_mat, symdefs),
                    )
                )
                child_list = el.find("ChildList")
                if child_list is not None:
                    for child in child_list:
                        _walk(child, world_mat, layer_id, layer_name, layer_uuid)
                return

            if tag == "Fixture":
                fx_uuid = (el.attrib.get("uuid") or "").strip()
                mp_uuid = (el.attrib.get("multipatch") or "").strip().lower()
                name = (el.attrib.get("name") or "Fixture").strip()
                fid = _parse_fixture_id(el)
                spec = (el.findtext("GDTFSpec") or "").strip()
                mode = (el.findtext("GDTFMode") or "").strip()
                focus_uid = (el.findtext("Focus") or "").strip().lower()
                pos_uid = (el.findtext("Position") or "").strip().lower()
                pos_name = positions_by_uuid.get(pos_uid, "")
                class_uid = (el.findtext("Classing") or "").strip().lower()
                class_name = classes_by_uuid.get(class_uid, "")
                fn_name = (el.findtext("Function") or "").strip()
                unit_num = (el.findtext("UnitNumber") or "").strip() or (
                    el.findtext("CustomId") or ""
                ).strip()
                eff_layer_id = layer_id
                eff_layer_name = layer_name
                if class_name and layer_name.strip().lower() in ("", "mvr", "lighting"):
                    eff_layer_name = class_name
                    eff_layer_id = _slugify_layer(class_name)
                if not pos_name and class_name:
                    pos_name = class_name
                gel_name = _parse_gel_name(el)
                gel_hex = cie_xyy_to_hex(el.findtext("Color"))
                gobo_val = (el.findtext("Gobo") or "").strip()
                gobo_ow, gel_ow = _parse_overwrites(el)
                if not gobo_val and gobo_ow:
                    gobo_val = gobo_ow
                    overwrites_applied += 1
                if not gel_name and gel_ow:
                    gel_name = gel_ow
                    overwrites_applied += 1
                gel_hex = _resolve_mvr_gel_hex(gel_name, gel_hex)
                proto_list, has_rdm = _parse_protocols(el, fid)
                if proto_list:
                    protocol_entries.extend(proto_list)
                if has_rdm:
                    rdm_fixtures_cnt += 1
                align_dir = _parse_alignment_dir(el)
                addresses_map = _parse_dmx_addresses(el)
                if 1 in addresses_map:
                    universe, address = addresses_map[1]
                elif addresses_map:
                    universe, address = addresses_map[min(addresses_map)]
                else:
                    universe, address = (0, 0)
                pos, ori = matrix_to_pos_ori(world_mat)
                used_layers[eff_layer_id] = (eff_layer_name, layer_uuid)
                parent_accessories: list[str] = []
                child_list = el.find("ChildList")
                sub_children: list[ET.Element] = []
                if child_list is not None:
                    for child in child_list:
                        c_tag = child.tag.split("}")[-1]
                        if c_tag == "Fixture" and not _parse_dmx_addresses(child):
                            c_name = (child.attrib.get("name") or "").strip()
                            c_spec = (child.findtext("GDTFSpec") or "").strip()
                            acc_key = _classify_mvr_accessory(c_name, c_spec)
                            if acc_key is not None:
                                if acc_key not in parent_accessories:
                                    parent_accessories.append(acc_key)
                                continue
                            if not c_spec and c_name and _parse_fixture_id(child) <= 0:
                                if c_name not in parent_accessories:
                                    parent_accessories.append(c_name)
                                continue
                        sub_children.append(child)
                raw_fixtures.append(
                    _RawMvrFixture(
                        uuid=fx_uuid,
                        multipatch_uuid=mp_uuid,
                        name=name,
                        fixture_id=fid,
                        gdtf_spec=spec,
                        gdtf_mode=mode,
                        universe=universe,
                        address=address,
                        addresses=addresses_map,
                        pos=pos,
                        ori=ori,
                        world_mat=world_mat,
                        focus_uuid=focus_uid,
                        align_dir=align_dir,
                        gel_name=gel_name,
                        gel_color=gel_hex,
                        static_gobo=gobo_val,
                        position_name=pos_name,
                        function=fn_name,
                        unit_number=unit_num,
                        layer_id=eff_layer_id,
                        layer_name=eff_layer_name,
                        custom=_parse_custom_commands(el),
                        accessories=parent_accessories,
                    )
                )
                for child in sub_children:
                    _walk(child, world_mat, layer_id, layer_name, layer_uuid)
                return

            child_list = el.find("ChildList")
            if child_list is not None:
                for child in child_list:
                    _walk(child, world_mat, layer_id, layer_name, layer_uuid)

        layers_el = root.find(".//Layers")
        if layers_el is not None:
            for layer_el in layers_el.findall("Layer"):
                _walk(layer_el, _IDENTITY, "lighting", "Lighting", "")

        # Optional XY recentering when the MVR origin is far from (0, 0)
        dx, dy = 0.0, 0.0
        if recenter_xy and raw_fixtures:
            cx = sum(f.pos[0] for f in raw_fixtures) / len(raw_fixtures)
            cy = sum(f.pos[1] for f in raw_fixtures) / len(raw_fixtures)
            if math.hypot(cx, cy) > 5.0:
                dx, dy = -cx, -cy

        lighting_pipes_list = _build_truss_pipes(zf, raw_trusses, dx, dy)

        draperies_list: list[dict[str, typing.Any]] = []
        draperies_heights_normalized = 0
        scenery_objs_for_mesh = raw_scene_objs
        if include_scenery and detect_drapery and raw_scene_objs:
            z_samples = [rf.pos[2] for rf in raw_fixtures if rf.pos[2] >= 3.0] + [
                float(p.get("z", 0.0))
                for p in lighting_pipes_list
                if float(p.get("z", 0.0)) >= 3.0
            ]
            if z_samples:
                z_samples.sort()
                ref_trim_z = float(z_samples[int(0.9 * (len(z_samples) - 1))])
            else:
                ref_trim_z = 7.0
            (
                draperies_list,
                scenery_objs_for_mesh,
                draperies_heights_normalized,
            ) = _extract_mvr_draperies(
                zf,
                raw_scene_objs,
                dx,
                dy,
                ref_trim_z=ref_trim_z,
                normalize_heights=normalize_drapery_heights,
            )

        scene_assets_dict: dict[str, typing.Any] = {}
        scene_objects_list: list[dict[str, typing.Any]] = []
        scenery_tris = 0
        scenery_skipped_layers = 0
        scenery_skipped_budget = 0
        if include_scenery and scenery_objs_for_mesh:
            (
                scene_assets_dict,
                scene_objects_list,
                scenery_tris,
                scenery_skipped_layers,
                scenery_skipped_budget,
            ) = _build_mvr_scene_objects(
                zf,
                scenery_objs_for_mesh,
                dx,
                dy,
                max_scenery_triangles,
                skip_annotation_layers=skip_annotation_layers,
                progress=progress,
            )
            if scene_objects_list:
                from olc.files.rigging_detect import (  # pylint: disable=import-outside-toplevel
                    convert_imported_rigging_objects,
                )

                (
                    scene_objects_list,
                    scene_assets_dict,
                    detected_rig_pipes,
                ) = convert_imported_rigging_objects(
                    scene_objects_list, scene_assets_dict
                )
                if detected_rig_pipes:
                    lighting_pipes_list.extend(detected_rig_pipes)

    # Build PlanLayers (built-ins + MVR scenery layers + MVR fixture layers)
    layers_out: list[PlanLayer] = default_plan_layers()
    existing_ids = {layer.id for layer in layers_out}
    active_scenery_layers = [
        str(m.get("layer") or "") for m in scene_objects_list if m.get("layer")
    ]
    next_scenery_order = 21
    for lid in dict.fromkeys(active_scenery_layers):
        if lid and lid not in existing_ids and lid not in used_layers:
            lname, luuid = scenery_layer_meta.get(lid, (lid, ""))
            layers_out.append(
                PlanLayer(
                    id=lid,
                    name=lname,
                    visibility="visible",
                    locked=True,
                    printable=True,
                    opacity=1.0,
                    default_z=0.0,
                    order=next_scenery_order,
                    builtin=False,
                    mvr_uuid=luuid,
                )
            )
            existing_ids.add(lid)
            next_scenery_order += 1
    next_order = 42
    for lid, (lname, luuid) in used_layers.items():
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
                    mvr_uuid=luuid,
                )
            )
            existing_ids.add(lid)
            next_order += 2

    # Resolve multipatch FixtureIDs from parent UUIDs
    fid_by_uuid: dict[str, int] = {
        rf.uuid.lower(): rf.fixture_id
        for rf in raw_fixtures
        if rf.uuid and rf.fixture_id > 0
    }

    # Deduplicate FixtureDefinitions
    unique_fdefs: dict[tuple[str, str], FixtureDefinition] = {}
    for fdef in gdtf_map.values():
        unique_fdefs[(fdef.manufacturer, fdef.model)] = fdef

    fallback_dimmer = create_dimmer_definition()
    devices_dict: dict[int, dict[str, typing.Any]] = {}
    plot_fixtures_list: list[dict[str, typing.Any]] = []
    function_channels: dict[str, list[int]] = {}
    seen_ids: set[int] = set()
    gdtf_embedded_cnt = 0
    gdtf_local_cnt = 0
    gdtf_missing_cnt = 0
    missing_gdtf_specs: set[str] = set()
    duplicate_fixture_ids = 0
    vw_synthetic_normalized = 0
    vw_synthetic_4ch_models: set[str] = set()
    vw_synthetic_0ch_models: set[str] = set()
    vw_synthetic_4ch_warnings: set[str] = set()
    pan_tilt_applied = 0
    zoom_applied = 0

    focus_points_list: list[dict[str, typing.Any]] = []
    for fp_idx, (fp_uid, (fp_name, fp_raw)) in enumerate(focus_points.items(), start=1):
        focus_points_list.append(
            FocusPoint(
                uid=fp_uid,
                name=fp_name or f"FP {fp_idx}",
                x=fp_raw[0] + dx,
                y=fp_raw[1] + dy,
                z=max(0.0, fp_raw[2]),
            ).to_dict()
        )

    for rf in raw_fixtures:
        pos = (rf.pos[0] + dx, rf.pos[1] + dy, max(0.0, rf.pos[2]))
        linked_fp_uid = ""
        if rf.focus_uuid and rf.focus_uuid in focus_points:
            _fp_name, fp_raw = focus_points[rf.focus_uuid]
            focus_pt = (fp_raw[0] + dx, fp_raw[1] + dy, max(0.0, fp_raw[2]))
            linked_fp_uid = rf.focus_uuid
        elif rf.align_dir is not None:
            focus_pt = _focus_from_alignment(pos, rf.world_mat, rf.align_dir)
        elif rf.custom.get("Pan", 0.0) != 0.0 or rf.custom.get("Tilt", 0.0) != 0.0:
            # Vectorworks keeps Pan/Tilt out of the matrix (custom commands only)
            focus_pt = _focus_from_alignment(
                pos,
                rf.world_mat,
                _pan_tilt_local_dir(
                    rf.custom.get("Pan", 0.0), rf.custom.get("Tilt", 0.0)
                ),
            )
            pan_tilt_applied += 1
        else:
            focus_pt = compute_focus_point_from_orientation(pos, rf.ori)

        eff_fid = rf.fixture_id
        is_multipatch = bool(rf.multipatch_uuid)
        if is_multipatch and eff_fid == 0:
            eff_fid = fid_by_uuid.get(rf.multipatch_uuid, 0)

        resolved_fdef, gdtf_src = _resolve_gdtf_definition(
            rf.gdtf_spec, gdtf_map, fixture_library
        )
        if gdtf_src == "embedded":
            gdtf_embedded_cnt += 1
        elif gdtf_src == "local_library":
            gdtf_local_cnt += 1
        else:
            gdtf_missing_cnt += 1
            if rf.gdtf_spec:
                missing_gdtf_specs.add(rf.gdtf_spec)
        fdef = resolved_fdef or fallback_dimmer
        syn_kind = vw_synthetic_kinds.get((fdef.manufacturer, fdef.model))
        if syn_kind is not None:
            if normalize_vw_synthetic_gdtf:
                vw_synthetic_normalized += 1
                if syn_kind == "vw_synthetic_4ch":
                    vw_synthetic_4ch_models.add(fdef.model)
                elif syn_kind == "vw_synthetic_0ch":
                    vw_synthetic_0ch_models.add(fdef.model)
            elif syn_kind == "vw_synthetic_4ch":
                vw_synthetic_4ch_warnings.add(fdef.model)
        mfr = fdef.manufacturer or "Generic"
        model = fdef.model or rf.name
        ftype = getattr(fdef, "fixture_type", FixtureType.DIMMER)
        beam_angle = float(getattr(fdef, "default_beam_angle", 25.0))
        beam_min = getattr(fdef, "beam_angle_min", None)
        beam_max = getattr(fdef, "beam_angle_max", None)
        beam_ratio = float(getattr(fdef, "default_beam_ratio", 1.0))
        flux = getattr(fdef, "luminous_flux", None)
        gdtf_id = str(getattr(fdef, "gdtf_id", "") or "")
        zoom = rf.custom.get("Zoom")
        if zoom is not None and 1.0 <= zoom <= 179.0:
            # The plan's zoom is the real beam angle; GDTF defaults are generic
            if beam_min is not None:
                zoom = max(zoom, float(beam_min))
            if beam_max is not None:
                zoom = min(zoom, float(beam_max))
            beam_angle = zoom
            zoom_applied += 1

        if not is_multipatch and eff_fid > 0 and eff_fid not in seen_ids:
            seen_ids.add(eff_fid)
            channels, mode_name = _build_device_channels(
                fdef, rf.gdtf_mode, rf.universe, rf.address, rf.addresses
            )
            dev_label = rf.name
            if rf.unit_number and rf.name.strip().lower() in ("", "fixture"):
                dev_label = f"{model} #{rf.unit_number}"
            dev = LightingDevice(
                fixture_id=eff_fid,
                label=dev_label,
                fixture_type=ftype,
                channels=channels,
                group=rf.position_name,
                manufacturer=mfr,
                model=model,
                mode_name=mode_name,
                gdtf_id=gdtf_id,
                position=pos,
                focus_point=focus_pt,
                focus_point_uid=linked_fp_uid,
                orientation=rf.ori,
                beam_angle=beam_angle,
                beam_angle_min=beam_min,
                beam_angle_max=beam_max,
                luminous_flux=flux,
                beam_ratio=beam_ratio,
                static_gobo=rf.static_gobo,
                accessories=list(rf.accessories),
                gel=rf.gel_name,
                gel_color=rf.gel_color,
                layer=rf.layer_id,
                mvr_uuid=rf.uuid,
                placed=True,
            )
            devices_dict[eff_fid] = dev.to_dict()
            if rf.function:
                fn_list = function_channels.setdefault(rf.function, [])
                if eff_fid not in fn_list:
                    fn_list.append(eff_fid)
        elif eff_fid > 0 and eff_fid in devices_dict:
            if not is_multipatch:
                duplicate_fixture_ids += 1
            from olc.devices.device import PatchPart  # pylint: disable=import-outside-toplevel

            parent_dict = devices_dict[eff_fid]
            parts_list: list[dict[str, typing.Any]] = parent_dict.setdefault(
                "parts", []
            )
            next_pnum = len(parts_list) + 2
            parent_chs = parent_dict.get("channels") or []
            parent_u = int(parent_chs[0]["universe"]) if parent_chs else 0
            parent_a = int(parent_chs[0]["address"]) if parent_chs else 0
            use_own_addr = (
                rf.universe > 0
                and rf.address > 0
                and not (rf.universe == parent_u and rf.address == parent_a)
            )
            part_label = rf.name
            if rf.unit_number and rf.name.strip().lower() in ("", "fixture"):
                part_label = f"{model} #{rf.unit_number}"
            part_obj = PatchPart(
                part_number=next_pnum,
                universe=rf.universe if use_own_addr else None,
                address=rf.address if use_own_addr else None,
                label=part_label,
                position=pos,
                focus_point=focus_pt,
                focus_point_uid=linked_fp_uid,
                orientation=rf.ori,
                beam_angle=beam_angle,
                beam_ratio=beam_ratio,
                accessories=list(rf.accessories),
                gel=rf.gel_name,
                gel_color=rf.gel_color,
                layer=rf.layer_id,
                mvr_uuid=rf.uuid,
                placed=True,
            )
            parts_list.append(part_obj.to_dict())
        else:
            lbl = f"#{eff_fid} {rf.name}" if eff_fid > 0 else rf.name
            if rf.unit_number and rf.name.strip().lower() in ("", "fixture"):
                lbl = f"{model} #{rf.unit_number}"
            pf = PlotFixture(
                label=lbl,
                manufacturer=mfr,
                model=model,
                mode=rf.gdtf_mode,
                gdtf=gdtf_id,
                fixture_type=ftype.value if hasattr(ftype, "value") else str(ftype),
                position=pos,
                focus_point=focus_pt,
                focus_point_uid=linked_fp_uid,
                orientation=rf.ori,
                beam_angle=beam_angle,
                beam_angle_min=beam_min,
                beam_angle_max=beam_max,
                beam_ratio=beam_ratio,
                static_gobo=rf.static_gobo,
                accessories=list(rf.accessories),
                gel=rf.gel_name,
                gel_color=rf.gel_color,
                layer=rf.layer_id,
                mvr_uuid=rf.uuid,
            )
            plot_fixtures_list.append(pf.to_dict())

    groups_dict: dict[float, dict[str, typing.Any]] = {
        float(idx): {"channels": chs, "label": fn_name}
        for idx, (fn_name, chs) in enumerate(function_channels.items(), start=1)
        if chs
    }

    return {
        "fixture_definitions": [fd.to_dict() for fd in unique_fdefs.values()],
        "plan_layers": [layer.to_dict() for layer in layers_out],
        "devices": devices_dict,
        "groups": groups_dict,
        "plot_fixtures": plot_fixtures_list,
        "lighting_pipes": lighting_pipes_list,
        "draperies": draperies_list,
        "focus_points": focus_points_list,
        "scenery": [],
        "scene_assets": scene_assets_dict,
        "scene_objects": scene_objects_list,
        "protocols": protocol_entries,
        "summary": {
            "total_fixtures": len(raw_fixtures),
            "patched_devices": len(devices_dict),
            "plot_fixtures": len(plot_fixtures_list),
            "group_count": len(groups_dict),
            "gdtf_count": len(unique_fdefs),
            "gdtf_embedded": gdtf_embedded_cnt,
            "gdtf_local": gdtf_local_cnt,
            "gdtf_missing": gdtf_missing_cnt,
            "missing_gdtf_specs": sorted(missing_gdtf_specs),
            "duplicate_fixture_ids": duplicate_fixture_ids,
            "overwrites_applied": overwrites_applied,
            "pan_tilt_applied": pan_tilt_applied,
            "zoom_applied": zoom_applied,
            "protocols": sorted(
                {e["protocol"] for e in protocol_entries if e.get("protocol")}
            ),
            "rdm_fixtures": rdm_fixtures_cnt,
            "layer_count": len(used_layers),
            "lighting_pipes": len(lighting_pipes_list),
            "draperies_detected": len(draperies_list),
            "draperies_heights_normalized": draperies_heights_normalized,
            "scenery_meshes": len(scene_objects_list),
            "scenery_triangles": scenery_tris,
            "scenery_skipped_layers": scenery_skipped_layers,
            "scenery_skipped_budget": scenery_skipped_budget,
            "vw_synthetic_normalized": vw_synthetic_normalized,
            "vw_synthetic_4ch_models": sorted(vw_synthetic_4ch_models),
            "vw_synthetic_0ch_models": sorted(vw_synthetic_0ch_models),
            "vw_synthetic_4ch_warnings": sorted(vw_synthetic_4ch_warnings),
        },
    }


def _device_primary_dmx(dev: LightingDevice) -> tuple[int, int] | None:
    """Return `(universe, address)` of the device's first patched DMX channel."""
    for ch in getattr(dev, "channels", ()) or ():
        u = int(getattr(ch, "universe", 0) or 0)
        a = int(getattr(ch, "address", 0) or 0)
        if u > 0 and a > 0:
            return (u, a)
    return None


def _merge_incoming_parts(
    existing: LightingDevice,
    incoming_parts: list[typing.Any],
    fp_uid_remap: dict[str, str],
) -> None:
    """Merge incoming MVR multipatch/two-fer parts into *existing.parts*."""
    matched_pnums: set[int] = set()
    by_uuid = {
        p.mvr_uuid.lower(): p for p in existing.parts if getattr(p, "mvr_uuid", "")
    }
    for inc_part in incoming_parts:
        if inc_part.focus_point_uid and inc_part.focus_point_uid in fp_uid_remap:
            inc_part.focus_point_uid = fp_uid_remap[inc_part.focus_point_uid]
        p_uid_k = (getattr(inc_part, "mvr_uuid", "") or "").lower()
        ex_part = None
        if p_uid_k:
            cand = by_uuid.get(p_uid_k)
            if cand is not None and cand.part_number not in matched_pnums:
                ex_part = cand
        if (
            ex_part is None
            and inc_part.universe is not None
            and inc_part.address is not None
        ):
            for cand in existing.parts:
                if cand.part_number in matched_pnums:
                    continue
                if (
                    cand.universe == inc_part.universe
                    and cand.address == inc_part.address
                ):
                    c_uid = (getattr(cand, "mvr_uuid", "") or "").lower()
                    if not c_uid or (p_uid_k and c_uid == p_uid_k):
                        ex_part = cand
                        break
        if ex_part is None:
            for cand in existing.parts:
                if cand.part_number in matched_pnums:
                    continue
                if cand.part_number == inc_part.part_number:
                    c_uid = (getattr(cand, "mvr_uuid", "") or "").lower()
                    if not c_uid or (p_uid_k and c_uid == p_uid_k):
                        ex_part = cand
                        break

        if ex_part is not None:
            matched_pnums.add(ex_part.part_number)
            ex_part.position = inc_part.position
            ex_part.placed = True
            ex_part.focus_point = inc_part.focus_point
            if inc_part.focus_point_uid:
                ex_part.focus_point_uid = inc_part.focus_point_uid
            ex_part.orientation = inc_part.orientation
            if inc_part.mvr_uuid and not ex_part.mvr_uuid:
                ex_part.mvr_uuid = inc_part.mvr_uuid
            if inc_part.layer:
                ex_part.layer = inc_part.layer
            if inc_part.gel:
                ex_part.gel = inc_part.gel
            if inc_part.gel_color:
                ex_part.gel_color = inc_part.gel_color
            if inc_part.accessories:
                from olc.devices.device import (  # pylint: disable=import-outside-toplevel
                    normalize_accessories,
                )

                ex_part.accessories = normalize_accessories(
                    list(ex_part.accessories) + list(inc_part.accessories)
                )
            if inc_part.beam_angle and abs(ex_part.beam_angle - 25.0) < 1e-3:
                ex_part.beam_angle = inc_part.beam_angle
            if inc_part.beam_ratio and abs(ex_part.beam_ratio - 1.0) < 1e-3:
                ex_part.beam_ratio = inc_part.beam_ratio
        else:
            next_pnum = max((p.part_number for p in existing.parts), default=1) + 1
            inc_part.part_number = next_pnum
            inc_part.placed = True
            existing.parts.append(inc_part)
            matched_pnums.add(next_pnum)
    existing.parts.sort(key=lambda p: p.part_number)


def _merge_mvr_by_uuid(
    lightshow: LightShow,
    parsed_dict: dict[str, typing.Any],
    include_scenery: bool,
) -> dict[str, typing.Any]:
    """Incrementally merge parsed MVR data into `lightshow`.

    Matches existing console devices in cascade order:
    1. `mvr_uuid` (exact identity across re-exports)
    2. `fixture_id` / channel number (when existing device has no conflicting UUID)
    3. Primary DMX `(universe, address)` (when existing device has no conflicting UUID)

    Preserves cues, palettes, effects, existing groups, DMX patch of existing
    devices, and user layer visibility/lock settings.
    """
    from olc.devices.fixture import (  # pylint: disable=import-outside-toplevel
        FixtureDefinition,
    )
    from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
        Drapery,
        FocusPoint,
    )

    summary = dict(parsed_dict["summary"])

    # 1. Register any new embedded FixtureDefinitions without overwriting existing ones
    flib = getattr(lightshow, "fixture_library", None)
    if flib is not None:
        for fd_dict in parsed_dict.get("fixture_definitions") or ():
            fdef = FixtureDefinition.from_dict(fd_dict)
            try:
                flib.get(fdef.manufacturer, fdef.model)
            except KeyError:
                flib.register(fdef)

    # 2. Merge PlanLayers by mvr_uuid (or id), preserving visibility/locked/opacity
    layers_by_uuid = {
        layer.mvr_uuid.lower(): layer
        for layer in lightshow.plan_layers
        if layer.mvr_uuid
    }
    layers_by_id = {layer.id: layer for layer in lightshow.plan_layers}
    for ldict in parsed_dict.get("plan_layers") or ():
        incoming = PlanLayer.from_dict(ldict)
        uid_k = incoming.mvr_uuid.lower()
        target = (layers_by_uuid.get(uid_k) if uid_k else None) or layers_by_id.get(
            incoming.id
        )
        if target is not None:
            if incoming.mvr_uuid and not target.mvr_uuid:
                target.mvr_uuid = incoming.mvr_uuid
            if not target.builtin and incoming.name:
                target.name = incoming.name
        else:
            lightshow.plan_layers.append(incoming)
            layers_by_id[incoming.id] = incoming
            if uid_k:
                layers_by_uuid[uid_k] = incoming

    # 3. Merge LightingPipes by mvr_uuid
    pipes_by_uuid = {
        p.mvr_uuid.lower(): p for p in lightshow.lighting_pipes if p.mvr_uuid
    }
    updated_pipes = 0
    added_pipes = 0
    for pdict in parsed_dict.get("lighting_pipes") or ():
        incoming = LightingPipe.from_dict(pdict)
        uid_k = incoming.mvr_uuid.lower()
        existing = pipes_by_uuid.get(uid_k) if uid_k else None
        if existing is not None:
            existing.name = incoming.name
            existing.x_min = incoming.x_min
            existing.x_max = incoming.x_max
            existing.y = incoming.y
            existing.z = incoming.z
            existing.y2 = incoming.y2
            existing.z2 = incoming.z2
            existing.layer = incoming.layer
            updated_pipes += 1
        else:
            lightshow.lighting_pipes.append(incoming)
            if uid_k:
                pipes_by_uuid[uid_k] = incoming
            added_pipes += 1

    # 3b. Merge FocusPoints by uid or case-insensitive name
    fps_by_uid = {fp.uid: fp for fp in getattr(lightshow, "focus_points", ())}
    fps_by_name = {
        fp.name.strip().lower(): fp
        for fp in getattr(lightshow, "focus_points", ())
        if fp.name.strip()
    }
    fp_uid_remap: dict[str, str] = {}
    updated_fps = 0
    added_fps = 0
    for fp_dict in parsed_dict.get("focus_points") or ():
        incoming_fp = FocusPoint.from_dict(fp_dict)
        name_k = incoming_fp.name.strip().lower()
        existing_fp = fps_by_uid.get(incoming_fp.uid) or (
            fps_by_name.get(name_k) if name_k else None
        )
        if existing_fp is not None:
            existing_fp.x = incoming_fp.x
            existing_fp.y = incoming_fp.y
            existing_fp.z = incoming_fp.z
            existing_fp.radius = incoming_fp.radius
            if incoming_fp.color:
                existing_fp.color = incoming_fp.color
            if incoming_fp.layer:
                existing_fp.layer = incoming_fp.layer
            if incoming_fp.uid != existing_fp.uid:
                fp_uid_remap[incoming_fp.uid] = existing_fp.uid
            updated_fps += 1
        else:
            lightshow.focus_points.append(incoming_fp)
            fps_by_uid[incoming_fp.uid] = incoming_fp
            if name_k:
                fps_by_name[name_k] = incoming_fp
            added_fps += 1

    # 3c. Merge detected Draperies by (name, kind) without deleting manual draperies
    draps_by_key = {
        (d.name.strip().lower(), d.kind): d
        for d in getattr(lightshow, "draperies", ())
        if d.name.strip()
    }
    updated_draps = 0
    added_draps = 0
    for dr_dict in parsed_dict.get("draperies") or ():
        incoming_dr = Drapery.from_dict(dr_dict)
        dr_key = (incoming_dr.name.strip().lower(), incoming_dr.kind)
        existing_dr = draps_by_key.get(dr_key) if dr_key[0] else None
        if existing_dr is not None:
            existing_dr.x1 = incoming_dr.x1
            existing_dr.y1 = incoming_dr.y1
            existing_dr.x2 = incoming_dr.x2
            existing_dr.y2 = incoming_dr.y2
            existing_dr.z_top = incoming_dr.z_top
            existing_dr.height = incoming_dr.height
            existing_dr.layer = incoming_dr.layer
            updated_draps += 1
        else:
            lightshow.draperies.append(incoming_dr)
            if dr_key[0]:
                draps_by_key[dr_key] = incoming_dr
            added_draps += 1

    # 4. Merge patched LightingDevices: cascade UUID -> channel -> DMX address
    devs_by_uuid = {
        dev.mvr_uuid.lower(): dev
        for dev in lightshow.patch.devices.values()
        if getattr(dev, "mvr_uuid", "")
    }
    devs_by_dmx: dict[tuple[int, int], LightingDevice] = {}
    for dev in lightshow.patch.devices.values():
        dmx_k = _device_primary_dmx(dev)
        if dmx_k is not None and dmx_k not in devs_by_dmx:
            devs_by_dmx[dmx_k] = dev
    matched_dev_ids: set[int] = set()
    seen_mvr_uuids: set[str] = set()
    updated_devices = 0
    updated_by_uuid = 0
    updated_by_channel = 0
    updated_by_dmx = 0
    added_devices = 0
    extra_dup_ids = 0

    for dev_id, dev_dict in (parsed_dict.get("devices") or {}).items():
        incoming = LightingDevice.from_dict(dev_dict)
        if incoming.focus_point_uid and incoming.focus_point_uid in fp_uid_remap:
            incoming.focus_point_uid = fp_uid_remap[incoming.focus_point_uid]
        uid_k = incoming.mvr_uuid.lower()
        if uid_k:
            seen_mvr_uuids.add(uid_k)

        existing: LightingDevice | None = None
        match_kind = ""
        # 1. Exact MVR UUID match
        if uid_k:
            cand = devs_by_uuid.get(uid_k)
            if cand is not None and cand.fixture_id not in matched_dev_ids:
                existing = cand
                match_kind = "uuid"
        # 2. Fallback: match by channel / FixtureID if no conflicting UUID
        if existing is None:
            cand = lightshow.patch.devices.get(int(dev_id))
            if cand is not None and cand.fixture_id not in matched_dev_ids:
                cand_uid = getattr(cand, "mvr_uuid", "").lower()
                if not cand_uid or (uid_k and cand_uid == uid_k):
                    existing = cand
                    match_kind = "channel"
        # 3. Fallback: match by primary DMX (universe, address) if no conflicting UUID
        if existing is None:
            dmx_k = _device_primary_dmx(incoming)
            if dmx_k is not None:
                cand = devs_by_dmx.get(dmx_k)
                if cand is not None and cand.fixture_id not in matched_dev_ids:
                    cand_uid = getattr(cand, "mvr_uuid", "").lower()
                    if not cand_uid or (uid_k and cand_uid == uid_k):
                        existing = cand
                        match_kind = "dmx"

        if existing is not None:
            matched_dev_ids.add(existing.fixture_id)
            existing.position = incoming.position
            existing.placed = True
            existing.focus_point = incoming.focus_point
            if incoming.focus_point_uid:
                existing.focus_point_uid = incoming.focus_point_uid
            existing.orientation = incoming.orientation
            if incoming.mvr_uuid and not getattr(existing, "mvr_uuid", ""):
                existing.mvr_uuid = incoming.mvr_uuid
                devs_by_uuid[uid_k] = existing
            if incoming.layer:
                existing.layer = incoming.layer
            if incoming.group:
                existing.group = incoming.group
            if incoming.gel:
                existing.gel = incoming.gel
            if incoming.gel_color:
                existing.gel_color = incoming.gel_color
            if incoming.static_gobo:
                existing.static_gobo = incoming.static_gobo
            if incoming.accessories:
                from olc.devices.device import (  # pylint: disable=import-outside-toplevel
                    normalize_accessories,
                )

                existing.accessories = normalize_accessories(
                    list(existing.accessories) + list(incoming.accessories)
                )
            if incoming.gdtf_id and not getattr(existing, "gdtf_id", ""):
                existing.gdtf_id = incoming.gdtf_id
            if (
                incoming.beam_angle
                and abs(float(getattr(existing, "beam_angle", 25.0)) - 25.0) < 1e-3
            ):
                existing.beam_angle = incoming.beam_angle
            if (
                incoming.beam_angle_min is not None
                and getattr(existing, "beam_angle_min", None) is None
            ):
                existing.beam_angle_min = incoming.beam_angle_min
            if (
                incoming.beam_angle_max is not None
                and getattr(existing, "beam_angle_max", None) is None
            ):
                existing.beam_angle_max = incoming.beam_angle_max
            if (
                incoming.beam_ratio
                and abs(float(getattr(existing, "beam_ratio", 1.0)) - 1.0) < 1e-3
            ):
                existing.beam_ratio = incoming.beam_ratio
            if incoming.parts:
                _merge_incoming_parts(existing, incoming.parts, fp_uid_remap)
                lightshow.patch.invalidate_cache()
            updated_devices += 1
            if match_kind == "uuid":
                updated_by_uuid += 1
            elif match_kind == "channel":
                updated_by_channel += 1
            elif match_kind == "dmx":
                updated_by_dmx += 1
        elif int(dev_id) not in lightshow.patch.devices:
            lightshow.patch.restore_device(incoming)
            matched_dev_ids.add(incoming.fixture_id)
            if uid_k:
                devs_by_uuid[uid_k] = incoming
            added_devices += 1
        else:
            extra_dup_ids += 1
            lightshow.plot_fixtures.append(
                PlotFixture(
                    label=f"#{dev_id} {incoming.label}",
                    manufacturer=incoming.manufacturer,
                    model=incoming.model,
                    mode=incoming.mode_name,
                    gdtf=incoming.gdtf_id,
                    fixture_type=(
                        incoming.fixture_type.value
                        if hasattr(incoming.fixture_type, "value")
                        else str(incoming.fixture_type)
                    ),
                    position=incoming.position,
                    focus_point=incoming.focus_point,
                    orientation=incoming.orientation,
                    beam_angle=incoming.beam_angle,
                    beam_angle_min=incoming.beam_angle_min,
                    beam_angle_max=incoming.beam_angle_max,
                    beam_ratio=incoming.beam_ratio,
                    static_gobo=incoming.static_gobo,
                    gel=incoming.gel,
                    gel_color=incoming.gel_color,
                    layer=incoming.layer,
                    mvr_uuid=incoming.mvr_uuid,
                )
            )
    if added_devices:
        lightshow.patch.invalidate_cache()

    # 5. Merge PlotFixtures by mvr_uuid
    pf_by_uuid = {
        pf.mvr_uuid.lower(): pf for pf in lightshow.plot_fixtures if pf.mvr_uuid
    }
    updated_pfs = 0
    added_pfs = 0
    for pf_dict in parsed_dict.get("plot_fixtures") or ():
        incoming_pf = PlotFixture.from_dict(pf_dict)
        uid_k = incoming_pf.mvr_uuid.lower()
        if uid_k:
            seen_mvr_uuids.add(uid_k)
        existing_pf = pf_by_uuid.get(uid_k) if uid_k else None
        if existing_pf is not None:
            existing_pf.position = incoming_pf.position
            existing_pf.focus_point = incoming_pf.focus_point
            existing_pf.orientation = incoming_pf.orientation
            if incoming_pf.layer:
                existing_pf.layer = incoming_pf.layer
            if incoming_pf.gel:
                existing_pf.gel = incoming_pf.gel
            if incoming_pf.gel_color:
                existing_pf.gel_color = incoming_pf.gel_color
            if incoming_pf.static_gobo:
                existing_pf.static_gobo = incoming_pf.static_gobo
            updated_pfs += 1
        else:
            lightshow.plot_fixtures.append(incoming_pf)
            if uid_k:
                pf_by_uuid[uid_k] = incoming_pf
            added_pfs += 1

    # 6. Replace scene objects & assets if requested and non-empty
    if include_scenery and parsed_dict.get("scene_objects"):
        from olc.show.scene import SceneObject  # pylint: disable=import-outside-toplevel

        lightshow.scene_assets = dict(parsed_dict.get("scene_assets") or {})
        lightshow.scene_objects = [
            SceneObject.from_dict(d) for d in parsed_dict["scene_objects"]
        ]
        lightshow.scenery = []
    elif include_scenery and parsed_dict.get("scenery"):
        lightshow.scenery = list(parsed_dict["scenery"])

    # Count existing MVR-linked devices that disappeared from the new MVR (kept safely)
    missing_in_mvr = sum(1 for uid_k in devs_by_uuid if uid_k not in seen_mvr_uuids)
    summary["duplicate_fixture_ids"] = (
        int(summary.get("duplicate_fixture_ids", 0)) + extra_dup_ids
    )
    summary["updated_devices"] = updated_devices
    summary["updated_by_uuid"] = updated_by_uuid
    summary["updated_by_channel"] = updated_by_channel
    summary["updated_by_dmx"] = updated_by_dmx
    summary["added_devices"] = added_devices
    summary["updated_plot_fixtures"] = updated_pfs
    summary["added_plot_fixtures"] = added_pfs
    summary["updated_pipes"] = updated_pipes
    summary["added_pipes"] = added_pipes
    summary["updated_focus_points"] = updated_fps
    summary["added_focus_points"] = added_fps
    summary["updated_draperies"] = updated_draps
    summary["added_draperies"] = added_draps
    summary["missing_in_mvr"] = missing_in_mvr
    return summary


def import_mvr_into_lightshow(
    lightshow: LightShow,
    path: str | pathlib.Path,
    recenter_xy: bool = True,
    include_scenery: bool = True,
    max_scenery_triangles: int | None = 45_000,
    skip_annotation_layers: bool = True,
    merge_by_uuid: bool = False,
    detect_drapery: bool = True,
    normalize_drapery_heights: bool = True,
) -> dict[str, typing.Any]:
    """Import or incrementally merge an `.mvr` archive into `lightshow`."""
    from olc.files.parsed_data import ParsedData  # pylint: disable=import-outside-toplevel

    parsed_dict = parse_mvr_archive(
        pathlib.Path(path),
        recenter_xy=recenter_xy,
        include_scenery=include_scenery,
        max_scenery_triangles=max_scenery_triangles,
        skip_annotation_layers=skip_annotation_layers,
        detect_drapery=detect_drapery,
        normalize_drapery_heights=normalize_drapery_heights,
        fixture_library=getattr(lightshow, "fixture_library", None),
    )
    if merge_by_uuid:
        return _merge_mvr_by_uuid(lightshow, parsed_dict, include_scenery)

    pd = ParsedData(lightshow)
    pd.data["fixture_definitions"] = parsed_dict["fixture_definitions"]
    pd.data["plan_layers"] = parsed_dict["plan_layers"]
    pd.data["devices"] = parsed_dict["devices"]
    pd.data["plot_fixtures"] = parsed_dict["plot_fixtures"]
    pd.data["lighting_pipes"] = parsed_dict["lighting_pipes"]
    pd.data["draperies"] = parsed_dict["draperies"]
    pd.data["focus_points"] = parsed_dict.get("focus_points") or []
    pd.data["scenery"] = parsed_dict.get("scenery") or []
    pd.data["scene_assets"] = parsed_dict.get("scene_assets") or {}
    pd.data["scene_objects"] = parsed_dict.get("scene_objects") or []
    # Append MVR Function groups after existing show groups to avoid overwriting them
    raw_groups = parsed_dict.get("groups") or {}
    if raw_groups:
        existing_nums = [int(g.index) for g in lightshow.groups]
        next_grp = (max(existing_nums) if existing_nums else 0) + 1
        shifted: dict[float, dict[str, typing.Any]] = {}
        for _, gdata in sorted(raw_groups.items()):
            shifted[float(next_grp)] = gdata
            next_grp += 1
        pd.data["groups"] = shifted
    pd.import_plan_layers()
    pd.import_lighting_pipes()
    pd.import_draperies()
    pd.import_focus_points()
    pd.import_scenery()
    pd.import_scene_objects()
    pd.import_plot_fixtures()
    pd.import_patch()
    pd.import_groups()
    return dict(parsed_dict["summary"])


def update_mvr_in_lightshow(
    lightshow: LightShow,
    path: str | pathlib.Path,
    recenter_xy: bool = True,
    include_scenery: bool = True,
    max_scenery_triangles: int | None = 45_000,
    skip_annotation_layers: bool = True,
) -> dict[str, typing.Any]:
    """Incrementally update `lightshow` from a revised `.mvr` by `mvr_uuid`."""
    return import_mvr_into_lightshow(
        lightshow,
        path,
        recenter_xy=recenter_xy,
        include_scenery=include_scenery,
        max_scenery_triangles=max_scenery_triangles,
        skip_annotation_layers=skip_annotation_layers,
        merge_by_uuid=True,
    )


def format_mvr_summary(
    summary: dict[str, typing.Any],
) -> tuple[str, str, bool]:
    """Format an MVR import summary into `(title, body, has_warnings)` for the UI."""
    missing_specs = list(summary.get("missing_gdtf_specs") or ())
    gdtf_missing = int(summary.get("gdtf_missing") or 0)
    dup_ids = int(summary.get("duplicate_fixture_ids") or 0)
    missing_in_mvr = int(summary.get("missing_in_mvr") or 0)
    skipped_layers = int(summary.get("scenery_skipped_layers") or 0)
    skipped_budget = int(summary.get("scenery_skipped_budget") or 0)
    vw_normalized = int(summary.get("vw_synthetic_normalized") or 0)
    vw_4ch_models = list(summary.get("vw_synthetic_4ch_models") or ())
    vw_0ch_models = list(summary.get("vw_synthetic_0ch_models") or ())
    vw_4ch_warnings = list(summary.get("vw_synthetic_4ch_warnings") or ())
    has_warnings = bool(
        gdtf_missing > 0
        or missing_specs
        or dup_ids > 0
        or missing_in_mvr > 0
        or skipped_budget > 0
        or vw_4ch_warnings
    )

    title = (
        "MVR Import Completed with Warnings" if has_warnings else "MVR Import Completed"
    )
    lines = [
        (
            f"Fixtures: {summary.get('patched_devices', 0)} patched, "
            f"{summary.get('plot_fixtures', 0)} plot-only "
            f"({summary.get('total_fixtures', 0)} total)"
        ),
        (
            f"Groups / Layers / Pipes: {summary.get('group_count', 0)} groups, "
            f"{summary.get('layer_count', 0)} layers, "
            f"{summary.get('lighting_pipes', 0)} pipes"
        ),
        (
            f"Scenery: {summary.get('scenery_meshes', 0)} meshes "
            f"({summary.get('scenery_triangles', 0)} triangles)"
        ),
        (
            f"GDTF: {summary.get('gdtf_embedded', 0)} embedded, "
            f"{summary.get('gdtf_local', 0)} local, "
            f"{gdtf_missing} missing"
        ),
    ]
    if skipped_layers > 0:
        lines.append(
            f"Scenery filter: {skipped_layers} annotation-layer object(s) skipped"
        )
    drap_cnt = int(summary.get("draperies_detected") or 0)
    drap_norm = int(summary.get("draperies_heights_normalized") or 0)
    if drap_cnt > 0:
        norm_suffix = (
            f" ({drap_norm} anomalous height(s) normalized)" if drap_norm > 0 else ""
        )
        lines.append(f"Drapery: {drap_cnt} editable object(s) extracted{norm_suffix}")
    if skipped_budget > 0:
        lines.append(
            f"Warning: {skipped_budget} scenery object(s) skipped "
            "(triangle budget exceeded)"
        )
    protocols = list(summary.get("protocols") or ())
    rdm_cnt = int(summary.get("rdm_fixtures") or 0)
    if protocols or rdm_cnt:
        plist = ", ".join(protocols) if protocols else "—"
        lines.append(f"Protocols: {plist} ({rdm_cnt} RDM)")
    overwrites = int(summary.get("overwrites_applied") or 0)
    if overwrites > 0:
        lines.append(f"Overwrites applied: {overwrites}")
    pan_tilt = int(summary.get("pan_tilt_applied") or 0)
    zoom_cnt = int(summary.get("zoom_applied") or 0)
    if pan_tilt > 0 or zoom_cnt > 0:
        lines.append(
            f"Custom commands: {pan_tilt} pan/tilt aim(s), {zoom_cnt} zoom(s) applied"
        )
    if "updated_devices" in summary or "added_devices" in summary:
        by_uuid = int(summary.get("updated_by_uuid") or 0)
        by_ch = int(summary.get("updated_by_channel") or 0)
        by_dmx = int(summary.get("updated_by_dmx") or 0)
        breakdown_parts = []
        if by_uuid:
            breakdown_parts.append(f"{by_uuid} UUID")
        if by_ch:
            breakdown_parts.append(f"{by_ch} channel")
        if by_dmx:
            breakdown_parts.append(f"{by_dmx} DMX")
        breakdown = f" ({', '.join(breakdown_parts)})" if breakdown_parts else ""
        lines.append(
            f"Patch merge: {summary.get('updated_devices', 0)} updated{breakdown}, "
            f"{summary.get('added_devices', 0)} added, "
            f"{missing_in_mvr} missing in MVR"
        )
    if dup_ids > 0:
        lines.append(f"Warning: {dup_ids} duplicate FixtureID(s) imported as plot-only")
    if vw_normalized > 0:
        parts: list[str] = []
        if vw_4ch_models:
            parts.append(f"4ch: {', '.join(vw_4ch_models[:4])}")
        if vw_0ch_models:
            parts.append(f"0ch: {len(vw_0ch_models)} model(s)")
        detail = f" ({'; '.join(parts)})" if parts else ""
        lines.append(
            f"Vectorworks synthetic GDTF normalized: "
            f"{vw_normalized} fixture(s) → 1ch Dimmer{detail}"
        )
    if vw_4ch_warnings:
        preview = ", ".join(vw_4ch_warnings[:4])
        if len(vw_4ch_warnings) > 4:
            preview += f" (+{len(vw_4ch_warnings) - 4} more)"
        lines.append(
            f"Warning: synthetic 4ch Vectorworks GDTF detected ({preview}) "
            "— consider enabling normalization"
        )
    if missing_specs:
        preview = ", ".join(missing_specs[:6])
        if len(missing_specs) > 6:
            preview += f" (+{len(missing_specs) - 6} more)"
        lines.append(f"Missing GDTF specs: {preview}")

    return title, "\n".join(lines), has_warnings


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
        flib = getattr(self.imported.data.lightshow, "fixture_library", None)
        actions = self.imported.actions
        include_scenery = bool(actions.get("mvr_include_scenery", True))
        recenter_xy = bool(actions.get("mvr_recenter_xy", True))
        skip_annotation_layers = bool(actions.get("mvr_skip_annotation_layers", True))
        normalize_vw = bool(actions.get("mvr_normalize_vw_synthetic_gdtf", True))
        detect_drapery = bool(actions.get("mvr_detect_drapery", True))
        normalize_drap_h = bool(actions.get("mvr_normalize_drapery_heights", True))
        raw_budget = actions.get("mvr_max_scenery_triangles", 45_000)
        max_scenery_triangles: int | None = (
            None if raw_budget is None else int(raw_budget)
        )
        progress = actions.get("progress")
        parsed = parse_mvr_archive(
            path,
            recenter_xy=recenter_xy,
            include_scenery=include_scenery,
            max_scenery_triangles=max_scenery_triangles,
            skip_annotation_layers=skip_annotation_layers,
            normalize_vw_synthetic_gdtf=normalize_vw,
            detect_drapery=detect_drapery,
            normalize_drapery_heights=normalize_drap_h,
            fixture_library=flib,
            progress=progress,
        )
        data = self.imported.data.data
        data["fixture_definitions"] = parsed["fixture_definitions"]
        data["plan_layers"] = parsed["plan_layers"]
        data["devices"] = parsed["devices"]
        data["groups"] = parsed["groups"]
        data["plot_fixtures"] = parsed["plot_fixtures"]
        data["lighting_pipes"] = parsed["lighting_pipes"]
        data["draperies"] = parsed["draperies"]
        data["focus_points"] = parsed.get("focus_points") or []
        data["scenery"] = parsed["scenery"]
        data["scene_assets"] = parsed.get("scene_assets") or {}
        data["scene_objects"] = parsed.get("scene_objects") or []
        data["mvr_summary"] = parsed["summary"]
        self.imported.data.clean()
        if auto_import:
            self.imported.do_import()
