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

import typing

from olc.controllers.midi import Midi
from olc.define import MAX_FADER_PER_PAGE
from olc.devices.device import LightingDevice
from olc.devices.fixture import FixtureDefinition
from olc.files.import_types import Action
from olc.show.channel_time import ChannelTime
from olc.show.cue import Cue
from olc.show.cue_part import CuePart
from olc.show.curve import (
    InterpolateCurve,
    LimitCurve,
    PointsCurve,
    SegmentsCurve,
    SteppedCurve,
)
from olc.show.effect import EffectDefinition, deserialize_effect_refs
from olc.show.fader import LEGACY_FADER_TYPE_GROUP, FaderType
from olc.show.group import Group
from olc.show.independent import IndependentType
from olc.show.palette import Palette, PaletteCategory, deserialize_palette_refs
from olc.show.sequence import Sequence, normalize_goback_time_mode
from olc.show.step import Step

if typing.TYPE_CHECKING:
    from olc.show.lightshow import LightShow


class ParsedData:
    """To store imported information"""

    patch: dict[int, list]
    sequence: dict
    data: dict
    lightshow: LightShow
    midi: Midi | None

    def __init__(self, lightshow: LightShow, midi: Midi | None = None) -> None:
        self.lightshow = lightshow
        self.midi = midi
        self.data = {
            "console": {"console": "", "manufacturer": ""},
            "curves": {},
            "fixture_definitions": [],
            "gobo_library": {},
            "devices": {},
            "patch": {},
            "show_metadata": {},
            "stage": {},
            "scenery": [],
            "scene_objects": [],
            "scene_assets": {},
            "scene_assets_bin": "",
            "plot_fixtures": [],
            "sequences": {1: {"label": "", "mode": "normal", "steps": {}, "cues": {}}},
            "groups": {},
            "palettes": {},
            "effects": [],
            "independents": {},
            "cues": {},
            "faders": {},
            "midi": {},
            "universes": {},
            "workspace": {},
        }

    def clean(self) -> None:
        """Remove useless data and migrate legacy groups/faders to Groups/Presets."""
        # Remove Sequences without cue
        keys = []
        for sequence, values in self.data["sequences"].items():
            if not values.get("cues"):
                keys.append(sequence)
        for key in keys:
            self.data["sequences"].pop(key)

        faders_data = self.data.get("faders") or {}
        referenced_legacy_groups: set[float] = {
            float(values["contents"])
            for values in faders_data.values()
            if values.get("type") == LEGACY_FADER_TYPE_GROUP
            and isinstance(values.get("contents"), (int, float))
        }

        presets_dict: dict[typing.Any, typing.Any] | None = None

        for group_number, grp in (self.data.get("groups") or {}).items():
            raw_chans = grp.get("channels")
            if isinstance(raw_chans, dict):
                raw_levels: typing.Any = raw_chans
                grp["channels"] = list(
                    dict.fromkeys(int(ch) for ch in raw_levels.keys())
                )
            else:
                raw_levels = grp.pop("legacy_levels", None)
                grp["channels"] = list(
                    dict.fromkeys(int(ch) for ch in (raw_chans or []))
                )

            if (isinstance(raw_levels, dict) and raw_levels) or (
                float(group_number) in referenced_legacy_groups
            ):
                norm_levels = (
                    self._normalize_channels_dict(raw_levels)
                    if isinstance(raw_levels, dict)
                    else {}
                )
                if presets_dict is None:
                    presets_dict = self.data.setdefault("palettes", {}).setdefault(
                        PaletteCategory.PRESET.value, {}
                    )
                p_num = float(group_number)
                if p_num not in presets_dict:
                    presets_dict[p_num] = {
                        "category": PaletteCategory.PRESET.value,
                        "number": p_num,
                        "label": grp.get("label") or str(group_number),
                        "channels": norm_levels,
                    }

        if not faders_data:
            return

        preset_num = 1.0
        for values in faders_data.values():
            raw_type = values.get("type")
            if raw_type == LEGACY_FADER_TYPE_GROUP:
                values["type"] = FaderType.PRESET
            elif raw_type == FaderType.CHANNELS:
                if presets_dict is None:
                    presets_dict = self.data.setdefault("palettes", {}).setdefault(
                        PaletteCategory.PRESET.value, {}
                    )
                while preset_num in presets_dict:
                    preset_num += 1.0
                norm_levels = self._normalize_channels_dict(values.get("contents"))
                label = values.get("label") or f"Preset {int(preset_num)}"
                presets_dict[preset_num] = {
                    "category": PaletteCategory.PRESET.value,
                    "number": preset_num,
                    "label": label,
                    "channels": norm_levels,
                }
                values["type"] = FaderType.PRESET
                values["contents"] = preset_num
                preset_num += 1.0
            elif isinstance(raw_type, int) and not isinstance(raw_type, FaderType):
                try:
                    values["type"] = FaderType(raw_type)
                except ValueError:
                    values["type"] = FaderType.NONE

    def import_midi(self) -> None:
        """Import MIDI mapping"""
        if not self.data["midi"] or not self.midi:
            return

        if isinstance(self.midi, Midi):
            self.midi.from_dict(self.data["midi"])
        else:
            Midi.from_dict(self.midi, self.data["midi"])

    @staticmethod
    def _create_curve_from_dict(
        values: dict,
    ) -> LimitCurve | PointsCurve | None:
        """Create a curve instance from serialized dictionary."""
        curve_type = values.get("type")
        if curve_type == "LimitCurve":
            limit_val = values["limit"]
            limit_int = (
                int(round(limit_val * 255.0))
                if isinstance(limit_val, float) and 0.0 <= limit_val <= 1.0
                else int(limit_val)
            )
            return LimitCurve(limit=limit_int)
        if curve_type == "SegmentsCurve":
            curve: PointsCurve = SegmentsCurve()
        elif curve_type == "InterpolateCurve":
            curve = InterpolateCurve()
        elif curve_type == "SteppedCurve":
            curve = SteppedCurve()
        else:
            return None

        points = values.get("points", [])
        is_norm = values.get("normalized", False) or any(
            isinstance(p[0], float) and 0.0 < p[0] < 1.0 for p in points
        )
        converted: list[tuple[int, int]] = []
        for point in points:
            if is_norm:
                converted.append(
                    (
                        int(round(float(point[0]) * 255.0)),
                        int(round(float(point[1]) * 255.0)),
                    )
                )
            else:
                converted.append((int(round(point[0])), int(round(point[1]))))
        if converted:
            curve.set_points(converted)
        return curve

    def import_curves(self) -> None:
        """Import curves data"""
        if not self.data["curves"]:
            return
        for curve_nb, values in self.data["curves"].items():
            curve = self._create_curve_from_dict(values)
            if not curve:
                continue
            self.lightshow.curves.curves[curve_nb] = curve
            label = values.get("label")
            if label:
                curve.name = label

    def import_fixture_definitions(self) -> None:
        """Import embedded fixture definitions into lightshow.fixture_library."""
        fdefs = self.data.get("fixture_definitions")
        if not fdefs or not hasattr(self.lightshow, "fixture_library"):
            return
        for fdef_dict in fdefs:
            if isinstance(fdef_dict, dict):
                fdef = FixtureDefinition.from_dict(fdef_dict)
                existing = None
                try:
                    existing = self.lightshow.fixture_library.get(
                        fdef.manufacturer, fdef.model
                    )
                except KeyError:
                    existing = None
                if (
                    existing is not None
                    and not getattr(existing, "is_builtin", False)
                    and getattr(existing, "gdtf_id", "")
                    and not getattr(fdef, "gdtf_id", "")
                ):
                    continue
                self.lightshow.fixture_library.register(fdef)

    def import_patch(self) -> None:
        """Import data patch and lighting devices."""
        self.import_fixture_definitions()
        devices_data = self.data.get("devices")
        imported_dev_ids: set[int] = set()
        if devices_data:
            for dev_id, dev_dict in devices_data.items():
                if not isinstance(dev_dict, dict):
                    continue
                device = LightingDevice.from_dict(dev_dict)
                # Always start loaded fixtures dark; live output is driven by
                # playback, faders, independents, park, or manual user levels.
                device.set_intensity(0.0)
                if (
                    device.color_profile is None
                    and device.manufacturer
                    and device.model
                    and hasattr(self.lightshow, "fixture_library")
                ):
                    fdef = self.lightshow.fixture_library.get_by_key(
                        f"{device.manufacturer}:{device.model}"
                    )
                    if fdef is not None and fdef.color_profile is not None:
                        device.color_profile = fdef.color_profile
                self.lightshow.patch.restore_device(device)
                if hasattr(self.lightshow, "gobo_library"):
                    for ch in getattr(device, "channels", ()):
                        for r in getattr(ch, "ranges", ()):
                            gid = str(getattr(r, "gobo_id", "") or "").strip()
                            if gid and not gid.startswith("builtin:"):
                                self.lightshow.gobo_library.get(gid)
                imported_dev_ids.add(int(dev_id))
            self.lightshow.patch.invalidate_cache()

        for channel, values in self.data["patch"].items():
            ch_id = int(channel)
            if ch_id in imported_dev_ids:
                continue
            valid_outs = [o for o in values if int(o.get("output", 0)) > 0]
            if valid_outs:
                for out in valid_outs:
                    output = out["output"]
                    universe = out["universe"]
                    curve_nb = out.get("curve", 0)
                    self.lightshow.patch.add_output(ch_id, output, universe, curve_nb)
                    if (label := out.get("label")) and (
                        dev_obj := self.lightshow.patch.devices.get(ch_id)
                    ) is not None:
                        dev_obj.label = str(label)
            else:
                from olc.devices.device import FixtureType

                first_label = next(
                    (str(o.get("label")) for o in values if o.get("label")),
                    f"Dimmer {ch_id}",
                )
                first_curve = next(
                    (int(o.get("curve", 0)) for o in values if o.get("curve")), 0
                )
                dim_dev = LightingDevice(
                    fixture_id=ch_id,
                    label=first_label,
                    manufacturer="Generic",
                    model="Dimmer",
                    fixture_type=FixtureType.DIMMER,
                    channels=[],
                )
                if first_curve > 0:
                    dim_dev.set_curve_id(first_curve)
                self.lightshow.patch.restore_device(dim_dev)

            if (meta := self.data.get("patch_meta", {}).get(ch_id)) and (
                dev_obj := self.lightshow.patch.devices.get(ch_id)
            ) is not None:
                self._apply_patch_meta_to_device(dev_obj, meta)

        for ch_key, meta in (self.data.get("patch_meta") or {}).items():
            ch_id = int(ch_key)
            if not isinstance(meta, dict) or ch_id in self.lightshow.patch.devices:
                continue
            from olc.devices.channel import Channel, ChannelType
            from olc.devices.device import FixtureType

            dim_lbl = str(meta.get("label") or f"Dimmer {ch_id}")
            dim_dev = LightingDevice(
                fixture_id=ch_id,
                label=dim_lbl,
                manufacturer="Generic",
                model="Dimmer",
                fixture_type=FixtureType.DIMMER,
                channels=[
                    Channel(
                        channel_type=ChannelType.INTENSITY,
                        universe=0,
                        address=0,
                        label=dim_lbl,
                    )
                ],
            )
            self._apply_patch_meta_to_device(dim_dev, meta)
            self.lightshow.patch.restore_device(dim_dev)

    @staticmethod
    def _apply_patch_meta_to_device(
        dev_obj: LightingDevice, meta: dict[typing.Any, typing.Any]
    ) -> None:
        if "position" in meta:
            p = meta["position"]
            dev_obj.position = (float(p[0]), float(p[1]), float(p[2]))
            dev_obj.placed = bool(meta.get("placed", True))
        elif "placed" in meta:
            dev_obj.placed = bool(meta["placed"])
        if "orientation" in meta:
            o = meta["orientation"]
            dev_obj.orientation = (float(o[0]), float(o[1]), float(o[2]))
        if "focus_point" in meta:
            fp = meta["focus_point"]
            dev_obj.focus_point = (float(fp[0]), float(fp[1]), float(fp[2]))
        if "beam_angle" in meta:
            dev_obj.beam_angle = max(1.0, min(180.0, float(meta["beam_angle"])))
        if "gel" in meta:
            dev_obj.gel = str(meta["gel"])
        if "gel_color" in meta:
            dev_obj.gel_color = str(meta["gel_color"])
        if "notes" in meta:
            dev_obj.notes = str(meta["notes"])

    def _normalize_channels_dict(
        self, channels: dict[typing.Any, typing.Any] | None
    ) -> dict[int, float]:
        """Convert channel levels dict to normalized [0.0..1.0] floats."""
        if not channels:
            return {}
        is_norm = bool(self.data.get("normalized_levels", True))
        return {
            int(ch): max(
                0.0,
                min(1.0, float(lvl) if is_norm else float(lvl) / 255.0),
            )
            for ch, lvl in channels.items()
        }

    def import_groups(self) -> None:
        """Import groups data as ordered pure channel selections."""
        if not self.data.get("groups"):
            return
        for group_number, values in self.data["groups"].items():
            raw_channels = values.get("channels")
            if isinstance(raw_channels, dict):
                channels = list(dict.fromkeys(int(ch) for ch in raw_channels.keys()))
            elif isinstance(raw_channels, (list, tuple, set)):
                channels = list(dict.fromkeys(int(ch) for ch in raw_channels))
            else:
                channels = []
            label = values.get("label") or ""
            group = self.lightshow.groups.get(group_number)
            if group is not None:
                group.set_text(label)
                group.set_channels(channels)
            else:
                # Create new group
                self.lightshow.groups.add(Group(group_number, channels, label))

    def import_palettes(self) -> None:
        """Import IFCB Palettes and Presets data."""
        palettes_data = self.data.get("palettes")
        if not palettes_data or not hasattr(self.lightshow, "palettes"):
            return
        self.lightshow.palettes.from_dict(palettes_data, clear=False)

    def import_effects(self) -> None:
        """Import procedural Effects data."""
        effects_data = self.data.get("effects")
        if not effects_data or not hasattr(self.lightshow, "effects"):
            return
        # REPLACE clears the pool beforehand; MERGE keeps non-conflicting effects.
        for item in effects_data:
            if isinstance(item, dict):
                self.lightshow.effects.add(EffectDefinition.from_dict(item))

    def import_faders(self, actions: dict[str, typing.Any]) -> None:
        """Import faders data

        Args:
            actions: Imported action
        """
        if not self.data["faders"]:
            return
        for values in self.data["faders"].values():
            page = values.get("page")
            number = values.get("number")
            fader_type = values.get("type")
            contents = values.get("contents")
            # Don't create fader for non imported elements
            if (
                fader_type == FaderType.SEQUENCE
                and actions["sequences"].get(contents) is Action.IGNORE
            ):
                continue
            if (
                fader_type == FaderType.PRESET
                and actions.get("palettes", Action.REPLACE) is Action.IGNORE
                and actions["sequences"].get(1) is Action.IGNORE
            ):
                continue
            if (
                fader_type == FaderType.EFFECT
                and actions.get("effects", Action.REPLACE) is Action.IGNORE
            ):
                continue
            if number <= MAX_FADER_PER_PAGE:
                if (
                    isinstance(page, int)
                    and page > self.lightshow.fader_bank.max_fader_page
                ):
                    self.lightshow.fader_bank.set_max_pages(page)
                self.lightshow.fader_bank.set_fader(page, number, fader_type, contents)
                fader_obj = self.lightshow.fader_bank.faders[page][number]
                if fader_obj is not None:
                    if values.get("exempt_grand_master"):
                        fader_obj.exempt_grand_master = True
                    if values.get("intensity_master") and hasattr(
                        fader_obj, "intensity_master"
                    ):
                        fader_obj.intensity_master = True
                    for flag in (
                        "exclude_record",
                        "inhibitive",
                        "solo_mode",
                        "swop_protect",
                        "locked",
                    ):
                        if values.get(flag) and hasattr(fader_obj, flag):
                            setattr(fader_obj, flag, True)
                    if values.get("inhibitive"):
                        fader_obj.level = (
                            float(values["level"])
                            if values.get("level") is not None
                            else 1.0
                        )
                if values.get("fixed"):
                    self.lightshow.fader_bank.set_fader_fixed(page, number, True)
                if fader_type == FaderType.FX_MASTER:
                    m_kind = str(values.get("master_kind", "speed"))
                    m_id = int(values.get("master_id", 1))
                    if hasattr(fader_obj, "set_contents"):
                        fader_obj.set_contents((m_kind, m_id))
                    if values.get("text"):
                        fader_obj.text = str(values["text"])
                    if values.get("level") is not None and hasattr(
                        fader_obj, "set_level"
                    ):
                        fader_obj.set_level(float(values["level"]))
                if fader_type == FaderType.EFFECT:
                    eff_chs = values.get("effect_channels")
                    if isinstance(eff_chs, list) and hasattr(
                        fader_obj, "effect_channels"
                    ):
                        fader_obj.effect_channels = [int(c) for c in eff_chs]
                        if hasattr(fader_obj, "update_channels"):
                            fader_obj.update_channels()
                    ctrl_mode = values.get("control_mode")
                    if ctrl_mode in ("size", "rate", "both") and hasattr(
                        fader_obj, "control_mode"
                    ):
                        fader_obj.control_mode = str(ctrl_mode)
                    base_chs = values.get("base_channels")
                    if (
                        isinstance(base_chs, dict)
                        and base_chs
                        and hasattr(fader_obj, "set_base_channels")
                    ):
                        fader_obj.set_base_channels(
                            self._normalize_channels_dict(base_chs)
                        )
                    if values.get("modifier_only") and hasattr(
                        fader_obj, "modifier_only"
                    ):
                        fader_obj.modifier_only = True
                    if values.get("min_scale") is not None and hasattr(
                        fader_obj, "min_scale"
                    ):
                        fader_obj.min_scale = max(0.0, float(values["min_scale"]))
                    if values.get("max_scale") is not None and hasattr(
                        fader_obj, "max_scale"
                    ):
                        fader_obj.max_scale = max(1.0, float(values["max_scale"]))
                    if values.get("base_size_scale") is not None and hasattr(
                        fader_obj, "base_size_scale"
                    ):
                        fader_obj.base_size_scale = max(
                            0.0, float(values["base_size_scale"])
                        )
                    if values.get("base_rate_scale") is not None and hasattr(
                        fader_obj, "base_rate_scale"
                    ):
                        fader_obj.base_rate_scale = max(
                            0.0, float(values["base_rate_scale"])
                        )
                    if values.get("level") is not None and fader_obj is not None:
                        fader_obj.level = float(values["level"])
                    if fader_text := values.get("text"):
                        fader_obj.text = str(fader_text)

    def import_independents(self) -> None:
        """Import independents data"""
        for inde_number, values in self.data["independents"].items():
            channels = self._normalize_channels_dict(values.get("channels"))
            label = values.get("label")
            inde_type = IndependentType(values.get("type", "knob"))
            for inde in self.lightshow.independents.independents:
                if inde_number == inde.number:
                    inde.text = label
                    inde.levels = channels
                    inde.inde_type = inde_type
                    self.lightshow.independents.update(inde)
                    break

    def import_show_metadata(self) -> None:
        """Apply show-level metadata (title, home_preset, fader_pages) to lightshow."""
        meta = self.data.get("show_metadata")
        if not isinstance(meta, dict):
            return
        if "title" in meta and meta["title"] is not None:
            self.lightshow.title = str(meta["title"])
        if "home_preset" in meta:
            hp = meta["home_preset"]
            self.lightshow.home_preset = float(hp) if hp is not None else None
        if "fader_pages" in meta and meta["fader_pages"] is not None:
            fader_bank = getattr(self.lightshow, "fader_bank", None)
            if fader_bank is not None and hasattr(fader_bank, "set_max_pages"):
                fader_bank.set_max_pages(int(meta["fader_pages"]))
        if (
            "skip_empty_fader_pages" in meta
            and meta["skip_empty_fader_pages"] is not None
        ):
            fader_bank = getattr(self.lightshow, "fader_bank", None)
            if fader_bank is not None:
                fader_bank.skip_empty_pages = bool(meta["skip_empty_fader_pages"])

    def import_stage(self) -> None:
        """Apply 3D stage floor and fog configuration to lightshow."""
        stage_data = self.data.get("stage")
        if isinstance(stage_data, dict) and stage_data:
            from olc.show.lightshow import StageConfig  # pylint: disable=import-outside-toplevel

            self.lightshow.stage = StageConfig.from_dict(stage_data)
            app = getattr(self.lightshow, "app", None)
            if app is not None:
                if hasattr(app, "publish_patch"):
                    app.publish_patch()
                if hasattr(app, "emit"):
                    app.emit("stage.changed", self.lightshow.stage.to_dict())

    def import_scenery(self) -> None:
        """Load imported 3D scenery meshes into lightshow.scenery."""
        scenery = self.data.get("scenery")
        if isinstance(scenery, list) and scenery:
            self.lightshow.scenery = list(scenery)

    def import_scene_objects(self) -> None:
        """Load instanced ``SceneAsset``s and ``SceneObject``s into ``lightshow``."""
        from olc.show.scene import (  # pylint: disable=import-outside-toplevel
            SceneAsset,
            SceneObject,
            decode_scene_assets_b64,
            legacy_scenery_to_scene_objects,
        )

        raw_objs = self.data.get("scene_objects")
        raw_assets = self.data.get("scene_assets")
        raw_bin = self.data.get("scene_assets_bin")

        assets: dict[str, SceneAsset] = {}
        if isinstance(raw_bin, str) and raw_bin:
            assets.update(decode_scene_assets_b64(raw_bin))
        if isinstance(raw_assets, dict):
            for aid, item in raw_assets.items():
                if isinstance(item, SceneAsset):
                    assets[str(aid)] = item
                elif isinstance(item, dict):
                    assets[str(aid)] = SceneAsset.from_dict(item)

        objects: list[SceneObject] = []
        if isinstance(raw_objs, list) and raw_objs:
            for item in raw_objs:
                if isinstance(item, SceneObject):
                    objects.append(item)
                elif isinstance(item, dict):
                    objects.append(SceneObject.from_dict(item))
        elif not objects:
            legacy = self.data.get("scenery")
            if isinstance(legacy, list) and legacy:
                assets, objects = legacy_scenery_to_scene_objects(legacy)
                self.lightshow.scenery = []

        if objects:
            used_ids = {o.asset_id for o in objects if o.asset_id}
            self.lightshow.scene_assets = {
                aid: a for aid, a in assets.items() if aid in used_ids
            }
            self.lightshow.scene_objects = objects

    def import_plot_fixtures(self) -> None:
        """Load plot-only fixtures (without console channels) into lightshow."""
        raw = self.data.get("plot_fixtures")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import PlotFixture  # pylint: disable=import-outside-toplevel

            self.lightshow.plot_fixtures = [
                PlotFixture.from_dict(item) for item in raw if isinstance(item, dict)
            ]

    def import_lighting_pipes(self) -> None:
        """Load explicit lighting pipes into lightshow."""
        raw = self.data.get("lighting_pipes")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import LightingPipe  # pylint: disable=import-outside-toplevel

            self.lightshow.lighting_pipes = [
                LightingPipe.from_dict(item) for item in raw if isinstance(item, dict)
            ]

    def import_draperies(self) -> None:
        """Load parametric draperies into lightshow."""
        raw = self.data.get("draperies")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import Drapery  # pylint: disable=import-outside-toplevel

            self.lightshow.draperies = [
                Drapery.from_dict(item) for item in raw if isinstance(item, dict)
            ]

    def import_focus_points(self) -> None:
        """Load named focus points into lightshow."""
        raw = self.data.get("focus_points")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import FocusPoint  # pylint: disable=import-outside-toplevel

            self.lightshow.focus_points = [
                FocusPoint.from_dict(item) for item in raw if isinstance(item, dict)
            ]

    def import_annotations(self) -> None:
        """Load persistent 2D dimensions, axes, and callouts into lightshow."""
        raw = self.data.get("annotations")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import (  # pylint: disable=import-outside-toplevel
                PlanAnnotation,
            )

            self.lightshow.annotations = [
                PlanAnnotation.from_dict(item) for item in raw if isinstance(item, dict)
            ]

    def import_plan_layers(self) -> None:
        """Load 2D plan layers into lightshow."""
        raw = self.data.get("plan_layers")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import PlanLayer  # pylint: disable=import-outside-toplevel

            self.lightshow.plan_layers = [
                PlanLayer.from_dict(item) for item in raw if isinstance(item, dict)
            ]

    def import_plan_underlays(self) -> None:
        """Load calibrated 2D/3D background underlays into lightshow."""
        raw = self.data.get("plan_underlays")
        if isinstance(raw, list) and raw:
            from olc.show.lightshow import PlanUnderlay  # pylint: disable=import-outside-toplevel

            self.lightshow.plan_underlays = [
                PlanUnderlay.from_dict(item)
                for item in raw
                if isinstance(item, dict) and item.get("path")
            ]

    def import_gobo_library(self) -> None:
        """Load custom gobo image assets into lightshow.gobo_library."""
        raw = self.data.get("gobo_library")
        if isinstance(raw, dict) and raw:
            from olc.devices.gobo import GoboLibrary  # pylint: disable=import-outside-toplevel

            loaded = GoboLibrary.from_dict(raw)
            for asset in loaded.all():
                self.lightshow.gobo_library.add(asset)

    @staticmethod
    def _apply_cue_metadata(cue: Cue, cue_dict: dict[str, typing.Any]) -> None:
        """Apply device_values, block/assert flags, notes, and execute_preset."""
        dev_vals = cue_dict.get("device_values")
        if dev_vals:
            cue.device_values = {
                int(k): {str(pk): pv for pk, pv in v.items()}
                for k, v in dev_vals.items()
            }
        else:
            cue.device_values = {}
        cue.palette_refs = deserialize_palette_refs(cue_dict.get("palette_refs"))
        cue.effect_refs = deserialize_effect_refs(cue_dict.get("effect_refs"))
        cue.is_block = bool(cue_dict.get("is_block", False))
        cue.is_assert = bool(cue_dict.get("is_assert", False))
        cue.is_int_block = bool(cue_dict.get("is_int_block", False))
        cue.notes = str(cue_dict.get("notes", ""))
        exec_preset = cue_dict.get("execute_preset")
        cue.execute_preset = float(exec_preset) if exec_preset is not None else None

    @staticmethod
    def _build_step_from_dict(
        sequence: int, cue: Cue, values: dict[str, typing.Any]
    ) -> Step:
        """Construct a Step from parsed dictionary values including IFCB times."""
        channel_time = {}
        ct_dict = values.get("channel_time")
        if isinstance(ct_dict, dict):
            for channel, times in ct_dict.items():
                channel_time[int(channel)] = ChannelTime(
                    times.get("delay", 0.0), times.get("time", 0.0)
                )
        parts: dict[int, CuePart] = {}
        parts_dict = values.get("parts")
        if isinstance(parts_dict, dict):
            for p_key, p_val in parts_dict.items():
                if isinstance(p_val, dict):
                    try:
                        p_num = int(p_key)
                    except (TypeError, ValueError):
                        continue
                    parts[p_num] = CuePart.from_dict(p_val, part_number=p_num)
        raw_link = values.get("link_cue")
        return Step(
            sequence,
            cue,
            time_in=float(values.get("time_in", 5.0)),
            time_out=float(values.get("time_out", 5.0)),
            delay_in=float(values.get("delay_in", 0.0)),
            delay_out=float(values.get("delay_out", 0.0)),
            wait=float(values.get("wait", 0.0)),
            channel_time=channel_time,
            text=str(values.get("label", "")),
            time_position=values.get("time_position"),
            delay_position=values.get("delay_position"),
            time_color=values.get("time_color"),
            delay_color=values.get("delay_color"),
            time_beam=values.get("time_beam"),
            delay_beam=values.get("delay_beam"),
            link_cue=float(raw_link) if raw_link is not None else None,
            loop_count=max(0, int(values.get("loop_count", 0))),
            curve_id=max(0, int(values.get("curve_id", 0))),
            parts=parts,
        )

    @staticmethod
    def _update_step_timings_from_dict(
        step: Step, values: dict[str, typing.Any]
    ) -> None:
        """Update fade timings, delays, channel times, and IFCB times on a step."""
        if "time_in" in values:
            step.time_in = float(values["time_in"])
        if "time_out" in values:
            step.time_out = float(values["time_out"])
        if "delay_in" in values:
            step.delay_in = float(values["delay_in"])
        if "delay_out" in values:
            step.delay_out = float(values["delay_out"])
        if "wait" in values:
            step.wait = float(values["wait"])
        if "channel_time" in values:
            channel_time: dict[int, ChannelTime] = {}
            ct_dict = values["channel_time"]
            if isinstance(ct_dict, dict):
                for channel, times in ct_dict.items():
                    channel_time[int(channel)] = ChannelTime(
                        times.get("delay", 0.0), times.get("time", 0.0)
                    )
            step.channel_time = channel_time
        if "parts" in values:
            parts: dict[int, CuePart] = {}
            parts_dict = values["parts"]
            if isinstance(parts_dict, dict):
                for p_key, p_val in parts_dict.items():
                    if isinstance(p_val, dict):
                        try:
                            p_num = int(p_key)
                        except (TypeError, ValueError):
                            continue
                        parts[p_num] = CuePart.from_dict(p_val, part_number=p_num)
            step.parts = parts
        ParsedData._update_step_ifcb_timings_from_dict(step, values)

    @staticmethod
    def _update_step_ifcb_timings_from_dict(
        step: Step, values: dict[str, typing.Any]
    ) -> None:
        """Update IFCB discrete fade and delay times on a step."""
        if "time_position" in values:
            step.time_position = values["time_position"]
        if "delay_position" in values:
            step.delay_position = values["delay_position"]
        if "time_color" in values:
            step.time_color = values["time_color"]
        if "delay_color" in values:
            step.delay_color = values["delay_color"]
        if "time_beam" in values:
            step.time_beam = values["time_beam"]
        if "delay_beam" in values:
            step.delay_beam = values["delay_beam"]
        if "link_cue" in values:
            raw_link = values["link_cue"]
            step.link_cue = float(raw_link) if raw_link is not None else None
        if "loop_count" in values:
            step.loop_count = max(0, int(values["loop_count"]))
        if "curve_id" in values:
            step.curve_id = max(0, int(values["curve_id"]))

    def import_presets(self) -> None:
        """Import legacy standalone cues (`sequence == 0`) as Presets."""
        for preset_number, values in self.data.get("cues", {}).items():
            num = float(preset_number)
            channels = self._normalize_channels_dict(values.get("channels"))
            label = values.get("label") or f"Preset {num:g}"
            raw_devs = values.get("device_values")
            device_values: dict[int, dict[str, typing.Any]] = (
                {int(k): dict(v) for k, v in raw_devs.items()}
                if isinstance(raw_devs, dict)
                else {}
            )
            raw_refs = values.get("palette_refs")
            palette_refs = (
                deserialize_palette_refs(raw_refs) if isinstance(raw_refs, dict) else {}
            )
            preset = self.lightshow.palettes.get(PaletteCategory.PRESET, num)
            if preset is not None:
                preset.channels = channels
                preset.text = label
                if device_values:
                    preset.device_values = device_values
                if palette_refs:
                    preset.palette_refs = palette_refs
            else:
                preset = Palette(
                    PaletteCategory.PRESET,
                    num,
                    text=label,
                    channels=channels,
                    device_values=device_values,
                    palette_refs=palette_refs,
                )
                self.lightshow.palettes.add(preset)

    def import_main_playback(self, sequence: int, action: Action) -> None:
        """Import Main Playback

        Args:
            sequence: Sequence number (Main Playback is always 1)
            action: Action type
        """
        if action is Action.REPLACE:
            self._replace_main_playback(sequence)
        elif action is Action.MERGE:
            self._merge_main_playback(sequence)

    def _replace_main_playback(self, sequence: int) -> None:
        seq_data = self.data["sequences"][sequence]
        self.lightshow.main_playback.text = str(seq_data.get("label", ""))
        self.lightshow.main_playback.tracking_mode = bool(
            seq_data.get("tracking_mode", False)
        )
        self.lightshow.main_playback.mib_enabled = bool(
            seq_data.get("mib_enabled", True)
        )
        self.lightshow.main_playback.mib_fade_time = float(
            seq_data.get("mib_fade_time", 2.0)
        )
        self.lightshow.main_playback.goback_time_mode = normalize_goback_time_mode(
            seq_data.get("goback_time_mode", "default")
        )
        self.lightshow.main_playback.apply_playback_options(seq_data)
        for values in seq_data["steps"].values():
            cue_number = values.get("cue")
            cue_dict = seq_data["cues"][cue_number]
            cue_channels = self._normalize_channels_dict(cue_dict["channels"])
            cue_text = cue_dict["label"]
            cue = Cue(sequence, cue_number, cue_channels, text=cue_text)
            self._apply_cue_metadata(cue, cue_dict)
            step = self._build_step_from_dict(sequence, cue, values)
            self.lightshow.main_playback.add_step(step)

    def _merge_main_playback(self, sequence: int) -> None:
        seq_data = self.data["sequences"][sequence]
        if seq_data.get("label"):
            self.lightshow.main_playback.text = str(seq_data["label"])
        if "tracking_mode" in seq_data:
            self.lightshow.main_playback.tracking_mode = bool(seq_data["tracking_mode"])
        if "mib_enabled" in seq_data:
            self.lightshow.main_playback.mib_enabled = bool(seq_data["mib_enabled"])
        if "mib_fade_time" in seq_data:
            self.lightshow.main_playback.mib_fade_time = float(
                seq_data["mib_fade_time"]
            )
        self.lightshow.main_playback.apply_playback_options(seq_data)
        sentinel_step = (
            self.lightshow.main_playback.steps.pop()
            if len(self.lightshow.main_playback.steps) > 1
            else None
        )
        for values in seq_data["steps"].values():
            cue_number = values.get("cue")
            cue_dict = seq_data["cues"][cue_number]
            cue_channels = self._normalize_channels_dict(cue_dict["channels"])
            cue_text = cue_dict["label"]
            existing_idx = next(
                (
                    idx
                    for idx, s in enumerate(self.lightshow.main_playback.steps)
                    if s.cue is not None and s.cue.number == cue_number
                ),
                None,
            )
            if existing_idx is not None:
                # If cue exist, update it
                existing_step = self.lightshow.main_playback.steps[existing_idx]
                cue = existing_step.cue
                if cue:
                    cue.channels = cue_channels
                    cue.text = cue_text
                    self._apply_cue_metadata(cue, cue_dict)
                existing_step.text = values.get("label", existing_step.text)
                self._update_step_timings_from_dict(existing_step, values)
            else:
                _found, step_nb = self.lightshow.main_playback.get_step(cue_number)
                cue = Cue(sequence, cue_number, cue_channels, text=cue_text)
                self.lightshow.main_playback.update_channels()
                self._apply_cue_metadata(cue, cue_dict)
                step = self._build_step_from_dict(sequence, cue, values)
                self.lightshow.main_playback.insert_step(step_nb, step)
        if sentinel_step is not None:
            self.lightshow.main_playback.steps.append(sentinel_step)
            self.lightshow.main_playback.last = len(self.lightshow.main_playback.steps)

    def import_secondary_sequence(self, sequence: int, action: Action) -> None:
        """Import Secondary Sequence.

        Args:
            sequence: Sequence number
            action: Action type
        """
        seq_data = self.data["sequences"][sequence]
        label = seq_data["label"]
        for index, seq_obj in enumerate(self.lightshow.sequences):
            if seq_obj.index == sequence:
                self.lightshow.sequences[index].text = label
                break
        else:
            self.lightshow.sequences.append(
                Sequence(
                    sequence,
                    text=label,
                    lightshow=self.lightshow,
                )
            )
            index = -1
            del self.lightshow.sequences[index].steps[1:]
        if "tracking_mode" in seq_data or action is Action.REPLACE:
            self.lightshow.sequences[index].tracking_mode = bool(
                seq_data.get("tracking_mode", False)
            )
        if "mib_enabled" in seq_data or action is Action.REPLACE:
            self.lightshow.sequences[index].mib_enabled = bool(
                seq_data.get("mib_enabled", True)
            )
        if "mib_fade_time" in seq_data or action is Action.REPLACE:
            self.lightshow.sequences[index].mib_fade_time = float(
                seq_data.get("mib_fade_time", 2.0)
            )
        if "goback_time_mode" in seq_data or action is Action.REPLACE:
            self.lightshow.sequences[
                index
            ].goback_time_mode = normalize_goback_time_mode(
                seq_data.get("goback_time_mode", "default")
            )
        self.lightshow.sequences[index].apply_playback_options(seq_data)
        if action is Action.REPLACE:
            self._replace_secondary_sequence(sequence, index)
        elif action is Action.MERGE:
            self._merge_secondary_sequence(sequence, index)

    def _merge_secondary_sequence(self, sequence: int, index: int) -> None:
        for values in self.data["sequences"][sequence]["steps"].values():
            cue_number = values.get("cue")
            cue_dict = self.data["sequences"][sequence]["cues"][cue_number]
            cue_channels = self._normalize_channels_dict(cue_dict["channels"])
            cue_text = cue_dict["label"]
            sec_seq = self.lightshow.sequences[index]
            existing_idx = next(
                (
                    idx
                    for idx, s in enumerate(sec_seq.steps)
                    if s.cue is not None and s.cue.number == cue_number
                ),
                None,
            )
            if existing_idx is not None:
                existing_step = sec_seq.steps[existing_idx]
                cue = existing_step.cue
                if cue:
                    cue.channels = cue_channels
                    cue.text = cue_text
                    self._apply_cue_metadata(cue, cue_dict)
                existing_step.text = values.get("label", existing_step.text)
                self._update_step_timings_from_dict(existing_step, values)
            else:
                _found, step_nb = sec_seq.get_step(cue_number)
                cue = Cue(sequence, cue_number, cue_channels, text=cue_text)
                sec_seq.cues.add(cue)
                self._apply_cue_metadata(cue, cue_dict)
                step = self._build_step_from_dict(sequence, cue, values)
                sec_seq.insert_step(step_nb, step)

    def _replace_secondary_sequence(self, sequence: int, index: int) -> None:
        for values in self.data["sequences"][sequence]["steps"].values():
            cue_number = values.get("cue")
            cue_dict = self.data["sequences"][sequence]["cues"][cue_number]
            cue_channels = self._normalize_channels_dict(cue_dict["channels"])
            cue_text = cue_dict["label"]
            for cue in self.lightshow.sequences[index].cues:
                if cue.number == cue_number:
                    # If cue exist, update it
                    cue.channels = cue_channels
                    cue.text = cue_text
                    self._apply_cue_metadata(cue, cue_dict)
                    break
            else:
                # Else, create it
                cue = Cue(sequence, cue_number, cue_channels, text=cue_text)
                self.lightshow.sequences[index].cues.add(cue)
                self._apply_cue_metadata(cue, cue_dict)
            step = self._build_step_from_dict(sequence, cue, values)
            self.lightshow.sequences[index].add_step(step)
