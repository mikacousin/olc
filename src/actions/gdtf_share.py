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
from olc.devices.fixture import FixtureDefinition, save_user_fixture
from olc.devices.gdtf_share import (
    GdtfShareEntry,
    GdtfUpdateCandidate,
    find_local_gdtf_updates,
)

GDTF_SHARE_IMPORT_TASK_ID = "gdtf_share.import"
GDTF_SHARE_UPDATE_TASK_ID = "gdtf_share.update"


def _stamp_gdtf_share_metadata(
    defn: Any,  # noqa: ANN401
    entry: Optional[GdtfShareEntry],
    rid: int,
) -> None:
    """Persist GDTF Share revision metadata onto an imported FixtureDefinition."""
    if not isinstance(defn, FixtureDefinition):
        return
    defn.gdtf_rid = int(rid)
    if entry is not None:
        if entry.last_modified > 0:
            defn.gdtf_revision_date = int(entry.last_modified)
        if entry.revision:
            defn.gdtf_revision_text = entry.revision
    save_user_fixture(defn)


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
        _stamp_gdtf_share_metadata(defn, self.entry, self.rid)
        self.app.emit("gdtf_share.fixture_imported", self.rid, str(gdtf_path))
        return defn


class GdtfShareDownloadBatchAction(Action):
    """Download, import, and rematch a batch of GDTF Share entries with progress."""

    name = "gdtf_share.download_and_import_batch"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.entries: list[GdtfShareEntry] = []
        self.imported: Any = None
        self.dest_dir: Optional[Path] = None
        self.task_id: str = GDTF_SHARE_IMPORT_TASK_ID

    def configure(
        self,
        entries: list[GdtfShareEntry],
        imported: Any = None,  # noqa: ANN401
        dest_dir: Optional[str | Path] = None,
        task_id: str = GDTF_SHARE_IMPORT_TASK_ID,
    ) -> None:
        self.entries = list(entries)
        self.imported = imported
        self.dest_dir = Path(dest_dir) if dest_dir is not None else None
        self.task_id = str(task_id or GDTF_SHARE_IMPORT_TASK_ID)

    def execute(self) -> int:
        if not self.entries:
            return 0
        total = len(self.entries)
        downloaded: list[tuple[int, str, str]] = []
        imported_count = 0

        with self.app.progress.start(self.task_id) as prog:
            for idx, entry in enumerate(self.entries):
                if prog.is_cancelled:
                    prog.cancel("GDTF download cancelled.")
                    return imported_count
                label = f"{entry.manufacturer} {entry.fixture}".strip() or (
                    f"rid {entry.rid}"
                )
                prog.update(
                    idx,
                    total,
                    f"Downloading {idx + 1}/{total}: {label}…",
                    phase="downloading",
                    range_start=0.0,
                    range_end=0.70,
                )
                gpath = self.app.gdtf_share.download(
                    entry.rid, dest_dir=self.dest_dir, entry=entry
                )
                downloaded.append((entry.rid, str(gpath), label))
                prog.update(
                    idx + 1,
                    total,
                    f"Downloaded {idx + 1}/{total}: {label}",
                    phase="downloading",
                    range_start=0.0,
                    range_end=0.70,
                )

            for idx, (rid, gpath, label) in enumerate(downloaded):
                if prog.is_cancelled:
                    prog.cancel("GDTF import cancelled.")
                    return imported_count
                prog.update(
                    idx,
                    total,
                    f"Importing {idx + 1}/{total}: {label}…",
                    phase="importing",
                    range_start=0.70,
                    range_end=0.95,
                )
                defn = self.app.action_registry.execute("fixture.import_gdtf", gpath)
                entry_obj = next((e for e in self.entries if e.rid == rid), None)
                _stamp_gdtf_share_metadata(defn, entry_obj, rid)
                self.app.emit("gdtf_share.fixture_imported", rid, gpath)
                imported_count += 1
                prog.update(
                    idx + 1,
                    total,
                    f"Imported {idx + 1}/{total}: {label}",
                    phase="importing",
                    range_start=0.70,
                    range_end=0.95,
                )

            if imported_count > 0 and self.imported is not None:
                prog.update(
                    0,
                    1,
                    "Updating Eos/GDTF matches…",
                    phase="rematching",
                    range_start=0.95,
                    range_end=1.0,
                )
                if hasattr(self.imported, "rematch_gdtf_personalities"):
                    self.imported.rematch_gdtf_personalities(
                        self.app.lightshow.fixture_library
                    )

            prog.finish(
                f"Imported {imported_count} GDTF profile(s) and updated matches."
            )
        return imported_count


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
        with self.app.progress.start(
            GDTF_SHARE_IMPORT_TASK_ID,
            message="Searching GDTF Share for missing fixtures…",
            phase="searching",
        ) as prog:
            suggestions = suggest_gdtf_share_for_matches(
                gdtf_matches,
                self.app.gdtf_share,
                force_refresh=self.force_refresh,
            )
            msg = (
                f"Found GDTF Share candidates for {len(suggestions)} personality(ies)."
                if suggestions
                else "No matching GDTF Share profiles found."
            )
            prog.finish(msg)

        if self.auto_download and suggestions:
            unique_entries: list[GdtfShareEntry] = []
            seen_rids: set[int] = set()
            for entries in suggestions.values():
                if not entries:
                    continue
                top = entries[0]
                if top.rid not in seen_rids:
                    seen_rids.add(top.rid)
                    unique_entries.append(top)
            if unique_entries:
                self.app.action_registry.execute(
                    "gdtf_share.download_and_import_batch",
                    unique_entries,
                    self.imported,
                    self.dest_dir,
                    GDTF_SHARE_IMPORT_TASK_ID,
                )
        return suggestions


class GdtfShareCheckUpdatesAction(Action):
    """Check GDTF Share for newer revisions of locally installed GDTF fixtures."""

    name = "gdtf_share.check_updates"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.force_refresh: bool = True
        self.official_only: bool = True

    def configure(
        self,
        force_refresh: bool = True,
        official_only: bool = True,
    ) -> None:
        self.force_refresh = bool(force_refresh)
        self.official_only = bool(official_only)

    def execute(self) -> list[GdtfUpdateCandidate]:
        with self.app.progress.start(
            GDTF_SHARE_UPDATE_TASK_ID,
            message="Checking GDTF Share for updates…",
            phase="searching",
        ) as prog:
            catalog = self.app.gdtf_share.get_catalog(force_refresh=self.force_refresh)
            updates = find_local_gdtf_updates(
                self.app.lightshow.fixture_library,
                catalog,
                patch=self.app.lightshow.patch,
                official_only=self.official_only,
            )
            msg = (
                f"Found {len(updates)} GDTF update(s) available."
                if updates
                else "All local GDTF fixtures are up to date."
            )
            prog.finish(msg)
        return updates


class GdtfShareApplyUpdatesAction(Action):
    """Download and apply selected GDTF Share updates with agnostic progress."""

    name = "gdtf_share.apply_updates"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.candidates: list[GdtfUpdateCandidate] = []
        self.dest_dir: Optional[Path] = None

    def configure(
        self,
        candidates: list[GdtfUpdateCandidate],
        dest_dir: Optional[str | Path] = None,
    ) -> None:
        self.candidates = list(candidates)
        self.dest_dir = Path(dest_dir) if dest_dir is not None else None

    def execute(self) -> int:
        if not self.candidates:
            return 0
        entries = [c.remote_entry for c in self.candidates]
        updated_raw = self.app.action_registry.execute(
            "gdtf_share.download_and_import_batch",
            entries,
            None,
            self.dest_dir,
            GDTF_SHARE_UPDATE_TASK_ID,
        )
        updated = int(updated_raw) if isinstance(updated_raw, int) else 0
        if updated > 0 and hasattr(self.app, "publish_patch"):
            self.app.publish_patch()
        return updated
