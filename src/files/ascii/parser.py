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

import html
import logging
import re
import typing
from enum import Enum, auto

from olc.define import (
    MAX_ALLOWED_FADER_PAGES,
    MAX_CHANNELS,
    MAX_FADER_PER_PAGE,
    NB_UNIVERSES,
    UNIVERSES,
    string_to_time,
)
from olc.devices.color_pick.gels import lookup_gel, resolve_gel_hex
from olc.devices.device import compute_focus_point_from_orientation
from olc.devices.gobo import GoboAsset, decode_eos_resource_hex
from olc.files.ascii.eos_devices import (
    apply_eos_patch_options,
    build_device_from_definition,
    build_fixture_definition,
    decode_eos_cue_params,
    ensure_proportion_preheat_curve,
    eos_param_id_to_olc_key,
    is_dimmer_personality,
    parse_eos_param_token,
)
from olc.files.ascii.eos_effects import (
    convert_eos_effect,
    new_eos_effect,
    parse_effect_data_value,
    record_eos_effect_line,
)
from olc.files.ascii.gdtf_matcher import (
    GdtfMatchResult,
    MatchStatus,
    match_eos_personality,
)
from olc.files.eos.a3d import eos_euler_to_olc
from olc.files.read import ReadFile
from olc.show.curve import LimitCurve
from olc.show.effect import add_effect_ref
from olc.show.fader import LEGACY_FADER_TYPE_GROUP, FaderType
from olc.show.palette import PaletteCategory, PaletteMode

LOGGER = logging.getLogger(__name__)
_TOKEN_SPLIT_RE = re.compile(r"[\t,/; =><@]+")

if typing.TYPE_CHECKING:
    from olc.files.import_file import ImportFile

_EOS_PALETTE_KEYWORDS: dict[str, PaletteCategory] = {
    "$intensitypalette": PaletteCategory.INTENSITY,
    "$focuspalette": PaletteCategory.FOCUS,
    "$colorpalette": PaletteCategory.COLOR,
    "$beampalette": PaletteCategory.BEAM,
}

_PATCH_TEXT_NOTE_KEYWORDS: frozenset[str] = frozenset(
    f"$$text{idx}" for idx in range(1, 11)
)

_RAW_TEXT_KEYWORDS: frozenset[str] = frozenset(
    {
        "text",
        "$$text",
        "$$utext",
        "$$presettext",
        "$$manuf",
        "$$model",
        "$$dcid",
        "$$pers",
        "$$persslot",
        "$$perssltext",
        "$$perssldcid",
        "$$notes",
        "$$title",
        "$$cuenotes",
        *_PATCH_TEXT_NOTE_KEYWORDS,
    }
)

_PERSSLOT_RE = re.compile(
    r"^(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?[\d.]+)\s+(-?[\d.]+)(?:\s+(.*))?$"
)


class State(Enum):
    """States for AsciiParser"""

    START = auto()
    NO_PRIMARY = auto()
    NEW_CUE = auto()
    NEW_GROUP = auto()
    NEW_SUB = auto()
    NEW_MPRIMARY = auto()
    NEW_PRESET = auto()
    NEW_EOS_PRESET = auto()
    NEW_PALETTE = auto()
    NEW_FADER = auto()
    NEW_PERSONALITY = auto()
    NEW_PATCH = auto()
    NEW_CURVE = auto()
    NEW_FADERDEF = auto()
    NEW_EFFECT = auto()
    NEW_RESOURCE = auto()
    IN_CUE = auto()
    IN_GROUP = auto()
    IN_SUB = auto()
    IN_SEQUENCE = auto()
    IN_INDEPENDENT = auto()
    IN_PRESET = auto()
    IN_EOS_PRESET = auto()
    IN_PALETTE = auto()
    IN_FADER = auto()
    IN_PERSONALITY = auto()
    IN_PATCH = auto()
    IN_CURVE = auto()
    IN_FADERDEF = auto()
    IN_EFFECT = auto()
    IN_RESOURCE = auto()


# pylint: disable=too-many-instance-attributes
class AsciiParser(ReadFile):
    """To Parse ASCII Light Cue files"""

    tokens: dict[str, tuple[str, ...]]
    state: State
    keyword: str
    args: list[str]
    current: dict[str, typing.Any]

    def __init__(
        self,
        imported: ImportFile,
        default_time: float,
        importation: bool = True,
    ) -> None:
        super().__init__(imported, window=imported.window, importation=importation)
        self._imported = imported
        self.lightshow = imported.lightshow
        self.data = imported.data.data
        self.default_time = default_time
        self.tokens = {
            "basic": (
                "clear",
                "console",
                "ident",
                "manufacturer",
                "patch",
                "set",
                "$paramtype",
                "$$title",
                "$$automark",
                "$$homepreset",
            ),
            "cue": (
                "chan",
                "down",
                "follow",
                "followon",
                "link",
                "$$link",
                "part",
                "text",
                "up",
                "$$block",
                "$$dwell",
                "$$param",
                "$$parttime",
                "$$parttimechan",
                "$$presettext",
                "$$text",
                "$$timecolor",
                "$$timedown",
                "$$timegraphic",
                "$$timeposition",
                "$$timeup",
                "$$utext",
                "$$wait",
            ),
        }
        self.state = State.START
        self.keyword = ""
        self.args = []
        self.param_types: dict[int, str] = {}
        self.personalities: dict[int, dict[str, typing.Any]] = {}
        self.channel_personality: dict[int, int] = {}
        self._registered_fdefs: dict[tuple[str, str], dict[str, typing.Any]] = {}
        self._pers_fdef_info: dict[int, tuple[dict[str, typing.Any], str]] = {}
        self._gdtf_matches: dict[int, GdtfMatchResult] = {}
        self._active_gdtf_offset_maps: dict[int, dict[int, typing.Any]] = {}
        self._palette_raw_params: dict[
            tuple[str, float], dict[int, dict[int, float]]
        ] = {}
        self._palette_raw_refs: dict[
            tuple[str, float], dict[int, dict[int, tuple[str, float]]]
        ] = {}
        self._palette_by_type_channels: dict[tuple[str, float], set[int]] = {}
        self._sub_raw_params: dict[int, dict[int, dict[int, float]]] = {}
        self._sub_raw_refs: dict[int, dict[int, dict[int, tuple[str, float]]]] = {}
        self._cue_raw_params: dict[tuple[int, float], dict[int, dict[int, float]]] = {}
        self._cue_raw_refs: dict[
            tuple[int, float], dict[int, dict[int, tuple[str, float]]]
        ] = {}
        self.subs: dict[int, dict[str, typing.Any]] = {}
        self._sub_preset_numbers: dict[int, float] = {}
        self._raw_effects: dict[float, dict[str, typing.Any]] = {}
        self._cue_effects: dict[tuple[int, float], dict[str, typing.Any]] = {}
        self._sub_effects: dict[int, dict[str, typing.Any]] = {}
        # Eos EffectChan category mask per effect (1 = intensity, 79 = all/beam...)
        self._effect_masks: dict[float, int] = {}
        self._cue_chan_moves: dict[tuple[int, float], dict[int, float]] = {}
        self._cue_execute_subs: dict[tuple[int, float], float] = {}
        self._eos_automark: bool | None = None
        self._current_resource: dict[str, typing.Any] | None = None
        self._patch_shaping: dict[int, tuple[float, float]] = {}
        self.current = {
            "step": 0,
            "cue": 0.0,
            "cue_part": 1,
            "part_timing": {
                "time_in": None,
                "delay_in": 0.0,
                "time_out": None,
                "delay_out": 0.0,
            },
            "channel_time": (0.0, 0.0),
            "sequence": 1,
            "group": 0.0,
            "independent": 0,
            "preset": 0.0,
            "eos_preset": 0.0,
            "palette": None,
            "fader": 0,
            "personality": 0,
            "patch_channel": 0,
            "patch_output": None,
            "curve": 0,
            "sub": 0,
            "faderdef": -1,
            "utext_active": False,
            "pending_wait": {},
        }

    def parse(self) -> None:
        """Parse file line by line, then resolve palettes and references."""
        for line in self.contents.splitlines():
            line = line.strip()
            if line:
                loop = self._do_parse(line)
                if not loop:
                    break
        self._finalize_personalities()
        self._finalize_patch_shaping()
        self._finalize_effects()
        self._finalize_unmounted_subs()
        self._resolve_palettes_and_refs()
        self._resolve_effect_refs()
        self._finalize_eos_tracking()

    def _do_parse(self, line: str) -> bool:
        """Parse line

        Args:
            line: string to parse

        Returns:
            True to continue reading loop, False to stop it
        """
        # Tokenize
        tokens = _TOKEN_SPLIT_RE.split(line)
        self.keyword = tokens[0].lower()
        # Specials keywords
        if self.keyword == "enddata":
            # Stop loop
            return False
        if self.keyword[0] == "!":
            # Ignore comment line
            return True
        if self.keyword == "$paramtype":
            parts = line.split(None, 3)
            self.args = parts[1:]
        elif self.keyword in _RAW_TEXT_KEYWORDS:
            # Preserve case, punctuation, HTML entities (&#8594;), and raw spacing
            parts = line.split(None, 1)
            self.args = [parts[1]] if len(parts) > 1 else []
        else:
            self.args = tokens[1:]
            # Remove comments at end of line
            for num, arg in enumerate(self.args):
                idx = arg.rfind("!")
                if idx >= 0:
                    self.args[num] = self.args[num][:idx]
                    self.args = self.args[: num + 1]
            self.args = [arg.lower() for arg in self.args if arg != ""]

        self._set_state()
        self._do_action()

        return True

    def _do_action(self) -> None:
        if self.keyword in self.tokens["basic"]:
            self._do_basic()
        elif self.state is State.NEW_MPRIMARY:
            self._new_mprimary()
        elif self.state is State.IN_SEQUENCE:
            self._do_sequence()
        elif self.state is State.NEW_CUE:
            self._new_cue()
        elif self.state is State.IN_CUE:
            self._do_cue()
        elif self.state is State.NEW_GROUP:
            self._new_group()
        elif self.state is State.IN_GROUP:
            self._do_group()
        elif self.state is State.IN_INDEPENDENT:
            self._do_independent()
        elif self.state is State.NEW_PRESET:
            self._new_preset()
        elif self.state is State.IN_PRESET:
            self._do_preset()
        elif self.state is State.NEW_EOS_PRESET:
            self._new_eos_preset()
        elif self.state is State.IN_EOS_PRESET:
            self._do_eos_preset()
        elif self.state is State.NEW_PALETTE:
            self._new_palette()
        elif self.state is State.IN_PALETTE:
            self._do_palette()
        elif self.state is State.NEW_FADER:
            self._new_fader()
        elif self.state is State.IN_FADER:
            self._do_fader()
        elif self.state is State.NEW_PERSONALITY:
            self._new_personality()
        elif self.state is State.IN_PERSONALITY:
            self._do_personality()
        elif self.state is State.NEW_PATCH:
            self._new_patch()
        elif self.state is State.IN_PATCH:
            self._do_patch_device()
        elif self.state is State.NEW_CURVE:
            self._new_curve()
        elif self.state is State.IN_CURVE:
            self._do_curve()
        elif self.state is State.NEW_SUB:
            self._new_sub()
        elif self.state is State.IN_SUB:
            self._do_sub()
        elif self.state is State.NEW_FADERDEF:
            self._new_faderdef()
        elif self.state is State.IN_FADERDEF:
            self._do_faderdef()
        elif self.state is State.NEW_EFFECT:
            self._new_effect()
        elif self.state is State.IN_EFFECT:
            self._do_effect()
        elif self.state is State.NEW_RESOURCE:
            self._new_resource()
        elif self.state is State.IN_RESOURCE:
            self._do_resource()

    def _do_basic(self) -> None:
        if self.keyword == "ident":
            if self.args[0] != "3:0":
                print("Unexpected protocol version")
        elif self.keyword == "manufacturer":
            self.data["console"]["manufacturer"] = self.args[0]
        elif self.keyword == "console":
            self.data["console"]["console"] = self.args[0]
        if self.keyword == "clear":
            # Lets user choose
            pass
        elif self.keyword == "patch":
            self._do_patch()
        elif self.keyword == "set":
            # Not implemented
            pass
        elif self.keyword == "$paramtype" and len(self.args) >= 3:
            self.param_types[int(self.args[0])] = self.args[2]
        elif self.keyword == "$$title" and self.args:
            self.data.setdefault("show_metadata", {})["title"] = html.unescape(
                self.args[0]
            )
        elif self.keyword == "$$automark":
            if self.args and self.args[0] in ("0", "false", "off"):
                self._eos_automark = False
            else:
                self._eos_automark = True
        elif self.keyword == "$$homepreset" and self.args:
            try:
                self.data.setdefault("show_metadata", {})["home_preset"] = float(
                    self.args[0]
                )
            except ValueError:
                pass

    def _do_patch(self) -> None:
        # self.args[0] is Page Patch, not used
        for index in range(1, len(self.args), 3):
            channel, dimmer, lvl = self.args[index : index + 3]
            level = self._get_level(lvl)
            self._add_patch(int(channel), int(dimmer), level)

    def _add_patch(self, channel: int, dimmer: int, level: float) -> None:
        """Add patch info to stored data

        Args:
            channel: Channel (1 - MAX_CHANNELS)
            dimmer: Dimmer (1 - 512 * NB_UNIVERSES)
            level: Proportional level (1 - 255)
        """
        univ_index = int((dimmer - 1) / 512)
        if univ_index < NB_UNIVERSES:
            univ = UNIVERSES[univ_index]
            if channel <= MAX_CHANNELS:
                address = dimmer - (512 * univ_index)
                curve_nb = 0
                if level < 1.0:
                    limit_dmx = int(round(level * 255.0))
                    curve_nb = self.lightshow.curves.find_limit_curve(limit_dmx)
                    if not curve_nb:
                        curve_nb = self.lightshow.curves.add_curve(
                            LimitCurve(limit_dmx)
                        )
                    self.data["curves"][curve_nb] = {
                        "type": "LimitCurve",
                        "limit": limit_dmx,
                    }
                if channel not in self.data["patch"]:
                    self.data["patch"][channel] = [
                        {"output": address, "universe": univ, "curve": curve_nb}
                    ]
                else:
                    self.data["patch"][channel].append(
                        {"output": address, "universe": univ, "curve": curve_nb}
                    )

    def _apply_label(self, target: dict[str, typing.Any], key: str = "label") -> None:
        """Apply Text / $$Text / $$UText to *target*, decoding HTML entities."""
        raw = self.args[0] if self.args else ""
        if self.keyword == "$$utext":
            decoded = html.unescape(raw)
            if self.current["utext_active"]:
                target[key] = f"{target.get(key, '')}{decoded}"
            else:
                target[key] = decoded
                self.current["utext_active"] = True
        else:
            target[key] = raw
            self.current["utext_active"] = False

    def _ensure_sequence(self, seq_number: int, mode: str = "normal") -> None:
        """Ensure sequence entry exists in parsed data."""
        if seq_number not in self.data["sequences"]:
            self.data["sequences"][seq_number] = {
                "label": "",
                "mode": mode,
                "steps": {},
                "cues": {},
            }

    def _new_mprimary(self) -> None:
        if self.keyword in ("$sequence", "$cuelist"):
            mode = "normal"
            seq_number = int(self.args[0])
            if self._is_console("nicobats", "dlight") and seq_number == 0:
                # DLight MainPlayback is number 0, need to be number 1
                seq_number = 1
            chase_meta: dict[str, typing.Any] | None = None
            if self._is_congo() and len(self.args) >= 2:
                try:
                    congo_mode = int(self.args[1])
                except ValueError:
                    congo_mode = 0
                if congo_mode == 1:
                    mode = "chase"
                    chase_meta = {
                        "rate_factor": (
                            float(self.args[2]) if len(self.args) >= 3 else 256.0
                        ),
                        "single_shot": (
                            bool(int(self.args[3])) if len(self.args) >= 4 else False
                        ),
                        "bounce": (
                            bool(int(self.args[4])) if len(self.args) >= 5 else False
                        ),
                        "reverse": (
                            bool(int(self.args[5])) if len(self.args) >= 6 else False
                        ),
                        "bpm": (float(self.args[6]) if len(self.args) >= 7 else 0.0),
                    }
            self._ensure_sequence(seq_number, mode=mode)
            self.data["sequences"][seq_number]["mode"] = mode
            if chase_meta is not None:
                self.data["sequences"][seq_number]["chase_meta"] = chase_meta
            self.current["sequence"] = seq_number
            self.current["step"] = len(self.data["sequences"][seq_number]["steps"])
            self.current["utext_active"] = False
            self.state = State.IN_SEQUENCE
        elif self.keyword == "$specialfunction":
            # Parameters not implemented:
            # ftype = self.args[1]  # 0: inclusive, 1: Inhibit, 2: Exclusive
            # button_mode = self.args[2]  # 0: Momentary, 1: Toggling
            number = int(self.args[0])
            self.data["independents"][number] = {"label": "", "channels": {}}
            self.current["independent"] = number
            self.current["utext_active"] = False
            self.state = State.IN_INDEPENDENT

    def _do_sequence(self) -> None:
        seq_id = self.current["sequence"]
        seq = self.data["sequences"][seq_id]
        if self.keyword in ("text", "$$text", "$$utext"):
            self._apply_label(seq)
        elif self.keyword == "$$exclude" and self.args:
            try:
                if int(self.args[0]) & 1:
                    seq["exclude_record"] = True
            except ValueError:
                pass
        elif self.keyword == "$$htp":
            seq["htp_intensity"] = True
        elif self.keyword == "$$priority" and self.args:
            try:
                eos_prio = int(self.args[0])
            except ValueError:
                eos_prio = 4
            if eos_prio <= 2:
                seq["priority"] = 10
            elif eos_prio <= 5:
                seq["priority"] = 20
            elif eos_prio <= 8:
                seq["priority"] = 30
            else:
                seq["priority"] = 40

    def _do_independent(self) -> None:
        if self.keyword in ("text", "$$text"):
            label = " ".join(self.args)
            self.data["independents"][self.current["independent"]]["label"] = label
        if self.keyword == "chan":
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                level = self._get_level(self.args[index + 1])
                self.data["independents"][self.current["independent"]]["channels"][
                    channel
                ] = level

    def _new_cue(self) -> None:
        if self.keyword == "cue":
            # CUE cue_number [cuelist_number]
            cue_number = float(self.args[0])
            seq_number = (
                int(self.args[1])
                if len(self.args) >= 2
                else int(self.current["sequence"])
            )
        else:
            # $CUE sequence_number cue_number
            seq_number = int(self.args[0])
            cue_number = float(self.args[1])

        self._ensure_sequence(seq_number, mode="normal")
        self.current["sequence"] = seq_number
        steps = self.data["sequences"][seq_number]["steps"]
        step_nb = len(steps) + 1
        self.current["step"] = step_nb
        wait_val = float(self.current["pending_wait"].pop(seq_number, 0.0))

        steps[step_nb] = {
            "cue": cue_number,
            "time_in": self.default_time,
            "time_out": self.default_time,
            "delay_in": 0.0,
            "delay_out": 0.0,
            "wait": wait_val,
            "channel_time": {},
            "parts": {},
            "label": "",
        }
        self.data["sequences"][seq_number]["cues"][cue_number] = {
            "label": "",
            "channels": {},
        }
        self.current["cue"] = cue_number
        self.current["cue_part"] = 1
        self.current["has_explicit_parts"] = False
        self.current["part_saw_channels"] = False
        self.current["part_timing"] = {
            "time_in": None,
            "delay_in": 0.0,
            "time_out": None,
            "delay_out": 0.0,
        }
        self.current["utext_active"] = False
        cue_key = (seq_number, cue_number)
        self._cue_raw_params[cue_key] = {}
        self._cue_raw_refs[cue_key] = {}
        self.state = State.IN_CUE

    def _ensure_cue_part(
        self, step: dict[str, typing.Any], part_num: int
    ) -> dict[str, typing.Any]:
        """Ensure *part_num* exists in ``step['parts']`` and return its dict."""
        parts = step.setdefault("parts", {})
        if part_num not in parts:
            parts[part_num] = {
                "part_number": part_num,
                "label": "",
                "time_in": float(step.get("time_in", self.default_time)),
                "time_out": float(step.get("time_out", self.default_time)),
                "delay_in": float(step.get("delay_in", 0.0)),
                "delay_out": float(step.get("delay_out", 0.0)),
                "channels": {},
            }
        return parts[part_num]

    def _apply_part_channel_time(
        self,
        step: dict[str, typing.Any],
        channel: int,
        level: float | None = None,  # noqa: ARG002
    ) -> None:
        """Assign *channel* to the active Eos Part when explicit Parts are used."""
        cue_part = int(self.current.get("cue_part", 1))
        if not self.current.get("has_explicit_parts") and cue_part <= 1:
            return
        part_dict = self._ensure_cue_part(step, cue_part)
        part_dict["channels"][str(channel)] = []
        self.current["part_saw_channels"] = True

    def _do_cue(self) -> None:
        # Missed keywords: link
        cues = self.data["sequences"][self.current["sequence"]]["cues"]
        steps = self.data["sequences"][self.current["sequence"]]["steps"]
        step = steps[self.current["step"]]
        cue = cues[self.current["cue"]]
        cue_part = int(self.current.get("cue_part", 1))
        if self.keyword == "part" and self.args:
            try:
                pnum = max(1, int(self.args[0]))
            except ValueError:
                return
            self.current["cue_part"] = pnum
            self.current["has_explicit_parts"] = True
            self.current["part_saw_channels"] = False
            self._ensure_cue_part(step, pnum)
            self.current["part_timing"] = {
                "time_in": None,
                "delay_in": 0.0,
                "time_out": None,
                "delay_out": 0.0,
            }
            self.current["utext_active"] = False
        elif self.keyword == "chan":
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                if channel <= MAX_CHANNELS:
                    level = self._get_level(self.args[index + 1])
                    cue["channels"][channel] = level
                    self._apply_part_channel_time(step, channel, level)
        elif self.keyword in ("down", "$$timedown") and self.args:
            time = string_to_time(self.args[0])
            if not time and self.keyword == "down":
                time = self.default_time
            delay = string_to_time(self.args[1]) if len(self.args) > 1 else 0.0
            if self.current.get("has_explicit_parts") or cue_part > 1:
                pdict = self._ensure_cue_part(step, cue_part)
                pdict["time_out"] = time
                pdict["delay_out"] = delay
            if cue_part == 1:
                step["time_out"] = time
                step["delay_out"] = delay
        elif self.keyword in ("up", "$$timeup") and self.args:
            time = string_to_time(self.args[0])
            if not time and self.keyword == "up":
                time = self.default_time
            delay = string_to_time(self.args[1]) if len(self.args) > 1 else 0.0
            if self.current.get("has_explicit_parts") or cue_part > 1:
                pdict = self._ensure_cue_part(step, cue_part)
                pdict["time_in"] = time
                pdict["delay_in"] = delay
            if cue_part == 1:
                step["time_in"] = time
                step["delay_in"] = delay
        elif self.keyword == "$$timeposition" and self.args:
            t_pos = string_to_time(self.args[0])
            d_pos = string_to_time(self.args[1]) if len(self.args) > 1 else 0.0
            if self.current.get("has_explicit_parts") or cue_part > 1:
                pdict = self._ensure_cue_part(step, cue_part)
                pdict["time_position"] = t_pos
                pdict["delay_position"] = d_pos
            if cue_part == 1:
                step["time_position"] = t_pos
                step["delay_position"] = d_pos
        elif self.keyword == "$$timecolor" and self.args:
            t_col = string_to_time(self.args[0])
            d_col = string_to_time(self.args[1]) if len(self.args) > 1 else 0.0
            if self.current.get("has_explicit_parts") or cue_part > 1:
                pdict = self._ensure_cue_part(step, cue_part)
                pdict["time_color"] = t_col
                pdict["delay_color"] = d_col
            if cue_part == 1:
                step["time_color"] = t_col
                step["delay_color"] = d_col
        elif self.keyword == "$$timegraphic" and self.args:
            t_bm = string_to_time(self.args[0])
            d_bm = string_to_time(self.args[1]) if len(self.args) > 1 else 0.0
            if self.current.get("has_explicit_parts") or cue_part > 1:
                pdict = self._ensure_cue_part(step, cue_part)
                pdict["time_beam"] = t_bm
                pdict["delay_beam"] = d_bm
            if cue_part == 1:
                step["time_beam"] = t_bm
                step["delay_beam"] = d_bm
        elif self.keyword in ("text", "$$text", "$$utext", "$$presettext"):
            if self.current.get("has_explicit_parts"):
                pdict = self._ensure_cue_part(step, cue_part)
                if self.keyword == "$$text":
                    self._apply_label(pdict)
                    if cue_part == 1 and not step["label"]:
                        step["label"] = pdict["label"]
                        cue["label"] = pdict["label"]
                elif self.keyword == "text":
                    if cue_part > 1 and not self.current.get("part_saw_channels"):
                        # Part-level Text appearing before Chan inside Part > 1
                        self._apply_label(pdict)
                    else:
                        # Cue-level Text (in Part 1 or trailing after last Part's Chan)
                        self._apply_label(step)
                        cue["label"] = step["label"]
                        if cue_part == 1 and not pdict["label"]:
                            pdict["label"] = step["label"]
                elif cue_part == 1 or not step["label"]:
                    self._apply_label(step)
                    cue["label"] = step["label"]
            elif cue_part == 1 or not step["label"]:
                self._apply_label(step)
                cue["label"] = step["label"]
        elif self.keyword in ("$$wait", "$$dwell", "followon", "follow") and self.args:
            # Eos executes wait/follow at the end of cue N; OLC executes wait at
            # the start of cue N+1, so queue it for the next step in this sequence.
            wait_sec = string_to_time(self.args[0])
            self.current["pending_wait"][self.current["sequence"]] = wait_sec
            if self.keyword in ("followon", "follow") or wait_sec > 0.0:
                step["has_auto_follow"] = True
        elif self.keyword == "$$block":
            cue["is_block"] = True
        elif self.keyword == "$$intblock":
            cue["is_int_block"] = True
        elif self.keyword == "$$assert":
            cue["is_assert"] = True
        elif self.keyword in ("link", "$$link") and self.args:
            try:
                step["link_cue"] = float(self.args[0])
            except ValueError:
                pass
        elif self.keyword == "$$loop" and self.args:
            try:
                step["loop_count"] = max(0, int(float(self.args[0])))
            except ValueError:
                pass
        elif self.keyword == "$$curve" and self.args:
            try:
                step["curve_id"] = max(0, int(float(self.args[0])))
            except ValueError:
                pass
        elif self.keyword == "$$cuenotes" and self.args:
            note_text = html.unescape(self.args[0])
            if cue.get("notes"):
                cue["notes"] = f"{cue['notes']}\n{note_text}"
            else:
                cue["notes"] = note_text
        elif (
            self.keyword == "$$action"
            and len(self.args) >= 3
            and self.args[0] == "execute"
            and self.args[1] == "s"
        ):
            try:
                cue_key = (int(self.current["sequence"]), float(self.current["cue"]))
                self._cue_execute_subs[cue_key] = float(self.args[2])
            except ValueError:
                pass
        elif self.keyword == "$$chanmove":
            cue_key = (int(self.current["sequence"]), float(self.current["cue"]))
            moves = self._cue_chan_moves.setdefault(cue_key, {})
            for index in range(0, len(self.args) - 1, 2):
                try:
                    channel = int(self.args[index])
                    level = self._get_level(self.args[index + 1])
                except ValueError:
                    continue
                if 1 <= channel <= MAX_CHANNELS:
                    moves[channel] = level
                    self._apply_part_channel_time(step, channel, level)
        elif self.keyword in ("$$effectchan", "$$effectdata"):
            cue_key = (int(self.current["sequence"]), float(self.current["cue"]))
            self._record_effect_call(
                self._cue_effects.setdefault(cue_key, self._new_effect_store())
            )
        elif self.keyword == "$$param" and len(self.args) >= 3:
            cue_key = (int(self.current["sequence"]), float(self.current["cue"]))
            self._record_param_line(
                self._cue_raw_params.setdefault(cue_key, {}),
                self._cue_raw_refs.setdefault(cue_key, {}),
            )
            if self.current.get("has_explicit_parts") or cue_part > 1:
                try:
                    ch_param = int(self.args[0])
                except ValueError:
                    ch_param = 0
                if 1 <= ch_param <= MAX_CHANNELS:
                    pdict = self._ensure_cue_part(step, cue_part)
                    ch_key = str(ch_param)
                    # Keep whole-channel ownership ([]) if Chan/$$ChanMove already
                    # claimed the channel in this Part; else record exact params.
                    existing = pdict["channels"].get(ch_key)
                    if existing is None or len(existing) > 0:
                        param_keys: set[str] = set(existing) if existing else set()
                        for idx in range(1, len(self.args) - 1, 2):
                            try:
                                p_id = int(self.args[idx])
                            except ValueError:
                                continue
                            if (
                                p_id == 1
                                or self.param_types.get(p_id, "").lower() == "intens"
                            ):
                                param_keys.add("intensity")
                            else:
                                olc_k = eos_param_id_to_olc_key(p_id, self.param_types)
                                if olc_k:
                                    param_keys.add(olc_k)
                        if param_keys:
                            pdict["channels"][ch_key] = sorted(param_keys)
                            self.current["part_saw_channels"] = True
        elif self.keyword == "$$parttime":
            delay = string_to_time(self.args[0])
            time = string_to_time(self.args[1])
            self.current["channel_time"] = (delay, time)
        elif self.keyword == "$$parttimechan":
            for arg in self.args:
                steps[self.current["step"]]["channel_time"][int(arg)] = {
                    "delay": self.current["channel_time"][0],
                    "time": self.current["channel_time"][1],
                }

    def _new_preset(self) -> None:
        number = float(self.args[0])
        self.data["cues"][number] = {"label": "", "channels": {}}
        self.current["preset"] = number
        self.state = State.IN_PRESET

    def _do_preset(self) -> None:
        if self.keyword in ("text", "$$text"):
            label = " ".join(self.args)
            self.data["cues"][self.current["preset"]]["label"] = label
        elif self.keyword == "chan":
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                level = self._get_level(self.args[index + 1])
                self.data["cues"][self.current["preset"]]["channels"][channel] = level

    def _record_param_line(
        self,
        raw_params_by_ch: dict[int, dict[int, float]],
        raw_refs_by_ch: dict[int, dict[int, tuple[str, float]]],
        by_type_channels: set[int] | None = None,
    ) -> None:
        """Record numeric values and palette references from a $$Param line."""
        try:
            channel = int(self.args[0])
        except (IndexError, ValueError):
            return
        if not 1 <= channel <= MAX_CHANNELS:
            return
        ch_raw = raw_params_by_ch.setdefault(channel, {})
        ch_refs = raw_refs_by_ch.setdefault(channel, {})
        for index in range(1, len(self.args) - 1, 2):
            try:
                p_id = int(self.args[index])
            except ValueError:
                continue
            raw_tok = self.args[index + 1]
            raw_val, pal_ref = parse_eos_param_token(raw_tok)
            if raw_val is not None:
                ch_raw[p_id] = raw_val
                tok_clean = raw_tok.strip().lower()
                if (
                    by_type_channels is not None
                    and len(tok_clean) > 1
                    and tok_clean[0] == "t"
                ):
                    by_type_channels.add(channel)
            elif pal_ref is not None:
                ch_refs[p_id] = pal_ref

    def _new_palette(self) -> None:
        category = _EOS_PALETTE_KEYWORDS.get(self.keyword)
        if category is None or not self.args:
            self.state = State.NO_PRIMARY
            return
        number = float(self.args[0])
        cat_val = category.value
        pal_dict = self.data.setdefault("palettes", {}).setdefault(cat_val, {})
        pal_dict[number] = {
            "category": cat_val,
            "number": number,
            "label": "",
            "channels": {},
        }
        key = (cat_val, number)
        self._palette_raw_params[key] = {}
        self._palette_raw_refs[key] = {}
        self.current["palette"] = key
        self.current["utext_active"] = False
        self.state = State.IN_PALETTE

    def _do_palette(self) -> None:
        pal_key = self.current.get("palette")
        if pal_key is None:
            return
        cat_val, number = pal_key
        pal = self.data.get("palettes", {}).get(cat_val, {}).get(number)
        if pal is None:
            return
        if self.keyword in ("text", "$$text", "$$utext", "$$presettext"):
            self._apply_label(pal)
        elif self.keyword == "chan":
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                if 1 <= channel <= MAX_CHANNELS:
                    pal["channels"][channel] = self._get_level(self.args[index + 1])
        elif self.keyword == "$$param" and len(self.args) >= 3:
            self._record_param_line(
                self._palette_raw_params.setdefault(pal_key, {}),
                self._palette_raw_refs.setdefault(pal_key, {}),
                self._palette_by_type_channels.setdefault(pal_key, set()),
            )

    def _new_eos_preset(self) -> None:
        if not self.args:
            self.state = State.NO_PRIMARY
            return
        number = float(self.args[0])
        presets = self.data.setdefault("palettes", {}).setdefault(
            PaletteCategory.PRESET.value, {}
        )
        presets[number] = {
            "category": PaletteCategory.PRESET.value,
            "number": number,
            "label": "",
            "channels": {},
        }
        key = (PaletteCategory.PRESET.value, number)
        self._palette_raw_params[key] = {}
        self._palette_raw_refs[key] = {}
        self.current["eos_preset"] = number
        self.current["utext_active"] = False
        self.state = State.IN_EOS_PRESET

    def _do_eos_preset(self) -> None:
        presets = self.data.get("palettes", {}).get(PaletteCategory.PRESET.value, {})
        preset = presets.get(self.current["eos_preset"])
        if preset is None:
            return
        if self.keyword in ("text", "$$text", "$$utext", "$$presettext"):
            self._apply_label(preset)
        elif self.keyword == "chan":
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                if 1 <= channel <= MAX_CHANNELS:
                    preset["channels"][channel] = self._get_level(self.args[index + 1])
        elif self.keyword == "$$param" and len(self.args) >= 3:
            key = (PaletteCategory.PRESET.value, float(self.current["eos_preset"]))
            self._record_param_line(
                self._palette_raw_params.setdefault(key, {}),
                self._palette_raw_refs.setdefault(key, {}),
                self._palette_by_type_channels.setdefault(key, set()),
            )

    def _new_group(self) -> None:
        group_number = float(self.args[0])
        self.data["groups"][group_number] = {"label": "", "channels": []}
        self.current["group"] = group_number
        self.current["utext_active"] = False
        self.state = State.IN_GROUP

    def _do_group(self) -> None:
        grp = self.data["groups"][self.current["group"]]
        if self.keyword in ("text", "$$text", "$$utext", "$$presettext"):
            self._apply_label(grp)
        elif self.keyword == "chan":
            legacy_levels = grp.setdefault("legacy_levels", {})
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                if 1 <= channel <= MAX_CHANNELS:
                    if channel not in grp["channels"]:
                        grp["channels"].append(channel)
                    legacy_levels[channel] = self._get_level(self.args[index + 1])
        elif self.keyword == "$$chanlist":
            for arg in self.args:
                channel = int(arg)
                if 1 <= channel <= MAX_CHANNELS and channel not in grp["channels"]:
                    grp["channels"].append(channel)

    def _new_fader(self) -> None:
        page = int(self.args[0])
        number = int(self.args[1])
        fader_type = int(self.args[2])
        raw_contents = float(self.args[3])
        contents: int | float | None = None
        if raw_contents != 0.0:
            contents = int(raw_contents) if raw_contents.is_integer() else raw_contents
        if self._is_console("nicobats", "dlight") and fader_type == FaderType.CHANNELS:
            # DLight uses channels type for groups -> migrate via legacy group path
            fader_type = LEGACY_FADER_TYPE_GROUP
        index = number - 1 + ((page - 1) * 10)
        if fader_type == FaderType.CHANNELS:
            self.data["faders"][index] = {
                "page": page,
                "number": number,
                "type": fader_type,
                "contents": {},
            }
            self.current["fader"] = index
            self.state = State.IN_FADER
        elif fader_type == FaderType.EFFECT:
            self.data["faders"][index] = {
                "page": page,
                "number": number,
                "type": fader_type,
                "contents": contents,
            }
            self.current["fader"] = index
            self.state = State.IN_FADER
        else:
            self.data["faders"][index] = {
                "page": page,
                "number": number,
                "type": fader_type,
                "contents": contents,
            }
            self.current["fader"] = index
            self.state = State.IN_FADER

    def _do_fader(self) -> None:
        fader = self.data["faders"].get(self.current.get("fader"))
        if not isinstance(fader, dict):
            return
        if self.keyword == "chan" and isinstance(fader.get("contents"), dict):
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                level = self._get_level(self.args[index + 1])
                fader["contents"][channel] = level
        elif self.keyword == "$$chanlist":
            eff_chs = fader.setdefault("effect_channels", [])
            for arg in self.args:
                try:
                    ch = int(arg)
                except ValueError:
                    continue
                if 1 <= ch <= MAX_CHANNELS and ch not in eff_chs:
                    eff_chs.append(ch)
        elif self.keyword == "$$effectmode" and self.args:
            mode = self.args[0].strip().lower()
            if mode in ("size", "rate", "both"):
                fader["control_mode"] = mode
        elif self.keyword == "$$exclude" and self.args:
            try:
                mask = int(self.args[0])
                if mask & 1:
                    fader["exclude_record"] = True
                if mask & 8:
                    fader["exempt_grand_master"] = True
            except ValueError:
                pass
        elif self.keyword == "$$exclusive":
            fader["exclude_record"] = True
            fader["swop_protect"] = True
        elif self.keyword == "$$solomode":
            fader["solo_mode"] = True
        elif self.keyword == "$$swopprotect":
            fader["swop_protect"] = True
        elif self.keyword == "$$inhibitive":
            fader["inhibitive"] = True
        elif self.keyword == "$$locked":
            fader["locked"] = True
        elif self.keyword == "$$intensitymaster":
            fader["intensity_master"] = True
        elif self.keyword == "$$fixed":
            fader["fixed"] = True

    def _get_level(self, level: str) -> float:
        if level.startswith("h"):
            hex_part = level[1:]
            denom = 65535.0 if len(hex_part) > 2 else 255.0
            return int(hex_part, 16) / denom
        return float(level) / 100.0

    def _new_personality(self) -> None:
        pers_id = int(self.args[0])
        self.personalities[pers_id] = {
            "manufacturer": "",
            "model": f"Personality {pers_id}",
            "dcid": "",
            "footprint": 1,
            "virtual_int": False,
            "notes": "",
            "channels": [],
        }
        self.current["personality"] = pers_id
        self.state = State.IN_PERSONALITY

    def _do_personality(self) -> None:
        pers = self.personalities.get(self.current["personality"])
        if pers is None:
            return
        if self.keyword == "$$manuf" and self.args:
            pers["manufacturer"] = self.args[0].strip()
        elif self.keyword == "$$model" and self.args:
            pers["model"] = self.args[0].strip()
        elif self.keyword == "$$dcid" and self.args:
            pers["dcid"] = self.args[0].strip()
        elif self.keyword == "$$footprint" and self.args:
            pers["footprint"] = int(self.args[0])
        elif self.keyword == "$$virtualint":
            pers["virtual_int"] = True
        elif self.keyword == "$$notes" and self.args:
            pers["notes"] = f"{pers.get('notes', '')}{html.unescape(self.args[0])}"
        elif self.keyword == "$$perschan" and len(self.args) >= 5:
            pers["channels"].append(
                {
                    "param_id": int(self.args[0]),
                    "bytes": int(self.args[1]),
                    "offset_coarse": int(self.args[2]),
                    "offset_fine": int(self.args[3]),
                    "default": int(self.args[4]),
                    "snap": len(self.args) > 5 and self.args[5] == "s",
                    "phys_min": 0.0,
                    "phys_max": 1.0,
                    "slots": 0,
                    "slot_list": [],
                }
            )
        elif self.keyword == "$$persslot" and self.args and pers["channels"]:
            ch_def = pers["channels"][-1]
            if match := _PERSSLOT_RE.match(self.args[0].strip()):
                d_min = int(match.group(1))
                d_max = int(match.group(2))
                d_snap = int(match.group(3))
                p_min = float(match.group(4))
                p_max = float(match.group(5))
                label = html.unescape((match.group(6) or "").strip())
                ch_def["slot_list"].append(
                    {
                        "dmx_min": d_min,
                        "dmx_max": d_max,
                        "dmx_snap": d_snap,
                        "phys_min": p_min,
                        "phys_max": p_max,
                        "label": label,
                    }
                )
                if ch_def["slots"] == 0:
                    ch_def["phys_min"] = p_min
                    ch_def["phys_max"] = p_max
                else:
                    ch_def["phys_min"] = min(ch_def["phys_min"], p_min)
                    ch_def["phys_max"] = max(ch_def["phys_max"], p_max)
                ch_def["slots"] += 1
        elif (
            self.keyword == "$$perssltext"
            and self.args
            and pers["channels"]
            and pers["channels"][-1]["slot_list"]
        ):
            pers["channels"][-1]["slot_list"][-1]["label"] = html.unescape(
                self.args[0].strip()
            )
        elif (
            self.keyword == "$$perssldcid"
            and self.args
            and pers["channels"]
            and pers["channels"][-1]["slot_list"]
        ):
            pers["channels"][-1]["slot_list"][-1]["gobo_id"] = self.args[0].strip()

    def _resolve_gdtf_match(self, pers_id: int) -> GdtfMatchResult | None:
        """Compute and cache local GDTF match result for *pers_id*."""
        if pers_id in self._gdtf_matches:
            return self._gdtf_matches[pers_id]
        pers = self.personalities.get(pers_id)
        if pers is None or is_dimmer_personality(pers, self.param_types):
            return None
        lib = getattr(self.lightshow, "fixture_library", None)
        res = match_eos_personality(pers_id, pers, self.param_types, lib)
        if res is not None:
            self._gdtf_matches[pers_id] = res
            self.data.setdefault("gdtf_matches", {})[pers_id] = res.to_summary_dict()
        return res

    def rematch_gdtf_personalities(
        self,
        fixture_library: typing.Any | None = None,  # noqa: ANN401
    ) -> dict[int, dict[str, typing.Any]]:
        """Re-run local GDTF matching after new GDTFs were imported into library."""
        lib = (
            fixture_library
            if fixture_library is not None
            else getattr(self.lightshow, "fixture_library", None)
        )
        gdtf_matches = self.data.setdefault("gdtf_matches", {})
        devices = self.data.get("devices") or {}

        for pers_id, pers in self.personalities.items():
            if is_dimmer_personality(pers, self.param_types):
                continue
            res = match_eos_personality(pers_id, pers, self.param_types, lib)
            if res is None:
                continue
            self._gdtf_matches[pers_id] = res
            gdtf_matches[pers_id] = res.to_summary_dict()

            if (
                res.status in (MatchStatus.COMPATIBLE, MatchStatus.WARNING)
                and res.gdtf_definition is not None
                and res.gdtf_mode is not None
            ):
                g_def = res.gdtf_definition
                g_mode = res.gdtf_mode
                fdef_dict = g_def.to_dict()
                key = (fdef_dict["manufacturer"].lower(), fdef_dict["model"].lower())
                if key not in self._registered_fdefs:
                    self._registered_fdefs[key] = fdef_dict
                    self.data.setdefault("fixture_definitions", []).append(fdef_dict)
                self._active_gdtf_offset_maps[pers_id] = res.offset_channel_map
                self._pers_fdef_info[pers_id] = (
                    self._registered_fdefs[key],
                    str(g_mode.name),
                )

                # Update parsed device dicts referencing this personality
                for ch, ch_pers_id in self.channel_personality.items():
                    if ch_pers_id != pers_id:
                        continue
                    dev_dict = devices.get(ch)
                    if not isinstance(dev_dict, dict):
                        continue
                    dev_dict["manufacturer"] = g_def.manufacturer
                    dev_dict["model"] = g_def.model
                    dev_dict["mode_name"] = g_mode.name
                    if g_def.gdtf_id:
                        dev_dict["gdtf_id"] = g_def.gdtf_id
                    if g_def.color_profile is not None:
                        dev_dict["color_profile"] = g_def.color_profile.to_dict()
                    for ch_dict in dev_dict.get("channels") or []:
                        if not isinstance(ch_dict, dict):
                            continue
                        off = int(ch_dict.get("offset", 0) or 0)
                        g_ch = res.offset_channel_map.get(off)
                        if g_ch is not None and g_ch.ranges:
                            ch_dict["ranges"] = [r.to_dict() for r in g_ch.ranges]
        return gdtf_matches

    def _register_personality_definition(
        self, pers_id: int
    ) -> tuple[dict[str, typing.Any], str] | None:
        """Build and register a FixtureDefinition dict for non-dimmer *pers_id*."""
        if pers_id in self._pers_fdef_info:
            return self._pers_fdef_info[pers_id]
        pers = self.personalities.get(pers_id)
        if pers is None or is_dimmer_personality(pers, self.param_types):
            return None

        match = self._resolve_gdtf_match(pers_id)
        actions = getattr(self._imported, "actions", {})
        use_gdtf = bool(actions.get("use_gdtf_matches", True))
        overrides = actions.get("gdtf_overrides", {})
        override = overrides.get(pers_id, overrides.get(str(pers_id), "auto"))
        if (
            use_gdtf
            and override != "eos"
            and match is not None
            and match.status in (MatchStatus.COMPATIBLE, MatchStatus.WARNING)
            and match.gdtf_definition is not None
            and match.gdtf_mode is not None
        ):
            fdef_dict = match.gdtf_definition.to_dict()
            key = (fdef_dict["manufacturer"].lower(), fdef_dict["model"].lower())
            if key not in self._registered_fdefs:
                self._registered_fdefs[key] = fdef_dict
                self.data.setdefault("fixture_definitions", []).append(fdef_dict)
            existing = self._registered_fdefs[key]
            result = (existing, str(match.gdtf_mode.name))
            self._active_gdtf_offset_maps[pers_id] = match.offset_channel_map
            self._pers_fdef_info[pers_id] = result
            return result

        fdef_dict = build_fixture_definition(pers_id, pers, self.param_types)
        if fdef_dict is None:
            return None

        key = (fdef_dict["manufacturer"].lower(), fdef_dict["model"].lower())
        if key not in self._registered_fdefs:
            self._registered_fdefs[key] = fdef_dict
            self.data.setdefault("fixture_definitions", []).append(fdef_dict)
            result = (fdef_dict, str(fdef_dict["dmx_modes"][0]["name"]))
        else:
            existing = self._registered_fdefs[key]
            new_mode = fdef_dict["dmx_modes"][0]
            existing_names = {m["name"] for m in existing["dmx_modes"]}
            if new_mode["name"] in existing_names:
                new_mode["name"] = f"{new_mode['name']} ({pers_id})"
            existing["dmx_modes"].append(new_mode)
            if "color_profile" not in existing and "color_profile" in fdef_dict:
                existing["color_profile"] = fdef_dict["color_profile"]
            result = (existing, str(new_mode["name"]))

        self._pers_fdef_info[pers_id] = result
        return result

    def _finalize_personalities(self) -> None:
        """Register all non-dimmer $Personality definitions, even unpatched."""
        for pers_id in self.personalities:
            self._register_personality_definition(pers_id)

    def _new_patch(self) -> None:
        if len(self.args) < 3:
            self.state = State.NO_PRIMARY
            return
        channel = int(self.args[0])
        pers_id = int(self.args[1])
        dmx_addr = int(self.args[2])
        # args[3] in Eos $Patch is address_mode (1=port/offset, 0=edmx), not curve_id.
        curve_id = 0

        if channel < 1 or channel > MAX_CHANNELS or dmx_addr < 0:
            self.state = State.NO_PRIMARY
            return

        self.channel_personality[channel] = pers_id
        self.current["patch_channel"] = channel
        self.current["patch_output"] = None
        self.current["utext_active"] = False
        pers = self.personalities.get(pers_id)

        if dmx_addr == 0:
            if pers is None or is_dimmer_personality(pers, self.param_types):
                if channel not in self.data.get(
                    "devices", {}
                ) and channel not in self.data.get("patch", {}):
                    self.data.setdefault("devices", {})[channel] = {
                        "fixture_id": channel,
                        "label": f"Dimmer {channel}",
                        "manufacturer": "Generic",
                        "model": "Dimmer",
                        "fixture_type": "dimmer",
                        "channels": [],
                    }
            elif channel not in self.data.get("devices", {}):
                registered = self._register_personality_definition(pers_id)
                if registered is not None:
                    fdef_dict, mode_name = registered
                    device_dict = build_device_from_definition(
                        channel, 0, curve_id, fdef_dict, mode_name=mode_name
                    )
                    if device_dict is not None:
                        self.data.setdefault("devices", {})[channel] = device_dict
        elif pers is None or is_dimmer_personality(pers, self.param_types):
            existing_shell = self.data.get("devices", {}).get(channel)
            if isinstance(existing_shell, dict) and not any(
                int(c.get("universe", 0)) > 0 and int(c.get("address", 0)) > 0
                for c in existing_shell.get("channels", [])
            ):
                self.data["devices"].pop(channel, None)
            univ_index = (dmx_addr - 1) // 512
            if univ_index < NB_UNIVERSES:
                univ = UNIVERSES[univ_index]
                address = dmx_addr - (512 * univ_index)
                existing = self.data["patch"].get(channel, [])
                if not any(
                    out["output"] == address and out["universe"] == univ
                    for out in existing
                ):
                    self._add_patch(channel, dmx_addr, 1.0)
                self.current["patch_output"] = (address, univ)
        else:
            registered = self._register_personality_definition(pers_id)
            if registered is not None:
                fdef_dict, mode_name = registered
                device_dict = build_device_from_definition(
                    channel, dmx_addr, curve_id, fdef_dict, mode_name=mode_name
                )
                if device_dict is not None:
                    existing_dev = self.data.get("devices", {}).get(channel)
                    if isinstance(existing_dev, dict):
                        existing_chs = existing_dev.setdefault("channels", [])
                        seen_addrs = {
                            (int(c.get("universe", 0)), int(c.get("address", 0)))
                            for c in existing_chs
                        }
                        for new_ch in device_dict.get("channels", []):
                            addr_key = (
                                int(new_ch.get("universe", 0)),
                                int(new_ch.get("address", 0)),
                            )
                            if addr_key not in seen_addrs:
                                existing_chs.append(new_ch)
                                seen_addrs.add(addr_key)
                    else:
                        self.data.setdefault("devices", {})[channel] = device_dict

        self.state = State.IN_PATCH

    def _do_patch_device(self) -> None:
        ch = self.current.get("patch_channel", 0)
        dev = self.data.get("devices", {}).get(ch)
        if dev is not None and self.keyword == "$$pers" and self.args:
            pers_id = self.channel_personality.get(ch)
            if pers_id is None or pers_id not in self.personalities:
                model = self.args[0].strip()
                dev["model"] = model
                dev["label"] = f"{model} {ch}"
        elif self.keyword == "$$curve" and self.args:
            try:
                curve_num = int(float(self.args[0]))
                param_num = int(float(self.args[1])) if len(self.args) >= 2 else 1
            except ValueError:
                return
            if param_num != 1:
                return
            if dev is not None:
                dev["curve_id"] = curve_num
            elif ch in self.data["patch"]:
                target_out = self.current.get("patch_output")
                for out in reversed(self.data["patch"][ch]):
                    if (
                        target_out is None
                        or (out["output"], out["universe"]) == target_out
                    ):
                        out["curve"] = curve_num
                        break
        elif self.keyword in ("text", "$$text", "$$utext"):
            if dev is not None:
                self._apply_label(dev, key="label")
            elif ch in self.data["patch"]:
                target_out = self.current.get("patch_output")
                for out in reversed(self.data["patch"][ch]):
                    if (
                        target_out is None
                        or (out["output"], out["universe"]) == target_out
                    ):
                        self._apply_label(out, key="label")
                        break
        elif (
            self.keyword == "$$notes" or self.keyword in _PATCH_TEXT_NOTE_KEYWORDS
        ) and self.args:
            note_text = html.unescape(self.args[0]).strip()
            target = self._get_patch_meta_target(ch, dev)
            if target is not None and note_text:
                if (
                    self.keyword in _PATCH_TEXT_NOTE_KEYWORDS
                    and note_text == target.get("label")
                ):
                    return
                existing_notes = str(target.get("notes", "") or "")
                if not existing_notes:
                    target["notes"] = note_text
                elif note_text not in existing_notes.splitlines():
                    target["notes"] = f"{existing_notes}\n{note_text}"
        elif self.keyword == "$$options" and dev is not None and self.args:
            self._apply_patch_options(dev, "".join(self.args).lower())
        elif self.keyword == "$$proportion" and self.args:
            try:
                prop_val = max(0.0, min(200.0, float(self.args[0])))
            except ValueError:
                return
            _prev_prop, prev_pre = self._patch_shaping.get(ch, (100.0, 0.0))
            self._patch_shaping[ch] = (prop_val, prev_pre)
        elif self.keyword == "$$preheat" and self.args:
            try:
                pre_val = max(0.0, min(100.0, float(self.args[0])))
            except ValueError:
                return
            prev_prop, _prev_pre = self._patch_shaping.get(ch, (100.0, 0.0))
            self._patch_shaping[ch] = (prev_prop, pre_val)
        elif self.keyword == "$$position" and len(self.args) >= 3:
            target = self._get_patch_meta_target(ch, dev)
            if target is not None:
                try:
                    pos = (
                        float(self.args[0]),
                        float(self.args[1]),
                        float(self.args[2]),
                    )
                except ValueError:
                    return
                target["position"] = [pos[0], pos[1], pos[2]]
                target["placed"] = True
                if "orientation" in target:
                    o = target["orientation"]
                    target["focus_point"] = list(
                        compute_focus_point_from_orientation(
                            pos, (float(o[0]), float(o[1]), float(o[2]))
                        )
                    )
        elif self.keyword == "$$orientation" and len(self.args) >= 3:
            target = self._get_patch_meta_target(ch, dev)
            if target is not None:
                try:
                    rx, ry, rz = (
                        float(self.args[0]),
                        float(self.args[1]),
                        float(self.args[2]),
                    )
                except ValueError:
                    return
                orient = eos_euler_to_olc(rx, ry, rz)
                target["orientation"] = [orient[0], orient[1], orient[2]]
                p = target.get("position", (0.0, 0.0, 4.0))
                target["focus_point"] = list(
                    compute_focus_point_from_orientation(
                        (float(p[0]), float(p[1]), float(p[2])), orient
                    )
                )
        elif (
            self.keyword == "$$data"
            and len(self.args) >= 2
            and self.args[0].lower() == "beamangle"
        ):
            target = self._get_patch_meta_target(ch, dev)
            if target is not None:
                try:
                    target["beam_angle"] = max(1.0, min(180.0, float(self.args[1])))
                except ValueError:
                    return
        elif self.keyword == "$$textgel" and self.args:
            target = self._get_patch_meta_target(ch, dev)
            if target is not None:
                gel_code = " ".join(self.args).strip()
                swatch = lookup_gel(gel_code)
                target["gel"] = swatch.code if swatch is not None else gel_code.upper()
                if hex_col := resolve_gel_hex(gel_code):
                    target["gel_color"] = hex_col

    def _get_patch_meta_target(
        self, ch: int, dev: dict[str, typing.Any] | None
    ) -> dict[str, typing.Any] | None:
        if dev is not None:
            return dev
        if ch in self.data.get("patch", {}):
            return self.data.setdefault("patch_meta", {}).setdefault(ch, {})
        return None

    @staticmethod
    @staticmethod
    def _apply_patch_options(dev: dict[str, typing.Any], flags: str) -> None:
        """Apply Eos $$Options flags (P=flip pan, T=flip tilt, S=swap pan/tilt)."""
        apply_eos_patch_options(dev, flags)

    def _finalize_patch_shaping(self) -> None:
        """Convert Eos $$Proportion and $$Preheat patch rules into OLC curves."""
        if not self._patch_shaping:
            return
        cache: dict[tuple[int, int, int], int] = {}
        curves_dict = self.data.setdefault("curves", {})
        for ch_id, (prop_pct, pre_pct) in self._patch_shaping.items():
            if abs(prop_pct - 100.0) < 1e-3 and pre_pct < 1e-3:
                continue
            if ch_id in self.data["devices"]:
                dev_d = self.data["devices"][ch_id]
                base_cid = int(dev_d.get("curve_id", 0))
                dev_d["curve_id"] = ensure_proportion_preheat_curve(
                    curves_dict,
                    base_curve_id=base_cid,
                    proportion_pct=prop_pct,
                    preheat_pct=pre_pct,
                    cache=cache,
                )
            elif ch_id in self.data["patch"]:
                for out_d in self.data["patch"][ch_id]:
                    base_cid = int(out_d.get("curve", 0))
                    out_d["curve"] = ensure_proportion_preheat_curve(
                        curves_dict,
                        base_curve_id=base_cid,
                        proportion_pct=prop_pct,
                        preheat_pct=pre_pct,
                        cache=cache,
                    )

    def _new_curve(self) -> None:
        if not self.args:
            self.state = State.NO_PRIMARY
            return
        label = ""
        try:
            curve_id = int(self.args[0])
        except ValueError:
            # AVAB/ETC Congo & Cobalt identify $CURVE blocks by text name
            # (e.g. "$CURVE On/Off", "$CURVE Linear Square Law").
            curve_id = 100
            while curve_id in self.data["curves"]:
                curve_id += 1
            raw = getattr(self, "raw_line", "")
            parts = raw.strip().split(None, 1)
            label = parts[1].strip() if len(parts) > 1 else " ".join(self.args)
        self.data["curves"][curve_id] = {
            "type": "SegmentsCurve",
            "label": label,
            "points": [],
            "normalized": False,
        }
        self.current["curve"] = curve_id
        self.current["utext_active"] = False
        self.state = State.IN_CURVE

    def _do_curve(self) -> None:
        curve = self.data["curves"].get(self.current["curve"])
        if curve is None:
            return
        if self.keyword in ("text", "$$text", "$$utext"):
            self._apply_label(curve)
        elif self.keyword == "$$interpolated":
            curve["type"] = "InterpolateCurve"
        elif self.keyword == "$$stepped":
            curve["type"] = "SteppedCurve"
        elif self.keyword == "$$curvedata":
            for index in range(0, len(self.args) - 1, 2):
                x = max(0, min(255, int(self.args[index])))
                y = max(0, min(255, int(self.args[index + 1])))
                curve["points"].append([x, y])
        elif self.keyword == "$$curvepoint":
            is_congo_pt = self._is_congo() or (
                len(self.args) >= 3 and self.args[2] in ("on", "off")
            )
            if is_congo_pt and len(self.args) >= 2:
                try:
                    x = max(0, min(255, round(float(self.args[0]))))
                    y = max(0, min(255, round(float(self.args[1]))))
                except ValueError:
                    return
                curve["points"].append([x, y])
                if len(self.args) >= 3 and self.args[2] == "off":
                    curve["type"] = "SteppedCurve"
            elif not curve["points"]:
                for index in range(0, len(self.args) - 1, 2):
                    x = max(0, min(255, round(float(self.args[index]) * 2.55)))
                    y = max(0, min(255, round(float(self.args[index + 1]) * 2.55)))
                    curve["points"].append([x, y])

    def _new_sub(self) -> None:
        if not self.args:
            self.state = State.NO_PRIMARY
            return
        sub_id = int(self.args[0])
        self.subs[sub_id] = {
            "label": "",
            "channels": {},
            "exempt_gm": False,
            "intensity_master": False,
            "exclude_record": False,
            "swop_protect": False,
            "solo_mode": False,
            "inhibitive": False,
            "locked": False,
            "controls": [],
        }
        self._sub_raw_params[sub_id] = {}
        self._sub_raw_refs[sub_id] = {}
        self.current["sub"] = sub_id
        self.current["utext_active"] = False
        self.state = State.IN_SUB

    def _do_sub(self) -> None:
        sub_id = int(self.current["sub"])
        sub = self.subs.get(sub_id)
        if sub is None:
            return
        if self.keyword in ("text", "$$text", "$$utext"):
            self._apply_label(sub)
        elif self.keyword == "$$exclude" and self.args:
            try:
                mask = int(self.args[0])
                if mask & 1:
                    sub["exclude_record"] = True
                if mask & 8:
                    sub["exempt_gm"] = True
            except ValueError:
                pass
        elif self.keyword == "$$exclusive":
            sub["exclude_record"] = True
            sub["swop_protect"] = True
        elif self.keyword == "$$solomode":
            sub["solo_mode"] = True
        elif self.keyword == "$$locked":
            sub["locked"] = True
        elif self.keyword == "$$intensitymaster" or (
            self.keyword == "$$master" and self.args and self.args[0] == "8"
        ):
            sub["intensity_master"] = True
        elif self.keyword == "$$master" and self.args and self.args[0] == "2":
            sub["inhibitive"] = True
        elif self.keyword == "$$control" and len(self.args) >= 4:
            try:
                sub.setdefault("controls", []).append(
                    {
                        "num": int(self.args[0]),
                        "mode": int(self.args[1]),
                        "min_pct": float(self.args[2]),
                        "max_pct": float(self.args[3]),
                    }
                )
            except ValueError:
                pass
        elif self.keyword == "chan":
            for index in range(0, len(self.args), 2):
                channel = int(self.args[index])
                if channel <= MAX_CHANNELS:
                    sub["channels"][channel] = self._get_level(self.args[index + 1])
        elif self.keyword in ("$$effectchan", "$$effectdata"):
            self._record_effect_call(
                self._sub_effects.setdefault(sub_id, self._new_effect_store())
            )
        elif self.keyword == "$$param" and len(self.args) >= 3:
            self._record_param_line(
                self._sub_raw_params.setdefault(sub_id, {}),
                self._sub_raw_refs.setdefault(sub_id, {}),
            )
            channel = int(self.args[0])
            if channel <= MAX_CHANNELS and channel not in sub["channels"]:
                for index in range(1, len(self.args) - 1, 2):
                    try:
                        p_id = int(self.args[index])
                    except ValueError:
                        continue
                    raw_val, _ref = parse_eos_param_token(self.args[index + 1])
                    if p_id == 1 and raw_val is not None:
                        max_raw = 65535.0 if raw_val > 255.0 else 255.0
                        sub["channels"][channel] = max(0.0, min(1.0, raw_val / max_raw))

    def _new_effect(self) -> None:
        if not self.args:
            self.state = State.NO_PRIMARY
            return
        try:
            number = float(self.args[0])
        except ValueError:
            self.state = State.NO_PRIMARY
            return
        self._raw_effects[number] = new_eos_effect(number)
        self.current["effect"] = number
        self.current["utext_active"] = False
        self.state = State.IN_EFFECT

    def _do_effect(self) -> None:
        raw = self._raw_effects.get(self.current.get("effect", -1.0))
        if raw is None:
            return
        if self.keyword in ("text", "$$text", "$$utext"):
            self._apply_label(raw)
        else:
            record_eos_effect_line(raw, self.keyword, self.args)

    def _finalize_effects(self) -> None:
        """Convert accumulated Eos $Effect blocks into OLC effect dictionaries."""
        if not self._raw_effects:
            return
        effects = self.data.setdefault("effects", [])
        palettes = self.data.get("palettes")
        for number in sorted(self._raw_effects):
            effects.append(
                convert_eos_effect(
                    self._raw_effects[number], self.param_types, palettes=palettes
                )
            )

    def _finalize_unmounted_subs(self) -> None:
        """Promote non-empty unmounted Eos Subs into Presets (Option A)."""
        presets: dict[float, typing.Any] | None = None
        for sub_id in sorted(self.subs):
            if sub_id in self._sub_preset_numbers:
                continue
            sub_fx = self._sub_effects.get(sub_id)
            has_fx = bool(
                sub_fx
                and any(e > 0.0 and c for e, c in sub_fx.get("chans", {}).items())
            )
            sub = self.subs[sub_id]
            has_static = bool(
                sub["channels"]
                or self._sub_raw_params.get(sub_id)
                or self._sub_raw_refs.get(sub_id)
            )
            if has_fx or not has_static:
                continue
            if presets is None:
                presets = self.data.setdefault("palettes", {}).setdefault(
                    PaletteCategory.PRESET.value, {}
                )
            preset_num = float(sub_id)
            while preset_num in presets:
                preset_num += 1.0
            self._sub_preset_numbers[sub_id] = preset_num
            presets[preset_num] = {
                "category": PaletteCategory.PRESET.value,
                "number": preset_num,
                "label": sub["label"] or f"Sub {sub_id}",
                "channels": dict(sub["channels"]),
            }

    @staticmethod
    def _new_effect_store() -> dict[str, typing.Any]:
        return {"chans": {}, "data": {}, "stop_states": {}}

    def _record_effect_call(self, store: dict[str, typing.Any]) -> None:
        """Record one $$EffectChan / $$EffectData line into *store*."""
        try:
            if self.keyword == "$$effectchan" and len(self.args) >= 2:
                eff = round(float(self.args[0]), 3)
                channel = int(self.args[1])
                state: int | None = None
                if len(self.args) >= 3:
                    try:
                        state = int(float(self.args[2]))
                    except ValueError:
                        state = None
                store["chans"].setdefault(eff, [])
                if channel not in store["chans"][eff]:
                    store["chans"][eff].append(channel)
                if eff == 0.0:
                    store.setdefault("stop_states", {})[channel] = state
                elif state is not None:
                    self._effect_masks[eff] = self._effect_masks.get(eff, 0) | state
            elif self.keyword == "$$effectdata" and len(self.args) >= 3:
                eff = round(float(self.args[0]), 3)
                parsed = parse_effect_data_value(self.args[1], self.args[2])
                if parsed is not None:
                    store["data"].setdefault(eff, {})[parsed[0]] = parsed[1]
        except ValueError:
            return

    def _build_effect_refs(
        self,
        store: dict[str, typing.Any],
        running: dict[float, list[int]],
        scales: dict[float, dict[str, typing.Any]] | None = None,
    ) -> dict[int, list[dict[str, typing.Any]]]:
        """Build Cue.effect_refs-style mapping from a recorded effect store.

        ``$$EffectChan 0 <ch> <mask>`` stops only effects whose category mask is
        covered by ``<mask>`` (mask 1 stops intensity effects but leaves running
        beam/focus/color effects such as a zoom effect untouched).
        """
        tracked: dict[float, dict[str, typing.Any]] = (
            scales if scales is not None else {}
        )
        refs: dict[int, list[dict[str, typing.Any]]] = {}
        data = store["data"]
        stop_states: dict[int, int | None] = store.get("stop_states", {})
        stopped: list[int] = []

        def _spec(eff: float, ch: int) -> dict[str, typing.Any]:
            chans = running[eff]
            ov = tracked.get(eff, {})
            entry: dict[str, typing.Any] = {
                "effect": eff,
                "order_index": chans.index(ch),
                "channels": list(chans),
                "rate_scale": float(ov.get("rate_scale", 1.0)),
                "size_scale": float(ov.get("size_scale", 1.0)),
                "mask": self._effect_masks.get(eff, 1),
            }
            for opt_key in (
                "axis_deg",
                "groups_override",
                "blocks_override",
                "wings_override",
                "phase_offset_deg",
                "delay",
                "direction_override",
            ):
                if opt_key in ov and ov[opt_key] is not None:
                    entry[opt_key] = ov[opt_key]
            return entry

        for ch in store["chans"].get(0.0, []):
            s_mask = stop_states.get(ch)
            for e_id, run_chs in running.items():
                if ch not in run_chs:
                    continue
                e_mask = self._effect_masks.get(e_id, 1)
                if s_mask is None or (e_mask & s_mask) == e_mask:
                    run_chs.remove(ch)
            stopped.append(ch)
            if s_mask is not None:
                add_effect_ref(refs, ch, {"stop": True, "stop_mask": s_mask})
            else:
                add_effect_ref(refs, ch, {"stop": True})

        for eff, chans in store["chans"].items():
            if eff == 0.0:
                continue
            overrides = data.get(eff, {})
            ov_dict: dict[str, typing.Any] = {
                "rate_scale": float(overrides.get("rate_scale", 1.0)),
                "size_scale": float(overrides.get("size_scale", 1.0)),
            }
            for opt_key in (
                "axis_deg",
                "groups_override",
                "blocks_override",
                "wings_override",
                "phase_offset_deg",
                "delay",
                "direction_override",
            ):
                if opt_key in overrides:
                    ov_dict[opt_key] = overrides[opt_key]
            tracked[eff] = ov_dict
            running[eff] = list(chans)
            for ch in chans:
                add_effect_ref(refs, ch, _spec(eff, ch))

        # Data-only updates on an already running (tracked) effect
        for eff, overrides in data.items():
            if eff in store["chans"] or eff == 0.0:
                continue
            chans = running.get(eff)
            if not chans:
                continue
            merged = dict(tracked.get(eff, {"rate_scale": 1.0, "size_scale": 1.0}))
            merged.update(overrides)
            tracked[eff] = merged
            for ch in chans:
                existing_ids = {
                    e.get("effect") for e in refs.get(ch, []) if not e.get("stop")
                }
                if eff not in existing_ids:
                    add_effect_ref(refs, ch, _spec(eff, ch))

        # Partially stopped channels keep their remaining (non-stopped) effects
        for ch in stopped:
            remaining = [e for e, run_chs in running.items() if ch in run_chs]
            if not remaining:
                refs[ch] = [{"stop": True}]
            else:
                for e_id in remaining:
                    existing_ids = {
                        e.get("effect") for e in refs.get(ch, []) if not e.get("stop")
                    }
                    if e_id not in existing_ids:
                        add_effect_ref(refs, ch, _spec(e_id, ch))
        return refs

    def _resolve_effect_refs(self) -> None:
        """Attach recorded effect calls to each Cue of each sequence, in step order."""
        for seq_num, seq in self.data.get("sequences", {}).items():
            running: dict[float, list[int]] = {}
            tracked_scales: dict[float, dict[str, typing.Any]] = {}
            steps = seq.get("steps", {})
            for step_nb in sorted(steps):
                cue_num = steps[step_nb].get("cue")
                store = self._cue_effects.get((int(seq_num), float(cue_num)))
                if store is None:
                    continue
                refs = self._build_effect_refs(store, running, tracked_scales)
                if refs:
                    seq["cues"][cue_num]["effect_refs"] = refs

    def _finalize_eos_tracking(self) -> None:
        """Apply Eos $$ChanMove transitions and enable tracking on Eos CueLists."""
        if self._eos_automark is not None:
            for seq in self.data.get("sequences", {}).values():
                seq["mib_enabled"] = self._eos_automark
        if not self._is_eos():
            return
        devices = self.data.get("devices", {})
        for seq_num, seq in self.data.get("sequences", {}).items():
            steps = seq.get("steps", {})
            cues = seq.get("cues", {})
            seq_int = int(seq_num)
            seq_has_moves = any(
                bool(
                    self._cue_chan_moves.get(
                        (seq_int, float(step_data.get("cue", 0.0)))
                    )
                )
                for step_data in steps.values()
            )
            seq_has_effects = any(
                bool(cues.get(step_data.get("cue"), {}).get("effect_refs"))
                for step_data in steps.values()
            )
            if seq_has_moves or seq_has_effects:
                seq["tracking_mode"] = True
            seq["mib_enabled"] = bool(self._eos_automark)
            if not seq_has_moves:
                continue

            tracked_dev_chans: set[int] = set(devices.keys())
            for step_nb in sorted(steps):
                cue_num = steps[step_nb].get("cue")
                cue = cues.get(cue_num)
                if not isinstance(cue, dict):
                    continue
                for ch, dvals in cue.get("device_values", {}).items():
                    if isinstance(dvals, dict) and "intensity" in dvals:
                        tracked_dev_chans.add(int(ch))
                moves = self._cue_chan_moves.get((seq_int, float(cue_num)), {})
                if cue.get("is_block") or cue.get("is_int_block"):
                    channels = cue.setdefault("channels", {})
                    channels.update(moves)
                else:
                    new_channels = dict(moves)
                    for ch, dvals in cue.get("device_values", {}).items():
                        if (
                            isinstance(dvals, dict)
                            and "intensity" in dvals
                            and ch not in new_channels
                        ):
                            new_channels[ch] = float(dvals["intensity"])
                    cue["channels"] = new_channels

                for ch, lvl in cue["channels"].items():
                    if ch in tracked_dev_chans:
                        cue.setdefault("device_values", {}).setdefault(ch, {})[
                            "intensity"
                        ] = float(lvl)

    def _new_faderdef(self) -> None:
        if not self.args:
            self.current["faderdef"] = -1
            self.state = State.NO_PRIMARY
            return
        fader_num = int(self.args[0])
        max_faders = MAX_ALLOWED_FADER_PAGES * MAX_FADER_PER_PAGE
        if not 1 <= fader_num <= max_faders:
            LOGGER.debug(
                "Ignoring Eos $FaderDef %d outside OLC fader range 1..%d",
                fader_num,
                max_faders,
            )
            self.current["faderdef"] = -1
            self.state = State.IN_FADERDEF
            return
        page = ((fader_num - 1) // MAX_FADER_PER_PAGE) + 1
        number = ((fader_num - 1) % MAX_FADER_PER_PAGE) + 1
        index = fader_num - 1
        self.current["faderdef"] = index
        self.current["faderdef_page"] = page
        self.current["faderdef_number"] = number
        self.current["faderdef_locked"] = False
        self.current["faderdef_cl_seq"] = None
        self.current["faderdef_gofromlast"] = None
        self.state = State.IN_FADERDEF

    @staticmethod
    def _apply_eos_gofromlast(seq: dict[str, typing.Any], mode_val: int) -> None:
        if mode_val == 1:
            seq["wrap_around"] = True
        elif mode_val == 3:
            seq["release_on_end"] = True

    def _do_faderdef(self) -> None:
        index = self.current.get("faderdef", -1)
        if index < 0:
            return
        if self.keyword == "$$locked":
            self.current["faderdef_locked"] = True
            if index in self.data["faders"]:
                self.data["faders"][index]["locked"] = True
            return
        if self.keyword == "$$gofromlast" and self.args:
            try:
                mode_val = int(self.args[0])
            except ValueError:
                return
            self.current["faderdef_gofromlast"] = mode_val
            cl_seq = self.current.get("faderdef_cl_seq")
            if cl_seq is not None and cl_seq in self.data.get("sequences", {}):
                self._apply_eos_gofromlast(self.data["sequences"][cl_seq], mode_val)
            return
        if self.keyword != "$$target" or not self.args:
            return
        page = int(self.current.get("faderdef_page", 1))
        number = int(self.current.get("faderdef_number", 1))
        target_type = self.args[0]
        if target_type == "s" and len(self.args) >= 2:
            sub_id = int(self.args[1])
            sub = self.subs.get(sub_id)
            sub_fx = self._sub_effects.get(sub_id)
            running_effs = (
                [(e, c) for e, c in sub_fx["chans"].items() if e > 0.0 and c]
                if sub_fx
                else []
            )
            if running_effs:
                eff_num, eff_chans = running_effs[0]
                fader_entry: dict[str, typing.Any] = {
                    "page": page,
                    "number": number,
                    "type": FaderType.EFFECT,
                    "contents": eff_num,
                    "effect_channels": list(eff_chans),
                }
                if sub is not None:
                    if sub["channels"]:
                        fader_entry["base_channels"] = dict(sub["channels"])
                    if sub["label"]:
                        fader_entry["text"] = sub["label"]
                    if sub.get("exempt_gm"):
                        fader_entry["exempt_grand_master"] = True
                    for flag in (
                        "exclude_record",
                        "swop_protect",
                        "solo_mode",
                        "inhibitive",
                        "locked",
                    ):
                        if sub.get(flag):
                            fader_entry[flag] = True
                if self.current.get("faderdef_locked"):
                    fader_entry["locked"] = True
                self.data["faders"][index] = fader_entry

                max_total_faders = MAX_ALLOWED_FADER_PAGES * MAX_FADER_PER_PAGE
                sub_controls = sub.get("controls", []) if sub is not None else []
                for ctrl in sub_controls:
                    ctrl_num = int(ctrl.get("num", 1))
                    ctrl_mode_id = int(ctrl.get("mode", 0))
                    if ctrl_num < 2 or ctrl_mode_id not in (1, 2):
                        continue
                    slot_fader_num = (index + 1) + (ctrl_num - 1)
                    if slot_fader_num > max_total_faders:
                        continue
                    slot_page = ((slot_fader_num - 1) // MAX_FADER_PER_PAGE) + 1
                    slot_number = ((slot_fader_num - 1) % MAX_FADER_PER_PAGE) + 1
                    slot_index = slot_fader_num - 1
                    ctrl_mode = "rate" if ctrl_mode_id == 1 else "size"
                    suffix = "Rate" if ctrl_mode_id == 1 else "Size"
                    min_sc = max(0.0, float(ctrl.get("min_pct", 0.0)) / 100.0)
                    max_sc = max(1.0, float(ctrl.get("max_pct", 400.0)) / 100.0)
                    base_lbl = sub.get("label", "").strip() if sub else ""
                    lbl = (
                        f"{base_lbl} {suffix}".strip()
                        if base_lbl
                        else f"FX {eff_num:g} {suffix}"
                    )
                    self.data["faders"][slot_index] = {
                        "page": slot_page,
                        "number": slot_number,
                        "type": FaderType.EFFECT,
                        "contents": eff_num,
                        "effect_channels": list(eff_chans),
                        "control_mode": ctrl_mode,
                        "modifier_only": True,
                        "min_scale": min_sc,
                        "max_scale": max_sc,
                        "level": 0.5,
                        "text": lbl,
                    }
                return
            if sub and (
                sub["channels"]
                or self._sub_raw_params.get(sub_id)
                or self._sub_raw_refs.get(sub_id)
            ):
                presets = self.data.setdefault("palettes", {}).setdefault(
                    PaletteCategory.PRESET.value, {}
                )
                if sub_id in self._sub_preset_numbers:
                    preset_num = self._sub_preset_numbers[sub_id]
                else:
                    preset_num = float(sub_id)
                    while preset_num in presets:
                        preset_num += 1.0
                    self._sub_preset_numbers[sub_id] = preset_num
                    presets[preset_num] = {
                        "category": PaletteCategory.PRESET.value,
                        "number": preset_num,
                        "label": sub["label"] or f"Sub {sub_id}",
                        "channels": dict(sub["channels"]),
                    }
                preset_fader_entry: dict[str, typing.Any] = {
                    "page": page,
                    "number": number,
                    "type": FaderType.PRESET,
                    "contents": preset_num,
                }
                if sub.get("exempt_gm"):
                    preset_fader_entry["exempt_grand_master"] = True
                if sub.get("intensity_master"):
                    preset_fader_entry["intensity_master"] = True
                for flag in (
                    "exclude_record",
                    "swop_protect",
                    "solo_mode",
                    "inhibitive",
                    "locked",
                ):
                    if sub.get(flag):
                        preset_fader_entry[flag] = True
                if self.current.get("faderdef_locked"):
                    preset_fader_entry["locked"] = True
                self.data["faders"][index] = preset_fader_entry
        elif target_type == "cl" and len(self.args) >= 2:
            seq_id = int(self.args[1])
            self.current["faderdef_cl_seq"] = seq_id
            cl_entry: dict[str, typing.Any] = {
                "page": page,
                "number": number,
                "type": FaderType.SEQUENCE,
                "contents": seq_id,
            }
            seq_dict = self.data.get("sequences", {}).get(seq_id)
            if isinstance(seq_dict, dict):
                if seq_dict.get("exclude_record"):
                    cl_entry["exclude_record"] = True
                if (gfl := self.current.get("faderdef_gofromlast")) is not None:
                    self._apply_eos_gofromlast(seq_dict, int(gfl))
            if self.current.get("faderdef_locked"):
                cl_entry["locked"] = True
            self.data["faders"][index] = cl_entry
        elif target_type == "gm":
            gm_entry: dict[str, typing.Any] = {
                "page": page,
                "number": number,
                "type": FaderType.MAIN,
                "contents": None,
            }
            if self.current.get("faderdef_locked"):
                gm_entry["locked"] = True
            self.data["faders"][index] = gm_entry

    def _new_resource(self) -> None:
        self._flush_current_resource()
        cid = self.args[0].strip() if self.args else ""
        self._current_resource = {
            "cid": cid,
            "res_type": -1,
            "name": cid,
            "ext": "png",
            "hex_parts": [],
        }
        self.state = State.IN_RESOURCE

    def _do_resource(self) -> None:
        res = self._current_resource
        if res is None:
            return
        if self.keyword == "$$data" and self.args:
            sub = self.args[0].lower()
            if sub == "type" and len(self.args) >= 2:
                try:
                    res["res_type"] = int(self.args[1])
                except ValueError:
                    pass
            elif sub == "filename" and len(self.args) >= 2:
                res["name"] = " ".join(self.args[1:])
            elif sub == "fileextension" and len(self.args) >= 2:
                res["ext"] = self.args[1].lower()
        elif self.keyword == "$$hd" and self.args:
            res["hex_parts"].append("".join(self.args))

    def _flush_current_resource(self) -> None:
        res = self._current_resource
        self._current_resource = None
        if (
            res is None
            or res["res_type"] != 1
            or not res["cid"]
            or not res["hex_parts"]
        ):
            return
        decoded = decode_eos_resource_hex("".join(res["hex_parts"]))
        if not decoded:
            return
        asset = GoboAsset(
            gobo_id=res["cid"],
            name=res["name"],
            data=decoded,
            ext=res["ext"],
        )
        self.data.setdefault("gobo_library", {})[res["cid"]] = asset.to_dict()

    def _set_state(self) -> None:
        if self.state is State.IN_RESOURCE and self.keyword not in (
            "$resource",
            "$$data",
            "$$hd",
        ):
            self._flush_current_resource()
        if self.state is State.START and self.keyword in self.tokens["basic"]:
            self.state = State.NO_PRIMARY
        elif self.keyword == "$personality":
            self.state = State.NEW_PERSONALITY
        elif self.keyword == "$patch":
            self.state = State.NEW_PATCH
        elif self.keyword == "$curve":
            self.state = State.NEW_CURVE
        elif self.keyword == "$faderdef":
            self.state = State.NEW_FADERDEF
        elif self.keyword == "$effect":
            # AVAB/Congo uses $EFFECT for Effect Playbacks (not Eos Effect definitions).
            self.state = State.NO_PRIMARY if self._is_congo() else State.NEW_EFFECT
        elif self.keyword == "$resource":
            self.state = State.NEW_RESOURCE
        elif self.keyword in ("$sequence", "$cuelist", "$specialfunction"):
            self.state = State.NEW_MPRIMARY
        elif self.keyword in ("cue", "$cue"):
            self.state = State.NEW_CUE
        elif self.keyword in _EOS_PALETTE_KEYWORDS:
            self.state = State.NEW_PALETTE
        elif self.keyword == "group" and self._is_eos():
            self.state = State.NEW_EOS_PRESET
        elif self.keyword == "$group" or (
            self.keyword == "group" and not self._is_congo() and not self._is_eos()
        ):
            self.state = State.NEW_GROUP
        elif (
            self.keyword == "$preset"
            and (
                self._is_console("nicobats", "dlight")
                or self._is_console("avab", "vlc")
            )
        ) or (self.keyword == "group" and self._is_console("avab", "congo")):
            self.state = State.NEW_PRESET
        elif self.keyword == "$mastpageitem":
            self.state = State.NEW_FADER
        elif self.keyword == "sub":
            self.state = State.NEW_SUB
        elif (
            self.state in (State.START, State.NO_PRIMARY)
            and self.keyword in self.tokens["cue"]
        ):
            # print(f"{self.keyword} before a primary keyword, skipping")
            self.state = State.NO_PRIMARY

    def _is_console(self, manufacturer: str, console: str) -> bool:
        if (
            manufacturer == self.data["console"]["manufacturer"]
            and console == self.data["console"]["console"]
        ):
            return True
        return False

    def _is_eos(self) -> bool:
        """Return True for any ETC Eos-family console (Eos, Gio, Gio@5, Ion, etc.)."""
        if self.data["console"]["manufacturer"] != "etc" or self._is_congo():
            return False
        console = str(self.data["console"]["console"] or "").strip().lower()
        return console.startswith(
            (
                "eos",
                "gio",
                "ion",
                "element",
                "apex",
                "etcnomad",
                "nomad",
                "puck",
                "rpu",
                "rvi",
            )
        )

    def _is_congo(self) -> bool:
        """Return True for AVAB/ETC Congo & Cobalt ASCII dialect."""
        return (
            self._is_console("avab", "congo")
            or self._is_console("etc", "congo")
            or self._is_console("avab", "cobalt")
            or self._is_console("etc", "cobalt")
        )

    def _apply_resolved_params(
        self,
        target: dict[str, typing.Any],
        raw_by_ch: dict[int, dict[int, float]],
        refs_by_ch: dict[int, dict[int, tuple[str, float]]],
        *,
        store_resolved_key: tuple[str, float] | None = None,
    ) -> None:
        """Merge raw parameters and palette references onto *target* dict."""
        palettes_data = self.data.get("palettes", {})
        for ch in sorted(set(raw_by_ch.keys()) | set(refs_by_ch.keys())):
            pers_id = self.channel_personality.get(ch)
            pers = self.personalities.get(pers_id) if pers_id is not None else None
            merged: dict[int, float] = dict(raw_by_ch.get(ch, {}))
            ref_intensity: float | None = None
            for p_id, (ref_cat, ref_num) in sorted(refs_by_ch.get(ch, {}).items()):
                src_raw = self._palette_raw_params.get((ref_cat, ref_num), {}).get(
                    ch, {}
                )
                if p_id in src_raw:
                    merged[p_id] = src_raw[p_id]
                elif p_id == 1 or self.param_types.get(p_id, "").lower() == "intens":
                    src_pal = palettes_data.get(ref_cat, {}).get(ref_num)
                    if isinstance(src_pal, dict) and ch in src_pal.get("channels", {}):
                        ref_intensity = float(src_pal["channels"][ch])
                olc_key = eos_param_id_to_olc_key(p_id, self.param_types, pers=pers)
                if olc_key is not None:
                    pal_refs_ch = target.setdefault("palette_refs", {}).setdefault(
                        ch, {}
                    )
                    if olc_key not in pal_refs_ch:
                        pal_refs_ch[olc_key] = [ref_cat, ref_num]
            if store_resolved_key is not None and merged:
                self._palette_raw_params.setdefault(store_resolved_key, {})[ch] = merged

            gdtf_map = (
                self._active_gdtf_offset_maps.get(pers_id)
                if pers_id is not None
                else None
            )
            dev_vals, intensity_val = decode_eos_cue_params(
                list(merged.items()), pers, self.param_types, gdtf_offset_map=gdtf_map
            )
            if ref_intensity is not None and intensity_val is None:
                intensity_val = ref_intensity
                dev_vals["intensity"] = ref_intensity
            if dev_vals:
                target.setdefault("device_values", {})[ch] = dev_vals
            if intensity_val is not None and ch not in target.setdefault(
                "channels", {}
            ):
                target["channels"][ch] = intensity_val

    def _ascii_channel_type_key(self, channel: int) -> str | None:
        """Compute canonical LightingDevice.type_key for parsed ASCII device data."""
        dev = self.data.get("devices", {}).get(int(channel))
        if not isinstance(dev, dict):
            return None
        mode = str(dev.get("mode_name", "")).strip().lower()
        gdtf = str(dev.get("gdtf_id", "")).strip().lower()
        if gdtf:
            return f"gdtf:{gdtf}::{mode}" if mode else f"gdtf:{gdtf}"
        model = str(dev.get("model", "")).strip().lower()
        if model:
            mfr = str(dev.get("manufacturer", "")).strip().lower()
            base = f"{mfr}:{model}" if mfr else model
            return f"{base}::{mode}" if mode else base
        ftype = str(dev.get("fixture_type", "generic")).strip().lower()
        return f"type:{ftype}"

    def _promote_by_type_palette_entries(
        self, target: dict[str, typing.Any], by_type_chs: set[int]
    ) -> None:
        """Move Eos ``t``-prefixed channels into ``by_type_*`` mappings."""
        if not by_type_chs:
            return
        bt_ch = target.setdefault("by_type_channels", {})
        bt_vals = target.setdefault("by_type_values", {})
        channels_map = target.get("channels", {})
        dev_values_map = target.get("device_values", {})
        promoted = False
        for ch in sorted(by_type_chs):
            tk = self._ascii_channel_type_key(ch)
            if not tk:
                continue
            if ch in channels_map:
                bt_ch.setdefault(tk, float(channels_map[ch]))
                promoted = True
            if ch in dev_values_map:
                attrs = dev_values_map[ch]
                if isinstance(attrs, dict):
                    bt_vals.setdefault(tk, {}).update(dict(attrs))
                    promoted = True
        if promoted:
            target["mode"] = PaletteMode.BY_TYPE.value

    def _resolve_palettes_and_refs(self) -> None:
        """Pass 2: decode base palettes and resolve refs on Presets, Subs, and Cues."""
        base_cats = (
            PaletteCategory.INTENSITY.value,
            PaletteCategory.FOCUS.value,
            PaletteCategory.COLOR.value,
            PaletteCategory.BEAM.value,
        )
        all_pal_keys = list(
            set(self._palette_raw_params.keys()) | set(self._palette_raw_refs.keys())
        )
        palettes_data = self.data.get("palettes", {})

        # 1. Decode base IFCB palettes first
        for key in all_pal_keys:
            cat_val, num = key
            if cat_val not in base_cats:
                continue
            target = palettes_data.get(cat_val, {}).get(num)
            if target is not None:
                self._apply_resolved_params(
                    target,
                    self._palette_raw_params.get(key, {}),
                    self._palette_raw_refs.get(key, {}),
                    store_resolved_key=key,
                )
                self._promote_by_type_palette_entries(
                    target, self._palette_by_type_channels.get(key, set())
                )

        # 2. Resolve Eos Presets (may reference base palettes, e.g. PR110 -> BP2)
        preset_cat = PaletteCategory.PRESET.value
        for key in all_pal_keys:
            cat_val, num = key
            if cat_val != preset_cat:
                continue
            target = palettes_data.get(preset_cat, {}).get(num)
            if target is not None:
                self._apply_resolved_params(
                    target,
                    self._palette_raw_params.get(key, {}),
                    self._palette_raw_refs.get(key, {}),
                    store_resolved_key=key,
                )
                self._promote_by_type_palette_entries(
                    target, self._palette_by_type_channels.get(key, set())
                )

        # 3. Resolve mounted Subs backed by $$Param lines
        for sub_id, preset_num in self._sub_preset_numbers.items():
            raw_by_ch = self._sub_raw_params.get(sub_id, {})
            refs_by_ch = self._sub_raw_refs.get(sub_id, {})
            if not raw_by_ch and not refs_by_ch:
                continue
            target = palettes_data.get(preset_cat, {}).get(preset_num)
            if target is not None:
                self._apply_resolved_params(target, raw_by_ch, refs_by_ch)

        # 4. Resolve Cue parameters and palette/preset references
        all_cue_keys = list(
            set(self._cue_raw_params.keys()) | set(self._cue_raw_refs.keys())
        )
        sequences_data = self.data.get("sequences", {})
        for seq_num, cue_num in all_cue_keys:
            cue = sequences_data.get(seq_num, {}).get("cues", {}).get(cue_num)
            if cue is not None:
                self._apply_resolved_params(
                    cue,
                    self._cue_raw_params.get((seq_num, cue_num), {}),
                    self._cue_raw_refs.get((seq_num, cue_num), {}),
                )

        # 5. Resolve Cue $$Action Execute S <sub_id> -> Preset number
        for (seq_num, cue_num), sub_ref in self._cue_execute_subs.items():
            preset_num = (
                self._sub_preset_numbers.get(int(sub_ref))
                if float(sub_ref).is_integer()
                else None
            )
            if preset_num is None and not self._is_eos():
                preset_num = float(sub_ref)
            cue = sequences_data.get(seq_num, {}).get("cues", {}).get(cue_num)
            if preset_num is not None and cue is not None:
                cue["execute_preset"] = preset_num
