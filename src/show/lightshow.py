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
from __future__ import annotations

import os
import typing
import uuid
from dataclasses import dataclass, field

from olc.define import DEFAULT_UNIVERSES
from olc.devices.builtin import populate_builtin_library
from olc.devices.gobo import GoboLibrary
from olc.dmx_engine.universe_config import UniverseMap, default_universe_map
from olc.show.cue import CueEditor
from olc.show.curve import Curves
from olc.show.effect import EffectDefinition, EffectManager
from olc.show.fader_bank import FaderBank
from olc.show.group import Groups
from olc.show.independent import Independents
from olc.show.palette import Palette, PaletteCategory, PaletteManager
from olc.show.park import ParkManager
from olc.show.patch import PatchManager
from olc.show.scene import SceneAsset, SceneObject
from olc.show.sequence import Sequence

if typing.TYPE_CHECKING:
    import olc.show.lightshow
    from olc.core.app import CoreApplication
    from olc.devices.fixture import FixtureLibrary
    from olc.show.cue import Cue
    from olc.show.group import Group


class ShowFile:
    """Opened file (Agnostic version, no Gio/Gtk dependency)"""

    file_path: str | None
    basename: str
    modified: bool
    file: typing.Any

    def __init__(self, file_path: str | None) -> None:
        self.file_path = file_path
        self.basename = os.path.basename(file_path) if file_path else ""
        self.modified = False
        self.file = None
        self.on_modified_changed: typing.Callable[[str], None] | None = None

    def add_recent_file(self) -> None:
        """Add to Recent files (no-op in base class)"""

    def set_modified(self) -> None:
        """Set file as modified"""
        self.modified = True
        self.basename = os.path.basename(self.file_path) if self.file_path else ""
        if self.on_modified_changed:
            self.on_modified_changed(f"{self.basename}*")

    def set_not_modified(self) -> None:
        """Set file as not modified"""
        self.modified = False
        self.basename = os.path.basename(self.file_path) if self.file_path else ""
        if self.on_modified_changed:
            self.on_modified_changed(self.basename)


@dataclass
class StageConfig:
    """3D stage floor and atmospheric fog configuration (meters, Z-up)."""

    width: float = 12.0
    depth: float = 10.0
    color: str = "#222226"
    grid_spacing: float = 1.0
    fog_density: float = 0.35
    enabled: bool = True
    user_origin: tuple[float, float] = (0.0, 0.0)

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize stage configuration to a dictionary."""
        return {
            "width": max(0.5, float(self.width)),
            "depth": max(0.5, float(self.depth)),
            "color": str(self.color),
            "grid_spacing": max(0.0, float(self.grid_spacing)),
            "fog_density": max(0.0, min(1.0, float(self.fog_density))),
            "enabled": bool(self.enabled),
            "user_origin": [float(self.user_origin[0]), float(self.user_origin[1])],
        }

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> StageConfig:
        """Instantiate StageConfig from a dictionary with safe bounds."""
        raw_origin = data.get("user_origin")
        if (
            isinstance(raw_origin, (list, tuple))
            and len(raw_origin) >= 2
            and isinstance(raw_origin[0], (int, float))
            and isinstance(raw_origin[1], (int, float))
        ):
            origin = (float(raw_origin[0]), float(raw_origin[1]))
        else:
            origin = (0.0, 0.0)
        return cls(
            width=max(0.5, float(data.get("width", 12.0))),
            depth=max(0.5, float(data.get("depth", 10.0))),
            color=str(data.get("color", "#222226")),
            grid_spacing=max(0.0, float(data.get("grid_spacing", 1.0))),
            fog_density=max(0.0, min(1.0, float(data.get("fog_density", 0.35)))),
            enabled=bool(data.get("enabled", True)),
            user_origin=origin,
        )


@dataclass
class PlotFixture:
    """Plot-only lighting fixture without a console channel number.

    Lives in ``LightShow.plot_fixtures`` completely isolated from ``show.patch``,
    Live/Blind, Cues, and DMX output until explicitly promoted to a channel.
    """

    uid: str = field(default_factory=lambda: uuid.uuid4().hex[:12])
    label: str = ""
    manufacturer: str = "Generic"
    model: str = "Dimmer"
    mode: str = ""
    gdtf: str = ""
    fixture_type: str = "dimmer"
    position: tuple[float, float, float] = (0.0, 0.0, 5.0)
    focus_point: tuple[float, float, float] = (0.0, 0.0, 0.0)
    focus_point_uid: str = ""
    orientation: tuple[float, float, float] = (0.0, 0.0, 0.0)
    beam_angle: float = 25.0
    beam_angle_min: float | None = None
    beam_angle_max: float | None = None
    beam_ratio: float = 1.0
    beam_rotation: float = 0.0
    shutters: dict[str, typing.Any] | None = None
    gel: str = ""
    gel_color: str = ""
    static_gobo: str = ""
    static_gobo_rotation: float = 0.0
    static_iris: float = 100.0
    beam_softness: float = 0.0
    accessories: list[str] = field(default_factory=list)
    layer: str = ""
    mvr_uuid: str = ""
    notes: str = ""

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize plot-only fixture to a JSON-safe dictionary."""
        out: dict[str, typing.Any] = {
            "uid": str(self.uid),
            "label": str(self.label),
            "manufacturer": str(self.manufacturer),
            "model": str(self.model),
            "mode": str(self.mode),
            "gdtf": str(self.gdtf),
            "fixture_type": str(self.fixture_type),
            "position": [float(v) for v in self.position],
            "focus_point": [float(v) for v in self.focus_point],
            "orientation": [float(v) for v in self.orientation],
            "beam_angle": max(1.0, min(170.0, float(self.beam_angle))),
            "beam_ratio": max(1.0, min(4.0, float(self.beam_ratio))),
            "beam_rotation": max(-180.0, min(180.0, float(self.beam_rotation))),
            "gel": str(self.gel),
            "gel_color": str(self.gel_color),
            "static_gobo": str(self.static_gobo),
        }
        if self.beam_angle_min is not None:
            out["beam_angle_min"] = float(self.beam_angle_min)
        if self.beam_angle_max is not None:
            out["beam_angle_max"] = float(self.beam_angle_max)
        if self.shutters is not None:
            out["shutters"] = self.shutters
        if abs(self.static_gobo_rotation) > 1e-3:
            out["static_gobo_rotation"] = max(
                -180.0, min(180.0, float(self.static_gobo_rotation))
            )
        if self.static_iris < 99.9:
            out["static_iris"] = max(5.0, min(100.0, float(self.static_iris)))
        if self.beam_softness > 1e-3:
            out["beam_softness"] = max(0.0, min(1.0, float(self.beam_softness)))
        if self.accessories:
            out["accessories"] = list(self.accessories)
        if self.layer:
            out["layer"] = str(self.layer)
        if self.focus_point_uid:
            out["focus_point_uid"] = str(self.focus_point_uid)
        if self.mvr_uuid:
            out["mvr_uuid"] = str(self.mvr_uuid)
        if self.notes:
            out["notes"] = str(self.notes)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> PlotFixture:
        """Instantiate PlotFixture from a dictionary with safe bounds."""
        from olc.devices.device import (  # pylint: disable=import-outside-toplevel
            normalize_accessories,
            normalize_shutters,
        )

        def _vec3(
            raw: object, default: tuple[float, float, float]
        ) -> tuple[float, float, float]:
            if isinstance(raw, (list, tuple)) and len(raw) == 3:
                return (float(raw[0]), float(raw[1]), float(raw[2]))
            return default

        return cls(
            uid=str(data.get("uid") or uuid.uuid4().hex[:12]),
            label=str(data.get("label", "")),
            manufacturer=str(data.get("manufacturer", "Generic")),
            model=str(data.get("model", "Dimmer")),
            mode=str(data.get("mode", "")),
            gdtf=str(data.get("gdtf", "")),
            fixture_type=str(data.get("fixture_type", "dimmer")),
            position=_vec3(data.get("position"), (0.0, 0.0, 5.0)),
            focus_point=_vec3(data.get("focus_point"), (0.0, 0.0, 0.0)),
            focus_point_uid=str(data.get("focus_point_uid", "")),
            orientation=_vec3(data.get("orientation"), (0.0, 0.0, 0.0)),
            beam_angle=max(1.0, min(170.0, float(data.get("beam_angle", 25.0)))),
            beam_angle_min=(
                max(1.0, min(180.0, float(data["beam_angle_min"])))
                if data.get("beam_angle_min") is not None
                else None
            ),
            beam_angle_max=(
                max(1.0, min(180.0, float(data["beam_angle_max"])))
                if data.get("beam_angle_max") is not None
                else None
            ),
            beam_ratio=max(1.0, min(4.0, float(data.get("beam_ratio", 1.0)))),
            beam_rotation=max(
                -180.0, min(180.0, float(data.get("beam_rotation", 0.0)))
            ),
            shutters=normalize_shutters(data.get("shutters")),
            gel=str(data.get("gel", "")),
            gel_color=str(data.get("gel_color", "")),
            static_gobo=str(data.get("static_gobo", "")),
            static_gobo_rotation=max(
                -180.0, min(180.0, float(data.get("static_gobo_rotation", 0.0)))
            ),
            static_iris=max(5.0, min(100.0, float(data.get("static_iris", 100.0)))),
            beam_softness=max(0.0, min(1.0, float(data.get("beam_softness", 0.0)))),
            accessories=normalize_accessories(data.get("accessories")),
            layer=str(data.get("layer", "")),
            mvr_uuid=str(data.get("mvr_uuid", "")),
            notes=str(data.get("notes", "")),
        )


ANNOTATION_KINDS: tuple[str, ...] = (
    "dim_linear",
    "dim_aligned",
    "dim_chain",
    "dim_baseline",
    "dim_angular",
    "dim_radial",
    "dim_elevation",
    "center_line",
    "plaster_line",
    "ref_marker",
    "callout",
    "note",
)


@dataclass
class PlanAnnotation:
    """Persistent 2D dimension, stage axis/reference marker, callout, or note."""

    uid: str = field(default_factory=lambda: uuid.uuid4().hex[:12])
    kind: str = "dim_linear"
    points: list[tuple[float, float]] = field(default_factory=list)
    offset: float = 0.6
    diameter: bool = False
    elevation_z: float | None = None
    text: str = ""
    projection: str = "top"
    color: str = ""
    layer: str = "annotations"

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize annotation to a JSON-safe dictionary."""
        kind = self.kind if self.kind in ANNOTATION_KINDS else "dim_linear"
        proj = self.projection if self.projection in ("top", "front", "side") else "top"
        out: dict[str, typing.Any] = {
            "uid": str(self.uid),
            "kind": kind,
            "points": [[float(p[0]), float(p[1])] for p in self.points],
            "offset": float(self.offset),
            "projection": proj,
            "layer": str(self.layer or "annotations"),
        }
        if self.diameter:
            out["diameter"] = True
        if self.elevation_z is not None:
            out["elevation_z"] = float(self.elevation_z)
        if self.text:
            out["text"] = str(self.text)
        if self.color:
            out["color"] = str(self.color)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> PlanAnnotation:
        """Instantiate PlanAnnotation from a dictionary with safe defaults."""
        raw_kind = str(data.get("kind") or "dim_linear").strip().lower()
        kind = raw_kind if raw_kind in ANNOTATION_KINDS else "dim_linear"
        raw_proj = str(data.get("projection") or "top").strip().lower()
        proj = raw_proj if raw_proj in ("top", "front", "side") else "top"
        raw_pts = data.get("points")
        pts: list[tuple[float, float]] = []
        if isinstance(raw_pts, (list, tuple)):
            for p in raw_pts:
                if isinstance(p, (list, tuple)) and len(p) >= 2:
                    pts.append((float(p[0]), float(p[1])))
        raw_ez = data.get("elevation_z")
        elev_z = float(raw_ez) if raw_ez is not None else None
        return cls(
            uid=str(data.get("uid") or uuid.uuid4().hex[:12]),
            kind=kind,
            points=pts,
            offset=float(data.get("offset", 0.6)),
            diameter=bool(data.get("diameter", False)),
            elevation_z=elev_z,
            text=str(data.get("text", "")),
            projection=proj,
            color=str(data.get("color", "")),
            layer=str(data.get("layer") or "annotations"),
        )


@dataclass
class FocusPoint:
    """Named 3D focus target (Vectorworks Spotlight style) shared by linked fixtures."""

    uid: str = field(default_factory=lambda: uuid.uuid4().hex[:12])
    name: str = "FP 1"
    x: float = 0.0
    y: float = 0.0
    z: float = 1.6
    radius: float = 0.45
    color: str = "#f0a030"
    layer: str = "lighting"

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize named focus point to a JSON-safe dictionary."""
        return {
            "uid": str(self.uid),
            "name": str(self.name),
            "x": float(self.x),
            "y": float(self.y),
            "z": max(0.0, float(self.z)),
            "radius": max(0.15, min(3.0, float(self.radius))),
            "color": str(self.color or "#f0a030"),
            "layer": str(self.layer or "lighting"),
        }

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> FocusPoint:
        """Instantiate FocusPoint from a dictionary with safe defaults."""
        return cls(
            uid=str(data.get("uid") or uuid.uuid4().hex[:12]),
            name=str(data.get("name") or "FP 1"),
            x=float(data.get("x", 0.0)),
            y=float(data.get("y", 0.0)),
            z=max(0.0, float(data.get("z", 1.6))),
            radius=max(0.15, min(3.0, float(data.get("radius", 0.45)))),
            color=str(data.get("color") or "#f0a030"),
            layer=str(data.get("layer") or "lighting"),
        )


VALID_PIPE_KINDS: tuple[str, ...] = (
    "pipe",
    "truss_box",
    "truss_tri",
    "truss_flat",
    "curved_pipe",
    "curved_truss",
    "ladder",
    "boom",
)


@dataclass
class LightingPipe:
    """Explicit lighting pipe / truss segment visible in 2D and 3D.

    Endpoints are `(x_min, y, z)` and `(x_max, y2 or y, z2 or z)`.
    Leaving `y2`/`z2` as `None` keeps legacy horizontal X-axis pipes compact.
    """

    uid: str = field(default_factory=lambda: uuid.uuid4().hex[:8])
    name: str = "Pipe"
    x_min: float = -4.0
    x_max: float = 4.0
    y: float = 0.0
    z: float = 5.0
    y2: float | None = None
    z2: float | None = None
    diameter: float = 0.05
    layer: str = ""
    mvr_uuid: str = ""
    kind: str = "pipe"
    truss_width: float = 0.29
    truss_height: float = 0.29
    bay_length: float = 0.50
    arc_radius: float = 2.0
    arc_start_deg: float = 0.0
    arc_sweep_deg: float = 180.0
    rung_count: int = 4
    ladder_height: float = 2.5
    color: str = ""

    def __post_init__(self) -> None:
        if self.kind not in VALID_PIPE_KINDS:
            self.kind = "pipe"
        self.truss_width = max(0.05, min(2.0, float(self.truss_width)))
        self.truss_height = max(0.05, min(2.0, float(self.truss_height)))
        self.bay_length = max(0.15, min(2.0, float(self.bay_length)))
        self.arc_radius = max(0.20, min(30.0, float(self.arc_radius)))
        self.arc_sweep_deg = max(-360.0, min(360.0, float(self.arc_sweep_deg)))
        self.rung_count = max(1, min(24, int(self.rung_count)))
        self.ladder_height = max(0.30, min(12.0, float(self.ladder_height)))

    @property
    def effective_y2(self) -> float:
        """Return second endpoint Y coordinate (defaults to `y`)."""
        return float(self.y if self.y2 is None else self.y2)

    @property
    def effective_z2(self) -> float:
        """Return second endpoint Z coordinate (defaults to `z`)."""
        return float(self.z if self.z2 is None else self.z2)

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize lighting pipe to a JSON-compatible dictionary."""
        out: dict[str, typing.Any] = {
            "uid": self.uid,
            "name": self.name,
            "x_min": float(self.x_min),
            "x_max": float(self.x_max),
            "y": float(self.y),
            "z": float(self.z),
            "diameter": float(self.diameter),
        }
        if self.y2 is not None and abs(float(self.y2) - float(self.y)) > 1e-4:
            out["y2"] = float(self.y2)
        if self.z2 is not None and abs(float(self.z2) - float(self.z)) > 1e-4:
            out["z2"] = max(0.0, float(self.z2))
        if self.layer:
            out["layer"] = str(self.layer)
        if self.mvr_uuid:
            out["mvr_uuid"] = str(self.mvr_uuid)
        if self.kind != "pipe":
            out["kind"] = self.kind
        if abs(self.truss_width - 0.29) > 1e-4 or self.kind in (
            "truss_box",
            "truss_tri",
            "truss_flat",
            "curved_truss",
            "ladder",
        ):
            out["truss_width"] = float(self.truss_width)
        if abs(self.truss_height - 0.29) > 1e-4 or self.kind in (
            "truss_box",
            "truss_tri",
            "curved_truss",
        ):
            out["truss_height"] = float(self.truss_height)
        if abs(self.bay_length - 0.50) > 1e-4:
            out["bay_length"] = float(self.bay_length)
        if (
            self.kind in ("curved_pipe", "curved_truss")
            or abs(self.arc_radius - 2.0) > 1e-4
        ):
            out["arc_radius"] = float(self.arc_radius)
        if (
            self.kind in ("curved_pipe", "curved_truss")
            or abs(self.arc_start_deg) > 1e-4
        ):
            out["arc_start_deg"] = float(self.arc_start_deg)
        if (
            self.kind in ("curved_pipe", "curved_truss")
            or abs(self.arc_sweep_deg - 180.0) > 1e-4
        ):
            out["arc_sweep_deg"] = float(self.arc_sweep_deg)
        if self.kind in ("ladder", "boom") or self.rung_count != 4:
            out["rung_count"] = int(self.rung_count)
        if self.kind in ("ladder", "boom") or abs(self.ladder_height - 2.5) > 1e-4:
            out["ladder_height"] = float(self.ladder_height)
        if self.color:
            out["color"] = str(self.color)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> LightingPipe:
        """Deserialize lighting pipe from a dictionary."""
        x0 = float(data.get("x_min", -4.0))
        x1 = float(data.get("x_max", 4.0))
        y0 = float(data.get("y", 0.0))
        z0 = max(0.0, float(data.get("z", 5.0)))
        raw_y2 = data.get("y2")
        raw_z2 = data.get("z2")
        y2 = float(raw_y2) if raw_y2 is not None else None
        z2 = max(0.0, float(raw_z2)) if raw_z2 is not None else None
        is_x_aligned = (y2 is None or abs(y2 - y0) <= 1e-4) and (
            z2 is None or abs(z2 - z0) <= 1e-4
        )
        if is_x_aligned and x0 > x1:
            x0, x1 = x1, x0
        return cls(
            uid=str(data.get("uid") or uuid.uuid4().hex[:8]),
            name=str(data.get("name") or "Pipe"),
            x_min=x0,
            x_max=x1,
            y=y0,
            z=z0,
            y2=y2 if (y2 is not None and abs(y2 - y0) > 1e-4) else None,
            z2=z2 if (z2 is not None and abs(z2 - z0) > 1e-4) else None,
            diameter=max(0.02, min(0.4, float(data.get("diameter", 0.05)))),
            layer=str(data.get("layer", "")),
            mvr_uuid=str(data.get("mvr_uuid", "")),
            kind=str(data.get("kind") or "pipe"),
            truss_width=float(data.get("truss_width", 0.29)),
            truss_height=float(data.get("truss_height", 0.29)),
            bay_length=float(data.get("bay_length", 0.50)),
            arc_radius=float(data.get("arc_radius", 2.0)),
            arc_start_deg=float(data.get("arc_start_deg", 0.0)),
            arc_sweep_deg=float(data.get("arc_sweep_deg", 180.0)),
            rung_count=int(data.get("rung_count", 4)),
            ladder_height=float(data.get("ladder_height", 2.5)),
            color=str(data.get("color") or ""),
        )


DRAPERY_KINDS: tuple[str, ...] = ("curtain", "leg", "border", "cyc", "scrim")


@dataclass
class Drapery:
    """Parametric theatrical drapery / soft good (leg, border, curtain, cyc, scrim).

    Endpoints are `(x1, y1)` and `(x2, y2)` in stage meters, hung at `z_top`
    with drop `height`.
    """

    uid: str = field(default_factory=lambda: uuid.uuid4().hex[:8])
    name: str = "Drapery"
    kind: str = "curtain"
    x1: float = -4.0
    y1: float = 0.0
    x2: float = 4.0
    y2: float = 0.0
    z_top: float = 7.0
    height: float = 7.0
    pleated: bool = True
    pleat_depth: float = 0.12
    opening: float = 0.0
    color: str = "#141418"
    opacity: float = 1.0
    layer: str = ""

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize drapery to a JSON-compatible dictionary."""
        kind = self.kind if self.kind in DRAPERY_KINDS else "curtain"
        out: dict[str, typing.Any] = {
            "uid": self.uid,
            "name": self.name,
            "kind": kind,
            "x1": float(self.x1),
            "y1": float(self.y1),
            "x2": float(self.x2),
            "y2": float(self.y2),
            "z_top": max(0.0, float(self.z_top)),
            "height": max(0.1, float(self.height)),
            "pleated": bool(self.pleated),
            "pleat_depth": max(0.0, min(0.5, float(self.pleat_depth))),
            "opening": max(0.0, min(1.0, float(self.opening))),
            "color": str(self.color or "#141418"),
            "opacity": max(0.05, min(1.0, float(self.opacity))),
        }
        if self.layer:
            out["layer"] = str(self.layer)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> Drapery:
        """Deserialize drapery from a dictionary."""
        raw_kind = str(data.get("kind", "curtain")).strip().lower()
        kind = raw_kind if raw_kind in DRAPERY_KINDS else "curtain"
        return cls(
            uid=str(data.get("uid") or uuid.uuid4().hex[:8]),
            name=str(data.get("name") or "Drapery"),
            kind=kind,
            x1=float(data.get("x1", -4.0)),
            y1=float(data.get("y1", 0.0)),
            x2=float(data.get("x2", 4.0)),
            y2=float(data.get("y2", 0.0)),
            z_top=max(0.0, float(data.get("z_top", 7.0))),
            height=max(0.1, float(data.get("height", 7.0))),
            pleated=bool(data.get("pleated", True)),
            pleat_depth=max(0.0, min(0.5, float(data.get("pleat_depth", 0.12)))),
            opening=max(0.0, min(1.0, float(data.get("opening", 0.0)))),
            color=str(data.get("color") or "#141418"),
            opacity=max(0.05, min(1.0, float(data.get("opacity", 1.0)))),
            layer=str(data.get("layer", "")),
        )


@dataclass
class PlanLayer:
    """Design layer for organizing 2D plan elements."""

    id: str
    name: str
    visibility: str = "visible"
    locked: bool = False
    printable: bool = True
    opacity: float = 1.0
    default_z: float | None = None
    order: int = 40
    builtin: bool = False
    mvr_uuid: str = ""

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize plan layer to a JSON-compatible dictionary."""
        vis = (
            self.visibility
            if self.visibility in ("visible", "gray", "hidden")
            else "visible"
        )
        out: dict[str, typing.Any] = {
            "id": str(self.id),
            "name": str(self.name),
            "visibility": vis,
            "locked": bool(self.locked),
            "printable": bool(self.printable),
            "opacity": max(0.05, min(1.0, float(self.opacity))),
            "order": int(self.order),
            "builtin": bool(self.builtin),
        }
        if self.default_z is not None:
            out["default_z"] = max(0.0, float(self.default_z))
        if self.mvr_uuid:
            out["mvr_uuid"] = str(self.mvr_uuid)
        return out

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> PlanLayer:
        """Deserialize plan layer from a dictionary."""
        vis = str(data.get("visibility", "visible"))
        if vis not in ("visible", "gray", "hidden"):
            vis = "visible"
        dz = data.get("default_z")
        return cls(
            id=str(data.get("id") or uuid.uuid4().hex[:8]),
            name=str(data.get("name") or "Layer"),
            visibility=vis,
            locked=bool(data.get("locked", False)),
            printable=bool(data.get("printable", True)),
            opacity=max(0.05, min(1.0, float(data.get("opacity", 1.0)))),
            default_z=max(0.0, float(dz)) if dz is not None else None,
            order=int(data.get("order", 40)),
            builtin=bool(data.get("builtin", False)),
            mvr_uuid=str(data.get("mvr_uuid", "")),
        )


def default_plan_layers() -> list[PlanLayer]:
    """Return built-in default 2D plan layers."""
    return [
        PlanLayer("underlay", "Underlay", "visible", True, True, 0.7, 0.0, 0, True),
        PlanLayer("stage", "Stage & Grid", "visible", True, True, 1.0, 0.0, 10, True),
        PlanLayer("scenery", "Scenery", "visible", True, True, 1.0, 0.0, 20, True),
        PlanLayer("decks", "Stage Decks", "visible", False, True, 1.0, 0.0, 22, True),
        PlanLayer("drapery", "Drapery", "visible", False, True, 1.0, 7.0, 25, True),
        PlanLayer("av", "Audio / Video", "visible", False, True, 1.0, 0.0, 27, True),
        PlanLayer(
            "rigging", "Rigging / Pipes", "visible", False, True, 1.0, 6.0, 30, True
        ),
        PlanLayer("lighting", "Lighting", "visible", False, True, 1.0, None, 40, True),
        PlanLayer(
            "annotations", "Annotations", "visible", False, True, 1.0, None, 50, True
        ),
    ]


VALID_UNDERLAY_PLANES: tuple[str, ...] = ("top", "front", "side")


@dataclass
class PlanUnderlay:
    """Calibrated 2D background underlay (PDF, PNG, JPEG, DXF, or DWG)."""

    uid: str = field(default_factory=lambda: uuid.uuid4().hex[:8])
    name: str = ""
    path: str = ""
    page: int = 1
    dpi: int = 200
    plane: str = "top"
    elevation: float = 0.0
    origin: tuple[float, float] = (0.0, 0.0)
    scale_x: float = 0.01
    scale_y: float = 0.01
    rotation_deg: float = 0.0
    flip_x: bool = False
    crop: tuple[float, float, float, float] | None = None
    exclude_crops: list[tuple[float, float, float, float]] = field(default_factory=list)
    invert: bool = False
    grayscale: bool = False
    hidden_dxf_layers: list[str] = field(default_factory=list)
    visible: bool = True
    visible_in_3d: bool = True
    opacity_3d: float = 0.55

    def to_dict(self) -> dict[str, typing.Any]:
        """Serialize plan underlay to a JSON-compatible dictionary."""
        plane = self.plane if self.plane in VALID_UNDERLAY_PLANES else "top"
        out: dict[str, typing.Any] = {
            "uid": str(self.uid or uuid.uuid4().hex[:8]),
            "name": str(self.name),
            "path": str(self.path),
            "page": max(1, int(self.page)),
            "dpi": max(72, min(600, int(self.dpi))),
            "plane": plane,
            "elevation": float(self.elevation),
            "origin": [float(self.origin[0]), float(self.origin[1])],
            "scale_x": max(1e-6, float(self.scale_x)),
            "scale_y": max(1e-6, float(self.scale_y)),
            "rotation_deg": max(-180.0, min(180.0, float(self.rotation_deg))),
            "flip_x": bool(self.flip_x),
            "invert": bool(self.invert),
            "grayscale": bool(self.grayscale),
            "visible": bool(self.visible),
            "visible_in_3d": bool(self.visible_in_3d),
            "opacity_3d": max(0.05, min(1.0, float(self.opacity_3d))),
        }
        if self.crop is not None and len(self.crop) == 4:
            out["crop"] = [
                float(self.crop[0]),
                float(self.crop[1]),
                float(self.crop[2]),
                float(self.crop[3]),
            ]
        if self.exclude_crops:
            out["exclude_crops"] = [
                [float(c[0]), float(c[1]), float(c[2]), float(c[3])]
                for c in self.exclude_crops
                if len(c) == 4
            ]
        if self.hidden_dxf_layers:
            out["hidden_dxf_layers"] = [str(name) for name in self.hidden_dxf_layers]
        return out

    @classmethod
    def from_dict(cls, data: dict[str, typing.Any]) -> PlanUnderlay:
        """Deserialize plan underlay from a dictionary."""
        raw_origin = data.get("origin")
        if isinstance(raw_origin, (list, tuple)) and len(raw_origin) == 2:
            origin = (float(raw_origin[0]), float(raw_origin[1]))
        else:
            origin = (0.0, 0.0)
        raw_hidden = data.get("hidden_dxf_layers")
        hidden = (
            [str(item) for item in raw_hidden if item]
            if isinstance(raw_hidden, list)
            else []
        )
        raw_plane = str(data.get("plane", "top")).strip().lower()
        plane = raw_plane if raw_plane in VALID_UNDERLAY_PLANES else "top"
        raw_crop = data.get("crop")
        crop: tuple[float, float, float, float] | None = None
        if isinstance(raw_crop, (list, tuple)) and len(raw_crop) == 4:
            crop = (
                float(raw_crop[0]),
                float(raw_crop[1]),
                float(raw_crop[2]),
                float(raw_crop[3]),
            )
        raw_excludes = data.get("exclude_crops")
        exclude_crops: list[tuple[float, float, float, float]] = []
        if isinstance(raw_excludes, list):
            for item in raw_excludes:
                if isinstance(item, (list, tuple)) and len(item) == 4:
                    exclude_crops.append(
                        (float(item[0]), float(item[1]), float(item[2]), float(item[3]))
                    )
        return cls(
            uid=str(data.get("uid") or uuid.uuid4().hex[:8]),
            name=str(data.get("name", "")),
            path=str(data.get("path", "")),
            page=max(1, int(data.get("page", 1))),
            dpi=max(72, min(600, int(data.get("dpi", 200)))),
            plane=plane,
            elevation=float(data.get("elevation", 0.0)),
            origin=origin,
            scale_x=max(1e-6, float(data.get("scale_x", 0.01))),
            scale_y=max(1e-6, float(data.get("scale_y", 0.01))),
            rotation_deg=max(-180.0, min(180.0, float(data.get("rotation_deg", 0.0)))),
            flip_x=bool(data.get("flip_x", False)),
            crop=crop,
            exclude_crops=exclude_crops,
            invert=bool(data.get("invert", False)),
            grayscale=bool(data.get("grayscale", False)),
            hidden_dxf_layers=hidden,
            visible=bool(data.get("visible", True)),
            visible_in_3d=bool(data.get("visible_in_3d", True)),
            opacity_3d=max(0.05, min(1.0, float(data.get("opacity_3d", 0.55)))),
        )


def default_workspace() -> dict[str, typing.Any]:
    """Return default workspace configuration dictionary."""
    return {
        "version": 1,
        "active_pane": "playback",
        "panes": {
            "live": {"tabs": ["channels"], "active_tab": "channels"},
            "playback": {"tabs": ["playback"], "active_tab": "playback"},
        },
        "tab_settings": {"channels": {"view_mode": "All"}},
        "virtual_console": {"open": False},
    }


# pylint: disable=too-many-instance-attributes
class LightShow(ShowFile):
    """Light show data"""

    app: CoreApplication | None
    fixture_library: FixtureLibrary
    gobo_library: GoboLibrary
    curves: Curves
    main_playback: Sequence
    cue_editor: CueEditor
    sequences: list
    effects: EffectManager
    groups: Groups
    palettes: PaletteManager
    fader_bank: FaderBank
    independents: Independents
    patch: PatchManager
    park: ParkManager
    universe_map: UniverseMap
    workspace: dict[str, typing.Any]
    stage: StageConfig
    scenery: list[dict[str, typing.Any]]
    scene_assets: dict[str, SceneAsset]
    scene_objects: list[SceneObject]
    plot_fixtures: list[PlotFixture]
    lighting_pipes: list[LightingPipe]
    draperies: list[Drapery]
    focus_points: list[FocusPoint]
    annotations: list[PlanAnnotation]
    plan_layers: list[PlanLayer]
    plan_underlays: list[PlanUnderlay]
    title: str
    home_preset: float | None

    def __init__(self, app: CoreApplication | None = None) -> None:
        super().__init__(None)
        self.app = app
        self.workspace = default_workspace()
        self.stage = StageConfig()
        self.scenery = []
        self.scene_assets = {}
        self.scene_objects = []
        self.plot_fixtures = []
        self.lighting_pipes = []
        self.draperies = []
        self.focus_points = []
        self.annotations = []
        self.plan_layers = []
        self.plan_underlays = []
        self.title = ""
        self.home_preset = None
        lightshow_type = typing.cast("olc.show.lightshow.LightShow", self)
        # Fixture Library
        self.fixture_library = populate_builtin_library()
        self.gobo_library = GoboLibrary()
        # Curves
        self.curves = Curves(typing.cast(typing.Any, self))
        # Main Playback
        self.main_playback = Sequence(1, text="", lightshow=lightshow_type)
        # Blind cue level editor
        self.cue_editor = CueEditor(lightshow_type)
        # Secondary sequences (2..N) and parametric Effects Manager
        self.sequences = []
        self.effects = EffectManager(lightshow_type)
        # List of groups
        self.groups = Groups(lightshow_type)
        # Palettes & Presets
        self.palettes = PaletteManager()
        # Faders
        self.fader_bank = FaderBank(lightshow_type)
        # Independents
        self.independents = Independents(lightshow_type)
        # Patch
        self.patch = PatchManager(list(DEFAULT_UNIVERSES), lightshow=lightshow_type)
        # Park
        self.park = ParkManager()
        # Universe configurations
        self.universe_map = default_universe_map()

    def get_cue(self, number: float, sequence: int = 1) -> None | Cue:
        """Get Cue by number and sequence index.

        Args:
            number: Cue number
            sequence: Sequence index (default 1 for Main Playback)

        Returns:
            Cue or None
        """
        seq = (
            self.main_playback
            if sequence in (0, 1)
            else self.get_sequence(float(sequence))
        )
        if seq is not None:
            for step in seq.steps:
                if step.cue is not None and step.cue.number == number:
                    return step.cue
        return None

    def iter_all_cues(self) -> typing.Iterator[Cue]:
        """Yield all unique Cue objects across Main Playback and secondary sequences."""
        seen: set[int] = set()
        for seq in (self.main_playback, *self.sequences):
            for step in seq.steps:
                cue = getattr(step, "cue", None)
                if cue is not None and id(cue) not in seen:
                    seen.add(id(cue))
                    yield cue

    def get_group(self, number: float) -> None | Group:
        """Get Group with his number

        Args:
            number: Group number

        Returns:
            Group or None
        """
        return self.groups.get(number)

    def get_palette(
        self, category: PaletteCategory | str, number: float
    ) -> None | Palette:
        """Get Palette or Preset by category and number."""
        return self.palettes.get(category, number)

    def get_effect(self, number: float) -> None | EffectDefinition:
        """Get EffectDefinition by number, or None."""
        return self.effects.get(number)

    def get_sequence(self, number: float) -> None | Sequence:
        """Get secondary Sequence by its index number."""
        for seq in self.sequences:
            if seq.index == number:
                return seq
        return None

    def reset(self) -> None:
        """Reset all"""
        lightshow_type = typing.cast("olc.show.lightshow.LightShow", self)
        if self.app is not None and hasattr(self.app, "effects_engine"):
            self.app.effects_engine.stop_all()
        self.title = ""
        self.home_preset = None
        self.stage = StageConfig()
        self.scenery = []
        self.scene_assets = {}
        self.scene_objects = []
        self.plot_fixtures = []
        self.lighting_pipes = []
        self.draperies = []
        self.focus_points = []
        self.annotations = []
        self.plan_layers = []
        self.plan_underlays = []
        self.fixture_library = populate_builtin_library()
        self.gobo_library.clear()
        del self.main_playback.steps[1:]
        for seq in self.sequences:
            if seq.run and seq.thread:
                seq.run = False
                seq.thread.stop()
                seq.thread.join()
        del self.sequences[:]
        self.effects.clear()
        self.groups.clear()
        self.palettes.clear()
        self.fader_bank.reset_faders(reset_page_count=True)
        self.independents = Independents(lightshow_type)
        self.patch.patch_empty()
        self.universe_map = default_universe_map()
