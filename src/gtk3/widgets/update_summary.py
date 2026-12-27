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
"""Non-blocking EOS-style Update Summary banner above the command line."""

from __future__ import annotations

import html
import typing
from gettext import gettext as _

from gi.repository import Gtk

from olc.core.update_preview import (
    UpdatePlan,
    UpdateTargetSummary,
    build_update_plan,
    is_update_command,
)

if typing.TYPE_CHECKING:
    from olc.gtk3.application import Application

_FAMILY_COLORS: dict[str, str] = {
    "I": "#FFD54F",
    "P": "#64B5F6",
    "C": "#F06292",
    "B": "#81C784",
}


class UpdateSummaryWidget:
    """Compact non-focusable banner showing what UPDATE will record."""

    def __init__(self, app: Application) -> None:
        self.app = app
        self._last_cmd: str = ""
        self._syncing_controls: bool = False

        self.widget = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.widget.set_margin_start(8)
        self.widget.set_margin_end(8)
        self.widget.set_margin_top(4)
        self.widget.set_margin_bottom(2)
        self.widget.set_can_focus(False)
        self.widget.set_no_show_all(True)
        self.widget.set_visible(False)

        # Header row: title + total changes + EOS Cue Only / Make Absolute toggles
        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.title_label = Gtk.Label()
        self.title_label.set_xalign(0.0)
        self.title_label.set_use_markup(True)
        header.pack_start(self.title_label, True, True, 0)

        self.cue_only_btn = Gtk.CheckButton.new_with_label(_("Cue Only"))
        self.cue_only_btn.set_can_focus(False)
        self.cue_only_btn.connect("toggled", self._on_cue_only_toggled)
        header.pack_end(self.cue_only_btn, False, False, 0)

        self.make_abs_btn = Gtk.CheckButton.new_with_label(_("Make Absolute"))
        self.make_abs_btn.set_can_focus(False)
        self.make_abs_btn.connect("toggled", self._on_make_abs_toggled)
        header.pack_end(self.make_abs_btn, False, False, 0)

        self.widget.pack_start(header, False, False, 0)

        self.targets_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        self.widget.pack_start(self.targets_box, False, False, 0)

        self.details_expander = Gtk.Expander(label=_("Details"))
        self.details_expander.set_can_focus(False)
        self.details_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
        self.details_box.set_margin_start(12)
        self.details_expander.add(self.details_box)
        self.widget.pack_start(self.details_expander, False, False, 0)

    def update_for_command(self, text: str) -> None:
        """Refresh or hide the summary banner for the current command line."""
        if not is_update_command(text):
            self.hide()
            return
        self._last_cmd = text
        opts = getattr(self.app.core, "update_options", None)
        plan = build_update_plan(self.app.core, text, options=opts)
        self._render_plan(plan)

    def hide(self) -> None:
        """Hide the summary banner and reset pending UPDATE options."""
        self._last_cmd = ""
        if hasattr(self.app.core, "reset_update_options"):
            self.app.core.reset_update_options()
        self.widget.set_visible(False)

    def _on_cue_only_toggled(self, btn: Gtk.CheckButton) -> None:
        if self._syncing_controls:
            return
        opts = getattr(self.app.core, "update_options", None)
        if opts is not None:
            opts.cue_only = btn.get_active()
            if self._last_cmd:
                self.update_for_command(self._last_cmd)

    def _on_make_abs_toggled(self, btn: Gtk.CheckButton) -> None:
        if self._syncing_controls:
            return
        opts = getattr(self.app.core, "update_options", None)
        if opts is not None:
            opts.make_absolute = btn.get_active()
            opts.selected_keys = None
            if self._last_cmd:
                self.update_for_command(self._last_cmd)

    def _on_target_toggled(self, btn: Gtk.CheckButton, target_key: str) -> None:
        if self._syncing_controls:
            return
        opts = getattr(self.app.core, "update_options", None)
        if opts is None:
            return
        plan = build_update_plan(self.app.core, self._last_cmd, options=opts)
        if opts.selected_keys is None:
            opts.selected_keys = {t.key for t in plan.targets if t.selected}
        if btn.get_active():
            opts.selected_keys.add(target_key)
        else:
            opts.selected_keys.discard(target_key)
        if self._last_cmd:
            self.update_for_command(self._last_cmd)

    def _clear_box(self, box: Gtk.Box) -> None:
        for child in box.get_children():
            box.remove(child)

    def _format_channels_summary(self, channels: list[int]) -> str:
        if not channels:
            return _("no changes")
        preview = ", ".join(str(ch) for ch in channels[:8])
        if len(channels) > 8:
            preview += ", …"
        return f"{len(channels)} ch ({preview})"

    def _render_target_row(self, target: UpdateTargetSummary) -> Gtk.Box:
        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        chk = Gtk.CheckButton.new_with_label(target.label)
        chk.set_active(target.selected)
        chk.set_can_focus(False)
        chk.connect("toggled", self._on_target_toggled, target.key)
        row.pack_start(chk, False, False, 0)

        ch_lbl = Gtk.Label(label=self._format_channels_summary(target.channels))
        ch_lbl.set_xalign(0.0)
        row.pack_start(ch_lbl, False, False, 0)

        if target.families:
            badges = " ".join(
                f'<span foreground="{_FAMILY_COLORS.get(f, "#CCCCCC")}" '
                f'weight="bold">[{html.escape(f)}]</span>'
                for f in target.families
            )
            fam_lbl = Gtk.Label()
            fam_lbl.set_use_markup(True)
            fam_lbl.set_markup(badges)
            row.pack_start(fam_lbl, False, False, 0)

        if target.cascade_cues:
            cues_str = ", ".join(target.cascade_cues[:5])
            if len(target.cascade_cues) > 5:
                cues_str += ", …"
            casc_lbl = Gtk.Label()
            casc_lbl.set_use_markup(True)
            casc_lbl.set_markup(
                f'<span foreground="#FFB74D">cascade: {len(target.cascade_cues)} '
                f"cue(s) ({html.escape(cues_str)})</span>"
            )
            row.pack_end(casc_lbl, False, False, 0)

        return row

    def _render_plan(self, plan: UpdatePlan) -> None:
        opts = getattr(self.app.core, "update_options", None)
        self._syncing_controls = True
        try:
            self.cue_only_btn.set_active(bool(opts and opts.cue_only))
            self.make_abs_btn.set_active(bool(opts and opts.make_absolute))
        finally:
            self._syncing_controls = False

        if plan.warning:
            self.title_label.set_markup(
                '<span foreground="#FFB74D" weight="bold">UPDATE SUMMARY</span>'
                f' · <span foreground="#FF8A65">{html.escape(plan.warning)}</span>'
            )
        else:
            self.title_label.set_markup(
                '<span foreground="#81C784" weight="bold">UPDATE SUMMARY</span>'
                f" · {plan.total_changes} change(s)"
            )

        self._clear_box(self.targets_box)
        for t in plan.targets:
            self.targets_box.pack_start(self._render_target_row(t), False, False, 0)
        self.targets_box.show_all()

        self._clear_box(self.details_box)
        diff_lines = 0
        for t in plan.targets:
            if not t.selected:
                continue
            for d in t.diffs[:24]:
                ref_part = f" ({d.ref_label})" if d.ref_label else ""
                lbl = Gtk.Label()
                lbl.set_xalign(0.0)
                lbl.set_use_markup(True)
                lbl.set_markup(
                    f"<b>{html.escape(t.label)}</b> · Ch {d.channel} · "
                    f"{html.escape(d.param)} · "
                    f'<span foreground="#B0BEC5">{html.escape(d.old_value)}</span> → '
                    f'<span foreground="#81C784">{html.escape(d.new_value)}</span>'
                    f'<span foreground="#FFB74D">{html.escape(ref_part)}</span>'
                )
                self.details_box.pack_start(lbl, False, False, 0)
                diff_lines += 1

        self.details_expander.set_label(
            _("Details ({count} changes)").format(count=plan.total_changes)
        )
        self.details_expander.set_visible(diff_lines > 0)
        self.details_box.show_all()
        self.widget.set_visible(True)
