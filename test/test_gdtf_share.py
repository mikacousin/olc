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
"""Offline, isolated unit tests for GDTF Share client, credentials, and actions.

No real GDTF Share account and no outbound network requests are ever used.
"""

from __future__ import annotations

import email.message
import io
import json
import os
import stat
import urllib.error
import urllib.parse
import urllib.request
import urllib.response
from pathlib import Path
from typing import Any
from unittest.mock import MagicMock

import pytest

from olc.actions import register_all_actions
from olc.core.app import CoreApplication
from olc.devices.fixture import FixtureDefinition
from olc.devices.gdtf_share import (
    ENV_PASSWORD,
    ENV_USER,
    GdtfShareAuthError,
    GdtfShareClient,
    GdtfShareCredentialStore,
    GdtfShareEntry,
    GdtfShareError,
)

SAMPLE_GDTF = Path(__file__).parent / "data" / "sample_moving_head_gobos.gdtf"

FAKE_CATALOG: list[dict[str, Any]] = [
    {
        "rid": 101,
        "manufacturer": "Robe Lighting",
        "fixture": "Robin T1 Profile",
        "revision": "Community v1",
        "uploader": "User",
        "rating": 4.8,
        "version": "1.1",
        "uuid": "aaaaaaaa-0000-0000-0000-000000000001",
        "creationDate": 1700000000,
        "lastModified": 1700000100,
        "filesize": 120000,
        "modes": [{"name": "Mode 1", "dmxfootprint": 49}],
    },
    {
        "rid": 202,
        "manufacturer": "Robe Lighting",
        "fixture": "Robin T1 Profile",
        "revision": "Official 1.2",
        "uploader": "Manuf.",
        "rating": 4.5,
        "version": "1.2",
        "uuid": "aaaaaaaa-0000-0000-0000-000000000001",
        "creationDate": 1710000000,
        "lastModified": 1710000500,
        "filesize": 250000,
        "modes": [
            {"name": "Mode 1", "dmxfootprint": 49},
            {"name": "Reduced", "dmxfootprint": 33},
        ],
    },
    {
        "rid": 303,
        "manufacturer": "Ayrton",
        "fixture": "Diablo",
        "revision": "V2.61",
        "uploader": "Manuf.",
        "rating": 5.0,
        "version": "1.2",
        "uuid": "bbbbbbbb-0000-0000-0000-000000000002",
        "creationDate": 1715000000,
        "lastModified": 1715000500,
        "filesize": 2200000,
        "modes": [{"name": "Standard", "dmxfootprint": 39}],
    },
]


@pytest.fixture(autouse=True)
def _isolate_gdtf_share_env(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """Guarantee tests never read or write real user credentials or caches."""
    monkeypatch.delenv(ENV_USER, raising=False)
    monkeypatch.delenv(ENV_PASSWORD, raising=False)
    monkeypatch.delenv("DBUS_SESSION_BUS_ADDRESS", raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg_config"))
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path / "xdg_cache"))


class _FakeGdtfShareHandler(urllib.request.BaseHandler):
    """In-memory mock of the GDTF Share HTTP API (zero network)."""

    def __init__(self, gdtf_bytes: bytes) -> None:
        self.gdtf_bytes = gdtf_bytes
        self.valid_user = "test-user"
        self.valid_pass = "test-pass"
        self.valid_cookie = "PHPSESSID=mock-session-token"
        self.calls: list[str] = []
        self.expire_next_get: bool = False

    def _make_response(
        self,
        url: str,
        body: bytes,
        *,
        status: int = 200,
        content_type: str = "application/json",
        set_cookie: str | None = None,
    ) -> urllib.response.addinfourl:
        hdrs = email.message.Message()
        hdrs["Content-Type"] = content_type
        if set_cookie:
            hdrs["Set-Cookie"] = set_cookie
        resp = urllib.response.addinfourl(io.BytesIO(body), hdrs, url, code=status)
        return resp

    def http_open(self, req: urllib.request.Request) -> urllib.response.addinfourl:
        return self._dispatch(req)

    def https_open(self, req: urllib.request.Request) -> urllib.response.addinfourl:
        return self._dispatch(req)

    def _dispatch(self, req: urllib.request.Request) -> urllib.response.addinfourl:
        url = req.full_url
        parsed = urllib.parse.urlparse(url)
        path = parsed.path
        self.calls.append(path)

        if path.endswith("/login.php"):
            raw = req.data if isinstance(req.data, (bytes, bytearray)) else b"{}"
            body = json.loads(bytes(raw).decode("utf-8"))
            if (
                body.get("user") == self.valid_user
                and body.get("password") == self.valid_pass
            ):
                return self._make_response(
                    url,
                    b'{"result": true}',
                    set_cookie=f"{self.valid_cookie}; Path=/",
                )
            raise urllib.error.HTTPError(
                url, 401, "Unauthorized", email.message.Message(), io.BytesIO(b"")
            )

        cookie_hdr = req.get_header("Cookie") or ""
        if self.expire_next_get or self.valid_cookie not in cookie_hdr:
            self.expire_next_get = False
            raise urllib.error.HTTPError(
                url, 401, "Unauthorized", email.message.Message(), io.BytesIO(b"")
            )

        if path.endswith("/getList.php"):
            return self._make_response(url, json.dumps(FAKE_CATALOG).encode("utf-8"))

        if path.endswith("/downloadFile.php"):
            qs = urllib.parse.parse_qs(parsed.query)
            rid = int(qs.get("rid", ["0"])[0])
            if rid == 999:
                return self._make_response(
                    url,
                    b'{"result": false, "error": "Unknown rid"}',
                    content_type="application/json",
                )
            if rid == 998:
                return self._make_response(
                    url,
                    b"not-a-zip-file",
                    content_type="application/octet-stream",
                )
            return self._make_response(
                url,
                self.gdtf_bytes,
                content_type="application/octet-stream",
            )

        raise urllib.error.HTTPError(
            url, 404, "Not Found", email.message.Message(), io.BytesIO(b"")
        )


def _make_mock_client(
    tmp_path: Path,
    *,
    cache_ttl: int = 7200,
) -> tuple[GdtfShareClient, _FakeGdtfShareHandler]:
    handler = _FakeGdtfShareHandler(SAMPLE_GDTF.read_bytes())
    store = GdtfShareCredentialStore(
        config_dir=tmp_path / "cfg",
        allow_system_keyring=False,
    )
    client = GdtfShareClient(
        base_url="http://mock-gdtf-share.invalid/apis/public",
        credential_store=store,
        cache_dir=tmp_path / "cache",
        cache_ttl_seconds=cache_ttl,
    )
    opener = urllib.request.OpenerDirector()
    opener.add_handler(
        urllib.request.HTTPCookieProcessor(client._cookie_jar)  # pylint: disable=protected-access
    )
    opener.add_handler(handler)
    client._opener = opener  # pylint: disable=protected-access
    return client, handler


def test_credential_store_headless_backends_and_permissions(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    """Credential store supports env, memory, and 0600 file without GTK."""
    store = GdtfShareCredentialStore(
        config_dir=tmp_path / "cfg",
        allow_system_keyring=False,
    )
    assert store.load() is None

    # Memory-only save writes no file on disk
    backend = store.save("test-user", "test-pass", remember=False)
    assert backend == "memory"
    assert not store.credentials_file.exists()
    assert store.load() == ("test-user", "test-pass")

    # Persistent fallback uses strict 0600 permissions
    backend = store.save("test-user", "test-pass", remember=True)
    assert backend == "file-0600"
    assert store.credentials_file.is_file()
    mode = stat.S_IMODE(os.stat(store.credentials_file).st_mode)
    assert mode == 0o600

    # Fresh instance reads persisted file
    store2 = GdtfShareCredentialStore(
        config_dir=tmp_path / "cfg",
        allow_system_keyring=False,
    )
    assert store2.load() == ("test-user", "test-pass")

    # Environment variables take highest priority
    monkeypatch.setenv(ENV_USER, "env-user")
    monkeypatch.setenv(ENV_PASSWORD, "env-pass")
    assert store2.backend_name() == "env"
    assert store2.load() == ("env-user", "env-pass")

    # Clear removes file & memory
    monkeypatch.delenv(ENV_USER)
    monkeypatch.delenv(ENV_PASSWORD)
    store2.clear()
    assert not store2.credentials_file.exists()
    assert store2.load() is None


def test_client_login_cache_reauth_search_and_download(tmp_path: Path) -> None:
    """Offline client verifies auth, 0600 cookies, cache, ranking, and ZIP check."""
    client, handler = _make_mock_client(tmp_path)

    with pytest.raises(GdtfShareAuthError):
        client.login("test-user", "wrong-pass")

    backend = client.login("test-user", "test-pass", remember=True)
    assert backend == "file-0600"
    assert client.cookies_cache_path.is_file()
    assert stat.S_IMODE(os.stat(client.cookies_cache_path).st_mode) == 0o600

    # First catalog fetch hits getList.php; second uses cache (0 extra calls)
    entries = client.get_catalog()
    assert len(entries) == 3
    list_calls = [c for c in handler.calls if c.endswith("/getList.php")]
    assert len(list_calls) == 1

    entries_cached = client.get_catalog()
    assert len(entries_cached) == 3
    assert len([c for c in handler.calls if c.endswith("/getList.php")]) == 1

    # Official manufacturer revision (rid 202, v1.2) ranks above community (rid 101)
    robe = client.search("robin t1")
    assert [e.rid for e in robe] == [202, 101]
    assert robe[0].is_official is True

    # Filters: official_only & footprint
    assert [e.rid for e in client.search("robin", official_only=True)] == [202]
    assert [e.rid for e in client.search("", footprint=39)] == [303]

    # Auto re-authentication on expired session (401)
    handler.expire_next_get = True
    refreshed = client.get_catalog(force_refresh=True)
    assert len(refreshed) == 3

    # Download valid GDTF ZIP
    out_path = client.download(202, dest_dir=tmp_path / "dl", entry=robe[0])
    assert out_path.is_file()
    assert out_path.name == "Robe_Lighting@Robin_T1_Profile@rid202.gdtf"

    # Reject API JSON error & corrupt non-ZIP binary
    with pytest.raises(GdtfShareError, match="Unknown rid"):
        client.download(999, dest_dir=tmp_path / "dl")
    with pytest.raises(GdtfShareError, match="not a valid GDTF ZIP"):
        client.download(998, dest_dir=tmp_path / "dl")


def test_core_actions_headless_download_and_import(tmp_path: Path) -> None:
    """Headless gdtf_share.* actions download & register a fixture with gdtf_path."""
    settings = MagicMock()
    settings.get_double.return_value = 5.0
    settings.get_boolean.return_value = True
    app = CoreApplication(settings)
    register_all_actions(app.action_registry)

    client, _handler = _make_mock_client(tmp_path)
    app.gdtf_share = client

    backend = app.action_registry.execute(
        "gdtf_share.login", "test-user", "test-pass", False
    )
    assert backend == "memory"

    raw_found = app.action_registry.execute("gdtf_share.search", "diablo")
    assert isinstance(raw_found, list)
    found = [e for e in raw_found if isinstance(e, GdtfShareEntry)]
    assert len(found) == 1
    assert found[0].rid == 303

    defn = app.action_registry.execute(
        "gdtf_share.download_and_import",
        303,
        found[0],
        str(tmp_path / "user_gdtf"),
    )
    assert isinstance(defn, FixtureDefinition)
    assert defn.gdtf_path.endswith(".gdtf")
    assert Path(defn.gdtf_path).is_file()

    app.action_registry.execute("gdtf_share.logout")
    assert not client.is_authenticated()
