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
"""Undoable ActionRegistry actions for 2D/3D plot and rigging mutations."""

from __future__ import annotations

import copy
import typing

from olc.core.action import Action
from olc.show.lightshow import (
    Drapery,
    FocusPoint,
    LightingPipe,
    PlanAnnotation,
    PlanLayer,
    PlanUnderlay,
    PlotFixture,
)

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication
    from olc.devices.device import LightingDevice
    from olc.show.lightshow import LightShow


def _capture_scopes(show: LightShow, scopes: tuple[str, ...]) -> dict[str, typing.Any]:
    """Capture serialized snapshots for the requested lightshow scopes."""
    snap: dict[str, typing.Any] = {}
    if "plot_fixtures" in scopes:
        snap["plot_fixtures"] = [
            pf.to_dict() for pf in getattr(show, "plot_fixtures", ())
        ]
    if "lighting_pipes" in scopes:
        snap["lighting_pipes"] = [
            pipe.to_dict() for pipe in getattr(show, "lighting_pipes", ())
        ]
    if "draperies" in scopes:
        snap["draperies"] = [dr.to_dict() for dr in getattr(show, "draperies", ())]
    if "focus_points" in scopes:
        snap["focus_points"] = [
            fp.to_dict() for fp in getattr(show, "focus_points", ())
        ]
    if "annotations" in scopes:
        snap["annotations"] = [
            ann.to_dict() for ann in getattr(show, "annotations", ())
        ]
    if "plan_layers" in scopes:
        snap["plan_layers"] = [
            layer.to_dict() for layer in getattr(show, "plan_layers", ())
        ]
    if "plan_underlays" in scopes:
        snap["plan_underlays"] = [
            ul.to_dict() for ul in getattr(show, "plan_underlays", ())
        ]
    if "device_3d" in scopes:
        dev_snap: dict[int, dict[str, typing.Any]] = {}
        for dev_id, dev in show.patch.devices.items():
            dev_snap[dev_id] = {
                "position": tuple(dev.position),
                "focus_point": tuple(dev.focus_point),
                "focus_point_uid": getattr(dev, "focus_point_uid", ""),
                "layer": getattr(dev, "layer", ""),
            }
        snap["device_3d"] = dev_snap
    return snap


def _restore_scopes(show: LightShow, snap: dict[str, typing.Any]) -> None:
    """Restore previously captured lightshow scopes."""
    if "plot_fixtures" in snap:
        show.plot_fixtures = [PlotFixture.from_dict(d) for d in snap["plot_fixtures"]]
    if "lighting_pipes" in snap:
        show.lighting_pipes = [
            LightingPipe.from_dict(d) for d in snap["lighting_pipes"]
        ]
    if "draperies" in snap:
        show.draperies = [Drapery.from_dict(d) for d in snap["draperies"]]
    if "focus_points" in snap:
        show.focus_points = [FocusPoint.from_dict(d) for d in snap["focus_points"]]
    if "annotations" in snap:
        show.annotations = [PlanAnnotation.from_dict(d) for d in snap["annotations"]]
    if "plan_layers" in snap:
        show.plan_layers = [PlanLayer.from_dict(d) for d in snap["plan_layers"]]
    if "plan_underlays" in snap:
        show.plan_underlays = [
            PlanUnderlay.from_dict(d) for d in snap["plan_underlays"]
        ]
    if "device_3d" in snap:
        for dev_id, fields in snap["device_3d"].items():
            dev = show.patch.devices.get(dev_id)
            if dev is None:
                continue
            dev.position = fields["position"]
            dev.focus_point = fields["focus_point"]
            dev.focus_point_uid = fields["focus_point_uid"]
            dev.layer = fields["layer"]


class _PlotSnapshotAction(Action):
    """Base undoable action wrapping a ``CoreApplication._viz_*`` mutation."""

    name: str = ""
    can_undo: bool = True
    scopes: tuple[str, ...] = ()
    handler_name: str = ""
    supports_drag: bool = False
    emits_patch_changed: bool = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self._payload: dict[str, typing.Any] = {}
        self._before: dict[str, typing.Any] = {}
        self._after: dict[str, typing.Any] = {}
        self._added_channels: list[int] = []
        self._saved_devices: dict[int, LightingDevice] = {}

    def configure(self, payload: dict[str, typing.Any]) -> None:
        """Store the JSON command payload to apply."""
        self._payload = copy.deepcopy(payload)

    def execute(self) -> dict[str, typing.Any]:
        """Apply the underlying mutation and capture undo/redo snapshots."""
        commit = bool(self._payload.get("commit", True)) if self.supports_drag else True
        drag_cache: dict[str, dict[str, typing.Any]] = getattr(
            self.app, "_viz_drag_snapshots", {}
        )
        drag_key = f"{self.name}:{self._payload.get('uid', '')}"

        before_channels = (
            set(self.app.lightshow.patch.devices.keys())
            if "patch_channels" in self.scopes
            else set()
        )
        current_before = _capture_scopes(self.app.lightshow, self.scopes)
        if self.supports_drag and not commit:
            drag_cache.setdefault(drag_key, current_before)

        handler = getattr(self.app.viz_commands, self.handler_name)
        result: dict[str, typing.Any] = handler(self._payload)

        if not result.get("ok"):
            self.can_undo = False
            if commit:
                drag_cache.pop(drag_key, None)
            return result

        if self.supports_drag and not commit:
            self.can_undo = False
            return result

        self._before = (
            drag_cache.pop(drag_key, current_before)
            if self.supports_drag
            else current_before
        )
        self._after = _capture_scopes(self.app.lightshow, self.scopes)
        if "patch_channels" in self.scopes:
            after_channels = set(self.app.lightshow.patch.devices.keys())
            self._added_channels = sorted(after_channels - before_channels)
        self.can_undo = True
        return result

    def undo(self) -> None:
        """Revert the lightshow to its pre-action snapshot."""
        if "patch_channels" in self.scopes and self._added_channels:
            self._saved_devices = {}
            for ch in self._added_channels:
                dev = self.app.lightshow.patch.unpatch_device(ch)
                if dev is not None:
                    self._saved_devices[ch] = dev
        _restore_scopes(self.app.lightshow, self._before)
        self.app.lightshow.set_modified()
        if hasattr(self.app, "publish_patch"):
            self.app.publish_patch()
        if self.emits_patch_changed or self._added_channels:
            self.app.emit("patch.changed")

    def redo(self) -> None:
        """Re-apply the post-action snapshot."""
        _restore_scopes(self.app.lightshow, self._after)
        if "patch_channels" in self.scopes and self._saved_devices:
            for ch, dev in self._saved_devices.items():
                self.app.lightshow.patch.devices[ch] = dev
            self.app.lightshow.patch._numpy_cache_dirty = True  # noqa: SLF001
        self.app.lightshow.set_modified()
        if hasattr(self.app, "publish_patch"):
            self.app.publish_patch()
        if self.emits_patch_changed or self._saved_devices:
            self.app.emit("patch.changed")


# --- Plot-only fixtures -----------------------------------------------------


class PlotAddAction(_PlotSnapshotAction):
    """Add a plot-only fixture (or patch directly when ``channel`` is provided)."""

    name = "plot.add"
    scopes = ("plot_fixtures", "patch_channels")
    handler_name = "_viz_plot_add"


class PlotAddBatchAction(_PlotSnapshotAction):
    """Add multiple plot-only fixtures atomically."""

    name = "plot.add_batch"
    scopes = ("plot_fixtures",)
    handler_name = "_viz_plot_add_batch"


class PlotUpdateAction(_PlotSnapshotAction):
    """Update properties of a plot-only fixture."""

    name = "plot.update"
    scopes = ("plot_fixtures",)
    handler_name = "_viz_plot_update"
    supports_drag = True


class PlotDeleteAction(_PlotSnapshotAction):
    """Delete a plot-only fixture."""

    name = "plot.delete"
    scopes = ("plot_fixtures",)
    handler_name = "_viz_plot_delete"


class PlotAssignChannelAction(_PlotSnapshotAction):
    """Promote a plot-only fixture to a console channel."""

    name = "plot.assign_channel"
    scopes = ("plot_fixtures", "patch_channels")
    handler_name = "_viz_plot_assign_channel"
    emits_patch_changed = True


class PlotAssignBatchAction(_PlotSnapshotAction):
    """Promote multiple plot-only fixtures to console channels."""

    name = "plot.assign_batch"
    scopes = ("plot_fixtures", "patch_channels")
    handler_name = "_viz_plot_assign_batch"
    emits_patch_changed = True


# --- Lighting pipes ---------------------------------------------------------


class PipeAddAction(_PlotSnapshotAction):
    """Add a lighting pipe."""

    name = "pipe.add"
    scopes = ("lighting_pipes",)
    handler_name = "_viz_pipe_add"


class PipeUpdateAction(_PlotSnapshotAction):
    """Update a lighting pipe (and optionally rigged fixtures)."""

    name = "pipe.update"
    scopes = ("lighting_pipes", "plot_fixtures", "device_3d")
    handler_name = "_viz_pipe_update"
    supports_drag = True
    emits_patch_changed = True


class PipeDeleteAction(_PlotSnapshotAction):
    """Delete a lighting pipe."""

    name = "pipe.delete"
    scopes = ("lighting_pipes",)
    handler_name = "_viz_pipe_delete"


# --- Draperies / soft goods -------------------------------------------------


class DraperyAddAction(_PlotSnapshotAction):
    """Add a drapery / soft good."""

    name = "drapery.add"
    scopes = ("draperies",)
    handler_name = "_viz_drapery_add"


class DraperyUpdateAction(_PlotSnapshotAction):
    """Update a drapery / soft good."""

    name = "drapery.update"
    scopes = ("draperies",)
    handler_name = "_viz_drapery_update"
    supports_drag = True


class DraperyDeleteAction(_PlotSnapshotAction):
    """Delete a drapery / soft good."""

    name = "drapery.delete"
    scopes = ("draperies",)
    handler_name = "_viz_drapery_delete"


# --- Focus points -----------------------------------------------------------


class FocusPointAddAction(_PlotSnapshotAction):
    """Add a named 3D focus point."""

    name = "focus_point.add"
    scopes = ("focus_points",)
    handler_name = "_viz_focus_point_add"


class FocusPointUpdateAction(_PlotSnapshotAction):
    """Update a named focus point and re-aim linked fixtures."""

    name = "focus_point.update"
    scopes = ("focus_points", "plot_fixtures", "device_3d")
    handler_name = "_viz_focus_point_update"
    supports_drag = True
    emits_patch_changed = True


class FocusPointDeleteAction(_PlotSnapshotAction):
    """Delete a named focus point and detach linked fixtures."""

    name = "focus_point.delete"
    scopes = ("focus_points", "plot_fixtures", "device_3d")
    handler_name = "_viz_focus_point_delete"
    emits_patch_changed = True


# --- 2D annotations / dimensions / axes -------------------------------------


class AnnotationAddAction(_PlotSnapshotAction):
    """Add a 2D dimension, stage axis, or note."""

    name = "annotation.add"
    scopes = ("annotations",)
    handler_name = "_viz_annotation_add"


class AnnotationUpdateAction(_PlotSnapshotAction):
    """Update a 2D annotation."""

    name = "annotation.update"
    scopes = ("annotations",)
    handler_name = "_viz_annotation_update"
    supports_drag = True


class AnnotationDeleteAction(_PlotSnapshotAction):
    """Delete a 2D annotation."""

    name = "annotation.delete"
    scopes = ("annotations",)
    handler_name = "_viz_annotation_delete"


# --- Plan layers & background underlay --------------------------------------


class LayerUpsertAction(_PlotSnapshotAction):
    """Create or update a plan layer."""

    name = "layer.upsert"
    scopes = ("plan_layers",)
    handler_name = "_viz_layer_upsert"


class LayerDeleteAction(_PlotSnapshotAction):
    """Delete a plan layer and reassign its objects."""

    name = "layer.delete"
    scopes = (
        "plan_layers",
        "plot_fixtures",
        "lighting_pipes",
        "draperies",
        "focus_points",
        "annotations",
        "device_3d",
    )
    handler_name = "_viz_layer_delete"
    emits_patch_changed = True


class UnderlayUpsertAction(_PlotSnapshotAction):
    """Create or update a 2D/3D plan underlay."""

    name = "underlay.upsert"
    scopes = ("plan_underlays",)
    handler_name = "_viz_underlay_upsert"


class UnderlayDeleteAction(_PlotSnapshotAction):
    """Delete a plan underlay by uid."""

    name = "underlay.delete"
    scopes = ("plan_underlays",)
    handler_name = "_viz_underlay_delete"


PLOT_ACTION_CLASSES: tuple[type[_PlotSnapshotAction], ...] = (
    PlotAddAction,
    PlotAddBatchAction,
    PlotUpdateAction,
    PlotDeleteAction,
    PlotAssignChannelAction,
    PlotAssignBatchAction,
    PipeAddAction,
    PipeUpdateAction,
    PipeDeleteAction,
    DraperyAddAction,
    DraperyUpdateAction,
    DraperyDeleteAction,
    FocusPointAddAction,
    FocusPointUpdateAction,
    FocusPointDeleteAction,
    AnnotationAddAction,
    AnnotationUpdateAction,
    AnnotationDeleteAction,
    LayerUpsertAction,
    LayerDeleteAction,
    UnderlayUpsertAction,
    UnderlayDeleteAction,
)
