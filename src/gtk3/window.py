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
from __future__ import annotations

import contextlib
import typing

from gi.repository import Gdk, Gio, GLib, GObject, Gtk

from olc.core.commandline import is_commandline_text_mode, toggle_patch_keyword
from olc.define import string_to_time, time_to_string
from olc.gtk3.dialog import ConfirmationDialog
from olc.gtk3.widgets.commandline import CommandLineWidget
from olc.gtk3.widgets.main_fader import MainFaderWidget
from olc.gtk3.window_channels import LiveView
from olc.gtk3.window_playback import MainPlaybackView

_CellEditableType: typing.Any = Gtk.CellEditable


def _is_text_editing(widget: Gtk.Widget | None) -> bool:
    """Return True if widget is an editable text entry, view, or treeview cell."""
    if not widget:
        return False
    if isinstance(widget, (Gtk.Entry, Gtk.TextView, _CellEditableType)):
        return True
    if isinstance(widget, Gtk.TreeView):
        return any(
            isinstance(child, (Gtk.Entry, Gtk.TextView, _CellEditableType))
            for child in widget.get_children()
        )
    return False


if typing.TYPE_CHECKING:
    import olc.gtk3.window
    from olc.gtk3.application import Application
    from olc.gtk3.tabs_manager import Tabs
    from olc.gtk3.widgets.channels_view import ChannelsView


# pylint: disable=too-many-instance-attributes
class Window(Gtk.ApplicationWindow):
    """Main Window"""

    live_view: LiveView

    @property
    def app(self) -> Application:
        """Get parent application instance safely."""
        app = self.get_application()
        return typing.cast("Application", app)

    def __init__(self, app: Gtk.Application, tabs: Tabs) -> None:
        # Full screen
        self.full = False
        self.tabs_manager = tabs
        self.block_switch_page = 0

        super().__init__(title="Open Lighting Console", application=app)
        self.set_default_size(1400, 1080)
        self.set_name("olc")
        self.connect("delete-event", self.app.exit)
        self.key_controller = Gtk.EventControllerKey.new(self)
        self.key_controller.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        self.key_controller.connect("key-pressed", self._on_key_controller_pressed)

        # Header Bar
        self.header = Gtk.HeaderBar(title="Open Lighting Console")
        self.header.set_subtitle("")
        self.header.props.show_close_button = True
        self.header_controls = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
        # Main Fader viewer
        self.main_fader = MainFaderWidget(self.app.core.backend)
        self.header_controls.add(self.main_fader)
        # Menu button
        self.menu_button = Gtk.MenuButton()
        icon = Gio.ThemedIcon(name="open-menu-symbolic")
        image = Gtk.Image.new_from_gicon(icon, Gtk.IconSize.BUTTON)
        self.menu_button.add(image)
        self.header_controls.add(self.menu_button)
        popover = Gtk.Popover.new_from_model(
            self.menu_button, self.app.setup_app_menu()
        )
        self.menu_button.set_popover(popover)
        self.header.pack_end(self.header_controls)
        self.set_titlebar(self.header)

        # Fullscreen fallback HeaderBar (GTK3 hides the window titlebar in fullscreen)
        self.fullscreen_header = Gtk.HeaderBar()
        self.fullscreen_header.set_show_close_button(False)
        self.fullscreen_header.set_no_show_all(True)
        self.header.bind_property(
            "title", self.fullscreen_header, "title", GObject.BindingFlags.SYNC_CREATE
        )
        self.header.bind_property(
            "subtitle",
            self.fullscreen_header,
            "subtitle",
            GObject.BindingFlags.SYNC_CREATE,
        )

        # Main vertical layout: Paned (LiveView | Playback) above full-width CommandLine
        self.main_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.main_box.pack_start(self.fullscreen_header, False, False, 0)

        self.paned = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL)
        self.paned.set_position(560)
        self._initial_paned_centered = False
        self.paned.connect("size-allocate", self._on_paned_initial_allocate)

        # Channels
        self.live_view = LiveView(
            typing.cast("olc.gtk3.window.Window", self), self.tabs_manager
        )
        self.paned.pack1(self.live_view, resize=True, shrink=True)

        # Main Playback
        self.playback = MainPlaybackView(self.app)
        self.paned.pack2(self.playback, resize=True, shrink=True)

        self.main_box.pack_start(self.paned, True, True, 0)

        # Command line spanning full window width at the bottom
        self.commandline_widget = CommandLineWidget(self.app)
        self.main_box.pack_end(self.commandline_widget.widget, False, True, 0)
        self.main_box.pack_end(
            Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 0
        )

        self.add(self.main_box)

        self.live_view.connect("page-reordered", self._on_page_reordered, "live")
        self.playback.connect("page-reordered", self._on_page_reordered, "playback")

        self.live_view.connect("page-added", self._on_page_added, "live")
        self.playback.connect("page-added", self._on_page_added, "playback")

        self.live_view.connect("switch-page", self._on_switch_page, "live")
        self.playback.connect("switch-page", self._on_switch_page, "playback")

        self.set_icon_name("olc")
        self.app.core.subscribe(
            "commandline.confirm_required", self._on_commandline_confirm_required
        )

    def _on_paned_initial_allocate(
        self, paned: Gtk.Paned, allocation: Gdk.Rectangle
    ) -> None:
        """Split the main Paned 40/60 (left/right) on its first real size allocation."""
        if not self._initial_paned_centered and allocation.width > 1:
            self._initial_paned_centered = True
            paned.set_position(int(allocation.width * 0.40))

    def _on_commandline_confirm_required(
        self, message: str, on_confirm: typing.Callable[[], None]
    ) -> None:
        dialog = ConfirmationDialog(message, typing.cast("typing.Any", self))
        response = dialog.run()
        dialog.destroy()
        if response == Gtk.ResponseType.OK:
            on_confirm()

    def get_active_tab(self) -> Gtk.Paned | None:
        """Get active tab

        Returns:
            Active tab
        """
        live_view = getattr(self, "live_view", None)
        playback = getattr(self, "playback", None)
        if not live_view or not playback:
            return None
        widget = self.get_focus()
        while widget:
            if widget in (live_view, playback):
                break
            widget = widget.get_parent()
        if not widget:
            return None
        notebook_id = "live" if widget is live_view else "playback"
        if (
            getattr(self, "app", None)
            and getattr(self.app, "core", None)
            and getattr(self.app.core, "tabs", None)
        ):
            self.app.core.tabs.active_notebook = notebook_id
        any_widget = typing.cast(typing.Any, widget)
        if hasattr(any_widget, "get_nth_page") and hasattr(
            any_widget, "get_current_page"
        ):
            page_idx = any_widget.get_current_page()
            if isinstance(page_idx, int) and page_idx >= 0:
                return any_widget.get_nth_page(page_idx)
        return None

    def toggle_focus(self) -> None:
        """Toggle focus Left/Right"""
        focus = self.get_focus()
        if focus is self.live_view:
            self.playback.grab_focus()
        else:
            self.live_view.grab_focus()

    def _set_fullscreen_header_visible(self, visible: bool) -> None:
        """Move header controls between the CSD titlebar and the fullscreen bar."""
        if visible:
            if self.header_controls.get_parent() is self.header:
                self.header.remove(self.header_controls)
                self.fullscreen_header.pack_end(self.header_controls)
            self.fullscreen_header.set_no_show_all(False)
            self.fullscreen_header.show_all()
        else:
            self.fullscreen_header.hide()
            self.fullscreen_header.set_no_show_all(True)
            if self.header_controls.get_parent() is self.fullscreen_header:
                self.fullscreen_header.remove(self.header_controls)
                self.header.pack_end(self.header_controls)

    def fullscreen_toggle(
        self,
        _action: Gio.SimpleAction | None = None,
        _param: GLib.Variant | None = None,
    ) -> None:
        """Toggle full screen"""
        if self.full:
            self.unfullscreen()
            self._set_fullscreen_header_visible(False)
            self.full = False
        else:
            self.fullscreen()
            self._set_fullscreen_header_visible(True)
            self.full = True

    def move_tab(self) -> None:
        """Move focused tab on next notebook"""
        focus = typing.cast(typing.Any, self.get_focus())
        if focus not in (self.live_view, self.playback):
            return
        page = focus.get_current_page()
        if page < 0:
            return
        child = focus.get_nth_page(page)
        tab_name = None
        if child is self.playback.grid:
            tab_name = "playback"
        elif child is self.live_view.channels_view:
            tab_name = "channels"
        else:
            if self.app.tabs:
                for name, widget in self.app.tabs.tabs.items():
                    if widget is child:
                        tab_name = name
                        break
        if tab_name is None:
            return

        from_nb = "live" if focus is self.live_view else "playback"
        to_nb = "playback" if focus is self.live_view else "live"
        new_index = len(self.app.core.tabs.notebooks[to_nb])

        self.app.core.action_registry.execute(
            "gui.tab_move", tab_name, from_nb, to_nb, new_index
        )

    def _on_page_reordered(
        self,
        _notebook: Gtk.Notebook,
        child: Gtk.Widget,
        page_num: int,
        notebook_id: str,
    ) -> None:
        """Handle manual tab drag and drop reordering by executing Core Action."""
        tab_name = None
        if child is self.playback.grid:
            tab_name = "playback"
        elif child is self.live_view.channels_view:
            tab_name = "channels"
        else:
            if self.app.tabs:
                for name, widget in self.app.tabs.tabs.items():
                    if widget is child:
                        tab_name = name
                        break
        if tab_name is None:
            return

        logical_index = page_num

        if tab_name in self.app.core.tabs.notebooks[notebook_id]:
            current_index = self.app.core.tabs.notebooks[notebook_id].index(tab_name)
            if current_index != logical_index:
                self.app.core.action_registry.execute(
                    "gui.tab_move", tab_name, notebook_id, notebook_id, logical_index
                )

    def _on_page_added(
        self,
        _notebook: Gtk.Notebook,
        child: Gtk.Widget,
        page_num: int,
        notebook_id: str,
    ) -> None:
        """Handle manual tab drag and drop between notebooks."""
        if self.block_switch_page > 0:
            return

        tab_name = None
        if child is self.playback.grid:
            tab_name = "playback"
        elif child is self.live_view.channels_view:
            tab_name = "channels"
        else:
            if self.app.tabs:
                for name, widget in self.app.tabs.tabs.items():
                    if widget is child:
                        tab_name = name
                        break

        if tab_name is None:
            return

        if self.app.core.tabs:
            from_nb = self.app.core.tabs.get_notebook_of_tab(tab_name)
            if from_nb is not None and from_nb != notebook_id:
                self.app.core.action_registry.execute(
                    "gui.tab_move", tab_name, from_nb, notebook_id, page_num
                )

    @contextlib.contextmanager
    def blocking_switch_page(self) -> typing.Generator[None]:
        """Context manager to block switch-page signals."""
        self.block_switch_page += 1
        try:
            yield
        finally:
            self.block_switch_page -= 1

    def _on_switch_page(
        self,
        _notebook: Gtk.Notebook,
        page: Gtk.Widget,
        page_num: int,
        notebook_id: str,
    ) -> None:
        """Handle manual tab switch by the user."""
        if self.block_switch_page > 0 or page_num < 0:
            return

        if self.app.core.tabs:
            self.app.core.tabs.active_notebook = notebook_id

        tab_name = None
        if page is self.playback.grid:
            tab_name = "playback"
        elif page is self.live_view.channels_view:
            tab_name = "channels"
        else:
            if self.app.tabs:
                for name, widget in self.app.tabs.tabs.items():
                    if widget is page:
                        tab_name = name
                        break

        if tab_name is None:
            return

        if self.app.core.tabs.active_tabs.get(notebook_id) != tab_name:
            self.app.core.action_registry.execute("gui.tab_open", tab_name, notebook_id)

    def update_channels_display(self, step: int) -> None:
        """Update Channels levels display

        Args:
            step: Step
        """
        if self.live_view is not None:
            self.live_view.refresh_all_channels(step=step)

    def _get_active_page(self) -> Gtk.Widget | None:
        """Return the currently active notebook page widget."""
        try:
            page = self.get_active_tab()
        except (AttributeError, TypeError):
            page = None
        if page is not None:
            return page
        active_nb = "live"
        if (
            hasattr(self, "app")
            and getattr(self.app, "core", None)
            and getattr(self.app.core, "tabs", None)
        ):
            active_nb = getattr(self.app.core.tabs, "active_notebook", "live") or "live"
        notebook = (
            getattr(self, "playback", None)
            if active_nb == "playback"
            else getattr(self, "live_view", None)
        )
        if notebook is not None and hasattr(notebook, "get_current_page"):
            idx = notebook.get_current_page()
            if isinstance(idx, int) and idx >= 0 and hasattr(notebook, "get_nth_page"):
                return notebook.get_nth_page(idx)
        return None

    def get_active_channels_view(self) -> ChannelsView:
        """Return the ChannelsView of the focused notebook page, or live_view's."""
        page = self._get_active_page()
        if page is not None:
            cv = getattr(page, "channels_view", None)
            if cv is not None:
                return typing.cast("ChannelsView", cv)
            if hasattr(page, "toggle_view_mode") and hasattr(page, "select_all"):
                return typing.cast("ChannelsView", page)
        return self.live_view.channels_view

    def _get_active_channels_view(self) -> ChannelsView:
        """Return the ChannelsView of the focused notebook page, or live_view's."""
        return self.get_active_channels_view()

    def _is_editing_tab_focused(self) -> bool:
        """Return True if the active page is an editing tab."""
        page = self._get_active_page()
        return page is not None and page not in (
            self.live_view.channels_view,
            self.playback.grid,
        )

    def _append_console_keyword(
        self, keyword: str, trailing_space: bool = True
    ) -> None:
        """Append a keyword to the command line with intelligent spacing.

        Avoids leading whitespace on an empty command line and ensures a single
        space separator between consecutive tokens.
        """
        curr = self.app.core.commandline.get_string()
        prefix = ""
        if curr and not curr.endswith(" "):
            prefix = " "
        suffix = " " if trailing_space else ""
        text = f"{prefix}{keyword}{suffix}"
        self.app.core.action_registry.execute("commandline.append_char", text)

    def _handle_modifier_shortcuts(  # pylint: disable=too-many-return-statements
        self,
        keyval: int,
        modifiers: int,
        state: Gdk.ModifierType | None = None,
    ) -> bool:
        """Handle Ctrl / Alt keyboard shortcuts before GTK accelerators."""
        # Control + Shift shortcuts (e.g. Blackout)
        ctrl_shift = int(Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.SHIFT_MASK)
        if modifiers == ctrl_shift:
            if keyval in (Gdk.KEY_b, Gdk.KEY_B):
                self.app.core.action_registry.execute("dmx.blackout_all")
                return True

        # Control-only shortcuts
        if modifiers == int(Gdk.ModifierType.CONTROL_MASK):
            if keyval in (Gdk.KEY_b, Gdk.KEY_B):
                self.app.core.action_registry.execute("playback.go_back")
                return True
            if keyval in (Gdk.KEY_Return, Gdk.KEY_KP_Enter):
                self.app.core.action_registry.execute("commandline.execute")
                return True
            if keyval in (Gdk.KEY_f, Gdk.KEY_F):
                cv = self._get_active_channels_view()
                cv.toggle_view_mode()
                cv.grab_focus()
                return True
            if keyval in (Gdk.KEY_a, Gdk.KEY_A):
                cv = self._get_active_channels_view()
                cv.select_all()
                cv.grab_focus()
                return True
            if keyval in (Gdk.KEY_l, Gdk.KEY_L):
                self._append_console_keyword("LABEL", trailing_space=True)
                cmd_w = getattr(self, "commandline_widget", None)
                entry = getattr(cmd_w, "entry", None) or getattr(cmd_w, "widget", None)
                if entry is not None and hasattr(entry, "grab_focus"):
                    entry.grab_focus()
                return True
            if keyval == Gdk.KEY_Up:
                cv = self._get_active_channels_view()
                cv.level_plus()
                cv.update()
                return True
            if keyval == Gdk.KEY_Down:
                cv = self._get_active_channels_view()
                cv.level_minus()
                cv.update()
                return True

        # Alt + Shift shortcuts
        elif modifiers == int(Gdk.ModifierType.MOD1_MASK | Gdk.ModifierType.SHIFT_MASK):
            if keyval in (Gdk.KEY_p, Gdk.KEY_P):
                self._append_console_keyword("POSITION", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_f, Gdk.KEY_F):
                cv = self.get_active_channels_view()
                cv.toggle_display_format()
                cv.grab_focus()
                return True
            if keyval in (Gdk.KEY_d, Gdk.KEY_D):
                cv = self.get_active_channels_view()
                cv.toggle_data_mode()
                cv.grab_focus()
                return True
            if keyval in (Gdk.KEY_l, Gdk.KEY_L):
                cv = self.get_active_channels_view()
                cv.toggle_show_labels()
                cv.grab_focus()
                return True

        # Alt-only shortcuts
        elif modifiers == int(Gdk.ModifierType.MOD1_MASK):
            if keyval in (Gdk.KEY_p, Gdk.KEY_P):
                self._append_console_keyword("UNPARK", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_b, Gdk.KEY_B):
                self._append_console_keyword("UNBLOCK", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_c, Gdk.KEY_C):
                self._append_console_keyword("COLOR", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_m, Gdk.KEY_M):
                self._append_console_keyword("BEAM", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_i, Gdk.KEY_I):
                self._append_console_keyword("INTENSITY", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_f, Gdk.KEY_F):
                self._append_console_keyword("FOCUS", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_l, Gdk.KEY_L):
                self._append_console_keyword("PALETTE", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_r, Gdk.KEY_R):
                self._append_console_keyword("PRESET", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_e, Gdk.KEY_E):
                self._append_console_keyword("EFFECT", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_a, Gdk.KEY_A):
                self._append_console_keyword("ASSERT", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_x, Gdk.KEY_X):
                self._append_console_keyword("RELEASE", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_s, Gdk.KEY_S):
                self._append_console_keyword("STOP", trailing_space=True)
                return True
            if keyval in (Gdk.KEY_q, Gdk.KEY_Q):
                self._append_console_keyword("PART", trailing_space=True)
                return True
            if keyval == Gdk.KEY_Up:
                if self._is_editing_tab_focused():
                    page = self._get_active_page()
                    if page is not None and (
                        func := getattr(page, "_keypress_q", None)
                    ):
                        func()
                        return True
                self.app.core.action_registry.execute("playback.sequence_minus")
                self.app.core.action_registry.execute("commandline.clear")
                return True
            if keyval == Gdk.KEY_Down:
                if self._is_editing_tab_focused():
                    page = self._get_active_page()
                    if page is not None and (
                        func := getattr(page, "_keypress_w", None)
                    ):
                        func()
                        return True
                self.app.core.action_registry.execute("playback.sequence_plus")
                self.app.core.action_registry.execute("commandline.clear")
                return True

        # POS / Stream Deck shortcuts: Ctrl + Alt combinations (and Ctrl + Shift + Alt)
        is_altgr = (
            bool(int(state) & Gdk.ModifierType.MOD5_MASK)
            if state is not None
            else False
        )
        ctrl_alt = int(Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.MOD1_MASK)
        ctrl_shift_alt = int(
            Gdk.ModifierType.CONTROL_MASK
            | Gdk.ModifierType.SHIFT_MASK
            | Gdk.ModifierType.MOD1_MASK
        )
        if not is_altgr and modifiers in (ctrl_alt, ctrl_shift_alt):
            pos_map = {
                (Gdk.KEY_c, Gdk.KEY_C): ("CHANNEL", True),
                (Gdk.KEY_q, Gdk.KEY_Q): ("CUE", True),
                (Gdk.KEY_p, Gdk.KEY_P): ("PART", True),
                (Gdk.KEY_a, Gdk.KEY_A): ("AT", True),
                (Gdk.KEY_t, Gdk.KEY_T): ("THRU", True),
                (Gdk.KEY_g, Gdk.KEY_G): ("GROUP", True),
                (Gdk.KEY_r, Gdk.KEY_R): ("RECORD", True),
                (Gdk.KEY_u, Gdk.KEY_U): ("UPDATE", True),
                (Gdk.KEY_f, Gdk.KEY_F): ("FULL", True),
                (Gdk.KEY_o, Gdk.KEY_O): ("OUT", True),
                (Gdk.KEY_h, Gdk.KEY_H): ("HOME", True),
                (Gdk.KEY_l, Gdk.KEY_L): ("LOCATE", True),
                (Gdk.KEY_i, Gdk.KEY_I): ("TIME", True),
                (Gdk.KEY_d, Gdk.KEY_D): ("DELETE", True),
                (Gdk.KEY_b, Gdk.KEY_B): ("BLOCK", True),
                (Gdk.KEY_s, Gdk.KEY_S): ("SEQ", True),
                (Gdk.KEY_e, Gdk.KEY_E): ("EVEN", True),
                (Gdk.KEY_j, Gdk.KEY_J): ("ODD", True),
                (Gdk.KEY_m, Gdk.KEY_M): ("ALL", True),
                (Gdk.KEY_n, Gdk.KEY_N): ("SNEAK", True),
                (Gdk.KEY_y, Gdk.KEY_Y): ("DELAY", True),
                (Gdk.KEY_x, Gdk.KEY_X): ("UNBLOCK", True),
                (Gdk.KEY_k, Gdk.KEY_K): ("COLOR", True),
                (Gdk.KEY_w, Gdk.KEY_W): ("BEAM", True),
            }
            for keys, (kw, tr) in pos_map.items():
                if keyval in keys:
                    self._append_console_keyword(kw, trailing_space=tr)
                    return True

        return False

    def _handle_navigation_keys(  # pylint: disable=too-many-return-statements,too-many-branches
        self, keyval: int, modifiers: int
    ) -> bool | None:
        """Handle navigation and function keys (arrows, PageUp/Down, F2, Delete)."""
        if modifiers == int(Gdk.ModifierType.SHIFT_MASK):
            if keyval == Gdk.KEY_Up:
                self.app.core.action_registry.execute("commandline.history_prev")
                return True
            if keyval == Gdk.KEY_Down:
                self.app.core.action_registry.execute("commandline.history_next")
                return True

        if keyval == Gdk.KEY_F2 and modifiers == 0:
            page = self._get_active_page()
            if page is not None and hasattr(page, "rename_selected"):
                typing.cast(typing.Any, page).rename_selected()
                return True
            return False

        if keyval not in (
            Gdk.KEY_Up,
            Gdk.KEY_Down,
            Gdk.KEY_Left,
            Gdk.KEY_Right,
            Gdk.KEY_Page_Up,
            Gdk.KEY_Page_Down,
            Gdk.KEY_Delete,
            Gdk.KEY_Insert,
        ):
            return None

        if modifiers == 0 and (
            self.app.core.address_check is not None
            or self.app.core.channel_check is not None
        ):
            step_fn = (
                self.app.core.step_address_check
                if self.app.core.address_check is not None
                else self.app.core.step_channel_check
            )
            if keyval in (Gdk.KEY_Left, Gdk.KEY_Page_Down):
                step_fn(-1)
                return True
            if keyval in (Gdk.KEY_Right, Gdk.KEY_Page_Up):
                step_fn(1)
                return True

        if self._is_editing_tab_focused():
            page = self._get_active_page()
            if page is None:
                return False
            stack = getattr(page, "stack", None)
            if (
                stack is not None
                and hasattr(stack, "get_visible_child_name")
                and stack.get_visible_child_name() == "devices"
            ):
                return False
            keyname = Gdk.keyval_name(keyval)
            if keyname:
                if func := getattr(page, f"_keypress_{keyname.lower()}", None):
                    func()
                    return True
                cv = getattr(page, "channels_view", None)
                if cv is not None and keyval in (Gdk.KEY_Page_Up, Gdk.KEY_Page_Down):
                    if cv_func := getattr(cv, f"_keypress_{keyname.lower()}", None):
                        cv_func()
                        return True
            return False

        if keyval == Gdk.KEY_Up:
            self.app.core.action_registry.execute("commandline.history_prev")
            return True
        if keyval == Gdk.KEY_Down:
            self.app.core.action_registry.execute("commandline.history_next")
            return True
        if keyval in (Gdk.KEY_Left, Gdk.KEY_Page_Down):
            if not self.app.core.step_address_check(-1):
                self.live_view.channels_view.select_previous()
            return True
        if keyval in (Gdk.KEY_Right, Gdk.KEY_Page_Up):
            if not self.app.core.step_address_check(1):
                self.live_view.channels_view.select_next()
            return True
        return False

    def _clear_on_escape(self) -> None:
        """Clear command line and unselect channels on Escape."""
        self.app.core.clear_address_check()
        self.app.core.clear_channel_check()
        self.app.core.action_registry.execute("commandline.clear")
        self.live_view.channels_view.flowbox.unselect_all()
        self.live_view.channels_view.last_selected_channel = ""
        active_cv = self._get_active_channels_view()
        if active_cv is not self.live_view.channels_view:
            active_cv.flowbox.unselect_all()
            active_cv.last_selected_channel = ""
        if self.app.tabs and "track_channels" in self.app.tabs.tabs:
            tc = typing.cast(typing.Any, self.app.tabs.tabs["track_channels"])
            if tc:
                tc.update_display()

    def is_text_editing_active(self) -> bool:
        """Return True if focus is on a text widget or cell editing is active."""
        focused = self.get_focus()
        if _is_text_editing(focused):
            return True
        try:
            page = self._get_active_page()
        except (AttributeError, TypeError):
            page = None
        treeviews: list[Gtk.TreeView] = []
        if page is not None:
            for attr in ("treeview", "treeview1", "treeview2", "devices_treeview"):
                tv = getattr(page, attr, None)
                if isinstance(tv, Gtk.TreeView):
                    treeviews.append(tv)
        tabs_manager = getattr(self, "tabs_manager", None)
        if tabs_manager is not None and hasattr(tabs_manager, "tabs"):
            tabs_dict = getattr(tabs_manager, "tabs", None)
            if isinstance(tabs_dict, dict):
                for tab_widget in tabs_dict.values():
                    if tab_widget is not None and tab_widget is not page:
                        for attr in (
                            "treeview",
                            "treeview1",
                            "treeview2",
                            "devices_treeview",
                        ):
                            tv = getattr(tab_widget, attr, None)
                            if isinstance(tv, Gtk.TreeView):
                                treeviews.append(tv)
        for tv in treeviews:
            if hasattr(tv, "get_children"):
                if any(
                    isinstance(child, (Gtk.Entry, Gtk.TextView, _CellEditableType))
                    for child in tv.get_children()
                ):
                    return True
        return False

    def _on_key_controller_pressed(  # pylint: disable=too-many-return-statements,too-many-branches
        self,
        _controller: Gtk.EventControllerKey,
        keyval: int,
        _keycode: int,
        state: Gdk.ModifierType,
    ) -> bool:
        """Handle window-level key press events via modern EventControllerKey.

        Returns True if the event was consumed, False to allow propagation.
        """
        modifiers = int(state) & Gtk.accelerator_get_default_mod_mask()

        # Universal GO shortcut (<Control>g) works everywhere, even in text entries
        if modifiers == int(Gdk.ModifierType.CONTROL_MASK) and keyval in (
            Gdk.KEY_g,
            Gdk.KEY_G,
        ):
            self.app.core.action_registry.execute("playback.go")
            return True

        if self.is_text_editing_active():
            return False

        focused = self.get_focus()
        if focused is not None and focused.get_ancestor(Gtk.Popover) is not None:
            return False

        if bool(
            modifiers & (Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.MOD1_MASK)
        ):
            return self._handle_modifier_shortcuts(keyval, modifiers, state)

        # Spacebar triggers GO when the command line is empty, or appends a space
        if keyval == Gdk.KEY_space:
            if not self.app.core.commandline.get_string().strip():
                self.app.core.action_registry.execute("playback.go")
            else:
                self.app.core.action_registry.execute("commandline.append_char", " ")
            return True

        # Command line validation / execution (ENTER)
        if keyval in (Gdk.KEY_Return, Gdk.KEY_KP_Enter):
            self.app.core.action_registry.execute("commandline.execute")
            return True

        if keyval == Gdk.KEY_BackSpace:
            self.app.core.action_registry.execute("commandline.backspace")
            return True

        if keyval == Gdk.KEY_Escape:
            self._clear_on_escape()
            return True

        if keyval == Gdk.KEY_Tab:
            if self.app.core.commandline.get_string().strip():
                self.app.core.action_registry.execute("commandline.autocomplete")
                return True
            self.toggle_focus()
            return True

        if keyval == Gdk.KEY_ISO_Left_Tab:
            self.move_tab()
            return True

        nav_handled = self._handle_navigation_keys(keyval, modifiers)
        if nav_handled is not None:
            return nav_handled

        # Free-text mode (e.g. after LABEL or inside quotes): bypass console hotkeys
        if is_commandline_text_mode(self.app.core.commandline.get_string()):
            unichar = Gdk.keyval_to_unicode(keyval)
            if unichar > 0:
                char = chr(unichar)
                if char.isprintable():
                    self.app.core.action_registry.execute(
                        "commandline.append_char", char
                    )
                    return True

        # Shift secondary layer
        if modifiers == int(Gdk.ModifierType.SHIFT_MASK):
            shift_hotkeys = {
                (Gdk.KEY_q, Gdk.KEY_Q): ("GOTO CUE", True),
                (Gdk.KEY_r, Gdk.KEY_R): ("RECORD CUE", True),
                (Gdk.KEY_u, Gdk.KEY_U): ("UPDATE CUE", True),
                (Gdk.KEY_a, Gdk.KEY_A): ("AT FULL", False),
                (Gdk.KEY_o, Gdk.KEY_O): ("AT OUT", False),
                (Gdk.KEY_h, Gdk.KEY_H): ("HOME", False),
                (Gdk.KEY_l, Gdk.KEY_L): ("LOCATE", False),
                (Gdk.KEY_p, Gdk.KEY_P): ("PARK", True),
                (Gdk.KEY_d, Gdk.KEY_D): ("ADDRESS", True),
                (Gdk.KEY_k, Gdk.KEY_K): ("CHECK", True),
            }
            if keyval in (Gdk.KEY_c, Gdk.KEY_C):
                self._clear_on_escape()
                return True
            for keys, (kw, tr) in shift_hotkeys.items():
                if keyval in keys:
                    self._append_console_keyword(kw, trailing_space=tr)
                    return True

        # Single-key console hotkeys when no modifiers are active
        if modifiers == 0:
            if keyval in (Gdk.KEY_p, Gdk.KEY_P):
                toggle_patch_keyword(self.app.core)
                return True
            direct_hotkeys = {
                (Gdk.KEY_c, Gdk.KEY_C): ("CHANNEL", True),
                (Gdk.KEY_q, Gdk.KEY_Q): ("CUE", True),
                (Gdk.KEY_a, Gdk.KEY_A): ("AT", True),
                (Gdk.KEY_t, Gdk.KEY_T): ("THRU", True),
                (Gdk.KEY_g, Gdk.KEY_G): ("GROUP", True),
                (Gdk.KEY_r, Gdk.KEY_R): ("RECORD", True),
                (Gdk.KEY_u, Gdk.KEY_U): ("UPDATE", True),
                (Gdk.KEY_f, Gdk.KEY_F): ("FULL", False),
                (Gdk.KEY_o, Gdk.KEY_O): ("OUT", False),
                (Gdk.KEY_h, Gdk.KEY_H): ("HOME", False),
                (Gdk.KEY_l, Gdk.KEY_L): ("LOCATE", False),
                (Gdk.KEY_i, Gdk.KEY_I): ("TIME", True),
                (Gdk.KEY_d, Gdk.KEY_D): ("DELETE", True),
                (Gdk.KEY_b, Gdk.KEY_B): ("BLOCK", True),
                (Gdk.KEY_s, Gdk.KEY_S): ("SEQ", True),
                (Gdk.KEY_e, Gdk.KEY_E): ("EVEN", True),
                (Gdk.KEY_j, Gdk.KEY_J): ("ODD", True),
                (Gdk.KEY_m, Gdk.KEY_M): ("ALL", True),
                (Gdk.KEY_n, Gdk.KEY_N): ("SNEAK", True),
                (Gdk.KEY_y, Gdk.KEY_Y): ("DELAY", True),
                (Gdk.KEY_x, Gdk.KEY_X): ("UNBLOCK", True),
                (Gdk.KEY_k, Gdk.KEY_K): ("COLOR", True),
                (Gdk.KEY_w, Gdk.KEY_W): ("BEAM", True),
            }
            for keys, (kw, tr) in direct_hotkeys.items():
                if keyval in keys:
                    self._append_console_keyword(kw, trailing_space=tr)
                    return True

        # Keypad digits (KP_0 .. KP_9)
        if Gdk.KEY_KP_0 <= keyval <= Gdk.KEY_KP_9:
            char = str(keyval - Gdk.KEY_KP_0)
            self.app.core.action_registry.execute("commandline.append_char", char)
            return True

        # Keypad operators
        if keyval == Gdk.KEY_KP_Decimal:
            self.app.core.action_registry.execute("commandline.append_char", ".")
            return True

        if keyval == Gdk.KEY_KP_Add:
            self.app.core.action_registry.execute("commandline.append_char", " + ")
            return True

        if keyval == Gdk.KEY_KP_Subtract:
            self.app.core.action_registry.execute("commandline.append_char", " - ")
            return True

        if keyval == Gdk.KEY_KP_Divide:
            self.app.core.action_registry.execute("commandline.append_char", " / ")
            return True

        # Printable Unicode characters (letters, numbers, symbols)
        unichar = Gdk.keyval_to_unicode(keyval)
        if unichar > 0:
            char = chr(unichar)
            if char.isprintable():
                self.app.core.action_registry.execute("commandline.append_char", char)
                return True

        return False

    def _keypress_exclam(self) -> None:
        """Level + (% level) of selected channels"""
        self.live_view.channels_view.level_plus()

    def _keypress_colon(self) -> None:
        """Level - (% level) of selected channels"""
        self.live_view.channels_view.level_minus()

    def _keypress_kp_enter(self) -> None:
        """@ Level"""
        self._keypress_equal()

    def _keypress_equal(self) -> None:
        """@ Level"""
        self.live_view.channels_view.at_level()
        self.app.core.action_registry.execute("commandline.clear")

    def _keypress_backspace(self) -> None:
        """Empty keys buffer"""
        self.app.core.action_registry.execute("commandline.clear")

    def _keypress_escape(self) -> None:
        """Deselect all channels"""
        self.live_view.channels_view.flowbox.unselect_all()
        self.live_view.channels_view.last_selected_channel = ""
        if self.app.tabs is not None:
            track_channels = typing.cast(
                typing.Any, self.app.tabs.tabs["track_channels"]
            )
            if track_channels:
                track_channels.update_display()

    def _keypress_q(self) -> None:
        """Seq -"""
        self.app.core.action_registry.execute("playback.sequence_minus")
        self.app.core.action_registry.execute("commandline.clear")

    def _keypress_w(self) -> None:
        """Seq +"""
        self.app.core.action_registry.execute("playback.sequence_plus")
        self.app.core.action_registry.execute("commandline.clear")

    def _keypress_g(self) -> None:
        """Goto"""
        self.app.core.action_registry.execute(
            "playback.goto", self.app.core.commandline.get_string()
        )
        self.app.core.action_registry.execute("commandline.clear")

    def _get_main_sequence(self) -> typing.Any:  # noqa: ANN401
        """Return the active Main Sequence from PlaybackEngine (fallback Seq 1)."""
        engine = getattr(self.app.core, "playback_engine", None)
        if engine is not None:
            seq = engine.main_sequence
            if seq is not None:
                return seq
        return getattr(self.app.core.lightshow, "main_playback", None)

    def _keypress_r(self) -> None:
        """Record new Step and new Preset"""
        keystring = self.app.core.commandline.get_string()
        main_seq = self._get_main_sequence()
        seq_idx = int(main_seq.index) if main_seq is not None else 1
        if keystring == "":
            self.app.core.action_registry.execute(
                "playback.record_cue", sequence=seq_idx
            )
        else:
            cue_num = float(keystring)
            found, step = (
                main_seq.get_step(cue=cue_num) if main_seq is not None else (False, 0)
            )
            if not found:
                self.app.core.action_registry.execute(
                    "playback.record_cue", number=cue_num, step=step, sequence=seq_idx
                )
            else:
                self.app.core.action_registry.execute(
                    "playback.update_active_step", number=cue_num, sequence=seq_idx
                )

        self.app.core.action_registry.execute("commandline.clear")

    def _keypress_u(self) -> None:
        """Update Cue"""
        main_seq = self._get_main_sequence()
        if main_seq is None:
            return
        position = main_seq.position
        step_obj = main_seq.steps[position]
        cue = step_obj.cue
        if cue is None:
            return

        number = cue.number
        seq_idx = int(main_seq.index)

        # Confirmation Dialog
        dialog = Dialog(self, number)
        response = dialog.run()

        if response == Gtk.ResponseType.OK:
            self.app.core.action_registry.execute(
                "playback.update_active_step", number=number, sequence=seq_idx
            )

        dialog.destroy()

    def _update_next_step_times(self, *fields: str) -> None:
        """Apply commandline time to the given fields on the next playback step."""
        keystring = self.app.core.commandline.get_string()
        if keystring == "":
            return

        main_seq = self._get_main_sequence()
        if main_seq is None:
            return
        position = main_seq.position
        time = string_to_time(keystring)
        string = time_to_string(time)

        kwargs: dict[str, float] = {field: time for field in fields}
        self.app.core.action_registry.execute(
            "step.update_times", float(main_seq.index), position + 1, **kwargs
        )

        col_map = {
            "wait": 3,
            "delay_out": 4,
            "time_out": 5,
            "delay_in": 6,
            "time_in": 7,
        }
        next_step = main_seq.steps[position + 1]
        for field in fields:
            self.playback.cues_liststore1[position + 3][col_map[field]] = string
            setattr(self.playback.sequential, field, getattr(next_step, field))
        self.playback.step_filter1.refilter()
        self.playback.sequential.total_time = next_step.total_time
        self.playback.grid.queue_draw()
        self.app.core.action_registry.execute("commandline.clear")

    def _keypress_t(self) -> None:
        """Change Time In and Time Out of next step"""
        self._update_next_step_times("time_in", "time_out")

    def _keypress_i(self) -> None:
        """Change Time In of next step"""
        self._update_next_step_times("time_in")

    def _keypress_o(self) -> None:
        """Change Time Out of next step"""
        self._update_next_step_times("time_out")

    def _keypress_x(self) -> None:
        """Change Wait Time of next step"""
        self._update_next_step_times("wait")

    def _keypress_d(self) -> None:
        """Change Delay In and Out of next step"""
        self._update_next_step_times("delay_in", "delay_out")

    def _keypress_k(self) -> None:
        """Change Delay In of next step"""
        self._update_next_step_times("delay_in")

    def _keypress_l(self) -> None:
        """Change Delay Out of next step"""
        self._update_next_step_times("delay_out")


class Dialog(Gtk.Dialog):
    """Confirmation dialog when updating a Cue."""

    def __init__(self, parent: Gtk.Window, number: float) -> None:
        super().__init__(title="", transient_for=parent)
        self.add_buttons(
            Gtk.STOCK_CANCEL,
            Gtk.ResponseType.CANCEL,
            Gtk.STOCK_OK,
            Gtk.ResponseType.OK,
        )

        self.set_default_size(150, 100)

        label = Gtk.Label(label=f"Update cue {number} ?")

        box = self.get_content_area()
        box.add(label)
        self.show_all()
