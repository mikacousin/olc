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

import typing
from gettext import gettext as _

from gi.repository import Gtk, Pango

from olc.core.playback_arbitrator import PlaybackPriority
from olc.show.fader import (
    FaderEffect,
    FaderEffectMaster,
    FaderMain,
    FaderPreset,
    FaderSequence,
    FaderType,
    speed_bpm_to_fader_level,
)
from olc.show.palette import PaletteCategory

if typing.TYPE_CHECKING:
    from gi.repository import Gio

    from olc.gtk3.tabs_manager import Tabs
    from olc.gtk3.window import Window
    from olc.show.lightshow import LightShow


_EFFECT_MODE_LABELS: dict[str, str] = {
    "size": "Mode: Size",
    "rate": "Mode: Rate",
    "both": "Mode: Size+Rate",
}


# pylint: disable=too-many-instance-attributes
class FaderEdit(Gtk.Box):
    """Fader edition widget"""

    page: int
    index: int
    label: Gtk.Label
    fix_button: Gtk.ToggleButton
    fixed_origin_label: Gtk.Label
    type_button: Gtk.MenuButton
    contents_button: Gtk.MenuButton
    effect_controls_box: Gtk.Box | None
    effect_mode_button: Gtk.MenuButton | None
    effect_channels_button: Gtk.MenuButton | None
    effect_scales_button: Gtk.MenuButton | None

    # pylint: disable=too-many-arguments, too-many-positional-arguments
    def __init__(
        self,
        page: int,
        index: int,
        lightshow: LightShow,
        tabs: Tabs,
        window: Window,
        settings: Gio.Settings,
    ) -> None:
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.get_style_context().add_class("olc-fader-box")
        self.page = page
        self.index = index
        self.lightshow = lightshow
        self.tabs = tabs
        self.window = window
        self.settings = settings
        self.effect_controls_box = None
        self.effect_mode_button = None
        self.effect_channels_button = None
        self.effect_scales_button = None
        self._updating_fix = False
        self._updating_options = False
        self.option_checks: dict[str, Gtk.CheckButton] = {}

        fader = self.lightshow.fader_bank.faders[page][index]

        self.label = Gtk.Label()
        header_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        header_box.pack_start(self.label, True, True, 0)
        self.fix_button = Gtk.ToggleButton(label=_("Fix"))
        self.fix_button.set_tooltip_text(_("Fix this fader across all pages"))
        self.fix_button.connect("toggled", self._on_fix_toggled)
        header_box.pack_start(self.fix_button, False, False, 0)

        self.fixed_origin_label = Gtk.Label()
        self.fixed_origin_label.set_no_show_all(True)

        fader_type: list[tuple[FaderType, str]] = [
            (FaderType.NONE, ""),
            (FaderType.PRESET, "Preset"),
            (FaderType.SEQUENCE, "Sequence"),
            (FaderType.EFFECT, "Effect"),
            (FaderType.FX_MASTER, _("FX Master")),
            (FaderType.MAIN, "Main Fader"),
        ]
        self.type_button = Gtk.MenuButton()
        popover = Gtk.Popover()
        vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        vbox.set_border_width(5)
        for ftype, ftext in fader_type:
            button = Gtk.ModelButton()
            button.set_label(ftext)
            button.connect("clicked", self._on_type_changed, ftype)
            vbox.add(button)
        vbox.show_all()
        popover.add(vbox)
        popover.set_position(Gtk.PositionType.BOTTOM)
        self.type_button.set_popover(popover)

        if isinstance(fader, FaderPreset):
            self._fader_preset()
        elif isinstance(fader, FaderSequence):
            self._fader_sequence()
        elif isinstance(fader, FaderEffect):
            self._fader_effect()
        elif isinstance(fader, FaderEffectMaster):
            self._fader_fx_master()
        elif isinstance(fader, FaderMain):
            self._fader_main()
        else:
            self._fader_none()

        self.options_badges_label = Gtk.Label()
        self.options_badges_label.set_no_show_all(True)
        self.options_badges_label.set_visible(False)

        self.options_button = Gtk.MenuButton(label=_("Options"))
        opt_popover = Gtk.Popover()
        opt_vbox = Gtk.Box(spacing=2, orientation=Gtk.Orientation.VERTICAL)
        opt_vbox.set_border_width(6)
        for flag_key, flag_lbl in (
            ("exclude_record", _("Exclude from Record")),
            ("exempt_grand_master", _("GM / Blackout Exempt")),
            ("intensity_master", _("Intensity Master")),
            ("inhibitive", _("Inhibitive")),
            ("solo_mode", _("Solo / Swop Mode")),
            ("swop_protect", _("Swop Protect")),
            ("locked", _("Lock Fader")),
        ):
            chk = Gtk.CheckButton(label=flag_lbl)
            chk.connect("toggled", self._on_option_toggled, flag_key)
            self.option_checks[flag_key] = chk
            opt_vbox.add(chk)
        opt_vbox.show_all()
        if "intensity_master" in self.option_checks:
            self.option_checks["intensity_master"].set_no_show_all(True)

        self.seq_options_box = Gtk.Box(spacing=2, orientation=Gtk.Orientation.VERTICAL)
        self.seq_options_box.set_no_show_all(True)
        self.seq_options_box.set_visible(False)
        self.seq_options_box.pack_start(
            Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 3
        )
        prio_row = Gtk.Box(spacing=4, orientation=Gtk.Orientation.HORIZONTAL)
        prio_row.pack_start(Gtk.Label(label=_("Priority:")), False, False, 0)
        self.seq_priority_combo = Gtk.ComboBoxText()
        for prio_val, prio_lbl in (
            (PlaybackPriority.LOW, _("Low")),
            (PlaybackPriority.NORMAL, _("Normal")),
            (PlaybackPriority.HIGH, _("High")),
            (PlaybackPriority.SUPER, _("Super")),
        ):
            self.seq_priority_combo.append(str(int(prio_val)), prio_lbl)
        self.seq_priority_combo.connect("changed", self._on_seq_priority_changed)
        prio_row.pack_start(self.seq_priority_combo, True, True, 0)
        self.seq_options_box.pack_start(prio_row, False, False, 0)

        self.seq_option_checks: dict[str, Gtk.CheckButton] = {}
        for seq_key, seq_lbl in (
            ("auto_start", _("Auto Start")),
            ("auto_stop", _("Auto Stop (Release 0)")),
            ("wrap_around", _("Wrap Around")),
            ("release_on_end", _("Release on End")),
            ("off_on_overwritten", _("Off on Overwritten")),
        ):
            schk = Gtk.CheckButton(label=seq_lbl)
            schk.connect("toggled", self._on_seq_option_toggled, seq_key)
            self.seq_option_checks[seq_key] = schk
            self.seq_options_box.pack_start(schk, False, False, 0)
        self.seq_options_box.foreach(lambda w: w.show_all())
        opt_vbox.add(self.seq_options_box)

        opt_popover.add(opt_vbox)
        opt_popover.set_position(Gtk.PositionType.BOTTOM)
        self.options_button.set_popover(opt_popover)

        self.add(header_box)
        self.add(self.fixed_origin_label)
        self.add(self.options_badges_label)
        self.add(self.type_button)
        self.add(self.contents_button)
        if self.effect_controls_box is not None:
            self.add(self.effect_controls_box)
        self.add(self.options_button)
        self._update_fix_ui()
        self._update_options_ui()

    def _update_fix_ui(self) -> None:
        """Synchronize Fix toggle button and cross-page fixed indicator."""
        fader_bank = self.lightshow.fader_bank
        fader_type = fader_bank.get_fader_type(self.page, self.index)
        is_fixed_here = fader_bank.is_fader_fixed(self.page, self.index)
        src_page = fader_bank.get_fixed_source_page(self.index)

        self._updating_fix = True
        try:
            self.fix_button.set_active(is_fixed_here)
            self.fix_button.set_sensitive(fader_type != FaderType.NONE or is_fixed_here)
        finally:
            self._updating_fix = False

        if src_page is not None and src_page != self.page:
            msg = _("Fixed on Page {page}").format(page=src_page)
            self.fixed_origin_label.set_markup(
                f"<span foreground='#e59933' size='small'>{msg}</span>"
            )
            self.fixed_origin_label.set_visible(True)
        else:
            self.fixed_origin_label.set_visible(False)

    def _update_options_ui(self) -> None:
        """Synchronize Options popover, Lock state, and protection badges."""
        fader_bank = self.lightshow.fader_bank
        fader = fader_bank.faders[self.page][self.index]
        fader_type = fader_bank.get_fader_type(self.page, self.index)
        has_fader = fader_type != FaderType.NONE
        is_locked = bool(getattr(fader, "locked", False))

        self._updating_options = True
        try:
            self.options_button.set_sensitive(has_fader)
            for flag, chk in self.option_checks.items():
                if flag == "intensity_master":
                    chk.set_visible(isinstance(fader, FaderPreset))
                chk.set_active(bool(getattr(fader, flag, False)))
            if isinstance(fader, FaderSequence) and fader.contents is not None:
                seq = fader.contents
                self.seq_priority_combo.set_active_id(str(int(seq.priority)))
                for seq_key, schk in self.seq_option_checks.items():
                    schk.set_active(bool(getattr(seq, seq_key, False)))
                self.seq_options_box.set_visible(True)
            else:
                self.seq_options_box.set_visible(False)
        finally:
            self._updating_options = False

        self.type_button.set_sensitive(not is_locked)
        if self.contents_button is not None:
            self.contents_button.set_sensitive(not is_locked)

        badge_specs = (
            ("exempt_grand_master", "GM"),
            ("exclude_record", "NoRec"),
            ("intensity_master", "IntM"),
            ("inhibitive", "INHIB"),
            ("solo_mode", "SOLO"),
            ("swop_protect", "PROT"),
            ("locked", "LOCK"),
        )
        badges = [lbl for key, lbl in badge_specs if getattr(fader, key, False)]
        if badges:
            txt = " · ".join(badges)
            self.options_badges_label.set_markup(
                f"<span foreground='#88c0d0' size='small'>{txt}</span>"
            )
            self.options_badges_label.set_visible(True)
        else:
            self.options_badges_label.set_visible(False)

    def _on_option_toggled(self, widget: Gtk.CheckButton, flag: str) -> None:
        if self._updating_options:
            return
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.set_options",
                self.page,
                self.index,
                **{flag: widget.get_active()},
            )

    def _on_seq_priority_changed(self, combo: Gtk.ComboBoxText) -> None:
        if self._updating_options:
            return
        fader = self.lightshow.fader_bank.faders[self.page][self.index]
        if not isinstance(fader, FaderSequence) or fader.contents is None:
            return
        active_id = combo.get_active_id()
        if active_id is None:
            return
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "sequence.set_playback_options",
                fader.contents.index,
                priority=int(active_id),
            )

    def _on_seq_option_toggled(self, widget: Gtk.CheckButton, key: str) -> None:
        if self._updating_options:
            return
        fader = self.lightshow.fader_bank.faders[self.page][self.index]
        if not isinstance(fader, FaderSequence) or fader.contents is None:
            return
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "sequence.set_playback_options",
                fader.contents.index,
                **{key: widget.get_active()},
            )

    def _on_fix_toggled(self, widget: Gtk.ToggleButton) -> None:
        if self._updating_fix:
            return
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.set_fixed", self.page, self.index, widget.get_active()
            )

    def _fader_none(self) -> None:
        """Create edition of not defined fader"""
        self.label.set_markup(f"<span foreground='#666666'>Fader {self.index}</span>")
        self.get_style_context().add_class("empty")
        self.type_button.set_label("")
        self.contents_button = Gtk.MenuButton()
        self.contents_button.set_label("")

    def _fader_main(self) -> None:
        """Create edition of main fader"""
        self.label.set_markup(f"<span foreground='#e59933'>Fader {self.index}</span>")
        self.get_style_context().remove_class("empty")
        self.type_button.set_label(_("Main Fader"))
        self.contents_button = Gtk.MenuButton()
        self.contents_button.set_label("")

    def _fader_sequence(self) -> None:
        """Create edition of sequence fader"""
        fader = self.lightshow.fader_bank.faders[self.page][self.index]
        self.label.set_markup(f"<span foreground='#e59933'>Fader {self.index}</span>")
        self.get_style_context().remove_class("empty")
        self.type_button.set_label(_("Sequence"))
        self.contents_button = Gtk.MenuButton()
        vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        vbox.set_border_width(5)
        for seq in self.lightshow.sequences:
            button = Gtk.ModelButton()
            button.set_label(f"{seq.index:g} : {seq.text}")
            button.connect(
                "clicked", self._on_contents_changed, FaderType.SEQUENCE, seq.index
            )
            vbox.add(button)
            if seq is fader.contents:
                self._set_menubutton_label(
                    self.contents_button, f"{seq.index:g} : {seq.text}"
                )
        self._contents_popup(vbox)

    def _fader_effect(self) -> None:
        """Create edition of procedural Effect fader."""
        fader = self.lightshow.fader_bank.faders[self.page][self.index]
        self.label.set_markup(f"<span foreground='#e59933'>Fader {self.index}</span>")
        self.get_style_context().remove_class("empty")
        self.type_button.set_label(_("Effect"))
        self.contents_button = Gtk.MenuButton()
        vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        vbox.set_border_width(5)
        effects = (
            self.lightshow.effects.all() if hasattr(self.lightshow, "effects") else []
        )
        for eff in effects:
            button = Gtk.ModelButton()
            lbl = f"{eff.number:g} : {eff.label or f'Effect {eff.number:g}'}"
            button.set_label(lbl)
            button.connect(
                "clicked", self._on_contents_changed, FaderType.EFFECT, eff.number
            )
            vbox.add(button)
            if eff is fader.contents:
                self._set_menubutton_label(self.contents_button, lbl)
        self._contents_popup(vbox)

        # Control mode selector (Size / Rate / Size+Rate) & Target channels binding
        self.effect_controls_box = Gtk.Box(
            orientation=Gtk.Orientation.VERTICAL, spacing=4
        )

        current_mode = getattr(fader, "control_mode", "size")
        self.effect_mode_button = Gtk.MenuButton()
        self.effect_mode_button.set_label(
            _EFFECT_MODE_LABELS.get(current_mode, "Mode: Size")
        )
        mode_popover = Gtk.Popover()
        mode_vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        mode_vbox.set_border_width(5)
        for mode_key, mode_text in (
            ("size", "Size"),
            ("rate", "Rate"),
            ("both", "Size + Rate"),
        ):
            m_btn = Gtk.ModelButton()
            m_btn.set_label(mode_text)
            m_btn.connect("clicked", self._on_effect_mode_changed, mode_key)
            mode_vbox.add(m_btn)
        mode_vbox.show_all()
        mode_popover.add(mode_vbox)
        mode_popover.set_position(Gtk.PositionType.BOTTOM)
        self.effect_mode_button.set_popover(mode_popover)

        ch_label = (
            fader.format_target_channels()
            if isinstance(fader, FaderEffect)
            else "Auto (Sel)"
        )
        self.effect_channels_button = Gtk.MenuButton()
        self._set_menubutton_label(self.effect_channels_button, ch_label)
        ch_popover = Gtk.Popover()
        ch_vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        ch_vbox.set_border_width(5)

        btn_sel = Gtk.ModelButton()
        btn_sel.set_label(_("Set from Selection"))
        btn_sel.connect("clicked", self._on_effect_channels_from_selection)
        ch_vbox.add(btn_sel)

        btn_clear = Gtk.ModelButton()
        btn_clear.set_label(_("Clear (Auto / Selection)"))
        btn_clear.connect("clicked", self._on_effect_channels_clear)
        ch_vbox.add(btn_clear)

        ch_vbox.show_all()
        ch_popover.add(ch_vbox)
        ch_popover.set_position(Gtk.PositionType.BOTTOM)
        self.effect_channels_button.set_popover(ch_popover)

        bs = float(getattr(fader, "base_size_scale", 1.0))
        br = float(getattr(fader, "base_rate_scale", 1.0))
        self.effect_scales_button = Gtk.MenuButton()
        self.effect_scales_button.set_label(
            f"Scale: {round(bs * 100)}% / {round(br * 100)}%"
        )
        scales_popover = Gtk.Popover()
        scales_vbox = Gtk.Box(spacing=4, orientation=Gtk.Orientation.VERTICAL)
        scales_vbox.set_border_width(6)

        size_row = Gtk.Box(spacing=6, orientation=Gtk.Orientation.HORIZONTAL)
        size_row.pack_start(Gtk.Label(label=_("Size (%)")), False, False, 0)
        spin_size = Gtk.SpinButton(
            adjustment=Gtk.Adjustment(
                value=round(bs * 100),
                lower=0,
                upper=400,
                step_increment=5,
                page_increment=25,
                page_size=0,
            )
        )
        spin_size.set_digits(0)
        size_row.pack_end(spin_size, False, False, 0)
        scales_vbox.add(size_row)

        rate_row = Gtk.Box(spacing=6, orientation=Gtk.Orientation.HORIZONTAL)
        rate_row.pack_start(Gtk.Label(label=_("Rate (%)")), False, False, 0)
        spin_rate = Gtk.SpinButton(
            adjustment=Gtk.Adjustment(
                value=round(br * 100),
                lower=1,
                upper=400,
                step_increment=5,
                page_increment=25,
                page_size=0,
            )
        )
        spin_rate.set_digits(0)
        rate_row.pack_end(spin_rate, False, False, 0)
        scales_vbox.add(rate_row)

        btn_row = Gtk.Box(spacing=4, orientation=Gtk.Orientation.HORIZONTAL)
        btn_apply = Gtk.Button(label=_("Apply"))
        btn_apply.connect(
            "clicked",
            self._on_effect_scales_apply,
            spin_size,
            spin_rate,
            scales_popover,
        )
        btn_reset = Gtk.Button(label=_("Reset (100%)"))
        btn_reset.connect("clicked", self._on_effect_scales_reset, scales_popover)
        btn_row.pack_start(btn_apply, True, True, 0)
        btn_row.pack_start(btn_reset, True, True, 0)
        scales_vbox.add(btn_row)

        scales_vbox.show_all()
        scales_popover.add(scales_vbox)
        scales_popover.set_position(Gtk.PositionType.BOTTOM)
        self.effect_scales_button.set_popover(scales_popover)

        self.effect_controls_box.add(self.effect_mode_button)
        self.effect_controls_box.add(self.effect_channels_button)
        self.effect_controls_box.add(self.effect_scales_button)

    def _fader_fx_master(self) -> None:
        """Create edition and live control UI for an FX Master fader."""
        fader = self.lightshow.fader_bank.faders[self.page][self.index]
        assert isinstance(fader, FaderEffectMaster)
        self.label.set_markup(f"<span foreground='#e59933'>Fader {self.index}</span>")
        self.get_style_context().remove_class("empty")
        self.type_button.set_label(_("FX Master"))

        self.contents_button = Gtk.MenuButton()
        vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        vbox.set_border_width(5)
        master_choices: list[tuple[str, int, str]] = (
            [("speed", i, f"Speed {i}") for i in range(1, 9)]
            + [("rate", i, f"Rate {i}") for i in range(1, 5)]
            + [("size", i, f"Size {i}") for i in range(1, 5)]
        )
        for m_kind, m_id, m_lbl in master_choices:
            button = Gtk.ModelButton()
            button.set_label(m_lbl)
            button.connect(
                "clicked",
                self._on_contents_changed,
                FaderType.FX_MASTER,
                (m_kind, m_id),
            )
            vbox.add(button)
        cur_lbl = fader.text or f"{fader.master_kind.capitalize()} {fader.master_id}"
        self._set_menubutton_label(self.contents_button, cur_lbl)
        self._contents_popup(vbox)

        self.effect_controls_box = Gtk.Box(
            orientation=Gtk.Orientation.HORIZONTAL, spacing=4
        )
        app = self.lightshow.app
        engine = getattr(app, "effects_engine", None) if app is not None else None
        if fader.master_kind == "speed":
            btn_tap = Gtk.Button(label=_("Tap"))
            btn_half = Gtk.Button(label="/2")
            btn_dbl = Gtk.Button(label="×2")
            btn_freeze = Gtk.ToggleButton(label=_("Freeze"))
            if engine is not None:
                btn_freeze.set_active(engine.is_master_frozen("speed", fader.master_id))
            btn_tap.connect("clicked", self._on_fx_master_tap, fader)
            btn_half.connect("clicked", self._on_fx_master_scale, fader, 0.5)
            btn_dbl.connect("clicked", self._on_fx_master_scale, fader, 2.0)
            btn_freeze.connect("toggled", self._on_fx_master_freeze, fader)
            for b in (btn_tap, btn_half, btn_dbl, btn_freeze):
                self.effect_controls_box.pack_start(b, True, True, 0)
        elif fader.master_kind == "rate":
            btn_reset = Gtk.Button(label="1:1")
            btn_freeze = Gtk.ToggleButton(label=_("Freeze"))
            if engine is not None:
                btn_freeze.set_active(engine.is_master_frozen("rate", fader.master_id))
            btn_reset.connect("clicked", lambda _b: fader.set_level(0.5))
            btn_freeze.connect("toggled", self._on_fx_master_freeze, fader)
            self.effect_controls_box.pack_start(btn_reset, True, True, 0)
            self.effect_controls_box.pack_start(btn_freeze, True, True, 0)
        else:
            btn_full = Gtk.Button(label="100%")
            btn_zero = Gtk.Button(label="0%")
            btn_full.connect("clicked", lambda _b: fader.set_level(1.0))
            btn_zero.connect("clicked", lambda _b: fader.set_level(0.0))
            self.effect_controls_box.pack_start(btn_full, True, True, 0)
            self.effect_controls_box.pack_start(btn_zero, True, True, 0)

    def _on_fx_master_tap(self, _widget: Gtk.Button, fader: FaderEffectMaster) -> None:
        app = self.lightshow.app
        engine = getattr(app, "effects_engine", None) if app is not None else None
        if app is not None and engine is not None:
            bpm = engine.tap_speed_master(fader.master_id)
            if bpm is not None:
                fader.level = speed_bpm_to_fader_level(bpm)
                engine.tick()
                app.emit("fader.changed", self.page, self.index)

    def _on_fx_master_scale(
        self, _widget: Gtk.Button, fader: FaderEffectMaster, factor: float
    ) -> None:
        app = self.lightshow.app
        engine = getattr(app, "effects_engine", None) if app is not None else None
        if app is not None and engine is not None:
            bpm = engine.scale_speed_master(fader.master_id, factor)
            fader.level = speed_bpm_to_fader_level(bpm)
            engine.tick()
            app.emit("fader.changed", self.page, self.index)

    def _on_fx_master_freeze(
        self, widget: Gtk.ToggleButton, fader: FaderEffectMaster
    ) -> None:
        app = self.lightshow.app
        engine = getattr(app, "effects_engine", None) if app is not None else None
        if engine is not None:
            is_frozen = engine.is_master_frozen(fader.master_kind, fader.master_id)
            if widget.get_active() != is_frozen:
                engine.toggle_master_freeze(fader.master_kind, fader.master_id)
                engine.tick()

    def _fader_preset(self) -> None:
        """Create edition of preset fader."""
        fader = self.lightshow.fader_bank.faders[self.page][self.index]
        self.label.set_markup(f"<span foreground='#e59933'>Fader {self.index}</span>")
        self.get_style_context().remove_class("empty")
        self.type_button.set_label(_("Preset"))
        self.contents_button = Gtk.MenuButton()
        vbox = Gtk.Box(spacing=1, orientation=Gtk.Orientation.VERTICAL)
        vbox.set_border_width(5)
        presets = self.lightshow.palettes.list_by_category(PaletteCategory.PRESET)
        for preset in presets:
            button = Gtk.ModelButton()
            lbl = f"{preset.number:g} : {preset.text}"
            button.set_label(lbl)
            button.connect(
                "clicked",
                self._on_contents_changed,
                FaderType.PRESET,
                preset.number,
            )
            vbox.add(button)
            if preset is fader.contents:
                self._set_menubutton_label(self.contents_button, lbl)
        self._contents_popup(vbox)

    def _on_type_changed(self, _widget: Gtk.ModelButton, fader_type: FaderType) -> None:
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.assign", self.page, self.index, fader_type
            )

    def _on_contents_changed(
        self,
        widget: Gtk.ModelButton,
        fader_type: FaderType,
        contents: dict[int, int] | tuple[str, int] | int | float | None,
    ) -> None:
        """Fader contents has been changed

        Args:
            widget: Button clicked
            fader_type: Fader Type
            contents: New contents
        """
        if self.contents_button:
            self._set_menubutton_label(self.contents_button, widget.get_label() or "")
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.assign", self.page, self.index, fader_type, contents
            )

    def _on_effect_mode_changed(self, _widget: Gtk.ModelButton, mode: str) -> None:
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.configure_effect", self.page, self.index, control_mode=mode
            )

    def _on_effect_channels_from_selection(self, _widget: Gtk.ModelButton) -> None:
        app = self.lightshow.app
        if app is not None:
            selected = list(getattr(app, "selected_channels", []))
            if selected:
                app.action_registry.execute(
                    "fader.configure_effect",
                    self.page,
                    self.index,
                    effect_channels=selected,
                )

    def _on_effect_channels_clear(self, _widget: Gtk.ModelButton) -> None:
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.configure_effect", self.page, self.index, effect_channels=[]
            )

    def _on_effect_scales_apply(
        self,
        _widget: Gtk.Button,
        spin_size: Gtk.SpinButton,
        spin_rate: Gtk.SpinButton,
        popover: Gtk.Popover,
    ) -> None:
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.configure_effect",
                self.page,
                self.index,
                base_size_scale=spin_size.get_value() / 100.0,
                base_rate_scale=spin_rate.get_value() / 100.0,
            )
        popover.popdown()

    def _on_effect_scales_reset(
        self, _widget: Gtk.Button, popover: Gtk.Popover
    ) -> None:
        app = self.lightshow.app
        if app is not None:
            app.action_registry.execute(
                "fader.configure_effect",
                self.page,
                self.index,
                base_size_scale=1.0,
                base_rate_scale=1.0,
            )
        popover.popdown()

    def refresh(self) -> None:
        """Refresh this fader widget representation in place."""
        fader_type = self.lightshow.fader_bank.get_fader_type(self.page, self.index)

        self.remove(self.contents_button)
        if self.effect_controls_box is not None:
            self.remove(self.effect_controls_box)
            self.effect_controls_box = None
            self.effect_mode_button = None
            self.effect_channels_button = None
            self.effect_scales_button = None

        if fader_type == FaderType.NONE:
            self._fader_none()
        elif fader_type == FaderType.MAIN:
            self._fader_main()
        elif fader_type == FaderType.PRESET:
            self._fader_preset()
        elif fader_type == FaderType.SEQUENCE:
            self._fader_sequence()
        elif fader_type == FaderType.EFFECT:
            self._fader_effect()
        elif fader_type == FaderType.FX_MASTER:
            self._fader_fx_master()
        self.add(self.contents_button)
        if self.effect_controls_box is not None:
            self.add(self.effect_controls_box)
        self.reorder_child(self.options_button, -1)
        self._update_fix_ui()
        self._update_options_ui()
        self.show_all()

    @staticmethod
    def _set_menubutton_label(
        button: Gtk.MenuButton, text: str, max_chars: int = 18
    ) -> None:
        """Set MenuButton label with end ellipsization, max width, and tooltip."""
        button.set_label(text)
        button.set_tooltip_text(text or None)
        stack: list[Gtk.Widget] = [button]
        while stack:
            w = stack.pop()
            if isinstance(w, Gtk.Label):
                w.set_ellipsize(Pango.EllipsizeMode.END)
                w.set_max_width_chars(max_chars)
                break
            if isinstance(w, Gtk.Container):
                stack.extend(w.get_children())

    def _contents_popup(self, vbox: Gtk.Box) -> None:
        """Create contents popover

        Args:
            vbox: Popover box
        """
        scrollable = Gtk.ScrolledWindow()
        scrollable.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        scrollable.add(vbox)
        scrollable.show_all()
        popover = Gtk.Popover()
        popover.add(scrollable)
        popover.set_position(Gtk.PositionType.BOTTOM)
        height, _ = vbox.get_preferred_height()
        height = min(height, 600)
        scrollable.set_min_content_height(height)
        if self.contents_button:
            self.contents_button.set_popover(popover)


class FaderTab(Gtk.Box):
    """Fader edition"""

    def __init__(
        self,
        lightshow: LightShow,
        tabs: Tabs,
        window: Window,
        settings: Gio.Settings,
    ) -> None:
        super().__init__()
        self.lightshow = lightshow
        self.tabs = tabs
        self.window = window
        self.settings = settings
        self.fader_bank = self.lightshow.fader_bank
        self.fader_widgets: dict[tuple[int, int], FaderEdit] = {}
        max_pages = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        self.current_page: int = 1
        self._updating_page_selector = False

        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)

        nav_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        nav_box.set_halign(Gtk.Align.CENTER)
        nav_box.set_margin_top(6)
        nav_box.set_margin_bottom(6)

        self.btn_page_prev = Gtk.Button(label=_("Page -"))
        self.btn_page_prev.connect("clicked", self._on_page_prev_clicked)
        nav_box.pack_start(self.btn_page_prev, False, False, 0)

        lbl_page = Gtk.Label(label=_("Page"))
        nav_box.pack_start(lbl_page, False, False, 0)

        self.page_adjustment = Gtk.Adjustment(
            value=float(self.current_page),
            lower=1.0,
            upper=float(max_pages),
            step_increment=1.0,
            page_increment=5.0,
            page_size=0.0,
        )
        self.spin_page = Gtk.SpinButton(
            adjustment=self.page_adjustment, climb_rate=1.0, digits=0
        )
        self.spin_page.set_numeric(True)
        self.spin_page.connect("value-changed", self._on_spin_page_changed)
        nav_box.pack_start(self.spin_page, False, False, 0)

        self.label_total_pages = Gtk.Label(label=f"/ {max_pages}")
        nav_box.pack_start(self.label_total_pages, False, False, 0)

        self.btn_page_next = Gtk.Button(label=_("Page +"))
        self.btn_page_next.connect("clicked", self._on_page_next_clicked)
        nav_box.pack_start(self.btn_page_next, False, False, 0)

        self.page_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self._populate_active_page()

        vbox.pack_start(nav_box, False, False, 0)
        vbox.pack_start(self.page_box, True, True, 0)

        scrollable = Gtk.ScrolledWindow()
        scrollable.set_vexpand(True)
        scrollable.set_hexpand(True)
        scrollable.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        scrollable.add(vbox)
        self.add(scrollable)

    def _on_page_prev_clicked(self, _btn: Gtk.Button) -> None:
        max_p = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        target = self.current_page - 1 if self.current_page > 1 else max_p
        self.set_page(target)

    def _on_page_next_clicked(self, _btn: Gtk.Button) -> None:
        max_p = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        target = self.current_page + 1 if self.current_page < max_p else 1
        self.set_page(target)

    def _on_spin_page_changed(self, widget: Gtk.SpinButton) -> None:
        if self._updating_page_selector:
            return
        max_p = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        target = max(1, min(max_p, widget.get_value_as_int()))
        if target != self.current_page:
            self.set_page(target)

    def set_page(self, page: int) -> None:
        """Select a fader page and instantiate its widgets on demand."""
        max_p = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        target = max(1, min(max_p, int(page)))
        self.current_page = target
        self._sync_page_selector_ui()
        self._populate_active_page()

    def _sync_page_selector_ui(self) -> None:
        max_p = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        self._updating_page_selector = True
        try:
            self.page_adjustment.set_upper(float(max_p))
            if self.spin_page.get_value_as_int() != self.current_page:
                self.spin_page.set_value(float(self.current_page))
            self.label_total_pages.set_text(f"/ {max_p}")
        finally:
            self._updating_page_selector = False

    def refresh(self) -> None:
        """Refresh active page display or rebuild on page clamp/resize."""
        max_p = max(1, int(getattr(self.fader_bank, "max_fader_page", 10)))
        page_clamped = False
        if self.current_page > max_p:
            self.current_page = max_p
            page_clamped = True

        self._sync_page_selector_ui()
        expected_keys = {
            (self.current_page, index)
            for index in self.fader_bank.faders.get(self.current_page, {}).keys()
        }

        if page_clamped or set(self.fader_widgets.keys()) != expected_keys:
            self._populate_active_page()
        else:
            for widget in self.fader_widgets.values():
                widget.refresh()

    def on_close_icon(self, _widget: Gtk.Widget) -> None:
        """Close Tab on close clicked"""
        self.tabs.close("faders")

    def _populate_active_page(self) -> None:
        """Instantiate FaderEdit widgets for the currently selected page only."""
        for child in list(self.page_box.get_children()):
            self.page_box.remove(child)
        self.fader_widgets.clear()

        faders = self.fader_bank.faders.get(self.current_page, {})
        hbox1 = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        hbox1.set_homogeneous(True)
        hbox2 = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        hbox2.set_homogeneous(True)
        for index in faders.keys():
            fader_edit = FaderEdit(
                self.current_page,
                index,
                lightshow=self.lightshow,
                tabs=self.tabs,
                window=self.window,
                settings=self.settings,
            )
            self.fader_widgets[(self.current_page, index)] = fader_edit
            # Display faders on 2 lines
            if index <= self.fader_bank.max_fader_per_page / 2:
                hbox1.add(fader_edit)
            else:
                hbox2.add(fader_edit)
        self.page_box.add(hbox1)
        self.page_box.add(hbox2)
        self.page_box.show_all()
