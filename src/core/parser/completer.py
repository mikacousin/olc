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
"""Intelligent auto-completion engine for lighting console command lines."""

from __future__ import annotations

import dataclasses
import typing

from olc.core.parser.executor import COLOR_PRESETS
from olc.core.parser.lexer import CommandLexer, LexerError
from olc.core.parser.parser import CommandParser
from olc.core.parser.tokens import TokenType

if typing.TYPE_CHECKING:
    from olc.show.lightshow import LightShow


@dataclasses.dataclass(frozen=True)
class CompletionResult:
    """Outcome of a command line auto-completion attempt."""

    new_text: str
    candidates: list[str]
    prefix: str
    has_completed: bool


TOKEN_TO_KEYWORD: dict[TokenType, str] = {
    TokenType.CHANNEL: "CHANNEL",
    TokenType.THRU: "THRU",
    TokenType.AT: "AT",
    TokenType.FULL: "FULL",
    TokenType.OUT: "OUT",
    TokenType.RECORD: "RECORD",
    TokenType.UPDATE: "UPDATE",
    TokenType.CUE: "CUE",
    TokenType.PART: "PART",
    TokenType.SEQUENCE: "SEQUENCE",
    TokenType.GROUP: "GROUP",
    TokenType.ALL: "ALL",
    TokenType.ODD: "ODD",
    TokenType.EVEN: "EVEN",
    TokenType.TIME: "TIME",
    TokenType.DELAY: "DELAY",
    TokenType.WAIT: "WAIT",
    TokenType.GOTO: "GOTO",
    TokenType.BLOCK: "BLOCK",
    TokenType.UNBLOCK: "UNBLOCK",
    TokenType.DELETE: "DELETE",
    TokenType.SNEAK: "SNEAK",
    TokenType.INDEPENDENT: "INDEPENDENT",
    TokenType.PATCH: "PATCH",
    TokenType.UNPATCH: "UNPATCH",
    TokenType.CHECK: "CHECK",
    TokenType.EFFECT: "EFFECT",
    TokenType.STOP: "STOP",
    TokenType.RATE: "RATE",
    TokenType.SIZE: "SIZE",
    TokenType.GROUPS: "GROUPS",
    TokenType.BLOCKS: "BLOCKS",
    TokenType.WINGS: "WINGS",
    TokenType.LABEL: "LABEL",
    TokenType.PLUS: "+",
    TokenType.MINUS: "-",
    TokenType.SLASH: "/",
    TokenType.POSITION: "POSITION",
    TokenType.INTENSITY: "INTENSITY",
    TokenType.PALETTE: "PALETTE",
    TokenType.PRESET: "PRESET",
    TokenType.BEAM: "BEAM",
    TokenType.PAN: "PAN",
    TokenType.TILT: "TILT",
    TokenType.COLOR: "COLOR",
    TokenType.ZOOM: "ZOOM",
    TokenType.FOCUS: "FOCUS",
    TokenType.IRIS: "IRIS",
    TokenType.STROBE: "STROBE",
    TokenType.CCT: "CCT",
    TokenType.GOBO: "GOBO",
    TokenType.PRISM: "PRISM",
    TokenType.COLOR_WHEEL: "COLOR_WHEEL",
    TokenType.GOBO_WHEEL: "GOBO_WHEEL",
}

KEYWORD_PRIORITY: list[str] = [
    "THRU",
    "AT",
    "FULL",
    "OUT",
    "+",
    "-",
    "/",
    "CUE",
    "GROUP",
    "ALL",
    "ODD",
    "EVEN",
    "RECORD",
    "UPDATE",
    "GOTO",
    "BLOCK",
    "UNBLOCK",
    "DELETE",
    "SNEAK",
    "INDEPENDENT",
    "PATCH",
    "UNPATCH",
    "CHECK",
    "EFFECT",
    "STOP",
    "RATE",
    "SIZE",
    "GROUPS",
    "BLOCKS",
    "WINGS",
    "TIME",
    "DELAY",
    "WAIT",
    "LABEL",
    "PALETTE",
    "PRESET",
    "INTENSITY",
    "POSITION",
    "BEAM",
    "PAN",
    "TILT",
    "COLOR",
    "ZOOM",
    "FOCUS",
    "IRIS",
    "STROBE",
    "CCT",
    "GOBO",
    "PRISM",
    "COLOR_WHEEL",
    "GOBO_WHEEL",
    "TIME",
    "DELAY",
    "PART",
]


# pylint: disable=too-many-instance-attributes
class CommandCompleter:
    """Calculates auto-completions based on grammar expectations and show context."""

    def __init__(
        self, parser: CommandParser, lightshow: LightShow | None = None
    ) -> None:
        """Initialize the completer.

        Args:
            parser: CommandParser instance providing get_expected_tokens().
            lightshow: Optional LightShow instance providing cues and groups.
        """
        self.parser = parser
        self.lightshow = lightshow
        self.lexer = CommandLexer()

        # Cycling state
        self._in_cycle: bool = False
        self._cycle_index: int = 0
        self._cycle_candidates: list[str] = []
        self._cycle_text_before: str = ""
        self._cycle_prefix: str = ""
        self._last_completed_text: str = ""

    def reset_cycle(self) -> None:
        """Reset consecutive Tab completion cycling state."""
        self._in_cycle = False
        self._cycle_index = 0
        self._cycle_candidates = []
        self._cycle_text_before = ""
        self._cycle_prefix = ""
        self._last_completed_text = ""

    def get_candidates(self, text: str) -> tuple[str, str, list[str]]:
        """Inspect command text and return (text_before, prefix, candidates).

        Args:
            text: Current raw command line buffer.

        Returns:
            Tuple of (text_before, prefix, sorted_candidates).
        """
        trimmed = text.strip()
        if not trimmed:
            # Empty input: return root level commands
            expected = self.parser.get_expected_tokens("")
            candidates = self._tokens_to_candidates(expected)
            return ("", "", self._sort_candidates(candidates))

        # Check if the text ends with space (explicit continuation)
        if text.endswith(" "):
            expected = self.parser.get_expected_tokens(trimmed)
            candidates = self._tokens_to_candidates(expected, context=trimmed)
            text_before = text
            return (text_before, "", self._sort_candidates(candidates))

        # Check if the entire trimmed string is already a complete, valid token
        # (e.g. user typed '1', '10', '1 AT', 'GOTO CUE') and pressed Tab
        is_complete = self._is_complete_token(trimmed)
        if is_complete:
            expected = self.parser.get_expected_tokens(trimmed)
            candidates = self._tokens_to_candidates(expected, context=trimmed)
            if candidates:
                text_before = trimmed + " "
                return (text_before, "", self._sort_candidates(candidates))

        # Partial token under cursor
        last_space_idx = text.rfind(" ")
        if last_space_idx == -1:
            context = ""
            prefix = text
            text_before = ""
        else:
            context = text[:last_space_idx].strip()
            prefix = text[last_space_idx + 1 :]
            text_before = text[: last_space_idx + 1]

        expected = self.parser.get_expected_tokens(context)
        all_candidates = self._tokens_to_candidates(expected, context=context)
        prefix_upper = prefix.upper()

        matching = [c for c in all_candidates if c.upper().startswith(prefix_upper)]
        return (text_before, prefix, self._sort_candidates(matching))

    def complete(self, text: str) -> CompletionResult:
        """Perform auto-completion or advance Tab cycle.

        Args:
            text: Current command line buffer string.

        Returns:
            CompletionResult with the substituted text and candidates.
        """
        # 1. Continue existing Tab cycle if text matches last output
        if self._in_cycle and text == self._last_completed_text:
            if not self._cycle_candidates:
                return CompletionResult(text, [], self._cycle_prefix, False)

            self._cycle_index = (self._cycle_index + 1) % len(self._cycle_candidates)
            candidate = self._cycle_candidates[self._cycle_index]
            new_text = f"{self._cycle_text_before}{candidate} "
            self._last_completed_text = new_text
            return CompletionResult(
                new_text,
                self._cycle_candidates,
                self._cycle_prefix,
                True,
            )

        # 2. Fresh completion attempt
        text_before, prefix, candidates = self.get_candidates(text)
        if not candidates:
            self.reset_cycle()
            return CompletionResult(text, [], prefix, False)

        self._in_cycle = True
        self._cycle_index = 0
        self._cycle_candidates = candidates
        self._cycle_text_before = text_before
        self._cycle_prefix = prefix

        candidate = candidates[0]
        new_text = f"{text_before}{candidate} "
        self._last_completed_text = new_text
        return CompletionResult(new_text, candidates, prefix, True)

    def _is_complete_token(self, text: str) -> bool:
        """Return True if text forms a complete token/phrase allowing continuation."""
        try:
            tokens = self.lexer.tokenize(text)
            if not tokens or tokens[-1].type != TokenType.EOF:
                return False
            active = tokens[:-1]
            if not active:
                return False
            # Numbers, AT, FULL, OUT, ALL, CUE are complete tokens
            return active[-1].type in (
                TokenType.NUMBER,
                TokenType.AT,
                TokenType.FULL,
                TokenType.OUT,
                TokenType.ALL,
                TokenType.CUE,
                TokenType.GROUP,
                TokenType.PALETTE,
                TokenType.PRESET,
                TokenType.IP,
                TokenType.FP,
                TokenType.CP,
                TokenType.BP,
                TokenType.EFFECT,
                TokenType.STOP,
                TokenType.RATE,
                TokenType.SIZE,
                TokenType.GROUPS,
                TokenType.BLOCKS,
                TokenType.WINGS,
                TokenType.LABEL,
            )
        except LexerError:
            return False

    def _tokens_to_candidates(
        self, expected: list[TokenType], context: str = ""
    ) -> list[str]:
        """Convert TokenType list and context into string candidates."""
        candidates: list[str] = []

        for tok in expected:
            if tok in TOKEN_TO_KEYWORD:
                candidates.append(TOKEN_TO_KEYWORD[tok])

        context_upper = context.upper().split()
        last_keyword = context_upper[-1] if context_upper else ""

        # Contextual show entities: Cues
        if TokenType.NUMBER in expected and last_keyword == "CUE" and self.lightshow:
            cues = self._get_show_cue_candidates()
            candidates.extend(cues)

        # Contextual show entities: Groups (and GROUP PRESET / IP / FP / CP / BP)
        if TokenType.NUMBER in expected and last_keyword == "GROUP":
            if self.lightshow:
                groups = self._get_show_group_candidates()
                candidates = groups + candidates
            candidates.extend(["PRESET", "IP", "FP", "CP", "BP"])

        # Contextual show entities: Palettes & Presets
        if TokenType.NUMBER in expected and self.lightshow:
            palettes = self._get_show_palette_candidates(context_upper)
            candidates.extend(palettes)

        # Contextual show entities: Effects
        if (
            TokenType.NUMBER in expected
            and last_keyword in ("EFFECT", "FX")
            and self.lightshow
        ):
            candidates.extend(self._get_show_effect_candidates())

        # Contextual presets: Colors
        if TokenType.HEX_COLOR in expected and last_keyword in ("COLOR", "COLOUR"):
            candidates.extend(COLOR_PRESETS.keys())

        return list(dict.fromkeys(candidates))

    def _get_show_cue_candidates(self) -> list[str]:
        """Extract existing cue identifiers from the active LightShow."""
        if not self.lightshow:
            return []
        iter_fn = getattr(self.lightshow, "iter_all_cues", None)
        cues_iter = iter_fn() if callable(iter_fn) else ()
        res: list[str] = []
        for cue in cues_iter:
            num = getattr(cue, "number", None)
            cid = num if isinstance(num, (int, float)) else getattr(cue, "id", None)
            if isinstance(cid, (int, float)) and float(cid) > 0.0:
                if float(cid).is_integer():
                    formatted = str(int(cid))
                else:
                    formatted = str(cid)
                if formatted not in res:
                    res.append(formatted)
        return res

    def _get_show_group_candidates(self) -> list[str]:
        """Extract existing group identifiers from the active LightShow."""
        if not self.lightshow or not hasattr(self.lightshow, "groups"):
            return []
        groups_obj = self.lightshow.groups
        groups_dict = getattr(groups_obj, "groups", None)
        if isinstance(groups_dict, dict):
            return [str(k) for k in sorted(groups_dict.keys())]
        res: list[str] = []
        for grp in groups_obj:
            idx = getattr(grp, "index", None)
            if idx is None:
                continue
            formatted = (
                str(int(idx))
                if isinstance(idx, (int, float)) and float(idx).is_integer()
                else str(idx)
            )
            if formatted not in res:
                res.append(formatted)
        return res

    def _get_show_palette_candidates(self, context_upper: list[str]) -> list[str]:
        """Extract existing palette/preset numbers matching the typed category."""
        if (
            not context_upper
            or not self.lightshow
            or not hasattr(self.lightshow, "palettes")
        ):
            return []

        shorthand_cat_map = {
            "PRESET": "preset",
            "PR": "preset",
            "IP": "intensity",
            "FP": "focus",
            "CP": "color",
            "BP": "beam",
        }
        full_cat_map = {
            "INTENSITY": "intensity",
            "INTENS": "intensity",
            "FOCUS": "focus",
            "COLOR": "color",
            "COLOUR": "color",
            "BEAM": "beam",
        }
        last_kw = context_upper[-1]
        category = shorthand_cat_map.get(last_kw)
        if (
            category is None
            and last_kw in ("PALETTE", "PAL")
            and len(context_upper) >= 2
        ):
            category = full_cat_map.get(context_upper[-2])
        if category is None:
            return []

        palettes_mgr = self.lightshow.palettes
        if not hasattr(palettes_mgr, "list_by_category"):
            return []

        res: list[str] = []
        for pal in palettes_mgr.list_by_category(category):
            num = getattr(pal, "number", None)
            if not isinstance(num, (int, float)):
                continue
            formatted = str(int(num)) if float(num).is_integer() else str(num)
            if formatted not in res:
                res.append(formatted)
        return res

    def _get_show_effect_candidates(self) -> list[str]:
        """Extract existing effect identifiers from the active LightShow."""
        if not self.lightshow or not hasattr(self.lightshow, "effects"):
            return []
        effects_mgr = self.lightshow.effects
        if not hasattr(effects_mgr, "all"):
            return []
        res: list[str] = []
        for eff in effects_mgr.all():
            num = getattr(eff, "number", None)
            if not isinstance(num, (int, float)):
                continue
            formatted = str(int(num)) if float(num).is_integer() else str(num)
            if formatted not in res:
                res.append(formatted)
        return res

    def _sort_candidates(self, candidates: list[str]) -> list[str]:
        """Sort candidates putting show numbers first, then high-priority keywords."""
        priority_map = {kw: idx for idx, kw in enumerate(KEYWORD_PRIORITY)}
        return sorted(
            candidates,
            key=lambda c: (
                -1
                if c.replace(".", "", 1).isdigit()
                else priority_map.get(c.upper(), 100),
                c,
            ),
        )
