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
"""Logical command line state model and execution coordinator."""

from __future__ import annotations

import re
import typing
from gettext import gettext as _

from olc.core.parser.completer import CommandCompleter, CompletionResult
from olc.core.parser.executor import CommandExecutor, CommandResult
from olc.core.parser.lexer import CommandLexer
from olc.core.parser.parser import CommandParser, CommandSyntaxError

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication


_VERB_LABEL_PREFIX_RE = re.compile(
    r"^(\s*LABEL\s+(?:SEQ|SEQUENCE|GROUP)\s+\d+(?:\.\d+)?\s+)(.*)$",
    re.IGNORECASE,
)
_NOUN_LABEL_PREFIX_RE = re.compile(r"^(.+?\s+LABEL\s+)(.*)$", re.IGNORECASE)
_TEXT_MODE_EMPTY_TAIL_RE = re.compile(
    r"(?:^\s*LABEL\s+(?:SEQ|SEQUENCE|GROUP)\s+\d+(?:\.\d+)?|\S\s+LABEL)\s+$",
    re.IGNORECASE,
)
_CUE_AUTO_PREFIX_VERBS: frozenset[str] = frozenset({"RECORD", "UPDATE", "GOTO"})


def is_commandline_text_mode(text: str) -> bool:
    """Return True when *text* expects free-form label characters."""
    if not isinstance(text, str) or not text:
        return False
    if text.count('"') % 2 == 1:
        return True
    if _VERB_LABEL_PREFIX_RE.match(text):
        return True
    return bool(_NOUN_LABEL_PREFIX_RE.match(text))


def normalize_label_command(raw_cmd: str) -> str:
    """Auto-close unclosed quotes and quote unquoted multi-word LABEL arguments."""
    if not isinstance(raw_cmd, str):
        return ""
    cmd = raw_cmd.strip()
    if not cmd:
        return cmd
    if cmd.count('"') % 2 == 1:
        cmd += '"'
    for pattern in (_VERB_LABEL_PREFIX_RE, _NOUN_LABEL_PREFIX_RE):
        match = pattern.match(cmd)
        if match:
            prefix, tail = match.group(1), match.group(2).strip()
            if tail and not (tail.startswith('"') and tail.endswith('"')):
                escaped = tail.replace('"', '\\"')
                return f'{prefix}"{escaped}"'
            return cmd
    return cmd


def trailing_patch_keyword(text: str) -> str | None:
    """Return 'PATCH' or 'UNPATCH' if *text* ends with that isolated keyword."""
    upper_words = text.rstrip().upper().split()
    if upper_words and upper_words[-1] in ("PATCH", "UNPATCH"):
        return upper_words[-1]
    return None


_PURE_SELECTION_RE = re.compile(
    r"^\s*(?:(?:CHANNEL|CHAN)\s+)?\d+(?:\s*(?:THRU|\+|-)\s*\d+)*\s*$",
    re.IGNORECASE,
)


def is_commandline_pure_selection(text: str) -> bool:
    """Return True if *text* is empty or a pure channel selection expression."""
    stripped = text.strip()
    if not stripped:
        return True
    return bool(_PURE_SELECTION_RE.match(stripped))


def format_channels_for_commandline(channels: typing.Sequence[int]) -> str:
    """Format selected 1-based channel numbers into a compact CLI selection.

    Examples:
        [] -> ""
        [5] -> "CHANNEL 5 "
        [1, 2] -> "CHANNEL 1 + 2 "
        [1, 2, 3, 4] -> "CHANNEL 1 THRU 4 "
        [1, 2, 3, 7] -> "CHANNEL 1 THRU 3 + 7 "
    """
    unique = sorted({int(ch) for ch in channels if int(ch) > 0})
    if not unique:
        return ""

    parts: list[str] = []
    start = unique[0]
    end = unique[0]
    for ch in unique[1:]:
        if ch == end + 1:
            end = ch
        else:
            if end - start >= 2:
                parts.append(f"{start} THRU {end}")
            elif end == start + 1:
                parts.append(f"{start} + {end}")
            else:
                parts.append(str(start))
            start = ch
            end = ch
    if end - start >= 2:
        parts.append(f"{start} THRU {end}")
    elif end == start + 1:
        parts.append(f"{start} + {end}")
    else:
        parts.append(str(start))

    return f"CHANNEL {' + '.join(parts)} "


def toggle_patch_keyword(core: CoreApplication) -> None:
    """Toggle trailing PATCH <-> UNPATCH keyword, or append PATCH."""
    curr = core.commandline.get_string()
    stripped = curr.rstrip()
    trailing = trailing_patch_keyword(curr)
    if trailing == "PATCH":
        prefix = stripped[:-5]
        core.action_registry.execute("commandline.set", f"{prefix}UNPATCH ")
    elif trailing == "UNPATCH":
        prefix = stripped[:-7]
        core.action_registry.execute("commandline.set", f"{prefix}PATCH ")
    else:
        spacing = " " if (curr and not curr.endswith(" ")) else ""
        core.action_registry.execute("commandline.append_char", f"{spacing}PATCH ")


def apply_console_keyword(
    app: CoreApplication, keyword: str, trailing_space: bool = True
) -> bool:
    """Append *keyword* or auto-execute on double-tap (FULL FULL, OUT OUT, AT AT).

    Returns:
        True if the command line was auto-executed, False if appended.
    """
    curr = app.commandline.get_string()
    tokens = curr.strip().upper().split()
    kw = keyword.strip().upper()

    if kw == "FULL" and tokens and tokens[-1] == "FULL":
        app.action_registry.execute("commandline.execute")
        return True
    if kw == "OUT" and tokens and tokens[-1] == "OUT":
        app.action_registry.execute("commandline.execute")
        return True
    if kw == "AT" and tokens and tokens[-1] == "AT":
        sep = "" if (not curr or curr.endswith(" ")) else " "
        app.action_registry.execute("commandline.append_char", f"{sep}FULL")
        app.action_registry.execute("commandline.execute")
        return True

    prefix = " " if (curr and not curr.endswith(" ")) else ""
    suffix = " " if trailing_space else ""
    app.action_registry.execute("commandline.append_char", f"{prefix}{keyword}{suffix}")
    return False


class CoreCommandLine:
    """Logical command line state helper, decoupled from the GUI."""

    def __init__(self, app: CoreApplication) -> None:
        """Initialize the logical command line.

        Args:
            app: The core application instance.
        """
        self.app = app
        self._keystring: str = ""
        self.parser = CommandParser()
        self.executor = CommandExecutor(app)
        self.completer = CommandCompleter(self.parser, getattr(app, "lightshow", None))
        self.history: list[str] = []
        self.history_index: int = -1
        self._auto_prefix_span: tuple[int, int] | None = None

    def update(self) -> None:
        """Emit local core events when command line state changes."""
        self.app.emit("commandline.changed", self._keystring)

    def _resolve_auto_prefix(self, string: str) -> str | None:
        """Return 'CHANNEL ' or 'CUE ' when *string* starts with a bare digit."""
        if not string or not string[0].isdigit():
            return None
        if is_commandline_text_mode(self._keystring):
            return None
        if self._keystring.strip() == "":
            return "CHANNEL "
        tokens = self._keystring.strip().upper().split()
        if tokens and tokens[-1] in _CUE_AUTO_PREFIX_VERBS:
            return "CUE " if self._keystring.endswith(" ") else " CUE "
        return None

    def add_string(self, string: str) -> None:
        """Add a string segment to the current command line.

        Args:
            string: The string to append.
        """
        self.completer.reset_cycle()
        prefix = self._resolve_auto_prefix(string)
        if prefix is not None:
            if self._keystring.strip() == "" and self._keystring:
                self._keystring = ""
            start = len(self._keystring)
            self._keystring += prefix
            end = len(self._keystring)
            self._auto_prefix_span = (start, end)
            self._keystring += string
        else:
            is_numeric_continuation = bool(string) and all(
                ch.isdigit() or ch == "." for ch in string
            )
            if not (self._auto_prefix_span is not None and is_numeric_continuation):
                self._auto_prefix_span = None
            self._keystring += string
        self.update()

    def set_string(self, string: str) -> None:
        """Set the exact command line string.

        Args:
            string: The new command line string.
        """
        self.completer.reset_cycle()
        self._auto_prefix_span = None
        self._keystring = string
        self.update()

    def autocomplete(self) -> CompletionResult:
        """Attempt to auto-complete the current command line buffer with Tab.

        Returns:
            CompletionResult containing the outcome and suggestions.
        """
        if self.completer.lightshow is None and hasattr(self.app, "lightshow"):
            self.completer.lightshow = self.app.lightshow

        result = self.completer.complete(self._keystring)
        if result.has_completed:
            self._keystring = result.new_text
            self.update()
        if result.candidates:
            self.app.emit("commandline.suggestions", result.candidates)
        return result

    def get_string(self) -> str:
        """Return the current command line string.

        Returns:
            The raw keystring.
        """
        return self._keystring

    def clear(self) -> None:
        """Clear the current command line buffer."""
        self.completer.reset_cycle()
        self.set_string("")

    def backspace(self) -> None:
        """Remove the last token or active digit from the command line buffer."""
        self.completer.reset_cycle()
        if not self._keystring:
            return

        if is_commandline_text_mode(self._keystring) and not (
            _TEXT_MODE_EMPTY_TAIL_RE.search(self._keystring)
        ):
            self.set_string(self._keystring[:-1])
            return

        matches = list(CommandLexer._TOKEN_RE.finditer(self._keystring))
        non_ws = [m for m in matches if m.lastgroup != "WHITESPACE"]
        if not non_ws:
            self.set_string("")
            return

        last_match = non_ws[-1]
        has_trailing_ws = last_match.end() < len(self._keystring)

        # If the last token is an active number without trailing space, erase by digit
        if (
            self._auto_prefix_span is not None
            and len(self._keystring) >= 2
            and self._keystring.endswith(".")
            and self._keystring[-2].isdigit()
        ):
            _start, end = self._auto_prefix_span
            new_text = self._keystring[:-1]
            if len(new_text) >= end:
                self._keystring = new_text
                self.update()
                return

        if last_match.lastgroup == "NUMBER" and not has_trailing_ws:
            new_text = self._keystring[:-1]
            if self._auto_prefix_span is not None:
                start, end = self._auto_prefix_span
                if new_text == self._keystring[:end]:
                    self.set_string(self._keystring[:start])
                    return
                if len(new_text) > end:
                    self._keystring = new_text
                    self.update()
                    return
            self.set_string(new_text)
            return

        # Otherwise, remove the full token and any trailing whitespace
        self.set_string(self._keystring[: last_match.start()])

    def history_prev(self) -> None:
        """Recall previous command from history."""
        if not self.history:
            return

        if self.history_index == -1:
            self.history_index = len(self.history) - 1
        elif self.history_index > 0:
            self.history_index -= 1

        self.set_string(self.history[self.history_index])

    def history_next(self) -> None:
        """Recall next command from history."""
        if not self.history or self.history_index == -1:
            return

        if self.history_index < len(self.history) - 1:
            self.history_index += 1
            self.set_string(self.history[self.history_index])
        else:
            self.history_index = -1
            self.set_string("")

    def execute(self) -> CommandResult:
        """Parse and execute the current command line buffer.

        Returns:
            CommandResult with execution outcome.
        """
        raw_cmd = self._keystring.strip()
        if not raw_cmd:
            return CommandResult(True, _("Empty command line"))

        # Save to command history
        if not self.history or self.history[-1] != raw_cmd:
            self.history.append(raw_cmd)
        self.history_index = -1

        try:
            normalized_cmd = normalize_label_command(raw_cmd)
            node = self.parser.parse(normalized_cmd)
            with self.app.action_registry.command_context(raw_cmd):
                result = self.executor.execute(node)

            if result.success:
                # Keep active Address/Channel Check displayed, otherwise clear buffer
                if getattr(self.app, "address_check", None) is not None:
                    fmt_fn = getattr(self.app, "format_address_check_command", None)
                    self.set_string(fmt_fn() if callable(fmt_fn) else "")
                elif getattr(self.app, "channel_check", None) is not None:
                    fmt_fn = getattr(self.app, "format_channel_check_command", None)
                    self.set_string(fmt_fn() if callable(fmt_fn) else "")
                else:
                    self.set_string("")
                self.app.emit("commandline.executed", result.message)
            else:
                self.app.emit("commandline.error", result.message)

            return result

        except CommandSyntaxError as exc:
            err_msg = _("Syntax Error: {message}").format(message=exc.message)
            self.app.emit("commandline.error", err_msg)
            return CommandResult(False, err_msg)
