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
"""Tests for GoboLibrary, Eos ASCII gobo import, .olc, and inspector tiles."""

from __future__ import annotations

import pathlib
import struct
import zlib
from unittest.mock import MagicMock

import pytest
from gi.repository import Gio

from olc.core.app import CoreApplication
from olc.devices.channel import Channel, ChannelRange, ChannelType, FixtureType
from olc.devices.device import LightingDevice
from olc.devices.gobo import (
    BUILTIN_GOBO_IDS,
    GoboAsset,
    decode_eos_resource_hex,
    resolve_builtin_gobo,
)
from olc.files.file_type import FileType
from olc.files.import_file import ImportFile


def test_resolve_builtin_gobo_keywords_and_fallback() -> None:
    """Keyword matching maps common gobo names; unknown names fall back by slot."""
    assert resolve_builtin_gobo("Open", 0) == "builtin:open"
    assert resolve_builtin_gobo("Star", 0) == "builtin:star"
    assert resolve_builtin_gobo("builtin:star", 0) == "builtin:star"
    assert resolve_builtin_gobo("Dots", 0) == "builtin:stars"
    assert resolve_builtin_gobo("Star Field", 3) == "builtin:stars"
    assert resolve_builtin_gobo("Leaf Breakup", 2) == "builtin:breakup"
    assert resolve_builtin_gobo("Unknown Custom", 0) == "builtin:open"
    assert resolve_builtin_gobo("Unknown Custom", 1) in BUILTIN_GOBO_IDS[1:]


def test_decode_eos_resource_hex_qt_qcompress() -> None:
    """decode_eos_resource_hex strips 4-byte BE size header and decompresses zlib."""
    payload = b"\x89PNG\r\n\x1a\nfake-png-body"
    header = struct.pack(">I", len(payload))
    hex_str = (header + zlib.compress(payload)).hex().upper()
    assert decode_eos_resource_hex(hex_str) == payload
    assert decode_eos_resource_hex("not-hex") is None


def test_eos_show_asc_extracts_gobos_and_populates_default_gobo_slots() -> None:
    """Importing eos_show.asc extracts $Resource gobos and builds Gobo_Select ranges."""
    asc_path = pathlib.Path(__file__).parent / "data" / "eos_show.asc"
    app = CoreApplication(MagicMock())
    imp = ImportFile(
        app.lightshow, Gio.File.new_for_path(str(asc_path)), FileType.ASCII
    )
    imp.parse_sync(auto_import=True)

    assert len(app.lightshow.gobo_library) >= 1
    first_asset = app.lightshow.gobo_library.all()[0]
    assert first_asset.ext == "png"
    assert first_asset.data.startswith(b"\x89PNG")

    gobo_devs = [
        d
        for d in app.lightshow.patch.devices.values()
        if d.get_channel(ChannelType.GOBO_WHEEL) is not None
    ]
    assert len(gobo_devs) >= 1
    gobo_ch = gobo_devs[0].get_channel(ChannelType.GOBO_WHEEL)
    assert gobo_ch is not None
    assert len(gobo_ch.ranges) >= 2
    assert gobo_ch.ranges[0].label == "Open"


def test_olc_persistence_gobo_library_and_static_gobo(tmp_path: pathlib.Path) -> None:
    """Verify .olc round-trip for GoboLibrary, ChannelRange.gobo_id, and device.gobo."""
    settings = MagicMock()
    app = CoreApplication(settings)
    asset = GoboAsset(
        gobo_id="cid-123", name="Custom Star", data=b"\x89PNG\r\n\x1a\ntest", ext="png"
    )
    app.lightshow.gobo_library.add(asset)

    mover = LightingDevice(
        fixture_id=1,
        label="Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(
                ChannelType.GOBO_WHEEL,
                1,
                1,
                ranges=[
                    ChannelRange(
                        "Open", ChannelType.GOBO_WHEEL, 0, 127, gobo_id="builtin:open"
                    ),
                    ChannelRange(
                        "Star", ChannelType.GOBO_WHEEL, 128, 255, gobo_id="cid-123"
                    ),
                ],
            )
        ],
    )
    fixed = LightingDevice(
        fixture_id=2,
        label="Decoupe",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 1, 2)],
        static_gobo="builtin:breakup",
    )
    app.lightshow.patch.devices[1] = mover
    app.lightshow.patch.devices[2] = fixed

    save_path = tmp_path / "gobos.olc"
    app.action_registry.execute("show.save", str(save_path))

    app2 = CoreApplication(settings)
    app2.action_registry.execute("show.open", str(save_path))
    re_asset = app2.lightshow.gobo_library.get("cid-123")
    assert re_asset is not None
    assert re_asset.data == asset.data

    re_mover = app2.lightshow.patch.get_device(1)
    assert re_mover is not None
    ch = re_mover.get_channel(ChannelType.GOBO_WHEEL)
    assert ch is not None
    assert ch.ranges[1].gobo_id == "cid-123"

    re_fixed = app2.lightshow.patch.get_device(2)
    assert re_fixed is not None
    assert re_fixed.static_gobo == "builtin:breakup"


@pytest.mark.gui
def test_device_inspector_displays_and_applies_gobo_tiles() -> None:
    """DeviceInspectorWidget renders gobo tiles and clicking applies the gobo slot."""
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from olc.gtk3.device_inspector import DeviceInspectorWidget

    core = CoreApplication(MagicMock())
    dev = LightingDevice(
        fixture_id=10,
        label="Spot 10",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 1),
            Channel(
                ChannelType.GOBO_WHEEL,
                1,
                2,
                ranges=[
                    ChannelRange(
                        "Open", ChannelType.GOBO_WHEEL, 0, 84, gobo_id="builtin:open"
                    ),
                    ChannelRange(
                        "Stars",
                        ChannelType.GOBO_WHEEL,
                        85,
                        170,
                        gobo_id="builtin:stars",
                    ),
                    ChannelRange(
                        "Bars", ChannelType.GOBO_WHEEL, 171, 255, gobo_id="builtin:bars"
                    ),
                ],
            ),
        ],
    )
    core.lightshow.patch.devices[10] = dev

    mock_gtk_app = MagicMock()
    mock_gtk_app.core = core
    inspector = DeviceInspectorWidget(app=mock_gtk_app)
    win = Gtk.Window()
    win.add(inspector)
    win.show_all()

    inspector.set_selected_channels([10])
    while Gtk.events_pending():
        Gtk.main_iteration()

    children = inspector.gobo_flowbox.get_children()
    assert len(children) == 3
    # Click "Stars" tile (index 1)
    flow_child = children[1]
    assert isinstance(flow_child, Gtk.FlowBoxChild)
    btn = flow_child.get_child()
    assert isinstance(btn, Gtk.Button)
    btn.clicked()
    while Gtk.events_pending():
        Gtk.main_iteration()

    gobo_ch = dev.get_channel(ChannelType.GOBO_WHEEL)
    assert gobo_ch is not None
    assert gobo_ch.value == 127  # midpoint of [85, 170]
    win.destroy()


@pytest.mark.gui
def test_device_inspector_gobo_grid_scroll_and_cache() -> None:
    """DeviceInspectorWidget bounds gobo grid height and caches unchanged grids."""
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from olc.gtk3.device_inspector import DeviceInspectorWidget

    core = CoreApplication(MagicMock())
    ranges = [
        ChannelRange(
            f"Gobo {i + 1}",
            ChannelType.GOBO_WHEEL,
            i * 8,
            min(255, i * 8 + 7),
        )
        for i in range(30)
    ]
    dev = LightingDevice(
        fixture_id=11,
        label="Robe Lighting Robin T1 Profile",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 1),
            Channel(ChannelType.GOBO_WHEEL, 1, 2, ranges=ranges),
        ],
    )
    core.lightshow.patch.devices[11] = dev

    mock_gtk_app = MagicMock()
    mock_gtk_app.core = core
    inspector = DeviceInspectorWidget(app=mock_gtk_app)
    win = Gtk.Window()
    win.add(inspector)
    win.show_all()

    assert inspector.stack.get_hhomogeneous() is False
    assert inspector.stack.get_vhomogeneous() is False
    assert isinstance(inspector.position_page, Gtk.ScrolledWindow)
    assert isinstance(inspector.color_page, Gtk.ScrolledWindow)
    assert isinstance(inspector.beam_page, Gtk.ScrolledWindow)
    assert inspector.gobo_flowbox.get_max_children_per_line() == 5
    assert inspector.gobo_flowbox.get_halign() == Gtk.Align.START

    inspector.set_selected_channels([11])
    inspector.stack.set_visible_child_name("beam")
    win.resize(900, 600)
    for _ in range(5):
        while Gtk.events_pending():
            Gtk.main_iteration()

    min_w, _nat_w = inspector.get_preferred_width()
    assert min_w <= 420
    assert inspector.gobo_flowbox.get_allocation().width <= 420
    assert inspector.gobo_flowbox.get_allocation().height >= 140
    assert inspector.gobo_combo.get_visible() is True

    first_children = list(inspector.gobo_flowbox.get_children())
    assert len(first_children) == 30
    distinct_rows = {child.get_allocation().y for child in first_children}
    assert len(distinct_rows) >= 2

    inspector.refresh_ui()
    while Gtk.events_pending():
        Gtk.main_iteration()

    second_children = list(inspector.gobo_flowbox.get_children())
    assert second_children == first_children

    dev_no_gobo = LightingDevice(
        fixture_id=12,
        label="Dimmer 12",
        fixture_type=FixtureType.DIMMER,
        channels=[Channel(ChannelType.INTENSITY, 1, 10)],
    )
    core.lightshow.patch.devices[12] = dev_no_gobo
    inspector.set_selected_channels([12])
    while Gtk.events_pending():
        Gtk.main_iteration()
    assert inspector.gobo_combo.get_visible() is False
    win.destroy()


@pytest.mark.gui
def test_device_inspector_multi_gobo_wheels_and_eos_gobo2() -> None:
    """DeviceInspectorWidget switches between Gobo 1 and Gobo 2 wheels."""
    import gi

    from olc.files.ascii.eos_devices import eos_param_id_to_olc_key

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from olc.gtk3.device_inspector import DeviceInspectorWidget

    assert eos_param_id_to_olc_key(211, {211: "Gobo_Select_2"}) == "gobo_select_2"

    core = CoreApplication(MagicMock())
    w1_ranges = [
        ChannelRange("W1 Open", ChannelType.GOBO_WHEEL, 0, 127, gobo_id="builtin:open"),
        ChannelRange(
            "W1 Stars", ChannelType.GOBO_WHEEL, 128, 255, gobo_id="builtin:stars"
        ),
    ]
    w2_ranges = [
        ChannelRange("W2 Open", ChannelType.GOBO_WHEEL, 0, 127, gobo_id="builtin:open"),
        ChannelRange(
            "W2 Bars", ChannelType.GOBO_WHEEL, 128, 255, gobo_id="builtin:bars"
        ),
    ]
    dev = LightingDevice(
        fixture_id=20,
        label="Dual Gobo Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        channels=[
            Channel(ChannelType.INTENSITY, 1, 1),
            Channel(ChannelType.GOBO_WHEEL, 1, 2, label="Gobo1", ranges=w1_ranges),
            Channel(ChannelType.GENERIC, 1, 3, label="Gobo_Select_2", ranges=w2_ranges),
        ],
    )
    core.lightshow.patch.devices[20] = dev

    mock_gtk_app = MagicMock()
    mock_gtk_app.core = core
    inspector = DeviceInspectorWidget(app=mock_gtk_app)
    win = Gtk.Window()
    win.add(inspector)
    win.show_all()

    inspector.set_selected_channels([20])
    inspector.stack.set_visible_child_name("beam")
    for _ in range(5):
        while Gtk.events_pending():
            Gtk.main_iteration()

    assert inspector.gobo_wheel_box.get_visible() is True
    assert len(inspector._gobo_wheel_buttons) == 2
    assert all(b.get_visible() for b in inspector._gobo_wheel_buttons)
    assert inspector.gobo_wheel_box.get_allocation().height > 10
    assert len(inspector.gobo_flowbox.get_children()) == 2

    # Switch to Gobo2 wheel and click "W2 Bars"
    inspector._gobo_wheel_buttons[1].set_active(True)
    while Gtk.events_pending():
        Gtk.main_iteration()

    w2_children = list(inspector.gobo_flowbox.get_children())
    assert len(w2_children) == 2
    flow_child = w2_children[1]
    assert isinstance(flow_child, Gtk.FlowBoxChild)
    btn = flow_child.get_child()
    assert isinstance(btn, Gtk.Button)
    btn.clicked()
    while Gtk.events_pending():
        Gtk.main_iteration()

    wheels = DeviceInspectorWidget._get_gobo_wheels(dev)
    assert len(wheels) == 2
    assert wheels[0].value == 0  # Gobo1 untouched
    assert wheels[1].value == 191  # midpoint of [128, 255] on Gobo_Select_2
    win.destroy()


def test_import_gdtf_action_registers_gobos_in_library(
    monkeypatch: pytest.MonkeyPatch, tmp_path: pathlib.Path
) -> None:
    """ImportGdtfAction registers extracted GDTF wheel PNGs in gobo_library."""
    from olc.devices.gdtf import HAS_PYGDTF

    if not HAS_PYGDTF:
        pytest.skip("pygdtf not installed")
    gdtf_path = (
        pathlib.Path(__file__).resolve().parent
        / "data"
        / "sample_moving_head_gobos.gdtf"
    )

    monkeypatch.setenv("OLC_USER_FIXTURES_DIR", str(tmp_path / "fixtures"))
    monkeypatch.setenv("OLC_USER_GOBOS_DIR", str(tmp_path / "gobos"))
    core = CoreApplication(MagicMock())
    defn = core.action_registry.execute("fixture.import_gdtf", str(gdtf_path))
    assert defn is not None
    assert len(core.lightshow.gobo_library) > 0

    first_asset = core.lightshow.gobo_library.all()[0]
    core.lightshow.gobo_library.clear()
    assert len(core.lightshow.gobo_library) == 0

    reloaded = core.lightshow.gobo_library.get(first_asset.gobo_id)
    assert reloaded is not None
    assert reloaded.data == first_asset.data
    assert first_asset.gobo_id in core.lightshow.gobo_library.to_dict()


def test_user_gobo_disk_cache_roundtrip(
    monkeypatch: pytest.MonkeyPatch, tmp_path: pathlib.Path
) -> None:
    """save_user_gobo and load_user_gobo persist raw image bytes by gobo_id."""
    from olc.devices.gobo import (
        GoboAsset,
        GoboLibrary,
        load_user_gobo,
        save_user_gobo,
    )

    monkeypatch.setenv("OLC_USER_GOBOS_DIR", str(tmp_path / "gobos"))
    asset = GoboAsset(
        gobo_id="gdtf:test-id:WheelSlot1",
        name="Slot 1",
        data=b"\x89PNG\r\n\x1a\ntest",
        ext="png",
    )
    saved_path = save_user_gobo(asset)
    assert saved_path is not None and saved_path.is_file()

    loaded = load_user_gobo("gdtf:test-id:WheelSlot1")
    assert loaded is not None
    assert loaded.data == asset.data
    assert loaded.ext == "png"

    assert load_user_gobo("builtin:open") is None

    lib = GoboLibrary()
    promoted = lib.get("gdtf:test-id:WheelSlot1")
    assert promoted is not None
    assert promoted.data == asset.data
    assert len(lib) == 1


def test_gdtf_attr_map_includes_gobo3_wheel() -> None:
    """Verify GDTF Gobo3 attributes map to ChannelType.GOBO_WHEEL."""
    from olc.devices.channel import ChannelType  # pylint: disable=import-outside-toplevel
    from olc.devices.gdtf import GDTF_ATTRIBUTE_MAP  # pylint: disable=import-outside-toplevel

    assert GDTF_ATTRIBUTE_MAP["Gobo3"] is ChannelType.GOBO_WHEEL
    assert GDTF_ATTRIBUTE_MAP["Gobo3WheelSpin"] is ChannelType.GOBO_WHEEL
