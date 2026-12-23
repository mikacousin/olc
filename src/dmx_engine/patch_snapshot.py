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
"""Serve the current patch to external viewers (e.g. olc-viz) over ZeroMQ.

The DMX monitor stream announces the current ``patch_version`` in the metadata
of every frame. A viewer that sees a new version asks for a full snapshot on a
REQ/REP socket. A patch is a few kB and changes rarely, so a full snapshot is
simpler and more robust than a stream of deltas.

Wire format (reply to a request ``b"patch"``)::

    {"version": 12,
     "devices": [{"id": 101, "label": "...", "manufacturer": "...",
                  "model": "...", "mode": "...", "gdtf": "...",
                  "universe": 2, "address": 17, "footprint": 24}]}

This module only depends on the standard library and (lazily) on pyzmq.
"""

from __future__ import annotations

import hashlib
import json
import struct
import threading
from collections.abc import Callable, Iterable, Mapping
from typing import Any

SNAPSHOT_REQUEST = b"patch"
VIRTUAL_VIZ_UNIVERSE_BASE = 60001
_POLL_MS = 200
_DEFAULT_STAGE: dict[str, Any] = {
    "width": 12.0,
    "depth": 10.0,
    "color": "#222226",
    "grid_spacing": 1.0,
    "fog_density": 0.35,
    "enabled": True,
}


def _enum_value(val: object, default: str = "generic") -> str:
    enum_val = getattr(val, "value", None)
    if enum_val is not None:
        return str(enum_val)
    return str(val) if val else default


def _vec3_list(val: object, default: tuple[float, float, float]) -> list[float]:
    if isinstance(val, (list, tuple)) and len(val) == 3:
        return [float(val[0]), float(val[1]), float(val[2])]
    return [default[0], default[1], default[2]]


def _channel_row(
    ch: Any,  # noqa: ANN401
    *,
    universe_override: int | None = None,
    address_override: int | None = None,
) -> dict[str, Any]:
    u_val = universe_override if universe_override is not None else ch.universe
    a_val = address_override if address_override is not None else ch.address
    row: dict[str, Any] = {
        "type": _enum_value(getattr(ch, "channel_type", None), "generic"),
        "universe": int(u_val),
        "address": int(a_val),
    }
    lbl = getattr(ch, "label", "")
    if lbl:
        row["label"] = str(lbl)
    if getattr(ch, "fine", False):
        row["fine"] = True
    if getattr(ch, "ultra_fine", False):
        row["ultra_fine"] = True
    def_val = getattr(ch, "default_value", None)
    if def_val is not None and (int(def_val) & 0xFF) != 0:
        row["default_value"] = int(def_val) & 0xFF
    pmin = getattr(ch, "physical_min", None)
    pmax = getattr(ch, "physical_max", None)
    if pmin is not None and pmax is not None:
        pmin_f, pmax_f = float(pmin), float(pmax)
        # olc-viz simulates the physical fixture on the DMX wire: send canonical
        # mechanical Pan/Tilt limits so patch Invert Pan/Tilt visibly inverts the beam.
        if row["type"] in ("pan", "tilt") and pmin_f > pmax_f:
            pmin_f, pmax_f = pmax_f, pmin_f
        if (pmin_f, pmax_f) != (0.0, 1.0):
            row["physical_min"] = pmin_f
            row["physical_max"] = pmax_f
    ranges = getattr(ch, "ranges", None)
    if ranges:
        row_ranges: list[dict[str, Any]] = []
        for r in ranges:
            r_dict: dict[str, Any] = {
                "label": str(r.label),
                "min": int(r.value_min),
                "max": int(r.value_max),
            }
            if getattr(r, "gobo_id", ""):
                r_dict["gobo_id"] = str(r.gobo_id)
            r_pmin = getattr(r, "physical_min", None)
            r_pmax = getattr(r, "physical_max", None)
            if (
                r_pmin is not None
                and r_pmax is not None
                and (r_pmin, r_pmax) != (0.0, 1.0)
            ):
                r_dict["physical_min"] = float(r_pmin)
                r_dict["physical_max"] = float(r_pmax)
            row_ranges.append(r_dict)
        row["ranges"] = row_ranges
    return row


def _device_is_patched(device: Any) -> bool:  # noqa: ANN401
    is_patched = getattr(device, "is_patched", None)
    if is_patched is not None:
        return bool(is_patched)
    return bool(getattr(device, "channels", ()))


def allocate_virtual_viz_patch(
    devices: Iterable[Any],
) -> tuple[
    dict[int, tuple[int, int, list[tuple[Any, int, int]]]],
    list[int],
]:
    """Deterministically pack unpatched devices with channels into 60001+ universes."""
    unpatched = sorted(
        (
            d
            for d in devices
            if not _device_is_patched(d) and getattr(d, "channels", None)
        ),
        key=lambda d: int(getattr(d, "fixture_id", 0)),
    )
    alloc_by_dev_id: dict[int, tuple[int, int, list[tuple[Any, int, int]]]] = {}
    virtual_universes: list[int] = []
    if not unpatched:
        return alloc_by_dev_id, virtual_universes

    cur_univ = VIRTUAL_VIZ_UNIVERSE_BASE
    cur_addr = 1
    for dev in unpatched:
        ch_list = list(getattr(dev, "channels", ()))
        footprint = len(ch_list)
        if footprint == 0 or footprint > 512:
            continue
        if cur_addr + footprint - 1 > 512:
            cur_univ += 1
            cur_addr = 1
        if cur_univ > 65535:
            break
        if cur_univ not in virtual_universes:
            virtual_universes.append(cur_univ)
        start_addr = cur_addr
        ch_alloc: list[tuple[Any, int, int]] = []
        for offset, ch in enumerate(ch_list):
            ch_alloc.append((ch, cur_univ, start_addr + offset))
        alloc_by_dev_id[int(dev.fixture_id)] = (cur_univ, start_addr, ch_alloc)
        cur_addr += footprint
    return alloc_by_dev_id, virtual_universes


def _device_row(
    device: Any,  # noqa: ANN401
    virtual_alloc: tuple[int, int, list[tuple[Any, int, int]]] | None = None,
) -> dict[str, Any]:
    """Describe one LightingDevice for the snapshot."""
    channels = list(getattr(device, "channels", []))
    is_virtual = False
    if virtual_alloc is not None:
        universe, address, ch_alloc = virtual_alloc
        footprint = len(ch_alloc)
        is_virtual = True
        channel_rows = [
            _channel_row(ch, universe_override=cu, address_override=ca)
            for ch, cu, ca in ch_alloc
        ]
    elif _device_is_patched(device):
        universe = device.universe
        address = device.address
        addresses = [
            ch.address
            for ch in channels
            if getattr(ch, "is_patched", True) and ch.universe == universe
        ]
        footprint = (max(addresses) - min(addresses) + 1) if addresses else 0
        channel_rows = [_channel_row(ch) for ch in channels]
    else:
        universe = 0
        address = 0
        footprint = 0
        channel_rows = [_channel_row(ch) for ch in channels]
    row: dict[str, Any] = {
        "id": device.fixture_id,
        "label": device.label,
        "manufacturer": device.manufacturer,
        "model": device.model,
        "mode": device.mode_name,
        "gdtf": device.gdtf_id,
        "fixture_type": _enum_value(getattr(device, "fixture_type", None), "generic"),
        "universe": universe,
        "address": address,
        "footprint": footprint,
        "position": _vec3_list(getattr(device, "position", None), (0.0, 0.0, 4.0)),
        "placed": bool(getattr(device, "placed", False)),
        "focus_point": _vec3_list(
            getattr(device, "focus_point", None), (0.0, 0.0, 0.0)
        ),
        "orientation": _vec3_list(
            getattr(device, "orientation", None), (0.0, 0.0, 0.0)
        ),
        "beam_angle": float(getattr(device, "beam_angle", 25.0)),
        "beam_ratio": float(getattr(device, "beam_ratio", 1.0)),
        "beam_rotation": float(getattr(device, "beam_rotation", 0.0)),
        "static_gobo": str(getattr(device, "static_gobo", "")),
        "gel": str(getattr(device, "gel", "")),
        "gel_color": str(
            getattr(device, "effective_gel_color", "")
            or getattr(device, "gel_color", "")
        ),
        "channels": channel_rows,
    }
    if is_virtual:
        row["virtual_patch"] = True
    bmin = getattr(device, "beam_angle_min", None)
    bmax = getattr(device, "beam_angle_max", None)
    if bmin is not None:
        row["beam_angle_min"] = float(bmin)
    if bmax is not None:
        row["beam_angle_max"] = float(bmax)
    flux = getattr(device, "luminous_flux", None)
    if flux is not None:
        row["luminous_flux"] = float(flux)
    shutters = getattr(device, "shutters", None)
    if shutters is not None:
        row["shutters"] = shutters
    sg_rot = float(getattr(device, "static_gobo_rotation", 0.0) or 0.0)
    if abs(sg_rot) > 1e-3:
        row["static_gobo_rotation"] = sg_rot
    s_iris = float(getattr(device, "static_iris", 100.0))
    if s_iris < 99.9:
        row["static_iris"] = s_iris
    b_soft = float(getattr(device, "beam_softness", 0.0) or 0.0)
    if b_soft > 1e-3:
        row["beam_softness"] = b_soft
    accs = list(getattr(device, "accessories", []) or [])
    if accs:
        row["accessories"] = accs
    layer = str(getattr(device, "layer", "") or "")
    if layer:
        row["layer"] = layer
    fp_uid = str(getattr(device, "focus_point_uid", "") or "")
    if fp_uid:
        row["focus_point_uid"] = fp_uid
    notes = str(getattr(device, "notes", "") or "")
    if notes:
        row["notes"] = notes
    return row


def _device_part_row(
    device: Any,  # noqa: ANN401
    part: Any,  # noqa: ANN401
    primary_row: dict[str, Any],
) -> dict[str, Any]:
    """Describe one additional PatchPart (>= 2) of a LightingDevice for the snapshot."""
    is_two_fer = part.is_two_fer(device.universe, device.address)
    if is_two_fer or part.universe is None or part.address is None:
        universe = int(primary_row.get("universe", 0))
        address = int(primary_row.get("address", 0))
        footprint = int(primary_row.get("footprint", 0))
        channel_rows = list(primary_row.get("channels", ()))
        is_virtual = bool(primary_row.get("virtual_patch", False))
    else:
        universe = int(part.universe)
        address = int(part.address)
        channels = list(getattr(device, "channels", []))
        patched_chs = [ch for ch in channels if getattr(ch, "is_patched", True)]
        base_addr = min((ch.address for ch in patched_chs), default=1)
        channel_rows = [
            _channel_row(
                ch,
                universe_override=universe,
                address_override=address + (ch.address - base_addr),
            )
            for ch in patched_chs
        ]
        footprint = len(channel_rows)
        is_virtual = False

    row: dict[str, Any] = {
        "id": device.fixture_id,
        "part": int(part.part_number),
        "label": str(part.label or device.label),
        "manufacturer": device.manufacturer,
        "model": device.model,
        "mode": device.mode_name,
        "gdtf": device.gdtf_id,
        "fixture_type": _enum_value(getattr(device, "fixture_type", None), "generic"),
        "universe": universe,
        "address": address,
        "footprint": footprint,
        "position": _vec3_list(getattr(part, "position", None), (0.0, 0.0, 4.0)),
        "placed": bool(getattr(part, "placed", False)),
        "focus_point": _vec3_list(getattr(part, "focus_point", None), (0.0, 0.0, 0.0)),
        "orientation": _vec3_list(getattr(part, "orientation", None), (0.0, 0.0, 0.0)),
        "beam_angle": float(getattr(part, "beam_angle", device.beam_angle)),
        "beam_ratio": float(getattr(part, "beam_ratio", device.beam_ratio)),
        "beam_rotation": float(getattr(part, "beam_rotation", device.beam_rotation)),
        "static_gobo": str(
            getattr(part, "static_gobo", "") or getattr(device, "static_gobo", "")
        ),
        "gel": str(getattr(part, "gel", "")),
        "gel_color": str(
            getattr(part, "effective_gel_color", "") or getattr(part, "gel_color", "")
        ),
        "channels": channel_rows,
    }
    if is_virtual:
        row["virtual_patch"] = True
    for k in ("beam_angle_min", "beam_angle_max", "luminous_flux"):
        if k in primary_row:
            row[k] = primary_row[k]
    shutters = getattr(part, "shutters", None)
    if shutters is not None:
        row["shutters"] = shutters
    sg_rot = float(getattr(part, "static_gobo_rotation", 0.0) or 0.0)
    if abs(sg_rot) > 1e-3:
        row["static_gobo_rotation"] = sg_rot
    s_iris = float(getattr(part, "static_iris", 100.0))
    if s_iris < 99.9:
        row["static_iris"] = s_iris
    b_soft = float(getattr(part, "beam_softness", 0.0) or 0.0)
    if b_soft > 1e-3:
        row["beam_softness"] = b_soft
    accs = list(getattr(part, "accessories", []) or [])
    if accs:
        row["accessories"] = accs
    layer = str(getattr(part, "layer", "") or "")
    if layer:
        row["layer"] = layer
    fp_uid = str(getattr(part, "focus_point_uid", "") or "")
    if fp_uid:
        row["focus_point_uid"] = fp_uid
    notes = str(getattr(part, "notes", "") or "")
    if notes:
        row["notes"] = notes
    return row


def _stage_dict(stage: object) -> dict[str, Any]:
    to_dict = getattr(stage, "to_dict", None)
    if callable(to_dict):
        return dict(to_dict())
    if isinstance(stage, dict):
        return {**_DEFAULT_STAGE, **stage}
    return dict(_DEFAULT_STAGE)


def _plot_fixture_row(pf: Any) -> dict[str, Any]:  # noqa: ANN401
    row = pf.to_dict() if hasattr(pf, "to_dict") else dict(pf)
    if not row.get("gel_color") and row.get("gel"):
        from olc.devices.color_pick.gels import (  # pylint: disable=import-outside-toplevel
            resolve_gel_hex,
        )

        row["gel_color"] = resolve_gel_hex(str(row["gel"]))
    return row


def _catalog_row(fdef: Any) -> dict[str, Any]:  # noqa: ANN401
    modes = getattr(fdef, "dmx_modes", ()) or ()
    default_mode = str(modes[0].name) if modes else ""
    ftype = getattr(fdef, "fixture_type", None)
    ftype_str = str(ftype.value) if hasattr(ftype, "value") else str(ftype or "dimmer")
    row_cat: dict[str, Any] = {
        "manufacturer": str(getattr(fdef, "manufacturer", "")),
        "model": str(getattr(fdef, "model", "")),
        "mode": default_mode,
        "fixture_type": ftype_str,
        "beam_angle": float(getattr(fdef, "default_beam_angle", 25.0)),
        "beam_ratio": float(getattr(fdef, "default_beam_ratio", 1.0)),
        "gdtf": str(getattr(fdef, "gdtf_id", "") or ""),
    }
    bmin = getattr(fdef, "beam_angle_min", None)
    bmax = getattr(fdef, "beam_angle_max", None)
    if bmin is not None:
        row_cat["beam_angle_min"] = float(bmin)
    if bmax is not None:
        row_cat["beam_angle_max"] = float(bmax)
    return row_cat


def build_snapshot(
    devices: Iterable[Any],
    version: int,
    stage: object = None,
    scenery_count: int = 0,
    plot_fixtures: Iterable[Any] = (),
    catalog: Iterable[Any] = (),
    lighting_pipes: Iterable[Any] = (),
    draperies: Iterable[Any] = (),
    focus_points: Iterable[Any] = (),
    annotations: Iterable[Any] = (),
    plan_layers: Iterable[Any] = (),
    plan_underlays: Iterable[Any] = (),
    scene_objects: Iterable[Any] = (),
    scene_assets: Mapping[str, Any] | None = None,
) -> bytes:
    """Serialize patched and virtual-preview devices into snapshot JSON (UTF-8)."""
    dev_list = list(devices)
    alloc_by_dev_id, _virt_univs = allocate_virtual_viz_patch(dev_list)
    rows: list[dict[str, Any]] = []
    for d in dev_list:
        primary = _device_row(d, alloc_by_dev_id.get(int(d.fixture_id)))
        rows.append(primary)
        for part in getattr(d, "parts", ()) or ():
            rows.append(_device_part_row(d, part, primary))
    rows.sort(key=lambda r: (r["id"], int(r.get("part", 1))))
    payload: dict[str, Any] = {
        "version": version,
        "stage": _stage_dict(stage),
        "devices": rows,
    }
    if scenery_count > 0:
        payload["scenery_count"] = int(scenery_count)
    plot_rows = [_plot_fixture_row(pf) for pf in plot_fixtures]
    if plot_rows:
        payload["plot_fixtures"] = plot_rows
    pipe_rows = [
        p.to_dict() if hasattr(p, "to_dict") else dict(p) for p in lighting_pipes
    ]
    if pipe_rows:
        payload["lighting_pipes"] = pipe_rows
    drapery_rows = [
        d.to_dict() if hasattr(d, "to_dict") else dict(d) for d in draperies
    ]
    if drapery_rows:
        payload["draperies"] = drapery_rows
    fp_rows = [
        fp.to_dict() if hasattr(fp, "to_dict") else dict(fp) for fp in focus_points
    ]
    if fp_rows:
        payload["focus_points"] = fp_rows
    ann_rows = [a.to_dict() if hasattr(a, "to_dict") else dict(a) for a in annotations]
    if ann_rows:
        payload["annotations"] = ann_rows
    layer_rows = [
        layer.to_dict() if hasattr(layer, "to_dict") else dict(layer)
        for layer in plan_layers
    ]
    if layer_rows:
        payload["layers"] = layer_rows
    underlay_rows: list[dict[str, Any]] = []
    for ul in plan_underlays:
        to_dict = getattr(ul, "to_dict", None)
        ul_dict: dict[str, Any] | None = None
        if callable(to_dict):
            raw_ul = to_dict()
            if isinstance(raw_ul, dict):
                ul_dict = dict(raw_ul)
        elif isinstance(ul, dict):
            ul_dict = dict(ul)
        if ul_dict and ul_dict.get("path"):
            underlay_rows.append(ul_dict)
    if underlay_rows:
        payload["underlays"] = underlay_rows
    cat_rows = [_catalog_row(fdef) for fdef in catalog]
    if cat_rows:
        payload["catalog"] = cat_rows
    scene_rows = [
        o.to_dict() if hasattr(o, "to_dict") else dict(o) for o in scene_objects
    ]
    if scene_rows:
        payload["scene_objects"] = scene_rows
    if scene_assets:
        payload["scene_assets_count"] = len(scene_assets)
        payload["scene_assets_hash"] = _scene_assets_hash(scene_assets)
    return json.dumps(payload).encode("utf-8")


def _scene_assets_hash(assets: Mapping[str, Any]) -> str:
    """Return a short deterministic digest for *assets*."""
    h = hashlib.sha1()
    for aid in sorted(assets.keys()):
        a = assets[aid]
        h.update(str(aid).encode("utf-8"))
        h.update(
            struct.pack(
                "<III",
                len(getattr(a, "vertices", ())),
                len(getattr(a, "normals", ())),
                len(getattr(a, "indices", ())),
            )
        )
    return h.hexdigest()[:16]


class PatchSnapshotServer:
    """Answer patch snapshot requests from a background thread.

    ``update()`` is called from the thread that owns the PatchManager: it
    builds the snapshot there and swaps it atomically. The serving thread
    only reads the cached bytes, so it never touches the live patch.
    """

    def __init__(
        self,
        port: int,
        host: str = "127.0.0.1",
        on_command: Callable[[dict[str, Any]], dict[str, Any] | bytes] | None = None,
    ) -> None:
        self._endpoint = f"tcp://{host}:{port}"
        self._snapshot: tuple[int, bytes] = (0, build_snapshot([], 0))
        self._virtual_routing: tuple[list[tuple[Any, Any, int, int]], list[int]] = (
            [],
            [],
        )
        self._next_version = 1
        self._on_command = on_command
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._ready = threading.Event()
        self._error: Exception | None = None

    @property
    def virtual_routes(self) -> tuple[list[tuple[Any, Any, int, int]], list[int]]:
        """Return ``(routes, virtual_universes)`` for unpatched preview frames."""
        return self._virtual_routing

    def set_command_handler(
        self, handler: Callable[[dict[str, Any]], dict[str, Any] | bytes] | None
    ) -> None:
        """Register or clear the callback invoked for JSON commands."""
        self._on_command = handler

    @property
    def version(self) -> int:
        """Version of the snapshot currently served (0 = nothing published)."""
        return self._snapshot[0]

    def update(
        self,
        devices: Iterable[Any],
        stage: object = None,
        scenery_count: int = 0,
        plot_fixtures: Iterable[Any] = (),
        catalog: Iterable[Any] = (),
        lighting_pipes: Iterable[Any] = (),
        draperies: Iterable[Any] = (),
        focus_points: Iterable[Any] = (),
        annotations: Iterable[Any] = (),
        plan_layers: Iterable[Any] = (),
        plan_underlays: Iterable[Any] = (),
        scene_objects: Iterable[Any] = (),
        scene_assets: Mapping[str, Any] | None = None,
    ) -> int:
        """Rebuild the snapshot from current devices and stage; return version."""
        dev_list = list(devices)
        alloc_by_dev_id, virt_univs = allocate_virtual_viz_patch(dev_list)
        routes: list[tuple[Any, Any, int, int]] = []
        dev_by_id = {int(d.fixture_id): d for d in dev_list}
        for dev_id in sorted(alloc_by_dev_id):
            dev = dev_by_id[dev_id]
            _, _, ch_alloc = alloc_by_dev_id[dev_id]
            for ch, vu, va in ch_alloc:
                routes.append((dev, ch, vu, va - 1))
        version = self._next_version
        self._next_version += 1
        self._virtual_routing = (routes, virt_univs)
        self._snapshot = (
            version,
            build_snapshot(
                dev_list,
                version,
                stage=stage,
                scenery_count=scenery_count,
                plot_fixtures=plot_fixtures,
                catalog=catalog,
                lighting_pipes=lighting_pipes,
                draperies=draperies,
                focus_points=focus_points,
                annotations=annotations,
                plan_layers=plan_layers,
                plan_underlays=plan_underlays,
                scene_objects=scene_objects,
                scene_assets=scene_assets,
            ),
        )
        return version

    def start(self, timeout: float = 2.0) -> None:
        """Bind the REP socket and start serving. Raises if the bind fails."""
        if self._thread is not None:
            return
        self._stop.clear()
        self._ready.clear()
        self._error = None
        self._thread = threading.Thread(
            target=self._serve, name="PatchSnapshot", daemon=True
        )
        self._thread.start()
        if not self._ready.wait(timeout):
            raise TimeoutError("patch snapshot server did not start")
        if self._error is not None:
            self._thread = None
            raise self._error

    def stop(self) -> None:
        """Stop serving and release the port."""
        self._stop.set()
        if self._thread is not None:
            self._thread.join(timeout=2.0)
            self._thread = None

    def _handle_request(self, request: bytes) -> bytes:
        if request == SNAPSHOT_REQUEST:
            return self._snapshot[1]
        try:
            payload = json.loads(request.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            return b"{}"
        if not isinstance(payload, dict):
            return b"{}"
        if payload.get("cmd") == "patch":
            return self._snapshot[1]
        handler = self._on_command
        if handler is None:
            return b"{}"
        try:
            reply = handler(payload)
        except Exception as err:  # pylint: disable=broad-exception-caught
            reply = {"ok": False, "error": str(err)}
        if isinstance(reply, bytes):
            return reply
        return json.dumps(reply).encode("utf-8")

    def _serve(self) -> None:
        import zmq  # pylint: disable=import-outside-toplevel

        ctx = zmq.Context()
        sock = ctx.socket(zmq.REP)
        sock.setsockopt(zmq.LINGER, 0)
        try:
            sock.bind(self._endpoint)
        except zmq.ZMQError as err:
            self._error = err
            self._ready.set()
            sock.close()
            ctx.term()
            return
        self._ready.set()
        try:
            while not self._stop.is_set():
                if not sock.poll(_POLL_MS):
                    continue
                request = sock.recv()
                sock.send(self._handle_request(request))
        finally:
            sock.close()
            ctx.term()
