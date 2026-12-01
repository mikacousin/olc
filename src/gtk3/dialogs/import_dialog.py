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

from olc.devices.gdtf_share import GdtfShareEntry  # noqa: E402
from olc.files.ascii.gdtf_matcher import suggest_gdtf_share_for_matches  # noqa: E402
from olc.files.import_types import Action  # noqa: E402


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
        self._gdtf_share_status: Gtk.Label | None = None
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
            lbl_share = Gtk.Label(label="", xalign=0.0)
            lbl_share.get_style_context().add_class("dim-label")
            self._gdtf_share_status = lbl_share
            box.add(lbl_share)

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

    def _set_gdtf_share_busy(self, busy: bool, msg: str = "") -> None:
        self._gdtf_share_busy = busy
        if self._gdtf_share_status is not None and msg:
            self._gdtf_share_status.set_text(msg)
        if self._gdtf_btn_search is not None:
            self._gdtf_btn_search.set_sensitive(not busy)
        if self._gdtf_btn_dl_all is not None:
            self._gdtf_btn_dl_all.set_sensitive(
                not busy and bool(self._gdtf_share_suggestions)
            )

    def _on_gdtf_share_search_clicked(self, *_args: object) -> None:
        if self._app is None or self._gdtf_share_busy:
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

        self._set_gdtf_share_busy(True, _("Searching GDTF Share for missing fixtures…"))
        matches_snapshot = dict(self._data.get("gdtf_matches") or {})

        def _worker() -> None:
            try:
                found = suggest_gdtf_share_for_matches(matches_snapshot, client)
                GLib.idle_add(self._on_gdtf_share_search_done, found, None)
            except Exception as err:  # pylint: disable=broad-exception-caught
                GLib.idle_add(self._on_gdtf_share_search_done, {}, err)

        threading.Thread(target=_worker, daemon=True).start()

    def _on_gdtf_share_search_done(
        self,
        found: dict[int, list[GdtfShareEntry]],
        err: Exception | None,
    ) -> bool:
        if self._destroyed:
            return False
        if err is not None:
            self._set_gdtf_share_busy(False, str(err))
            return False
        self._gdtf_share_suggestions = found
        msg = (
            _("Found GDTF Share candidates for {count} personality(ies).").format(
                count=len(found)
            )
            if found
            else _("No matching GDTF Share profiles found.")
        )
        self._set_gdtf_share_busy(False, msg)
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
        client = self._app.core.gdtf_share
        self._set_gdtf_share_busy(
            True,
            _("Downloading {count} GDTF profile(s)…").format(count=len(entries)),
        )

        def _worker() -> None:
            paths: list[tuple[int, str]] = []
            try:
                for entry in entries:
                    gpath = client.download(entry.rid, entry=entry)
                    paths.append((entry.rid, str(gpath)))
                GLib.idle_add(self._on_gdtf_downloads_done, paths, None)
            except Exception as err:  # pylint: disable=broad-exception-caught
                GLib.idle_add(self._on_gdtf_downloads_done, paths, err)

        threading.Thread(target=_worker, daemon=True).start()

    def _on_gdtf_downloads_done(
        self, paths: list[tuple[int, str]], err: Exception | None
    ) -> bool:
        if self._destroyed:
            return False
        imported_count = 0
        if self._app is not None:
            for rid, gpath in paths:
                try:
                    self._app.core.action_registry.execute("fixture.import_gdtf", gpath)
                    self._app.core.emit("gdtf_share.fixture_imported", rid, gpath)
                    imported_count += 1
                except Exception as imp_err:  # pylint: disable=broad-exception-caught
                    err = err or imp_err
            if imported_count > 0 and self._imported is not None:
                self._imported.rematch_gdtf_personalities(
                    self._app.core.lightshow.fixture_library
                )
        msg = (
            str(err)
            if err is not None
            else _("Imported {count} GDTF profile(s) and updated matches.").format(
                count=imported_count
            )
        )
        self._set_gdtf_share_busy(False, msg)
        self._rebuild_gdtf_rows()
        return False

    def _on_use_gdtf_toggled(self, widget: Gtk.CheckButton) -> None:
        active = widget.get_active()
        self.actions["use_gdtf_matches"] = active
        for combo in self._gdtf_combos:
            combo.set_sensitive(active)

    def _on_gdtf_override_changed(self, widget: Gtk.ComboBoxText, pers_id: int) -> None:
        self.actions.setdefault("gdtf_overrides", {})[pers_id] = (
            "eos" if widget.get_active() == 1 else "auto"
        )
