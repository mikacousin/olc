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
"""Headless Core actions for authenticating and downloading from GDTF Share."""

from __future__ import annotations

import typing
from pathlib import Path
from typing import Any, Optional

from olc.core.action import Action
from olc.devices.gdtf_share import GdtfShareEntry

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication
    from olc.devices.fixture import FixtureDefinition


class GdtfShareLoginAction(Action):
    """Authenticate against GDTF Share and store session/credentials."""

    name = "gdtf_share.login"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.user: str = ""
        self.password: str = ""
        self.remember: bool = False

    def configure(
        self,
        user: str,
        password: str,
        remember: bool = False,
    ) -> None:
        self.user = str(user)
        self.password = str(password)
        self.remember = bool(remember)

    def execute(self) -> str:
        backend = self.app.gdtf_share.login(
            self.user, self.password, remember=self.remember
        )
        self.app.emit("gdtf_share.auth_changed", True, backend)
        return backend


class GdtfShareLogoutAction(Action):
    """Clear GDTF Share session cookies and saved credentials."""

    name = "gdtf_share.logout"
    can_undo = False

    def execute(self) -> None:
        self.app.gdtf_share.logout()
        self.app.emit("gdtf_share.auth_changed", False, "")


class GdtfShareRefreshCatalogAction(Action):
    """Fetch (or read cached) GDTF Share catalog."""

    name = "gdtf_share.refresh_catalog"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.force: bool = False

    def configure(self, force: bool = False) -> None:
        self.force = bool(force)

    def execute(self) -> list[GdtfShareEntry]:
        entries = self.app.gdtf_share.get_catalog(force_refresh=self.force)
        self.app.emit("gdtf_share.catalog_updated", len(entries))
        return entries


class GdtfShareSearchAction(Action):
    """Search the cached GDTF Share catalog."""

    name = "gdtf_share.search"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.query: str = ""
        self.manufacturer: Optional[str] = None
        self.footprint: Optional[int] = None
        self.official_only: bool = False
        self.limit: int = 200
        self.force_refresh: bool = False

    def configure(  # pylint: disable=too-many-arguments,too-many-positional-arguments
        self,
        query: str = "",
        manufacturer: Optional[str] = None,
        footprint: Optional[int] = None,
        official_only: bool = False,
        limit: int = 200,
        force_refresh: bool = False,
    ) -> None:
        self.query = str(query)
        self.manufacturer = manufacturer
        self.footprint = int(footprint) if footprint is not None else None
        self.official_only = bool(official_only)
        self.limit = int(limit)
        self.force_refresh = bool(force_refresh)

    def execute(self) -> list[GdtfShareEntry]:
        return self.app.gdtf_share.search(
            self.query,
            manufacturer=self.manufacturer,
            footprint=self.footprint,
            official_only=self.official_only,
            limit=self.limit,
            force_refresh=self.force_refresh,
        )


class GdtfShareDownloadAndImportAction(Action):
    """Download a GDTF revision by rid and import it into the fixture library."""

    name = "gdtf_share.download_and_import"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.rid: int = 0
        self.entry: Optional[GdtfShareEntry] = None
        self.dest_dir: Optional[Path] = None

    def configure(
        self,
        rid: int,
        entry: Optional[GdtfShareEntry] = None,
        dest_dir: Optional[str | Path] = None,
    ) -> None:
        self.rid = int(rid)
        self.entry = entry
        self.dest_dir = Path(dest_dir) if dest_dir is not None else None

    def execute(self) -> Optional[FixtureDefinition]:
        gdtf_path = self.app.gdtf_share.download(
            self.rid, dest_dir=self.dest_dir, entry=self.entry
        )
        defn: Any = self.app.action_registry.execute(
            "fixture.import_gdtf", str(gdtf_path)
        )
        self.app.emit("gdtf_share.fixture_imported", self.rid, str(gdtf_path))
        return defn


class GdtfShareResolveImportAction(Action):
    """Suggest (and optionally download/import) GDTF Share profiles for an import."""

    name = "gdtf_share.resolve_import_matches"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.imported: Any = None
        self.auto_download: bool = False
        self.force_refresh: bool = False
        self.dest_dir: Optional[Path] = None

    def configure(
        self,
        imported: Any,  # noqa: ANN401
        auto_download: bool = False,
        force_refresh: bool = False,
        dest_dir: Optional[str | Path] = None,
    ) -> None:
        self.imported = imported
        self.auto_download = bool(auto_download)
        self.force_refresh = bool(force_refresh)
        self.dest_dir = Path(dest_dir) if dest_dir is not None else None

    def execute(self) -> dict[int, list[GdtfShareEntry]]:
        from olc.files.ascii.gdtf_matcher import (  # pylint: disable=import-outside-toplevel
            suggest_gdtf_share_for_matches,
        )

        if self.imported is None:
            return {}
        gdtf_matches = self.imported.data.data.get("gdtf_matches") or {}
        suggestions = suggest_gdtf_share_for_matches(
            gdtf_matches,
            self.app.gdtf_share,
            force_refresh=self.force_refresh,
        )
        if self.auto_download and suggestions:
            downloaded_rids: set[int] = set()
            for entries in suggestions.values():
                if not entries:
                    continue
                top = entries[0]
                if top.rid in downloaded_rids:
                    continue
                downloaded_rids.add(top.rid)
                self.app.action_registry.execute(
                    "gdtf_share.download_and_import",
                    top.rid,
                    top,
                    self.dest_dir,
                )
            if downloaded_rids and hasattr(self.imported, "rematch_gdtf_personalities"):
                self.imported.rematch_gdtf_personalities(
                    self.app.lightshow.fixture_library
                )
        return suggestions
