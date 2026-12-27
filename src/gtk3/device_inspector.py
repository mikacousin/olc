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
"""Multi-device inspector with IFCB union, 2D Pad, and scientific ColorMatcher."""

# pylint: disable=too-many-lines

from __future__ import annotations

import threading
from gettext import gettext as _
from typing import TYPE_CHECKING, Any, Callable, Iterable, Optional

from gi.repository import Gdk, GLib, Gtk, Pango

from olc.devices.color import sRGB
from olc.devices.color_pick import (
    ColorApplyResult,
    ColorSolver,
    GelSwatch,
    apply_color_cie_to_devices,
    apply_color_to_devices,
    fan_colors_to_devices,
    find_gel,
    hs_to_rgb,
    rgb_to_hs,
    shift_color_hs,
)
from olc.devices.device import (
    COLOR_CHANNEL_TYPES,
    Channel,
    ChannelType,
    LightingDevice,
)
from olc.devices.gobo import (
    BUILTIN_GOBO_IDS,
    BUILTIN_GOBO_LABELS,
    resolve_builtin_gobo,
)
from olc.gtk3.widgets.color_picker import ConsoleColorPicker
from olc.gtk3.widgets.gobo_tile import GoboTileWidget
from olc.gtk3.widgets.pan_tilt_pad import PanTiltPadWidget
from olc.gtk3.widgets.rotary_encoder import RotaryEncoderWidget

if TYPE_CHECKING:
    from olc.gtk3.application import Application

BEAM_CHANNEL_TYPES: frozenset[ChannelType] = frozenset(
    {
        ChannelType.ZOOM,
        ChannelType.FOCUS,
        ChannelType.IRIS,
        ChannelType.STROBE,
        ChannelType.FROST,
    }
)

GOBO_CHANNEL_TYPES: frozenset[ChannelType] = frozenset(
    {
        ChannelType.GOBO_WHEEL,
        ChannelType.PRISM,
        ChannelType.MACRO,
        ChannelType.COLOR_WHEEL,
    }
)

_GOBO_BTN_CSS: Gtk.CssProvider | None = None


def _get_gobo_btn_css() -> Gtk.CssProvider:
    """Return shared CSS provider making gobo tile buttons compact."""
    global _GOBO_BTN_CSS  # pylint: disable=global-statement
    if _GOBO_BTN_CSS is None:
        provider = Gtk.CssProvider()
        provider.load_from_data(
            b"""
            button.gobo-tile-btn { padding: 2px 4px; min-width: 0; min-height: 0; }
            stackswitcher.inspector-switcher button { padding: 2px 6px; min-width: 0; }
            """
        )
        screen = Gdk.Screen.get_default()
        if screen is not None:
            Gtk.StyleContext.add_provider_for_screen(
                screen, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
            )
        _GOBO_BTN_CSS = provider
    return _GOBO_BTN_CSS


# pylint: disable=too-many-instance-attributes, too-many-public-methods
class DeviceInspectorWidget(Gtk.Box):
    """Multi-device parameter inspector with IFCB union and NNLS ColorMatcher."""

    def __init__(self, app: Optional[Application] = None) -> None:
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.app = app
        self.selected_devices: list[LightingDevice] = []
        self.lead_index: int = 0
        self.edit_mode: str = "relative"  # "relative" or "absolute"
        self.fine_position_mode: bool = False
        self.last_delta_e: float = 0.0
        self.last_worst_delta_e: float = 0.0
        self.last_color_warning: str = ""
        self._color_solver = ColorSolver()
        self._updating_ui: bool = False
        self._syncing_devices: bool = False
        self._gobo_grid_signature: tuple[Any, ...] | None = None
        self._active_gobo_wheel_index: int = 0
        self._gobo_wheel_buttons: list[Gtk.ToggleButton] = []

        self._build_header()
        self._build_ifcb_sections()

        if self.app is not None and hasattr(self.app, "core"):
            self.app.core.subscribe(
                "channels.selected_changed", self._on_core_selection_changed
            )
            self.app.core.subscribe(
                "channel.level_changed", self._on_core_channel_level_changed
            )
            self.app.core.subscribe(
                "device.parameters_changed",
                self._on_core_device_parameters_changed,
            )
            self.app.core.subscribe(
                "device.color_changed", self._on_core_device_color_changed
            )
            self.set_selected_channels(self.app.core.selected_channels)
        else:
            self.refresh_ui()

        self.show_all()

    # -------------------------------------------------------------------------
    # UI Construction
    # -------------------------------------------------------------------------

    def _build_header(self) -> None:
        """Build context banner, Lead Fixture selector, and permanent Intensity bar."""
        header_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        header_box.set_margin_start(6)
        header_box.set_margin_end(6)
        header_box.set_margin_top(4)

        top_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.selection_summary_label = Gtk.Label(
            label=_("No device selected"), xalign=0
        )
        self.selection_summary_label.set_ellipsize(Pango.EllipsizeMode.END)
        top_row.pack_start(self.selection_summary_label, True, True, 0)

        self.home_btn = Gtk.Button(label=_("Home"))
        self.home_btn.set_tooltip_text(
            _("Reset selected fixtures to default parameters (intensity unchanged)")
        )
        self.home_btn.connect("clicked", lambda _b: self.home_selected_devices())
        top_row.pack_end(self.home_btn, False, False, 0)

        self.locate_btn = Gtk.Button(label=_("Locate"))
        self.locate_btn.set_tooltip_text(
            _("Locate selected fixtures with default parameters and full intensity")
        )
        self.locate_btn.connect("clicked", lambda _b: self.locate_selected_devices())
        top_row.pack_end(self.locate_btn, False, False, 0)

        self.mode_toggle_btn = Gtk.ToggleButton(label=_("Rel"))
        self.mode_toggle_btn.set_tooltip_text(
            _("Toggle Relative (Delta) vs Absolute edit mode")
        )
        self.mode_toggle_btn.set_active(False)
        self.mode_toggle_btn.connect("toggled", self._on_mode_btn_toggled)
        top_row.pack_end(self.mode_toggle_btn, False, False, 0)
        header_box.pack_start(top_row, False, False, 0)

        lead_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        lead_row.pack_start(Gtk.Label(label=_("Lead:"), xalign=0), False, False, 0)

        self.prev_lead_btn = Gtk.Button(label="<")
        self.prev_lead_btn.connect("clicked", lambda _b: self.prev_lead())
        lead_row.pack_start(self.prev_lead_btn, False, False, 0)

        self.lead_label = Gtk.Label(label=_("None"), xalign=0)
        self.lead_label.set_ellipsize(Pango.EllipsizeMode.END)
        lead_row.pack_start(self.lead_label, True, True, 0)

        self.next_lead_btn = Gtk.Button(label=">")
        self.next_lead_btn.connect("clicked", lambda _b: self.next_lead())
        lead_row.pack_start(self.next_lead_btn, False, False, 0)

        self.align_btn = Gtk.Button(label=_("Align"))
        self.align_btn.set_tooltip_text(_("Align selected fixtures to Lead Fixture"))
        self.align_btn.connect("clicked", lambda _b: self.align_to_lead())
        lead_row.pack_end(self.align_btn, False, False, 0)
        header_box.pack_start(lead_row, False, False, 0)

        # Permanent Intensity Bar (always visible regardless of active IFCB page)
        int_top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.intensity_header_label = Gtk.Label(
            label=_("INTENSITY [{c}/{t}]").format(c=0, t=0), xalign=0
        )
        self.intensity_value_label = Gtk.Label(
            label=_("Dimmer: {val}").format(val="--"), xalign=0
        )
        self.intensity_value_label.set_ellipsize(Pango.EllipsizeMode.END)
        self.intensity_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.0, 100.0, 1.0
        )
        self.intensity_scale.set_digits(1)
        self.intensity_scale.set_value_pos(Gtk.PositionType.RIGHT)
        self.intensity_scale.connect("value-changed", self._on_intensity_scale_changed)

        btn_zero = Gtk.Button(label="0%")
        btn_zero.connect(
            "clicked", lambda _b: self.apply_intensity_percent(0.0, force_absolute=True)
        )
        btn_half = Gtk.Button(label="50%")
        btn_half.connect(
            "clicked",
            lambda _b: self.apply_intensity_percent(50.0, force_absolute=True),
        )
        btn_full = Gtk.Button(label=_("Full"))
        btn_full.connect(
            "clicked",
            lambda _b: self.apply_intensity_percent(100.0, force_absolute=True),
        )

        int_top.pack_start(self.intensity_header_label, False, False, 0)
        int_top.pack_start(self.intensity_value_label, True, True, 0)
        int_top.pack_end(btn_full, False, False, 0)
        int_top.pack_end(btn_half, False, False, 0)
        int_top.pack_end(btn_zero, False, False, 0)
        header_box.pack_start(int_top, False, False, 0)
        header_box.pack_start(self.intensity_scale, False, False, 0)

        header_box.pack_start(
            Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 2
        )
        self.pack_start(header_box, False, False, 0)

    def _build_ifcb_sections(self) -> None:  # pylint: disable=too-many-statements,too-many-locals
        """Build paginated IFCB (Position, Color, Beam & Gobos) stack pages."""
        self.stack = Gtk.Stack()
        self.stack.set_transition_type(Gtk.StackTransitionType.SLIDE_LEFT_RIGHT)
        self.stack.set_hhomogeneous(False)
        self.stack.set_vhomogeneous(False)

        self.stack_switcher = Gtk.StackSwitcher()
        self.stack_switcher.set_stack(self.stack)
        self.stack_switcher.set_halign(Gtk.Align.CENTER)
        sw_ctx = self.stack_switcher.get_style_context()
        sw_ctx.add_class("inspector-switcher")
        sw_ctx.add_provider(
            _get_gobo_btn_css(), Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )
        self.pack_start(self.stack_switcher, False, False, 2)

        # Page 1: POSITION (PAN / TILT)
        self.position_page = Gtk.ScrolledWindow()
        self.position_page.set_policy(
            Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC
        )
        self.position_page.set_propagate_natural_width(False)
        self.position_page.set_propagate_natural_height(False)

        pos_content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        pos_content.set_valign(Gtk.Align.START)
        pos_content.set_margin_start(6)
        pos_content.set_margin_end(6)
        pos_content.set_margin_top(4)
        pos_content.set_margin_bottom(4)

        pos_top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        pos_top.set_valign(Gtk.Align.START)

        self.pan_tilt_pad = PanTiltPadWidget(self)
        pos_top.pack_start(self.pan_tilt_pad, False, False, 0)

        # Rotary encoders column (Pan & Tilt wheels + Coarse/Fine 16-bit toggle)
        encoders_col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        encoders_col.set_valign(Gtk.Align.START)
        encoders_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self.pan_encoder = RotaryEncoderWidget(
            "PAN",
            lambda turns, shift: self._on_position_encoder("pan", turns, shift),
        )
        self.tilt_encoder = RotaryEncoderWidget(
            "TILT",
            lambda turns, shift: self._on_position_encoder("tilt", turns, shift),
        )
        encoders_row.pack_start(self.pan_encoder, False, False, 0)
        encoders_row.pack_start(self.tilt_encoder, False, False, 0)
        encoders_col.pack_start(encoders_row, False, False, 0)

        self.fine_position_btn = Gtk.ToggleButton(label=_("Fine 16-bit (0.05°)"))
        self.fine_position_btn.set_tooltip_text(
            _("Toggle fine encoder resolution (or hold Shift while turning)")
        )
        self.fine_position_btn.connect(
            "toggled",
            lambda btn: setattr(self, "fine_position_mode", btn.get_active()),
        )
        encoders_col.pack_start(self.fine_position_btn, False, False, 0)
        pos_top.pack_start(encoders_col, False, False, 0)
        pos_content.pack_start(pos_top, False, False, 0)

        pos_right = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        pos_right.set_valign(Gtk.Align.START)
        self.position_value_label = Gtk.Label(
            label=_("Pan: {pan} | Tilt: {tilt}").format(pan="0.0°", tilt="0.0°"),
            xalign=0,
        )
        pos_right.pack_start(self.position_value_label, False, False, 0)

        pos_btn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        center_btn = Gtk.Button(label=_("Center (0°, 0°)"))
        center_btn.connect("clicked", lambda _b: self.center_position())
        inv_pan_btn = Gtk.Button(label=_("Invert Pan"))
        inv_pan_btn.connect("clicked", lambda _b: self.invert_pan())
        inv_tilt_btn = Gtk.Button(label=_("Invert Tilt"))
        inv_tilt_btn.connect("clicked", lambda _b: self.invert_tilt())
        pos_btn_row.pack_start(center_btn, False, False, 0)
        pos_btn_row.pack_start(inv_pan_btn, False, False, 0)
        pos_btn_row.pack_start(inv_tilt_btn, False, False, 0)
        pos_right.pack_start(pos_btn_row, False, False, 0)

        pos_fan_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        fan_pan_45_btn = Gtk.Button(label=_("Fan Pan ±45°"))
        fan_pan_45_btn.connect("clicked", lambda _b: self.fan_pan(-45.0, 45.0))
        fan_pan_90_btn = Gtk.Button(label=_("Fan Pan ±90°"))
        fan_pan_90_btn.connect("clicked", lambda _b: self.fan_pan(-90.0, 90.0))
        pos_fan_row.pack_start(fan_pan_45_btn, False, False, 0)
        pos_fan_row.pack_start(fan_pan_90_btn, False, False, 0)
        pos_right.pack_start(pos_fan_row, False, False, 0)

        pos_content.pack_start(pos_right, False, False, 0)
        self.position_page.add(pos_content)
        self.stack.add_titled(
            self.position_page,
            "position",
            _("POSITION [{c}/{t}]").format(c=0, t=0),
        )

        # Page 2: COLOR
        self.color_page = Gtk.ScrolledWindow()
        self.color_page.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        self.color_page.set_propagate_natural_width(False)
        self.color_page.set_propagate_natural_height(False)

        color_content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        color_content.set_margin_start(6)
        color_content.set_margin_end(6)
        color_content.set_margin_top(4)
        color_content.set_margin_bottom(4)

        col_top_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.color_value_label = Gtk.Label(
            label=_("Color: {val}").format(val="--"), xalign=0
        )
        fan_short_btn = Gtk.Button(label=_("Fan Hue Short"))
        fan_short_btn.connect("clicked", lambda _b: self.fan_color(mode="hs_short"))
        fan_rainbow_btn = Gtk.Button(label=_("Fan Rainbow"))
        fan_rainbow_btn.connect("clicked", lambda _b: self.fan_color(mode="hs_long"))
        col_top_row.pack_start(self.color_value_label, True, True, 0)
        col_top_row.pack_end(fan_rainbow_btn, False, False, 0)
        col_top_row.pack_end(fan_short_btn, False, False, 0)
        color_content.pack_start(col_top_row, False, False, 0)

        self.color_picker = ConsoleColorPicker(
            self._on_wheel_color_picked,
            on_cie_color=self._on_cie_color_picked,
            on_emitter_changed=self._on_emitter_fader_changed,
            on_strategy_changed=self.set_color_solver_strategy,
            on_wheel_slot_clicked=self._on_wheel_slot_clicked,
        )
        color_content.pack_start(self.color_picker, True, True, 0)
        self.color_page.add(color_content)
        self.stack.add_titled(
            self.color_page, "color", _("COLOR [{c}/{t}]").format(c=0, t=0)
        )

        # Page 3: BEAM & GOBOS
        self.beam_page = Gtk.ScrolledWindow()
        self.beam_page.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.beam_page.set_propagate_natural_height(False)

        beam_content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        beam_content.set_margin_start(6)
        beam_content.set_margin_end(6)
        beam_content.set_margin_top(4)
        beam_content.set_margin_bottom(4)

        beam_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.beam_header_label = Gtk.Label(
            label=_("BEAM & OPTICS [{c}/{t}]").format(c=0, t=0), xalign=0
        )
        beam_box.pack_start(self.beam_header_label, False, False, 0)

        self.zoom_value_label = Gtk.Label(
            label=_("Zoom: {val}").format(val="--"), xalign=0
        )
        self.zoom_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 5.0, 60.0, 0.5
        )
        self.zoom_scale.connect("value-changed", self._on_zoom_scale_changed)
        beam_box.pack_start(self.zoom_value_label, False, False, 0)
        beam_box.pack_start(self.zoom_scale, False, False, 0)

        self.focus_value_label = Gtk.Label(
            label=_("Focus: {val}").format(val="--"), xalign=0
        )
        self.focus_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.5, 50.0, 0.5
        )
        self.focus_scale.connect("value-changed", self._on_focus_scale_changed)
        beam_box.pack_start(self.focus_value_label, False, False, 0)
        beam_box.pack_start(self.focus_scale, False, False, 0)

        self.iris_value_label = Gtk.Label(
            label=_("Iris: {val}").format(val="--"), xalign=0
        )
        self.iris_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.0, 100.0, 1.0
        )
        self.iris_scale.connect("value-changed", self._on_iris_scale_changed)
        beam_box.pack_start(self.iris_value_label, False, False, 0)
        beam_box.pack_start(self.iris_scale, False, False, 0)

        self.strobe_value_label = Gtk.Label(
            label=_("Strobe: {val}").format(val="--"), xalign=0
        )
        self.strobe_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.0, 25.0, 0.5
        )
        self.strobe_scale.connect("value-changed", self._on_strobe_scale_changed)
        beam_box.pack_start(self.strobe_value_label, False, False, 0)
        beam_box.pack_start(self.strobe_scale, False, False, 0)

        self.frost_value_label = Gtk.Label(
            label=_("Frost: {val}").format(val="--"), xalign=0
        )
        self.frost_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.0, 100.0, 1.0
        )
        self.frost_scale.connect("value-changed", self._on_frost_scale_changed)
        beam_box.pack_start(self.frost_value_label, False, False, 0)
        beam_box.pack_start(self.frost_scale, False, False, 0)

        beam_content.pack_start(beam_box, False, False, 0)

        beam_content.pack_start(
            Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL), False, False, 2
        )

        gobo_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.gobos_header_label = Gtk.Label(
            label=_("GOBOS & EFFECTS [{c}/{t}]").format(c=0, t=0), xalign=0
        )
        self.gobo_wheel_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        self.gobo_wheel_box.set_no_show_all(True)
        self.gobo_wheel_box.set_visible(False)
        self.gobo_flowbox = Gtk.FlowBox()
        self.gobo_flowbox.set_selection_mode(Gtk.SelectionMode.NONE)
        self.gobo_flowbox.set_homogeneous(True)
        self.gobo_flowbox.set_halign(Gtk.Align.START)
        self.gobo_flowbox.set_valign(Gtk.Align.START)
        self.gobo_flowbox.set_min_children_per_line(3)
        self.gobo_flowbox.set_max_children_per_line(5)
        self.gobo_flowbox.set_column_spacing(4)
        self.gobo_flowbox.set_row_spacing(4)

        self.gobo_combo = Gtk.ComboBoxText()
        self.gobo_combo.set_no_show_all(True)
        self.gobo_combo.set_visible(False)
        for cell in self.gobo_combo.get_cells():
            if isinstance(cell, Gtk.CellRendererText):
                cell.set_property("ellipsize", Pango.EllipsizeMode.END)
        self.gobo_combo.connect("changed", self._on_gobo_combo_changed)
        self.gobo_value_label = Gtk.Label(
            label=_("Gobo: {val}").format(val="--"), xalign=0
        )
        self.gobo_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.0, 100.0, 1.0
        )
        self.gobo_scale.connect("value-changed", self._on_gobo_scale_changed)
        self.prism_value_label = Gtk.Label(
            label=_("Prism: {val}").format(val="--"), xalign=0
        )
        self.prism_scale = Gtk.Scale.new_with_range(
            Gtk.Orientation.HORIZONTAL, 0.0, 100.0, 1.0
        )
        self.prism_scale.connect("value-changed", self._on_prism_scale_changed)
        gobo_box.pack_start(self.gobos_header_label, False, False, 0)
        gobo_box.pack_start(self.gobo_wheel_box, False, False, 0)
        gobo_box.pack_start(self.gobo_flowbox, False, False, 0)
        gobo_box.pack_start(self.gobo_combo, False, False, 0)
        gobo_box.pack_start(self.gobo_value_label, False, False, 0)
        gobo_box.pack_start(self.gobo_scale, False, False, 0)
        gobo_box.pack_start(self.prism_value_label, False, False, 0)
        gobo_box.pack_start(self.prism_scale, False, False, 0)
        beam_content.pack_start(gobo_box, False, False, 0)
        self.beam_page.add(beam_content)

        self.stack.add_titled(
            self.beam_page,
            "beam",
            _("BEAM & GOBOS [{c}/{t}]").format(c=0, t=0),
        )

        self.pack_start(self.stack, True, True, 0)

    # -------------------------------------------------------------------------
    # Selection & Lead Fixture Management
    # -------------------------------------------------------------------------

    @staticmethod
    def _run_on_main_thread(func: Callable[..., Any], *args: object) -> None:
        """Run callback immediately on main thread or schedule via GLib.idle_add."""
        if threading.current_thread() is threading.main_thread():
            func(*args)
        else:

            def _idle_cb() -> bool:
                func(*args)
                return False

            GLib.idle_add(_idle_cb)

    def _on_core_selection_changed(self, channel_ids: list[int]) -> None:
        self._run_on_main_thread(self.set_selected_channels, list(channel_ids))

    def _on_core_channel_level_changed(self, channel_id: int, level: int) -> None:
        self._run_on_main_thread(self._apply_channel_level_update, channel_id, level)

    def _apply_channel_level_update(self, channel_id: int, level: float | int) -> None:
        if self._updating_ui or self._syncing_devices:
            return
        matched = [dev for dev in self.selected_devices if dev.fixture_id == channel_id]
        if not matched:
            return
        eff_lvl = max(0.0, float(level))
        if self.app is not None and hasattr(self.app, "core"):
            backend = getattr(self.app.core, "backend", None)
            dmx = getattr(backend, "dmx", None) if backend is not None else None
            if dmx is not None and 1 <= channel_id <= len(dmx.levels["user"]):
                comp_lvl, _ = dmx.get_composite_level(channel_id - 1)
                eff_lvl = float(comp_lvl)
        for dev in matched:
            dev.set_intensity(eff_lvl)
        self.refresh_ui()

    def _on_core_device_parameters_changed(self, channel_ids: list[int]) -> None:
        self._run_on_main_thread(
            self._apply_device_update, list(channel_ids) if channel_ids else []
        )

    def _on_core_device_color_changed(
        self, channel_ids: list[int], _color: object = None
    ) -> None:
        self._run_on_main_thread(
            self._apply_device_update, list(channel_ids) if channel_ids else []
        )

    def _apply_device_update(self, channel_ids: list[int]) -> None:
        if self._updating_ui or self._syncing_devices:
            return
        if not channel_ids or any(
            dev.fixture_id in channel_ids for dev in self.selected_devices
        ):
            self.refresh_ui()

    def _sync_devices_to_live_and_dmx(
        self,
        devices: list[LightingDevice],
        sync_intensity: bool = False,
        is_color: bool = False,
        changed_params: Iterable[str] | None = None,
    ) -> None:
        """Synchronize modified device parameters to Core DMX engine and LiveView."""
        if self.app is None or not hasattr(self.app, "core"):
            return
        core = self.app.core
        self._syncing_devices = True
        try:
            if sync_intensity:
                channels_dict = {
                    dev.fixture_id: float(dev.intensity)
                    for dev in devices
                    if self._has_intensity(dev) and dev.fixture_id >= 1
                }
                if channels_dict and getattr(core, "action_registry", None) is not None:
                    core.action_registry.execute(
                        "channel.set_multi_levels", channels_dict
                    )
            else:
                params = (
                    [p for p in changed_params if p]
                    if changed_params is not None
                    else (["color"] if is_color else [])
                )
                if params:
                    live_state = getattr(core, "live_state", None)
                    dev_mixer = getattr(core, "device_mixer", None)
                    from olc.core.device_mixer import (  # noqa: PLC0415
                        read_device_parameter,
                    )

                    for dev in devices:
                        if dev.fixture_id < 1:
                            continue
                        if live_state is not None and hasattr(
                            live_state, "mark_manual_params"
                        ):
                            live_state.mark_manual_params(
                                dev.fixture_id, params, break_refs=True
                            )
                        if dev_mixer is not None and hasattr(
                            dev_mixer, "set_layer_param"
                        ):
                            for p in params:
                                val = read_device_parameter(dev, p)
                                if val is not None:
                                    dev_mixer.set_layer_param(
                                        "user", dev.fixture_id, p, val
                                    )
                backend = getattr(core, "backend", None)
                dmx = getattr(backend, "dmx", None) if backend is not None else None
                if dmx is not None:
                    dmx.set_levels()
                dev_ids = [dev.fixture_id for dev in devices if dev.fixture_id >= 1]
                if dev_ids:
                    if is_color:
                        lead = self.lead_device or devices[0]
                        c = lead.color_srgb
                        core.emit("device.color_changed", dev_ids, (c.r, c.g, c.b))
                    else:
                        core.emit("device.parameters_changed", dev_ids)

            window = getattr(self.app, "window", None)
            live_view = (
                getattr(window, "live_view", None) if window is not None else None
            )
            if live_view is not None:
                for dev in devices:
                    live_view.update_channel_widget(
                        dev.fixture_id, round(dev.intensity * 255)
                    )
                if sync_intensity:
                    live_view.channels_view.flowbox.invalidate_filter()
        finally:
            self._syncing_devices = False

    def set_selected_channels(self, channel_ids: list[int]) -> None:
        """Resolve channel IDs through PatchManager.devices and update inspector."""
        if self.app is None:
            return
        patch = self.app.core.lightshow.patch
        backend = getattr(self.app.core, "backend", None)
        dmx = getattr(backend, "dmx", None) if backend is not None else None
        devices = []
        for ch_id in channel_ids:
            if ch_id in patch.devices:
                dev = patch.devices[ch_id]
                if dmx is not None and 1 <= ch_id <= len(dmx.levels["user"]):
                    lvl, _ = dmx.get_composite_level(ch_id - 1)
                    dev.set_intensity(lvl)
                devices.append(dev)
        self.set_selected_devices(devices)

    def set_selected_devices(self, devices: list[LightingDevice]) -> None:
        """Set active list of selected LightingDevice instances."""
        self.selected_devices = list(devices)
        if self.lead_index >= len(self.selected_devices):
            self.lead_index = 0
        self.refresh_ui()

    @property
    def lead_device(self) -> Optional[LightingDevice]:
        """Return currently active Lead Fixture, or None if selection is empty."""
        if not self.selected_devices:
            return None
        idx = max(0, min(self.lead_index, len(self.selected_devices) - 1))
        return self.selected_devices[idx]

    def next_lead(self) -> Optional[LightingDevice]:
        """Advance Lead Fixture to the next device in the selection."""
        if self.selected_devices:
            self.lead_index = (self.lead_index + 1) % len(self.selected_devices)
            self.refresh_ui()
        return self.lead_device

    def prev_lead(self) -> Optional[LightingDevice]:
        """Move Lead Fixture to the previous device in the selection."""
        if self.selected_devices:
            self.lead_index = (self.lead_index - 1) % len(self.selected_devices)
            self.refresh_ui()
        return self.lead_device

    def set_lead_device_id(self, device_id: int) -> bool:
        """Select a specific device_id as the Lead Fixture if in selection."""
        for idx, dev in enumerate(self.selected_devices):
            if dev.fixture_id == device_id:
                self.lead_index = idx
                self.refresh_ui()
                return True
        return False

    # -------------------------------------------------------------------------
    # Edit Mode (Relative vs Absolute)
    # -------------------------------------------------------------------------

    def set_edit_mode(self, mode: str) -> None:
        """Set parameter application mode ('relative' or 'absolute')."""
        if mode not in ("relative", "absolute"):
            raise ValueError(f"Invalid edit mode: {mode}")
        self.edit_mode = mode
        is_abs = mode == "absolute"
        if self.mode_toggle_btn.get_active() != is_abs:
            self.mode_toggle_btn.set_active(is_abs)
        self.mode_toggle_btn.set_label(_("Abs") if is_abs else _("Rel"))

    def toggle_edit_mode(self) -> str:
        """Toggle between 'relative' and 'absolute' edit modes."""
        new_mode = "absolute" if self.edit_mode == "relative" else "relative"
        self.set_edit_mode(new_mode)
        return new_mode

    def _on_mode_btn_toggled(self, button: Gtk.ToggleButton) -> None:
        target = "absolute" if button.get_active() else "relative"
        if self.edit_mode != target:
            self.set_edit_mode(target)

    # -------------------------------------------------------------------------
    # IFCB Scope Counts & Disparity Detection
    # -------------------------------------------------------------------------

    @staticmethod
    def _has_intensity(dev: LightingDevice) -> bool:
        return dev.has_physical_dimmer or dev.uses_virtual_dimmer

    @staticmethod
    def _has_position(dev: LightingDevice) -> bool:
        return any(
            ch.channel_type in (ChannelType.PAN, ChannelType.TILT)
            for ch in dev.channels
        )

    @staticmethod
    def _has_color(dev: LightingDevice) -> bool:
        return any(
            ch.channel_type in COLOR_CHANNEL_TYPES
            or ch.channel_type in (ChannelType.COLOR_WHEEL, ChannelType.COLOR_TEMP)
            for ch in dev.channels
        )

    @staticmethod
    def _has_beam(dev: LightingDevice) -> bool:
        return any(ch.channel_type in BEAM_CHANNEL_TYPES for ch in dev.channels)

    @staticmethod
    def _has_gobos(dev: LightingDevice) -> bool:
        return any(ch.channel_type in GOBO_CHANNEL_TYPES for ch in dev.channels)

    def get_section_counts(self) -> dict[str, tuple[int, int]]:
        """Return (compatible_count, total_selected) for each IFCB section."""
        total = len(self.selected_devices)
        return {
            "intensity": (
                sum(1 for d in self.selected_devices if self._has_intensity(d)),
                total,
            ),
            "position": (
                sum(1 for d in self.selected_devices if self._has_position(d)),
                total,
            ),
            "color": (
                sum(1 for d in self.selected_devices if self._has_color(d)),
                total,
            ),
            "beam": (
                sum(1 for d in self.selected_devices if self._has_beam(d)),
                total,
            ),
            "gobos": (
                sum(1 for d in self.selected_devices if self._has_gobos(d)),
                total,
            ),
        }

    def _get_device_param_value(  # pylint: disable=too-many-return-statements
        self, dev: LightingDevice, param_name: str
    ) -> float | tuple[int, int, int] | None:
        """Extract current parameter value from a single device if supported."""
        p = param_name.lower()
        if p == "intensity" and self._has_intensity(dev):
            return round(dev.intensity_percent, 1)
        if p == "pan" and dev.get_channel(ChannelType.PAN) is not None:
            return round(dev.pan_degrees, 1)
        if p == "tilt" and dev.get_channel(ChannelType.TILT) is not None:
            return round(dev.tilt_degrees, 1)
        if p == "color" and self._has_color(dev):
            return dev.color_rgb
        if p == "zoom" and dev.get_channel(ChannelType.ZOOM) is not None:
            z = dev.zoom_degrees
            return round(z, 1) if z is not None else None
        if p == "focus" and dev.get_channel(ChannelType.FOCUS) is not None:
            f = dev.focus_meters
            return round(f, 1) if f is not None else None
        if p == "iris" and dev.get_channel(ChannelType.IRIS) is not None:
            ir = dev.get_parameter_percent(ChannelType.IRIS)
            return round(ir, 1) if ir is not None else None
        if p == "strobe" and dev.get_channel(ChannelType.STROBE) is not None:
            s = dev.strobe_hz
            return round(s, 1) if s is not None else None
        if p == "frost" and dev.get_channel(ChannelType.FROST) is not None:
            fr = dev.get_parameter_percent(ChannelType.FROST)
            return round(fr, 1) if fr is not None else None
        if p == "gobo":
            gobo_ch = self._get_active_gobo_channel(dev)
            if gobo_ch is not None:
                return round(gobo_ch.value / 255.0 * 100.0, 1)
            return None
        if p == "prism" and dev.get_channel(ChannelType.PRISM) is not None:
            pr = dev.get_parameter_percent(ChannelType.PRISM)
            return round(pr, 1) if pr is not None else None
        return None

    def is_parameter_disparate(self, param_name: str) -> bool:
        """Return True if compatible devices in selection have different values."""
        values = [
            self._get_device_param_value(d, param_name) for d in self.selected_devices
        ]
        valid = [v for v in values if v is not None]
        if len(valid) <= 1:
            return False
        first = valid[0]
        return any(v != first for v in valid[1:])

    def format_parameter_display(self, param_name: str) -> str:
        """Format parameter value for Lead Fixture with '~ ... [Multi]' on disparity."""
        lead = self.lead_device
        if lead is None:
            return "--"
        val = self._get_device_param_value(lead, param_name)
        if val is None:
            # Find first compatible device if Lead does not have this parameter
            for dev in self.selected_devices:
                val = self._get_device_param_value(dev, param_name)
                if val is not None:
                    break
        if val is None:
            return "N/A"

        p = param_name.lower()
        if p in ("intensity", "iris", "frost", "prism"):
            base = f"{val}%"
        elif p == "gobo":
            gobo_ch = self._get_active_gobo_channel(lead)
            if (
                gobo_ch is not None
                and gobo_ch.value != gobo_ch.default_value
                and gobo_ch.active_range is not None
            ):
                base = f"{gobo_ch.active_range.label} ({val}%)"
            else:
                base = f"{val}%"
        elif p in ("pan", "tilt", "zoom"):
            base = f"{val}°"
        elif p == "focus":
            base = f"{val} m"
        elif p == "strobe":
            base = f"{val} Hz"
        elif p == "color" and isinstance(val, tuple):
            base = f"#{val[0]:02X}{val[1]:02X}{val[2]:02X}"
        else:
            base = str(val)

        if self.is_parameter_disparate(param_name):
            return f"~ {base} [Multi]"
        return base

    # -------------------------------------------------------------------------
    # Parameter Application (Relative Delta vs Absolute)
    # -------------------------------------------------------------------------

    def apply_intensity_percent(
        self, percent: float, force_absolute: bool = False
    ) -> None:
        """Apply intensity [0.0..100.0] to all intensity-capable selected devices."""
        eligible = [d for d in self.selected_devices if self._has_intensity(d)]
        if not eligible:
            return

        target_pct = max(0.0, min(100.0, float(percent)))
        if self.edit_mode == "relative" and not force_absolute:
            ref_dev = self.lead_device if self.lead_device in eligible else eligible[0]
            assert ref_dev is not None
            delta = target_pct - ref_dev.intensity_percent
            for dev in eligible:
                dev.set_intensity_percent(
                    max(0.0, min(100.0, dev.intensity_percent + delta))
                )
        else:
            for dev in eligible:
                dev.set_intensity_percent(target_pct)

        self._sync_devices_to_live_and_dmx(eligible, sync_intensity=True)
        self.refresh_ui()

    apply_intensity = apply_intensity_percent

    def set_pad_position(self, pan_deg: float, tilt_deg: float) -> None:
        """Apply 2D Pan/Tilt coordinates in physical degrees (Relative or Absolute)."""
        eligible = [d for d in self.selected_devices if self._has_position(d)]
        if not eligible:
            return

        if self.edit_mode == "relative":
            ref_dev = self.lead_device if self.lead_device in eligible else eligible[0]
            assert ref_dev is not None
            d_pan = pan_deg - ref_dev.pan_degrees
            d_tilt = tilt_deg - ref_dev.tilt_degrees
            for dev in eligible:
                if dev.get_channel(ChannelType.PAN) is not None:
                    dev.set_pan_degrees(dev.pan_degrees + d_pan)
                if dev.get_channel(ChannelType.TILT) is not None:
                    dev.set_tilt_degrees(dev.tilt_degrees + d_tilt)
        else:
            for dev in eligible:
                if dev.get_channel(ChannelType.PAN) is not None:
                    dev.set_pan_degrees(pan_deg)
                if dev.get_channel(ChannelType.TILT) is not None:
                    dev.set_tilt_degrees(tilt_deg)

        self._sync_devices_to_live_and_dmx(eligible, changed_params=("pan", "tilt"))
        self.refresh_ui()

    def step_position(self, d_pan_deg: float = 0.0, d_tilt_deg: float = 0.0) -> None:
        """Incrementally adjust Pan and/or Tilt by (d_pan_deg, d_tilt_deg) degrees."""
        eligible = [d for d in self.selected_devices if self._has_position(d)]
        if not eligible:
            return

        if self.edit_mode == "relative":
            for dev in eligible:
                if d_pan_deg != 0.0 and dev.get_channel(ChannelType.PAN) is not None:
                    dev.set_pan_degrees(dev.pan_degrees + d_pan_deg)
                if d_tilt_deg != 0.0 and dev.get_channel(ChannelType.TILT) is not None:
                    dev.set_tilt_degrees(dev.tilt_degrees + d_tilt_deg)
        else:
            ref_dev = self.lead_device if self.lead_device in eligible else eligible[0]
            assert ref_dev is not None
            new_pan = ref_dev.pan_degrees + d_pan_deg
            new_tilt = ref_dev.tilt_degrees + d_tilt_deg
            for dev in eligible:
                if d_pan_deg != 0.0 and dev.get_channel(ChannelType.PAN) is not None:
                    dev.set_pan_degrees(new_pan)
                if d_tilt_deg != 0.0 and dev.get_channel(ChannelType.TILT) is not None:
                    dev.set_tilt_degrees(new_tilt)

        moved_params = [
            p for p, delta in (("pan", d_pan_deg), ("tilt", d_tilt_deg)) if delta != 0.0
        ]
        self._sync_devices_to_live_and_dmx(
            eligible, changed_params=moved_params or ("pan", "tilt")
        )
        self.refresh_ui()

    def _on_position_encoder(self, axis: str, turns: float, is_shift: bool) -> None:
        if self._updating_ui:
            return
        deg_per_turn = 1.8 if (is_shift or self.fine_position_mode) else 36.0
        delta_deg = turns * deg_per_turn
        if axis == "pan":
            self.step_position(d_pan_deg=delta_deg, d_tilt_deg=0.0)
        elif axis == "tilt":
            self.step_position(d_pan_deg=0.0, d_tilt_deg=delta_deg)

    def get_target_points(self) -> list[dict[str, Any]]:
        """Return 2D Pad points for all position-capable devices in selection."""
        lead = self.lead_device
        points: list[dict[str, Any]] = []
        for dev in self.selected_devices:
            if self._has_position(dev):
                points.append(
                    {
                        "device_id": dev.fixture_id,
                        "pan": dev.pan_degrees,
                        "tilt": dev.tilt_degrees,
                        "is_lead": dev is lead,
                    }
                )
        # If Lead does not have position, mark the first position-capable device as lead
        if points and not any(p["is_lead"] for p in points):
            points[0]["is_lead"] = True
        return points

    def home_selected_devices(self, category: Optional[str] = None) -> None:
        """Trigger device.home on selected devices."""
        if not self.selected_devices:
            return
        core = getattr(self.app, "core", self.app) if self.app is not None else None
        registry = getattr(core, "action_registry", getattr(core, "actions", None))
        if registry is not None and hasattr(registry, "execute"):
            targets = [dev.fixture_id for dev in self.selected_devices]
            registry.execute("device.home", channels=targets, category=category)
            self._sync_devices_to_live_and_dmx(self.selected_devices)
            self.refresh_ui()
            return
        for dev in self.selected_devices:
            dev.home(category)
        self._sync_devices_to_live_and_dmx(self.selected_devices)
        self.refresh_ui()

    def locate_selected_devices(self) -> None:
        """Trigger device.locate on selected devices."""
        if not self.selected_devices:
            return
        core = getattr(self.app, "core", self.app) if self.app is not None else None
        registry = getattr(core, "action_registry", getattr(core, "actions", None))
        if registry is not None and hasattr(registry, "execute"):
            targets = [dev.fixture_id for dev in self.selected_devices]
            registry.execute("device.locate", channels=targets)
            self._sync_devices_to_live_and_dmx(
                self.selected_devices, sync_intensity=True
            )
            self.refresh_ui()
            return
        for dev in self.selected_devices:
            dev.locate()
        self._sync_devices_to_live_and_dmx(self.selected_devices, sync_intensity=True)
        self.refresh_ui()

    def center_position(self) -> None:
        """Center Pan and Tilt to (0.0°, 0.0°) on all position-capable devices."""
        for dev in self.selected_devices:
            if dev.get_channel(ChannelType.PAN) is not None:
                dev.set_pan_degrees(0.0)
            if dev.get_channel(ChannelType.TILT) is not None:
                dev.set_tilt_degrees(0.0)
        self._sync_devices_to_live_and_dmx(
            self.selected_devices, changed_params=("pan", "tilt")
        )
        self.refresh_ui()

    def invert_pan(self) -> None:
        """Invert Pan angle sign (-pan) on all position-capable devices."""
        for dev in self.selected_devices:
            if dev.get_channel(ChannelType.PAN) is not None:
                dev.set_pan_degrees(-dev.pan_degrees)
        self._sync_devices_to_live_and_dmx(
            self.selected_devices, changed_params=("pan",)
        )
        self.refresh_ui()

    def invert_tilt(self) -> None:
        """Invert Tilt angle sign (-tilt) on all position-capable devices."""
        for dev in self.selected_devices:
            if dev.get_channel(ChannelType.TILT) is not None:
                dev.set_tilt_degrees(-dev.tilt_degrees)
        self._sync_devices_to_live_and_dmx(
            self.selected_devices, changed_params=("tilt",)
        )
        self.refresh_ui()

    def fan_pan(self, min_deg: float, max_deg: float) -> None:
        """Distribute Pan angles evenly from min_deg to max_deg across moving heads."""
        eligible = [
            d
            for d in self.selected_devices
            if d.get_channel(ChannelType.PAN) is not None
        ]
        count = len(eligible)
        if count == 0:
            return
        if count == 1:
            eligible[0].set_pan_degrees((min_deg + max_deg) / 2.0)
        else:
            for idx, dev in enumerate(eligible):
                angle = min_deg + (idx / (count - 1)) * (max_deg - min_deg)
                dev.set_pan_degrees(angle)
        self._sync_devices_to_live_and_dmx(eligible)
        self.refresh_ui()

    def align_to_lead(self) -> None:
        """Align all compatible parameters of selected devices to Lead Fixture."""
        lead = self.lead_device
        if lead is None:
            return
        color_satellites: list[LightingDevice] = []
        for dev in self.selected_devices:
            if dev is lead:
                continue
            if self._has_intensity(lead) and self._has_intensity(dev):
                dev.set_intensity_percent(lead.intensity_percent)
            if (
                lead.get_channel(ChannelType.PAN) is not None
                and dev.get_channel(ChannelType.PAN) is not None
            ):
                dev.set_pan_degrees(lead.pan_degrees)
            if (
                lead.get_channel(ChannelType.TILT) is not None
                and dev.get_channel(ChannelType.TILT) is not None
            ):
                dev.set_tilt_degrees(lead.tilt_degrees)
            if self._has_color(lead) and self._has_color(dev):
                color_satellites.append(dev)
            if (
                lead.zoom_degrees is not None
                and dev.get_channel(ChannelType.ZOOM) is not None
            ):
                dev.set_zoom_degrees(lead.zoom_degrees)
        if color_satellites:
            c = lead.color_srgb
            apply_color_to_devices(color_satellites, c.r, c.g, c.b, self._color_solver)
        self._sync_devices_to_live_and_dmx(self.selected_devices, sync_intensity=True)
        self._sync_devices_to_live_and_dmx(self.selected_devices, sync_intensity=False)
        self.refresh_ui()

    def apply_color_srgb(  # pylint: disable=too-many-locals
        self, r: float, g: float, b: float
    ) -> dict[int, float]:
        """Apply sRGB color via NNLS ColorMatcher (Relative or Absolute).

        Returns:
            Mapping {device_id: delta_e} for each color-matched device.
        """
        color_devs = [d for d in self.selected_devices if self._has_color(d)]
        if not color_devs:
            return {}

        if self.edit_mode == "relative":
            ref_dev = (
                self.lead_device if self.lead_device in color_devs else color_devs[0]
            )
            assert ref_dev is not None
            ref_c = ref_dev.color_srgb
            ref_h, ref_s = rgb_to_hs(ref_c.r, ref_c.g, ref_c.b)
            new_h, new_s = rgb_to_hs(r, g, b, hue_hint=ref_h)
            d_hue = (new_h - ref_h) % 1.0
            if d_hue > 0.5:
                d_hue -= 1.0
            d_sat = new_s - ref_s

            outcome = ColorApplyResult()
            for dev in color_devs:
                if dev is ref_dev:
                    target = (r, g, b)
                else:
                    dc = dev.color_srgb
                    target = shift_color_hs(
                        (dc.r, dc.g, dc.b), d_hue, d_sat, hue_hint=ref_h
                    )
                sub = apply_color_to_devices([dev], *target, self._color_solver)
                outcome.delta_e.update(sub.delta_e)
                outcome.warnings.update(sub.warnings)
        else:
            outcome = apply_color_to_devices(color_devs, r, g, b, self._color_solver)

        self.last_delta_e = outcome.mean_delta_e
        self.last_worst_delta_e = outcome.worst_delta_e
        self.last_color_warning = outcome.warning
        self._sync_devices_to_live_and_dmx(color_devs, is_color=True)
        self.refresh_ui()
        return outcome.delta_e

    def apply_color_cie(
        self,
        x: float,
        y: float,
        Y: Optional[float] = None,  # pylint: disable=invalid-name
    ) -> dict[int, float]:
        """Apply CIE xyY chromaticity to all color-capable devices."""
        color_devs = [d for d in self.selected_devices if self._has_color(d)]
        if not color_devs:
            return {}

        outcome = apply_color_cie_to_devices(color_devs, x, y, self._color_solver, Y=Y)
        self.last_delta_e = outcome.mean_delta_e
        self.last_worst_delta_e = outcome.worst_delta_e
        self.last_color_warning = outcome.warning
        self._sync_devices_to_live_and_dmx(color_devs, is_color=True)
        self.refresh_ui()
        return outcome.delta_e

    def apply_color_hex(self, hex_str: str) -> dict[int, float]:
        """Apply HTML hex color (#RRGGBB) to all color-capable devices."""
        c = sRGB.from_hex(hex_str)
        return self.apply_color_srgb(c.r, c.g, c.b)

    def apply_gel(self, query: str) -> Optional[GelSwatch]:
        """Find a gel by code/number/name (e.g. 'L201', '181', 'Congo') and apply it."""
        gel = find_gel(query)
        if gel is None:
            return None
        self.apply_color_srgb(*gel.rgb)
        return gel

    def set_color_solver_strategy(self, strategy: str) -> None:
        """Set NNLS solver strategy ('spectral', 'punch', 'rgb_only') and re-solve."""
        self._color_solver.strategy = strategy
        color_devs = [d for d in self.selected_devices if self._has_color(d)]
        if not color_devs:
            return
        outcome = ColorApplyResult()
        for dev in color_devs:
            dc = dev.color_srgb
            sub = apply_color_to_devices([dev], dc.r, dc.g, dc.b, self._color_solver)
            outcome.delta_e.update(sub.delta_e)
            outcome.warnings.update(sub.warnings)
        self.last_delta_e = outcome.mean_delta_e
        self.last_worst_delta_e = outcome.worst_delta_e
        self.last_color_warning = outcome.warning
        self._sync_devices_to_live_and_dmx(color_devs, is_color=True)
        self.refresh_ui()

    def apply_emitter_level(self, channel_type: ChannelType, level: float) -> None:
        """Apply normalized [0.0..1.0] emitter level (Relative or Absolute)."""
        eligible = [
            d for d in self.selected_devices if d.get_channel(channel_type) is not None
        ]
        if not eligible:
            return
        target = max(0.0, min(1.0, float(level)))
        if self.edit_mode == "relative":
            ref_dev = self.lead_device if self.lead_device in eligible else eligible[0]
            assert ref_dev is not None
            delta = target - ref_dev.get_emitter_level(channel_type)
            for dev in eligible:
                dev.set_emitter_level(
                    channel_type, dev.get_emitter_level(channel_type) + delta
                )
        else:
            for dev in eligible:
                dev.set_emitter_level(channel_type, target)
        self._sync_devices_to_live_and_dmx(eligible, is_color=True)
        self.refresh_ui()

    def fan_color(
        self,
        start_rgb: Optional[tuple[float, float, float]] = None,
        end_rgb: Optional[tuple[float, float, float]] = None,
        mode: str = "hs_short",
    ) -> dict[int, float]:
        """Distribute a color gradient across color-capable selected devices."""
        color_devs = [d for d in self.selected_devices if self._has_color(d)]
        if not color_devs:
            return {}
        if start_rgb is None:
            sc = color_devs[0].color_srgb
            start_rgb = (sc.r, sc.g, sc.b)
        if end_rgb is None:
            ec = color_devs[-1].color_srgb
            end_rgb = (ec.r, ec.g, ec.b)
            h1, s1 = rgb_to_hs(*start_rgb)
            h2, s2 = rgb_to_hs(*end_rgb, hue_hint=h1)
            if abs(h2 - h1) < 1e-3 and abs(s2 - s1) < 1e-3:
                # Default spread when all fixtures share the same color
                eff_s = max(0.85, s1)
                start_rgb = hs_to_rgb(h1, eff_s)
                span = (
                    (1.0 - 1.0 / max(2, len(color_devs))) if mode == "hs_long" else 0.25
                )
                end_rgb = hs_to_rgb((h1 + span) % 1.0, eff_s)

        outcome = fan_colors_to_devices(
            color_devs, start_rgb, end_rgb, self._color_solver, mode=mode
        )
        self.last_delta_e = outcome.mean_delta_e
        self.last_worst_delta_e = outcome.worst_delta_e
        self.last_color_warning = outcome.warning
        self._sync_devices_to_live_and_dmx(color_devs, is_color=True)
        self.refresh_ui()
        return outcome.delta_e

    def apply_physical_parameter(self, channel_type: ChannelType, value: float) -> None:
        """Apply physical parameter (Zoom, Focus, Strobe, CCT) to eligible devices."""
        eligible = [
            d for d in self.selected_devices if d.get_channel(channel_type) is not None
        ]
        if not eligible:
            return

        param_map = {
            ChannelType.ZOOM: ("zoom_degrees", "set_zoom_degrees"),
            ChannelType.FOCUS: ("focus_meters", "set_focus_meters"),
            ChannelType.STROBE: ("strobe_hz", "set_strobe_hz"),
            ChannelType.COLOR_TEMP: ("color_temp_kelvin", "set_color_temp_kelvin"),
            ChannelType.PAN: ("pan_degrees", "set_pan_degrees"),
            ChannelType.TILT: ("tilt_degrees", "set_tilt_degrees"),
        }
        if channel_type not in param_map:
            return

        getter_name, setter_name = param_map[channel_type]
        if self.edit_mode == "relative":
            ref_dev = self.lead_device if self.lead_device in eligible else eligible[0]
            assert ref_dev is not None
            ref_val = getattr(ref_dev, getter_name) or 0.0
            delta = float(value) - float(ref_val)
            for dev in eligible:
                cur_val = getattr(dev, getter_name) or 0.0
                getattr(dev, setter_name)(float(cur_val) + delta)
        else:
            for dev in eligible:
                getattr(dev, setter_name)(float(value))

        phys_param_names = {
            ChannelType.ZOOM: "zoom",
            ChannelType.FOCUS: "focus",
            ChannelType.STROBE: "strobe",
            ChannelType.COLOR_TEMP: "cct",
            ChannelType.PAN: "pan",
            ChannelType.TILT: "tilt",
        }
        self._sync_devices_to_live_and_dmx(
            eligible, changed_params=(phys_param_names[channel_type],)
        )
        self.refresh_ui()

    @staticmethod
    def _get_gobo_wheels(dev: LightingDevice) -> list[Channel]:
        return [
            ch
            for ch in dev.channels
            if ch.is_coarse
            and (
                ch.channel_type is ChannelType.GOBO_WHEEL
                or ch.label.lower() == "gobo_select_2"
            )
        ]

    def _get_active_gobo_channel(self, dev: LightingDevice) -> Channel | None:
        wheels = self._get_gobo_wheels(dev)
        if not wheels:
            return None
        idx = max(0, min(self._active_gobo_wheel_index, len(wheels) - 1))
        return wheels[idx]

    def _target_channel(
        self, dev: LightingDevice, channel_type: ChannelType, wheel_index: int | None
    ) -> Channel | None:
        if channel_type is ChannelType.GOBO_WHEEL and wheel_index is not None:
            wheels = self._get_gobo_wheels(dev)
            if 0 <= wheel_index < len(wheels):
                return wheels[wheel_index]
            return None
        return dev.get_channel(channel_type)

    def apply_normalized_parameter(
        self,
        channel_type: ChannelType,
        norm: float,
        wheel_index: int | None = None,
    ) -> None:
        """Apply normalized [0.0..1.0] parameter to eligible devices."""
        eligible = [
            d
            for d in self.selected_devices
            if self._target_channel(d, channel_type, wheel_index) is not None
        ]
        if not eligible:
            return

        target = max(0.0, min(1.0, float(norm)))
        if self.edit_mode == "relative":
            ref_dev = self.lead_device if self.lead_device in eligible else eligible[0]
            assert ref_dev is not None
            ref_ch = self._target_channel(ref_dev, channel_type, wheel_index)
            ref_val = (ref_ch.value / 255.0) if ref_ch is not None else 0.0
            delta = target - float(ref_val)
            for dev in eligible:
                ch = self._target_channel(dev, channel_type, wheel_index)
                if ch is not None:
                    cur_val = ch.value / 255.0
                    new_norm = max(0.0, min(1.0, cur_val + delta))
                    ch.set_value(round(new_norm * 255.0))
        else:
            for dev in eligible:
                ch = self._target_channel(dev, channel_type, wheel_index)
                if ch is not None:
                    ch.set_value(round(target * 255.0))

        p_name = channel_type.name.lower()
        if p_name == "gobo_wheel":
            p_name = "gobo"
        elif p_name == "color_temp":
            p_name = "cct"
        self._sync_devices_to_live_and_dmx(eligible, changed_params=(p_name,))
        self.refresh_ui()

    def apply_discrete_range(
        self,
        channel_type: ChannelType,
        range_label: str,
        wheel_index: int | None = None,
    ) -> int:
        """Activate a named ChannelRange on all compatible selected devices."""
        activated_count = 0
        for dev in self.selected_devices:
            ch = self._target_channel(dev, channel_type, wheel_index)
            if ch is None:
                continue
            for r in ch.ranges:
                if r.label.lower() == range_label.lower():
                    ch.set_value(r.activation_value)
                    activated_count += 1
                    break
        p_name = channel_type.name.lower()
        if p_name == "gobo_wheel":
            p_name = "gobo"
        elif p_name == "color_temp":
            p_name = "cct"
        self._sync_devices_to_live_and_dmx(
            self.selected_devices, changed_params=(p_name,)
        )
        self.refresh_ui()
        return activated_count

    # -------------------------------------------------------------------------
    # UI Signal Handlers & Refresh
    # -------------------------------------------------------------------------

    def _on_intensity_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_intensity_percent(scale.get_value())

    def _on_zoom_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_physical_parameter(ChannelType.ZOOM, scale.get_value())

    def _on_focus_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_physical_parameter(ChannelType.FOCUS, scale.get_value())

    def _on_iris_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_normalized_parameter(ChannelType.IRIS, scale.get_value() / 100.0)

    def _on_strobe_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_physical_parameter(ChannelType.STROBE, scale.get_value())

    def _on_frost_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_normalized_parameter(ChannelType.FROST, scale.get_value() / 100.0)

    def _on_gobo_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_normalized_parameter(
            ChannelType.GOBO_WHEEL,
            scale.get_value() / 100.0,
            wheel_index=self._active_gobo_wheel_index,
        )

    def _on_prism_scale_changed(self, scale: Gtk.Scale) -> None:
        if self._updating_ui:
            return
        self.apply_normalized_parameter(ChannelType.PRISM, scale.get_value() / 100.0)

    def _on_wheel_color_picked(self, r: float, g: float, b: float) -> None:
        if self._updating_ui:
            return
        self.apply_color_srgb(r, g, b)

    def _on_cie_color_picked(self, x: float, y: float) -> None:
        if self._updating_ui:
            return
        self.apply_color_cie(x, y)

    def _on_emitter_fader_changed(self, etype: str, level: float) -> None:
        if self._updating_ui:
            return
        try:
            ctype = ChannelType(etype)
        except ValueError:
            return
        self.apply_emitter_level(ctype, level)

    def _on_wheel_slot_clicked(self, slot_label: str) -> None:
        if self._updating_ui:
            return
        self.apply_discrete_range(ChannelType.COLOR_WHEEL, slot_label)

    def _on_gobo_combo_changed(self, combo: Gtk.ComboBoxText) -> None:
        if self._updating_ui:
            return
        label = combo.get_active_text()
        if label:
            self.apply_discrete_range(
                ChannelType.GOBO_WHEEL,
                label,
                wheel_index=self._active_gobo_wheel_index,
            )

    def _get_gobo_image_bytes(self, gobo_id: str) -> bytes | None:
        if not gobo_id or self.app is None or not hasattr(self.app, "core"):
            return None
        lib = getattr(self.app.core.lightshow, "gobo_library", None)
        if lib is None:
            return None
        asset = lib.get(gobo_id)
        return asset.data if asset is not None else None

    def _on_static_gobo_clicked(self, gobo_id: str) -> None:
        if self._updating_ui:
            return
        for dev in self.selected_devices:
            dev.static_gobo = "" if gobo_id == "builtin:open" else gobo_id
        if (
            self.app is not None
            and hasattr(self.app, "core")
            and hasattr(self.app.core, "publish_patch")
        ):
            self.app.core.publish_patch()
        self.refresh_ui()

    def _on_gobo_wheel_selected(self, button: Gtk.ToggleButton, idx: int) -> None:
        if self._updating_ui:
            return
        if not button.get_active():
            if idx == self._active_gobo_wheel_index:
                self._updating_ui = True
                try:
                    button.set_active(True)
                finally:
                    self._updating_ui = False
            return
        self._active_gobo_wheel_index = idx
        self.refresh_ui()

    def _refresh_gobo_wheel_selector(self, lead: LightingDevice | None) -> None:
        for child in self.gobo_wheel_box.get_children():
            self.gobo_wheel_box.remove(child)
        self._gobo_wheel_buttons.clear()
        if lead is None:
            self._active_gobo_wheel_index = 0
            self.gobo_wheel_box.set_visible(False)
            return
        wheels = self._get_gobo_wheels(lead)
        if len(wheels) <= 1:
            self._active_gobo_wheel_index = 0
            self.gobo_wheel_box.set_visible(False)
            return
        if self._active_gobo_wheel_index >= len(wheels):
            self._active_gobo_wheel_index = 0
        for idx, ch in enumerate(wheels):
            btn = Gtk.ToggleButton(label=ch.label or f"Gobo {idx + 1}")
            btn.set_active(idx == self._active_gobo_wheel_index)
            ctx = btn.get_style_context()
            ctx.add_class("gobo-tile-btn")
            ctx.add_provider(
                _get_gobo_btn_css(), Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
            )
            btn.connect("toggled", self._on_gobo_wheel_selected, idx)
            btn.show()
            self._gobo_wheel_buttons.append(btn)
            self.gobo_wheel_box.pack_start(btn, False, False, 0)
        self.gobo_wheel_box.set_visible(True)

    def _refresh_gobo_grid(self, lead: LightingDevice | None) -> None:
        if lead is None:
            sig: tuple[Any, ...] | None = None
            gobo_ch = None
        else:
            gobo_ch = self._get_active_gobo_channel(lead)
            if gobo_ch is not None and gobo_ch.ranges:
                act_range = gobo_ch.active_range
                act_label = act_range.label if act_range is not None else None
                sig = (
                    "ranges",
                    lead.fixture_id,
                    self._active_gobo_wheel_index,
                    act_label,
                    tuple(
                        (r.label, r.gobo_id, r.value_min, r.value_max)
                        for r in gobo_ch.ranges
                    ),
                )
            else:
                active_gid = lead.static_gobo or "builtin:open"
                sig = ("static", lead.fixture_id, active_gid)

        if sig == self._gobo_grid_signature:
            return
        self._gobo_grid_signature = sig

        for child in self.gobo_flowbox.get_children():
            self.gobo_flowbox.remove(child)
        if lead is None:
            return

        if gobo_ch is not None and gobo_ch.ranges:
            act_range = gobo_ch.active_range
            wheel_idx = self._active_gobo_wheel_index
            for idx, r in enumerate(gobo_ch.ranges):
                gid = r.gobo_id or resolve_builtin_gobo(r.label, idx)
                is_active = act_range is not None and act_range.label == r.label
                btn = self._build_gobo_tile_button(
                    gid,
                    r.label,
                    f"{r.label} (DMX {r.value_min}–{r.value_max})",
                    is_active,
                    lambda *_a, lbl=r.label, widx=wheel_idx: self.apply_discrete_range(
                        ChannelType.GOBO_WHEEL, lbl, wheel_index=widx
                    ),
                )
                self.gobo_flowbox.add(btn)
        else:
            active_gid = lead.static_gobo or "builtin:open"
            for gid in BUILTIN_GOBO_IDS:
                lbl = BUILTIN_GOBO_LABELS.get(gid, gid)
                btn = self._build_gobo_tile_button(
                    gid,
                    lbl,
                    f"Static gobo: {lbl}",
                    active_gid == gid,
                    lambda *_a, g=gid: self._on_static_gobo_clicked(g),
                )
                self.gobo_flowbox.add(btn)
        self.gobo_flowbox.show_all()

    def _build_gobo_tile_button(
        self,
        gobo_id: str,
        label: str,
        tooltip: str,
        active: bool,
        on_click: Callable[..., Any],
    ) -> Gtk.Button:
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        tile = GoboTileWidget(
            gobo_id,
            image_bytes=self._get_gobo_image_bytes(gobo_id),
            active=active,
            size=36,
        )
        tile.set_halign(Gtk.Align.CENTER)
        lbl = Gtk.Label(label=label)
        lbl.set_ellipsize(Pango.EllipsizeMode.END)
        lbl.set_width_chars(6)
        lbl.set_max_width_chars(7)
        vbox.pack_start(tile, False, False, 0)
        vbox.pack_start(lbl, False, False, 0)
        btn = Gtk.Button()
        btn.set_relief(Gtk.ReliefStyle.NONE)
        btn.set_tooltip_text(tooltip)
        ctx = btn.get_style_context()
        ctx.add_class("gobo-tile-btn")
        ctx.add_provider(_get_gobo_btn_css(), Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        btn.add(vbox)
        btn.connect("clicked", on_click)
        return btn

    def refresh_ui(  # pylint: disable=too-many-locals,too-many-statements,too-many-branches
        self,
    ) -> None:
        """Synchronize all IFCB section headers, badges, and widgets with selection."""
        self._updating_ui = True
        try:
            total = len(self.selected_devices)
            if total == 0:
                self.selection_summary_label.set_text(_("No device selected"))
                self.lead_label.set_text(_("None"))
            else:
                ids_str = ", ".join(
                    f"#{d.fixture_id}" for d in self.selected_devices[:6]
                )
                if total > 6:
                    ids_str += f" (+{total - 6})"
                self.selection_summary_label.set_text(
                    _("{total} device(s) selected: {ids}").format(
                        total=total, ids=ids_str
                    )
                )
                lead = self.lead_device
                if lead is not None:
                    self.lead_label.set_text(
                        f"#{lead.fixture_id}: {lead.label or lead.fixture_type.value}"
                    )

            counts = self.get_section_counts()
            i_c, i_t = counts["intensity"]
            p_c, p_t = counts["position"]
            c_c, c_t = counts["color"]
            b_c, b_t = counts["beam"]
            g_c, g_t = counts["gobos"]
            bg_c = sum(
                1
                for d in self.selected_devices
                if self._has_beam(d) or self._has_gobos(d)
            )

            self.intensity_header_label.set_text(
                _("INTENSITY [{c}/{t}]").format(c=i_c, t=i_t)
            )
            self.beam_header_label.set_text(
                _("BEAM & OPTICS [{c}/{t}]").format(c=b_c, t=b_t)
            )
            self.gobos_header_label.set_text(
                _("GOBOS & EFFECTS [{c}/{t}]").format(c=g_c, t=g_t)
            )
            self.stack.child_set_property(
                self.position_page,
                "title",
                _("POSITION [{c}/{t}]").format(c=p_c, t=p_t),
            )
            self.stack.child_set_property(
                self.color_page,
                "title",
                _("COLOR [{c}/{t}]").format(c=c_c, t=c_t),
            )
            self.stack.child_set_property(
                self.beam_page,
                "title",
                _("BEAM & GOBOS [{c}/{t}]").format(c=bg_c, t=b_t),
            )

            self.intensity_value_label.set_text(
                _("Dimmer: {val}").format(
                    val=self.format_parameter_display("intensity")
                )
            )
            pan_str = self.format_parameter_display("pan")
            tilt_str = self.format_parameter_display("tilt")
            self.position_value_label.set_text(
                _("Pan: {pan} | Tilt: {tilt}").format(pan=pan_str, tilt=tilt_str)
            )
            self.pan_encoder.set_value_text(pan_str)
            self.tilt_encoder.set_value_text(tilt_str)
            self.color_value_label.set_text(
                _("Color: {val}").format(val=self.format_parameter_display("color"))
            )
            self.zoom_value_label.set_text(
                _("Zoom: {val}").format(val=self.format_parameter_display("zoom"))
            )
            self.focus_value_label.set_text(
                _("Focus: {val}").format(val=self.format_parameter_display("focus"))
            )
            self.iris_value_label.set_text(
                _("Iris: {val}").format(val=self.format_parameter_display("iris"))
            )
            self.strobe_value_label.set_text(
                _("Strobe: {val}").format(val=self.format_parameter_display("strobe"))
            )
            self.frost_value_label.set_text(
                _("Frost: {val}").format(val=self.format_parameter_display("frost"))
            )
            self.gobo_value_label.set_text(
                _("Gobo: {val}").format(val=self.format_parameter_display("gobo"))
            )
            self.prism_value_label.set_text(
                _("Prism: {val}").format(val=self.format_parameter_display("prism"))
            )

            lead = self.lead_device
            if lead is not None and self._has_intensity(lead):
                self.intensity_scale.set_value(lead.intensity_percent)
            if lead is not None and lead.zoom_degrees is not None:
                self.zoom_scale.set_value(lead.zoom_degrees)
            if lead is not None and lead.focus_meters is not None:
                self.focus_scale.set_value(lead.focus_meters)
            if lead is not None:
                iris_pct = lead.get_parameter_percent(ChannelType.IRIS)
                if iris_pct is not None:
                    self.iris_scale.set_value(iris_pct)
                if lead.strobe_hz is not None:
                    self.strobe_scale.set_value(lead.strobe_hz)
                frost_pct = lead.get_parameter_percent(ChannelType.FROST)
                if frost_pct is not None:
                    self.frost_scale.set_value(frost_pct)
                self._refresh_gobo_wheel_selector(lead)
                gobo_ch = self._get_active_gobo_channel(lead)
                if gobo_ch is not None:
                    self.gobo_scale.set_value(gobo_ch.value / 255.0 * 100.0)
                prism_pct = lead.get_parameter_percent(ChannelType.PRISM)
                if prism_pct is not None:
                    self.prism_scale.set_value(prism_pct)

                self.gobo_combo.remove_all()
                if gobo_ch is not None and gobo_ch.ranges:
                    active_idx = -1
                    act_range = gobo_ch.active_range
                    for idx, r in enumerate(gobo_ch.ranges):
                        self.gobo_combo.append_text(r.label)
                        if act_range is not None and r.label == act_range.label:
                            active_idx = idx
                    if active_idx >= 0:
                        self.gobo_combo.set_active(active_idx)
                    self.gobo_combo.set_visible(True)
                else:
                    self.gobo_combo.set_visible(False)
                self._refresh_gobo_grid(lead)
            else:
                self._refresh_gobo_wheel_selector(None)
                self.gobo_combo.remove_all()
                self.gobo_combo.set_visible(False)
                self._refresh_gobo_grid(None)

            self.pan_tilt_pad.queue_draw()
            color_devs = [d for d in self.selected_devices if self._has_color(d)]
            if color_devs:
                ref = (
                    self.lead_device
                    if self.lead_device in color_devs
                    else color_devs[0]
                )
                assert ref is not None
                lead_color = ref.color_srgb
                lead_cie = getattr(ref, "color_cie", None)
                self.color_picker.set_color(
                    lead_color.r, lead_color.g, lead_color.b, cie=lead_cie
                )
                self.color_picker.set_devices_context(ref, color_devs)
                if (
                    ref.color_temp_kelvin is not None
                    and not self.color_picker._kelvin_dragging
                ):
                    self.color_picker._silent = True
                    try:
                        self.color_picker.kelvin.set_value(ref.color_temp_kelvin)
                    finally:
                        self.color_picker._silent = False
                self.color_picker.set_match(
                    self.last_worst_delta_e, self.last_color_warning
                )
            else:
                self.color_picker.set_devices_context(None, [])
                self.color_picker.clear_match()
            if (
                self.app is not None
                and self.app.window is not None
                and self.app.window.live_view is not None
            ):
                self.app.window.live_view.channels_view.flowbox.queue_draw()
        finally:
            self._updating_ui = False

    def refresh(self) -> None:
        """Refresh inspector state from current Core selection."""
        if self.app is not None and hasattr(self.app, "core"):
            self.set_selected_channels(self.app.core.selected_channels)
        else:
            self.refresh_ui()

    def on_close_icon(self, _widget: Gtk.Widget) -> None:
        """Close the Device Inspector tab."""
        if self.app is not None and self.app.tabs is not None:
            self.app.tabs.close("device_inspector")

    def cleanup(self) -> None:
        """Unsubscribe from Core events when the tab is closed."""
        self.color_picker.cleanup()
        if self.app is not None and hasattr(self.app, "core"):
            self.app.core.unsubscribe(
                "channels.selected_changed", self._on_core_selection_changed
            )
            self.app.core.unsubscribe(
                "channel.level_changed", self._on_core_channel_level_changed
            )
            self.app.core.unsubscribe(
                "device.parameters_changed", self._on_core_device_parameters_changed
            )
            self.app.core.unsubscribe(
                "device.color_changed", self._on_core_device_color_changed
            )
