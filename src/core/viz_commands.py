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
"""Visualizer (olc-viz) ZMQ command handlers extracted from CoreApplication."""

from __future__ import annotations

import typing

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication


class VizCommandHandler:
    """Handle incoming JSON commands from the external visualizer (olc-viz)."""

    def __init__(self, app: CoreApplication) -> None:
        self.app = app

    @staticmethod
    def encode_scenery_bin(meshes: list[dict[str, typing.Any]]) -> bytes:
        """Encode scenery meshes into compact little-endian `OLCS` v1 binary payload."""
        import json as _json  # pylint: disable=import-outside-toplevel
        import struct as _struct  # pylint: disable=import-outside-toplevel

        import numpy as _np  # pylint: disable=import-outside-toplevel

        chunks: list[bytes] = [_struct.pack("<4sII", b"OLCS", 1, len(meshes))]
        for mesh in meshes:
            meta: dict[str, typing.Any] = {
                "name": str(mesh.get("name") or ""),
                "layer": str(mesh.get("layer") or ""),
                "color": list(mesh.get("color") or [0.45, 0.45, 0.50]),
            }
            if mesh.get("material") is not None:
                meta["material"] = mesh["material"]
            meta_bytes = _json.dumps(meta, separators=(",", ":")).encode("utf-8")

            raw_v = mesh.get("vertices") or ()
            raw_n = mesh.get("normals") or ()
            raw_i = mesh.get("indices") or ()
            v_arr = (
                _np.asarray(raw_v, dtype="<f4").reshape(-1, 3)
                if len(raw_v) > 0
                else _np.empty((0, 3), dtype="<f4")
            )
            n_arr = (
                _np.asarray(raw_n, dtype="<f4").reshape(-1, 3)
                if len(raw_n) > 0
                else _np.empty((0, 3), dtype="<f4")
            )
            i_arr = (
                _np.asarray(raw_i, dtype="<u4").reshape(-1)
                if len(raw_i) > 0
                else _np.empty((0,), dtype="<u4")
            )
            chunks.append(_struct.pack("<I", len(meta_bytes)))
            chunks.append(meta_bytes)
            chunks.append(_struct.pack("<I", int(v_arr.shape[0])))
            chunks.append(v_arr.tobytes())
            chunks.append(_struct.pack("<I", int(n_arr.shape[0])))
            chunks.append(n_arr.tobytes())
            chunks.append(_struct.pack("<I", int(i_arr.shape[0])))
            chunks.append(i_arr.tobytes())
        return b"".join(chunks)

    def handle(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any] | bytes:
        """Handle incoming JSON command from external visualizer (olc-viz)."""
        cmd = payload.get("cmd")
        if cmd == "get_scenery_bin":
            return self.encode_scenery_bin(
                list(getattr(self.app.lightshow, "scenery", ()))
            )
        if cmd == "get_scene_assets_bin":
            from olc.show.scene import (  # pylint: disable=import-outside-toplevel
                encode_scene_assets_bin,
            )

            return encode_scene_assets_bin(
                getattr(self.app.lightshow, "scene_assets", None) or {}
            )
        if cmd == "get_scenery":
            return {"scenery": list(getattr(self.app.lightshow, "scenery", ()))}
        if cmd == "get_gobo":
            gobo_id = str(payload.get("id", ""))
            asset = self.app.lightshow.gobo_library.get(gobo_id)
            if asset is not None and asset.data:
                return asset.data
            return {"ok": False, "error": f"Unknown gobo {gobo_id}"}
        if cmd == "get_gdtf_geometry":
            gdtf_id = str(payload.get("gdtf_id", "")).strip()
            quality = str(payload.get("quality", "standard")).strip().lower()
            if not gdtf_id:
                return {"ok": False, "error": "Missing gdtf_id"}
            from olc.devices.gdtf import (  # pylint: disable=import-outside-toplevel
                extract_gdtf_geometry_payload,
            )

            lib = getattr(self.app.lightshow, "fixture_library", None)
            if lib is not None:
                for defn in lib.all():
                    if getattr(defn, "gdtf_id", "") == gdtf_id:
                        gpath = getattr(defn, "gdtf_path", "")
                        if gpath:
                            geom = extract_gdtf_geometry_payload(gpath, quality=quality)
                            if geom is not None:
                                return geom
            return {"ok": False, "error": f"No GDTF geometry for {gdtf_id}"}
        if cmd == "batch":
            return self.app._run_viz_action(lambda: self._handle_batch(payload))
        return self.app._run_viz_action(
            lambda: self._dispatch_mutating_unlocked(payload)
        )

    def _handle_batch(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Execute a list of mutating viz commands inside one atomic Undo step."""
        label = str(payload.get("label") or "Batch edit")
        commands = payload.get("commands")
        if not isinstance(commands, list):
            return {"ok": False, "error": "Invalid batch commands"}
        results: list[dict[str, typing.Any]] = []
        with self.app.history.batch(label):
            for sub in commands:
                if isinstance(sub, dict):
                    results.append(self._dispatch_mutating_unlocked(sub))
        return {"ok": True, "count": len(results), "results": results}

    def _dispatch_mutating_unlocked(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Execute a single mutating viz command (caller holds ``_viz_lock``)."""
        cmd = payload.get("cmd")
        if cmd == "create_scene_object":
            params = {k: v for k, v in payload.items() if k != "cmd"}
            return typing.cast(
                "dict[str, typing.Any]",
                self.app.action_registry.execute("scene.create", params),
            )
        if cmd == "update_scene_object":
            uid = str(payload.get("uid") or "")
            updates = {k: v for k, v in payload.items() if k not in ("cmd", "uid")}
            return typing.cast(
                "dict[str, typing.Any]",
                self.app.action_registry.execute("scene.update", uid, **updates),
            )
        if cmd == "delete_scene_object":
            uid = str(payload.get("uid") or "")
            return typing.cast(
                "dict[str, typing.Any]",
                self.app.action_registry.execute("scene.delete", uid),
            )
        if cmd == "duplicate_scene_object":
            uid = str(payload.get("uid") or "")
            raw_off = payload.get("offset")
            offset = (
                (float(raw_off[0]), float(raw_off[1]), float(raw_off[2]))
                if isinstance(raw_off, (list, tuple)) and len(raw_off) >= 3
                else (0.5, 0.0, 0.0)
            )
            return typing.cast(
                "dict[str, typing.Any]",
                self.app.action_registry.execute("scene.duplicate", uid, offset=offset),
            )
        if cmd == "import_scene_model":
            path = str(payload.get("path") or "")
            pos = payload.get("position")
            return typing.cast(
                "dict[str, typing.Any]",
                self.app.action_registry.execute(
                    "scene.import_model", path, position=pos
                ),
            )
        if cmd == "set_focus":
            device_id = int(payload["device_id"])
            raw_target = payload["target"]
            target = (float(raw_target[0]), float(raw_target[1]), float(raw_target[2]))
            commit = bool(payload.get("commit", True))
            part_num = int(payload["part"]) if payload.get("part") is not None else None

            def _do_focus() -> dict[str, typing.Any]:
                if part_num is not None and part_num >= 2:
                    ok = self.app.action_registry.execute(
                        "patch.update_part",
                        device_id,
                        part_num,
                        {"focus_point": target, "focus_point_uid": ""},
                        commit,
                    )
                    if not ok:
                        return {
                            "ok": False,
                            "error": f"Unknown device {device_id} part {part_num}",
                        }
                    self.app.publish_patch()
                    return {"ok": True, "focus_point": list(target)}
                self.app.action_registry.execute(
                    "device.set_focus", device_id, target, commit
                )
                dev = self.app.lightshow.patch.devices.get(device_id)
                if dev is None:
                    return {"ok": False, "error": f"Unknown device {device_id}"}
                return {"ok": True, "focus_point": list(dev.focus_point)}

            return _do_focus()

        if cmd == "set_3d":
            device_id = int(payload["device_id"])
            commit = bool(payload.get("commit", True))
            part_num = int(payload["part"]) if payload.get("part") is not None else None
            kwargs_3d: dict[str, typing.Any] = {"commit": commit}
            for key in ("position", "focus_point", "orientation"):
                if key in payload and payload[key] is not None:
                    raw = payload[key]
                    kwargs_3d[key] = (float(raw[0]), float(raw[1]), float(raw[2]))
            for opt_key in ("beam_angle", "beam_ratio", "beam_rotation"):
                if opt_key in payload and payload[opt_key] is not None:
                    kwargs_3d[opt_key] = float(payload[opt_key])
            if "shutters" in payload:
                kwargs_3d["shutters"] = payload["shutters"]
                kwargs_3d["has_shutters"] = True
            if "static_gobo" in payload and payload["static_gobo"] is not None:
                kwargs_3d["static_gobo"] = str(payload["static_gobo"])
            if (
                "static_gobo_rotation" in payload
                and payload["static_gobo_rotation"] is not None
            ):
                kwargs_3d["static_gobo_rotation"] = float(
                    payload["static_gobo_rotation"]
                )
            if "static_iris" in payload and payload["static_iris"] is not None:
                kwargs_3d["static_iris"] = float(payload["static_iris"])
            if "beam_softness" in payload and payload["beam_softness"] is not None:
                kwargs_3d["beam_softness"] = float(payload["beam_softness"])
            if "accessories" in payload and payload["accessories"] is not None:
                kwargs_3d["accessories"] = list(payload["accessories"])
            if "placed" in payload and payload["placed"] is not None:
                kwargs_3d["placed"] = bool(payload["placed"])
            has_gel = "gel" in payload and payload["gel"] is not None
            new_gel = str(payload["gel"]).strip() if has_gel else ""
            has_layer = "layer" in payload and payload["layer"] is not None
            new_layer = str(payload["layer"]).strip() if has_layer else ""
            has_notes = "notes" in payload and payload["notes"] is not None
            new_notes = str(payload["notes"]) if has_notes else ""
            has_fp_uid = (
                "focus_point_uid" in payload and payload["focus_point_uid"] is not None
            )
            new_fp_uid = str(payload["focus_point_uid"]).strip() if has_fp_uid else ""
            has_explicit_fp = (
                "focus_point" in payload and payload["focus_point"] is not None
            )

            def _do_3d() -> dict[str, typing.Any]:
                if has_fp_uid and new_fp_uid and not has_explicit_fp:
                    target_fp = next(
                        (
                            fp
                            for fp in getattr(self.app.lightshow, "focus_points", ())
                            if fp.uid == new_fp_uid
                        ),
                        None,
                    )
                    if target_fp is not None:
                        kwargs_3d["focus_point"] = (
                            float(target_fp.x),
                            float(target_fp.y),
                            float(target_fp.z),
                        )
                if part_num is not None and part_num >= 2:
                    part_updates: dict[str, typing.Any] = {
                        k: v
                        for k, v in kwargs_3d.items()
                        if k not in ("commit", "has_shutters")
                    }
                    if "position" in part_updates and "placed" not in part_updates:
                        part_updates["placed"] = True
                    if has_gel:
                        from olc.devices.color_pick.gels import (  # pylint: disable=import-outside-toplevel
                            resolve_gel_hex,
                        )

                        part_updates["gel"] = new_gel
                        part_updates["gel_color"] = (
                            resolve_gel_hex(new_gel) if new_gel else ""
                        )
                    if has_layer:
                        part_updates["layer"] = new_layer
                    if has_notes:
                        part_updates["notes"] = new_notes
                    if has_fp_uid:
                        part_updates["focus_point_uid"] = new_fp_uid
                    elif has_explicit_fp:
                        part_updates["focus_point_uid"] = ""
                    ok = self.app.action_registry.execute(
                        "patch.update_part",
                        device_id,
                        part_num,
                        part_updates,
                        commit,
                    )
                    dev = self.app.lightshow.patch.devices.get(device_id)
                    part = dev.get_part(part_num) if dev is not None else None
                    if not ok or part is None:
                        return {
                            "ok": False,
                            "error": f"Unknown device {device_id} part {part_num}",
                        }
                    self.app.publish_patch()
                    return {
                        "ok": True,
                        "position": list(part.position),
                        "focus_point": list(part.focus_point),
                        "focus_point_uid": part.focus_point_uid,
                        "orientation": list(part.orientation),
                        "beam_angle": float(part.beam_angle),
                        "beam_ratio": float(part.beam_ratio),
                    }
                if len(kwargs_3d) > 1:
                    self.app.action_registry.execute(
                        "device.set_3d", device_id, **kwargs_3d
                    )
                dev = self.app.lightshow.patch.devices.get(device_id)
                if dev is None:
                    return {"ok": False, "error": f"Unknown device {device_id}"}
                extra_changed = False
                if has_gel:
                    from olc.devices.color_pick.gels import (  # pylint: disable=import-outside-toplevel
                        resolve_gel_hex,
                    )

                    dev.gel = new_gel
                    dev.gel_color = resolve_gel_hex(new_gel) if new_gel else ""
                    extra_changed = True
                if has_layer:
                    dev.layer = new_layer
                    extra_changed = True
                if has_notes and dev.notes != new_notes:
                    self.app.action_registry.execute(
                        "patch.set_device_notes", device_id, new_notes
                    )
                    self.app.publish_patch()
                if has_fp_uid:
                    dev.focus_point_uid = new_fp_uid
                    extra_changed = True
                elif has_explicit_fp and dev.focus_point_uid:
                    dev.focus_point_uid = ""
                    extra_changed = True
                if extra_changed:
                    if commit:
                        self.app.lightshow.set_modified()
                    self.app.publish_patch()
                    self.app.emit("patch.changed")
                return {
                    "ok": True,
                    "position": list(dev.position),
                    "focus_point": list(dev.focus_point),
                    "focus_point_uid": dev.focus_point_uid,
                    "orientation": list(dev.orientation),
                    "beam_angle": float(dev.beam_angle),
                    "beam_ratio": float(dev.beam_ratio),
                    "beam_rotation": float(dev.beam_rotation),
                    "gel": dev.gel,
                    "gel_color": dev.gel_color,
                    "layer": dev.layer,
                    "notes": dev.notes,
                }

            return _do_3d()

        if cmd == "set_stage":
            kwargs: dict[str, typing.Any] = {
                k: payload[k]
                for k in (
                    "enabled",
                    "width",
                    "depth",
                    "color",
                    "grid_spacing",
                    "fog_density",
                    "user_origin",
                )
                if k in payload
            }
            commit = bool(payload.get("commit", True))

            def _do_stage() -> dict[str, typing.Any]:
                self.app.action_registry.execute(
                    "stage.update", commit=commit, **kwargs
                )
                return {"ok": True, "stage": self.app.lightshow.stage.to_dict()}

            return _do_stage()

        viz_plot_actions: dict[str, str] = {
            "plot_add": "plot.add",
            "plot_add_batch": "plot.add_batch",
            "plot_update": "plot.update",
            "plot_delete": "plot.delete",
            "plot_assign_channel": "plot.assign_channel",
            "plot_assign_batch": "plot.assign_batch",
            "pipe_add": "pipe.add",
            "pipe_update": "pipe.update",
            "pipe_delete": "pipe.delete",
            "drapery_add": "drapery.add",
            "drapery_update": "drapery.update",
            "drapery_delete": "drapery.delete",
            "focus_point_add": "focus_point.add",
            "focus_point_update": "focus_point.update",
            "focus_point_delete": "focus_point.delete",
            "annotation_add": "annotation.add",
            "annotation_update": "annotation.update",
            "annotation_delete": "annotation.delete",
            "layer_upsert": "layer.upsert",
            "layer_delete": "layer.delete",
            "underlay_upsert": "underlay.upsert",
            "underlay_delete": "underlay.delete",
        }
        action_name = viz_plot_actions.get(cmd)
        if action_name is not None:
            return typing.cast(
                dict[str, typing.Any],
                self.app.action_registry.execute(action_name, payload),
            )

        if cmd == "device_delete":
            return self._viz_device_delete(payload)

        if cmd == "undo":
            return self._viz_undo()

        if cmd == "redo":
            return self._viz_redo()

        if cmd == "import_mvr":
            return self._viz_import_mvr(payload)

        return {"ok": False, "error": f"Unknown command: {cmd}"}

    def _viz_device_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Unpatch and remove one or more patched devices via undoable patch actions."""
        raw_channels = payload.get("channels")
        candidates: list[int] = []
        if isinstance(raw_channels, list):
            for item in raw_channels:
                try:
                    ch = int(item)
                except (TypeError, ValueError):
                    continue
                if ch > 0 and ch not in candidates:
                    candidates.append(ch)
        elif payload.get("channel") is not None:
            try:
                ch = int(payload["channel"])
                if ch > 0:
                    candidates.append(ch)
            except (TypeError, ValueError):
                pass

        patch = self.app.lightshow.patch
        existing = [ch for ch in candidates if ch in patch.devices]
        if not existing:
            return {"ok": False, "error": "No matching patched fixtures to delete"}

        if len(existing) == 1:
            self.app.action_registry.execute("patch.unpatch_device", existing[0])
        else:
            self.app.action_registry.execute("patch.unpatch_batch", device_ids=existing)
        self.app.publish_patch()
        return {"ok": True, "deleted": existing}

    def _viz_undo(self) -> dict[str, typing.Any]:
        """Undo the last reversible action on behalf of the visualizer."""
        before = len(self.app.history.undo_stack)
        self.app.action_registry.execute("edit.undo")
        changed = len(self.app.history.undo_stack) != before
        if changed:
            self.app.publish_patch()
        return {"ok": True, "changed": changed}

    def _viz_redo(self) -> dict[str, typing.Any]:
        """Redo the last undone action on behalf of the visualizer."""
        before = len(self.app.history.redo_stack)
        self.app.action_registry.execute("edit.redo")
        changed = len(self.app.history.redo_stack) != before
        if changed:
            self.app.publish_patch()
        return {"ok": True, "changed": changed}

    def _viz_pipe_add(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Add an explicit lighting pipe segment to ``lightshow.lighting_pipes``."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            LightingPipe,
        )

        x0 = float(payload.get("x_min", -4.0))
        x1 = float(payload.get("x_max", 4.0))
        y0 = float(payload.get("y", 0.0))
        z0 = max(0.0, float(payload.get("z", 5.0)))
        raw_y2 = payload.get("y2")
        raw_z2 = payload.get("z2")
        y1 = float(raw_y2) if raw_y2 is not None else y0
        z1 = max(0.0, float(raw_z2)) if raw_z2 is not None else z0
        kind = str(payload.get("kind") or "pipe")
        seg_len = ((x1 - x0) ** 2 + (y1 - y0) ** 2 + (z1 - z0) ** 2) ** 0.5
        if kind in ("pipe", "truss_box", "truss_tri", "truss_flat") and seg_len < 0.2:
            x0, x1 = x0 - 2.0, x0 + 2.0
        name = str(payload.get("name") or "").strip()
        if not name:
            name = f"Pipe {len(self.app.lightshow.lighting_pipes) + 1}"
        pipe = LightingPipe(
            name=name,
            x_min=x0,
            x_max=x1,
            y=y0,
            z=z0,
            y2=y1 if abs(y1 - y0) > 1e-4 else None,
            z2=z1 if abs(z1 - z0) > 1e-4 else None,
            diameter=max(0.02, min(0.4, float(payload.get("diameter", 0.05)))),
            layer=str(payload.get("layer") or ""),
            kind=kind,
            truss_width=float(payload.get("truss_width") or 0.29),
            truss_height=float(payload.get("truss_height") or 0.29),
            bay_length=float(payload.get("bay_length") or 0.50),
            arc_radius=float(payload.get("arc_radius") or 2.0),
            arc_start_deg=float(payload.get("arc_start_deg", 0.0) or 0.0),
            arc_sweep_deg=float(payload.get("arc_sweep_deg", 180.0) or 180.0),
            rung_count=int(payload.get("rung_count") or 4),
            ladder_height=float(payload.get("ladder_height") or 2.5),
            color=str(payload.get("color") or ""),
        )
        self.app.lightshow.lighting_pipes.append(pipe)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": pipe.uid}

    def _viz_pipe_update(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Update a lighting pipe and optionally move rigged fixtures with it."""
        uid = str(payload.get("uid") or "")
        pipe = next(
            (p for p in self.app.lightshow.lighting_pipes if p.uid == uid), None
        )
        if pipe is None:
            return {"ok": False, "error": f"Unknown pipe: {uid}"}

        old_x0, old_y0, old_z0 = pipe.x_min, pipe.y, pipe.z
        old_x1, old_y1, old_z1 = pipe.x_max, pipe.effective_y2, pipe.effective_z2

        if "name" in payload and payload["name"] is not None:
            new_name = str(payload["name"]).strip()
            if new_name:
                pipe.name = new_name
        if "x_min" in payload and payload["x_min"] is not None:
            pipe.x_min = float(payload["x_min"])
        if "x_max" in payload and payload["x_max"] is not None:
            pipe.x_max = float(payload["x_max"])
        if "y" in payload and payload["y"] is not None:
            new_y = float(payload["y"])
            if "y2" not in payload and pipe.y2 is not None:
                pipe.y2 = pipe.y2 + (new_y - pipe.y)
            pipe.y = new_y
        if "y2" in payload:
            raw_y2 = payload["y2"]
            if raw_y2 is None or abs(float(raw_y2) - pipe.y) <= 1e-4:
                pipe.y2 = None
            else:
                pipe.y2 = float(raw_y2)
        if "z" in payload and payload["z"] is not None:
            new_z = max(0.0, float(payload["z"]))
            if "z2" not in payload and pipe.z2 is not None:
                pipe.z2 = max(0.0, pipe.z2 + (new_z - pipe.z))
            pipe.z = new_z
        if "z2" in payload:
            raw_z2 = payload["z2"]
            if raw_z2 is None or abs(max(0.0, float(raw_z2)) - pipe.z) <= 1e-4:
                pipe.z2 = None
            else:
                pipe.z2 = max(0.0, float(raw_z2))
        if "diameter" in payload and payload["diameter"] is not None:
            pipe.diameter = max(0.02, min(0.4, float(payload["diameter"])))
        if "layer" in payload and payload["layer"] is not None:
            pipe.layer = str(payload["layer"]).strip()
        if payload.get("kind") is not None:
            pipe.kind = str(payload["kind"])
        if payload.get("truss_width") is not None:
            pipe.truss_width = float(payload["truss_width"])
        if payload.get("truss_height") is not None:
            pipe.truss_height = float(payload["truss_height"])
        if payload.get("bay_length") is not None:
            pipe.bay_length = float(payload["bay_length"])
        if payload.get("arc_radius") is not None:
            pipe.arc_radius = float(payload["arc_radius"])
        if payload.get("arc_start_deg") is not None:
            pipe.arc_start_deg = float(payload["arc_start_deg"])
        if payload.get("arc_sweep_deg") is not None:
            pipe.arc_sweep_deg = float(payload["arc_sweep_deg"])
        if payload.get("rung_count") is not None:
            pipe.rung_count = int(payload["rung_count"])
        if payload.get("ladder_height") is not None:
            pipe.ladder_height = float(payload["ladder_height"])
        if payload.get("color") is not None:
            pipe.color = str(payload["color"])
        pipe.__post_init__()

        new_x0, new_y0, new_z0 = pipe.x_min, pipe.y, pipe.z
        new_x1, new_y1, new_z1 = pipe.x_max, pipe.effective_y2, pipe.effective_z2
        dx0, dy0, dz0 = new_x0 - old_x0, new_y0 - old_y0, new_z0 - old_z0
        dx1, dy1, dz1 = new_x1 - old_x1, new_y1 - old_y1, new_z1 - old_z1
        is_pure_translation = (
            abs(dx0 - dx1) <= 1e-3 and abs(dy0 - dy1) <= 1e-3 and abs(dz0 - dz1) <= 1e-3
        )
        dx, dy, dz = (dx0, dy0, dz0) if is_pure_translation else (0.0, 0.0, 0.0)
        move_fixtures = bool(payload.get("move_fixtures", True))
        moved = 0

        def _on_old_pipe(px: float, py: float, pz: float) -> bool:
            sdx, sdy = old_x1 - old_x0, old_y1 - old_y0
            len_sq = sdx * sdx + sdy * sdy
            t = (
                max(0.0, min(1.0, ((px - old_x0) * sdx + (py - old_y0) * sdy) / len_sq))
                if len_sq > 1e-6
                else 0.0
            )
            cx = old_x0 + sdx * t
            cy = old_y0 + sdy * t
            cz = old_z0 + (old_z1 - old_z0) * t
            dist_xy = ((px - cx) ** 2 + (py - cy) ** 2) ** 0.5
            return dist_xy <= 0.40 and abs(pz - cz) <= 0.45

        if move_fixtures and (abs(dx) > 1e-5 or abs(dy) > 1e-5 or abs(dz) > 1e-5):
            for dev in self.app.lightshow.patch.devices.values():
                px, py, pz = dev.position
                if _on_old_pipe(px, py, pz):
                    dev.position = (px + dx, py + dy, max(0.0, pz + dz))
                    moved += 1
            for pf in self.app.lightshow.plot_fixtures:
                px, py, pz = pf.position
                if _on_old_pipe(px, py, pz):
                    pf.position = (px + dx, py + dy, max(0.0, pz + dz))
                    moved += 1

        if bool(payload.get("commit", True)):
            self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "moved_fixtures": moved}

    def _viz_pipe_delete(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Remove an explicit lighting pipe (leaves fixtures in place)."""
        uid = str(payload.get("uid") or "")
        before = len(self.app.lightshow.lighting_pipes)
        self.app.lightshow.lighting_pipes = [
            p for p in self.app.lightshow.lighting_pipes if p.uid != uid
        ]
        if len(self.app.lightshow.lighting_pipes) == before:
            return {"ok": False, "error": f"Unknown pipe: {uid}"}
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_drapery_add(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Add a parametric drapery / soft good to ``lightshow.draperies``."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            DRAPERY_KINDS,
            Drapery,
        )

        x1 = float(payload.get("x1", -4.0))
        y1 = float(payload.get("y1", 0.0))
        x2 = float(payload.get("x2", 4.0))
        y2 = float(payload.get("y2", 0.0))
        seg_len = ((x2 - x1) ** 2 + (y2 - y1) ** 2) ** 0.5
        if seg_len < 0.2:
            x1, x2 = x1 - 1.0, x1 + 1.0
        raw_kind = str(payload.get("kind") or "curtain").strip().lower()
        kind = raw_kind if raw_kind in DRAPERY_KINDS else "curtain"
        name = str(payload.get("name") or "").strip()
        if not name:
            name = f"{kind.capitalize()} {len(self.app.lightshow.draperies) + 1}"
        drapery = Drapery(
            name=name,
            kind=kind,
            x1=x1,
            y1=y1,
            x2=x2,
            y2=y2,
            z_top=max(0.0, float(payload.get("z_top", 7.0))),
            height=max(0.1, float(payload.get("height", 7.0))),
            pleated=bool(payload.get("pleated", True)),
            pleat_depth=max(0.0, min(0.5, float(payload.get("pleat_depth", 0.12)))),
            opening=max(0.0, min(1.0, float(payload.get("opening", 0.0)))),
            color=str(payload.get("color") or "#141418"),
            opacity=max(0.05, min(1.0, float(payload.get("opacity", 1.0)))),
            layer=str(payload.get("layer") or ""),
        )
        self.app.lightshow.draperies.append(drapery)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": drapery.uid}

    def _viz_drapery_update(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Update properties of a parametric drapery in ``lightshow.draperies``."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            DRAPERY_KINDS,
        )

        uid = str(payload.get("uid") or "")
        drapery = next((d for d in self.app.lightshow.draperies if d.uid == uid), None)
        if drapery is None:
            return {"ok": False, "error": f"Unknown drapery: {uid}"}
        if "name" in payload and payload["name"] is not None:
            new_name = str(payload["name"]).strip()
            if new_name:
                drapery.name = new_name
        if "kind" in payload and payload["kind"] is not None:
            raw_kind = str(payload["kind"]).strip().lower()
            if raw_kind in DRAPERY_KINDS:
                drapery.kind = raw_kind
        for coord in ("x1", "y1", "x2", "y2"):
            if coord in payload and payload[coord] is not None:
                setattr(drapery, coord, float(payload[coord]))
        if "z_top" in payload and payload["z_top"] is not None:
            drapery.z_top = max(0.0, float(payload["z_top"]))
        if "height" in payload and payload["height"] is not None:
            drapery.height = max(0.1, float(payload["height"]))
        if "pleated" in payload and payload["pleated"] is not None:
            drapery.pleated = bool(payload["pleated"])
        if "pleat_depth" in payload and payload["pleat_depth"] is not None:
            drapery.pleat_depth = max(0.0, min(0.5, float(payload["pleat_depth"])))
        if "opening" in payload and payload["opening"] is not None:
            drapery.opening = max(0.0, min(1.0, float(payload["opening"])))
        if "color" in payload and payload["color"] is not None:
            new_color = str(payload["color"]).strip()
            if new_color:
                drapery.color = new_color
        if "opacity" in payload and payload["opacity"] is not None:
            drapery.opacity = max(0.05, min(1.0, float(payload["opacity"])))
        if "layer" in payload and payload["layer"] is not None:
            drapery.layer = str(payload["layer"]).strip()
        if bool(payload.get("commit", True)):
            self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_drapery_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Remove a parametric drapery from ``lightshow.draperies``."""
        uid = str(payload.get("uid") or "")
        before = len(self.app.lightshow.draperies)
        self.app.lightshow.draperies = [
            d for d in self.app.lightshow.draperies if d.uid != uid
        ]
        if len(self.app.lightshow.draperies) == before:
            return {"ok": False, "error": f"Unknown drapery: {uid}"}
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_focus_point_add(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Add a named focus point to ``lightshow.focus_points``."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            FocusPoint,
        )

        name = str(payload.get("name") or "").strip()
        if not name:
            name = f"FP {len(self.app.lightshow.focus_points) + 1}"
        fp = FocusPoint(
            name=name,
            x=float(payload.get("x", 0.0)),
            y=float(payload.get("y", 0.0)),
            z=max(0.0, float(payload.get("z", 1.6))),
            radius=max(0.15, min(3.0, float(payload.get("radius", 0.45)))),
            color=str(payload.get("color") or "#f0a030"),
            layer=str(payload.get("layer") or "lighting"),
        )
        self.app.lightshow.focus_points.append(fp)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": fp.uid}

    def _viz_focus_point_update(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Update a named focus point and re-aim all linked fixtures automatically."""
        uid = str(payload.get("uid") or "")
        fp = next(
            (item for item in self.app.lightshow.focus_points if item.uid == uid), None
        )
        if fp is None:
            return {"ok": False, "error": f"Unknown focus point: {uid}"}
        if "name" in payload and payload["name"] is not None:
            new_name = str(payload["name"]).strip()
            if new_name:
                fp.name = new_name
        moved = False
        for coord in ("x", "y"):
            if coord in payload and payload[coord] is not None:
                setattr(fp, coord, float(payload[coord]))
                moved = True
        if "z" in payload and payload["z"] is not None:
            fp.z = max(0.0, float(payload["z"]))
            moved = True
        if "radius" in payload and payload["radius"] is not None:
            fp.radius = max(0.15, min(3.0, float(payload["radius"])))
        if "color" in payload and payload["color"] is not None:
            new_color = str(payload["color"]).strip()
            if new_color:
                fp.color = new_color
        if "layer" in payload and payload["layer"] is not None:
            fp.layer = str(payload["layer"]).strip() or "lighting"
        if moved:
            new_pt = (fp.x, fp.y, fp.z)
            for dev in self.app.lightshow.patch.devices.values():
                if getattr(dev, "focus_point_uid", "") == uid:
                    dev.focus_point = new_pt
            for pf in self.app.lightshow.plot_fixtures:
                if getattr(pf, "focus_point_uid", "") == uid:
                    pf.focus_point = new_pt
        if bool(payload.get("commit", True)):
            self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_focus_point_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Remove a named focus point and detach linked fixtures (keeping their
        coordinates)."""
        uid = str(payload.get("uid") or "")
        before = len(self.app.lightshow.focus_points)
        self.app.lightshow.focus_points = [
            fp for fp in self.app.lightshow.focus_points if fp.uid != uid
        ]
        if len(self.app.lightshow.focus_points) == before:
            return {"ok": False, "error": f"Unknown focus point: {uid}"}
        for dev in self.app.lightshow.patch.devices.values():
            if getattr(dev, "focus_point_uid", "") == uid:
                dev.focus_point_uid = ""
        for pf in self.app.lightshow.plot_fixtures:
            if getattr(pf, "focus_point_uid", "") == uid:
                pf.focus_point_uid = ""
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_annotation_add(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Add a persistent 2D dimension, stage axis, callout, or note."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlanAnnotation,
        )

        ann = PlanAnnotation.from_dict(payload)
        self.app.lightshow.annotations.append(ann)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": ann.uid}

    def _viz_annotation_update(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Update properties or points of a persistent 2D annotation."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            ANNOTATION_KINDS,
        )

        uid = str(payload.get("uid") or "")
        ann = next((a for a in self.app.lightshow.annotations if a.uid == uid), None)
        if ann is None:
            return {"ok": False, "error": f"Unknown annotation: {uid}"}
        if "kind" in payload and payload["kind"] is not None:
            rk = str(payload["kind"]).strip().lower()
            if rk in ANNOTATION_KINDS:
                ann.kind = rk
        if "points" in payload and isinstance(payload["points"], (list, tuple)):
            pts: list[tuple[float, float]] = []
            for p in payload["points"]:
                if isinstance(p, (list, tuple)) and len(p) >= 2:
                    pts.append((float(p[0]), float(p[1])))
            if pts:
                ann.points = pts
        if "offset" in payload and payload["offset"] is not None:
            ann.offset = float(payload["offset"])
        if "diameter" in payload and payload["diameter"] is not None:
            ann.diameter = bool(payload["diameter"])
        if "elevation_z" in payload:
            raw_ez = payload["elevation_z"]
            ann.elevation_z = float(raw_ez) if raw_ez is not None else None
        if "text" in payload and payload["text"] is not None:
            ann.text = str(payload["text"])
        if "projection" in payload and payload["projection"] is not None:
            rp = str(payload["projection"]).strip().lower()
            if rp in ("top", "front", "side"):
                ann.projection = rp
        if "color" in payload and payload["color"] is not None:
            ann.color = str(payload["color"]).strip()
        if "layer" in payload and payload["layer"] is not None:
            ann.layer = str(payload["layer"]).strip() or "annotations"
        if bool(payload.get("commit", True)):
            self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_annotation_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Delete a persistent 2D annotation by UID."""
        uid = str(payload.get("uid") or "")
        before = len(self.app.lightshow.annotations)
        self.app.lightshow.annotations = [
            a for a in self.app.lightshow.annotations if a.uid != uid
        ]
        if len(self.app.lightshow.annotations) == before:
            return {"ok": False, "error": f"Unknown annotation: {uid}"}
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_layer_upsert(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Create or update a 2D plan layer in ``lightshow.plan_layers``."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlanLayer,
            default_plan_layers,
        )

        raw = payload.get("layer")
        if not isinstance(raw, dict):
            return {"ok": False, "error": "Missing layer payload"}
        layer = PlanLayer.from_dict(raw)
        if not self.app.lightshow.plan_layers:
            self.app.lightshow.plan_layers = default_plan_layers()
        existing = next(
            (
                idx
                for idx, item in enumerate(self.app.lightshow.plan_layers)
                if item.id == layer.id
            ),
            None,
        )
        if existing is not None:
            layer.builtin = self.app.lightshow.plan_layers[existing].builtin
            self.app.lightshow.plan_layers[existing] = layer
        else:
            layer.builtin = False
            self.app.lightshow.plan_layers.append(layer)
        self.app.lightshow.plan_layers.sort(key=lambda item: item.order)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "layer": layer.to_dict()}

    def _viz_layer_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Delete a user plan layer and reassign its fixtures/pipes to defaults."""
        layer_id = str(payload.get("id") or "").strip()
        if not layer_id:
            return {"ok": False, "error": "Missing layer id"}
        target = next(
            (item for item in self.app.lightshow.plan_layers if item.id == layer_id),
            None,
        )
        if target is None:
            return {"ok": False, "error": f"Unknown layer: {layer_id}"}
        if target.builtin:
            return {"ok": False, "error": "Cannot delete built-in layer"}
        self.app.lightshow.plan_layers = [
            item for item in self.app.lightshow.plan_layers if item.id != layer_id
        ]
        for dev in self.app.lightshow.patch.devices.values():
            if getattr(dev, "layer", "") == layer_id:
                dev.layer = ""
        for pf in self.app.lightshow.plot_fixtures:
            if pf.layer == layer_id:
                pf.layer = ""
        for pipe in self.app.lightshow.lighting_pipes:
            if pipe.layer == layer_id:
                pipe.layer = ""
        for drapery in self.app.lightshow.draperies:
            if drapery.layer == layer_id:
                drapery.layer = ""
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True}

    def _viz_underlay_upsert(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Create or update a calibrated 2D/3D plan underlay."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlanUnderlay,
        )

        raw = payload.get("underlay")
        if not isinstance(raw, dict) or not str(raw.get("path") or "").strip():
            return {"ok": False, "error": "Invalid underlay payload or missing path"}
        ul = PlanUnderlay.from_dict(raw)
        underlays = self.app.lightshow.plan_underlays
        for idx, existing in enumerate(underlays):
            if existing.uid == ul.uid:
                underlays[idx] = ul
                break
        else:
            underlays.append(ul)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": ul.uid, "underlay": ul.to_dict()}

    def _viz_underlay_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Delete a plan underlay by uid."""
        uid = str(payload.get("uid") or "").strip()
        if not uid:
            return {"ok": False, "error": "Missing underlay uid"}
        underlays = self.app.lightshow.plan_underlays
        idx = next((i for i, item in enumerate(underlays) if item.uid == uid), None)
        if idx is None:
            return {"ok": False, "error": f"Unknown underlay: {uid}"}
        underlays.pop(idx)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": uid}

    def _viz_import_mvr(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Import an `.mvr` archive (fixtures, GDTF, layers, focus) into the show."""
        from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
            import_mvr_into_lightshow,
        )

        mvr_path = str(payload.get("path") or "").strip()
        if not mvr_path:
            return {"ok": False, "error": "Missing MVR file path"}
        recenter_xy = bool(payload.get("recenter_xy", True))
        include_scenery = bool(payload.get("include_scenery", True))
        skip_annotation_layers = bool(payload.get("skip_annotation_layers", True))
        if "max_scenery_triangles" in payload:
            raw_budget = payload["max_scenery_triangles"]
            max_scenery_triangles: int | None = (
                None if raw_budget is None else int(raw_budget)
            )
        else:
            max_scenery_triangles = 45_000
        merge_by_uuid = bool(payload.get("merge_by_uuid", False))
        try:
            summary = import_mvr_into_lightshow(
                self.app.lightshow,
                mvr_path,
                recenter_xy=recenter_xy,
                include_scenery=include_scenery,
                max_scenery_triangles=max_scenery_triangles,
                skip_annotation_layers=skip_annotation_layers,
                merge_by_uuid=merge_by_uuid,
            )
        except Exception as err:  # pylint: disable=broad-exception-caught
            return {"ok": False, "error": str(err)}
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        self.app.emit("patch.changed")
        return {"ok": True, "summary": summary}

    def _viz_plot_add(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Add a plot-only fixture (no channel) to ``lightshow.plot_fixtures``."""
        from olc.devices.device import (  # pylint: disable=import-outside-toplevel
            compute_focus_point_from_orientation,
        )
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlotFixture,
        )

        mfr = str(payload.get("manufacturer") or "Generic")
        model = str(payload.get("model") or "Dimmer")
        mode = str(payload.get("mode") or "")
        raw_pos = payload.get("position") or [0.0, 0.0, 5.0]
        pos = (float(raw_pos[0]), float(raw_pos[1]), float(raw_pos[2]))
        raw_ori = payload.get("orientation") or [0.0, 0.0, 0.0]
        ori = (float(raw_ori[0]), float(raw_ori[1]), float(raw_ori[2]))
        raw_fp = payload.get("focus_point")
        if isinstance(raw_fp, (list, tuple)) and len(raw_fp) == 3:
            focus_pt = (float(raw_fp[0]), float(raw_fp[1]), float(raw_fp[2]))
        else:
            focus_pt = compute_focus_point_from_orientation(pos, ori)

        ftype_str = str(payload.get("fixture_type") or "dimmer")
        gdtf = str(payload.get("gdtf") or "")
        beam_angle = float(payload.get("beam_angle", 25.0))
        beam_angle_min: float | None = None
        beam_angle_max: float | None = None
        beam_ratio = float(payload.get("beam_ratio", 1.0))
        beam_rotation = float(payload.get("beam_rotation", 0.0))

        lib = getattr(self.app.lightshow, "fixture_library", None)
        if lib is not None:
            try:
                fdef = lib.get(mfr, model)
            except KeyError:
                fdef = None
            if fdef is not None:
                ftype_str = str(fdef.fixture_type.value)
                if not mode and fdef.dmx_modes:
                    mode = str(fdef.dmx_modes[0].name)
                if not gdtf and getattr(fdef, "gdtf_id", ""):
                    gdtf = str(fdef.gdtf_id)
                if "beam_angle" not in payload:
                    beam_angle = float(fdef.default_beam_angle)
                if "beam_ratio" not in payload:
                    beam_ratio = float(fdef.default_beam_ratio)
                beam_angle_min = getattr(fdef, "beam_angle_min", None)
                beam_angle_max = getattr(fdef, "beam_angle_max", None)

        label = str(payload.get("label") or model)
        gel = str(payload.get("gel") or "")
        gel_color = str(payload.get("gel_color") or "")
        layer = str(payload.get("layer") or "")
        clamped_beam = max(1.0, min(170.0, beam_angle))
        clamped_ratio = max(1.0, min(4.0, beam_ratio))
        clamped_rot = max(-180.0, min(180.0, beam_rotation))

        raw_channel = payload.get("channel")
        channel: int | None = None
        if raw_channel is not None:
            try:
                parsed_ch = int(raw_channel)
                if parsed_ch >= 1:
                    channel = parsed_ch
            except (TypeError, ValueError):
                channel = None

        if channel is not None and channel not in self.app.lightshow.patch.devices:
            from olc.devices.builtin import (  # pylint: disable=import-outside-toplevel
                create_dimmer_definition,
            )

            if lib is not None:
                try:
                    patch_fdef = lib.get(mfr, model)
                except KeyError:
                    patch_fdef = None
            else:
                patch_fdef = None
            if patch_fdef is None:
                patch_fdef = create_dimmer_definition()
            mode_name = mode or (
                patch_fdef.dmx_modes[0].name if patch_fdef.dmx_modes else None
            )
            dev = self.app.lightshow.patch.patch_device(
                channel,
                patch_fdef,
                universe=0,
                address=0,
                mode_name=mode_name,
                label=label,
            )
            dev.position = pos
            dev.placed = True
            dev.focus_point = focus_pt
            dev.orientation = ori
            dev.beam_angle = clamped_beam
            dev.beam_angle_min = beam_angle_min
            dev.beam_angle_max = beam_angle_max
            dev.beam_ratio = clamped_ratio
            dev.beam_rotation = clamped_rot
            dev.gel = gel
            dev.gel_color = gel_color
            dev.layer = layer
            self.app.lightshow.set_modified()
            self.app.publish_patch()
            self.app.emit("patch.changed")
            return {"ok": True, "channel": channel}

        pf = PlotFixture(
            label=label,
            manufacturer=mfr,
            model=model,
            mode=mode,
            gdtf=gdtf,
            fixture_type=ftype_str,
            position=pos,
            focus_point=focus_pt,
            orientation=ori,
            beam_angle=clamped_beam,
            beam_angle_min=beam_angle_min,
            beam_angle_max=beam_angle_max,
            beam_ratio=clamped_ratio,
            beam_rotation=clamped_rot,
            gel=gel,
            gel_color=gel_color,
            layer=layer,
        )
        self.app.lightshow.plot_fixtures.append(pf)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": pf.uid, "fixture": pf.to_dict()}

    def _viz_plot_add_batch(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Add multiple plot-only fixtures atomically (Distributed Line Insertion)."""
        from olc.devices.device import (  # pylint: disable=import-outside-toplevel
            compute_focus_point_from_orientation,
        )
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlotFixture,
        )

        raw_positions = payload.get("positions") or []
        if not raw_positions:
            return {"ok": False, "error": "No positions provided"}

        mfr = str(payload.get("manufacturer") or "Generic")
        model = str(payload.get("model") or "Dimmer")
        mode = str(payload.get("mode") or "")
        ftype_str = str(payload.get("fixture_type") or "dimmer")
        gdtf = str(payload.get("gdtf") or "")
        beam_angle = float(payload.get("beam_angle", 25.0))
        beam_angle_min: float | None = None
        beam_angle_max: float | None = None
        beam_ratio = float(payload.get("beam_ratio", 1.0))

        lib = getattr(self.app.lightshow, "fixture_library", None)
        if lib is not None:
            try:
                fdef = lib.get(mfr, model)
            except KeyError:
                fdef = None
            if fdef is not None:
                ftype_str = str(fdef.fixture_type.value)
                if not mode and fdef.dmx_modes:
                    mode = str(fdef.dmx_modes[0].name)
                if not gdtf and getattr(fdef, "gdtf_id", ""):
                    gdtf = str(fdef.gdtf_id)
                if "beam_angle" not in payload:
                    beam_angle = float(fdef.default_beam_angle)
                if "beam_ratio" not in payload:
                    beam_ratio = float(fdef.default_beam_ratio)
                beam_angle_min = getattr(fdef, "beam_angle_min", None)
                beam_angle_max = getattr(fdef, "beam_angle_max", None)

        gel = str(payload.get("gel") or "")
        gel_color = str(payload.get("gel_color") or "")
        created_uids: list[str] = []
        for raw_pos in raw_positions:
            if not isinstance(raw_pos, (list, tuple)) or len(raw_pos) < 3:
                continue
            pos = (float(raw_pos[0]), float(raw_pos[1]), float(raw_pos[2]))
            ori = (0.0, 0.0, 0.0)
            focus_pt = compute_focus_point_from_orientation(pos, ori)
            pf = PlotFixture(
                label=model,
                manufacturer=mfr,
                model=model,
                mode=mode,
                gdtf=gdtf,
                fixture_type=ftype_str,
                position=pos,
                focus_point=focus_pt,
                orientation=ori,
                beam_angle=max(1.0, min(170.0, beam_angle)),
                beam_angle_min=beam_angle_min,
                beam_angle_max=beam_angle_max,
                beam_ratio=max(1.0, min(4.0, beam_ratio)),
                gel=gel,
                gel_color=gel_color,
                layer=str(payload.get("layer") or ""),
            )
            self.app.lightshow.plot_fixtures.append(pf)
            created_uids.append(pf.uid)

        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uids": created_uids}

    def _viz_plot_update(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Update properties of a plot-only fixture without touching show.patch."""
        from olc.devices.color_pick.gels import (  # pylint: disable=import-outside-toplevel
            resolve_gel_hex,
        )
        from olc.devices.device import (  # pylint: disable=import-outside-toplevel
            compute_focus_point_from_orientation,
        )

        uid = str(payload.get("uid") or "")
        pf = next(
            (item for item in self.app.lightshow.plot_fixtures if item.uid == uid), None
        )
        if pf is None:
            return {"ok": False, "error": f"Unknown plot fixture {uid}"}

        has_pos = "position" in payload and payload["position"] is not None
        has_fp = "focus_point" in payload and payload["focus_point"] is not None
        has_ori = "orientation" in payload and payload["orientation"] is not None
        has_fp_uid = (
            "focus_point_uid" in payload and payload["focus_point_uid"] is not None
        )

        if has_pos:
            old_pos = pf.position
            raw = payload["position"]
            pf.position = (float(raw[0]), float(raw[1]), float(raw[2]))
            if not has_fp and not has_ori and not pf.focus_point_uid:
                dx = pf.position[0] - old_pos[0]
                dy = pf.position[1] - old_pos[1]
                pf.focus_point = (
                    pf.focus_point[0] + dx,
                    pf.focus_point[1] + dy,
                    pf.focus_point[2],
                )
        if has_fp_uid:
            new_fp_uid = str(payload["focus_point_uid"]).strip()
            pf.focus_point_uid = new_fp_uid
            if new_fp_uid and not has_fp:
                target_fp = next(
                    (
                        fp
                        for fp in getattr(self.app.lightshow, "focus_points", ())
                        if fp.uid == new_fp_uid
                    ),
                    None,
                )
                if target_fp is not None:
                    pf.focus_point = (
                        float(target_fp.x),
                        float(target_fp.y),
                        float(target_fp.z),
                    )
        if has_fp:
            raw = payload["focus_point"]
            pf.focus_point = (float(raw[0]), float(raw[1]), float(raw[2]))
            if not has_fp_uid:
                pf.focus_point_uid = ""
        if has_ori:
            raw = payload["orientation"]
            pf.orientation = (float(raw[0]), float(raw[1]), float(raw[2]))
            if not has_fp:
                pf.focus_point = compute_focus_point_from_orientation(
                    pf.position, pf.orientation
                )
        if "beam_angle" in payload and payload["beam_angle"] is not None:
            pf.beam_angle = max(1.0, min(170.0, float(payload["beam_angle"])))
        if "beam_ratio" in payload and payload["beam_ratio"] is not None:
            pf.beam_ratio = max(1.0, min(4.0, float(payload["beam_ratio"])))
        if "beam_rotation" in payload and payload["beam_rotation"] is not None:
            pf.beam_rotation = max(-180.0, min(180.0, float(payload["beam_rotation"])))
        if "shutters" in payload:
            from olc.devices.device import (  # pylint: disable=import-outside-toplevel
                normalize_shutters,
            )

            pf.shutters = normalize_shutters(payload["shutters"])
        if "static_gobo" in payload and payload["static_gobo"] is not None:
            pf.static_gobo = str(payload["static_gobo"])
        if (
            "static_gobo_rotation" in payload
            and payload["static_gobo_rotation"] is not None
        ):
            pf.static_gobo_rotation = max(
                -180.0, min(180.0, float(payload["static_gobo_rotation"]))
            )
        if "static_iris" in payload and payload["static_iris"] is not None:
            pf.static_iris = max(5.0, min(100.0, float(payload["static_iris"])))
        if "beam_softness" in payload and payload["beam_softness"] is not None:
            pf.beam_softness = max(0.0, min(1.0, float(payload["beam_softness"])))
        if "accessories" in payload and payload["accessories"] is not None:
            from olc.devices.device import (  # pylint: disable=import-outside-toplevel
                normalize_accessories,
            )

            pf.accessories = normalize_accessories(payload["accessories"])
        if "label" in payload and payload["label"] is not None:
            pf.label = str(payload["label"])
        if "gel" in payload and payload["gel"] is not None:
            pf.gel = str(payload["gel"]).strip()
            pf.gel_color = resolve_gel_hex(pf.gel) if pf.gel else ""
        if "gel_color" in payload and payload["gel_color"] is not None:
            pf.gel_color = str(payload["gel_color"])
        if "layer" in payload and payload["layer"] is not None:
            pf.layer = str(payload["layer"]).strip()
        if "notes" in payload and payload["notes"] is not None:
            pf.notes = str(payload["notes"])
        if "model" in payload and payload["model"]:
            old_model = pf.model
            new_mfr = str(payload.get("manufacturer") or pf.manufacturer or "Generic")
            new_model = str(payload["model"])
            new_mode = str(payload.get("mode") or "")
            pf.manufacturer = new_mfr
            pf.model = new_model
            pf.mode = new_mode
            lib = getattr(self.app.lightshow, "fixture_library", None)
            fdef = None
            if lib is not None:
                try:
                    fdef = lib.get(new_mfr, new_model)
                except KeyError:
                    fdef = None
            if fdef is not None:
                pf.fixture_type = str(fdef.fixture_type.value)
                if not pf.mode and fdef.dmx_modes:
                    pf.mode = str(fdef.dmx_modes[0].name)
                pf.gdtf = str(getattr(fdef, "gdtf_id", "") or "")
                if "beam_angle" not in payload:
                    pf.beam_angle = float(fdef.default_beam_angle)
                if "beam_ratio" not in payload:
                    pf.beam_ratio = float(fdef.default_beam_ratio)
                pf.beam_angle_min = getattr(fdef, "beam_angle_min", None)
                pf.beam_angle_max = getattr(fdef, "beam_angle_max", None)
            if not pf.label or pf.label == old_model:
                pf.label = new_model

        if bool(payload.get("commit", True)):
            self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": pf.uid, "fixture": pf.to_dict()}

    def _viz_plot_delete(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Remove a plot-only fixture by UID."""
        uid = str(payload.get("uid") or "")
        before = len(self.app.lightshow.plot_fixtures)
        self.app.lightshow.plot_fixtures = [
            item for item in self.app.lightshow.plot_fixtures if item.uid != uid
        ]
        if len(self.app.lightshow.plot_fixtures) == before:
            return {"ok": False, "error": f"Unknown plot fixture {uid}"}
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        return {"ok": True, "uid": uid}

    def _viz_plot_assign_channel(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Promote a plot-only fixture into ``show.patch`` with a console channel."""
        from olc.devices.builtin import (  # pylint: disable=import-outside-toplevel
            create_dimmer_definition,
        )

        uid = str(payload.get("uid") or "")
        channel = int(payload.get("channel") or 0)
        if channel <= 0:
            return {"ok": False, "error": "Channel number must be >= 1"}
        if channel in self.app.lightshow.patch.devices:
            return {"ok": False, "error": f"Channel {channel} already exists in patch"}

        idx = next(
            (
                i
                for i, item in enumerate(self.app.lightshow.plot_fixtures)
                if item.uid == uid
            ),
            None,
        )
        if idx is None:
            return {"ok": False, "error": f"Unknown plot fixture {uid}"}
        pf = self.app.lightshow.plot_fixtures[idx]

        lib = getattr(self.app.lightshow, "fixture_library", None)
        fdef = None
        if lib is not None:
            try:
                fdef = lib.get(pf.manufacturer, pf.model)
            except KeyError:
                fdef = None
        if fdef is None:
            fdef = create_dimmer_definition()

        mode_name = pf.mode or (fdef.dmx_modes[0].name if fdef.dmx_modes else None)
        dev = self.app.lightshow.patch.patch_device(
            channel,
            fdef,
            universe=0,
            address=0,
            mode_name=mode_name,
            label=pf.label or pf.model,
        )
        dev.position = pf.position
        dev.placed = True
        dev.focus_point = pf.focus_point
        dev.focus_point_uid = pf.focus_point_uid
        dev.orientation = pf.orientation
        dev.beam_angle = pf.beam_angle
        dev.beam_angle_min = pf.beam_angle_min
        dev.beam_angle_max = pf.beam_angle_max
        dev.beam_ratio = pf.beam_ratio
        dev.beam_rotation = pf.beam_rotation
        dev.shutters = pf.shutters
        dev.gel = pf.gel
        dev.gel_color = pf.gel_color
        dev.static_gobo = pf.static_gobo
        dev.layer = pf.layer
        dev.notes = pf.notes

        self.app.lightshow.plot_fixtures.pop(idx)
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        self.app.emit("patch.changed")
        return {"ok": True, "channel": channel, "uid": uid}

    def _viz_plot_assign_batch(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Promote multiple plot-only fixtures to sequential console channels."""
        from olc.devices.builtin import (  # pylint: disable=import-outside-toplevel
            create_dimmer_definition,
        )

        raw_uids = payload.get("uids") or []
        uids = [str(u) for u in raw_uids if u]
        if not uids:
            return {"ok": False, "error": "No plot fixtures provided"}
        start = max(1, int(payload.get("start") or 1))
        step = max(1, int(payload.get("step") or 1))
        skip_occupied = bool(payload.get("skip_occupied", True))

        by_uid = {pf.uid: pf for pf in self.app.lightshow.plot_fixtures}
        missing = [u for u in uids if u not in by_uid]
        if missing:
            return {"ok": False, "error": f"Unknown plot fixture {missing[0]}"}

        # Pre-compute target channel numbers to validate atomically
        used = set(self.app.lightshow.patch.devices.keys())
        plan: list[tuple[str, int]] = []
        ch = start
        for uid in uids:
            if skip_occupied:
                while ch in used:
                    ch += step
            elif ch in used:
                return {"ok": False, "error": f"Channel {ch} already exists in patch"}
            plan.append((uid, ch))
            used.add(ch)
            ch += step

        lib = getattr(self.app.lightshow, "fixture_library", None)
        promoted_uids: set[str] = set()
        for uid, target_ch in plan:
            pf = by_uid[uid]
            fdef = None
            if lib is not None:
                try:
                    fdef = lib.get(pf.manufacturer, pf.model)
                except KeyError:
                    fdef = None
            if fdef is None:
                fdef = create_dimmer_definition()
            mode_name = pf.mode or (fdef.dmx_modes[0].name if fdef.dmx_modes else None)
            dev = self.app.lightshow.patch.patch_device(
                target_ch,
                fdef,
                universe=0,
                address=0,
                mode_name=mode_name,
                label=pf.label or pf.model,
            )
            dev.position = pf.position
            dev.placed = True
            dev.focus_point = pf.focus_point
            dev.focus_point_uid = pf.focus_point_uid
            dev.orientation = pf.orientation
            dev.beam_angle = pf.beam_angle
            dev.beam_angle_min = pf.beam_angle_min
            dev.beam_angle_max = pf.beam_angle_max
            dev.beam_ratio = pf.beam_ratio
            dev.beam_rotation = pf.beam_rotation
            dev.shutters = pf.shutters
            dev.gel = pf.gel
            dev.gel_color = pf.gel_color
            dev.static_gobo = pf.static_gobo
            dev.layer = pf.layer
            dev.notes = pf.notes
            promoted_uids.add(uid)

        self.app.lightshow.plot_fixtures = [
            pf for pf in self.app.lightshow.plot_fixtures if pf.uid not in promoted_uids
        ]
        self.app.lightshow.set_modified()
        self.app.publish_patch()
        self.app.emit("patch.changed")
        return {
            "ok": True,
            "assigned": [[u, c] for u, c in plan],
            "next_channel": ch,
        }
