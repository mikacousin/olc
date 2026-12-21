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
"""Undoable ActionRegistry actions for 3D/2D scene objects and mesh assets."""

from __future__ import annotations

import copy
import hashlib
import pathlib
import typing
import uuid
from typing import Any

import numpy as np

from olc.core.action import Action
from olc.show.scene import (
    SceneAsset,
    SceneObject,
    classify_scene_object_kind,
    parse_obj_mesh,
)

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication


class _SceneSnapshotAction(Action):
    """Base undoable action snapshotting ``lightshow.scene_objects`` (+ assets)."""

    can_undo = True
    include_assets: bool = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self._before_objs: list[dict[str, Any]] = []
        self._after_objs: list[dict[str, Any]] = []
        self._before_assets: dict[str, SceneAsset] = {}
        self._after_assets: dict[str, SceneAsset] = {}
        self.commit: bool = True

    def _capture(self) -> tuple[list[dict[str, Any]], dict[str, SceneAsset]]:
        show = self.app.lightshow
        objs = [obj.to_dict() for obj in (getattr(show, "scene_objects", None) or ())]
        assets = (
            dict(getattr(show, "scene_assets", None) or {})
            if self.include_assets
            else {}
        )
        return objs, assets

    def _restore(
        self, objs: list[dict[str, Any]], assets: dict[str, SceneAsset]
    ) -> None:
        show = self.app.lightshow
        show.scene_objects = [SceneObject.from_dict(copy.deepcopy(d)) for d in objs]
        if self.include_assets:
            show.scene_assets = dict(assets)
        self._notify()

    def _notify(self) -> None:
        self.app.lightshow.set_modified()
        if hasattr(self.app, "publish_patch"):
            self.app.publish_patch()
        self.app.emit("scene.changed")
        self.app.emit("patch.changed")

    def undo(self) -> None:
        """Restore previous scene objects (and assets if captured)."""
        self._restore(self._before_objs, self._before_assets)

    def redo(self) -> None:
        """Re-apply scene objects (and assets if captured)."""
        self._restore(self._after_objs, self._after_assets)


class SceneCreateAction(_SceneSnapshotAction):
    """Create a new ``SceneObject`` (parametric primitive or asset instance)."""

    name = "scene.create"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.payload: dict[str, Any] = {}
        self.created_uid: str = ""

    def configure(
        self,
        params: dict[str, Any] | None = None,
        **kwargs: Any,  # noqa: ANN401
    ) -> None:
        """Configure new SceneObject parameters."""
        merged = dict(params or {})
        merged.update(kwargs)
        self.payload = merged
        self.commit = bool(self.payload.pop("commit", True))

    @property
    def description(self) -> str:
        """Human-readable description for undo history."""
        lbl = str(self.payload.get("name") or self.payload.get("primitive") or "Object")
        return f"Add Scene Object {lbl}"

    def execute(self) -> dict[str, Any]:
        """Create and append the configured ``SceneObject``."""
        self._before_objs, self._before_assets = self._capture()
        obj = SceneObject.from_dict(self.payload)
        self.created_uid = obj.uid
        self.app.lightshow.scene_objects.append(obj)
        self._after_objs, self._after_assets = self._capture()
        self.can_undo = self.commit
        self._notify()
        return {"ok": True, "uid": obj.uid, "scene_object": obj.to_dict()}


class SceneUpdateAction(_SceneSnapshotAction):
    """Update properties/transform on an existing ``SceneObject`` by ``uid``."""

    name = "scene.update"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.uid: str = ""
        self.updates: dict[str, Any] = {}

    def configure(self, uid: str, **updates: Any) -> None:  # noqa: ANN401
        """Configure target ``uid`` and fields to update."""
        self.uid = str(uid)
        self.updates = dict(updates)
        self.commit = bool(self.updates.pop("commit", True))

    @property
    def description(self) -> str:
        """Human-readable description for undo history."""
        return "Update Scene Object"

    def execute(self) -> dict[str, Any]:
        """Apply updates to the matching ``SceneObject``."""
        drag_cache: dict[str, dict[str, Any]] | None = getattr(
            self.app, "_viz_drag_snapshots", None
        )
        if drag_cache is None:
            drag_cache = {}
            self.app._viz_drag_snapshots = drag_cache  # noqa: SLF001
        drag_key = f"scene.update:{self.uid}"
        cur_objs, cur_assets = self._capture()
        if not self.commit:
            drag_cache.setdefault(drag_key, {"objs": cur_objs, "assets": cur_assets})

        target = next(
            (o for o in self.app.lightshow.scene_objects if o.uid == self.uid),
            None,
        )
        if target is None:
            if self.commit:
                drag_cache.pop(drag_key, None)
            return {"ok": False, "error": f"Unknown scene object {self.uid}"}

        for key in (
            "name",
            "kind",
            "primitive",
            "asset_id",
            "position",
            "rotation",
            "scale",
            "size",
            "color",
            "material",
            "layer",
            "group_id",
            "visible",
            "locked",
            "skirt",
            "railings",
            "step_count",
        ):
            if key in self.updates and self.updates[key] is not None:
                setattr(target, key, self.updates[key])
        target.__post_init__()

        if not self.commit:
            self.can_undo = False
            self._notify()
            return {"ok": True, "uid": target.uid, "scene_object": target.to_dict()}

        snap = drag_cache.pop(drag_key, None)
        if snap is not None:
            self._before_objs = snap["objs"]
            self._before_assets = snap["assets"]
        else:
            self._before_objs, self._before_assets = cur_objs, cur_assets
        self._after_objs, self._after_assets = self._capture()
        self.can_undo = True
        self._notify()
        return {"ok": True, "uid": target.uid, "scene_object": target.to_dict()}


class SceneDeleteAction(_SceneSnapshotAction):
    """Delete a ``SceneObject`` by ``uid``."""

    name = "scene.delete"
    include_assets = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.uid: str = ""

    def configure(self, uid: str) -> None:
        """Configure target ``uid`` to delete."""
        self.uid = str(uid)

    @property
    def description(self) -> str:
        """Human-readable description for undo history."""
        return "Delete Scene Object"

    def execute(self) -> dict[str, Any]:
        """Remove the matching ``SceneObject`` (and prune unreferenced assets)."""
        self._before_objs, self._before_assets = self._capture()
        show = self.app.lightshow
        before_len = len(show.scene_objects)
        show.scene_objects = [o for o in show.scene_objects if o.uid != self.uid]
        if len(show.scene_objects) == before_len:
            return {"ok": False, "error": f"Unknown scene object {self.uid}"}
        used_ids = {o.asset_id for o in show.scene_objects if o.asset_id}
        show.scene_assets = {
            aid: a for aid, a in show.scene_assets.items() if aid in used_ids
        }
        self._after_objs, self._after_assets = self._capture()
        self._notify()
        return {"ok": True, "uid": self.uid}


class SceneDuplicateAction(_SceneSnapshotAction):
    """Duplicate an existing ``SceneObject`` with a small XY offset."""

    name = "scene.duplicate"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.uid: str = ""
        self.offset: tuple[float, float, float] = (0.5, 0.0, 0.0)

    def configure(
        self, uid: str, offset: tuple[float, float, float] = (0.5, 0.0, 0.0)
    ) -> None:
        """Configure source ``uid`` and position offset."""
        self.uid = str(uid)
        self.offset = (float(offset[0]), float(offset[1]), float(offset[2]))

    @property
    def description(self) -> str:
        """Human-readable description for undo history."""
        return "Duplicate Scene Object"

    def execute(self) -> dict[str, Any]:
        """Clone the target ``SceneObject`` and append to ``scene_objects``."""
        self._before_objs, self._before_assets = self._capture()
        src = next(
            (o for o in self.app.lightshow.scene_objects if o.uid == self.uid),
            None,
        )
        if src is None:
            return {"ok": False, "error": f"Unknown scene object {self.uid}"}
        data = src.to_dict()
        data["uid"] = str(uuid.uuid4())
        data["name"] = f"{src.name} (Copy)"
        data["locked"] = False
        data["position"] = [
            round(src.position[0] + self.offset[0], 4),
            round(src.position[1] + self.offset[1], 4),
            round(src.position[2] + self.offset[2], 4),
        ]
        dup = SceneObject.from_dict(data)
        self.app.lightshow.scene_objects.append(dup)
        self._after_objs, self._after_assets = self._capture()
        self._notify()
        return {"ok": True, "uid": dup.uid, "scene_object": dup.to_dict()}


def _load_model_asset(path: pathlib.Path) -> SceneAsset:
    """Decode ``.obj``, ``.glb``, or ``.3ds`` into a floor-snapped ``SceneAsset``."""
    raw = path.read_bytes()
    ext = path.suffix.lower()
    stem = path.stem or "Model"
    if ext == ".obj":
        return parse_obj_mesh(raw, name=stem)

    if ext == ".glb":
        from olc.files.eos.a3d import (  # pylint: disable=import-outside-toplevel
            _decode_glb_mesh_data,
        )

        verts, norms, indices, uvs, pbr = _decode_glb_mesh_data(raw)
        if not verts or not indices:
            raise ValueError(f"Empty or invalid GLB mesh: {path.name}")
        pts = np.asarray(verts, dtype=np.float64)
        cx = float((pts[:, 0].min() + pts[:, 0].max()) * 0.5)
        cy = float((pts[:, 1].min() + pts[:, 1].max()) * 0.5)
        cz = float(pts[:, 2].min())
        pts -= np.array([cx, cy, cz], dtype=np.float64)
        aid = f"glb:{hashlib.sha1(raw).hexdigest()[:12]}"
        col = (
            list(pbr["base_color"])
            if pbr and "base_color" in pbr
            else [0.45, 0.45, 0.50]
        )
        return SceneAsset(
            asset_id=aid,
            name=stem,
            vertices=np.round(pts, 5).tolist(),
            normals=[[round(float(c), 5) for c in n] for n in norms],
            indices=list(indices),
            uvs=[list(u) for u in uvs] if uvs else [],
            default_color=col,
            default_material=dict(pbr) if pbr else None,
        )

    if ext == ".3ds":
        from olc.files.mvr.mesh3ds import (  # pylint: disable=import-outside-toplevel
            decode_3ds,
        )

        prims = decode_3ds(raw)
        if not prims:
            raise ValueError(f"Empty or invalid 3DS mesh: {path.name}")
        v_chunks: list[np.ndarray] = []
        n_chunks: list[np.ndarray] = []
        i_chunks: list[np.ndarray] = []
        v_base = 0
        for prim in prims:
            v_np, n_np, i_np = prim.as_numpy()
            if v_np.shape[0] == 0:
                continue
            v_chunks.append(v_np)
            n_chunks.append(n_np)
            i_chunks.append(i_np + v_base)
            v_base += int(v_np.shape[0])
        if not v_chunks:
            raise ValueError(f"No geometry in 3DS file: {path.name}")
        pts = np.concatenate(v_chunks, axis=0)
        cx = float((pts[:, 0].min() + pts[:, 0].max()) * 0.5)
        cy = float((pts[:, 1].min() + pts[:, 1].max()) * 0.5)
        cz = float(pts[:, 2].min())
        pts -= np.array([cx, cy, cz], dtype=np.float64)
        n_all = np.concatenate(n_chunks, axis=0)
        i_all = np.concatenate(i_chunks, axis=0)
        aid = f"3ds:{hashlib.sha1(raw).hexdigest()[:12]}"
        col = [round(float(c), 4) for c in prims[0].color[:3]]
        return SceneAsset(
            asset_id=aid,
            name=stem,
            vertices=np.round(pts, 5).tolist(),
            normals=np.round(n_all, 5).tolist(),
            indices=i_all.astype(int).tolist(),
            default_color=col,
        )

    raise ValueError(f"Unsupported 3D model format '{ext}' (use .glb, .obj, or .3ds)")


class SceneImportModelAction(_SceneSnapshotAction):
    """Import a `.glb`, `.obj`, or `.3ds` file as a ``SceneAsset`` + ``SceneObject``."""

    name = "scene.import_model"
    include_assets = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.path: pathlib.Path = pathlib.Path()
        self.position: list[float] = [0.0, 0.0, 0.0]

    def configure(
        self, path: str | pathlib.Path, position: list[float] | None = None
    ) -> None:
        """Configure file path and optional spawn position."""
        self.path = pathlib.Path(path)
        self.position = list(position) if position is not None else [0.0, 0.0, 0.0]

    @property
    def description(self) -> str:
        """Human-readable description for undo history."""
        return f"Import 3D Model {self.path.name}"

    def execute(self) -> dict[str, Any]:
        """Load the 3D model, register ``SceneAsset``, and spawn a ``SceneObject``."""
        if not self.path.is_file():
            return {"ok": False, "error": f"File not found: {self.path}"}
        self._before_objs, self._before_assets = self._capture()
        asset = _load_model_asset(self.path)
        show = self.app.lightshow
        show.scene_assets[asset.asset_id] = asset
        pts = np.asarray(asset.vertices, dtype=np.float64) if asset.vertices else None
        size_xyz = (
            (
                float(pts[:, 0].max() - pts[:, 0].min()),
                float(pts[:, 1].max() - pts[:, 1].min()),
                float(pts[:, 2].max() - pts[:, 2].min()),
            )
            if pts is not None and len(pts) > 0
            else (1.0, 1.0, 1.0)
        )
        obj = SceneObject(
            name=asset.name or self.path.stem,
            kind=classify_scene_object_kind(asset.name, "", size_xyz),
            asset_id=asset.asset_id,
            position=self.position,
            color=list(asset.default_color),
            material=dict(asset.default_material) if asset.default_material else None,
        )
        show.scene_objects.append(obj)
        self._after_objs, self._after_assets = self._capture()
        self._notify()
        return {"ok": True, "uid": obj.uid, "scene_object": obj.to_dict()}
