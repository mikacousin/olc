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
from gettext import gettext as _

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk  # noqa: E402

from olc.actions.gdtf_share import GDTF_SHARE_IMPORT_TASK_ID  # noqa: E402
from olc.core.progress import ProgressEvent  # noqa: E402
from olc.devices.gdtf_share import GdtfShareEntry  # noqa: E402
from olc.files.import_types import Action  # noqa: E402
from olc.gtk3.progress_bar import TaskProgressBar  # noqa: E402


class DialogData(Gtk.Dialog):
    """Dialog to choose data to import"""

    actions: dict[str, typing.Any]

    def __init__(
        self,
        parent: Gtk.Window,
        data: dict[str, typing.Any],
        actions: dict[str, typing.Any],
        *,
        app: typing.Any | None = None,  # noqa: ANN401
        imported: typing.Any | None = None,  # noqa: ANN401
    ) -> None:
        super().__init__(title=_("Data to import"), transient_for=parent)

        self.actions = actions
        self._app = app
        self._imported = imported
        self._data = data
        self._destroyed = False
        self._gdtf_share_busy = False
        self._gdtf_share_suggestions: dict[int, list[GdtfShareEntry]] = {}
        self._gdtf_rows_box: Gtk.Box | None = None
        self._gdtf_header_check: Gtk.CheckButton | None = None
        self._gdtf_combos: list[Gtk.ComboBoxText] = []
        self._gdtf_progress_bar: TaskProgressBar | None = None
        self._gdtf_btn_search: Gtk.Button | None = None
        self._gdtf_btn_dl_all: Gtk.Button | None = None
        self.connect("destroy", self._on_destroy)

        self.add_buttons(
            Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, Gtk.STOCK_OK, Gtk.ResponseType.OK
        )
        box = self.get_content_area()
        box.set_spacing(6)
        # If you change actions order, you have to modify combo callbacks
        act = ["Replace", "Merge", "Ignore"]
        if data.get("curves"):
            self._curves(act, box)
        if data.get("patch") or data.get("devices"):
            self._patch(act, box)
        if data.get("gdtf_matches"):
            self._gdtf_matches(box, data)
        if data["sequences"]:
            self._sequences(act, box, data)
            self._ascii_chasers_section(box, data)
        if data["groups"]:
            self._groups(act, box)
        if data.get("palettes"):
            self._palettes(act, box)
        if data.get("effects"):
            self._effects(act, box)
        if data["independents"]:
            self._independents(act, box)
        if data["faders"]:
            self._faders(act, box)
        if data.get("mvr_summary"):
            self._mvr_scenery_options(box)
        if data.get("mvr_summary") or (data.get("scenery") and not data.get("stage")):
            self._stage_duplicate_option(box, data)
        self.show_all()

    def _curves(self, actions: list, box: Gtk.Box) -> None:
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Curves:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_curves_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _patch(self, actions: list, box: Gtk.Box) -> None:
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Patch:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_patch_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _sequences(self, actions: list, box: Gtk.Box, data: dict) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Sequences:")
        hbox.pack_start(label, False, True, 0)
        box.add(hbox)
        combos = {}
        for sequence in data["sequences"].keys():
            self.actions["sequences"][sequence] = Action.REPLACE
            hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            if sequence == 1:
                name = "MainPlayback"
            elif data["sequences"][sequence].get("label"):
                name = data["sequences"][sequence]["label"]
            else:
                name = str(sequence)
            label = Gtk.Label(label=name)
            combos[sequence] = Gtk.ComboBoxText()
            combos[sequence].connect("changed", self._on_seq_changed, sequence)
            for action in actions:
                combos[sequence].append_text(action)
            combos[sequence].set_active(0)
            hbox.pack_start(label, True, True, 0)
            hbox.add(combos[sequence])
            box.add(hbox)

    def _groups(self, actions: list, box: Gtk.Box) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Groups:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_groups_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _palettes(self, actions: list, box: Gtk.Box) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Palettes:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_palettes_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _effects(self, actions: list, box: Gtk.Box) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Effects:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_effects_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _faders(self, actions: list, box: Gtk.Box) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Faders:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_faders_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _independents(self, actions: list, box: Gtk.Box) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        label = Gtk.Label(label="Independents:")
        combo = Gtk.ComboBoxText()
        combo.connect("changed", self._on_independents_changed)
        for action in actions:
            combo.append_text(action)
        combo.set_active(0)
        hbox.pack_start(label, True, True, 0)
        hbox.add(combo)
        box.add(hbox)

    def _ascii_chasers_section(self, box: Gtk.Box, data: dict[str, typing.Any]) -> None:
        """Display optional chaser-to-Effect conversion controls when detected."""
        from olc.files.ascii.chaser_detect import (  # pylint: disable=import-outside-toplevel
            detect_ascii_chasers,
        )

        chasers = detect_ascii_chasers(data)
        if not chasers:
            return
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        conv_chk = Gtk.CheckButton(
            label=_("Convert detected chaser sequences to Effects ({n})").format(
                n=len(chasers)
            )
        )
        conv_active = bool(self.actions.get("convert_chasers", True))
        conv_chk.set_active(conv_active)

        keep_chk = Gtk.CheckButton(label=_("Keep original sequences"))
        keep_chk.set_margin_start(18)
        keep_chk.set_active(bool(self.actions.get("keep_chaser_sequences", False)))
        keep_chk.set_sensitive(conv_active)

        def _on_conv_toggled(widget: Gtk.CheckButton) -> None:
            active = widget.get_active()
            self.actions["convert_chasers"] = active
            keep_chk.set_sensitive(active)

        def _on_keep_toggled(widget: Gtk.CheckButton) -> None:
            self.actions["keep_chaser_sequences"] = widget.get_active()

        conv_chk.connect("toggled", _on_conv_toggled)
        keep_chk.connect("toggled", _on_keep_toggled)
        box.add(conv_chk)
        box.add(keep_chk)
        for ch in chasers[:8]:
            lbl = Gtk.Label(label=f"• {ch.summary}")
            lbl.set_xalign(0.0)
            lbl.set_margin_start(18)
            lbl.get_style_context().add_class("dim-label")
            box.add(lbl)

    def _on_curves_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["curves"] = Action.REPLACE
        elif active == 1:
            self.actions["curves"] = Action.MERGE
        elif active == 2:
            self.actions["curves"] = Action.IGNORE

    def _on_patch_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["patch"] = Action.REPLACE
        elif active == 1:
            self.actions["patch"] = Action.MERGE
        elif active == 2:
            self.actions["patch"] = Action.IGNORE

    def _on_seq_changed(self, widget: Gtk.ComboBoxText, sequence: int) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["sequences"][sequence] = Action.REPLACE
        elif active == 1:
            self.actions["sequences"][sequence] = Action.MERGE
        elif active == 2:
            self.actions["sequences"][sequence] = Action.IGNORE

    def _on_groups_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["groups"] = Action.REPLACE
        elif active == 1:
            self.actions["groups"] = Action.MERGE
        elif active == 2:
            self.actions["groups"] = Action.IGNORE

    def _on_palettes_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["palettes"] = Action.REPLACE
        elif active == 1:
            self.actions["palettes"] = Action.MERGE
        elif active == 2:
            self.actions["palettes"] = Action.IGNORE

    def _on_effects_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["effects"] = Action.REPLACE
        elif active == 1:
            self.actions["effects"] = Action.MERGE
        elif active == 2:
            self.actions["effects"] = Action.IGNORE

    def _on_faders_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["faders"] = Action.REPLACE
        elif active == 1:
            self.actions["faders"] = Action.MERGE
        elif active == 2:
            self.actions["faders"] = Action.IGNORE

    def _on_independents_changed(self, widget: Gtk.ComboBoxText) -> None:
        active = widget.get_active()
        if active == 0:
            self.actions["independents"] = Action.REPLACE
        elif active == 1:
            self.actions["independents"] = Action.MERGE
        elif active == 2:
            self.actions["independents"] = Action.IGNORE

    def _on_destroy(self, *_args: object) -> None:
        self._destroyed = True

    def _mvr_scenery_options(self, box: Gtk.Box) -> None:
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        title = Gtk.Label()
        title.set_markup(f"<b>{_('MVR Import Options')}</b>")
        title.set_xalign(0.0)
        box.add(title)

        inc_scenery = bool(self.actions.get("mvr_include_scenery", True))
        scenery_check = Gtk.CheckButton(label=_("Include 3D Scenery"))
        scenery_check.set_active(inc_scenery)
        box.add(scenery_check)

        scenery_sub = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        scenery_sub.set_margin_start(18)
        scenery_sub.set_sensitive(inc_scenery)
        self._mvr_scenery_sub = scenery_sub

        skip_check = Gtk.CheckButton(
            label=_("Skip annotation layers (Dimensions, Text, Notes…)")
        )
        skip_check.set_active(
            bool(self.actions.get("mvr_skip_annotation_layers", True))
        )
        skip_check.connect("toggled", self._on_mvr_skip_annotations_toggled)
        scenery_sub.add(skip_check)

        hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        lbl = Gtk.Label(label=_("Max scenery triangles (0 = Unlimited):"))
        lbl.set_xalign(0.0)
        raw_budget = self.actions.get("mvr_max_scenery_triangles", 45_000)
        init_val = 0 if raw_budget is None else int(raw_budget)
        adj = Gtk.Adjustment(
            value=init_val,
            lower=0,
            upper=500_000,
            step_increment=5_000,
            page_increment=25_000,
            page_size=0,
        )
        spin = Gtk.SpinButton(adjustment=adj, climb_rate=5_000, digits=0)
        spin.set_numeric(True)
        spin.connect("value-changed", self._on_mvr_max_triangles_changed)
        hbox.pack_start(lbl, True, True, 0)
        hbox.pack_end(spin, False, False, 0)
        scenery_sub.add(hbox)

        presets_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        for preset_val, preset_lbl in (
            (25_000, "25k"),
            (45_000, "45k"),
            (100_000, "100k"),
            (250_000, "250k"),
            (0, "∞"),
        ):
            btn = Gtk.Button(label=preset_lbl)
            btn.connect(
                "clicked",
                lambda _b, v=preset_val, s=spin: s.set_value(v),
            )
            presets_row.pack_start(btn, False, False, 0)
        scenery_sub.add(presets_row)
        box.add(scenery_sub)

        scenery_check.connect("toggled", self._on_mvr_include_scenery_toggled)

        recenter_check = Gtk.CheckButton(label=_("Recenter XY on stage"))
        recenter_check.set_active(bool(self.actions.get("mvr_recenter_xy", True)))
        recenter_check.connect("toggled", self._on_mvr_recenter_toggled)
        box.add(recenter_check)

        merge_check = Gtk.CheckButton(
            label=_(
                "Merge with existing patch (update 3D coordinates, preserve DMX & cues)"
            )
        )
        merge_check.set_tooltip_text(
            _(
                "Match existing fixtures by MVR UUID, channel number, or DMX address "
                "to update 3D positions, focus, optics, gels, pipes, draperies, "
                "focus points and scenery without overwriting DMX patch or cues."
            )
        )
        merge_check.set_active(bool(self.actions.get("mvr_merge_by_uuid", False)))
        merge_check.connect("toggled", self._on_mvr_merge_uuid_toggled)
        box.add(merge_check)

        norm_vw_check = Gtk.CheckButton(
            label=_("Normalize synthetic Vectorworks GDTFs (4ch/0ch → 1ch Dimmer)")
        )
        norm_vw_check.set_tooltip_text(
            _(
                "Convert Vectorworks auto-generated Custom@*.gdtf templates with "
                "dummy 4-channel (Dimmer/Pan/Tilt/Zoom 0..1) or 0-channel footprints "
                "into 1-channel dimmers while preserving 3D models and 2D SVG symbols."
            )
        )
        norm_vw_check.set_active(
            bool(self.actions.get("mvr_normalize_vw_synthetic_gdtf", True))
        )
        norm_vw_check.connect("toggled", self._on_mvr_normalize_vw_toggled)
        box.add(norm_vw_check)

        detect_drap = bool(self.actions.get("mvr_detect_drapery", True))
        drap_check = Gtk.CheckButton(
            label=_("Convert detected drapery to editable objects")
        )
        drap_check.set_tooltip_text(
            _(
                "Convert thin drapery SceneObjects (legs, borders, curtains, cycs) "
                "into editable parametric Drapery objects on the Drapery layer."
            )
        )
        drap_check.set_active(detect_drap)
        drap_check.connect("toggled", self._on_mvr_detect_drapery_toggled)
        box.add(drap_check)

        drap_norm_check = Gtk.CheckButton(
            label=_("Normalize anomalous drapery heights")
        )
        drap_norm_check.set_margin_start(18)
        drap_norm_check.set_tooltip_text(
            _(
                "Fix Vectorworks default 2 m / floating / below-floor drapery heights "
                "using the stage trim height while leaving valid heights untouched."
            )
        )
        drap_norm_check.set_active(
            bool(self.actions.get("mvr_normalize_drapery_heights", True))
        )
        drap_norm_check.set_sensitive(detect_drap)
        drap_norm_check.connect("toggled", self._on_mvr_normalize_drapery_toggled)
        self._mvr_drapery_norm_check = drap_norm_check
        box.add(drap_norm_check)

    def _on_mvr_include_scenery_toggled(self, widget: Gtk.CheckButton) -> None:
        active = widget.get_active()
        self.actions["mvr_include_scenery"] = active
        if hasattr(self, "_mvr_scenery_sub"):
            self._mvr_scenery_sub.set_sensitive(active)

    def _on_mvr_skip_annotations_toggled(self, widget: Gtk.CheckButton) -> None:
        self.actions["mvr_skip_annotation_layers"] = widget.get_active()

    def _on_mvr_max_triangles_changed(self, widget: Gtk.SpinButton) -> None:
        val = int(widget.get_value_as_int())
        self.actions["mvr_max_scenery_triangles"] = None if val <= 0 else val

    def _on_mvr_recenter_toggled(self, widget: Gtk.CheckButton) -> None:
        self.actions["mvr_recenter_xy"] = widget.get_active()

    def _on_mvr_merge_uuid_toggled(self, widget: Gtk.CheckButton) -> None:
        self.actions["mvr_merge_by_uuid"] = widget.get_active()

    def _on_mvr_normalize_vw_toggled(self, widget: Gtk.CheckButton) -> None:
        self.actions["mvr_normalize_vw_synthetic_gdtf"] = widget.get_active()

    def _on_mvr_detect_drapery_toggled(self, widget: Gtk.CheckButton) -> None:
        active = widget.get_active()
        self.actions["mvr_detect_drapery"] = active
        if hasattr(self, "_mvr_drapery_norm_check"):
            self._mvr_drapery_norm_check.set_sensitive(active)

    def _on_mvr_normalize_drapery_toggled(self, widget: Gtk.CheckButton) -> None:
        self.actions["mvr_normalize_drapery_heights"] = widget.get_active()

    def _stage_duplicate_option(self, box: Gtk.Box, data: dict) -> None:
        scenery = data.get("scenery")
        scene_objects = data.get("scene_objects")
        scene_assets = data.get("scene_assets")
        is_mvr = bool(data.get("mvr_summary"))
        detected_suffix = ""
        has_scenery = isinstance(scenery, list) and bool(scenery)
        has_scene_objs = isinstance(scene_objects, list) and bool(scene_objects)
        if has_scenery or has_scene_objs:
            from olc.files.stage_detect import (  # pylint: disable=import-outside-toplevel
                detect_scenery_stage_floor,
            )

            info = detect_scenery_stage_floor(
                scenery or [],
                scene_objects=scene_objects if has_scene_objs else None,
                scene_assets=scene_assets if isinstance(scene_assets, dict) else None,
            )
            if not info.detected and not is_mvr:
                return
            if info.detected:
                detected_suffix = f" ({info.width:.1f} × {info.depth:.1f} m)"
        elif not is_mvr:
            return
        if not is_mvr:
            box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        label = (
            _("Auto-disable default stage floor if scenery includes one")
            + detected_suffix
        )
        stage_check = Gtk.CheckButton(label=label)
        stage_check.set_tooltip_text(
            _(
                "Automatically disable OLC's default 12 × 10 m stage floor when "
                "the imported 3D scenery already contains a floor at Z ≈ 0, "
                "preventing 3D Z-fighting and duplicate 2D outlines."
            )
        )
        stage_check.set_active(
            bool(self.actions.get("auto_disable_duplicate_stage", True))
        )
        stage_check.connect("toggled", self._on_auto_disable_stage_toggled)
        box.add(stage_check)

    def _on_auto_disable_stage_toggled(self, widget: Gtk.CheckButton) -> None:
        self.actions["auto_disable_duplicate_stage"] = widget.get_active()

    def _gdtf_matches(self, box: Gtk.Box, data: dict) -> None:
        matches: dict[int, dict[str, typing.Any]] = data.get("gdtf_matches") or {}
        if not matches:
            return
        box.add(Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL))
        header_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        header_check = Gtk.CheckButton(label=_("Use compatible local GDTF profiles"))
        header_check.set_active(bool(self.actions.get("use_gdtf_matches", True)))
        self._gdtf_header_check = header_check
        header_row.pack_start(header_check, True, True, 0)

        has_missing = any(
            str(info.get("status", "no_candidate")) in ("no_candidate", "incompatible")
            for info in matches.values()
        )
        if has_missing and self._app is not None:
            btn_search = Gtk.Button(label=_("Find on GDTF Share"))
            btn_search.connect("clicked", self._on_gdtf_share_search_clicked)
            self._gdtf_btn_search = btn_search
            header_row.pack_end(btn_search, False, False, 0)

            btn_dl_all = Gtk.Button(label=_("Download all"))
            btn_dl_all.set_sensitive(False)
            btn_dl_all.connect("clicked", self._on_gdtf_share_download_all_clicked)
            self._gdtf_btn_dl_all = btn_dl_all
            header_row.pack_end(btn_dl_all, False, False, 0)

        box.add(header_row)

        if has_missing and self._app is not None:
            pbar = TaskProgressBar(
                self._app.core,
                task_id=GDTF_SHARE_IMPORT_TASK_ID,
                on_event=self._on_gdtf_progress_event,
            )
            self._gdtf_progress_bar = pbar
            box.add(pbar)

        rows_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self._gdtf_rows_box = rows_box
        header_check.connect("toggled", self._on_use_gdtf_toggled)
        self._rebuild_gdtf_rows()

        if len(matches) > 4:
            scrolled = Gtk.ScrolledWindow()
            scrolled.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
            scrolled.set_min_content_height(130)
            scrolled.add(rows_box)
            box.add(scrolled)
        else:
            box.add(rows_box)

    def _rebuild_gdtf_rows(self) -> None:
        if self._gdtf_rows_box is None or self._gdtf_header_check is None:
            return
        for child in list(self._gdtf_rows_box.get_children()):
            self._gdtf_rows_box.remove(child)

        matches: dict[int, dict[str, typing.Any]] = self._data.get("gdtf_matches") or {}
        overrides = self.actions.setdefault("gdtf_overrides", {})
        combos: list[Gtk.ComboBoxText] = []
        header_active = self._gdtf_header_check.get_active()

        for pers_id in sorted(matches):
            info = matches[pers_id]
            status = str(info.get("status", "no_candidate"))
            eos_label = (
                f"{info.get('eos_manufacturer', '')} "
                f"{info.get('eos_model', '')} ({info.get('eos_footprint', 0)}ch)"
            ).strip()
            g_mfr = info.get("gdtf_manufacturer", "")
            g_mod = info.get("gdtf_model", "")
            g_mode = info.get("gdtf_mode", "")
            gobos = int(info.get("gobo_count", 0))

            cands = self._gdtf_share_suggestions.get(pers_id) or []
            if status == "compatible":
                badge = f"✓ {g_mfr} {g_mod} [{g_mode}] ({gobos} gobos)"
            elif status == "warning":
                badge = f"⚠ {g_mfr} {g_mod} [{g_mode}] ({gobos} gobos)"
            elif status == "incompatible":
                badge = f"✗ {_('Incompatible')}: {g_mfr} {g_mod}"
            elif cands:
                top = cands[0]
                src = _("Official") if top.is_official else _("User")
                badge = f"☁ {top.manufacturer} {top.fixture} [{src}]"
            else:
                badge = f"– {_('No local GDTF')}"

            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            lbl_eos = Gtk.Label(label=eos_label)
            lbl_eos.set_xalign(0.0)
            lbl_status = Gtk.Label(label=badge)
            lbl_status.set_xalign(0.0)

            issues = info.get("issues") or []
            if issues:
                tip = "\n".join(
                    f"[{iss.get('severity', 'info')}] {iss.get('reason', '')}"
                    for iss in issues[:8]
                )
                row.set_tooltip_text(tip)

            combo = Gtk.ComboBoxText()
            combo.append_text("GDTF")
            combo.append_text("Eos")
            is_usable = status in ("compatible", "warning")
            if is_usable:
                cur_ov = overrides.get(pers_id, "auto")
                combo.set_active(1 if cur_ov == "eos" else 0)
            else:
                combo.set_active(1)
            combo.set_sensitive(is_usable and header_active)
            combo.connect("changed", self._on_gdtf_override_changed, pers_id)
            if is_usable:
                combos.append(combo)

            row.pack_start(lbl_eos, True, True, 0)
            row.pack_start(lbl_status, True, True, 0)
            if not is_usable and cands and self._app is not None:
                btn_dl = Gtk.Button(label=_("Download"))
                btn_dl.set_sensitive(not self._gdtf_share_busy)
                btn_dl.connect(
                    "clicked", self._on_gdtf_share_download_one, pers_id, cands[0]
                )
                row.pack_end(btn_dl, False, False, 0)
            row.pack_end(combo, False, False, 0)
            self._gdtf_rows_box.add(row)

        self._gdtf_combos = combos
        self._gdtf_rows_box.show_all()

        if self._gdtf_btn_dl_all is not None:
            pending = [
                pid
                for pid, cands in self._gdtf_share_suggestions.items()
                if cands
                and str(matches.get(pid, {}).get("status", ""))
                not in ("compatible", "warning")
            ]
            if pending:
                self._gdtf_btn_dl_all.set_label(
                    _("Download all ({count})").format(count=len(pending))
                )
                self._gdtf_btn_dl_all.set_sensitive(not self._gdtf_share_busy)
            else:
                self._gdtf_btn_dl_all.set_label(_("Download all"))
                self._gdtf_btn_dl_all.set_sensitive(False)

    def _on_gdtf_progress_event(self, event: ProgressEvent) -> None:
        """React passively to Core ``task.progress`` updates on the GTK thread."""
        if self._destroyed:
            return
        self._gdtf_share_busy = event.active
        self.set_response_sensitive(Gtk.ResponseType.OK, not event.active)
        if self._gdtf_btn_search is not None:
            self._gdtf_btn_search.set_sensitive(not event.active)
        if self._gdtf_btn_dl_all is not None:
            self._gdtf_btn_dl_all.set_sensitive(
                not event.active and bool(self._gdtf_share_suggestions)
            )
        if not event.active:
            self._rebuild_gdtf_rows()

    def _on_gdtf_share_search_clicked(self, *_args: object) -> None:
        if self._app is None or self._imported is None or self._gdtf_share_busy:
            return
        client = self._app.core.gdtf_share
        if not client.is_authenticated():
            from olc.gtk3.gdtf_share_dialog import (  # pylint: disable=import-outside-toplevel
                GdtfShareDialog,
            )

            dlg = GdtfShareDialog(self, self._app)
            dlg.run()
            dlg.destroy()
            if not client.is_authenticated():
                return

        core = self._app.core
        imported = self._imported

        def _worker() -> None:
            try:
                found = core.action_registry.execute(
                    "gdtf_share.resolve_import_matches", imported, False
                )
                if isinstance(found, dict):
                    GLib.idle_add(self._set_gdtf_suggestions, found)
            except Exception:  # pylint: disable=broad-exception-caught
                pass  # ProgressReporter already emitted error event

        threading.Thread(target=_worker, daemon=True).start()

    def _set_gdtf_suggestions(self, found: dict[int, list[GdtfShareEntry]]) -> bool:
        if self._destroyed:
            return False
        self._gdtf_share_suggestions = found
        self._rebuild_gdtf_rows()
        return False

    def _on_gdtf_share_download_one(
        self, _btn: Gtk.Button, _pers_id: int, entry: GdtfShareEntry
    ) -> None:
        self._start_gdtf_downloads([entry])

    def _on_gdtf_share_download_all_clicked(self, *_args: object) -> None:
        matches = self._data.get("gdtf_matches") or {}
        entries: list[GdtfShareEntry] = []
        seen_rids: set[int] = set()
        for pid, cands in self._gdtf_share_suggestions.items():
            if not cands:
                continue
            status = str(matches.get(pid, {}).get("status", ""))
            if status in ("compatible", "warning"):
                continue
            top = cands[0]
            if top.rid not in seen_rids:
                seen_rids.add(top.rid)
                entries.append(top)
        if entries:
            self._start_gdtf_downloads(entries)

    def _start_gdtf_downloads(self, entries: list[GdtfShareEntry]) -> None:
        if self._app is None or self._gdtf_share_busy:
            return
        core = self._app.core
        imported = self._imported

        def _worker() -> None:
            try:
                core.action_registry.execute(
                    "gdtf_share.download_and_import_batch",
                    entries,
                    imported,
                    None,
                    GDTF_SHARE_IMPORT_TASK_ID,
                )
            except Exception:  # pylint: disable=broad-exception-caught
                pass  # ProgressReporter already emitted error event

        threading.Thread(target=_worker, daemon=True).start()

    def _on_use_gdtf_toggled(self, widget: Gtk.CheckButton) -> None:
        active = widget.get_active()
        self.actions["use_gdtf_matches"] = active
        for combo in self._gdtf_combos:
            combo.set_sensitive(active)

    def _on_gdtf_override_changed(self, widget: Gtk.ComboBoxText, pers_id: int) -> None:
        self.actions.setdefault("gdtf_overrides", {})[pers_id] = (
            "eos" if widget.get_active() == 1 else "auto"
        )
