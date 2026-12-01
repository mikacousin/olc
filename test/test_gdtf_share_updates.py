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
"""Offline, isolated tests for checking and applying local GDTF Share updates.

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
import zipfile
from pathlib import Path
from typing import Any
from unittest.mock import MagicMock

import pytest

from olc.actions import register_all_actions
from olc.actions.gdtf_share import GDTF_SHARE_UPDATE_TASK_ID
from olc.core.app import CoreApplication
from olc.core.progress import TASK_PROGRESS_EVENT, ProgressEvent
from olc.devices.channel import ChannelType
from olc.devices.fixture import (
    ChannelDefinition,
    DmxModeDefinition,
    FixtureDefinition,
    FixtureLibrary,
)
from olc.devices.gdtf import read_gdtf_revision_info
from olc.devices.gdtf_share import (
    ENV_PASSWORD,
    ENV_USER,
    GdtfShareClient,
    GdtfShareCredentialStore,
    GdtfShareEntry,
    GdtfShareMode,
    GdtfUpdateCandidate,
    find_local_gdtf_updates,
)

SAMPLE_GDTF = Path(__file__).parent / "data" / "sample_moving_head_gobos.gdtf"


@pytest.fixture(autouse=True)
def _isolate_env(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """Guarantee zero access to real host credentials, fixtures, or caches."""
    monkeypatch.delenv(ENV_USER, raising=False)
    monkeypatch.delenv(ENV_PASSWORD, raising=False)
    monkeypatch.delenv("DBUS_SESSION_BUS_ADDRESS", raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg_config"))
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path / "xdg_cache"))


class _FakeUpdateHandler(urllib.request.BaseHandler):
    def __init__(self, catalog: list[dict[str, Any]], gdtf_bytes: bytes) -> None:
        self.catalog = catalog
        self.gdtf_bytes = gdtf_bytes

    def http_open(self, req: urllib.request.Request) -> urllib.response.addinfourl:
        path = urllib.parse.urlparse(req.full_url).path
        hdrs = email.message.Message()
        if path.endswith("/login.php"):
            hdrs["Content-Type"] = "application/json"
            hdrs["Set-Cookie"] = "PHPSESSID=upd-sess; Path=/"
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
) -> GdtfShareClient:
    handler = _FakeUpdateHandler(catalog, SAMPLE_GDTF.read_bytes())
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
    return client


def test_read_gdtf_revision_info_and_fixture_def_roundtrip(tmp_path: Path) -> None:
    """read_gdtf_revision_info extracts latest ISO date/text; FixtureDef round-trips."""
    gdtf_path = tmp_path / "rev.gdtf"
    xml = """<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Name="Spot">
    <Revisions>
      <Revision Date="2025-01-10T10:00:00" Text="v1.0 Initial"/>
      <Revision Date="2026-06-15T12:30:00" Text="v2.0 Updated"/>
    </Revisions>
  </FixtureType>
</GDTF>"""
    with zipfile.ZipFile(gdtf_path, "w") as zf:
        zf.writestr("description.xml", xml)

    ts, text = read_gdtf_revision_info(gdtf_path)
    assert ts > 1_780_000_000
    assert text == "v2.0 Updated"

    defn = FixtureDefinition(
        manufacturer="Acme",
        model="Spot",
        gdtf_id="aaaa-1111",
        gdtf_rid=42,
        gdtf_revision_date=ts,
        gdtf_revision_text=text,
    )
    restored = FixtureDefinition.from_dict(defn.to_dict())
    assert restored.gdtf_rid == 42
    assert restored.gdtf_revision_date == ts
    assert restored.gdtf_revision_text == "v2.0 Updated"


def test_find_local_gdtf_updates_rid_date_official_and_footprint() -> None:
    """Detects newer revisions by rid/date, filters official_only, checks footprints."""
    lib = FixtureLibrary()
    # 1. Older revision by rid (patched 7ch mode -> footprint mismatch with 9ch)
    f1 = FixtureDefinition(
        manufacturer="OpenLighting",
        model="Spot A",
        dmx_modes=[
            DmxModeDefinition(
                "Std",
                [
                    ChannelDefinition(offset=i, channel_type=ChannelType.GENERIC)
                    for i in range(7)
                ],
            )
        ],
        gdtf_id="uuid-a",
        gdtf_rid=10,
        gdtf_revision_date=1700000000,
        gdtf_revision_text="v1",
    )
    # 2. Already up to date
    f2 = FixtureDefinition(
        manufacturer="OpenLighting",
        model="Spot B",
        gdtf_id="uuid-b",
        gdtf_rid=20,
        gdtf_revision_date=1710000000,
        gdtf_revision_text="v2",
    )
    # 3. Manual import (rid=0) with only a community upload remotely
    f3 = FixtureDefinition(
        manufacturer="OpenLighting",
        model="Spot C",
        gdtf_id="uuid-c",
        gdtf_revision_date=1700000000,
        gdtf_revision_text="v1",
    )
    for f in (f1, f2, f3):
        lib.register(f)

    catalog = [
        GdtfShareEntry(
            rid=15,
            manufacturer="OpenLighting",
            fixture="Spot A",
            revision="v2",
            uploader="Manuf.",
            version="1.2",
            uuid="UUID-A",
            last_modified=1720000000,
            modes=(GdtfShareMode("NewStd", 9),),
        ),
        GdtfShareEntry(
            rid=20,
            manufacturer="OpenLighting",
            fixture="Spot B",
            revision="v2",
            uploader="Manuf.",
            version="1.2",
            uuid="uuid-b",
            last_modified=1710000000,
            modes=(GdtfShareMode("Std", 7),),
        ),
        GdtfShareEntry(
            rid=35,
            manufacturer="OpenLighting",
            fixture="Spot C",
            revision="v2 community",
            uploader="User",
            version="1.2",
            uuid="uuid-c",
            last_modified=1720000000,
            modes=(GdtfShareMode("Std", 7),),
        ),
    ]

    mock_dev = MagicMock()
    mock_dev.manufacturer = "OpenLighting"
    mock_dev.model = "Spot A"
    mock_dev.channels = [object()] * 7
    mock_patch = MagicMock()
    mock_patch.count_devices_using_definition.side_effect = lambda m, mod: (
        2 if mod == "Spot A" else 0
    )
    mock_patch.devices = {1: mock_dev}

    # official_only=True returns only Spot A (Spot B up to date, Spot C community-only)
    official_upds = find_local_gdtf_updates(
        lib, catalog, patch=mock_patch, official_only=True
    )
    assert len(official_upds) == 1
    assert official_upds[0].local_def.model == "Spot A"
    assert official_upds[0].remote_entry.rid == 15
    assert official_upds[0].used_in_show == 2
    assert official_upds[0].footprint_compatible is False

    # official_only=False also includes Spot C
    all_upds = find_local_gdtf_updates(
        lib, catalog, patch=mock_patch, official_only=False
    )
    assert [u.local_def.model for u in all_upds] == ["Spot A", "Spot C"]


def test_core_actions_check_and_apply_updates_with_progress(tmp_path: Path) -> None:
    """Headless check_updates -> apply_updates emits task.progress & stamps rid."""
    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app = CoreApplication(settings)
    register_all_actions(app.action_registry)

    # Register an older local version of sample_moving_head_gobos.gdtf
    old_def = FixtureDefinition(
        manufacturer="OpenLighting",
        model="Test Spot Dual Gobo",
        gdtf_id="22222222-3333-4444-5555-666666666666",
        gdtf_rid=100,
        gdtf_revision_date=1700000000,
        gdtf_revision_text="v1.0",
    )
    app.lightshow.fixture_library.register(old_def)

    catalog = [
        {
            "rid": 250,
            "manufacturer": "OpenLighting",
            "fixture": "Test Spot Dual Gobo",
            "revision": "v2.0 Official",
            "uploader": "Manuf.",
            "rating": 5.0,
            "version": "1.2",
            "uuid": "22222222-3333-4444-5555-666666666666",
            "lastModified": 1750000000,
            "modes": [{"name": "Standard", "dmxfootprint": 7}],
        }
    ]
    client = _make_offline_client(tmp_path, catalog)
    app.gdtf_share = client
    client.login("test-user", "test-pass", remember=False)

    events: list[ProgressEvent] = []
    app.subscribe(TASK_PROGRESS_EVENT, events.append)

    raw_upds = app.action_registry.execute("gdtf_share.check_updates", True, True)
    assert isinstance(raw_upds, list)
    upds = [u for u in raw_upds if isinstance(u, GdtfUpdateCandidate)]
    assert len(upds) == 1
    assert upds[0].remote_entry.rid == 250

    applied = app.action_registry.execute(
        "gdtf_share.apply_updates", upds, str(tmp_path / "dl")
    )
    assert applied == 1

    # Local fixture now has updated rid & revision date -> subsequent check finds 0
    updated_def = app.lightshow.fixture_library.get(
        "OpenLighting", "Test Spot Dual Gobo"
    )
    assert updated_def.gdtf_rid == 250
    assert updated_def.gdtf_revision_date == 1750000000
    assert updated_def.gdtf_revision_text == "v2.0 Official"
    assert Path(updated_def.gdtf_path).is_file()

    remaining = app.action_registry.execute("gdtf_share.check_updates", False, True)
    assert remaining == []

    # Verify agnostic progress events fired under GDTF_SHARE_UPDATE_TASK_ID
    upd_phases = [e.phase for e in events if e.task_id == GDTF_SHARE_UPDATE_TASK_ID]
    assert "searching" in upd_phases
    assert "downloading" in upd_phases
    assert "importing" in upd_phases
    assert events[-1].active is False
