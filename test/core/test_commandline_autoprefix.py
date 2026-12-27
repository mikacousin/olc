# -*- coding: utf-8 -*-
"""Tests for smart command line auto-prefixing and backspace behavior."""

from __future__ import annotations

from unittest.mock import MagicMock

from olc.actions.commandline import CommandLineAppendCharAction
from olc.core.app import CoreApplication


def _make_app() -> CoreApplication:
    settings = MagicMock()
    settings.get_double.return_value = 0.0
    settings.get_int.return_value = 0
    settings.get_boolean.return_value = False
    settings.get_string.return_value = ""
    app = CoreApplication(settings)
    app.lightshow.patch.patch_empty()
    return app


def test_bare_digit_on_empty_line_inserts_channel() -> None:
    """Typing a digit on an empty line inserts 'CHANNEL ' before the digit."""
    app = _make_app()
    cl = app.commandline

    cl.add_string("1")
    assert cl.get_string() == "CHANNEL 1"

    cl.add_string("2")
    assert cl.get_string() == "CHANNEL 12"

    cl.add_string(" AT 50")
    assert cl.get_string() == "CHANNEL 12 AT 50"


def test_bare_digit_after_record_update_goto_inserts_cue() -> None:
    """Typing a bare digit after RECORD, UPDATE, or GOTO inserts 'CUE '."""
    app = _make_app()
    cl = app.commandline

    cl.set_string("RECORD ")
    cl.add_string("5")
    assert cl.get_string() == "RECORD CUE 5"

    cl.set_string("UPDATE")
    cl.add_string("5")
    assert cl.get_string() == "UPDATE CUE 5"

    cl.set_string("GOTO ")
    cl.add_string("3")
    assert cl.get_string() == "GOTO CUE 3"

    cl.set_string("CHANNEL 1 RECORD ")
    cl.add_string("5")
    assert cl.get_string() == "CHANNEL 1 RECORD CUE 5"


def test_decimal_cue_number_and_smart_backspace() -> None:
    """Decimal cue numbers preserve the auto-prefix span until last digit erased."""
    app = _make_app()
    cl = app.commandline

    cl.set_string("RECORD ")
    cl.add_string("1")
    cl.add_string(".")
    cl.add_string("5")
    assert cl.get_string() == "RECORD CUE 1.5"

    cl.backspace()
    assert cl.get_string() == "RECORD CUE 1."

    cl.backspace()
    assert cl.get_string() == "RECORD CUE 1"

    cl.backspace()
    assert cl.get_string() == "RECORD "


def test_non_interference_with_keywords_delete_and_text_mode() -> None:
    """Explicit keywords, DELETE, and LABEL text mode are never auto-prefixed."""
    app = _make_app()
    cl = app.commandline

    # UPDATE PRESET 100
    cl.set_string("UPDATE ")
    cl.add_string("PRESET ")
    cl.add_string("100")
    assert cl.get_string() == "UPDATE PRESET 100"

    # RECORD GROUP 3
    cl.set_string("RECORD ")
    cl.add_string("GROUP ")
    cl.add_string("3")
    assert cl.get_string() == "RECORD GROUP 3"

    # DELETE 5 (never auto-insert CUE)
    cl.set_string("DELETE ")
    cl.add_string("5")
    assert cl.get_string() == "DELETE 5"

    # LABEL text mode
    cl.set_string("LABEL CUE 1 ")
    cl.add_string("Scene 2")
    assert cl.get_string() == "LABEL CUE 1 Scene 2"

    cl.set_string("LABEL CUE 1 ")
    cl.add_string("1")
    assert cl.get_string() == "LABEL CUE 1 1"


def test_smart_backspace_removes_auto_prefix_but_keeps_manual_prefix() -> None:
    """Erasing the last digit removes an auto-inserted prefix, not a manual one."""
    app = _make_app()
    cl = app.commandline

    # Auto CHANNEL 1 -> ""
    cl.add_string("1")
    assert cl.get_string() == "CHANNEL 1"
    cl.backspace()
    assert cl.get_string() == ""

    # Auto CHANNEL 12 -> CHANNEL 1 -> ""
    cl.add_string("1")
    cl.add_string("2")
    assert cl.get_string() == "CHANNEL 12"
    cl.backspace()
    assert cl.get_string() == "CHANNEL 1"
    cl.backspace()
    assert cl.get_string() == ""

    # Auto UPDATE CUE 5 -> UPDATE -> can type PRESET 5
    cl.set_string("UPDATE ")
    cl.add_string("5")
    assert cl.get_string() == "UPDATE CUE 5"
    cl.backspace()
    assert cl.get_string() == "UPDATE "
    cl.add_string("PRESET ")
    cl.add_string("5")
    assert cl.get_string() == "UPDATE PRESET 5"

    # Manual CHANNEL 1 -> CHANNEL (does not erase manual keyword)
    cl.set_string("CHANNEL ")
    cl.add_string("1")
    assert cl.get_string() == "CHANNEL 1"
    cl.backspace()
    assert cl.get_string() == "CHANNEL "


def test_append_char_action_syncs_text() -> None:
    """CommandLineAppendCharAction.text matches the auto-prefixed result."""
    app = _make_app()
    action = app.action_registry.get("commandline.append_char")
    assert isinstance(action, CommandLineAppendCharAction)
    action.configure("1")
    action.execute()
    assert app.commandline.get_string() == "CHANNEL 1"
    assert getattr(action, "text", None) == "CHANNEL 1"
