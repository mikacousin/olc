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
"""Headless logical channel selection manager and RPN actions."""

from __future__ import annotations

import typing
from abc import ABC, abstractmethod
from gettext import gettext as _

from olc.define import MAX_CHANNELS, is_non_nul_int

if typing.TYPE_CHECKING:
    from olc.core.commandline import CoreCommandLine


class SelectionManager:
    """Manages channel selection state, associated actions, and local history."""

    def __init__(
        self,
        commandline: CoreCommandLine,
        on_changed_callback: typing.Optional[typing.Callable[[list[int]], None]] = None,
        history_manager: typing.Optional[typing.Any] = None,  # noqa: ANN401
        get_level_callback: typing.Optional[typing.Callable[[int], int | float]] = None,
    ) -> None:
        """Initialize the SelectionManager.

        Args:
            commandline: CoreCommandLine logical instance.
            on_changed_callback: Callback invoked when selection changes.
            history_manager: Optional external HistoryManager (e.g. Core history).
            get_level_callback: Callback to get channel intensity levels.
        """
        self.commandline = commandline
        self._selected_channels: list[int] = []
        self.step_channels: list[int] = []
        self.step_index: typing.Optional[int] = None
        self._stepping_active: bool = False
        self.last_selected_channel: typing.Optional[int] = None
        self.on_changed_callback = on_changed_callback
        self.history = history_manager
        self.get_level_callback = get_level_callback

    @property
    def selected_channels(self) -> list[int]:
        """Return the currently selected channel numbers."""
        return self._selected_channels

    @selected_channels.setter
    def selected_channels(self, value: list[int]) -> None:
        """Update selected channels and sync EOS-style Next/Last stepping list."""
        self._selected_channels = value
        if not self._stepping_active:
            if len(value) >= 2:
                self.step_channels = list(value)
                self.step_index = None
            else:
                self.step_channels = []
                self.step_index = None

    def step_next(self) -> typing.Optional[int]:
        """Step forward to the next channel in an active multi-channel selection."""
        if len(self.step_channels) < 2:
            return None
        idx = (
            0
            if self.step_index is None
            else (self.step_index + 1) % len(self.step_channels)
        )
        return self._apply_step(idx)

    def step_previous(self) -> typing.Optional[int]:
        """Step back to the previous channel in an active multi-channel selection."""
        if len(self.step_channels) < 2:
            return None
        idx = (
            len(self.step_channels) - 1
            if self.step_index is None
            else (self.step_index - 1) % len(self.step_channels)
        )
        return self._apply_step(idx)

    def _apply_step(self, idx: int) -> int:
        target = self.step_channels[idx]
        self.step_index = idx
        self._stepping_active = True
        try:
            self.execute_action(SelectActiveAction, target)
        finally:
            self._stepping_active = False
        return target

    def execute_action(
        self,
        action_class: typing.Type[SelectionAction],
        *args: object,
        **kwargs: object,
    ) -> None:
        """Instantiate and execute a selection action on this manager.

        Args:
            action_class: The SelectionAction subclass to run.
            *args: Arguments for action configure().
            **kwargs: Keyword arguments for action configure().
        """
        action = action_class(self)
        configure = getattr(action, "configure", None)
        if callable(configure):
            configure(*args, **kwargs)
        action.execute()
        if self.history is not None:
            self.history.push(action)
        self.notify_changed()

    def notify_changed(self) -> None:
        """Invoke the change callback with a copy of current selected channels."""
        if self.on_changed_callback:
            self.on_changed_callback(list(self.selected_channels))


class SelectionAction(ABC):
    """Base class for all actions executing on a SelectionManager."""

    name: str = ""
    history_label: str = ""  # Human-readable label for the Undo History UI
    can_undo: bool = True

    def __init__(self, manager: SelectionManager) -> None:
        """Initialize the SelectionAction.

        Args:
            manager: The target SelectionManager instance.
        """
        self.manager = manager
        # Same attribute as core.action.Action: the Undo History UI reads it
        # for every entry of core.history, where selection actions are pushed.
        self.command_line: str = ""
        self.old_selection: list[int] = []
        self.old_last: typing.Optional[int] = None

    def _save_previous(self) -> None:
        """Save the previous selection state for undo."""
        self.old_selection = list(self.manager.selected_channels)
        self.old_last = self.manager.last_selected_channel

    def get_history_label(self) -> str:
        """Return a human-readable label for the Undo History UI."""
        return self.history_label or self.name

    def get_history_details(self) -> str:
        """Return concise context details for the Undo History UI."""
        return ""

    @abstractmethod
    def execute(self) -> None:
        """Execute the action on the manager."""

    def undo(self) -> None:
        """Undo the selection changes."""
        self.manager.selected_channels = list(self.old_selection)
        self.manager.last_selected_channel = self.old_last
        self.manager.notify_changed()

    def redo(self) -> None:
        """Redo the selection changes."""
        self.execute()
        self.manager.notify_changed()


class SelectActiveAction(SelectionAction):
    """Action to select a single channel (clears previous selection)."""

    name = "select.active"
    history_label = _("Select active channel")

    def __init__(self, manager: SelectionManager) -> None:
        super().__init__(manager)
        self.channel: int = 0

    def configure(self, channel: int = 0) -> None:
        """Configure the action with a channel index.

        If channel is 0, it reads from the commandline.
        """
        self.channel = channel

    def get_history_details(self) -> str:
        """Return the channel this action targets."""
        return f"Ch {self.channel}" if self.channel else ""

    def execute(self) -> None:
        self._save_previous()

        chan = self.channel
        if not chan:
            cmd_string = self.manager.commandline.get_string()
            if is_non_nul_int(cmd_string):
                chan = int(cmd_string)
            else:
                return
        self.channel = chan

        if 1 <= chan <= MAX_CHANNELS:
            self.manager.selected_channels = [chan]
            self.manager.last_selected_channel = chan
            self.manager.commandline.set_string("")


class SelectAddAction(SelectionAction):
    """Action to add a channel to the selection."""

    name = "select.add"
    history_label = _("Add channels to selection")

    def __init__(self, manager: SelectionManager) -> None:
        super().__init__(manager)
        self.channel: int = 0

    def configure(self, channel: int = 0) -> None:
        """Configure the action with a channel index to add.

        If channel is 0, it reads from the commandline.
        """
        self.channel = channel

    def get_history_details(self) -> str:
        """Return the channel this action targets."""
        return f"Ch {self.channel}" if self.channel else ""

    def execute(self) -> None:
        self._save_previous()

        chan = self.channel
        if not chan:
            cmd_string = self.manager.commandline.get_string()
            if is_non_nul_int(cmd_string):
                chan = int(cmd_string)
            else:
                return
        self.channel = chan

        if 1 <= chan <= MAX_CHANNELS:
            new_sel = list(self.old_selection)
            if chan not in new_sel:
                new_sel.append(chan)
            self.manager.selected_channels = new_sel
            self.manager.last_selected_channel = chan
            self.manager.commandline.set_string("")


class SelectRemoveAction(SelectionAction):
    """Action to remove a channel from the selection."""

    name = "select.remove"
    history_label = _("Remove channels from selection")

    def __init__(self, manager: SelectionManager) -> None:
        super().__init__(manager)
        self.channel: int = 0

    def configure(self, channel: int = 0) -> None:
        """Configure the action with a channel index to remove.

        If channel is 0, it reads from the commandline.
        """
        self.channel = channel

    def get_history_details(self) -> str:
        """Return the channel this action targets."""
        return f"Ch {self.channel}" if self.channel else ""

    def execute(self) -> None:
        self._save_previous()

        chan = self.channel
        if not chan:
            cmd_string = self.manager.commandline.get_string()
            if is_non_nul_int(cmd_string):
                chan = int(cmd_string)
            else:
                return
        self.channel = chan

        if 1 <= chan <= MAX_CHANNELS:
            new_sel = list(self.old_selection)
            if chan in new_sel:
                new_sel.remove(chan)
            self.manager.selected_channels = new_sel
            self.manager.last_selected_channel = chan
            self.manager.commandline.set_string("")


class SelectThruAction(SelectionAction):
    """Action to select a range of channels (Thru)."""

    name = "select.thru"
    history_label = _("Select channel range")

    def __init__(self, manager: SelectionManager) -> None:
        super().__init__(manager)
        self.to_channel: int = 0

    def configure(self, to_channel: int = 0) -> None:
        """Configure the action with the target channel index of the range.

        If to_channel is 0, it reads from the commandline.
        """
        self.to_channel = to_channel

    def get_history_details(self) -> str:
        """Return the channel this action targets."""
        return f"→ Ch {self.to_channel}" if self.to_channel else ""

    def execute(self) -> None:
        self._save_previous()

        to_chan = self.to_channel
        if not to_chan:
            cmd_string = self.manager.commandline.get_string()
            if is_non_nul_int(cmd_string):
                to_chan = int(cmd_string)
            else:
                return
        self.to_channel = to_chan

        if self.old_last is not None and 1 <= to_chan <= MAX_CHANNELS:
            from_chan = self.old_last
            step = 1 if to_chan >= from_chan else -1

            new_sel = list(self.old_selection)
            for ch in range(from_chan, to_chan + step, step):
                if ch not in new_sel:
                    new_sel.append(ch)
            self.manager.selected_channels = new_sel
            self.manager.last_selected_channel = to_chan
            self.manager.commandline.set_string("")


class SelectAllAction(SelectionAction):
    """Action to select all channels that have an intensity level > 0."""

    name = "select.all"
    history_label = _("Select all channels")

    def execute(self) -> None:
        self._save_previous()

        new_sel = []
        if self.manager.get_level_callback is not None:
            for ch in range(1, MAX_CHANNELS + 1):
                if self.manager.get_level_callback(ch) > 0:
                    new_sel.append(ch)
        self.manager.selected_channels = new_sel


class SelectNoneAction(SelectionAction):
    """Action to clear channel selection (select none)."""

    name = "select.none"
    history_label = _("Clear channel selection")

    def execute(self) -> None:
        self._save_previous()
        self.manager.selected_channels = []
        self.manager.last_selected_channel = None
        self.manager.commandline.set_string("")
