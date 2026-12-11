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


def _srgb_to_linear(c: float) -> float:
    c = max(0.0, min(1.0, c))
    if c <= 0.04045:
        return c / 12.92
    return ((c + 0.055) / 1.055) ** 2.4


def _linear_to_srgb(c: float) -> float:
    c = max(0.0, min(1.0, c))
    if c <= 0.0031308:
        return 12.92 * c
    return 1.055 * (c ** (1.0 / 2.4)) - 0.055


def _rgb_to_hex(rgb: RGB) -> str:
    r, g, b = rgb
    return (
        f"#{max(0, min(255, round(r * 255))):02x}"
        f"{max(0, min(255, round(g * 255))):02x}"
        f"{max(0, min(255, round(b * 255))):02x}"
    )


@dataclass(frozen=True)
class ResolvedGelStack:
    """Combined optical and colorimetric result of one or more stacked gels."""

    swatches: tuple[GelSwatch, ...] = ()
    rgb: Optional[RGB] = None
    hex_color: str = ""
    transmission_y: Optional[float] = None
    diffusion: tuple[float, float, float, float] | None = None


_GEL_SPLIT_RE = re.compile(r"[\s+/,;]+")
_TRAILING_NUM_RE = re.compile(r"^[a-zA-Z]+(\d{2,4})$")


def _lookup_diffuser_preferred(num: str) -> Optional[GelSwatch]:
    """Resolve a numeric gel code preferring a diffusion filter (Rosco then Lee)."""
    r_hit = lookup_gel(f"R{num}")
    l_hit = lookup_gel(f"L{num}")
    if r_hit is not None and r_hit.diffusion is not None:
        return r_hit
    if l_hit is not None and l_hit.diffusion is not None:
        return l_hit
    return l_hit or r_hit


def _resolve_single_token(tok: str) -> Optional[GelSwatch]:
    """Resolve one token from a gel stack expression into a GelSwatch."""
    if "#" in tok:
        _, after_hash = tok.split("#", 1)
        num = after_hash.strip()
        if num.isdigit():
            return _lookup_diffuser_preferred(num)
        return None
    direct = lookup_gel(tok)
    if direct is not None:
        return direct
    if tok.isdigit() and 2 <= len(tok) <= 4:
        return lookup_gel(f"L{tok}") or lookup_gel(f"R{tok}")
    m_trail = _TRAILING_NUM_RE.match(tok)
    if m_trail:
        num = m_trail.group(1)
        r_hit = lookup_gel(f"R{num}")
        l_hit = lookup_gel(f"L{num}")
        if r_hit is not None and r_hit.diffusion is not None:
            return r_hit
        if l_hit is not None and l_hit.diffusion is not None:
            return l_hit
    return None


def split_gel_tokens(expr: str) -> list[tuple[str, Optional[GelSwatch]]]:
    """Split a gel expression into ``(display_token, swatch)`` slots for UI chips.

    Preserves unrecognized custom tokens so users can still inspect and remove them.
    """
    trimmed = str(expr).strip()
    if not trimmed:
        return []
    exact = lookup_gel(trimmed)
    if exact is not None:
        return [(exact.code, exact)]
    slots: list[tuple[str, Optional[GelSwatch]]] = []
    for raw_tok in _GEL_SPLIT_RE.split(trimmed):
        tok = raw_tok.strip()
        if not tok:
            continue
        swatch = _resolve_single_token(tok)
        slots.append((swatch.code if swatch is not None else tok, swatch))
    return slots


def append_gel_code(current: str, code: str) -> str:
    """Append ``code`` to an existing gel expression using the canonical ``' + '``."""
    cur = str(current).strip()
    add = str(code).strip()
    if not add:
        return cur
    if not cur:
        return add
    return f"{cur} + {add}"


def remove_gel_at(expr: str, index: int) -> str:
    """Remove the filter at ``index`` from a gel stack expression."""
    slots = split_gel_tokens(expr)
    if not (0 <= index < len(slots)):
        return str(expr).strip()
    remaining = [tok for i, (tok, _sw) in enumerate(slots) if i != index]
    return " + ".join(remaining)


def parse_gel_stack(expr: str) -> tuple[GelSwatch, ...]:
    """Parse a single or stacked gel expression (e.g. 'L201 + L119', '154 269 dents228')
    into resolved ``GelSwatch`` entries."""
    return tuple(sw for _tok, sw in split_gel_tokens(expr) if sw is not None)


def resolve_gel_stack(expr: str) -> ResolvedGelStack:
    """Resolve a single or stacked gel expression using subtractive linear RGB
    mixing, multiplicative transmission Y%, and cumulative optical diffusion."""
    swatches = parse_gel_stack(expr)
    if not swatches:
        return ResolvedGelStack()

    lin_r, lin_g, lin_b = 1.0, 1.0, 1.0
    color_count = 0
    trans_y: Optional[float] = None
    diff: tuple[float, float, float, float] | None = None

    for sw in swatches:
        trans_y = (
            sw.transmission_y
            if trans_y is None
            else max(0.1, min(100.0, trans_y * sw.transmission_y / 100.0))
        )
        if sw.diffusion is not None:
            d = sw.diffusion
            if diff is None:
                diff = d
            else:
                diff = (
                    min(45.0, diff[0] + d[0]),
                    max(diff[1], d[1]),
                    max(diff[2], d[2]),
                    max(diff[3], d[3]),
                )
        else:
            r, g, b = sw.rgb
            lin_r *= _srgb_to_linear(r)
            lin_g *= _srgb_to_linear(g)
            lin_b *= _srgb_to_linear(b)
            color_count += 1

    if color_count > 0:
        peak = max(lin_r, lin_g, lin_b)
        if peak > 1e-6:
            lin_r /= peak
            lin_g /= peak
            lin_b /= peak
        rgb: RGB = (
            _linear_to_srgb(lin_r),
            _linear_to_srgb(lin_g),
            _linear_to_srgb(lin_b),
        )
    else:
        # Pure diffusion stack: keep swatch's neutral tint for UI display
        rgb = swatches[0].rgb

    return ResolvedGelStack(
        swatches=swatches,
        rgb=rgb,
        hex_color=_rgb_to_hex(rgb),
        transmission_y=trans_y,
        diffusion=diff,
    )


def resolve_gel_hex(code: str) -> str:
    """Resolve a single or stacked gel expression to '#rrggbb' hex color, or ''."""
    return resolve_gel_stack(code).hex_color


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
