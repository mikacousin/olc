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
"""Headless read-only preview and EOS-style execution for UPDATE commands."""

from __future__ import annotations

import dataclasses
import typing

from olc.define import MAX_CHANNELS
from olc.show.step import get_parameter_family

if typing.TYPE_CHECKING:
    from olc.core.app import CoreApplication

_FAMILY_SHORT: dict[str, str] = {
    "intensity": "I",
    "position": "P",
    "focus": "P",
    "color": "C",
    "beam": "B",
}


@dataclasses.dataclass
class ChannelParamDiff:
    """One before/after parameter change included in an UPDATE preview."""

    channel: int
    param: str
    family: str
    old_value: str
    new_value: str
    ref_label: str | None = None


@dataclasses.dataclass
class UpdateTargetSummary:
    """One target (Cue, Preset, Palette, or Group) affected by an UPDATE."""

    key: str
    kind: typing.Literal["cue", "preset", "palette", "group"]
    label: str
    target_id: tuple[str | int | float, ...]
    channels: list[int]
    families: list[str]
    diffs: list[ChannelParamDiff]
    cascade_cues: list[str]
    selected: bool = True


@dataclasses.dataclass
class UpdateOptions:
    """Interactive EOS-style options toggled in the Update Summary banner."""

    cue_only: bool = False
    make_absolute: bool = False
    selected_keys: set[str] | None = None


@dataclasses.dataclass
class UpdatePlan:
    """Full preview of what an UPDATE command will record."""

    raw_cmd: str
    targets: list[UpdateTargetSummary]
    total_changes: int
    warning: str | None = None


def is_update_command(text: str) -> bool:
    """Return True when *text* is an active UPDATE command buffer."""
    up = str(text or "").strip().upper()
    return up == "UPDATE" or up.startswith("UPDATE ") or " UPDATE " in up


def _fmt_num(num: float) -> str:
    val = float(num)
    if val.is_integer():
        return str(int(val))
    return f"{val:g}"


def _fmt_palette_label(category: str, number: float) -> str:
    num_str = _fmt_num(number)
    names = {
        "intensity": "IP",
        "focus": "FP",
        "position": "FP",
        "color": "CP",
        "beam": "BP",
        "preset": "Preset",
    }
    prefix = names.get(str(category).lower(), str(category).upper())
    return f"{prefix} {num_str}"


def _fmt_pct_255(val: float) -> str:
    return f"{round(max(0.0, min(255.0, float(val))) / 255.0 * 100.0)}%"


def _fmt_pct_unit(val: float) -> str:
    fval = float(val)
    if fval > 1.0:
        return _fmt_pct_255(fval)
    return f"{round(max(0.0, min(1.0, fval)) * 100.0)}%"


def _fmt_param_val(param: str, val: object) -> str:
    if isinstance(val, bool):
        return "On" if val else "Off"
    if isinstance(val, (int, float)):
        if param == "intensity":
            return _fmt_pct_255(float(val))
        return f"{float(val):.2f}".rstrip("0").rstrip(".")
    return str(val)


def _param_family_code(param: str) -> str:
    fam = get_parameter_family(param)
    return _FAMILY_SHORT.get(fam, "B")


def find_cascade_cues(
    lightshow: typing.Any,  # noqa: ANN401
    category: str,
    number: float,
) -> list[str]:
    """Return formatted cue labels (e.g. '1/3') referencing *(category, number)*."""
    if lightshow is None:
        return []
    cat_low = str(category).lower()
    num_f = float(number)

    # Collect presets that indirectly reference this palette
    linked_presets: set[float] = set()
    palettes = getattr(lightshow, "palettes", None)
    if palettes is not None and cat_low != "preset":
        for preset in palettes.list_by_category("preset"):
            for param_map in getattr(preset, "palette_refs", {}).values():
                if not isinstance(param_map, dict):
                    continue
                for ref_cat, ref_num in param_map.values():
                    if str(ref_cat).lower() == cat_low and float(ref_num) == num_f:
                        linked_presets.add(float(preset.number))

    seqs: list[typing.Any] = []
    seq_dict = getattr(lightshow, "sequences", None)
    if isinstance(seq_dict, dict) and seq_dict:
        seqs.extend(seq_dict[k] for k in sorted(seq_dict))
    else:
        main_pb = getattr(lightshow, "main_playback", None)
        if main_pb is not None:
            seqs.append(main_pb)

    out: list[str] = []
    seen: set[str] = set()
    for seq in seqs:
        seq_id = int(getattr(seq, "index", 1))
        for step in getattr(seq, "steps", []):
            cue = getattr(step, "cue", None)
            if cue is None:
                continue
            hit = False
            for param_map in getattr(cue, "palette_refs", {}).values():
                if not isinstance(param_map, dict):
                    continue
                for ref_cat, ref_num in param_map.values():
                    rc = str(ref_cat).lower()
                    rn = float(ref_num)
                    if (rc == cat_low and rn == num_f) or (
                        rc == "preset" and rn in linked_presets
                    ):
                        hit = True
                        break
                if hit:
                    break
            if hit:
                lbl = f"{seq_id}/{_fmt_num(cue.number)}"
                if lbl not in seen:
                    seen.add(lbl)
                    out.append(lbl)
    return out


def _get_live_user_levels(app: CoreApplication) -> dict[int, float]:
    backend = getattr(app, "backend", None)
    if not backend or not getattr(backend, "dmx", None):
        return {}
    user_levels = backend.dmx.levels.get("user", [])
    limit = min(MAX_CHANNELS, len(user_levels))
    return {
        ch: float(user_levels[ch - 1])
        for ch in range(1, limit + 1)
        if float(user_levels[ch - 1]) > 0.0
    }


def _get_live_device_values(
    app: CoreApplication,
    executor: typing.Any,  # noqa: ANN401
) -> dict[int, dict[str, typing.Any]]:
    lightshow = getattr(app, "lightshow", None)
    patch = getattr(lightshow, "patch", None) if lightshow is not None else None
    if patch is None or not isinstance(getattr(patch, "devices", None), dict):
        return {}
    out: dict[int, dict[str, typing.Any]] = {}
    for dev_id, dev in patch.devices.items():
        vals = executor._get_device_active_values(dev)  # noqa: SLF001
        if vals:
            out[int(dev_id)] = vals
    return out


def _resolve_target_cue(
    lightshow: typing.Any,  # noqa: ANN401
    seq_id: int | None,
    cue_id: float | None,
) -> tuple[typing.Any, int, typing.Any]:
    target_seq = None
    seq_dict = getattr(lightshow, "sequences", None)
    eff_seq = int(seq_id) if seq_id is not None else 1
    if isinstance(seq_dict, dict):
        target_seq = seq_dict.get(eff_seq)
    if target_seq is None and eff_seq == 1:
        target_seq = getattr(lightshow, "main_playback", None)
    if target_seq is None:
        return None, eff_seq, None

    if cue_id is not None:
        cue = lightshow.get_cue(cue_id, eff_seq)
        return target_seq, eff_seq, cue

    if hasattr(target_seq, "get_current_step"):
        step = target_seq.get_current_step()
    elif (
        0 <= getattr(target_seq, "position", -1) < len(getattr(target_seq, "steps", []))
    ):
        step = target_seq.steps[target_seq.position]
    else:
        step = None
    cue = getattr(step, "cue", None) if step is not None else None
    return target_seq, eff_seq, cue


def _is_selected(key: str, default: bool, options: UpdateOptions | None) -> bool:
    if options is not None and options.selected_keys is not None:
        return key in options.selected_keys
    return default


def _build_cue_and_ref_targets(
    app: CoreApplication,
    cue: typing.Any,  # noqa: ANN401
    seq_id: int,
    options: UpdateOptions | None,
) -> list[UpdateTargetSummary]:
    from olc.core.parser.executor import CommandExecutor  # noqa: PLC0415

    lightshow = getattr(app, "lightshow", None)
    executor = CommandExecutor(app)
    live_user = _get_live_user_levels(app)
    live_devs = _get_live_device_values(app, executor)
    live_state = getattr(app, "live_state", None)
    palettes = getattr(lightshow, "palettes", None) if lightshow is not None else None

    cue_diffs: list[ChannelParamDiff] = []
    ref_diffs: dict[tuple[str, float], list[ChannelParamDiff]] = {}

    all_chs = sorted(
        set(getattr(cue, "channels", {}))
        | set(live_user)
        | set(getattr(cue, "device_values", {}))
        | set(live_devs)
    )
    for ch in all_chs:
        cue_refs_ch = getattr(cue, "palette_refs", {}).get(ch, {})
        live_refs_ch = (
            live_state.get_channel_refs(ch)
            if live_state is not None and hasattr(live_state, "get_channel_refs")
            else {}
        )
        # Intensity diff
        old_int = float(cue.channels.get(ch, 0.0))
        new_int = float(live_user.get(ch, old_int))
        if ch in live_user and abs(new_int - old_int) >= 0.5:
            ref = live_refs_ch.get("intensity") or cue_refs_ch.get("intensity")
            ref_lbl = _fmt_palette_label(ref[0], ref[1]) if ref else None
            diff = ChannelParamDiff(
                channel=ch,
                param="intensity",
                family="I",
                old_value=_fmt_pct_255(old_int),
                new_value=_fmt_pct_255(new_int),
                ref_label=ref_lbl,
            )
            cue_diffs.append(diff)
            if ref is not None and palettes is not None:
                rc, rn = str(ref[0]).lower(), float(ref[1])
                if palettes.get(rc, rn) is not None:
                    ref_diffs.setdefault((rc, rn), []).append(diff)

        # Device parameter diffs (for channels with manual overrides or live vals)
        manual_params = (
            live_state.get_manual_params(ch)
            if live_state is not None and hasattr(live_state, "get_manual_params")
            else set()
        )
        old_pvals = cue.device_values.get(ch, {})
        new_pvals = live_devs.get(ch, {})
        for param, new_v in new_pvals.items():
            if param == "intensity":
                continue
            if manual_params and param not in manual_params:
                continue
            old_v = old_pvals.get(param)
            if old_v == new_v:
                continue
            fam = _param_family_code(param)
            ref = live_refs_ch.get(param) or cue_refs_ch.get(param)
            if ref is None:
                fam_key = get_parameter_family(param)
                ref = live_refs_ch.get(fam_key) or cue_refs_ch.get(fam_key)
            ref_lbl = _fmt_palette_label(ref[0], ref[1]) if ref else None
            diff = ChannelParamDiff(
                channel=ch,
                param=param,
                family=fam,
                old_value=_fmt_param_val(param, old_v) if old_v is not None else "—",
                new_value=_fmt_param_val(param, new_v),
                ref_label=ref_lbl,
            )
            cue_diffs.append(diff)
            if ref is not None and palettes is not None:
                rc, rn = str(ref[0]).lower(), float(ref[1])
                if palettes.get(rc, rn) is not None:
                    ref_diffs.setdefault((rc, rn), []).append(diff)

    targets: list[UpdateTargetSummary] = []
    make_abs = bool(options and options.make_absolute)

    for (rc, rn), rdiffs in sorted(ref_diffs.items()):
        pal = palettes.get(rc, rn) if palettes is not None else None
        pal_name = getattr(pal, "text", "") if pal is not None else ""
        lbl = _fmt_palette_label(rc, rn)
        if pal_name:
            lbl = f'{lbl} "{pal_name}"'
        key = f"palette:{rc}:{rn}"
        kind: typing.Literal["preset", "palette"] = (
            "preset" if rc == "preset" else "palette"
        )
        chs = sorted({d.channel for d in rdiffs})
        fams = sorted({d.family for d in rdiffs})
        casc = find_cascade_cues(lightshow, rc, rn)
        targets.append(
            UpdateTargetSummary(
                key=key,
                kind=kind,
                label=lbl,
                target_id=(rc, rn),
                channels=chs,
                families=fams,
                diffs=rdiffs,
                cascade_cues=casc,
                selected=_is_selected(key, not make_abs, options),
            )
        )

    cue_key = f"cue:{seq_id}:{float(cue.number)}"
    cue_lbl = f"Cue {seq_id}/{_fmt_num(cue.number)}"
    cue_text = getattr(cue, "text", "")
    if cue_text:
        cue_lbl = f'{cue_lbl} "{cue_text}"'
    cue_chs = sorted({d.channel for d in cue_diffs})
    cue_fams = sorted({d.family for d in cue_diffs})
    targets.append(
        UpdateTargetSummary(
            key=cue_key,
            kind="cue",
            label=cue_lbl,
            target_id=(seq_id, float(cue.number)),
            channels=cue_chs,
            families=cue_fams,
            diffs=cue_diffs,
            cascade_cues=[],
            selected=_is_selected(cue_key, True, options),
        )
    )
    return targets


def _build_palette_target(
    app: CoreApplication,
    category: str,
    palette_id: float,
    options: UpdateOptions | None,
) -> list[UpdateTargetSummary]:
    from olc.core.parser.executor import CommandExecutor  # noqa: PLC0415

    lightshow = getattr(app, "lightshow", None)
    palettes = getattr(lightshow, "palettes", None) if lightshow is not None else None
    pal = palettes.get(category, palette_id) if palettes is not None else None
    if pal is None:
        return []

    executor = CommandExecutor(app)
    live_user = _get_live_user_levels(app)
    live_devs = _get_live_device_values(app, executor)
    active_sel = [int(ch) for ch in getattr(app, "selected_channels", [])]
    if active_sel:
        candidates = active_sel
    else:
        candidates = sorted(
            set(pal.channels) | set(pal.device_values) | set(live_user) | set(live_devs)
        )

    diffs: list[ChannelParamDiff] = []
    for ch in candidates:
        if ch in live_user:
            old_u = float(pal.channels.get(ch, 0.0))
            new_u = float(live_user[ch]) / 255.0
            if abs(new_u - old_u) >= 0.005:
                diffs.append(
                    ChannelParamDiff(
                        channel=ch,
                        param="intensity",
                        family="I",
                        old_value=_fmt_pct_unit(old_u),
                        new_value=_fmt_pct_unit(new_u),
                    )
                )
        old_dv = pal.device_values.get(ch, {})
        new_dv = live_devs.get(ch, {})
        for param, new_v in new_dv.items():
            if param == "intensity":
                continue
            old_v = old_dv.get(param)
            if old_v != new_v:
                diffs.append(
                    ChannelParamDiff(
                        channel=ch,
                        param=param,
                        family=_param_family_code(param),
                        old_value=_fmt_param_val(param, old_v)
                        if old_v is not None
                        else "—",
                        new_value=_fmt_param_val(param, new_v),
                    )
                )

    rc = str(category).lower()
    rn = float(palette_id)
    lbl = _fmt_palette_label(rc, rn)
    if getattr(pal, "text", ""):
        lbl = f'{lbl} "{pal.text}"'
    key = f"palette:{rc}:{rn}"
    kind: typing.Literal["preset", "palette"] = (
        "preset" if rc == "preset" else "palette"
    )
    return [
        UpdateTargetSummary(
            key=key,
            kind=kind,
            label=lbl,
            target_id=(rc, rn),
            channels=sorted({d.channel for d in diffs}),
            families=sorted({d.family for d in diffs}),
            diffs=diffs,
            cascade_cues=find_cascade_cues(lightshow, rc, rn),
            selected=_is_selected(key, True, options),
        )
    ]


def _build_group_target(
    app: CoreApplication,
    group_id: float,
    explicit_channels: list[int] | None,
    options: UpdateOptions | None,
) -> list[UpdateTargetSummary]:
    lightshow = getattr(app, "lightshow", None)
    groups = getattr(lightshow, "groups", None) if lightshow is not None else None
    grp = groups.get(float(group_id)) if groups is not None else None
    if grp is None:
        return []
    old_chs = list(getattr(grp, "channels", []))
    new_chs = (
        list(explicit_channels)
        if explicit_channels is not None
        else list(getattr(app, "selected_channels", []))
    )
    diffs: list[ChannelParamDiff] = []
    for ch in new_chs:
        if ch not in old_chs:
            diffs.append(
                ChannelParamDiff(
                    channel=ch,
                    param="group",
                    family="I",
                    old_value="—",
                    new_value="Added",
                )
            )
    for ch in old_chs:
        if ch not in new_chs:
            diffs.append(
                ChannelParamDiff(
                    channel=ch,
                    param="group",
                    family="I",
                    old_value="In group",
                    new_value="Removed",
                )
            )
    key = f"group:{float(group_id)}"
    lbl = f"Group {_fmt_num(group_id)}"
    if getattr(grp, "text", ""):
        lbl = f'{lbl} "{grp.text}"'
    return [
        UpdateTargetSummary(
            key=key,
            kind="group",
            label=lbl,
            target_id=(float(group_id),),
            channels=new_chs,
            families=["I"] if diffs else [],
            diffs=diffs,
            cascade_cues=[],
            selected=_is_selected(key, True, options),
        )
    ]


def _build_modified_ref_targets(
    app: CoreApplication,
    options: UpdateOptions | None,
) -> list[UpdateTargetSummary]:
    """Build Preset/Palette targets for parameters modified after recalling a ref."""
    from olc.core.parser.executor import CommandExecutor  # noqa: PLC0415

    lightshow = getattr(app, "lightshow", None)
    live_state = getattr(app, "live_state", None)
    palettes = getattr(lightshow, "palettes", None) if lightshow is not None else None
    if (
        live_state is None
        or palettes is None
        or not hasattr(live_state, "get_all_modified_refs")
    ):
        return []

    mod_refs = live_state.get_all_modified_refs()
    if not mod_refs:
        return []

    executor = CommandExecutor(app)
    live_user = _get_live_user_levels(app)
    live_devs = _get_live_device_values(app, executor)

    by_ref: dict[tuple[str, float], list[ChannelParamDiff]] = {}
    for ch, param_refs in sorted(mod_refs.items()):
        for param, ref in sorted(param_refs.items()):
            rc, rn = str(ref[0]).lower(), float(ref[1])
            pal = palettes.get(rc, rn)
            if pal is None:
                continue
            if param == "intensity":
                if ch not in live_user:
                    continue
                raw_u = float(live_user[ch])
                new_u = raw_u / 255.0 if raw_u > 1.0 else raw_u
                old_u = float(pal.channels.get(ch, 0.0))
                if abs(new_u - old_u) < 0.005:
                    continue
                by_ref.setdefault((rc, rn), []).append(
                    ChannelParamDiff(
                        channel=ch,
                        param="intensity",
                        family="I",
                        old_value=_fmt_pct_unit(old_u),
                        new_value=_fmt_pct_unit(new_u),
                        ref_label=_fmt_palette_label(rc, rn),
                    )
                )
            else:
                new_pvals = live_devs.get(ch, {})
                if param not in new_pvals:
                    continue
                new_v = new_pvals[param]
                old_v = pal.device_values.get(ch, {}).get(param)
                if old_v == new_v:
                    continue
                by_ref.setdefault((rc, rn), []).append(
                    ChannelParamDiff(
                        channel=ch,
                        param=param,
                        family=_param_family_code(param),
                        old_value=_fmt_param_val(param, old_v)
                        if old_v is not None
                        else "—",
                        new_value=_fmt_param_val(param, new_v),
                        ref_label=_fmt_palette_label(rc, rn),
                    )
                )

    make_abs = bool(options and options.make_absolute)
    targets: list[UpdateTargetSummary] = []
    for (rc, rn), rdiffs in sorted(by_ref.items()):
        pal = palettes.get(rc, rn)
        pal_name = getattr(pal, "text", "") if pal is not None else ""
        lbl = _fmt_palette_label(rc, rn)
        if pal_name:
            lbl = f'{lbl} "{pal_name}"'
        key = f"palette:{rc}:{rn}"
        kind: typing.Literal["preset", "palette"] = (
            "preset" if rc == "preset" else "palette"
        )
        targets.append(
            UpdateTargetSummary(
                key=key,
                kind=kind,
                label=lbl,
                target_id=(rc, rn),
                channels=sorted({d.channel for d in rdiffs}),
                families=sorted({d.family for d in rdiffs}),
                diffs=rdiffs,
                cascade_cues=find_cascade_cues(lightshow, rc, rn),
                selected=_is_selected(key, not make_abs, options),
            )
        )
    return targets


def build_update_plan(
    app: CoreApplication,
    raw_cmd: str,
    options: UpdateOptions | None = None,
) -> UpdatePlan:
    """Compute a read-only `UpdatePlan` for an active UPDATE command string."""
    from olc.core.parser.ast_nodes import (  # noqa: PLC0415
        UpdateCueCommandNode,
        UpdateGroupCommandNode,
        UpdatePaletteCommandNode,
    )
    from olc.core.parser.executor import CommandExecutor  # noqa: PLC0415
    from olc.core.parser.parser import CommandParser, CommandSyntaxError  # noqa: PLC0415

    lightshow = getattr(app, "lightshow", None)
    if lightshow is None:
        return UpdatePlan(raw_cmd=raw_cmd, targets=[], total_changes=0)

    trimmed = str(raw_cmd or "").strip()
    parse_text = "UPDATE" if trimmed.upper() in ("UPDATE", "UPDATE CUE") else trimmed
    parser = CommandParser()
    try:
        node = parser.parse(parse_text)
    except CommandSyntaxError:
        return UpdatePlan(raw_cmd=raw_cmd, targets=[], total_changes=0)

    targets: list[UpdateTargetSummary] = []
    warning: str | None = None

    if isinstance(node, UpdateCueCommandNode):
        mod_ref_targets = (
            _build_modified_ref_targets(app, options) if node.cue_id is None else []
        )
        _seq, eff_seq, cue = _resolve_target_cue(
            lightshow, node.sequence_id, node.cue_id
        )
        if cue is not None and (float(cue.number) != 0.0 or not mod_ref_targets):
            cue_targets = _build_cue_and_ref_targets(app, cue, eff_seq, options)
            seen_keys = {t.key for t in mod_ref_targets}
            targets = list(mod_ref_targets)
            for t in cue_targets:
                if t.key not in seen_keys:
                    targets.append(t)
        elif mod_ref_targets:
            targets = mod_ref_targets
        else:
            warning = "No active cue to update"
    elif isinstance(node, UpdatePaletteCommandNode):
        targets = _build_palette_target(app, node.category, node.palette_id, options)
    elif isinstance(node, UpdateGroupCommandNode):
        explicit = (
            CommandExecutor(app).resolve_ordered_selection(node.selection)
            if node.selection is not None
            else None
        )
        targets = _build_group_target(app, node.group_id, explicit, options)

    total = sum(len(t.diffs) for t in targets if t.selected)
    return UpdatePlan(
        raw_cmd=raw_cmd,
        targets=targets,
        total_changes=total,
        warning=warning,
    )


def _protect_next_cue_for_cue_only(
    app: CoreApplication,
    target_seq: typing.Any,  # noqa: ANN401
    cue: typing.Any,  # noqa: ANN401
    new_channels: dict[int, float],
    new_device_values: dict[int, dict[str, typing.Any]],
) -> None:
    """Copy pre-update cue values into Cue N+1 when Cue Only is enabled."""
    if not getattr(target_seq, "tracking_mode", False):
        return
    steps = getattr(target_seq, "steps", [])
    idx = next(
        (
            i
            for i, s in enumerate(steps)
            if getattr(s, "cue", None) is not None
            and float(s.cue.number) == float(cue.number)
        ),
        None,
    )
    if idx is None or idx + 1 >= len(steps):
        return
    next_cue = getattr(steps[idx + 1], "cue", None)
    if next_cue is None:
        return

    next_chs = dict(getattr(next_cue, "channels", {}))
    next_devs = {
        int(ch): dict(vals)
        for ch, vals in getattr(next_cue, "device_values", {}).items()
    }
    changed = False

    for ch in set(cue.channels) | set(new_channels):
        old_v = float(cue.channels.get(ch, 0.0))
        new_v = float(new_channels.get(ch, 0.0))
        if abs(old_v - new_v) >= 0.5 and ch not in next_chs:
            next_chs[ch] = old_v
            changed = True

    for ch, new_p in new_device_values.items():
        old_p = cue.device_values.get(ch, {})
        for param, nv in new_p.items():
            if param == "intensity":
                continue
            ov = old_p.get(param)
            if ov is not None and ov != nv and param not in next_devs.get(ch, {}):
                next_devs.setdefault(ch, {})[param] = ov
                changed = True

    if changed:
        app.action_registry.execute(
            "cue.update",
            next_cue.number,
            next_cue.sequence,
            next_chs,
            device_values=next_devs,
            palette_refs=dict(getattr(next_cue, "palette_refs", {})),
            effect_refs=dict(getattr(next_cue, "effect_refs", {})),
        )


def execute_update_plan(
    app: CoreApplication,
    plan: UpdatePlan,
    options: UpdateOptions,
) -> tuple[bool, str]:
    """Execute all selected targets in *plan* respecting EOS *options*."""
    from olc.core.parser.executor import CommandExecutor  # noqa: PLC0415

    lightshow = getattr(app, "lightshow", None)
    if lightshow is None:
        return False, "LightShow not available"

    selected_targets = [t for t in plan.targets if t.selected]
    if not selected_targets:
        return False, "No update target selected"

    executor = CommandExecutor(app)
    updated_labels: list[str] = []
    total_diffs = 0

    for target in selected_targets:
        if target.kind in ("palette", "preset"):
            cat, num = str(target.target_id[0]), float(target.target_id[1])
            live_user = _get_live_user_levels(app)
            live_devs = _get_live_device_values(app, executor)
            channels_data: dict[int, float] = {}
            device_data: dict[int, dict[str, typing.Any]] = {}
            for d in target.diffs:
                if d.param == "intensity" and d.channel in live_user:
                    raw_u = float(live_user[d.channel])
                    channels_data[d.channel] = raw_u / 255.0 if raw_u > 1.0 else raw_u
                elif d.channel in live_devs and d.param in live_devs[d.channel]:
                    device_data.setdefault(d.channel, {})[d.param] = live_devs[
                        d.channel
                    ][d.param]
            app.action_registry.execute(
                "palette.update",
                cat,
                num,
                channels_data=channels_data or None,
                device_values=device_data or None,
            )
            live_state = getattr(app, "live_state", None)
            if live_state is not None and hasattr(live_state, "clear_modified_refs"):
                by_ch: dict[int, list[str]] = {}
                for d in target.diffs:
                    by_ch.setdefault(d.channel, []).append(d.param)
                for ch, plist in by_ch.items():
                    live_state.set_palette_refs(
                        ch, {p: (cat, num) for p in plist}, mark_manual=False
                    )
                    live_state.clear_modified_refs(ch, plist)
            updated_labels.append(_fmt_palette_label(cat, num))
            total_diffs += len(target.diffs)
        elif target.kind == "cue":
            seq_id, cue_num = int(target.target_id[0]), float(target.target_id[1])
            target_seq, _eff, cue = _resolve_target_cue(lightshow, seq_id, cue_num)
            if cue is None or target_seq is None:
                continue

            new_channels = dict(cue.channels)
            live_user = _get_live_user_levels(app)
            for ch in range(1, MAX_CHANNELS + 1):
                if ch in live_user:
                    new_channels[ch] = live_user[ch]

            new_device_values = _get_live_device_values(app, executor)
            merged_device_values = {
                int(dev_id): dict(vals) for dev_id, vals in cue.device_values.items()
            }
            for dev_id, vals in new_device_values.items():
                merged_device_values.setdefault(int(dev_id), {}).update(vals)

            updated_refs = executor._capture_live_palette_refs(  # noqa: SLF001
                lightshow,
                new_channels,
                merged_device_values,
                base_refs=cue.palette_refs,
            )
            if options.make_absolute:
                for d in target.diffs:
                    ch_refs = updated_refs.get(d.channel)
                    if not ch_refs:
                        continue
                    ch_refs.pop(d.param, None)
                    fam = get_parameter_family(d.param)
                    ch_refs.pop(fam, None)
                    if not ch_refs:
                        updated_refs.pop(d.channel, None)

            if options.cue_only:
                _protect_next_cue_for_cue_only(
                    app, target_seq, cue, new_channels, new_device_values
                )

            updated_effect_refs = executor._capture_live_effect_refs(  # noqa: SLF001
                lightshow, base_refs=cue.effect_refs
            )
            app.action_registry.execute(
                "cue.update",
                cue.number,
                cue.sequence,
                new_channels,
                device_values=new_device_values,
                palette_refs=updated_refs,
                effect_refs=updated_effect_refs,
            )
            executor._release_manual_overrides(cue.channels)  # noqa: SLF001
            live_state = getattr(app, "live_state", None)
            if live_state is not None:
                cleared_chs = (
                    set(cue.channels)
                    | set(cue.device_values)
                    | set(new_device_values)
                    | set(cue.effect_refs)
                )
                for ch in cleared_chs:
                    live_state.clear_channel(ch)
                dev_mixer = getattr(app, "device_mixer", None)
                if dev_mixer is not None and cleared_chs:
                    dev_mixer.clear_layer("user", channels=cleared_chs)

            updated_labels.append(f"Cue {seq_id}/{_fmt_num(cue_num)}")
            total_diffs += len(target.diffs)

    if not updated_labels:
        return False, "Nothing updated"
    return True, f"Updated {', '.join(updated_labels)} ({total_diffs} changes)"
