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

import threading
import typing

from olc.actions import register_all_actions
from olc.core.binding import MidiBinding, OscBinding
from olc.core.commandline import CoreCommandLine
from olc.core.crossfade import CrossFade
from olc.core.dmx_backend import DMXBackend
from olc.core.effects_engine import EffectsEngine
from olc.core.event import EventDispatcher
from olc.core.history import HistoryManager
from olc.core.live_state import LiveParameterState
from olc.core.playback_arbitrator import PlaybackArbitrator
from olc.core.playback_engine import PlaybackEngine
from olc.core.progress import TASK_PROGRESS_EVENT, ProgressManager
from olc.core.registry import ActionRegistry
from olc.core.selection import SelectionManager
from olc.core.sneak import SneakController
from olc.core.tabs import CoreTabs
from olc.define import MAX_CHANNELS
from olc.show.lightshow import LightShow

if typing.TYPE_CHECKING:
    from olc.controllers.midi import Midi
    from olc.controllers.osc import Osc
    from olc.core.tracking import ResolvedState
    from olc.dmx_engine.engine import CoreEngine


# pylint: disable=too-many-instance-attributes
class CoreApplication(EventDispatcher):
    """The headless core application managing engines, midi, and actions.

    Acts as the single source of truth for the entire application logic.
    Decoupled from all GTK graphical interfaces.
    """

    backend: typing.Optional[DMXBackend]
    engine: typing.Optional[CoreEngine]
    midi: typing.Optional[Midi]
    osc: typing.Optional[Osc]
    crossfade: typing.Optional[CrossFade]
    commandline: CoreCommandLine
    live_selection: SelectionManager
    action_registry: ActionRegistry
    history: HistoryManager
    live_state: LiveParameterState
    effects_engine: EffectsEngine
    playback_arbitrator: PlaybackArbitrator
    playback_engine: PlaybackEngine
    selected_cue: typing.Optional[tuple[float, int]]
    selected_group: typing.Optional[float]
    tabs: CoreTabs
    dark_theme: bool
    blackout_active: bool
    main_fader_level: float
    _ZOOM_DEBOUNCE_SECONDS: float = 0.6

    def __init__(
        self,
        settings: object,
        lightshow: typing.Optional[LightShow] = None,
    ) -> None:
        """Initialize the CoreApplication.

        Args:
            settings: Configuration settings instance.
            lightshow: Optional pre-instantiated LightShow model.
        """
        super().__init__()
        self.settings = settings

        # Load standard LightShow state model
        if lightshow is not None:
            self.lightshow = lightshow
            self.lightshow.app = typing.cast(typing.Any, self)
        else:
            self.lightshow = LightShow(typing.cast(typing.Any, self))

        # Initialize engines and control backends as None
        self.backend = None
        self.engine = None
        self.midi = None
        self.osc = None
        self._gdtf_share: typing.Optional[typing.Any] = None
        self.last_mvr_summary: dict[str, typing.Any] | None = None
        self.blackout_active = False
        self.main_fader_level = 1.0
        self._viz_lock = threading.RLock()
        self.viz_command_dispatch: typing.Optional[
            typing.Callable[[typing.Callable[[], typing.Any]], typing.Any]
        ] = None

        # For crossfade
        self.crossfade = CrossFade(self)

        # Command line logical state helper
        self.commandline = CoreCommandLine(typing.cast(typing.Any, self))

        # Action and Undo/Redo plumbing layers
        self.action_registry = ActionRegistry(typing.cast(typing.Any, self))
        self.history = HistoryManager(typing.cast(typing.Any, self))
        self.progress = ProgressManager(
            emitter=lambda ev: self.emit(TASK_PROGRESS_EVENT, ev)
        )
        self.live_state = LiveParameterState()
        self.playback_arbitrator = PlaybackArbitrator()
        self.playback_engine = PlaybackEngine(typing.cast(typing.Any, self))
        self.effects_engine = EffectsEngine(
            app=typing.cast(typing.Any, self), lightshow=self.lightshow
        )
        self.sneak_controller = SneakController(typing.cast(typing.Any, self))

        # Logical selection states
        self.live_selection = SelectionManager(
            commandline=self.commandline,
            on_changed_callback=self._on_live_selection_changed,
            history_manager=self.history,
            get_level_callback=self.get_channel_level,
        )
        self.selected_cue: typing.Optional[tuple[float, int]] = None
        self.selected_group: typing.Optional[float] = None
        self.address_check: typing.Optional[tuple[int, int, int]] = None
        self.channel_check: typing.Optional[tuple[int, float, float]] = None
        self.zoom_level: float = 1.0
        self.dark_theme: bool = True
        self.tabs: CoreTabs = CoreTabs(typing.cast(typing.Any, self))
        self._is_zooming: bool = False
        self._zoom_start_level: float = 1.0
        self._zoom_timer: typing.Optional[threading.Timer] = None

        # Auto-register action classes from the actions package
        self._register_actions()
        self.subscribe("patch.changed", self._on_patch_changed)

    def _on_patch_changed(self, *_args: object, **_kwargs: object) -> None:
        self.publish_patch()

    @property
    def gdtf_share(self) -> typing.Any:  # noqa: ANN401
        """Lazy headless GDTF Share API client."""
        if self._gdtf_share is None:
            from olc.devices.gdtf_share import (  # pylint: disable=import-outside-toplevel
                GdtfShareClient,
            )

            self._gdtf_share = GdtfShareClient()
        return self._gdtf_share

    @gdtf_share.setter
    def gdtf_share(self, client: typing.Any) -> None:  # noqa: ANN401
        self._gdtf_share = client

    def step_address_check(self, delta: int) -> bool:
        """Step active Address Check to next (+1) or previous (-1) DMX address."""
        if self.address_check is None or delta == 0:
            return False

        univ, out, dmx_level = self.address_check
        universes = sorted(self.lightshow.patch.universes) or [univ]
        if univ not in universes:
            universes = sorted({*universes, univ})

        step_dir = 1 if delta > 0 else -1
        next_univ = univ
        next_out = out + step_dir

        if next_out > 512:
            idx = universes.index(univ)
            if idx + 1 < len(universes):
                next_univ = universes[idx + 1]
                next_out = 1
            else:
                next_out = 512
        elif next_out < 1:
            idx = universes.index(univ)
            if idx - 1 >= 0:
                next_univ = universes[idx - 1]
                next_out = 512
            else:
                next_out = 1

        if (next_univ, next_out) != (univ, out):
            self.action_registry.execute(
                "dmx.test_output",
                [(next_out, next_univ)],
                level=dmx_level,
                release_targets=[(out, univ)],
            )
            self.address_check = (next_univ, next_out, dmx_level)

        self.commandline.set_string(self.format_address_check_command())
        return True

    def format_address_check_command(self) -> str:
        """Format the active Address Check state for the command line display."""
        if self.address_check is None:
            return ""
        univ, out, dmx_level = self.address_check
        if dmx_level >= 255:
            lvl_str = "FULL"
        elif typing.cast(typing.Any, self.settings).get_boolean("percent"):
            lvl_str = str(int(round((dmx_level / 255.0) * 100)))
        else:
            lvl_str = str(dmx_level)
        return f"ADDRESS {univ}/{out} AT {lvl_str}"

    def clear_address_check(self) -> None:
        """Exit Address Check mode and restore the active test address."""
        if self.address_check is None:
            return
        univ, out, _lvl = self.address_check
        self.address_check = None
        self.action_registry.execute("dmx.test_output", [(out, univ)], level=0)

    def get_default_channel_check_level(self) -> float:
        """Return default Channel Check percentage (0.0-100.0, default 80.0)."""
        try:
            settings = typing.cast(typing.Any, self.settings)
            props = getattr(settings, "props", None)
            schema = getattr(props, "settings_schema", None)
            if schema is not None and callable(getattr(schema, "has_key", None)):
                if not schema.has_key("channel-check-level"):
                    return 80.0
            val = settings.get_double("channel-check-level")
            if isinstance(val, (int, float)) and not isinstance(val, bool):
                return max(0.0, min(100.0, float(val)))
        except (AttributeError, TypeError, ValueError):
            pass
        return 80.0

    def get_channel_user_level(self, channel: int) -> float:
        """Return raw user override level (-1.0 if released) for 1-based *channel*."""
        backend = getattr(self, "backend", None)
        if backend is not None and getattr(backend, "dmx", None) is not None:
            try:
                return float(backend.dmx.levels["user"][channel - 1])
            except (IndexError, TypeError, KeyError):
                pass
        return -1.0

    def _get_channel_check_targets(self) -> list[int]:
        """Return sorted patched channel IDs, or all channels if patch is empty."""
        patched = sorted(self.lightshow.patch.devices.keys())
        if patched:
            return patched
        return list(range(1, MAX_CHANNELS + 1))

    def step_channel_check(self, delta: int) -> bool:
        """Step active Channel Check to next (+1) or previous (-1) channel."""
        if self.channel_check is None or delta == 0:
            return False

        curr_ch, test_norm, old_user = self.channel_check
        targets = self._get_channel_check_targets()
        if not targets:
            return False

        if curr_ch in targets:
            idx = targets.index(curr_ch)
            step = 1 if delta > 0 else -1
            next_ch = targets[max(0, min(len(targets) - 1, idx + step))]
        else:
            next_ch = targets[0]

        if next_ch != curr_ch:
            self.action_registry.execute("channel.set_level", curr_ch, old_user)
            next_old = self.get_channel_user_level(next_ch)
            self.action_registry.execute("channel.set_level", next_ch, test_norm)
            self.channel_check = (next_ch, test_norm, next_old)

        self.commandline.set_string(self.format_channel_check_command())
        return True

    def clear_channel_check(self) -> None:
        """Exit Channel Check mode and restore the tested channel's previous level."""
        if self.channel_check is None:
            return
        ch, _test_norm, old_user = self.channel_check
        self.channel_check = None
        self.action_registry.execute("channel.set_level", ch, old_user)

    def format_channel_check_command(self) -> str:
        """Format the active Channel Check state for the command line display."""
        if self.channel_check is None:
            return ""
        ch, test_norm, _old = self.channel_check
        if test_norm >= 1.0:
            lvl_str = "FULL"
        elif typing.cast(typing.Any, self.settings).get_boolean("percent"):
            lvl_str = str(int(round(test_norm * 100.0)))
        else:
            lvl_str = str(int(round(test_norm * 255.0)))
        return f"CHANNEL {ch} CHECK AT {lvl_str}"

    @property
    def selected_channels(self) -> list[int]:
        """Get the live selection channels."""
        return self.live_selection.selected_channels

    @selected_channels.setter
    def selected_channels(self, value: list[int]) -> None:
        """Set the live selection channels."""
        self.live_selection.selected_channels = value

    @property
    def last_selected_channel(self) -> typing.Optional[int]:
        """Get the last selected live channel."""
        return self.live_selection.last_selected_channel

    @last_selected_channel.setter
    def last_selected_channel(self, value: typing.Optional[int]) -> None:
        """Set the last selected live channel."""
        self.live_selection.last_selected_channel = value

    def _on_live_selection_changed(self, channels: list[int]) -> None:
        """Propagate live selection changes to listeners."""
        if self.address_check is not None:
            self.clear_address_check()
        if self.channel_check is not None:
            self.clear_channel_check()
        self.emit("channels.selected_changed", channels)

    def get_channel_level(self, channel: int) -> int:
        """Get the current level of a channel in the active backend/dmx state."""
        backend = getattr(self, "backend", None)
        if backend and backend.dmx:
            try:
                return int(backend.dmx.levels["user"][channel - 1])
            except (IndexError, TypeError, KeyError):
                pass
        return 0

    def get_artnet_devices(self) -> list[list[str]]:
        """Return a thread-safe snapshot of discovered Art-Net devices."""
        if self.engine is not None:
            return self.engine.get_artnet_devices_snapshot()
        return []

    def _register_actions(self) -> None:
        """Register all concrete actions from the actions package."""
        register_all_actions(self.action_registry)

    def init_engine(  # pylint: disable=too-many-arguments,too-many-positional-arguments
        self,
        hz: float = 44.0,
        monitor_port: int | None = None,
        monitor_fps: float = 44.0,
        no_listen: bool = False,
        loopback: bool = False,
        no_transmit: bool = False,
    ) -> CoreEngine:
        """Create the CoreEngine bound to the lightshow UniverseMap.

        Args:
            hz: Output refresh frequency in Hz.
            monitor_port: Optional ZMQ PUB port for DMX monitoring.
            monitor_fps: Monitor update rate in FPS.
            no_listen: Disable incoming network listeners if True.
            loopback: Force loopback IP for network output if True.
            no_transmit: Disable actual network/hardware transmission if True.

        Returns:
            The CoreEngine instance attached to this application.
        """
        if self.engine is not None:
            return self.engine

        # pylint: disable=import-outside-toplevel
        from olc.dmx_engine.engine import CoreEngine

        self.engine = CoreEngine(
            self.lightshow.universe_map,
            hz=hz,
            monitor_port=monitor_port,
            monitor_fps=monitor_fps,
            no_listen=no_listen,
            loopback=loopback,
            no_transmit=no_transmit,
        )
        if self.backend is not None:
            self.backend.bind_engine(typing.cast(typing.Any, self.engine))

        # Publish the patch to external viewers (olc-viz) now and after each change
        engine = self.engine
        self.lightshow.patch.on_patch_changed_cb = self.publish_patch
        engine.set_command_handler(self._handle_viz_command)
        self.publish_patch()
        return self.engine

    def publish_patch(self) -> None:
        """Republish current patch and stage snapshot to external viewers."""
        if self.engine is not None:
            lib = getattr(self.lightshow, "fixture_library", None)
            catalog = lib.all() if lib is not None and hasattr(lib, "all") else ()
            self.engine.publish_patch(
                self.lightshow.patch.devices.values(),
                stage=self.lightshow.stage,
                scenery_count=len(getattr(self.lightshow, "scenery", ())),
                plot_fixtures=getattr(self.lightshow, "plot_fixtures", ()),
                catalog=catalog,
                lighting_pipes=getattr(self.lightshow, "lighting_pipes", ()),
                draperies=getattr(self.lightshow, "draperies", ()),
                focus_points=getattr(self.lightshow, "focus_points", ()),
                annotations=getattr(self.lightshow, "annotations", ()),
                plan_layers=getattr(self.lightshow, "plan_layers", ()),
                plan_underlay=getattr(self.lightshow, "plan_underlay", None),
            )

    def _run_viz_action(
        self, fn: typing.Callable[[], dict[str, typing.Any]]
    ) -> dict[str, typing.Any]:
        if self.viz_command_dispatch is not None:
            return dict(self.viz_command_dispatch(fn))
        with self._viz_lock:
            return fn()

    @staticmethod
    def _encode_scenery_bin(meshes: list[dict[str, typing.Any]]) -> bytes:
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

    def _handle_viz_command(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any] | bytes:
        """Handle incoming JSON command from external visualizer (olc-viz)."""
        cmd = payload.get("cmd")
        if cmd == "get_scenery_bin":
            return self._encode_scenery_bin(
                list(getattr(self.lightshow, "scenery", ()))
            )
        if cmd == "get_scenery":
            return {"scenery": list(getattr(self.lightshow, "scenery", ()))}
        if cmd == "get_gobo":
            gobo_id = str(payload.get("id", ""))
            asset = self.lightshow.gobo_library.get(gobo_id)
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

            lib = getattr(self.lightshow, "fixture_library", None)
            if lib is not None:
                for defn in lib.all():
                    if getattr(defn, "gdtf_id", "") == gdtf_id:
                        gpath = getattr(defn, "gdtf_path", "")
                        if gpath:
                            geom = extract_gdtf_geometry_payload(gpath, quality=quality)
                            if geom is not None:
                                return geom
            return {"ok": False, "error": f"No GDTF geometry for {gdtf_id}"}
        if cmd == "set_focus":
            device_id = int(payload["device_id"])
            raw_target = payload["target"]
            target = (float(raw_target[0]), float(raw_target[1]), float(raw_target[2]))
            commit = bool(payload.get("commit", True))

            def _do_focus() -> dict[str, typing.Any]:
                self.action_registry.execute(
                    "device.set_focus", device_id, target, commit
                )
                dev = self.lightshow.patch.devices.get(device_id)
                if dev is None:
                    return {"ok": False, "error": f"Unknown device {device_id}"}
                return {"ok": True, "focus_point": list(dev.focus_point)}

            return self._run_viz_action(_do_focus)

        if cmd == "set_3d":
            device_id = int(payload["device_id"])
            commit = bool(payload.get("commit", True))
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
            has_gel = "gel" in payload and payload["gel"] is not None
            new_gel = str(payload["gel"]).strip() if has_gel else ""
            has_layer = "layer" in payload and payload["layer"] is not None
            new_layer = str(payload["layer"]).strip() if has_layer else ""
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
                            for fp in getattr(self.lightshow, "focus_points", ())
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
                if len(kwargs_3d) > 1:
                    self.action_registry.execute(
                        "device.set_3d", device_id, **kwargs_3d
                    )
                dev = self.lightshow.patch.devices.get(device_id)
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
                if has_fp_uid:
                    dev.focus_point_uid = new_fp_uid
                    extra_changed = True
                elif has_explicit_fp and dev.focus_point_uid:
                    dev.focus_point_uid = ""
                    extra_changed = True
                if extra_changed:
                    if commit:
                        self.lightshow.set_modified()
                    self.publish_patch()
                    self.emit("patch.changed")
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
                }

            return self._run_viz_action(_do_3d)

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
                )
                if k in payload
            }
            commit = bool(payload.get("commit", True))

            def _do_stage() -> dict[str, typing.Any]:
                self.action_registry.execute("stage.update", commit=commit, **kwargs)
                return {"ok": True, "stage": self.lightshow.stage.to_dict()}

            return self._run_viz_action(_do_stage)

        if cmd == "plot_add":
            return self._run_viz_action(lambda: self._viz_plot_add(payload))

        if cmd == "plot_add_batch":
            return self._run_viz_action(lambda: self._viz_plot_add_batch(payload))

        if cmd == "plot_update":
            return self._run_viz_action(lambda: self._viz_plot_update(payload))

        if cmd == "plot_delete":
            return self._run_viz_action(lambda: self._viz_plot_delete(payload))

        if cmd == "plot_assign_channel":
            return self._run_viz_action(lambda: self._viz_plot_assign_channel(payload))

        if cmd == "plot_assign_batch":
            return self._run_viz_action(lambda: self._viz_plot_assign_batch(payload))

        if cmd == "pipe_add":
            return self._run_viz_action(lambda: self._viz_pipe_add(payload))

        if cmd == "pipe_update":
            return self._run_viz_action(lambda: self._viz_pipe_update(payload))

        if cmd == "pipe_delete":
            return self._run_viz_action(lambda: self._viz_pipe_delete(payload))

        if cmd == "drapery_add":
            return self._run_viz_action(lambda: self._viz_drapery_add(payload))

        if cmd == "drapery_update":
            return self._run_viz_action(lambda: self._viz_drapery_update(payload))

        if cmd == "drapery_delete":
            return self._run_viz_action(lambda: self._viz_drapery_delete(payload))

        if cmd == "focus_point_add":
            return self._run_viz_action(lambda: self._viz_focus_point_add(payload))

        if cmd == "focus_point_update":
            return self._run_viz_action(lambda: self._viz_focus_point_update(payload))

        if cmd == "focus_point_delete":
            return self._run_viz_action(lambda: self._viz_focus_point_delete(payload))

        if cmd == "annotation_add":
            return self._run_viz_action(lambda: self._viz_annotation_add(payload))

        if cmd == "annotation_update":
            return self._run_viz_action(lambda: self._viz_annotation_update(payload))

        if cmd == "annotation_delete":
            return self._run_viz_action(lambda: self._viz_annotation_delete(payload))

        if cmd == "layer_upsert":
            return self._run_viz_action(lambda: self._viz_layer_upsert(payload))

        if cmd == "layer_delete":
            return self._run_viz_action(lambda: self._viz_layer_delete(payload))

        if cmd == "underlay_set":
            return self._run_viz_action(lambda: self._viz_underlay_set(payload))

        if cmd == "import_mvr":
            return self._run_viz_action(lambda: self._viz_import_mvr(payload))

        return {"ok": False, "error": f"Unknown command: {cmd}"}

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
        seg_len = ((x1 - x0) ** 2 + (y1 - y0) ** 2 + (z1 - z0) ** 2) ** 0.5
        if seg_len < 0.2:
            x0, x1 = x0 - 2.0, x0 + 2.0
        name = str(payload.get("name") or "").strip()
        if not name:
            name = f"Pipe {len(self.lightshow.lighting_pipes) + 1}"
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
        )
        self.lightshow.lighting_pipes.append(pipe)
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "uid": pipe.uid}

    def _viz_pipe_update(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Update a lighting pipe and optionally move rigged fixtures with it."""
        uid = str(payload.get("uid") or "")
        pipe = next((p for p in self.lightshow.lighting_pipes if p.uid == uid), None)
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
            for dev in self.lightshow.patch.devices.values():
                px, py, pz = dev.position
                if _on_old_pipe(px, py, pz):
                    dev.position = (px + dx, py + dy, max(0.0, pz + dz))
                    moved += 1
            for pf in self.lightshow.plot_fixtures:
                px, py, pz = pf.position
                if _on_old_pipe(px, py, pz):
                    pf.position = (px + dx, py + dy, max(0.0, pz + dz))
                    moved += 1

        if bool(payload.get("commit", True)):
            self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "moved_fixtures": moved}

    def _viz_pipe_delete(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Remove an explicit lighting pipe (leaves fixtures in place)."""
        uid = str(payload.get("uid") or "")
        before = len(self.lightshow.lighting_pipes)
        self.lightshow.lighting_pipes = [
            p for p in self.lightshow.lighting_pipes if p.uid != uid
        ]
        if len(self.lightshow.lighting_pipes) == before:
            return {"ok": False, "error": f"Unknown pipe: {uid}"}
        self.lightshow.set_modified()
        self.publish_patch()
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
            name = f"{kind.capitalize()} {len(self.lightshow.draperies) + 1}"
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
        self.lightshow.draperies.append(drapery)
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "uid": drapery.uid}

    def _viz_drapery_update(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Update properties of a parametric drapery in ``lightshow.draperies``."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            DRAPERY_KINDS,
        )

        uid = str(payload.get("uid") or "")
        drapery = next((d for d in self.lightshow.draperies if d.uid == uid), None)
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
            self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True}

    def _viz_drapery_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Remove a parametric drapery from ``lightshow.draperies``."""
        uid = str(payload.get("uid") or "")
        before = len(self.lightshow.draperies)
        self.lightshow.draperies = [d for d in self.lightshow.draperies if d.uid != uid]
        if len(self.lightshow.draperies) == before:
            return {"ok": False, "error": f"Unknown drapery: {uid}"}
        self.lightshow.set_modified()
        self.publish_patch()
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
            name = f"FP {len(self.lightshow.focus_points) + 1}"
        fp = FocusPoint(
            name=name,
            x=float(payload.get("x", 0.0)),
            y=float(payload.get("y", 0.0)),
            z=max(0.0, float(payload.get("z", 1.6))),
            radius=max(0.15, min(3.0, float(payload.get("radius", 0.45)))),
            color=str(payload.get("color") or "#f0a030"),
            layer=str(payload.get("layer") or "lighting"),
        )
        self.lightshow.focus_points.append(fp)
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "uid": fp.uid}

    def _viz_focus_point_update(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Update a named focus point and re-aim all linked fixtures automatically."""
        uid = str(payload.get("uid") or "")
        fp = next(
            (item for item in self.lightshow.focus_points if item.uid == uid), None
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
            for dev in self.lightshow.patch.devices.values():
                if getattr(dev, "focus_point_uid", "") == uid:
                    dev.focus_point = new_pt
            for pf in self.lightshow.plot_fixtures:
                if getattr(pf, "focus_point_uid", "") == uid:
                    pf.focus_point = new_pt
        if bool(payload.get("commit", True)):
            self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True}

    def _viz_focus_point_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Remove a named focus point and detach linked fixtures (keeping their
        coordinates)."""
        uid = str(payload.get("uid") or "")
        before = len(self.lightshow.focus_points)
        self.lightshow.focus_points = [
            fp for fp in self.lightshow.focus_points if fp.uid != uid
        ]
        if len(self.lightshow.focus_points) == before:
            return {"ok": False, "error": f"Unknown focus point: {uid}"}
        for dev in self.lightshow.patch.devices.values():
            if getattr(dev, "focus_point_uid", "") == uid:
                dev.focus_point_uid = ""
        for pf in self.lightshow.plot_fixtures:
            if getattr(pf, "focus_point_uid", "") == uid:
                pf.focus_point_uid = ""
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True}

    def _viz_annotation_add(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Add a persistent 2D dimension, stage axis, callout, or note."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlanAnnotation,
        )

        ann = PlanAnnotation.from_dict(payload)
        self.lightshow.annotations.append(ann)
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "uid": ann.uid}

    def _viz_annotation_update(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Update properties or points of a persistent 2D annotation."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            ANNOTATION_KINDS,
        )

        uid = str(payload.get("uid") or "")
        ann = next((a for a in self.lightshow.annotations if a.uid == uid), None)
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
            self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True}

    def _viz_annotation_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Delete a persistent 2D annotation by UID."""
        uid = str(payload.get("uid") or "")
        before = len(self.lightshow.annotations)
        self.lightshow.annotations = [
            a for a in self.lightshow.annotations if a.uid != uid
        ]
        if len(self.lightshow.annotations) == before:
            return {"ok": False, "error": f"Unknown annotation: {uid}"}
        self.lightshow.set_modified()
        self.publish_patch()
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
        if not self.lightshow.plan_layers:
            self.lightshow.plan_layers = default_plan_layers()
        existing = next(
            (
                idx
                for idx, item in enumerate(self.lightshow.plan_layers)
                if item.id == layer.id
            ),
            None,
        )
        if existing is not None:
            layer.builtin = self.lightshow.plan_layers[existing].builtin
            self.lightshow.plan_layers[existing] = layer
        else:
            layer.builtin = False
            self.lightshow.plan_layers.append(layer)
        self.lightshow.plan_layers.sort(key=lambda item: item.order)
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "layer": layer.to_dict()}

    def _viz_layer_delete(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Delete a user plan layer and reassign its fixtures/pipes to defaults."""
        layer_id = str(payload.get("id") or "").strip()
        if not layer_id:
            return {"ok": False, "error": "Missing layer id"}
        target = next(
            (item for item in self.lightshow.plan_layers if item.id == layer_id),
            None,
        )
        if target is None:
            return {"ok": False, "error": f"Unknown layer: {layer_id}"}
        if target.builtin:
            return {"ok": False, "error": "Cannot delete built-in layer"}
        self.lightshow.plan_layers = [
            item for item in self.lightshow.plan_layers if item.id != layer_id
        ]
        for dev in self.lightshow.patch.devices.values():
            if getattr(dev, "layer", "") == layer_id:
                dev.layer = ""
        for pf in self.lightshow.plot_fixtures:
            if pf.layer == layer_id:
                pf.layer = ""
        for pipe in self.lightshow.lighting_pipes:
            if pipe.layer == layer_id:
                pipe.layer = ""
        for drapery in self.lightshow.draperies:
            if drapery.layer == layer_id:
                drapery.layer = ""
        self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True}

    def _viz_underlay_set(
        self, payload: dict[str, typing.Any]
    ) -> dict[str, typing.Any]:
        """Set or clear the calibrated 2D background underlay."""
        from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
            PlanUnderlay,
        )

        raw = payload.get("underlay")
        if raw is None:
            self.lightshow.plan_underlay = None
        elif isinstance(raw, dict) and str(raw.get("path") or "").strip():
            self.lightshow.plan_underlay = PlanUnderlay.from_dict(raw)
        else:
            self.lightshow.plan_underlay = None
        self.lightshow.set_modified()
        self.publish_patch()
        return {
            "ok": True,
            "underlay": (
                self.lightshow.plan_underlay.to_dict()
                if self.lightshow.plan_underlay is not None
                else None
            ),
        }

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
                self.lightshow,
                mvr_path,
                recenter_xy=recenter_xy,
                include_scenery=include_scenery,
                max_scenery_triangles=max_scenery_triangles,
                skip_annotation_layers=skip_annotation_layers,
                merge_by_uuid=merge_by_uuid,
            )
        except Exception as err:  # pylint: disable=broad-exception-caught
            return {"ok": False, "error": str(err)}
        self.lightshow.set_modified()
        self.publish_patch()
        self.emit("patch.changed")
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

        lib = getattr(self.lightshow, "fixture_library", None)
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
            beam_angle=max(1.0, min(170.0, beam_angle)),
            beam_angle_min=beam_angle_min,
            beam_angle_max=beam_angle_max,
            beam_ratio=max(1.0, min(4.0, beam_ratio)),
            beam_rotation=max(-180.0, min(180.0, beam_rotation)),
            gel=gel,
            gel_color=gel_color,
            layer=str(payload.get("layer") or ""),
        )
        self.lightshow.plot_fixtures.append(pf)
        self.lightshow.set_modified()
        self.publish_patch()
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

        lib = getattr(self.lightshow, "fixture_library", None)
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
            self.lightshow.plot_fixtures.append(pf)
            created_uids.append(pf.uid)

        self.lightshow.set_modified()
        self.publish_patch()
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
            (item for item in self.lightshow.plot_fixtures if item.uid == uid), None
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
                        for fp in getattr(self.lightshow, "focus_points", ())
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
        if "label" in payload and payload["label"] is not None:
            pf.label = str(payload["label"])
        if "gel" in payload and payload["gel"] is not None:
            pf.gel = str(payload["gel"]).strip()
            pf.gel_color = resolve_gel_hex(pf.gel) if pf.gel else ""
        if "gel_color" in payload and payload["gel_color"] is not None:
            pf.gel_color = str(payload["gel_color"])
        if "layer" in payload and payload["layer"] is not None:
            pf.layer = str(payload["layer"]).strip()
        if "model" in payload and payload["model"]:
            old_model = pf.model
            new_mfr = str(payload.get("manufacturer") or pf.manufacturer or "Generic")
            new_model = str(payload["model"])
            new_mode = str(payload.get("mode") or "")
            pf.manufacturer = new_mfr
            pf.model = new_model
            pf.mode = new_mode
            lib = getattr(self.lightshow, "fixture_library", None)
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
            self.lightshow.set_modified()
        self.publish_patch()
        return {"ok": True, "uid": pf.uid, "fixture": pf.to_dict()}

    def _viz_plot_delete(self, payload: dict[str, typing.Any]) -> dict[str, typing.Any]:
        """Remove a plot-only fixture by UID."""
        uid = str(payload.get("uid") or "")
        before = len(self.lightshow.plot_fixtures)
        self.lightshow.plot_fixtures = [
            item for item in self.lightshow.plot_fixtures if item.uid != uid
        ]
        if len(self.lightshow.plot_fixtures) == before:
            return {"ok": False, "error": f"Unknown plot fixture {uid}"}
        self.lightshow.set_modified()
        self.publish_patch()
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
        if channel in self.lightshow.patch.devices:
            return {"ok": False, "error": f"Channel {channel} already exists in patch"}

        idx = next(
            (
                i
                for i, item in enumerate(self.lightshow.plot_fixtures)
                if item.uid == uid
            ),
            None,
        )
        if idx is None:
            return {"ok": False, "error": f"Unknown plot fixture {uid}"}
        pf = self.lightshow.plot_fixtures[idx]

        lib = getattr(self.lightshow, "fixture_library", None)
        fdef = None
        if lib is not None:
            try:
                fdef = lib.get(pf.manufacturer, pf.model)
            except KeyError:
                fdef = None
        if fdef is None:
            fdef = create_dimmer_definition()

        mode_name = pf.mode or (fdef.dmx_modes[0].name if fdef.dmx_modes else None)
        dev = self.lightshow.patch.patch_device(
            channel,
            fdef,
            universe=0,
            address=0,
            mode_name=mode_name,
            label=pf.label or pf.model,
        )
        dev.position = pf.position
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

        self.lightshow.plot_fixtures.pop(idx)
        self.lightshow.set_modified()
        self.publish_patch()
        self.emit("patch.changed")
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

        by_uid = {pf.uid: pf for pf in self.lightshow.plot_fixtures}
        missing = [u for u in uids if u not in by_uid]
        if missing:
            return {"ok": False, "error": f"Unknown plot fixture {missing[0]}"}

        # Pre-compute target channel numbers to validate atomically
        used = set(self.lightshow.patch.devices.keys())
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

        lib = getattr(self.lightshow, "fixture_library", None)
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
            dev = self.lightshow.patch.patch_device(
                target_ch,
                fdef,
                universe=0,
                address=0,
                mode_name=mode_name,
                label=pf.label or pf.model,
            )
            dev.position = pf.position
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
            promoted_uids.add(uid)

        self.lightshow.plot_fixtures = [
            pf for pf in self.lightshow.plot_fixtures if pf.uid not in promoted_uids
        ]
        self.lightshow.set_modified()
        self.publish_patch()
        self.emit("patch.changed")
        return {
            "ok": True,
            "assigned": [[u, c] for u, c in plan],
            "next_channel": ch,
        }

    def init_midi(
        self, on_ports_changed: typing.Optional[typing.Callable[[], None]] = None
    ) -> Midi:
        """Create the MIDI controller (if needed) and register default bindings.

        Args:
            on_ports_changed: Optional callback invoked when MIDI ports change.

        Returns:
            The MIDI controller attached to this application.
        """
        if self.midi is not None:
            return self.midi

        # pylint: disable=import-outside-toplevel
        from olc.controllers.midi import Midi

        self.midi = Midi(typing.cast(typing.Any, self), on_ports_changed)
        for name, note in [
            ("playback.go", 94),
            ("playback.go_back", 86),
            ("playback.pause", 93),
            ("playback.sequence_minus", 91),
            ("playback.sequence_plus", 92),
        ]:
            self.action_registry.register_binding(
                name, MidiBinding(name, "note", 0, note)
            )
        self.midi.messages.lcd.show_faders()
        return self.midi

    def init_osc(self) -> Osc:
        """Create the OSC controller (if needed) and register default bindings.

        Returns:
            The OSC controller attached to this application.
        """
        if self.osc is not None:
            return self.osc

        # pylint: disable=import-outside-toplevel
        from olc.controllers.osc import Osc

        self.osc = Osc(typing.cast(typing.Any, self))
        for name in (
            "playback.go",
            "playback.go_back",
            "playback.pause",
            "playback.sequence_minus",
            "playback.sequence_plus",
        ):
            self.action_registry.register_binding(
                name, OscBinding(name, f"/olc/{name.replace('.', '/')}")
            )
        return self.osc

    def start(self) -> None:
        """Start backend hardware and communications services."""
        self.backend = DMXBackend(self.lightshow)
        if self.engine:
            self.engine.start()
        if self.osc is None:
            self.init_osc()
        if self.midi is None:
            try:
                self.init_midi()
            except Exception as err:  # pylint: disable=broad-exception-caught
                print(f"[MIDI] Unable to initialize MIDI: {err}")

    def stop(self) -> None:
        """Gracefully stop DMX, OSC, and MIDI services."""
        self.effects_engine.stop_all()
        self.playback_arbitrator.clear()
        self.playback_engine.clear()
        if self.backend:
            self.backend.stop()
        if self.osc:
            self.osc.stop()
        if self.midi:
            self.midi.stop()
        if self.engine:
            self.engine.stop()

    def zoom(self, direction: str) -> None:
        """Adjust zoom level with debouncing, emitting events in real-time.

        Args:
            direction: Zoom direction, "in" or "out".
        """
        if not self._is_zooming:
            self._is_zooming = True
            self._zoom_start_level = self.zoom_level

        current_zoom = self.zoom_level
        if direction == "in":
            new_zoom = min(current_zoom + 0.05, 2.0)
        else:
            new_zoom = max(current_zoom - 0.05, 0.5)

        self.zoom_level = new_zoom
        self.emit("gui.zoom_changed", new_zoom)

        if self._zoom_timer is not None:
            self._zoom_timer.cancel()

        self._zoom_timer = threading.Timer(
            self._ZOOM_DEBOUNCE_SECONDS, self._finalize_zoom
        )
        self._zoom_timer.start()

    def _finalize_zoom(self) -> None:
        """Callback to finalize continuous zoom by executing Core Action."""
        self._is_zooming = False
        self._zoom_timer = None
        final_zoom = self.zoom_level
        self.zoom_level = self._zoom_start_level
        self.action_registry.execute("gui.zoom", final_zoom)

    def get_channel_composite_level(
        self,
        channel_idx: int,
        *,
        curr_resolved: ResolvedState | None = None,
        prev_resolved: ResolvedState | None = None,
    ) -> tuple[float, dict[str, float]]:
        """Return (level, color_level) for 0-based *channel_idx* from DMX backend."""
        if self.backend is None:
            return (0.0, {})
        if curr_resolved is None and prev_resolved is None:
            return self.backend.dmx.get_composite_level(channel_idx)
        try:
            return self.backend.dmx.get_composite_level(
                channel_idx,
                curr_resolved=curr_resolved,
                prev_resolved=prev_resolved,
            )
        except TypeError:
            return self.backend.dmx.get_composite_level(channel_idx)

    def get_main_fader_value(self) -> float:
        """Return the current Main Fader value [0.0..1.0]."""
        if self.backend is None:
            return 1.0
        return float(self.backend.dmx.main_fader.value)

    def get_dmx_frame_level(self, universe_idx: int, offset: int) -> int | None:
        """Return DMX frame value for *universe_idx* and 0-based *offset*."""
        if self.backend is None:
            return None
        frame = self.backend.dmx.frame
        if 0 <= universe_idx < len(frame) and 0 <= offset < len(frame[universe_idx]):
            return int(frame[universe_idx][offset])
        return None

    def get_user_channel_level(self, channel_idx: int) -> float:
        """Return the manual user level for 0-based *channel_idx* (-1.0 if unset)."""
        if self.backend is None:
            return -1.0
        user_levels = self.backend.dmx.levels.get("user")
        if user_levels is not None and 0 <= channel_idx < len(user_levels):
            return float(user_levels[channel_idx])
        return -1.0
