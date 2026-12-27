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
"""Interactive command line prompt widget with real-time syntax highlighting."""

from __future__ import annotations

import html
import typing
from gettext import gettext as _

from gi.repository import GLib, Gtk, Pango

from olc.core.commandline import is_commandline_text_mode
from olc.core.parser.highlighter import highlight_commandline_markup
from olc.gtk3.widgets.common import (
    get_system_font_family,
    register_system_font_listener,
)
from olc.gtk3.widgets.update_summary import UpdateSummaryWidget

if typing.TYPE_CHECKING:
    from olc.gtk3.application import Application


class CommandLineWidget:
    """Rich interactive command line prompt widget with real-time syntax highlighting.

    Displays an industry-standard console prompt (e.g. 'Live > ') with token-colored
    text, monospace typography, cursor indicator, and execution/error feedback.
    """

    def __init__(self, app: Application) -> None:
        """Initialize the CommandLine widget.

        Args:
            app: The main application instance.
        """
        self.app = app

        # Root vertical container: [UpdateSummaryWidget, prompt_row]
        self.widget = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        self.update_summary = UpdateSummaryWidget(app)
        self.widget.pack_start(self.update_summary.widget, False, False, 0)

        self.prompt_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.prompt_box.set_margin_start(8)
        self.prompt_box.set_margin_end(8)
        self.prompt_box.set_margin_top(4)
        self.prompt_box.set_margin_bottom(4)
        self.widget.pack_start(self.prompt_box, False, False, 0)

        # Context prompt badge (Live > )
        self.prompt_label = Gtk.Label()
        self.prompt_label.set_markup(
            '<span foreground="#FFD54F" weight="bold">Live &gt; </span>'
        )
        self.prompt_box.pack_start(self.prompt_label, False, False, 0)

        # Main command text label with markup and left alignment
        self.command_label = Gtk.Label()
        self.command_label.set_xalign(0.0)
        self.command_label.set_use_markup(True)
        self.command_label.set_ellipsize(Pango.EllipsizeMode.START)
        self.command_label.set_width_chars(10)
        self.prompt_box.pack_start(self.command_label, True, True, 0)

        # Status / Feedback label on the right
        self.feedback_label = Gtk.Label()
        self.feedback_label.set_xalign(1.0)
        self.feedback_label.set_use_markup(True)
        self.feedback_label.set_ellipsize(Pango.EllipsizeMode.END)
        self.feedback_label.set_max_width_chars(60)
        self.feedback_label.set_width_chars(0)
        self.prompt_box.pack_end(self.feedback_label, False, False, 0)

        # Park alert indicator badge in status bar
        self.park_status_button = Gtk.Button()
        self.park_status_button.get_style_context().add_class("olc-park-status-badge")
        self.park_status_button.set_tooltip_text(
            _("Channels or addresses locked in PARK. Click to unpark all.")
        )
        self.park_status_button.set_no_show_all(True)
        self.park_status_button.set_visible(False)
        self.park_status_button.connect("clicked", self._on_park_status_clicked)
        self.prompt_box.pack_end(self.park_status_button, False, False, 4)

        # Render initial empty state
        self._render_text("")

        # Subscribe to Core events
        self.app.core.subscribe("commandline.changed", self.on_changed)
        self.app.core.subscribe("commandline.error", self.on_error)
        self.app.core.subscribe("commandline.executed", self.on_executed)
        self.app.core.subscribe("commandline.suggestions", self.on_suggestions)
        self.app.core.subscribe("edit_context.changed", self._on_edit_context_changed)
        self._apply_edit_context(getattr(self.app.core, "edit_context", None))

    def _on_edit_context_changed(self, context: object) -> None:
        """Update prompt badge on the GTK main loop when edit context changes."""
        GLib.idle_add(self._apply_edit_context, context)

    def _apply_edit_context(self, context: object) -> bool:
        """Render the Live/Blind prompt badge from *context*."""
        curr_text = self.app.core.commandline.get_string()
        self._render_prompt(curr_text, context=context)
        return False

    def _render_prompt(self, text: str, context: object | None = None) -> None:
        """Render the dynamic context prompt badge (with optional [ABC] indicator)."""
        ctx = (
            context
            if context is not None
            else getattr(self.app.core, "edit_context", None)
        )
        if ctx is not None and hasattr(ctx, "format_badge"):
            label_txt, color_hex = typing.cast(typing.Any, ctx).format_badge()
        else:
            label_txt, color_hex = "Live", "#FFD54F"
        if is_commandline_text_mode(text):
            escaped = html.escape(f"{label_txt} [ABC] > ")
            self.prompt_label.set_markup(
                f'<span foreground="#81D4FA" weight="bold">{escaped}</span>'
            )
        else:
            escaped = html.escape(f"{label_txt} > ")
            self.prompt_label.set_markup(
                f'<span foreground="{color_hex}" weight="bold">{escaped}</span>'
            )
        self.app.core.subscribe("park.changed", self.on_park_changed)

        register_system_font_listener(
            lambda: self._render_text(self.app.core.commandline.get_string())
        )

        if (
            hasattr(self.app.core, "lightshow")
            and hasattr(self.app.core.lightshow, "park")
            and self.app.core.lightshow.park.total_parked_count() > 0
        ):
            self._on_park_changed_ui(self.app.core.lightshow.park.total_parked_count())

    def on_changed(self, keystring: str) -> None:
        """Callback triggered when the logical command line changes.

        Args:
            keystring: The new command line string.
        """
        GLib.idle_add(self._on_changed_ui, keystring)

    def _on_changed_ui(self, keystring: str) -> bool:
        self._render_text(keystring)
        self.update_summary.update_for_command(keystring)
        self.feedback_label.set_text("")
        return False

    def on_error(self, message: str) -> None:
        """Callback triggered on command syntax or execution error.

        Args:
            message: Error description.
        """
        GLib.idle_add(self._on_error_ui, message)

    def _on_error_ui(self, message: str) -> bool:
        self.update_summary.hide()
        escaped = html.escape(message, quote=True)
        self.feedback_label.set_markup(
            f'<span foreground="#FF5252" weight="bold">⚠ {escaped}</span>'
        )
        return False

    def on_executed(self, message: str) -> None:
        """Callback triggered on successful command execution.

        Args:
            message: Execution success message or details.
        """
        GLib.idle_add(self._on_executed_ui, message)

    def _on_executed_ui(self, message: str) -> bool:
        self.update_summary.hide()
        if message and message != "Empty command line":
            escaped = html.escape(message, quote=True)
            self.feedback_label.set_markup(
                f'<span foreground="#81C784">{escaped}</span>'
            )
        else:
            self.feedback_label.set_text("")
        return False

    def on_suggestions(self, candidates: list[str]) -> None:
        """Callback triggered when multiple completion candidates are available.

        Args:
            candidates: List of valid token/command completion strings.
        """
        GLib.idle_add(self._on_suggestions_ui, candidates)

    def _on_suggestions_ui(self, candidates: list[str]) -> bool:
        if not candidates:
            return False

        max_show = 7
        shown = candidates[:max_show]
        escaped_items = [html.escape(c, quote=True) for c in shown]
        if len(candidates) > max_show:
            escaped_items.append("…")

        pill_text = " | ".join(escaped_items)
        self.feedback_label.set_markup(
            f'<span foreground="#FFB74D">[{pill_text}]</span>'
        )
        return False

    def _render_text(self, text: str) -> None:
        """Render command line text with syntax highlighting and trailing cursor."""
        self._render_prompt(text)
        cursor = '<span foreground="#888888">_</span>'
        family = get_system_font_family()
        font_family = f"{family}, monospace"
        if not text:
            self.command_label.set_markup(
                f'<span font_family="{font_family}">{cursor}</span>'
            )
            return

        markup = highlight_commandline_markup(text)
        self.command_label.set_markup(
            f'<span font_family="{font_family}">{markup}{cursor}</span>'
        )

    def on_park_changed(self, count: int) -> None:
        """Callback triggered when parked items count changes.

        Args:
            count: Total number of currently parked channels and addresses.
        """
        GLib.idle_add(self._on_park_changed_ui, count)

    def _on_park_changed_ui(self, count: int) -> bool:
        if count > 0:
            self.park_status_button.set_label(f"⚠️ PARK ({count})")
            self.park_status_button.set_visible(True)
        else:
            self.park_status_button.set_visible(False)
        return False

    def _on_park_status_clicked(self, _btn: Gtk.Button) -> None:
        """Handle click on park status badge to unpark all."""
        self.app.core.action_registry.execute("park.unpark_all")

    def destroy(self) -> None:
        """Unsubscribe from application events."""
        self.app.core.unsubscribe("commandline.changed", self.on_changed)
        self.app.core.unsubscribe("commandline.error", self.on_error)
        self.app.core.unsubscribe("commandline.executed", self.on_executed)
        self.app.core.unsubscribe("commandline.suggestions", self.on_suggestions)
        self.app.core.unsubscribe("park.changed", self.on_park_changed)
