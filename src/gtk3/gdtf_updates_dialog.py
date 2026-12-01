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
"""GTK3 dialog to check and apply GDTF Share updates for local fixtures."""

from __future__ import annotations

import datetime
import threading
import typing
from gettext import gettext as _
from typing import Callable, Optional

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk, Pango  # noqa: E402

from olc.actions.gdtf_share import GDTF_SHARE_UPDATE_TASK_ID  # noqa: E402
from olc.core.progress import ProgressEvent  # noqa: E402
from olc.devices.gdtf_share import GdtfUpdateCandidate  # noqa: E402
from olc.gtk3.progress_bar import TaskProgressBar  # noqa: E402

if typing.TYPE_CHECKING:
    from olc.gtk3.application import Application

COL_SELECTED = 0
COL_MANUFACTURER = 1
COL_MODEL = 2
COL_LOCAL_REV = 3
COL_REMOTE_REV = 4
COL_GDTF_VER = 5
COL_STATUS = 6
COL_INDEX = 7


def _format_rev(text: str, ts: int) -> str:
    date_str = ""
    if ts > 0:
        date_str = datetime.datetime.fromtimestamp(
            ts, tz=datetime.timezone.utc
        ).strftime("%Y-%m-%d")
    if text and date_str:
        return f"{text} ({date_str})"
    return text or date_str or "—"


class GdtfUpdatesDialog(Gtk.Dialog):  # pylint: disable=too-many-instance-attributes
    """Modal dialog showing available GDTF Share updates for local fixtures."""

    def __init__(
        self,
        parent: Optional[Gtk.Window],
        app: Application,
        on_updated: Optional[Callable[[], None]] = None,
    ) -> None:
        super().__init__(
            title=_("Check GDTF Updates"),
            transient_for=parent,
            modal=True,
            destroy_with_parent=True,
        )
        self.app = app
        self.core = app.core
        self._on_updated = on_updated
        self._candidates: list[GdtfUpdateCandidate] = []
        self._busy = False
        self._destroyed = False

        self.set_default_size(900, 520)
        self.add_button(_("Close"), Gtk.ResponseType.CLOSE)
        self.btn_update = Gtk.Button(label=_("Update Selected"))
        self.btn_update.set_sensitive(False)
        self.btn_update.connect("clicked", self._on_update_clicked)
        self.get_action_area().pack_end(self.btn_update, False, False, 0)

        content = self.get_content_area()
        content.set_spacing(6)
        content.set_margin_start(10)
        content.set_margin_end(10)
        content.set_margin_top(8)
        content.set_margin_bottom(6)

        top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.chk_official = Gtk.CheckButton(label=_("Manufacturer official only"))
        self.chk_official.set_active(True)
        top.pack_start(self.chk_official, True, True, 0)

        self.btn_recheck = Gtk.Button(label=_("Recheck"))
        self.btn_recheck.connect("clicked", self._on_recheck_clicked)
        top.pack_end(self.btn_recheck, False, False, 0)
        content.pack_start(top, False, False, 0)

        content.pack_start(self._build_table(), True, True, 0)

        self.progress_widget = TaskProgressBar(
            self.core,
            task_id=GDTF_SHARE_UPDATE_TASK_ID,
            on_event=self._on_progress_event,
        )
        content.pack_start(self.progress_widget, False, False, 0)

        self.connect("destroy", self._on_destroy)
        self.show_all()

        self._ensure_auth_and_check(force_refresh=True)

    def _build_table(self) -> Gtk.ScrolledWindow:
        self.store = Gtk.ListStore(bool, str, str, str, str, str, str, int)
        self.tree = Gtk.TreeView(model=self.store)
        self.tree.set_headers_clickable(True)

        toggle = Gtk.CellRendererToggle()
        toggle.connect("toggled", self._on_row_toggled)
        col_sel = Gtk.TreeViewColumn(title="")
        col_sel.pack_start(toggle, False)
        col_sel.add_attribute(toggle, "active", COL_SELECTED)
        self.tree.append_column(col_sel)

        cols = [
            (_("Manufacturer"), COL_MANUFACTURER, 130),
            (_("Model"), COL_MODEL, 160),
            (_("Local Revision"), COL_LOCAL_REV, 160),
            (_("New Revision"), COL_REMOTE_REV, 160),
            (_("GDTF"), COL_GDTF_VER, 55),
            (_("Status"), COL_STATUS, 140),
        ]
        for title, col_idx, min_w in cols:
            renderer = Gtk.CellRendererText()
            renderer.set_property("ellipsize", Pango.EllipsizeMode.END)
            column = Gtk.TreeViewColumn(title=title)
            column.pack_start(renderer, True)
            column.add_attribute(renderer, "text", col_idx)
            column.set_resizable(True)
            column.set_min_width(min_w)
            column.set_sort_column_id(col_idx)
            self.tree.append_column(column)

        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        scroll.add(self.tree)
        return scroll

    def _on_destroy(self, *_args: object) -> None:
        self._destroyed = True

    def _on_progress_event(self, event: ProgressEvent) -> None:
        if self._destroyed:
            return
        self._busy = event.active
        self.btn_recheck.set_sensitive(not event.active)
        self.chk_official.set_sensitive(not event.active)
        self._update_button_sensitivity()

    def _update_button_sensitivity(self) -> None:
        if self._busy:
            self.btn_update.set_sensitive(False)
            return
        has_checked = any(bool(row[COL_SELECTED]) for row in self.store)
        self.btn_update.set_sensitive(has_checked)

    def _on_row_toggled(self, _cell: Gtk.CellRendererToggle, path: str) -> None:
        if self._busy:
            return
        self.store[path][COL_SELECTED] = not self.store[path][COL_SELECTED]
        self._update_button_sensitivity()

    def _ensure_auth_and_check(self, *, force_refresh: bool) -> None:
        client = self.core.gdtf_share
        if not client.is_authenticated():
            from olc.gtk3.gdtf_share_dialog import (  # pylint: disable=import-outside-toplevel
                GdtfShareDialog,
            )

            dlg = GdtfShareDialog(self, self.app)
            dlg.run()
            dlg.destroy()
            if not client.is_authenticated():
                self.progress_widget.label.set_text(
                    _("Sign in to GDTF Share to check for fixture updates.")
                )
                return

        official_only = self.chk_official.get_active()
        core = self.core

        def _worker() -> None:
            try:
                raw = core.action_registry.execute(
                    "gdtf_share.check_updates", force_refresh, official_only
                )
                found = (
                    [c for c in raw if isinstance(c, GdtfUpdateCandidate)]
                    if isinstance(raw, list)
                    else []
                )
                GLib.idle_add(self._populate_candidates, found)
            except Exception:  # pylint: disable=broad-exception-caught
                pass  # ProgressReporter already emitted error event

        threading.Thread(target=_worker, daemon=True).start()

    def _populate_candidates(self, candidates: list[GdtfUpdateCandidate]) -> bool:
        if self._destroyed:
            return False
        self._candidates = candidates
        self.store.clear()
        for idx, cand in enumerate(candidates):
            if cand.used_in_show > 0 and not cand.footprint_compatible:
                status = _("⚠ Used ({n}), footprint changed").format(
                    n=cand.used_in_show
                )
            elif cand.used_in_show > 0:
                status = _("Used in show ({n})").format(n=cand.used_in_show)
            else:
                status = _("Ready")
            self.store.append(
                [
                    cand.footprint_compatible,
                    cand.local_def.manufacturer,
                    cand.local_def.model,
                    _format_rev(cand.local_revision_text, cand.local_revision_date),
                    _format_rev(
                        cand.remote_entry.revision, cand.remote_entry.last_modified
                    ),
                    cand.remote_entry.version,
                    status,
                    idx,
                ]
            )
        self._update_button_sensitivity()
        return False

    def _on_recheck_clicked(self, *_args: object) -> None:
        if not self._busy:
            self._ensure_auth_and_check(force_refresh=True)

    def _on_update_clicked(self, *_args: object) -> None:
        if self._busy:
            return
        selected = [
            self._candidates[int(row[COL_INDEX])]
            for row in self.store
            if bool(row[COL_SELECTED])
        ]
        if not selected:
            return
        core = self.core

        def _worker() -> None:
            try:
                updated = core.action_registry.execute(
                    "gdtf_share.apply_updates", selected
                )
                GLib.idle_add(
                    self._on_apply_done,
                    int(updated) if isinstance(updated, int) else 0,
                )
            except Exception:  # pylint: disable=broad-exception-caught
                pass  # ProgressReporter already emitted error event

        threading.Thread(target=_worker, daemon=True).start()

    def _on_apply_done(self, updated_count: int) -> bool:
        if self._destroyed:
            return False
        if updated_count > 0 and self._on_updated is not None:
            self._on_updated()
        self._ensure_auth_and_check(force_refresh=False)
        return False
