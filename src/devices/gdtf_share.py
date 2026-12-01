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
"""Headless client and credential store for the GDTF Share Public API.

Implements the official GDTF Share API (https://gdtf-share.com/apis/public/):
- POST login.php (session cookie, 2h inactivity TTL)
- GET  getList.php (full catalog JSON, locally cached up to 2h / max 24h)
- GET  downloadFile.php?rid=<id> (binary .gdtf ZIP stream)

Zero GTK/GI dependencies: works identically in headless/CLI/SSH and GUI modes.
"""

from __future__ import annotations

import http.cookiejar
import json
import os
import re
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Optional

from olc.devices.fixture import FixtureDefinition, FixtureLibrary, get_user_fixtures_dir
from olc.devices.gdtf import read_gdtf_revision_info

DEFAULT_BASE_URL = "https://gdtf-share.com/apis/public"
DEFAULT_CACHE_TTL_SECONDS = 2 * 3600  # 2 hours (GDTF Share recommendation)
MAX_CACHE_TTL_SECONDS = 24 * 3600  # 24 hours (GDTF Share maximum)
DEFAULT_TIMEOUT_SECONDS = 30.0

ENV_USER = "OLC_GDTF_SHARE_USER"
ENV_PASSWORD = "OLC_GDTF_SHARE_PASSWORD"
_KEYRING_SERVICE = "olc-gdtf-share"
_SAFE_FILENAME_RE = re.compile(r"[^A-Za-z0-9._@-]+")


class GdtfShareError(RuntimeError):
    """Base error for GDTF Share API operations."""


class GdtfShareAuthError(GdtfShareError):
    """Authentication failed or session expired (HTTP 401/403)."""


def get_gdtf_share_config_dir() -> Path:
    """Return XDG config directory for OLC GDTF Share settings."""
    base = os.environ.get("XDG_CONFIG_HOME")
    root = Path(base) if base else Path.home() / ".config"
    return root / "olc"


def get_gdtf_share_cache_dir() -> Path:
    """Return XDG cache directory for OLC GDTF Share catalog and cookies."""
    base = os.environ.get("XDG_CACHE_HOME")
    root = Path(base) if base else Path.home() / ".cache"
    return root / "olc"


def _write_private_file(path: Path, content: str) -> None:
    """Atomically write *content* to *path* with strict 0600 permissions."""
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        os.chmod(path.parent, 0o700)
    except OSError:
        pass
    fd, tmp_name = tempfile.mkstemp(dir=str(path.parent), prefix=".tmp_")
    try:
        os.chmod(tmp_name, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(content)
        os.replace(tmp_name, path)
        os.chmod(path, 0o600)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise


def _has_dbus_session() -> bool:
    return bool(os.environ.get("DBUS_SESSION_BUS_ADDRESS"))


class GdtfShareCredentialStore:
    """Headless-capable credential storage with automatic backend fallback.

    Resolution priority:
    1. Environment variables (``OLC_GDTF_SHARE_USER`` / ``OLC_GDTF_SHARE_PASSWORD``)
    2. In-memory session credentials
    3. System keyring (``keyring`` Python module or ``secret-tool`` CLI over D-Bus)
    4. Private local file (``$XDG_CONFIG_HOME/olc/gdtf_share_credentials.json``, 0600)
    """

    def __init__(
        self,
        *,
        config_dir: Optional[Path] = None,
        allow_system_keyring: bool = True,
    ) -> None:
        self._config_dir = config_dir
        self._allow_system_keyring = bool(allow_system_keyring)
        self._memory_creds: Optional[tuple[str, str]] = None

    @property
    def credentials_file(self) -> Path:
        base = self._config_dir or get_gdtf_share_config_dir()
        return base / "gdtf_share_credentials.json"

    def _try_keyring_module(self) -> Any:  # noqa: ANN401
        if not self._allow_system_keyring:
            return None
        try:
            import keyring  # type: ignore[import-not-found] # pylint: disable=import-outside-toplevel

            return keyring
        except Exception:  # pylint: disable=broad-exception-caught
            return None

    def _has_secret_tool(self) -> bool:
        return (
            self._allow_system_keyring
            and _has_dbus_session()
            and shutil.which("secret-tool") is not None
        )

    def backend_name(self) -> str:
        """Return active credential backend identifier."""
        if os.environ.get(ENV_USER) and os.environ.get(ENV_PASSWORD):
            return "env"
        if self._try_keyring_module() is not None:
            return "keyring"
        if self._has_secret_tool():
            return "secret-tool"
        if self.credentials_file.is_file():
            return "file-0600"
        if self._memory_creds is not None:
            return "memory"
        return "file-0600"

    def load(self) -> Optional[tuple[str, str]]:
        """Load ``(username, password)`` from the highest-priority source."""
        env_u = os.environ.get(ENV_USER, "").strip()
        env_p = os.environ.get(ENV_PASSWORD, "")
        if env_u and env_p:
            return (env_u, env_p)

        if self._memory_creds is not None:
            return self._memory_creds

        # Try reading stored username hint (file may store username only or both)
        stored_user, stored_pass = self._read_file()

        kr = self._try_keyring_module()
        if kr is not None and stored_user:
            try:
                pw = kr.get_password(_KEYRING_SERVICE, stored_user)
                if isinstance(pw, str) and pw:
                    return (stored_user, pw)
            except Exception:  # pylint: disable=broad-exception-caught
                pass

        if self._has_secret_tool() and stored_user:
            pw = self._secret_tool_lookup(stored_user)
            if pw:
                return (stored_user, pw)

        if stored_user and stored_pass:
            return (stored_user, stored_pass)
        return None

    def save(self, user: str, password: str, *, remember: bool = True) -> str:
        """Store credentials and return the backend name used."""
        clean_user = str(user).strip()
        if not clean_user or not password:
            raise ValueError("Username and password must not be empty")
        self._memory_creds = (clean_user, password)
        if not remember:
            return "memory"

        kr = self._try_keyring_module()
        if kr is not None:
            try:
                kr.set_password(_KEYRING_SERVICE, clean_user, password)
                # Store only username (never password) in file for lookup
                _write_private_file(
                    self.credentials_file,
                    json.dumps({"user": clean_user, "backend": "keyring"}, indent=2),
                )
                return "keyring"
            except Exception:  # pylint: disable=broad-exception-caught
                pass

        if self._has_secret_tool():
            if self._secret_tool_store(clean_user, password):
                _write_private_file(
                    self.credentials_file,
                    json.dumps(
                        {"user": clean_user, "backend": "secret-tool"}, indent=2
                    ),
                )
                return "secret-tool"

        _write_private_file(
            self.credentials_file,
            json.dumps(
                {"user": clean_user, "password": password, "backend": "file-0600"},
                indent=2,
            ),
        )
        return "file-0600"

    def clear(self) -> None:
        """Erase in-memory and persisted credentials."""
        stored_user, _ = self._read_file()
        mem_user = self._memory_creds[0] if self._memory_creds else ""
        target_user = stored_user or mem_user
        self._memory_creds = None

        if target_user:
            kr = self._try_keyring_module()
            if kr is not None:
                try:
                    kr.delete_password(_KEYRING_SERVICE, target_user)
                except Exception:  # pylint: disable=broad-exception-caught
                    pass
            if self._has_secret_tool():
                self._secret_tool_clear(target_user)

        if self.credentials_file.exists():
            try:
                self.credentials_file.unlink()
            except OSError:
                pass

    def _read_file(self) -> tuple[str, str]:
        if not self.credentials_file.is_file():
            return ("", "")
        try:
            data = json.loads(self.credentials_file.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return (
                    str(data.get("user") or "").strip(),
                    str(data.get("password") or ""),
                )
        except (OSError, json.JSONDecodeError):
            pass
        return ("", "")

    @staticmethod
    def _secret_tool_lookup(user: str) -> Optional[str]:
        try:
            res = subprocess.run(
                ["secret-tool", "lookup", "service", _KEYRING_SERVICE, "user", user],
                capture_output=True,
                text=True,
                timeout=3.0,
                check=False,
            )
            if res.returncode == 0 and res.stdout:
                return res.stdout.rstrip("\r\n")
        except (OSError, subprocess.SubprocessError):
            pass
        return None

    @staticmethod
    def _secret_tool_store(user: str, password: str) -> bool:
        try:
            res = subprocess.run(
                [
                    "secret-tool",
                    "store",
                    f"--label=OLC GDTF Share ({user})",
                    "service",
                    _KEYRING_SERVICE,
                    "user",
                    user,
                ],
                input=password,
                capture_output=True,
                text=True,
                timeout=3.0,
                check=False,
            )
            return res.returncode == 0
        except (OSError, subprocess.SubprocessError):
            return False

    @staticmethod
    def _secret_tool_clear(user: str) -> None:
        try:
            subprocess.run(
                ["secret-tool", "clear", "service", _KEYRING_SERVICE, "user", user],
                capture_output=True,
                timeout=3.0,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            pass


@dataclass(frozen=True)
class GdtfShareMode:
    """DMX mode metadata advertised in ``getList.php``."""

    name: str
    dmx_footprint: int


@dataclass(frozen=True)
class GdtfShareEntry:
    """One fixture revision entry returned by GDTF Share ``getList.php``."""

    rid: int
    manufacturer: str
    fixture: str
    revision: str = ""
    uploader: str = ""
    rating: float = 0.0
    version: str = ""
    creator: str = ""
    uuid: str = ""
    creation_date: int = 0
    last_modified: int = 0
    filesize: int = 0
    modes: tuple[GdtfShareMode, ...] = field(default_factory=tuple)

    @property
    def is_official(self) -> bool:
        """True when uploaded by the fixture manufacturer."""
        return self.uploader.strip().lower().startswith("manuf")

    @property
    def footprints(self) -> tuple[int, ...]:
        """Tuple of DMX footprints across all modes."""
        return tuple(m.dmx_footprint for m in self.modes if m.dmx_footprint > 0)

    def modes_summary(self) -> str:
        """Compact human-readable mode summary, e.g. 'Std (24ch), Ext (36ch)'."""
        if not self.modes:
            return ""
        parts = [
            f"{m.name} ({m.dmx_footprint}ch)" if m.dmx_footprint > 0 else m.name
            for m in self.modes[:4]
        ]
        if len(self.modes) > 4:
            parts.append(f"+{len(self.modes) - 4}")
        return ", ".join(parts)

    @classmethod
    def from_api_dict(cls, raw: dict[str, Any]) -> Optional[GdtfShareEntry]:
        """Parse one item from ``getList.php`` JSON."""
        try:
            rid = int(raw["rid"])
        except (KeyError, TypeError, ValueError):
            return None
        modes_list: list[GdtfShareMode] = []
        raw_modes = raw.get("modes")
        if isinstance(raw_modes, list):
            for item in raw_modes:
                if not isinstance(item, dict):
                    continue
                m_name = str(item.get("name") or "").strip()
                try:
                    fp = int(item.get("dmxfootprint") or 0)
                except (TypeError, ValueError):
                    fp = 0
                if m_name or fp > 0:
                    modes_list.append(GdtfShareMode(name=m_name, dmx_footprint=fp))

        def _as_int(val: Any) -> int:  # noqa: ANN401
            try:
                return int(val or 0)
            except (TypeError, ValueError):
                return 0

        def _as_float(val: Any) -> float:  # noqa: ANN401
            try:
                return float(val or 0.0)
            except (TypeError, ValueError):
                return 0.0

        return cls(
            rid=rid,
            manufacturer=str(raw.get("manufacturer") or "").strip(),
            fixture=str(raw.get("fixture") or "").strip(),
            revision=str(raw.get("revision") or "").strip(),
            uploader=str(raw.get("uploader") or "").strip(),
            rating=_as_float(raw.get("rating")),
            version=str(raw.get("version") or "").strip(),
            creator=str(raw.get("creator") or "").strip(),
            uuid=str(raw.get("uuid") or "").strip(),
            creation_date=_as_int(raw.get("creationDate")),
            last_modified=_as_int(raw.get("lastModified")),
            filesize=_as_int(raw.get("filesize")),
            modes=tuple(modes_list),
        )


def _version_sort_key(ver: str) -> tuple[int, ...]:
    nums: list[int] = []
    for part in ver.split("."):
        try:
            nums.append(int(part))
        except ValueError:
            nums.append(0)
    return tuple(nums)


class GdtfShareClient:
    """Headless HTTP client for GDTF Share with local catalog & cookie caching."""

    def __init__(
        self,
        *,
        base_url: str = DEFAULT_BASE_URL,
        credential_store: Optional[GdtfShareCredentialStore] = None,
        cache_dir: Optional[Path] = None,
        cache_ttl_seconds: int = DEFAULT_CACHE_TTL_SECONDS,
        timeout: float = DEFAULT_TIMEOUT_SECONDS,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.credentials = credential_store or GdtfShareCredentialStore()
        self._cache_dir = cache_dir
        self.cache_ttl_seconds = max(
            1, min(int(cache_ttl_seconds), MAX_CACHE_TTL_SECONDS)
        )
        self.timeout = float(timeout)
        self._cookie_jar = http.cookiejar.CookieJar()
        self._opener = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self._cookie_jar)
        )
        self._catalog_mem: Optional[list[GdtfShareEntry]] = None
        self._catalog_timestamp: float = 0.0
        self._load_cookies()

    @property
    def catalog_cache_path(self) -> Path:
        base = self._cache_dir or get_gdtf_share_cache_dir()
        return base / "gdtf_share_list.json"

    @property
    def cookies_cache_path(self) -> Path:
        base = self._cache_dir or get_gdtf_share_cache_dir()
        return base / "gdtf_share_cookies.json"

    def is_authenticated(self) -> bool:
        """Return True if a session cookie or stored credentials exist."""
        return len(self._cookie_jar) > 0 or self.credentials.load() is not None

    def login(
        self,
        user: str,
        password: str,
        *,
        remember: bool = False,
    ) -> str:
        """Authenticate against ``login.php`` and store the session cookie.

        Returns:
            The credential storage backend used (e.g. ``"keyring"``, ``"file-0600"``,
            ``"memory"``).
        """
        payload = json.dumps({"user": user.strip(), "password": password}).encode(
            "utf-8"
        )
        req = urllib.request.Request(
            f"{self.base_url}/login.php",
            data=payload,
            headers={"Content-Type": "application/json", "Accept": "application/json"},
            method="POST",
        )
        try:
            with self._opener.open(req, timeout=self.timeout) as resp:
                status = getattr(resp, "status", 200)
                body = resp.read()
        except urllib.error.HTTPError as err:
            if err.code in (400, 401, 403):
                raise GdtfShareAuthError(
                    f"GDTF Share authentication failed (HTTP {err.code})"
                ) from err
            raise GdtfShareError(f"GDTF Share login HTTP error {err.code}") from err
        except urllib.error.URLError as err:
            raise GdtfShareError(f"Cannot reach GDTF Share: {err.reason}") from err

        if status != 200:
            raise GdtfShareAuthError(f"Unexpected login HTTP status {status}")

        # Some GDTF Share responses return {"result": false, "error": "..."} with 200
        if body:
            try:
                parsed = json.loads(body.decode("utf-8", errors="replace"))
                if isinstance(parsed, dict) and parsed.get("result") is False:
                    msg = str(parsed.get("error") or "Invalid credentials")
                    raise GdtfShareAuthError(msg)
            except json.JSONDecodeError:
                pass

        self._save_cookies()
        return self.credentials.save(user, password, remember=remember)

    def logout(self) -> None:
        """Clear session cookies and stored credentials."""
        self._cookie_jar.clear()
        self.credentials.clear()
        if self.cookies_cache_path.exists():
            try:
                self.cookies_cache_path.unlink()
            except OSError:
                pass

    def _ensure_session(self) -> None:
        if len(self._cookie_jar) > 0:
            return
        creds = self.credentials.load()
        if creds is None:
            raise GdtfShareAuthError(
                "Not logged in to GDTF Share. Please sign in with your account."
            )
        self.login(creds[0], creds[1], remember=False)

    def _open_with_reauth(self, url: str) -> tuple[int, bytes, str]:
        """GET *url*, automatically re-authenticating once on HTTP 401/403."""
        self._ensure_session()
        for attempt in range(2):
            req = urllib.request.Request(url, method="GET")
            try:
                with self._opener.open(req, timeout=self.timeout) as resp:
                    status = getattr(resp, "status", 200)
                    ctype = str(resp.headers.get("Content-Type") or "")
                    return (status, resp.read(), ctype)
            except urllib.error.HTTPError as err:
                if err.code in (401, 403) and attempt == 0:
                    creds = self.credentials.load()
                    if creds is not None:
                        self._cookie_jar.clear()
                        self.login(creds[0], creds[1], remember=False)
                        continue
                    raise GdtfShareAuthError(
                        "GDTF Share session expired; please sign in again."
                    ) from err
                raise GdtfShareError(
                    f"GDTF Share request failed (HTTP {err.code})"
                ) from err
            except urllib.error.URLError as err:
                raise GdtfShareError(f"Cannot reach GDTF Share: {err.reason}") from err
        raise GdtfShareAuthError("GDTF Share authentication retry failed")

    def get_catalog(self, *, force_refresh: bool = False) -> list[GdtfShareEntry]:
        """Return the GDTF Share fixture catalog, using local cache when fresh."""
        now = time.time()
        if (
            not force_refresh
            and self._catalog_mem is not None
            and (now - self._catalog_timestamp) < self.cache_ttl_seconds
        ):
            return list(self._catalog_mem)

        if not force_refresh:
            cached = self._read_catalog_cache(now)
            if cached is not None:
                self._catalog_mem = cached
                self._catalog_timestamp = now
                return list(cached)

        _status, raw_bytes, _ctype = self._open_with_reauth(
            f"{self.base_url}/getList.php"
        )
        try:
            payload = json.loads(raw_bytes.decode("utf-8", errors="replace"))
        except json.JSONDecodeError as err:
            raise GdtfShareError("Invalid JSON received from getList.php") from err

        if isinstance(payload, dict):
            if payload.get("result") is False:
                raise GdtfShareError(str(payload.get("error") or "API error"))
            items = payload.get("list") or payload.get("revisions") or []
        elif isinstance(payload, list):
            items = payload
        else:
            raise GdtfShareError("Unexpected payload format from getList.php")

        entries: list[GdtfShareEntry] = []
        raw_valid: list[dict[str, Any]] = []
        for item in items:
            if not isinstance(item, dict):
                continue
            entry = GdtfShareEntry.from_api_dict(item)
            if entry is not None:
                entries.append(entry)
                raw_valid.append(item)

        self._write_catalog_cache(now, raw_valid)
        self._catalog_mem = entries
        self._catalog_timestamp = now
        return list(entries)

    def search(
        self,
        query: str = "",
        *,
        manufacturer: Optional[str] = None,
        footprint: Optional[int] = None,
        official_only: bool = False,
        limit: int = 200,
        force_refresh: bool = False,
    ) -> list[GdtfShareEntry]:
        """Search the cached catalog and rank results (official & latest first)."""
        entries = self.get_catalog(force_refresh=force_refresh)
        tokens = [t.lower() for t in query.strip().split() if t.strip()]
        manuf_filter = manufacturer.strip().lower() if manufacturer else ""

        matched: list[GdtfShareEntry] = []
        for entry in entries:
            if official_only and not entry.is_official:
                continue
            if manuf_filter and manuf_filter not in entry.manufacturer.lower():
                continue
            if footprint is not None and footprint not in entry.footprints:
                continue
            if tokens:
                haystack = (
                    f"{entry.manufacturer} {entry.fixture} {entry.revision}".lower()
                )
                if not all(tok in haystack for tok in tokens):
                    continue
            matched.append(entry)

        matched.sort(
            key=lambda e: (
                1 if e.is_official else 0,
                _version_sort_key(e.version),
                e.rating,
                e.last_modified,
                e.rid,
            ),
            reverse=True,
        )
        return matched[: max(1, int(limit))]

    def download(
        self,
        rid: int,
        *,
        dest_dir: Optional[Path] = None,
        entry: Optional[GdtfShareEntry] = None,
    ) -> Path:
        """Download a ``.gdtf`` archive by Revision ID and verify it is a valid ZIP."""
        rid_int = int(rid)
        query = urllib.parse.urlencode({"rid": rid_int})
        _status, data, ctype = self._open_with_reauth(
            f"{self.base_url}/downloadFile.php?{query}"
        )

        # Detect JSON error body returned with HTTP 200
        if "json" in ctype.lower() or data[:1] == b"{":
            try:
                err_obj = json.loads(data.decode("utf-8", errors="replace"))
                if isinstance(err_obj, dict):
                    raise GdtfShareError(str(err_obj.get("error") or "Download failed"))
            except json.JSONDecodeError:
                pass

        target_dir = dest_dir or (get_user_fixtures_dir() / "gdtf")
        target_dir.mkdir(parents=True, exist_ok=True)

        if entry is not None and (entry.manufacturer or entry.fixture):
            stem = _SAFE_FILENAME_RE.sub(
                "_", f"{entry.manufacturer}@{entry.fixture}@rid{rid_int}"
            ).strip("_")
        else:
            stem = f"gdtf_share_rid{rid_int}"
        dest_path = target_dir / f"{stem}.gdtf"

        fd, tmp_name = tempfile.mkstemp(dir=str(target_dir), suffix=".gdtf.tmp")
        try:
            with os.fdopen(fd, "wb") as fh:
                fh.write(data)
            if not zipfile.is_zipfile(tmp_name):
                raise GdtfShareError(
                    f"Downloaded file for rid={rid_int} is not a valid GDTF ZIP archive"
                )
            os.replace(tmp_name, dest_path)
        except Exception:
            if os.path.exists(tmp_name):
                os.unlink(tmp_name)
            raise

        return dest_path

    def _read_catalog_cache(self, now: float) -> Optional[list[GdtfShareEntry]]:
        if not self.catalog_cache_path.is_file():
            return None
        try:
            obj = json.loads(self.catalog_cache_path.read_text(encoding="utf-8"))
            if not isinstance(obj, dict):
                return None
            ts = float(obj.get("fetched_at", 0.0))
            age = now - ts
            if age < 0 or age >= self.cache_ttl_seconds or age >= MAX_CACHE_TTL_SECONDS:
                return None
            items = obj.get("items")
            if not isinstance(items, list):
                return None
            entries = [
                e
                for raw in items
                if isinstance(raw, dict)
                and (e := GdtfShareEntry.from_api_dict(raw)) is not None
            ]
            return entries
        except (OSError, ValueError, json.JSONDecodeError):
            return None

    def _write_catalog_cache(
        self, fetched_at: float, items: list[dict[str, Any]]
    ) -> None:
        try:
            _write_private_file(
                self.catalog_cache_path,
                json.dumps({"fetched_at": fetched_at, "items": items}),
            )
        except OSError:
            pass

    def _save_cookies(self) -> None:
        cookies_data: list[dict[str, Any]] = []
        for c in self._cookie_jar:
            cookies_data.append(
                {
                    "name": c.name,
                    "value": c.value,
                    "domain": c.domain,
                    "path": c.path,
                    "secure": c.secure,
                    "expires": c.expires,
                }
            )
        try:
            _write_private_file(
                self.cookies_cache_path,
                json.dumps({"saved_at": time.time(), "cookies": cookies_data}),
            )
        except OSError:
            pass

    def _load_cookies(self) -> None:
        if not self.cookies_cache_path.is_file():
            return
        try:
            obj = json.loads(self.cookies_cache_path.read_text(encoding="utf-8"))
            if not isinstance(obj, dict):
                return
            saved_at = float(obj.get("saved_at", 0.0))
            if (time.time() - saved_at) >= DEFAULT_CACHE_TTL_SECONDS:
                return
            for item in obj.get("cookies", []):
                if not isinstance(item, dict):
                    continue
                domain = str(item.get("domain") or "")
                cookie = http.cookiejar.Cookie(
                    version=0,
                    name=str(item.get("name") or ""),
                    value=str(item.get("value") or ""),
                    port=None,
                    port_specified=False,
                    domain=domain,
                    domain_specified=bool(domain),
                    domain_initial_dot=domain.startswith("."),
                    path=str(item.get("path") or "/"),
                    path_specified=True,
                    secure=bool(item.get("secure", False)),
                    expires=item.get("expires"),
                    discard=False,
                    comment=None,
                    comment_url=None,
                    rest={},
                    rfc2109=False,
                )
                self._cookie_jar.set_cookie(cookie)
        except (OSError, ValueError, json.JSONDecodeError):
            pass


@dataclass(frozen=True)
class GdtfUpdateCandidate:
    """Available GDTF Share update for a locally installed FixtureDefinition."""

    local_def: FixtureDefinition
    remote_entry: GdtfShareEntry
    local_revision_date: int
    local_revision_text: str
    used_in_show: int = 0
    footprint_compatible: bool = True


_REVISION_TIME_SKEW_SECONDS = 3600  # 1h margin for ISO timezone / upload skew


def find_local_gdtf_updates(
    fixture_library: FixtureLibrary,
    catalog: list[GdtfShareEntry],
    *,
    patch: Any = None,  # noqa: ANN401
    official_only: bool = True,
) -> list[GdtfUpdateCandidate]:
    """Compare local GDTF-backed FixtureDefinitions against a GDTF Share catalog."""
    by_uuid: dict[str, list[GdtfShareEntry]] = {}
    for entry in catalog:
        uid = entry.uuid.strip().lower()
        if uid:
            by_uuid.setdefault(uid, []).append(entry)

    if not by_uuid:
        return []

    updates: list[GdtfUpdateCandidate] = []
    for fdef in fixture_library.all():
        if fdef.is_builtin:
            continue
        uid = (fdef.gdtf_id or "").strip().lower()
        if not uid:
            continue
        remote_list = by_uuid.get(uid)
        if not remote_list:
            continue

        official_list = [e for e in remote_list if e.is_official]
        if official_only:
            pool = official_list
        else:
            pool = official_list if official_list else remote_list
        if not pool:
            continue

        pool_sorted = sorted(
            pool,
            key=lambda e: (
                1 if e.is_official else 0,
                _version_sort_key(e.version),
                e.last_modified,
                e.rid,
            ),
            reverse=True,
        )
        best = pool_sorted[0]

        local_rid = int(getattr(fdef, "gdtf_rid", 0) or 0)
        local_date = int(getattr(fdef, "gdtf_revision_date", 0) or 0)
        local_text = str(getattr(fdef, "gdtf_revision_text", "") or "")
        if local_date == 0 and fdef.gdtf_path:
            file_date, file_text = read_gdtf_revision_info(fdef.gdtf_path)
            if file_date > 0:
                local_date = file_date
            if not local_text and file_text:
                local_text = file_text

        is_newer = False
        if local_rid > 0:
            if best.rid != local_rid:
                if best.last_modified > 0 and local_date > 0:
                    is_newer = best.last_modified > local_date
                else:
                    is_newer = best.rid > local_rid
        else:
            if best.last_modified > 0 and local_date > 0:
                same_text = bool(
                    local_text
                    and best.revision
                    and local_text.strip().lower() == best.revision.strip().lower()
                )
                is_newer = (
                    not same_text
                    and best.last_modified > local_date + _REVISION_TIME_SKEW_SECONDS
                )
            elif best.last_modified > 0 and local_date == 0:
                is_newer = True

        if not is_newer:
            continue

        used_count = 0
        fp_ok = True
        if patch is not None and hasattr(patch, "count_devices_using_definition"):
            used_count = int(
                patch.count_devices_using_definition(fdef.manufacturer, fdef.model)
            )
            if used_count > 0 and best.footprints:
                used_fps = {
                    len(dev.channels)
                    for dev in getattr(patch, "devices", {}).values()
                    if getattr(dev, "manufacturer", "") == fdef.manufacturer
                    and getattr(dev, "model", "") == fdef.model
                    and getattr(dev, "channels", None)
                }
                if used_fps and not used_fps.issubset(set(best.footprints)):
                    fp_ok = False

        updates.append(
            GdtfUpdateCandidate(
                local_def=fdef,
                remote_entry=best,
                local_revision_date=local_date,
                local_revision_text=local_text,
                used_in_show=used_count,
                footprint_compatible=fp_ok,
            )
        )

    updates.sort(
        key=lambda u: (
            u.local_def.manufacturer.casefold(),
            u.local_def.model.casefold(),
        )
    )
    return updates
