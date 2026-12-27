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
"""Unit tests for CommandLine actions (append_char, clear, set)."""
# pylint: disable=protected-access,import-outside-toplevel

from __future__ import annotations

from unittest.mock import MagicMock

import pytest

from olc.actions.commandline import CommandLineAppendCharAction
from olc.core.app import CoreApplication


def test_commandline_append_char_execution_not_in_undo() -> None:
    """Test append_char appends character and does not pollute undo history."""
    settings = MagicMock()
    app = CoreApplication(settings)

    assert app.commandline.get_string() == ""

    app.action_registry.execute("commandline.append_char", "1")
    assert app.commandline.get_string() == "CHANNEL 1"
    action = app.action_registry.get("commandline.append_char")
    assert action.get_feedback_state() == {"text": "CHANNEL 1"}

    app.action_registry.execute("commandline.append_char", "2")
    assert app.commandline.get_string() == "CHANNEL 12"

    app.action_registry.execute("commandline.append_char", ".")
    assert app.commandline.get_string() == "CHANNEL 12."

    # Keystrokes must not be recorded in console undo stack
    assert len(app.history.undo_stack) == 0


def test_commandline_clear_execution_not_in_undo() -> None:
    """Test clear resets commandline and does not pollute undo history."""
    settings = MagicMock()
    app = CoreApplication(settings)

    app.commandline.set_string("123")
    assert app.commandline.get_string() == "123"

    app.action_registry.execute("commandline.clear")
    assert app.commandline.get_string() == ""
    action = app.action_registry.get("commandline.clear")
    assert action.get_feedback_state() == {"text": ""}

    # Clear must not be recorded in console undo stack
    assert len(app.history.undo_stack) == 0


def test_commandline_set_execution_not_in_undo() -> None:
    """Test set replaces commandline string and does not pollute undo history."""
    settings = MagicMock()
    app = CoreApplication(settings)

    app.commandline.set_string("hello")

    app.action_registry.execute("commandline.set", "world")
    assert app.commandline.get_string() == "world"
    action = app.action_registry.get("commandline.set")
    assert action.get_feedback_state() == {"text": "world"}

    # Set must not be recorded in console undo stack
    assert len(app.history.undo_stack) == 0


def test_commandline_append_char_keyword_and_unchanged() -> None:
    """Test append_char with keyword parameter and unchanged edge cases."""
    settings = MagicMock()
    app = CoreApplication(settings)

    action = app.action_registry.get("commandline.append_char")
    assert isinstance(action, CommandLineAppendCharAction)
    action.configure(char="9")
    action.execute()
    assert app.commandline.get_string() == "CHANNEL 9"

    # Setting identical text should not be undoable
    app.action_registry.execute("commandline.set", "9")
    set_action = app.action_registry.get("commandline.set")
    assert set_action.can_undo is False


def test_commandline_execute_backspace_and_history() -> None:
    """Test execute, backspace, and history navigation actions."""
    settings = MagicMock()
    app = CoreApplication(settings)

    # 1. Backspace (digit-by-digit for active number, token-based for keywords)
    app.commandline.set_string("123")
    app.action_registry.execute("commandline.backspace")
    assert app.commandline.get_string() == "12"

    app.commandline.set_string("CHANNEL ")
    app.action_registry.execute("commandline.backspace")
    assert app.commandline.get_string() == ""

    # 2. Execute command
    app.commandline.set_string("1 THRU 4")
    app.action_registry.execute("commandline.execute")
    # On success, buffer is cleared and selection is updated
    assert app.commandline.get_string() == ""
    assert app.selected_channels == [1, 2, 3, 4]

    # 3. History recall
    app.action_registry.execute("commandline.history_prev")
    assert app.commandline.get_string() == "1 THRU 4"

    app.action_registry.execute("commandline.history_next")
    assert app.commandline.get_string() == ""


def test_window_key_controller_handling() -> None:
    """Test Window._on_key_controller_pressed routes keys and handles shortcuts."""
    import gi

    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk  # noqa: E402

    from olc.gtk3.window import Window  # noqa: E402

    win = Window.__new__(Window)
    win.get_focus = MagicMock(return_value=None)
    mock_app = MagicMock()
    win.get_application = MagicMock(return_value=mock_app)
    win.live_view = MagicMock()

    # Digits from keypad
    no_mod = Gdk.ModifierType(0)
    ret = win._on_key_controller_pressed(MagicMock(), Gdk.KEY_KP_5, 0, no_mod)
    assert ret is True
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", "5"
    )

    # Enter
    ret = win._on_key_controller_pressed(MagicMock(), Gdk.KEY_Return, 0, no_mod)
    assert ret is True
    mock_app.core.action_registry.execute.assert_called_with("commandline.execute")

    # BackSpace
    ret = win._on_key_controller_pressed(MagicMock(), Gdk.KEY_BackSpace, 0, no_mod)
    assert ret is True
    mock_app.core.action_registry.execute.assert_called_with("commandline.backspace")


def test_virtual_console_commandline_buttons() -> None:
    """Test VirtualConsoleWindow button handlers trigger commandline actions."""
    from olc.gtk3.virtual_console import VirtualConsoleWindow

    mock_app = MagicMock()
    mock_app.core.commandline = MagicMock()
    mock_app.core.action_registry = MagicMock()
    mock_app.core.midi = None

    vc = VirtualConsoleWindow.__new__(VirtualConsoleWindow)
    vc.app = mock_app
    vc.commandline = mock_app.core.commandline

    # Test enter
    vc._on_enter(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with("commandline.execute")

    # Test backspace
    vc._on_backspace(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with("commandline.backspace")

    # Test clear
    vc._on_clear(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with("commandline.clear")

    # Test syntax keywords
    vc._on_goto(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", "GOTO CUE "
    )

    vc._on_delete(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", "DELETE "
    )

    vc._on_full(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", "FULL"
    )

    vc._on_out(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", "OUT"
    )

    vc._on_odd(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", " ODD"
    )

    vc._on_even(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", " EVEN"
    )

    vc._on_block(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", " BLOCK"
    )

    vc.commandline.get_string.return_value = ""
    vc._on_sneak(MagicMock())
    mock_app.core.action_registry.execute.assert_called_with(
        "commandline.append_char", "SNEAK "
    )


@pytest.mark.gui
def test_virtual_console_button_sensitivity() -> None:
    """Test VirtualConsoleWindow updates button sensitivity based on command text."""
    from olc.core.parser.tokens import TokenType
    from olc.gtk3.virtual_console import VirtualConsoleWindow
    from olc.gtk3.widgets.button import ButtonWidget

    mock_app = MagicMock()
    mock_app.core.midi = None

    vc = VirtualConsoleWindow.__new__(VirtualConsoleWindow)
    vc.app = mock_app

    # Create dummy buttons
    buttons = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "dot",
        "slash",
        "channel",
        "cue",
        "group",
        "address",
        "enter",
        "thru",
        "plus",
        "minus",
        "all",
        "odd",
        "even",
        "at_level",
        "full",
        "out",
        "clear",
        "percent_plus",
        "percent_minus",
        "block",
        "unblock",
        "backspace",
        "record",
        "update",
        "delete",
        "goto",
        "time",
        "delay",
        "sneak",
        "park",
        "unpark",
        "undo",
        "redo",
        "home",
        "locate",
        "position",
        "focus",
        "color",
        "beam",
        "seq",
    ]
    for b in buttons:
        setattr(vc, b, ButtonWidget(b))
    vc.queue_draw = MagicMock()

    # 1. Empty commandline
    vc.commandline = MagicMock()
    vc.commandline.get_string.return_value = ""
    vc.commandline.parser.get_expected_tokens.return_value = [
        TokenType.NUMBER,
        TokenType.GROUP,
        TokenType.ALL,
        TokenType.RECORD,
        TokenType.GOTO,
        TokenType.DELETE,
        TokenType.SNEAK,
    ]
    vc.update_button_sensitivity()

    # Digits and All, Delete, Goto, Sneak should be sensitive
    assert vc.one.get_sensitive() is True
    assert vc.all.get_sensitive() is True
    assert vc.delete.get_sensitive() is True
    assert vc.sneak.get_sensitive() is True
    # Enter and Thru should NOT be sensitive when empty
    assert vc.enter.get_sensitive() is False
    assert vc.thru.get_sensitive() is False
    assert vc.at_level.get_sensitive() is False

    # 2. After typing "1"
    vc.commandline.get_string.return_value = "1"
    vc.commandline.parser.get_expected_tokens.return_value = [
        TokenType.THRU,
        TokenType.PLUS,
        TokenType.MINUS,
        TokenType.AT,
        TokenType.NUMBER,
    ]
    vc.update_button_sensitivity()

    assert vc.one.get_sensitive() is True
    assert vc.two.get_sensitive() is True
    assert vc.enter.get_sensitive() is True
    assert vc.thru.get_sensitive() is True
    assert vc.at_level.get_sensitive() is True
    assert vc.delete.get_sensitive() is False
    assert vc.sneak.get_sensitive() is False

    # 3. Test ButtonWidget respects sensitive state on press and release
    btn = ButtonWidget("Test")
    btn.set_sensitive(False)
    clicked_mock = MagicMock()
    btn.connect("clicked", clicked_mock)
    btn.on_press(MagicMock(), MagicMock())
    btn.on_release(MagicMock(), MagicMock())
    clicked_mock.assert_not_called()
    assert btn.pressed is False

    # Test state-flags-changed resets pressed
    btn.set_sensitive(True)
    btn.on_press(MagicMock(), MagicMock())
    assert btn.pressed is True
    btn.set_sensitive(False)
    assert btn.pressed is False


@pytest.mark.gui
def test_commandline_widget_rendering_and_events() -> None:
    """Test CommandLineWidget prompt, Pango markup rendering, and error feedback."""
    from olc.gtk3.widgets.commandline import CommandLineWidget

    settings = MagicMock()
    app = CoreApplication(settings)
    mock_gui_app = MagicMock()
    mock_gui_app.core = app

    widget = CommandLineWidget(mock_gui_app)

    # 1. Prompt check
    assert "Live &gt;" in widget.prompt_label.get_label()

    # 2. Typing in command line updates markup
    widget._on_changed_ui("1 THRU 5 AT 80")
    label_text = widget.command_label.get_label()
    assert "THRU" in label_text
    assert "AT" in label_text
    assert "80" in label_text

    # 3. Error feedback rendering
    widget._on_error_ui("Syntax Error: Unknown token")
    error_text = widget.feedback_label.get_label()
    assert "⚠ Syntax Error: Unknown token" in error_text

    # 4. Input change clears error feedback
    widget._on_changed_ui("1")
    assert widget.feedback_label.get_label() == ""

    # 5. Success execution feedback
    widget._on_executed_ui("Cue 1 recorded")
    assert "Cue 1 recorded" in widget.feedback_label.get_label()

    # 6. Suggestions pill feedback
    widget._on_suggestions_ui(["THRU", "AT", "+", "-"])
    sugg_text = widget.feedback_label.get_label()
    assert "THRU" in sugg_text
    assert "AT" in sugg_text

    # 7. Cleanup
    widget.destroy()


def test_commandline_autocomplete_action() -> None:
    """Test commandline.autocomplete action execution."""
    settings = MagicMock()
    app = CoreApplication(settings)

    app.action_registry.execute("commandline.set", "1")
    app.action_registry.execute("commandline.autocomplete")
    # Must complete to '1 THRU '
    assert app.commandline.get_string() == "1 THRU "
