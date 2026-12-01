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
"""GTK3 browser and downloader dialog for the GDTF Share library."""

from __future__ import annotations

import logging
import threading
import typing
from gettext import gettext as _
from typing import Callable, Optional

from gi.repository import GLib, Gtk, Pango

from olc.devices.fixture import FixtureDefinition
from olc.devices.gdtf_share import GdtfShareEntry, GdtfShareError

if typing.TYPE_CHECKING:
    from olc.gtk3.application import Application

logger = logging.getLogger(__name__)

COL_RID = 0
COL_MANUFACTURER = 1
COL_FIXTURE = 2
COL_REVISION = 3
COL_SOURCE = 4
COL_MODES = 5
COL_VERSION = 6
COL_RATING = 7
COL_SIZE = 8


def _format_size(num_bytes: int) -> str:
    if num_bytes <= 0:
        return ""
    if num_bytes < 1024:
        return f"{num_bytes} B"
    if num_bytes < 1024 * 1024:
        return f"{num_bytes / 1024:.0f} KB"
    return f"{num_bytes / (1024 * 1024):.1f} MB"


class GdtfShareDialog(Gtk.Dialog):  # pylint: disable=too-many-instance-attributes
    """Modal dialog to sign in, browse, and download fixtures from GDTF Share."""

    def __init__(
        self,
        parent: Optional[Gtk.Window],
        app: Application,
        on_imported: Optional[Callable[[FixtureDefinition], None]] = None,
    ) -> None:
        super().__init__(
            title=_("Download from GDTF Share"),
            transient_for=parent,
            modal=True,
            destroy_with_parent=True,
        )
        self.app = app
        self.core = app.core
        self._on_imported = on_imported
        self._entries_by_rid: dict[int, GdtfShareEntry] = {}
        self._busy = False
        self._destroyed = False

        self.set_default_size(940, 620)
        self.add_button(_("Close"), Gtk.ResponseType.CLOSE)
        self.btn_download = Gtk.Button(label=_("Download & Import"))
        self.btn_download.set_sensitive(False)
        self.btn_download.connect("clicked", self._on_download_clicked)
        self.get_action_area().pack_end(self.btn_download, False, False, 0)

        content = self.get_content_area()
        content.set_spacing(6)
        content.set_margin_start(10)
        content.set_margin_end(10)
        content.set_margin_top(8)
        content.set_margin_bottom(6)

        content.pack_start(self._build_account_bar(), False, False, 0)
        content.pack_start(self._build_search_bar(), False, False, 0)
        content.pack_start(self._build_results_view(), True, True, 0)
        content.pack_start(self._build_status_bar(), False, False, 0)

        self.connect("destroy", self._on_destroy)
        self._sync_account_ui()
        self.show_all()

        # Auto-load cached/remote catalog if already signed in
        if self.core.gdtf_share.is_authenticated():
            self._run_catalog_refresh(force=False)

    def _build_account_bar(self) -> Gtk.Frame:
        frame = Gtk.Frame(label=_("GDTF Share Account"))
        box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        box.set_margin_start(8)
        box.set_margin_end(8)
        box.set_margin_top(6)
        box.set_margin_bottom(6)

        self.entry_user = Gtk.Entry()
        self.entry_user.set_placeholder_text(_("Username"))
        self.entry_user.set_width_chars(18)
        box.pack_start(self.entry_user, False, False, 0)

        self.entry_pass = Gtk.Entry()
        self.entry_pass.set_placeholder_text(_("Password"))
        self.entry_pass.set_visibility(False)
        self.entry_pass.set_width_chars(18)
        self.entry_pass.connect("activate", self._on_login_clicked)
        box.pack_start(self.entry_pass, False, False, 0)

        self.chk_remember = Gtk.CheckButton(label=_("Remember"))
        self.chk_remember.set_active(True)
        box.pack_start(self.chk_remember, False, False, 0)

        self.btn_login = Gtk.Button(label=_("Sign In"))
        self.btn_login.connect("clicked", self._on_login_clicked)
        box.pack_start(self.btn_login, False, False, 0)

        self.btn_logout = Gtk.Button(label=_("Sign Out"))
        self.btn_logout.connect("clicked", self._on_logout_clicked)
        box.pack_start(self.btn_logout, False, False, 0)

        self.lbl_backend = Gtk.Label(label="", xalign=1.0)
        self.lbl_backend.get_style_context().add_class("dim-label")
        box.pack_end(self.lbl_backend, True, True, 0)

        frame.add(box)
        return frame

    def _build_search_bar(self) -> Gtk.Box:
        box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)

        self.search_entry = Gtk.SearchEntry()
        self.search_entry.set_placeholder_text(
            _("Search manufacturer, fixture or revision…")
        )
        self.search_entry.connect("search-changed", self._on_filter_changed)
        box.pack_start(self.search_entry, True, True, 0)

        self.chk_official = Gtk.CheckButton(label=_("Manufacturer official only"))
        self.chk_official.connect("toggled", self._on_filter_changed)
        box.pack_start(self.chk_official, False, False, 0)

        self.btn_refresh = Gtk.Button(label=_("Refresh Catalog"))
        self.btn_refresh.connect("clicked", self._on_refresh_clicked)
        box.pack_start(self.btn_refresh, False, False, 0)
        return box

    def _build_results_view(self) -> Gtk.ScrolledWindow:
        self.store = Gtk.ListStore(int, str, str, str, str, str, str, str, str)
        self.tree = Gtk.TreeView(model=self.store)
        self.tree.set_headers_clickable(True)
        self.tree.connect("row-activated", self._on_row_activated)
        self.tree.get_selection().connect("changed", self._on_selection_changed)

        cols = [
            (_("Manufacturer"), COL_MANUFACTURER, 140),
            (_("Fixture"), COL_FIXTURE, 180),
            (_("Revision"), COL_REVISION, 130),
            (_("Source"), COL_SOURCE, 75),
            (_("DMX Modes"), COL_MODES, 190),
            (_("GDTF"), COL_VERSION, 55),
            (_("Rating"), COL_RATING, 55),
            (_("Size"), COL_SIZE, 65),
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

    def _build_status_bar(self) -> Gtk.Box:
        box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.spinner = Gtk.Spinner()
        box.pack_start(self.spinner, False, False, 0)
        self.lbl_status = Gtk.Label(
            label=_("Sign in with your GDTF Share account to browse fixtures."),
            xalign=0.0,
        )
        box.pack_start(self.lbl_status, True, True, 0)
        return box

    def _on_destroy(self, *_args: object) -> None:
        self._destroyed = True

    def _set_busy(self, busy: bool, message: str = "") -> None:
        self._busy = busy
        if busy:
            self.spinner.start()
        else:
            self.spinner.stop()
        if message:
            self.lbl_status.set_text(message)
        self.btn_login.set_sensitive(not busy)
        self.btn_logout.set_sensitive(not busy)
        self.btn_refresh.set_sensitive(not busy)
        self._update_download_sensitivity()

    def _sync_account_ui(self) -> None:
        client = self.core.gdtf_share
        creds = client.credentials.load()
        if creds is not None and not self.entry_user.get_text():
            self.entry_user.set_text(creds[0])
        backend = client.credentials.backend_name()
        signed_in = client.is_authenticated()
        state_txt = _("Connected") if signed_in else _("Signed out")
        self.lbl_backend.set_text(f"{state_txt} ({backend})")
        self.btn_logout.set_sensitive(signed_in and not self._busy)

    def _update_download_sensitivity(self) -> None:
        if self._busy:
            self.btn_download.set_sensitive(False)
            return
        _model, tree_iter = self.tree.get_selection().get_selected()
        self.btn_download.set_sensitive(tree_iter is not None)

    def _on_selection_changed(self, *_args: object) -> None:
        self._update_download_sensitivity()

    def _on_login_clicked(self, *_args: object) -> None:
        user = self.entry_user.get_text().strip()
        password = self.entry_pass.get_text()
        remember = self.chk_remember.get_active()
        if not user or not password:
            self.lbl_status.set_text(_("Please enter username and password."))
            return

        self._set_busy(True, _("Signing in to GDTF Share…"))

        def _worker() -> None:
            try:
                backend = self.core.action_registry.execute(
                    "gdtf_share.login", user, password, remember
                )
                GLib.idle_add(self._on_login_done, backend, None)
            except Exception as err:  # pylint: disable=broad-exception-caught
                GLib.idle_add(self._on_login_done, None, err)

        threading.Thread(target=_worker, daemon=True).start()

    def _on_login_done(self, backend: Optional[str], err: Optional[Exception]) -> bool:
        if self._destroyed:
            return False
        if err is not None:
            self._set_busy(False, str(err))
            self._sync_account_ui()
            return False
        self.entry_pass.set_text("")
        self._set_busy(False, _("Signed in ({backend}).").format(backend=backend))
        self._sync_account_ui()
        self._run_catalog_refresh(force=False)
        return False

    def _on_logout_clicked(self, *_args: object) -> None:
        self.core.action_registry.execute("gdtf_share.logout")
        self.store.clear()
        self._entries_by_rid.clear()
        self.entry_pass.set_text("")
        self._sync_account_ui()
        self.lbl_status.set_text(_("Signed out from GDTF Share."))

    def _on_refresh_clicked(self, *_args: object) -> None:
        self._run_catalog_refresh(force=True)

    def _run_catalog_refresh(self, *, force: bool) -> None:
        self._set_busy(True, _("Loading GDTF Share catalog…"))

        def _worker() -> None:
            try:
                raw_entries = self.core.action_registry.execute(
                    "gdtf_share.refresh_catalog", force
                )
                count = len(raw_entries) if isinstance(raw_entries, list) else 0
                GLib.idle_add(self._on_catalog_loaded, count, None)
            except Exception as err:  # pylint: disable=broad-exception-caught
                GLib.idle_add(self._on_catalog_loaded, 0, err)

        threading.Thread(target=_worker, daemon=True).start()

    def _on_catalog_loaded(self, total: int, err: Optional[Exception]) -> bool:
        if self._destroyed:
            return False
        self._sync_account_ui()
        if err is not None:
            self._set_busy(False, str(err))
            return False
        self._set_busy(
            False,
            _("Catalog ready ({count} revisions).").format(count=total),
        )
        self._populate_filtered()
        return False

    def _on_filter_changed(self, *_args: object) -> None:
        if not self._busy and self.core.gdtf_share.is_authenticated():
            self._populate_filtered()

    def _populate_filtered(self) -> None:
        query = self.search_entry.get_text().strip()
        official_only = self.chk_official.get_active()
        try:
            raw_res = self.core.action_registry.execute(
                "gdtf_share.search",
                query,
                None,
                None,
                official_only,
                250,
                False,
            )
            results: list[GdtfShareEntry] = (
                [e for e in raw_res if isinstance(e, GdtfShareEntry)]
                if isinstance(raw_res, list)
                else []
            )
        except GdtfShareError as err:
            self.lbl_status.set_text(str(err))
            return

        self.store.clear()
        self._entries_by_rid.clear()
        for entry in results:
            self._entries_by_rid[entry.rid] = entry
            src = _("Official") if entry.is_official else (entry.uploader or _("User"))
            rating_str = f"{entry.rating:.1f}" if entry.rating > 0 else ""
            self.store.append(
                [
                    entry.rid,
                    entry.manufacturer,
                    entry.fixture,
                    entry.revision,
                    src,
                    entry.modes_summary(),
                    entry.version,
                    rating_str,
                    _format_size(entry.filesize),
                ]
            )
        self.lbl_status.set_text(
            _("Showing {count} matching revisions.").format(count=len(results))
        )
        self._update_download_sensitivity()

    def _on_row_activated(self, *_args: object) -> None:
        if not self._busy:
            self._on_download_clicked()

    def _on_download_clicked(self, *_args: object) -> None:
        model, tree_iter = self.tree.get_selection().get_selected()
        if tree_iter is None:
            return
        rid = int(model[tree_iter][COL_RID])
        entry = self._entries_by_rid.get(rid)
        label = (
            f"{entry.manufacturer} {entry.fixture}".strip()
            if entry is not None
            else f"rid {rid}"
        )
        self._set_busy(True, _("Downloading {name}…").format(name=label))

        def _worker() -> None:
            try:
                gdtf_path = self.core.gdtf_share.download(rid, entry=entry)
                GLib.idle_add(self._on_download_ready, rid, str(gdtf_path), None)
            except Exception as err:  # pylint: disable=broad-exception-caught
                GLib.idle_add(self._on_download_ready, rid, "", err)

        threading.Thread(target=_worker, daemon=True).start()

    def _on_download_ready(
        self, rid: int, gdtf_path: str, err: Optional[Exception]
    ) -> bool:
        if self._destroyed:
            return False
        if err is not None:
            self._set_busy(False, str(err))
            return False
        try:
            defn = self.core.action_registry.execute("fixture.import_gdtf", gdtf_path)
            self.core.emit("gdtf_share.fixture_imported", rid, gdtf_path)
            if isinstance(defn, FixtureDefinition):
                if self._on_imported is not None:
                    self._on_imported(defn)
                name = defn.full_name
            else:
                name = gdtf_path
            self._set_busy(
                False,
                _("Imported '{name}' into Fixture Library.").format(name=name),
            )
        except Exception as imp_err:  # pylint: disable=broad-exception-caught
            logger.warning(
                "Failed to import downloaded GDTF %s: %s", gdtf_path, imp_err
            )
            self._set_busy(False, str(imp_err))
        return False
