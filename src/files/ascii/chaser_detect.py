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
"""Detect looping chaser sequences in parsed ASCII shows and convert to Effects."""

from __future__ import annotations

import typing
from dataclasses import dataclass

from olc.show.effect import (
    DistributeDirection,
    EffectDefinition,
    EffectStep,
)
from olc.show.fader import FaderType

_MAX_HEURISTIC_STEPS = 32
_MAX_HEURISTIC_STEP_SEC = 10.0


@dataclass(frozen=True)
class DetectedChaser:
    """Summary of a chaser sequence detected in parsed ASCII data."""

    seq_id: int
    label: str
    category: str  # "parametric" | "step_based"
    reason: str  # "explicit_chase" | "loop_heuristic"
    step_count: int
    bpm: float | None
    direction: str
    single_shot: bool
    channels: tuple[int, ...]

    @property
    def summary(self) -> str:
        """Human-readable one-line summary for the import dialog."""
        lbl = f' "{self.label}"' if self.label else ""
        rate = f"{self.bpm:.0f} BPM" if self.bpm else f"{self.step_count} steps"
        extra = f", {self.direction}" if self.direction != "forward" else ""
        return (
            f"Seq {self.seq_id}{lbl} → Step-Based Effect "
            f"({self.step_count} steps, {rate}{extra})"
        )


def _normalize_step_channels(raw_chs: dict[typing.Any, typing.Any]) -> dict[int, float]:
    """Extract active (> 0) channel levels normalized to [0.0..1.0]."""
    out: dict[int, float] = {}
    for k, v in raw_chs.items():
        try:
            ch = int(k)
            val = float(v)
        except (TypeError, ValueError):
            continue
        if ch < 1 or val <= 0.0:
            continue
        # ASCII parser stores normalized 0..1 or 0..255 depending on path
        norm = val / 255.0 if val > 1.0 else val
        out[ch] = max(0.0, min(1.0, norm))
    return out


def _extract_ordered_steps(
    seq_dict: dict[str, typing.Any],
) -> list[dict[str, typing.Any]]:
    """Return ordered list of step dicts with resolved normalized channels."""
    steps_map: dict[int, dict[str, typing.Any]] = seq_dict.get("steps", {})
    cues_map: dict[float, dict[str, typing.Any]] = seq_dict.get("cues", {})
    ordered: list[dict[str, typing.Any]] = []
    for step_idx in sorted(steps_map.keys()):
        st = steps_map[step_idx]
        cue_num = st.get("cue")
        cue = cues_map.get(cue_num, {}) if cue_num is not None else {}
        chs = _normalize_step_channels(cue.get("channels", {}))
        ordered.append(
            {
                "cue": cue_num,
                "time_in": float(st.get("time_in", 0.0) or 0.0),
                "time_out": float(st.get("time_out", 0.0) or 0.0),
                "wait": float(st.get("wait", 0.0) or 0.0),
                "has_auto_follow": bool(st.get("has_auto_follow", False))
                or float(st.get("wait", 0.0) or 0.0) > 0.0,
                "link_cue": st.get("link_cue"),
                "label": str(st.get("text") or cue.get("text") or ""),
                "channels": chs,
            }
        )
    return ordered


def _is_heuristic_chaser(steps: list[dict[str, typing.Any]]) -> bool:
    """Return True if *steps* form a tight auto-following LINK loop."""
    n = len(steps)
    if n < 2 or n > _MAX_HEURISTIC_STEPS:
        return False
    first_cue = steps[0]["cue"]
    last_link = steps[-1]["link_cue"]
    if first_cue is None or last_link is None:
        return False
    if abs(float(last_link) - float(first_cue)) > 1e-4:
        return False
    # All steps must auto-follow (either wait > 0 or explicit follow flag)
    if not all(st["has_auto_follow"] for st in steps):
        return False
    durations = [max(0.02, st["time_in"] + st["wait"]) for st in steps]
    mean_dur = sum(durations) / n
    return mean_dur <= _MAX_HEURISTIC_STEP_SEC


def _collect_ordered_channels(steps: list[dict[str, typing.Any]]) -> list[int]:
    """Return unique active channels in order of first appearance across *steps*."""
    ordered: list[int] = []
    seen: set[int] = set()
    for st in steps:
        for ch in sorted(st["channels"].keys()):
            if ch not in seen:
                seen.add(ch)
                ordered.append(ch)
    return ordered


def _direction_from_meta(meta: dict[str, typing.Any]) -> DistributeDirection:
    if meta.get("bounce"):
        return DistributeDirection.BOUNCE
    if meta.get("reverse"):
        return DistributeDirection.BACKWARD
    return DistributeDirection.FORWARD


def detect_ascii_chasers(data: dict[str, typing.Any]) -> list[DetectedChaser]:
    """Scan parsed ASCII ``data['sequences']`` and return all detected chasers."""
    detected: list[DetectedChaser] = []
    sequences: dict[int, dict[str, typing.Any]] = data.get("sequences", {})
    for seq_id in sorted(sequences.keys()):
        seq = sequences[seq_id]
        steps = _extract_ordered_steps(seq)
        if len(steps) < 2:
            continue
        is_explicit = seq.get("mode") == "chase"
        if is_explicit:
            reason = "explicit_chase"
        elif _is_heuristic_chaser(steps):
            reason = "loop_heuristic"
        else:
            continue

        meta: dict[str, typing.Any] = seq.get("chase_meta", {}) or {}
        ordered_chs = _collect_ordered_channels(steps)
        raw_bpm = float(meta.get("bpm", 0.0) or 0.0)
        rate_factor = float(meta.get("rate_factor", 256.0) or 256.0) / 256.0
        bpm: float | None = raw_bpm * rate_factor if raw_bpm > 0.0 else None
        direction = _direction_from_meta(meta)
        detected.append(
            DetectedChaser(
                seq_id=seq_id,
                label=str(seq.get("label", "") or ""),
                category="step_based",
                reason=reason,
                step_count=len(steps),
                bpm=bpm,
                direction=direction.value,
                single_shot=bool(meta.get("single_shot", False)),
                channels=tuple(ordered_chs),
            )
        )
    return detected


def _next_free_effect_number(effects: list[dict[str, typing.Any]]) -> float:
    used = {round(float(e.get("number", 0.0)), 3) for e in effects}
    num = 101.0
    while num in used:
        num += 1.0
    return num


def _build_effect_for_chaser(
    eff_num: float,
    chaser: DetectedChaser,
    seq: dict[str, typing.Any],
) -> tuple[EffectDefinition, list[int]]:
    """Build an exact Step-Based EffectDefinition from *seq*."""
    steps = _extract_ordered_steps(seq)
    meta: dict[str, typing.Any] = seq.get("chase_meta", {}) or {}
    direction = _direction_from_meta(meta)
    label = chaser.label or f"Chase {chaser.seq_id}"
    ordered_chs = _collect_ordered_channels(steps)

    eff_steps = [
        EffectStep(
            channels=st["channels"],
            in_time=st["time_in"],
            dwell_time=st["wait"],
            out_time=st["time_out"],
            label=st["label"],
        )
        for st in steps
    ]
    eff = EffectDefinition(
        number=eff_num,
        label=label,
        steps=eff_steps,
        bpm=chaser.bpm,
        direction=direction,
        single_shot=chaser.single_shot,
    )
    return eff, ordered_chs


def convert_chasers_to_effects(
    data: dict[str, typing.Any],
    *,
    keep_source_sequences: bool = False,
    selected_seq_ids: set[int] | None = None,
) -> list[dict[str, typing.Any]]:
    """Convert detected ASCII chaser sequences in *data* into OLC Effects.

    Rewires any faders referencing a converted sequence into ``FaderType.EFFECT``.
    Returns metadata dicts for every converted chaser.
    """
    chasers = detect_ascii_chasers(data)
    if not chasers:
        return []
    effects_list: list[dict[str, typing.Any]] = data.setdefault("effects", [])
    sequences: dict[int, dict[str, typing.Any]] = data.get("sequences", {})
    faders: dict[int, dict[int, dict[str, typing.Any]]] = data.setdefault("faders", {})
    converted: list[dict[str, typing.Any]] = []
    seq_to_effect: dict[int, tuple[float, list[int]]] = {}

    for ch in chasers:
        if selected_seq_ids is not None and ch.seq_id not in selected_seq_ids:
            continue
        seq = sequences.get(ch.seq_id)
        if seq is None:
            continue
        eff_num = _next_free_effect_number(effects_list)
        eff_def, ordered_chs = _build_effect_for_chaser(eff_num, ch, seq)
        effects_list.append(eff_def.to_dict())
        seq_to_effect[ch.seq_id] = (eff_num, ordered_chs)
        converted.append(
            {
                "seq_id": ch.seq_id,
                "effect_number": eff_num,
                "category": ch.category,
                "label": eff_def.label,
                "channels": ordered_chs,
            }
        )
        if not keep_source_sequences and ch.seq_id != 1:
            sequences.pop(ch.seq_id, None)

    # Rewire any faders pointing to converted sequences -> FaderType.EFFECT
    if seq_to_effect:
        for fcfg in faders.values():
            if not isinstance(fcfg, dict):
                continue
            if fcfg.get("type") == FaderType.SEQUENCE:
                raw_target = fcfg.get("contents")
                try:
                    target_seq = int(raw_target) if raw_target is not None else 0
                except (TypeError, ValueError):
                    target_seq = 0
                if target_seq in seq_to_effect:
                    eff_num, ordered_chs = seq_to_effect[target_seq]
                    fcfg["type"] = FaderType.EFFECT
                    fcfg["contents"] = eff_num
                    fcfg["effect_channels"] = list(ordered_chs)

    return converted
