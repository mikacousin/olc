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

import copy
import typing

from olc.core.action import Action
from olc.show.channel_time import ChannelTime
from olc.show.cue import Cue
from olc.show.cue_part import MAX_CUE_PARTS, CuePart
from olc.show.sequence import Sequence, normalize_goback_time_mode
from olc.show.step import Step

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication


class SequenceNewAction(Action):
    """Action to create a new secondary sequence in the lightshow."""

    name = "sequence.new"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.index_seq: float = 0.0
        self.created_sequence: Sequence | None = None

    def configure(self, index_seq: float) -> None:
        """Configure the action with the sequence index."""
        self.index_seq = index_seq

    def execute(self) -> None:
        lightshow = self.app.lightshow
        # Verify if sequence index already exists
        for seq in lightshow.sequences:
            if seq.index == self.index_seq:
                raise ValueError(f"Sequence {self.index_seq} already exists.")
        if self.index_seq == 1.0:
            raise ValueError(
                "Secondary sequence cannot use index 1.0 (reserved for sequence 1)."
            )

        seq = Sequence(self.index_seq, lightshow=lightshow)
        # Clear step 1+ as in the original GUI flow
        del seq.steps[1:]
        seq.last = len(seq.steps)

        self.created_sequence = seq
        lightshow.sequences.append(seq)
        lightshow.set_modified()

        self.app.emit("sequence.created", seq)

    def undo(self) -> None:
        if self.created_sequence:
            self.app.lightshow.sequences.remove(self.created_sequence)
            self.app.lightshow.set_modified()
            self.app.emit("sequence.deleted", self.created_sequence)

    def redo(self) -> None:
        if self.created_sequence:
            self.app.lightshow.sequences.append(self.created_sequence)
            self.app.lightshow.set_modified()
            self.app.emit("sequence.created", self.created_sequence)


class SequenceRenameAction(Action):
    """Action to rename any sequence (Sequence 1 or secondary)."""

    name = "sequence.rename"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.text: str = ""
        self.old_text: str = ""

    def configure(self, sequence_index: float, text: str) -> None:
        """Configure target sequence index and new label."""
        self.sequence_index = float(sequence_index)
        self.text = str(text)

    def _sync_fader_labels(self, seq: Sequence) -> None:
        """Synchronize FaderSequence labels pointing to *seq*."""
        fader_bank = getattr(self.app.lightshow, "fader_bank", None)
        faders_map = getattr(fader_bank, "faders", None)
        if not isinstance(faders_map, dict):
            return
        for page_faders in faders_map.values():
            if not isinstance(page_faders, dict):
                continue
            for fader in page_faders.values():
                if getattr(fader, "contents", None) is seq:
                    fader.text = seq.text

    def execute(self) -> None:
        """Apply the new sequence label."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            raise ValueError(f"Sequence {self.sequence_index} does not exist.")
        self.old_text = str(seq.text)
        seq.text = self.text
        self._sync_fader_labels(seq)
        self.app.lightshow.set_modified()
        self.app.emit("sequence.renamed", float(self.sequence_index))

    def undo(self) -> None:
        """Restore the previous sequence label."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return
        seq.text = self.old_text
        self._sync_fader_labels(seq)
        self.app.lightshow.set_modified()
        self.app.emit("sequence.renamed", float(self.sequence_index))

    def redo(self) -> None:
        """Reapply the new sequence label."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return
        seq.text = self.text
        self._sync_fader_labels(seq)
        self.app.lightshow.set_modified()
        self.app.emit("sequence.renamed", float(self.sequence_index))

    def get_description(self) -> str:
        """Return human-readable undo/redo description."""
        idx = self.sequence_index
        idx_str = str(int(idx)) if float(idx).is_integer() else str(idx)
        return f"Rename Seq {idx_str}"


class SequenceDeleteAction(Action):
    """Action to delete a secondary sequence."""

    name = "sequence.delete"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.index_seq: float = 0.0
        self.deleted_sequence: Sequence | None = None
        self.deleted_index: int = -1

    def configure(self, index_seq: float) -> None:
        """Configure the action with the sequence index to delete."""
        self.index_seq = index_seq

    def execute(self) -> None:
        lightshow = self.app.lightshow
        seq = lightshow.get_sequence(self.index_seq)
        if not seq:
            raise ValueError(f"Sequence {self.index_seq} does not exist.")

        self.deleted_sequence = seq
        self.deleted_index = lightshow.sequences.index(seq)

        lightshow.sequences.remove(seq)
        lightshow.set_modified()

        self.app.emit("sequence.deleted", seq)

    def undo(self) -> None:
        if self.deleted_sequence and self.deleted_index != -1:
            self.app.lightshow.sequences.insert(
                self.deleted_index, self.deleted_sequence
            )
            self.app.lightshow.set_modified()
            self.app.emit("sequence.created", self.deleted_sequence)

    def redo(self) -> None:
        if self.deleted_sequence:
            self.app.lightshow.sequences.remove(self.deleted_sequence)
            self.app.lightshow.set_modified()
            self.app.emit("sequence.deleted", self.deleted_sequence)


class SequenceInsertStepAction(Action):
    """Action to insert a step (and its associated Cue) in a sequence."""

    name = "sequence.insert_step"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 0.0
        self.step_index: int = 0
        self.cue_number: float = 0.0
        self.channels: dict[int, int] = {}
        self.created_cue: Cue | None = None
        self.created_step: Step | None = None
        self.cue_already_existed: bool = False

    def configure(
        self,
        sequence_index: float,
        step_index: int,
        cue_number: float,
        channels: dict[int, int] | None = None,
    ) -> None:
        """Configure the step insertion with the sequence and cue details."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.cue_number = cue_number
        self.channels = dict(channels) if channels is not None else {}

    def execute(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                raise ValueError(f"Sequence {self.sequence_index} does not exist.")

        # Check if the Cue already exists in this sequence
        existing_cue = lightshow.get_cue(self.cue_number, int(self.sequence_index))
        if existing_cue is not None:
            self.cue_already_existed = True
            cue = existing_cue
        else:
            self.cue_already_existed = False
            cue = Cue(
                int(self.sequence_index), self.cue_number, copy.deepcopy(self.channels)
            )
            self.created_cue = cue

        step_object = Step(int(self.sequence_index), cue=cue)
        self.created_step = step_object
        sequence.insert_step(self.step_index, step_object)
        sequence.update_channels()
        lightshow.set_modified()

        self.app.emit("step.inserted", self.sequence_index, self.step_index)
        if not self.cue_already_existed:
            self.app.emit("cue.created", int(self.sequence_index), self.cue_number)

    def undo(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)

        if sequence and self.created_step in sequence.steps:
            sequence.steps.remove(self.created_step)
            sequence.last = len(sequence.steps)
            sequence.update_channels()

        if not self.cue_already_existed and self.created_cue:
            lightshow.main_playback.update_channels()
            lightshow.set_modified()
            self.app.emit("cue.deleted", int(self.sequence_index), self.cue_number)

        lightshow.set_modified()
        self.app.emit("step.deleted", self.sequence_index, self.step_index)

    def redo(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                return

        if self.created_step:
            sequence.insert_step(self.step_index, self.created_step)
            sequence.update_channels()

        lightshow.set_modified()
        self.app.emit("step.inserted", self.sequence_index, self.step_index)
        if not self.cue_already_existed:
            self.app.emit("cue.created", int(self.sequence_index), self.cue_number)


class SequenceDeleteStepAction(Action):
    """Action to delete a step from a sequence."""

    name = "sequence.delete_step"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 0.0
        self.step_index: int = 0
        self.deleted_step: Step | None = None

    def configure(self, sequence_index: float, step_index: int) -> None:
        """Configure the step deletion with sequence index and step index."""
        self.sequence_index = sequence_index
        self.step_index = step_index

    def execute(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                raise ValueError(f"Sequence {self.sequence_index} does not exist.")

        if self.step_index < 0 or self.step_index >= len(sequence.steps):
            raise IndexError("Step index out of range.")

        self.deleted_step = sequence.steps[self.step_index]
        sequence.steps.pop(self.step_index)
        sequence.last = len(sequence.steps)
        sequence.update_channels()
        lightshow.set_modified()

        self.app.emit("step.deleted", self.sequence_index, self.step_index)

    def undo(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)

        if sequence and self.deleted_step:
            sequence.insert_step(self.step_index, self.deleted_step)
            sequence.update_channels()
            lightshow.set_modified()
            self.app.emit("step.inserted", self.sequence_index, self.step_index)


# pylint: disable=too-many-instance-attributes
class StepUpdateTimesAction(Action):
    """Action to update a sequence step's timing values.

    Modifies time_in, time_out, delay_in, delay_out, wait, and IFCB family times.
    Passing a negative value (< 0) for a family time/delay resets it to None
    (inherited from time_in / delay_in).
    """

    name = "step.update_times"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 0.0
        self.step_index: int = 0
        self.time_in: float | None = None
        self.time_out: float | None = None
        self.delay_in: float | None = None
        self.delay_out: float | None = None
        self.wait: float | None = None
        self.time_position: float | None = None
        self.delay_position: float | None = None
        self.time_color: float | None = None
        self.delay_color: float | None = None
        self.time_beam: float | None = None
        self.delay_beam: float | None = None
        self.old_times: dict[str, float | None] = {}

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def configure(
        self,
        sequence_index: float,
        step_index: int,
        time_in: float | None = None,
        time_out: float | None = None,
        delay_in: float | None = None,
        delay_out: float | None = None,
        wait: float | None = None,
        time_position: float | None = None,
        delay_position: float | None = None,
        time_color: float | None = None,
        delay_color: float | None = None,
        time_beam: float | None = None,
        delay_beam: float | None = None,
    ) -> None:
        """Configure the timing updates for the step."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.time_in = time_in
        self.time_out = time_out
        self.delay_in = delay_in
        self.delay_out = delay_out
        self.wait = wait
        self.time_position = time_position
        self.delay_position = delay_position
        self.time_color = time_color
        self.delay_color = delay_color
        self.time_beam = time_beam
        self.delay_beam = delay_beam

    def execute(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                raise ValueError(f"Sequence {self.sequence_index} does not exist.")

        if self.step_index < 0 or self.step_index >= len(sequence.steps):
            raise IndexError("Step index out of range.")

        step = sequence.steps[self.step_index]
        self.old_times = {
            "time_in": step.time_in,
            "time_out": step.time_out,
            "delay_in": step.delay_in,
            "delay_out": step.delay_out,
            "wait": step.wait,
            "time_position": step.time_position,
            "delay_position": step.delay_position,
            "time_color": step.time_color,
            "delay_color": step.delay_color,
            "time_beam": step.time_beam,
            "delay_beam": step.delay_beam,
        }

        if self.time_in is not None:
            step.time_in = self.time_in
        if self.time_out is not None:
            step.time_out = self.time_out
        if self.delay_in is not None:
            step.delay_in = self.delay_in
        if self.delay_out is not None:
            step.delay_out = self.delay_out
        if self.wait is not None:
            step.wait = self.wait

        for attr in (
            "time_position",
            "delay_position",
            "time_color",
            "delay_color",
            "time_beam",
            "delay_beam",
        ):
            val = getattr(self, attr)
            if val is not None:
                setattr(step, attr, None if val < 0 else val)

        step.update_total_time()
        lightshow.set_modified()

        self.app.emit("step.updated", self.sequence_index, self.step_index)

    def undo(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)

        if sequence:
            step = sequence.steps[self.step_index]
            step.time_in = float(self.old_times["time_in"] or 0.0)
            step.time_out = float(self.old_times["time_out"] or 0.0)
            step.delay_in = float(self.old_times["delay_in"] or 0.0)
            step.delay_out = float(self.old_times["delay_out"] or 0.0)
            step.wait = float(self.old_times["wait"] or 0.0)
            step.time_position = self.old_times["time_position"]
            step.delay_position = self.old_times["delay_position"]
            step.time_color = self.old_times["time_color"]
            step.delay_color = self.old_times["delay_color"]
            step.time_beam = self.old_times["time_beam"]
            step.delay_beam = self.old_times["delay_beam"]
            step.update_total_time()
            lightshow.set_modified()
            self.app.emit("step.updated", self.sequence_index, self.step_index)


class StepUpdateTextAction(Action):
    """Action to update a sequence step's descriptive text."""

    name = "step.update_text"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 0.0
        self.step_index: int = 0
        self.text: str = ""
        self.old_text: str = ""

    def configure(self, sequence_index: float, step_index: int, text: str) -> None:
        """Configure the text update for the step."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.text = text

    def execute(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                raise ValueError(f"Sequence {self.sequence_index} does not exist.")

        if self.step_index < 0 or self.step_index >= len(sequence.steps):
            raise IndexError("Step index out of range.")

        step = sequence.steps[self.step_index]
        self.old_text = step.text
        step.text = self.text

        lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)

    def undo(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)

        if sequence:
            step = sequence.steps[self.step_index]
            step.text = self.old_text
            lightshow.set_modified()
            self.app.emit("step.updated", self.sequence_index, self.step_index)


# pylint: disable=too-many-instance-attributes
class StepUpdateChannelTimeAction(Action):
    """Action to update individual channel fade/delay times inside a step.

    Adds, updates, or removes times as needed.
    """

    name = "step.update_channel_time"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 0.0
        self.step_index: int = 0
        self.channel: int = 0
        self.delay: float | None = None
        self.time: float | None = None
        self.keep_zero: bool = False
        self.old_state_existed: bool = False
        self.old_delay: float = 0.0
        self.old_time: float = 0.0

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def configure(
        self,
        sequence_index: float,
        step_index: int,
        channel: int,
        delay: float | None = None,
        time: float | None = None,
        keep_zero: bool = False,
    ) -> None:
        """Configure the individual channel time update for the step."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.channel = channel
        self.delay = delay
        self.time = time
        self.keep_zero = keep_zero

    def execute(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                raise ValueError(f"Sequence {self.sequence_index} does not exist.")

        if self.step_index < 0 or self.step_index >= len(sequence.steps):
            raise IndexError("Step index out of range.")

        step = sequence.steps[self.step_index]
        self.old_state_existed = self.channel in step.channel_time
        if self.old_state_existed:
            self.old_delay = step.channel_time[self.channel].delay
            self.old_time = step.channel_time[self.channel].time

        new_delay = (
            self.delay
            if self.delay is not None
            else (self.old_delay if self.old_state_existed else 0.0)
        )
        new_time = (
            self.time
            if self.time is not None
            else (self.old_time if self.old_state_existed else 0.0)
        )

        if new_delay == 0.0 and new_time == 0.0 and not self.keep_zero:
            if self.channel in step.channel_time:
                del step.channel_time[self.channel]
        else:
            if self.channel not in step.channel_time:
                step.channel_time[self.channel] = ChannelTime(0.0, 0.0)
            step.channel_time[self.channel].delay = new_delay
            step.channel_time[self.channel].time = new_time

        step.update_total_time()
        lightshow.set_modified()

        self.app.emit("step.updated", self.sequence_index, self.step_index)

    def undo(self) -> None:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)

        if sequence:
            step = sequence.steps[self.step_index]
            if not self.old_state_existed:
                if self.channel in step.channel_time:
                    del step.channel_time[self.channel]
            else:
                if self.channel not in step.channel_time:
                    step.channel_time[self.channel] = ChannelTime(0.0, 0.0)
                step.channel_time[self.channel].delay = self.old_delay
                step.channel_time[self.channel].time = self.old_time

            step.update_total_time()
            lightshow.set_modified()
            self.app.emit("step.updated", self.sequence_index, self.step_index)


class _BaseStepPartAction(Action):
    """Shared helper for undoable Cue Part actions on a Step."""

    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.step_index: int = 0
        self._old_parts: dict[int, CuePart] = {}
        self._old_main_timings: tuple[typing.Any, ...] | None = None

    def _resolve_step(self) -> Step:
        lightshow = self.app.lightshow
        if self.sequence_index == 1.0:
            sequence = lightshow.main_playback
        else:
            sequence = lightshow.get_sequence(self.sequence_index)
            if not sequence:
                raise ValueError(f"Sequence {self.sequence_index} does not exist.")
        if self.step_index < 0 or self.step_index >= len(sequence.steps):
            raise IndexError("Step index out of range.")
        return sequence.steps[self.step_index]

    def _snapshot(self, step: Step) -> None:
        self._old_parts = copy.deepcopy(step.parts)
        self._old_main_timings = (
            step.time_in,
            step.time_out,
            step.delay_in,
            step.delay_out,
            step.time_position,
            step.delay_position,
            step.time_color,
            step.delay_color,
            step.time_beam,
            step.delay_beam,
            step.curve_id,
        )

    def undo(self) -> None:
        step = self._resolve_step()
        step.parts = copy.deepcopy(self._old_parts)
        if self._old_main_timings is not None:
            (
                step.time_in,
                step.time_out,
                step.delay_in,
                step.delay_out,
                step.time_position,
                step.delay_position,
                step.time_color,
                step.delay_color,
                step.time_beam,
                step.delay_beam,
                step.curve_id,
            ) = self._old_main_timings
        step.update_total_time()
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)


class StepPartCreateAction(_BaseStepPartAction):
    """Create a Cue Part (1..20) on a Step."""

    name = "step.part.create"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.part_number: int = 2
        self.label: str = ""
        self.time_in: float | None = None
        self.time_out: float | None = None
        self.delay_in: float | None = None
        self.delay_out: float | None = None

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def configure(
        self,
        sequence_index: float,
        step_index: int,
        part_number: int,
        label: str = "",
        time_in: float | None = None,
        time_out: float | None = None,
        delay_in: float | None = None,
        delay_out: float | None = None,
    ) -> None:
        """Configure Cue Part creation."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.part_number = max(1, min(MAX_CUE_PARTS, int(part_number)))
        self.label = label
        self.time_in = time_in
        self.time_out = time_out
        self.delay_in = delay_in
        self.delay_out = delay_out

    def execute(self) -> None:
        step = self._resolve_step()
        self._snapshot(step)
        # Ensure Part 1 exists when adding Part > 1 so Eos hierarchy stays coherent
        if self.part_number > 1 and 1 not in step.parts:
            step.parts[1] = CuePart(
                part_number=1,
                time_in=step.time_in,
                time_out=step.time_out,
                delay_in=step.delay_in,
                delay_out=step.delay_out,
                time_position=step.time_position,
                delay_position=step.delay_position,
                time_color=step.time_color,
                delay_color=step.delay_color,
                time_beam=step.time_beam,
                delay_beam=step.delay_beam,
                curve_id=step.curve_id,
            )
        t_in = step.time_in if self.time_in is None else float(self.time_in)
        t_out = (
            (step.time_out if self.time_in is None else t_in)
            if self.time_out is None
            else float(self.time_out)
        )
        d_in = step.delay_in if self.delay_in is None else float(self.delay_in)
        d_out = (
            (step.delay_out if self.delay_in is None else d_in)
            if self.delay_out is None
            else float(self.delay_out)
        )
        if self.part_number not in step.parts:
            step.parts[self.part_number] = CuePart(
                part_number=self.part_number,
                label=self.label,
                time_in=t_in,
                time_out=t_out,
                delay_in=d_in,
                delay_out=d_out,
            )
        else:
            part = step.parts[self.part_number]
            if self.label:
                part.label = self.label
            if self.time_in is not None:
                part.time_in = t_in
            if self.time_out is not None:
                part.time_out = t_out
            if self.delay_in is not None:
                part.delay_in = d_in
            if self.delay_out is not None:
                part.delay_out = d_out
        step.update_total_time()
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)


class StepPartDeleteAction(_BaseStepPartAction):
    """Delete a Cue Part from a Step (its channels return to Part 1 / Step)."""

    name = "step.part.delete"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.part_number: int = 2

    def configure(
        self,
        sequence_index: float,
        step_index: int,
        part_number: int,
    ) -> None:
        """Configure Cue Part deletion."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.part_number = int(part_number)

    def execute(self) -> None:
        step = self._resolve_step()
        self._snapshot(step)
        removed = step.parts.pop(self.part_number, None)
        if removed is not None and 1 in step.parts and self.part_number > 1:
            for ch in removed.channels:
                step.parts[1].channels.setdefault(ch, set())
        # If only an unlabeled Part 1 remains, collapse back to a plain Step
        if list(step.parts.keys()) == [1] and not step.parts[1].label:
            step.parts.clear()
        step.update_total_time()
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)


class StepPartUpdateAction(_BaseStepPartAction):
    """Update properties (label, timings, IFCB, curve) of a Cue Part."""

    name = "step.part.update"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.part_number: int = 1
        self.updates: dict[str, typing.Any] = {}

    def configure(
        self,
        sequence_index: float,
        step_index: int,
        part_number: int,
        **updates: typing.Any,  # noqa: ANN401
    ) -> None:
        """Configure Cue Part field updates."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.part_number = max(1, min(MAX_CUE_PARTS, int(part_number)))
        self.updates = dict(updates)

    def execute(self) -> None:
        step = self._resolve_step()
        self._snapshot(step)
        part = step.parts.get(self.part_number)
        if part is None:
            part = CuePart(
                part_number=self.part_number,
                time_in=step.time_in,
                time_out=step.time_out,
                delay_in=step.delay_in,
                delay_out=step.delay_out,
            )
            step.parts[self.part_number] = part
        allowed = {
            "label",
            "time_in",
            "time_out",
            "delay_in",
            "delay_out",
            "time_position",
            "delay_position",
            "time_color",
            "delay_color",
            "time_beam",
            "delay_beam",
            "curve_id",
        }
        for key, val in self.updates.items():
            if key in allowed:
                setattr(part, key, val)
        # Keep Step main timings synchronized when Part 1 is edited
        if self.part_number == 1:
            for attr in (
                "time_in",
                "time_out",
                "delay_in",
                "delay_out",
                "time_position",
                "delay_position",
                "time_color",
                "delay_color",
                "time_beam",
                "delay_beam",
                "curve_id",
            ):
                if attr in self.updates:
                    setattr(step, attr, getattr(part, attr))
        step.update_total_time()
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)


class StepPartAssignChannelsAction(_BaseStepPartAction):
    """Assign channels (and optional parameter names) to a Cue Part."""

    name = "step.part.assign_channels"

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.part_number: int = 2
        self.channels: list[int] = []
        self.params: set[str] | None = None

    def configure(
        self,
        sequence_index: float,
        step_index: int,
        part_number: int,
        channels: list[int],
        params: set[str] | None = None,
    ) -> None:
        """Configure channel assignment to a Cue Part."""
        self.sequence_index = sequence_index
        self.step_index = step_index
        self.part_number = max(1, min(MAX_CUE_PARTS, int(part_number)))
        self.channels = [int(ch) for ch in channels]
        self.params = set(params) if params else None

    def execute(self) -> None:
        step = self._resolve_step()
        self._snapshot(step)
        if self.part_number > 1 and 1 not in step.parts:
            step.parts[1] = CuePart(
                part_number=1,
                time_in=step.time_in,
                time_out=step.time_out,
                delay_in=step.delay_in,
                delay_out=step.delay_out,
                time_position=step.time_position,
                delay_position=step.delay_position,
                time_color=step.time_color,
                delay_color=step.delay_color,
                time_beam=step.time_beam,
                delay_beam=step.delay_beam,
                curve_id=step.curve_id,
            )
        for ch in self.channels:
            step.assign_to_part(self.part_number, ch, self.params)
        step.update_total_time()
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)


class SequenceSetTrackingModeAction(Action):
    """Action to set Tracking (True) or Cue-Only (False) mode on a sequence."""

    name = "sequence.set_tracking_mode"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.enabled: bool = False
        self.old_enabled: bool = False

    def configure(self, sequence_index: float, enabled: bool) -> None:
        """Configure the tracking mode change."""
        self.sequence_index = float(sequence_index)
        self.enabled = bool(enabled)

    def _apply(self, enabled: bool) -> None:
        lightshow = self.app.lightshow
        sequence = (
            lightshow.main_playback
            if self.sequence_index == 1.0
            else lightshow.get_sequence(self.sequence_index)
        )
        if sequence is None:
            return
        sequence.tracking_mode = enabled
        if self.sequence_index == 1.0:
            lightshow.main_playback.tracking_mode = enabled
        lightshow.set_modified()
        self.app.emit("sequence.changed", self.sequence_index)

    def execute(self) -> None:
        lightshow = self.app.lightshow
        sequence = (
            lightshow.main_playback
            if self.sequence_index == 1.0
            else lightshow.get_sequence(self.sequence_index)
        )
        if sequence is not None:
            self.old_enabled = bool(getattr(sequence, "tracking_mode", False))
        self._apply(self.enabled)

    def undo(self) -> None:
        self._apply(self.old_enabled)

    def redo(self) -> None:
        self._apply(self.enabled)


class SequenceSetMibEnabledAction(Action):
    """Action to enable or disable Move In Black (MIB) on a sequence."""

    name = "sequence.set_mib_enabled"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.enabled: bool = False
        self.old_enabled: bool = False

    def configure(self, sequence_index: float, enabled: bool) -> None:
        """Configure the MIB mode change."""
        self.sequence_index = float(sequence_index)
        self.enabled = bool(enabled)

    def _apply(self, enabled: bool) -> None:
        lightshow = self.app.lightshow
        sequence = (
            lightshow.main_playback
            if self.sequence_index == 1.0
            else lightshow.get_sequence(self.sequence_index)
        )
        if sequence is None:
            return
        sequence.mib_enabled = enabled
        if self.sequence_index == 1.0:
            lightshow.main_playback.mib_enabled = enabled
        lightshow.set_modified()
        self.app.emit("sequence.changed", self.sequence_index)

    def execute(self) -> None:
        lightshow = self.app.lightshow
        sequence = (
            lightshow.main_playback
            if self.sequence_index == 1.0
            else lightshow.get_sequence(self.sequence_index)
        )
        if sequence is not None:
            self.old_enabled = bool(getattr(sequence, "mib_enabled", False))
        self._apply(self.enabled)

    def undo(self) -> None:
        self._apply(self.old_enabled)

    def redo(self) -> None:
        self._apply(self.enabled)


class SequenceSetGoBackModeAction(Action):
    """Action to set the GoBack timing mode on a sequence."""

    name = "sequence.set_goback_mode"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.mode: str = "default"
        self.old_mode: str = "default"

    def configure(self, sequence_index: float, mode: str) -> None:
        """Configure the GoBack timing mode change."""
        self.sequence_index = float(sequence_index)
        self.mode = normalize_goback_time_mode(mode)

    def _apply(self, mode: str) -> None:
        lightshow = self.app.lightshow
        sequence = _resolve_sequence(lightshow, self.sequence_index)
        if sequence is None:
            return
        sequence.goback_time_mode = mode
        lightshow.set_modified()
        self.app.emit("sequence.changed", self.sequence_index)
        self.app.emit("sequence.goback_mode_changed", self.sequence_index)

    def execute(self) -> None:
        sequence = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if sequence is not None:
            self.old_mode = normalize_goback_time_mode(
                getattr(sequence, "goback_time_mode", "default")
            )
        self._apply(self.mode)

    def undo(self) -> None:
        self._apply(self.old_mode)

    def redo(self) -> None:
        self._apply(self.mode)


def _resolve_sequence(
    lightshow: typing.Any,  # noqa: ANN401
    sequence_index: float,
) -> Sequence | None:
    """Resolve Sequence by index (1 = main_playback, >=2 = secondary)."""
    if lightshow is None:
        return None
    if float(sequence_index) == 1.0:
        return getattr(lightshow, "main_playback", None)
    return lightshow.get_sequence(float(sequence_index))


def _sync_sequence_fader_level(app: CoreApplication, seq: Sequence) -> None:
    """Ensure PlaybackArbitrator has the linked FaderSequence's current level."""
    arb = getattr(app, "playback_arbitrator", None)
    fader_bank = getattr(app.lightshow, "fader_bank", None)
    if arb is None or fader_bank is None:
        return
    levels: list[float] = []
    for page_faders in getattr(fader_bank, "faders", {}).values():
        for fader in page_faders.values():
            contents = getattr(fader, "contents", None)
            if isinstance(contents, Sequence) and contents.index == seq.index:
                levels.append(float(fader.level))
    if levels:
        arb.set_fader_level(seq.index, max(levels))


class SequenceGoAction(Action):
    """Trigger Go on a specific Sequence."""

    name = "sequence.go"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0

    def configure(self, sequence_index: float = 1.0) -> None:
        """Configure target sequence index."""
        self.sequence_index = float(sequence_index)

    def execute(self) -> bool:
        """Trigger Go on the target sequence."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return False
        _sync_sequence_fader_level(self.app, seq)
        seq.do_go(None)
        return True


class SequenceGoBackAction(Action):
    """Trigger Go Back on a specific Sequence."""

    name = "sequence.go_back"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0

    def configure(self, sequence_index: float = 1.0) -> None:
        """Configure target sequence index."""
        self.sequence_index = float(sequence_index)

    def execute(self) -> bool:
        """Trigger Go Back on the target sequence."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return False
        _sync_sequence_fader_level(self.app, seq)
        return bool(seq.go_back(None, None))


class SequencePauseAction(Action):
    """Pause any active transition on a specific Sequence."""

    name = "sequence.pause"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0

    def configure(self, sequence_index: float = 1.0) -> None:
        """Configure target sequence index."""
        self.sequence_index = float(sequence_index)

    def execute(self) -> bool:
        """Pause the target sequence."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return False
        seq.pause(None, None)
        return True


class SequenceReleaseAction(Action):
    """Release a specific Sequence and restore lower layers."""

    name = "sequence.release"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.fade_time: float | None = None

    def configure(
        self,
        sequence_index: float = 1.0,
        fade_time: float | None = None,
    ) -> None:
        """Configure target sequence index and optional release fade time."""
        self.sequence_index = float(sequence_index)
        self.fade_time = float(fade_time) if fade_time is not None else None

    def execute(self) -> bool:
        """Release the target sequence."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return False
        seq.release(fade_time=self.fade_time)
        return True


class SequenceAssertAction(Action):
    """Assert a specific Sequence so it reclaims ownership of its parameters."""

    name = "sequence.assert"
    can_undo = False

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0

    def configure(self, sequence_index: float = 1.0) -> None:
        """Configure target sequence index."""
        self.sequence_index = float(sequence_index)

    def execute(self) -> bool:
        """Assert the target sequence."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return False
        seq.assert_playback()
        return True


class SequenceReleaseAllAction(Action):
    """Release all active concurrent sequences."""

    name = "sequence.release_all"
    can_undo = False

    def configure(self) -> None:
        """No arguments required."""

    def execute(self) -> list[float]:
        """Release every active sequence in lightshow."""
        arb = getattr(self.app, "playback_arbitrator", None)
        active = arb.active_sequences() if arb is not None else []
        released: list[float] = []
        for idx in active:
            seq = _resolve_sequence(self.app.lightshow, idx)
            if seq is not None:
                seq.release()
                released.append(idx)
        return released


class SequenceSetPlaybackOptionsAction(Action):
    """Reversibly update multi-sequence playback options on a Sequence."""

    name = "sequence.set_playback_options"
    can_undo = True

    _OPTION_KEYS: tuple[str, ...] = (
        "priority",
        "htp_intensity",
        "auto_start",
        "auto_stop",
        "off_on_overwritten",
        "wrap_around",
        "release_on_end",
        "release_time",
    )

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.options: dict[str, typing.Any] = {}
        self._old_options: dict[str, typing.Any] = {}

    def configure(
        self,
        sequence_index: float,
        **options: typing.Any,  # noqa: ANN401
    ) -> None:
        """Configure target sequence index and playback option overrides."""
        self.sequence_index = float(sequence_index)
        self.options = {k: v for k, v in options.items() if k in self._OPTION_KEYS}

    def execute(self) -> bool:
        """Apply new playback options and record previous state for Undo."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None or not self.options:
            self.can_undo = False
            return False
        self._old_options = {
            k: getattr(seq, k) for k in self.options if hasattr(seq, k)
        }
        seq.apply_playback_options(self.options)
        self.app.lightshow.set_modified()
        self.app.emit("sequence.options_changed", seq.index)
        return True

    def undo(self) -> None:
        """Restore previous playback options."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return
        seq.apply_playback_options(self._old_options)
        self.app.lightshow.set_modified()
        self.app.emit("sequence.options_changed", seq.index)

    def redo(self) -> None:
        """Reapply updated playback options."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None:
            return
        seq.apply_playback_options(self.options)
        self.app.lightshow.set_modified()
        self.app.emit("sequence.options_changed", seq.index)

    def get_history_details(self) -> str:
        """Return sequence index for Undo History."""
        idx = (
            int(self.sequence_index)
            if self.sequence_index.is_integer()
            else self.sequence_index
        )
        return f"Seq {idx}"


class StepSetLinkAction(Action):
    """Action to set link_cue and loop_count on a sequence step."""

    name = "step.set_link"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.step_index: int = 0
        self.link_cue: float | None = None
        self.loop_count: int = 0
        self._old_link_cue: float | None = None
        self._old_loop_count: int = 0

    def configure(
        self,
        sequence_index: float,
        step_index: int,
        link_cue: float | None,
        loop_count: int = 0,
    ) -> None:
        """Configure target sequence, step index, link_cue, and loop_count."""
        self.sequence_index = float(sequence_index)
        self.step_index = int(step_index)
        self.link_cue = float(link_cue) if link_cue is not None else None
        self.loop_count = max(0, int(loop_count))

    def _apply(self, link_cue: float | None, loop_count: int) -> bool:
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None or not (0 <= self.step_index < len(seq.steps)):
            return False
        step = seq.steps[self.step_index]
        step.link_cue = link_cue
        step.loop_count = max(0, int(loop_count))
        seq._loop_counters.pop(self.step_index, None)  # pylint: disable=protected-access
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)
        self.app.emit("sequence.changed", seq)
        return True

    def execute(self) -> bool:
        """Save previous link/loop and apply new values."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None or not (0 <= self.step_index < len(seq.steps)):
            self.can_undo = False
            return False
        step = seq.steps[self.step_index]
        self._old_link_cue = getattr(step, "link_cue", None)
        self._old_loop_count = int(getattr(step, "loop_count", 0))
        return self._apply(self.link_cue, self.loop_count)

    def undo(self) -> None:
        """Restore previous link/loop."""
        self._apply(self._old_link_cue, self._old_loop_count)

    def redo(self) -> None:
        """Re-apply updated link/loop."""
        self._apply(self.link_cue, self.loop_count)


class StepSetCurveAction(Action):
    """Action to assign a fade curve_id to a sequence step."""

    name = "step.set_curve"
    can_undo = True

    def __init__(self, app: CoreApplication) -> None:
        super().__init__(app)
        self.sequence_index: float = 1.0
        self.step_index: int = 0
        self.curve_id: int = 0
        self._old_curve_id: int = 0

    def configure(self, sequence_index: float, step_index: int, curve_id: int) -> None:
        """Configure target sequence, step index, and curve_id."""
        self.sequence_index = float(sequence_index)
        self.step_index = int(step_index)
        self.curve_id = max(0, int(curve_id))

    def _apply(self, curve_id: int) -> bool:
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None or not (0 <= self.step_index < len(seq.steps)):
            return False
        seq.steps[self.step_index].curve_id = max(0, int(curve_id))
        self.app.lightshow.set_modified()
        self.app.emit("step.updated", self.sequence_index, self.step_index)
        self.app.emit("sequence.changed", seq)
        return True

    def execute(self) -> bool:
        """Save previous curve_id and apply new curve_id."""
        seq = _resolve_sequence(self.app.lightshow, self.sequence_index)
        if seq is None or not (0 <= self.step_index < len(seq.steps)):
            self.can_undo = False
            return False
        self._old_curve_id = int(getattr(seq.steps[self.step_index], "curve_id", 0))
        return self._apply(self.curve_id)

    def undo(self) -> None:
        """Restore previous curve_id."""
        self._apply(self._old_curve_id)

    def redo(self) -> None:
        """Re-apply updated curve_id."""
        self._apply(self.curve_id)
