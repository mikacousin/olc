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
"""Professional Gel Swatchbook (Lee, Rosco, E-Colour+, GAM, Apollo, Permacolor) and
Delta E classification."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Optional

from olc.devices.color import FixtureColorProfile

from .conversions import (
    RGB,
    xy_to_srgb,
)

if TYPE_CHECKING:
    from .solver import ColorSolver


@dataclass(frozen=True)
class GelSwatch:  # pylint: disable=too-many-instance-attributes
    """Standard lighting gel filter entry with CIE 1931 xyY chromaticity."""

    code: str
    manufacturer: str
    number: str
    name: str
    category: str
    cie_x: float
    cie_y: float
    transmission_y: float = 50.0
    diffusion: tuple[float, float, float, float] | None = None

    @property
    def rgb(self) -> RGB:
        """Approximate sRGB representation of this gel's CIE chromaticity."""
        return xy_to_srgb(self.cie_x, self.cie_y)


def _gel_sort_key(gel: GelSwatch) -> tuple[str, int, str]:
    """Return natural sort key (manufacturer, numeric gel number, code)."""
    digits = "".join(ch for ch in gel.number if ch.isdigit())
    num_val = int(digits) if digits else 0
    return (gel.manufacturer.casefold(), num_val, gel.code.casefold())


def _load_gel_library() -> tuple[GelSwatch, ...]:
    """Load the full gel catalog from the bundled ``gels_data.json`` file."""
    data_path = Path(__file__).with_name("gels_data.json")
    with data_path.open("r", encoding="utf-8") as fh:
        payload = json.load(fh)
    raw_diff: dict[str, list[float]] = payload.get("diffusion") or {}
    swatches = [
        GelSwatch(
            code=str(row[0]),
            manufacturer=str(row[1]),
            number=str(row[2]),
            name=str(row[3]),
            category=str(row[4]),
            cie_x=float(row[5]),
            cie_y=float(row[6]),
            transmission_y=float(row[7]),
            diffusion=(
                (
                    float(d[0]),
                    float(d[1]),
                    float(d[2]),
                    float(d[3]),
                )
                if (d := raw_diff.get(str(row[0]))) is not None and len(d) >= 4
                else None
            ),
        )
        for row in payload.get("gels", ())
    ]
    swatches.sort(key=_gel_sort_key)
    return tuple(swatches)


GEL_LIBRARY: tuple[GelSwatch, ...] = _load_gel_library()

_PREFERRED_MFG_ORDER = ("Lee", "Rosco", "E-Colour+", "GAM", "Apollo", "Permacolor")
_MFG_PRIORITY: dict[str, int] = {m: i for i, m in enumerate(_PREFERRED_MFG_ORDER)}
_found_mfgs = {g.manufacturer for g in GEL_LIBRARY}
GEL_MANUFACTURERS: tuple[str, ...] = tuple(
    [m for m in _PREFERRED_MFG_ORDER if m in _found_mfgs]
    + sorted(m for m in _found_mfgs if m not in _PREFERRED_MFG_ORDER)
)

_PREFIX_NUM_RE = re.compile(r"^([a-z]+)(0*)([0-9].*)$")


def _build_gel_index(library: tuple[GelSwatch, ...]) -> dict[str, GelSwatch]:
    """Build O(1) lookup dictionary keyed by normalized exact and zero-trimmed codes."""
    index: dict[str, GelSwatch] = {}
    for g in library:
        low = g.code.lower()
        index.setdefault(low, g)
        m = _PREFIX_NUM_RE.match(low)
        if m:
            prefix, zeros, rest = m.groups()
            if zeros:
                index.setdefault(f"{prefix}{rest}", g)
    return index


_GEL_INDEX: dict[str, GelSwatch] = _build_gel_index(GEL_LIBRARY)

_MFG_PREFIX_ALIASES: tuple[tuple[str, str], ...] = (
    ("roscolux", "r"),
    ("roscolene", "r"),
    ("rosco", "r"),
    ("ecolour+", "e"),
    ("ecolour", "e"),
    ("ecolor+", "e"),
    ("ecolor", "e"),
    ("gamcolor", "g"),
    ("gam", "g"),
    ("apollo", "ap"),
    ("permacolor", "p"),
    ("lee", "l"),
)


def lookup_gel(code: str) -> Optional[GelSwatch]:
    """Look up a GelSwatch by manufacturer code (e.g. 'L203', 'Lee 203', 'R119',
    'G850', 'E201')."""
    raw = str(code).strip().lower().replace("-", "").replace(" ", "")
    if not raw:
        return None
    for alias, prefix in _MFG_PREFIX_ALIASES:
        if raw.startswith(alias) and len(raw) > len(alias):
            raw = prefix + raw[len(alias) :]
            break

    hit = _GEL_INDEX.get(raw)
    if hit is not None:
        return hit
    m = _PREFIX_NUM_RE.match(raw)
    if m:
        prefix, _zeros, rest = m.groups()
        return _GEL_INDEX.get(f"{prefix}{rest}")
    return None


def resolve_gel_hex(code: str) -> str:
    """Resolve a gel code to '#rrggbb' hex color, or '' if unknown."""
    swatch = lookup_gel(code)
    if swatch is None:
        return ""
    r, g, b = swatch.rgb
    return (
        f"#{max(0, min(255, round(r * 255))):02x}"
        f"{max(0, min(255, round(g * 255))):02x}"
        f"{max(0, min(255, round(b * 255))):02x}"
    )


def filter_gels(query: str = "", manufacturer: str = "All") -> list[GelSwatch]:
    """Filter GEL_LIBRARY by manufacturer ('All', 'Lee', 'Rosco', 'E-Colour+', 'GAM',
    'Apollo', 'Permacolor') and search query."""
    mfg = manufacturer.strip().lower()
    pool = [
        g for g in GEL_LIBRARY if mfg in ("", "all") or g.manufacturer.lower() == mfg
    ]
    q = query.strip().lower()
    if not q:
        return pool

    q_num = q.lstrip("lregap0")
    scored: list[tuple[int, int, int, GelSwatch]] = []
    for idx, g in enumerate(pool):
        code_low = g.code.lower()
        num_low = g.number.lower()
        num_trim = num_low.lstrip("0") or "0"
        name_low = g.name.lower()
        cat_low = g.category.lower()
        mfg_rank = _MFG_PRIORITY.get(g.manufacturer, 99)

        if q in (code_low, num_low) or (q_num and q_num == num_trim and q[0].isdigit()):
            scored.append((0, mfg_rank, idx, g))
        elif code_low.startswith(q) or num_low.startswith(q):
            scored.append((1, mfg_rank, idx, g))
        elif q in code_low or q in name_low or q in cat_low:
            scored.append((2, mfg_rank, idx, g))

    scored.sort(key=lambda item: (item[0], item[1], item[2]))
    return [item[3] for item in scored]


def find_gel(query: str) -> Optional[GelSwatch]:
    """Return the best-matching GelSwatch for ``query``, or None."""
    matches = filter_gels(query=query, manufacturer="All")
    return matches[0] if matches else None


def classify_match(delta_e: float, warning: str = "") -> str:
    """Bucket a color match for display: exact, close, approx or out."""
    if warning or delta_e >= 6.0:
        return "out"
    if delta_e >= 3.0:
        return "approx"
    if delta_e >= 1.0:
        return "close"
    return "exact"


def evaluate_gel_for_profile(
    gel: GelSwatch,
    profile: Optional[FixtureColorProfile],
    solver: ColorSolver,
) -> tuple[float, str, str]:
    """Evaluate how closely ``profile`` can reproduce ``gel``.

    Returns:
        ``(delta_e, warning, match_level)`` where ``match_level`` is one of
        ``"exact"``, ``"close"``, ``"approx"``, ``"out"``.
    """
    if profile is None:
        return 0.0, "", "exact"
    r, g, b = gel.rgb
    match = solver.solve(profile, r, g, b)
    if match is None:
        return 0.0, "", "exact"
    level = classify_match(match.delta_e, match.warning)
    return float(match.delta_e), str(match.warning), level
