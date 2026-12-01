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
"""Offline, isolated tests for GDTF Share integration in Eos/ASCII imports.

No real GDTF Share account and no outbound network requests are ever used.
"""

from __future__ import annotations

import email.message
import io
import json
import urllib.error
import urllib.parse
import urllib.request
import urllib.response
from pathlib import Path
from typing import Any
from unittest.mock import MagicMock

import pytest

from olc.actions import register_all_actions
from olc.actions.gdtf_share import GDTF_SHARE_IMPORT_TASK_ID
from olc.core.app import CoreApplication
from olc.core.progress import TASK_PROGRESS_EVENT, ProgressEvent
from olc.devices.gdtf_share import (
    ENV_PASSWORD,
    ENV_USER,
    GdtfShareClient,
    GdtfShareCredentialStore,
    GdtfShareEntry,
    GdtfShareMode,
)
from olc.files.ascii.gdtf_matcher import (
    find_gdtf_share_candidates,
    suggest_gdtf_share_for_matches,
)
from olc.files.import_file import FileType, ImportFile

SAMPLE_GDTF = Path(__file__).parent / "data" / "sample_moving_head_gobos.gdtf"


@pytest.fixture(autouse=True)
def _isolate_env(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """Guarantee zero access to real host credentials or caches."""
    monkeypatch.delenv(ENV_USER, raising=False)
    monkeypatch.delenv(ENV_PASSWORD, raising=False)
    monkeypatch.delenv("DBUS_SESSION_BUS_ADDRESS", raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg_config"))
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path / "xdg_cache"))


class _FakeShareHandler(urllib.request.BaseHandler):
    def __init__(self, catalog: list[dict[str, Any]], gdtf_bytes: bytes) -> None:
        self.catalog = catalog
        self.gdtf_bytes = gdtf_bytes
        self.calls: list[str] = []

    def http_open(self, req: urllib.request.Request) -> urllib.response.addinfourl:
        path = urllib.parse.urlparse(req.full_url).path
        self.calls.append(path)
        hdrs = email.message.Message()
        if path.endswith("/login.php"):
            hdrs["Content-Type"] = "application/json"
            hdrs["Set-Cookie"] = "PHPSESSID=test-sess; Path=/"
            return urllib.response.addinfourl(
                io.BytesIO(b'{"result": true}'), hdrs, req.full_url, code=200
            )
        if path.endswith("/getList.php"):
            hdrs["Content-Type"] = "application/json"
            return urllib.response.addinfourl(
                io.BytesIO(json.dumps(self.catalog).encode("utf-8")),
                hdrs,
                req.full_url,
                code=200,
            )
        if path.endswith("/downloadFile.php"):
            hdrs["Content-Type"] = "application/octet-stream"
            return urllib.response.addinfourl(
                io.BytesIO(self.gdtf_bytes), hdrs, req.full_url, code=200
            )
        raise urllib.error.HTTPError(
            req.full_url, 404, "Not Found", hdrs, io.BytesIO(b"")
        )


def _make_offline_client(
    tmp_path: Path, catalog: list[dict[str, Any]]
) -> tuple[GdtfShareClient, _FakeShareHandler]:
    handler = _FakeShareHandler(catalog, SAMPLE_GDTF.read_bytes())
    store = GdtfShareCredentialStore(
        config_dir=tmp_path / "cfg",
        allow_system_keyring=False,
    )
    client = GdtfShareClient(
        base_url="http://mock-gdtf-share.invalid/apis/public",
        credential_store=store,
        cache_dir=tmp_path / "cache",
    )
    opener = urllib.request.OpenerDirector()
    opener.add_handler(
        urllib.request.HTTPCookieProcessor(client._cookie_jar)  # pylint: disable=protected-access
    )
    opener.add_handler(handler)
    client._opener = opener  # pylint: disable=protected-access
    return client, handler


def test_find_gdtf_share_candidates_ranking_and_footprint() -> None:
    """Footprint match and official manufacturer uploads rank highest."""
    entries = [
        GdtfShareEntry(
            rid=1,
            manufacturer="OtherBrand",
            fixture="Robin T1 Profile",
            uploader="Manuf.",
            version="1.2",
            modes=(GdtfShareMode("Mode 1", 49),),
        ),
        GdtfShareEntry(
            rid=2,
            manufacturer="Robe Lighting",
            fixture="Robin T1 Profile",
            uploader="User",
            version="1.1",
            modes=(GdtfShareMode("Mode 1", 49),),
        ),
        GdtfShareEntry(
            rid=3,
            manufacturer="Robe Lighting",
            fixture="Robin T1 Profile",
            uploader="Manuf.",
            version="1.2",
            modes=(GdtfShareMode("WrongFp", 20),),
        ),
        GdtfShareEntry(
            rid=4,
            manufacturer="Robe Lighting",
            fixture="Robin T1 Profile",
            uploader="Manuf.",
            version="1.2",
            modes=(GdtfShareMode("Mode 1", 49),),
        ),
    ]

    cands = find_gdtf_share_candidates("Robe", "Robin T1 Profile", 49, entries)
    # OtherBrand rejected; rid 4 (fp=49 + Manuf.) > rid 2 (fp=49 + User) > rid 3 (fp=20)
    assert [c.rid for c in cands] == [4, 2, 3]


def test_suggest_gdtf_share_silent_when_offline(tmp_path: Path) -> None:
    """Unauthenticated client makes zero HTTP calls and returns {}."""
    client, handler = _make_offline_client(tmp_path, [])
    matches = {
        1: {
            "pers_id": 1,
            "eos_manufacturer": "OpenLighting",
            "eos_model": "Test Spot Dual Gobo",
            "eos_footprint": 7,
            "status": "no_candidate",
        }
    }
    assert suggest_gdtf_share_for_matches(matches, client) == {}
    assert handler.calls == []


def test_ascii_import_resolve_missing_and_rematch_end_to_end(tmp_path: Path) -> None:
    """Eos ASCII personality without local GDTF resolves via GDTF Share & rematches."""
    asc_file = tmp_path / "show.asc"
    asc_file.write_text(
        "\n".join(
            [
                "IDENT 3:0",
                "MANUFACTURER ETC",
                "CONSOLE Eos",
                "$ParamType 1 2 Pan",
                "$ParamType 2 2 Tilt",
                "$ParamType 3 1 Intens",
                "$ParamType 4 4 Gobo_Select",
                "$ParamType 5 4 Gobo_Select_2",
                "$Personality 1",
                "$$Manuf OpenLighting",
                "$$Model Test Spot Dual Gobo",
                "$$Footprint 7",
                "$$PersChan 1 2 1 2 32768",
                "$$PersChan 2 2 3 4 32768",
                "$$PersChan 3 1 5 0 0",
                "$$PersChan 4 1 6 0 0",
                "$$PersChan 5 1 7 0 0",
                "$Patch 1 1 1 1",
                "ENDDATA",
            ]
        ),
        encoding="utf-8",
    )

    catalog = [
        {
            "rid": 505,
            "manufacturer": "OpenLighting",
            "fixture": "Test Spot Dual Gobo",
            "revision": "Official 1.2",
            "uploader": "Manuf.",
            "rating": 5.0,
            "version": "1.2",
            "modes": [{"name": "Standard", "dmxfootprint": 7}],
        }
    ]

    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app = CoreApplication(settings)
    register_all_actions(app.action_registry)
    client, _handler = _make_offline_client(tmp_path, catalog)
    app.gdtf_share = client
    client.login("test-user", "test-pass", remember=False)

    # 1. Parse ASCII show before GDTF is in local library -> NO_CANDIDATE
    imported = ImportFile(
        app.lightshow, asc_file, FileType.ASCII, settings=settings, importation=True
    )
    imported.parse_sync(auto_import=False)
    matches = imported.data.data.get("gdtf_matches") or {}
    assert 1 in matches
    assert matches[1]["status"] == "no_candidate"

    # 2. Resolve missing via headless Core action (auto_download=True)
    progress_events: list[ProgressEvent] = []
    app.subscribe(TASK_PROGRESS_EVENT, progress_events.append)

    raw_sugg = app.action_registry.execute(
        "gdtf_share.resolve_import_matches",
        imported,
        True,
        False,
        str(tmp_path / "dl"),
    )
    assert isinstance(raw_sugg, dict)
    assert 1 in raw_sugg

    # Verify agnostic progress events were emitted across all phases
    phases = [
        e.phase for e in progress_events if e.task_id == GDTF_SHARE_IMPORT_TASK_ID
    ]
    assert "searching" in phases
    assert "downloading" in phases
    assert "importing" in phases
    assert "rematching" in phases
    assert progress_events[-1].active is False
    assert progress_events[-1].phase == "done"

    # 3. Match summary is updated in-place to compatible/warning with gobos
    updated_match = imported.data.data["gdtf_matches"][1]
    assert updated_match["status"] in ("compatible", "warning")
    assert updated_match["gdtf_model"] == "Test Spot Dual Gobo"

    # 4. Completing the import enriches the patched device with gdtf_id
    imported.do_import()
    dev = app.lightshow.patch.devices.get(1)
    assert dev is not None
    assert dev.gdtf_id == "22222222-3333-4444-5555-666666666666"
