# -*- coding: utf-8 -*-
"""Tests for Step-Based Effects, ASCII chaser conversion, and Eos Step-Based."""

from __future__ import annotations

from pathlib import Path

import numpy as np
import pytest

from olc.core.app import CoreApplication
from olc.core.effects_engine import evaluate_step_based_intensities
from olc.files.ascii.chaser_detect import detect_ascii_chasers
from olc.files.ascii.eos_effects import (
    EOS_TYPE_STEPBASED,
    convert_eos_effect,
    new_eos_effect,
)
from olc.files.import_file import FileType, ImportFile
from olc.show.effect import DistributeDirection, EffectDefinition, EffectStep
from olc.show.fader import FaderEffect, FaderType
from olc.show.lightshow import LightShow


def test_step_based_effect_serialization_and_evaluation() -> None:
    """EffectStep round-trip, FORWARD/BACKWARD/BOUNCE, fade ramps, and single_shot."""
    eff = EffectDefinition(
        number=50.0,
        label="Twinkle",
        steps=[
            EffectStep(
                channels={10: 0.4, 17: 0.4}, in_time=0.5, dwell_time=0.0, out_time=0.5
            ),
            EffectStep(
                channels={11: 0.8, 13: 0.8}, in_time=0.0, dwell_time=0.5, out_time=0.0
            ),
            EffectStep(channels={12: 1.0}, in_time=0.0, dwell_time=0.5, out_time=0.0),
        ],
        direction=DistributeDirection.FORWARD,
    )
    assert eff.is_step_based is True
    assert eff.step_channels == [10, 17, 11, 13, 12]
    assert eff.effective_cycle_time == pytest.approx(1.5)

    restored = EffectDefinition.from_dict(eff.to_dict())
    assert restored.is_step_based is True
    assert len(restored.steps) == 3
    assert restored.steps[0].channels == {10: 0.4, 17: 0.4}

    # Midpoint of step 1 ramp-in (t = 0.25s -> cycles = 0.25 / 1.5)
    lvls_mid_in = evaluate_step_based_intensities(restored, 0.25 / 1.5)
    assert lvls_mid_in[10] == pytest.approx(0.2, abs=0.02)
    assert lvls_mid_in[11] == pytest.approx(0.0, abs=0.01)

    # Midpoint of step 2 (t = 0.75s: step 1 mid out_time=0.5, step 2 full)
    lvls_step2 = evaluate_step_based_intensities(restored, 0.75 / 1.5)
    assert lvls_step2[11] == pytest.approx(0.8, abs=0.01)
    assert lvls_step2[10] == pytest.approx(0.2, abs=0.02)

    # BACKWARD starts on step 3 (ch 12)
    lvls_rev = evaluate_step_based_intensities(
        restored, 0.05, direction=DistributeDirection.BACKWARD
    )
    assert lvls_rev[12] == pytest.approx(1.0, abs=0.01)

    # Single-shot stops at background_level once cycles >= 1.0
    eff.single_shot = True
    lvls_done = evaluate_step_based_intensities(eff, 1.05)
    assert all(v == pytest.approx(0.0) for v in lvls_done.values())


def test_effects_engine_runs_step_based_effect_and_scales_size() -> None:
    """EffectsEngine modulates intensity for Step-Based Effect with size scaling."""
    app = CoreApplication(settings=None)
    eff = EffectDefinition(
        number=77.0,
        label="Step Engine Test",
        steps=[
            EffectStep(channels={1: 1.0}, dwell_time=0.5),
            EffectStep(channels={2: 0.6}, dwell_time=0.5),
        ],
    )
    app.lightshow.effects.add(eff)
    t0 = 100.0
    inst = app.effects_engine.start_effect(77.0, [], size_scale=0.5, now=t0)
    assert inst is not None
    assert inst.channels == [1, 2]

    base = np.zeros(16, dtype=np.float64)
    # At t0 + 0.1s -> step 1 active on ch 1 @ 1.0 * size 0.5 = 0.5
    mod1 = app.effects_engine.apply_intensity_modulation(base, now=t0 + 0.1)
    assert mod1[0] == pytest.approx(0.5, abs=0.02)
    assert mod1[1] == pytest.approx(0.0, abs=0.02)

    # At t0 + 0.6s -> step 2 active on ch 2 @ 0.6 * size 0.5 = 0.3
    mod2 = app.effects_engine.apply_intensity_modulation(base, now=t0 + 0.6)
    assert mod2[0] == pytest.approx(0.0, abs=0.02)
    assert mod2[1] == pytest.approx(0.3, abs=0.02)


def test_import_congo_chasers_parametric_and_step_based_with_fader_rewire(
    tmp_path: Path,
) -> None:
    """Congo $SEQUENCE mode=1 converts Cat A -> Parametric, B -> Step-Based + fader."""
    asc = tmp_path / "congo_chasers.asc"
    asc.write_text(
        "\n".join(
            [
                "IDENT 3:0",
                "MANUFACTURER AVAB",
                "CONSOLE CONGO",
                "$SEQUENCE 1 0 256 0 0 0 0 0",
                "CUE 1.0",
                "UP 2",
                "CHAN 1/HFF",
                "$SEQUENCE 2 1 256 0 0 0 93 0",
                "TEXT Jeux Mains",
                "$CUE 2 201.0",
                "DOWN 0.5 0",
                "UP 0.5 0",
                "CHAN 46/HFF",
                "$CUE 2 202.0",
                "DOWN 0.5 0",
                "UP 0.5 0",
                "CHAN 47/HFF",
                "$CUE 2 203.0",
                "DOWN 0.5 0",
                "UP 0.5 0",
                "CHAN 48/HFF",
                "$SEQUENCE 11 1 256 0 0 1 0 0",
                "$CUE 11 802.0",
                "DOWN 0.5 0",
                "UP 0.5 0",
                "CHAN 10/H66 17/H66",
                "$CUE 11 802.1",
                "DOWN 0.5 0",
                "UP 0.5 0",
                "CHAN 11/H66 13/H66 16/H66",
                "$MASTPAGEITEM 2 5 3 11 0 0 0 100 OFF OFF",
                "ENDDATA",
            ]
        ),
        encoding="ascii",
    )

    ls = LightShow()
    imp = ImportFile(ls, asc, FileType.ASCII)
    imp.parse_sync(auto_import=True)

    # Sequences 2 and 11 removed (converted to Effects 101 and 102)
    assert [s.index for s in ls.sequences] == []

    fx101 = ls.effects.get(101.0)
    assert fx101 is not None
    assert fx101.label == "Jeux Mains"
    assert fx101.is_step_based
    assert fx101.direction == DistributeDirection.FORWARD
    assert fx101.bpm == pytest.approx(93.0)
    assert fx101.step_channels == [46, 47, 48]
    assert fx101.effective_cycle_time == pytest.approx(3.0 * (60.0 / 93.0), abs=0.05)

    fx102 = ls.effects.get(102.0)
    assert fx102 is not None
    assert fx102.is_step_based
    assert fx102.direction == DistributeDirection.BACKWARD
    assert len(fx102.steps) == 2
    assert set(fx102.steps[0].channels.keys()) == {10, 17}
    assert set(fx102.steps[1].channels.keys()) == {11, 13, 16}

    # Fader Page 2, #5 rewired from Sequence 11 -> FaderEffect(102.0)
    assert ls.fader_bank.get_fader_type(2, 5) == FaderType.EFFECT
    fader = ls.fader_bank.faders[2][5]
    assert isinstance(fader, FaderEffect)
    assert fader.contents is not None
    assert fader.contents.number == pytest.approx(102.0)
    assert fader.effect_channels == [10, 17, 11, 13, 16]


def test_generic_heuristic_chaser_vs_long_exhibition_loop() -> None:
    """Heuristic detects tight LINK+FOLLOW loop but ignores long-duration show loops."""
    tight_data = {
        "sequences": {
            2: {
                "label": "Chenillard",
                "mode": "normal",
                "steps": {
                    1: {
                        "cue": 1.0,
                        "time_in": 0.0,
                        "time_out": 0.0,
                        "wait": 0.5,
                        "has_auto_follow": True,
                    },
                    2: {
                        "cue": 2.0,
                        "time_in": 0.0,
                        "time_out": 0.0,
                        "wait": 0.5,
                        "has_auto_follow": True,
                        "link_cue": 1.0,
                    },
                },
                "cues": {
                    1.0: {"channels": {1: 1.0}},
                    2.0: {"channels": {2: 1.0}},
                },
            },
            3: {
                "label": "Museum Loop",
                "mode": "normal",
                "steps": {
                    1: {
                        "cue": 1.0,
                        "time_in": 30.0,
                        "time_out": 30.0,
                        "wait": 120.0,
                        "has_auto_follow": True,
                    },
                    2: {
                        "cue": 2.0,
                        "time_in": 30.0,
                        "time_out": 30.0,
                        "wait": 120.0,
                        "has_auto_follow": True,
                        "link_cue": 1.0,
                    },
                },
                "cues": {
                    1.0: {"channels": {1: 1.0}},
                    2.0: {"channels": {2: 1.0}},
                },
            },
        }
    }
    chasers = detect_ascii_chasers(tight_data)
    assert [c.seq_id for c in chasers] == [2]
    assert chasers[0].reason == "loop_heuristic"
    assert chasers[0].category == "step_based"


def test_eos_stepbased_effect_emits_explicit_steps() -> None:
    """Eos EOS_TYPE_STEPBASED with step_chans converts into native EffectSteps."""
    raw = new_eos_effect(905.0)
    raw["label"] = "Eos Chase"
    raw["eos_type"] = EOS_TYPE_STEPBASED
    raw["steps"] = [
        [0.5, 0.1, 0.4, 0.2, 100.0, 0.0],
        [0.5, 0.1, 0.4, 0.2, 80.0, 0.0],
    ]
    raw["step_chans"] = {1: [1, 3], 2: [2, 4]}
    res = convert_eos_effect(raw, {})
    eff = EffectDefinition.from_dict(res)
    assert eff.is_step_based is True
    assert len(eff.steps) == 2
    assert eff.steps[0].channels == {1: 1.0, 3: 1.0}
    assert eff.steps[1].channels == {2: 0.8, 4: 0.8}
    assert eff.steps[0].in_time == pytest.approx(0.1)
    assert eff.steps[0].dwell_time == pytest.approx(0.4)
    assert eff.steps[0].out_time == pytest.approx(0.2)


def test_effect_update_and_apply_step_based_undo_redo() -> None:
    """effect.update persists steps/single_shot/background_level with Undo/Redo."""
    from unittest.mock import MagicMock

    from olc.core.app import CoreApplication

    app = CoreApplication(MagicMock())
    app.action_registry.execute(
        "effect.create",
        50.0,
        label="My Chase",
        steps=[
            EffectStep(channels={10: 1.0}, dwell_time=0.5),
            EffectStep(channels={11: 1.0}, dwell_time=0.5),
        ],
    )
    eff = app.lightshow.effects.get(50.0)
    assert eff is not None and eff.is_step_based
    assert len(eff.steps) == 2

    # Update steps, single_shot, background_level, bpm
    new_steps = [
        EffectStep(channels={10: 0.8}, in_time=0.1, dwell_time=0.4, label="A"),
        EffectStep(channels={11: 0.6, 12: 1.0}, dwell_time=0.5, label="B"),
        EffectStep(channels={13: 1.0}, dwell_time=0.3, label="C"),
    ]
    app.action_registry.execute(
        "effect.update",
        50.0,
        steps=new_steps,
        single_shot=True,
        background_level=0.2,
        bpm=120.0,
    )
    eff = app.lightshow.effects.get(50.0)
    assert eff is not None
    assert len(eff.steps) == 3
    assert eff.steps[1].channels == {11: 0.6, 12: 1.0}
    assert eff.steps[2].label == "C"
    assert eff.single_shot is True
    assert eff.background_level == pytest.approx(0.2)
    assert eff.bpm == pytest.approx(120.0)

    # Apply with channels=None auto-targets eff.step_channels
    applied = app.action_registry.execute("effect.apply", 50.0)
    assert applied == [10, 11, 12, 13]

    # FaderEffect with empty effect_channels auto-targets eff.step_channels
    fader = FaderEffect(0, app.lightshow.fader_bank, effect=eff)
    assert fader.get_target_channels() == [10, 11, 12, 13]

    # Undo restores original 2-step effect
    app.history.undo()  # undo effect.apply
    app.history.undo()  # undo effect.update
    eff = app.lightshow.effects.get(50.0)
    assert eff is not None
    assert len(eff.steps) == 2
    assert eff.single_shot is False
    assert eff.background_level == pytest.approx(0.0)
    assert eff.bpm is None

    # Redo re-applies 3-step update
    app.history.redo()
    eff = app.lightshow.effects.get(50.0)
    assert eff is not None
    assert len(eff.steps) == 3
    assert eff.single_shot is True
    assert eff.background_level == pytest.approx(0.2)
