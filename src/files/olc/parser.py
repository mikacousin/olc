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

import json
import typing

from olc.define import is_float, is_int
from olc.files.read import ReadFile

if typing.TYPE_CHECKING:
    from olc.files.import_file import ImportFile


class OlcParser(ReadFile):
    """Parse olc files"""

    data: dict[str, typing.Any]

    def __init__(
        self,
        imported: ImportFile,
        window: object | None = None,
        importation: bool = False,
    ) -> None:
        super().__init__(
            imported, window=window, compressed=True, importation=importation
        )
        self.data = imported.data.data

    def parse(self) -> None:
        """Parse file"""
        try:
            contents = json.loads(self.contents, object_hook=self._key_to_number)
        except json.decoder.JSONDecodeError:
            self._error_dialog("Input file is not a valid file: JSONDecodeError")
            return
        self.data["curves"] = contents.get("curves") or {}
        self.data["fixture_definitions"] = contents.get("fixture_definitions") or []
        self.data["gobo_library"] = contents.get("gobo_library") or {}
        self.data["devices"] = contents.get("devices") or {}
        self.data["patch"] = contents.get("patch") or {}
        self.data["patch_meta"] = contents.get("patch_meta") or {}
        self.data["show_metadata"] = contents.get("show_metadata") or {}
        self.data["stage"] = contents.get("stage") or {}
        self.data["scene_objects"] = contents.get("scene_objects") or []
        self.data["scene_assets_bin"] = contents.get("scene_assets_bin") or ""
        self.data["plot_fixtures"] = contents.get("plot_fixtures") or []
        self.data["lighting_pipes"] = contents.get("lighting_pipes") or []
        self.data["draperies"] = contents.get("draperies") or []
        self.data["focus_points"] = contents.get("focus_points") or []
        self.data["annotations"] = contents.get("annotations") or []
        self.data["plan_layers"] = contents.get("plan_layers") or []
        self.data["plan_underlay"] = contents.get("plan_underlay") or None
        self.data["sequences"] = contents.get("sequences") or {}
        self.data["cues"] = contents.get("cues") or {}
        self.data["groups"] = contents.get("groups") or {}
        self.data["palettes"] = contents.get("palettes") or {}
        self.data["effects"] = contents.get("effects") or []
        self.data["faders"] = contents.get("faders") or {}
        self.data["independents"] = contents.get("independents") or {}
        self.data["midi"] = contents.get("midi_mapping") or {}
        self.data["universes"] = contents.get("universes") or {}
        self.data["workspace"] = contents.get("workspace") or {}
        self.data["park"] = contents.get("park") or {}
        self.data["normalized_levels"] = bool(contents.get("normalized_levels", False))

    def _int_float_str(self, key: int | float | str) -> int | float | str:
        if is_int(key):
            return int(key)
        if is_float(key):
            return float(key)
        return key

    def _key_to_number(self, obj: dict) -> dict:
        return {self._int_float_str(k): v for k, v in obj.items()}
