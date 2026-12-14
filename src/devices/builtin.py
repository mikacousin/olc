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
"""Built-in generic fixture definitions (dimmers and generic LED fixtures)."""

from __future__ import annotations

from .color import default_cmy_profile, profile_from_emitters
from .device import ChannelType, FixtureType
from .fixture import (
    ChannelDefinition,
    DmxModeDefinition,
    FixtureDefinition,
    FixtureLibrary,
    load_user_fixtures,
)


def create_dimmer_definition(fine: bool = False) -> FixtureDefinition:
    """Create a generic dimmer fixture definition.

    Args:
        fine: If True, defaults to 16-bit mode (coarse + fine).
    """
    mode_8bit = DmxModeDefinition(
        name="8-bit",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                label="Dimmer",
                default_value=0,
                highlight_value=255,
            )
        ],
        description="Standard 1-channel 8-bit dimmer",
    )

    mode_16bit = DmxModeDefinition(
        name="16-bit",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                fine_offset=1,
                label="Dimmer",
                default_value=0,
                highlight_value=65535,
            )
        ],
        description="High-resolution 2-channel 16-bit dimmer",
    )

    modes = [mode_16bit, mode_8bit] if fine else [mode_8bit, mode_16bit]
    model_name = "Dimmer 16-bit" if fine else "Dimmer"

    return FixtureDefinition(
        manufacturer="Generic",
        model=model_name,
        fixture_type=FixtureType.DIMMER,
        dmx_modes=modes,
        notes="Standard generic dimmer fixture",
        is_builtin=True,
    )


def create_rgb_definition() -> FixtureDefinition:
    """Create a generic RGB 3-channel fixture definition with sRGB color profile."""
    mode = DmxModeDefinition(
        name="RGB 3ch",
        channel_defs=[
            ChannelDefinition(
                ChannelType.RED, offset=0, label="Red", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.GREEN, offset=1, label="Green", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.BLUE, offset=2, label="Blue", highlight_value=255
            ),
        ],
        description="Standard 3-channel RGB fixture",
    )

    color_profile = profile_from_emitters(
        name="Generic LED RGB",
        emitters=[
            ("Red", 0.640, 0.330, 21.26, 625.0),
            ("Green", 0.300, 0.600, 71.52, 525.0),
            ("Blue", 0.150, 0.060, 7.22, 465.0),
        ],
    )

    return FixtureDefinition(
        manufacturer="Generic",
        model="LED RGB",
        fixture_type=FixtureType.LED_PAR,
        dmx_modes=[mode],
        color_profile=color_profile,
        notes="Generic 3-channel RGB LED fixture",
        is_builtin=True,
    )


def create_rgbw_definition() -> FixtureDefinition:
    """Create a generic RGBW 4-channel fixture definition."""
    mode = DmxModeDefinition(
        name="RGBW 4ch",
        channel_defs=[
            ChannelDefinition(
                ChannelType.RED, offset=0, label="Red", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.GREEN, offset=1, label="Green", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.BLUE, offset=2, label="Blue", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.WHITE, offset=3, label="White", highlight_value=255
            ),
        ],
        description="Standard 4-channel RGBW fixture",
    )

    color_profile = profile_from_emitters(
        name="Generic LED RGBW",
        emitters=[
            ("Red", 0.640, 0.330, 21.26, 625.0),
            ("Green", 0.300, 0.600, 71.52, 525.0),
            ("Blue", 0.150, 0.060, 7.22, 465.0),
            ("White", 0.3127, 0.3290, 100.0, 0.0),
        ],
    )

    return FixtureDefinition(
        manufacturer="Generic",
        model="LED RGBW",
        fixture_type=FixtureType.LED_PAR,
        dmx_modes=[mode],
        color_profile=color_profile,
        notes="Generic 4-channel RGBW LED fixture",
        is_builtin=True,
    )


def create_rgba_definition() -> FixtureDefinition:
    """Create a generic RGBA 4-channel fixture definition."""
    mode = DmxModeDefinition(
        name="RGBA 4ch",
        channel_defs=[
            ChannelDefinition(
                ChannelType.RED, offset=0, label="Red", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.GREEN, offset=1, label="Green", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.BLUE, offset=2, label="Blue", highlight_value=255
            ),
            ChannelDefinition(
                ChannelType.AMBER, offset=3, label="Amber", highlight_value=255
            ),
        ],
        description="Standard 4-channel RGBA fixture",
    )

    color_profile = profile_from_emitters(
        name="Generic LED RGBA",
        emitters=[
            ("Red", 0.640, 0.330, 21.26, 625.0),
            ("Green", 0.300, 0.600, 71.52, 525.0),
            ("Blue", 0.150, 0.060, 7.22, 465.0),
            ("Amber", 0.590, 0.400, 50.0, 590.0),
        ],
    )

    return FixtureDefinition(
        manufacturer="Generic",
        model="LED RGBA",
        fixture_type=FixtureType.LED_PAR,
        dmx_modes=[mode],
        color_profile=color_profile,
        notes="Generic 4-channel RGBA LED fixture",
        is_builtin=True,
    )


def create_moving_head_definition() -> FixtureDefinition:
    """Create a generic moving head spot fixture definition with physical ranges."""
    mode_16bit = DmxModeDefinition(
        name="Standard 8ch",
        channel_defs=[
            ChannelDefinition(
                ChannelType.PAN,
                offset=0,
                fine_offset=1,
                label="Pan",
                default_value=32768,
                highlight_value=32768,
                physical_min=-270.0,
                physical_max=270.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.TILT,
                offset=2,
                fine_offset=3,
                label="Tilt",
                default_value=32768,
                highlight_value=32768,
                physical_min=-135.0,
                physical_max=135.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.INTENSITY,
                offset=4,
                fine_offset=5,
                label="Dimmer",
                default_value=0,
                highlight_value=65535,
                physical_min=0.0,
                physical_max=1.0,
                physical_unit="%",
            ),
            ChannelDefinition(
                ChannelType.STROBE,
                offset=6,
                label="Shutter",
                default_value=255,
                highlight_value=255,
                physical_min=1.0,
                physical_max=25.0,
                physical_unit="Hz",
            ),
            ChannelDefinition(
                ChannelType.ZOOM,
                offset=7,
                label="Zoom",
                default_value=128,
                highlight_value=128,
                physical_min=10.0,
                physical_max=35.0,
                physical_unit="deg",
            ),
        ],
        description="Standard 8-channel generic moving head spot",
    )

    mode_24bit = DmxModeDefinition(
        name="Extended 24-bit 11ch",
        channel_defs=[
            ChannelDefinition(
                ChannelType.PAN,
                offset=0,
                fine_offset=1,
                ultra_fine_offset=2,
                label="Pan",
                default_value=8388608,
                highlight_value=8388608,
                physical_min=-270.0,
                physical_max=270.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.TILT,
                offset=3,
                fine_offset=4,
                ultra_fine_offset=5,
                label="Tilt",
                default_value=8388608,
                highlight_value=8388608,
                physical_min=-135.0,
                physical_max=135.0,
                physical_unit="deg",
            ),
            ChannelDefinition(
                ChannelType.INTENSITY,
                offset=6,
                fine_offset=7,
                ultra_fine_offset=8,
                label="Dimmer",
                default_value=0,
                highlight_value=16777215,
                physical_min=0.0,
                physical_max=1.0,
                physical_unit="%",
            ),
            ChannelDefinition(
                ChannelType.STROBE,
                offset=9,
                label="Shutter",
                default_value=255,
                highlight_value=255,
                physical_min=1.0,
                physical_max=25.0,
                physical_unit="Hz",
            ),
            ChannelDefinition(
                ChannelType.ZOOM,
                offset=10,
                label="Zoom",
                default_value=128,
                highlight_value=128,
                physical_min=10.0,
                physical_max=35.0,
                physical_unit="deg",
            ),
        ],
        description=(
            "Extended 11-channel generic moving head spot with 24-bit Pan/Tilt/Dimmer"
        ),
    )

    return FixtureDefinition(
        manufacturer="Generic",
        model="Moving Head Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[mode_16bit, mode_24bit],
        notes="Generic moving head spot with 16-bit and 24-bit modes",
        is_builtin=True,
    )


def create_cmy_definition() -> FixtureDefinition:
    """Create a generic subtractive CMY(+CTO) moving head spot definition."""
    base_channels = [
        ChannelDefinition(
            ChannelType.INTENSITY,
            offset=0,
            label="Dimmer",
            default_value=0,
            highlight_value=255,
        ),
        ChannelDefinition(
            ChannelType.CYAN,
            offset=1,
            label="Cyan",
            default_value=0,
            highlight_value=0,
        ),
        ChannelDefinition(
            ChannelType.MAGENTA,
            offset=2,
            label="Magenta",
            default_value=0,
            highlight_value=0,
        ),
        ChannelDefinition(
            ChannelType.YELLOW,
            offset=3,
            label="Yellow",
            default_value=0,
            highlight_value=0,
        ),
    ]
    mode_cmy = DmxModeDefinition(
        name="CMY 4ch",
        channel_defs=list(base_channels),
        description="Standard 4-channel subtractive CMY spot (Dimmer + C/M/Y)",
    )
    mode_cmy_cto = DmxModeDefinition(
        name="CMY+CTO 5ch",
        channel_defs=list(base_channels)
        + [
            ChannelDefinition(
                ChannelType.COLOR_TEMP,
                offset=4,
                label="CTO",
                default_value=0,
                highlight_value=0,
            )
        ],
        description="5-channel subtractive CMY+CTO spot (Dimmer + C/M/Y + CTO)",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model="CMY Spot",
        fixture_type=FixtureType.MOVING_HEAD,
        dmx_modes=[mode_cmy, mode_cmy_cto],
        color_profile=default_cmy_profile("Generic CMY Spot", include_cto=True),
        notes="Generic subtractive CMY(+CTO) moving head spot",
        is_builtin=True,
    )


_PAR64_LAMPS: dict[str, tuple[str, float, float, str]] = {
    "CP60": ("VNSP", 9.0, 1.33, "PAR 64 1000W CP60 Very Narrow Spot (9° × 12°)"),
    "CP61": ("NSP", 10.0, 1.40, "PAR 64 1000W CP61 Narrow Spot (10° × 14°)"),
    "CP62": ("MFL", 11.0, 2.18, "PAR 64 1000W CP62 Medium Flood (11° × 24°)"),
    "CP95": ("EWFL", 24.0, 2.00, "PAR 64 1000W CP95 Extra Wide Flood (24° × 48°)"),
}


def create_par64_definition(lamp: str = "CP62") -> FixtureDefinition:
    """Create a built-in PAR 64 1000W definition with elliptical lamp optics."""
    code = lamp.strip().upper()
    if code not in _PAR64_LAMPS:
        raise ValueError(f"Unknown PAR 64 lamp '{lamp}'")
    beam_type, beam_angle, beam_ratio, desc = _PAR64_LAMPS[code]
    mode_8bit = DmxModeDefinition(
        name="8-bit",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                label="Dimmer",
                default_value=0,
                highlight_value=255,
            )
        ],
        description=f"{desc} — 1-channel 8-bit dimmer",
    )
    mode_16bit = DmxModeDefinition(
        name="16-bit",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                fine_offset=1,
                label="Dimmer",
                default_value=0,
                highlight_value=65535,
            )
        ],
        description=f"{desc} — 2-channel 16-bit dimmer",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model=f"PAR 64 {code} ({beam_type})",
        fixture_type=FixtureType.DIMMER,
        dmx_modes=[mode_8bit, mode_16bit],
        notes=desc,
        is_builtin=True,
        default_beam_angle=beam_angle,
        default_beam_ratio=beam_ratio,
        beam_angle_min=beam_angle,
        beam_angle_max=beam_angle,
    )


_THEATRICAL_CONVENTIONALS: dict[str, tuple[float, float, float, float, float, str]] = {
    "PC 500W": (
        24.0,
        10.0,
        55.0,
        1.0,
        6500.0,
        "500W Plano-Convex compact theatrical spotlight (10°–55°)",
    ),
    "PC 1kW": (
        26.0,
        10.0,
        55.0,
        1.0,
        12500.0,
        "1000W Plano-Convex theatrical spotlight (10°–55°)",
    ),
    "PC 2kW": (
        28.0,
        8.0,
        60.0,
        1.0,
        28000.0,
        "2000W Plano-Convex theatrical spotlight (8°–60°)",
    ),
    "Fresnel 1kW": (
        36.0,
        12.0,
        60.0,
        1.0,
        12500.0,
        "1000W Fresnel soft-edge theatrical spotlight (12°–60°)",
    ),
    "Fresnel 5kW": (
        38.0,
        12.0,
        62.0,
        1.0,
        90000.0,
        "5000W Fresnel studio/theatrical spotlight Ø300mm (12°–62°)",
    ),
    "Cycliode ACP 1001": (
        85.0,
        85.0,
        85.0,
        1.50,
        14000.0,
        "1000W R7s asymmetric cyclorama flood (ADB ACP 1001 style)",
    ),
    "Profile 613SX": (
        38.0,
        28.0,
        54.0,
        1.0,
        12500.0,
        "1000W Ellipsoidal / Profile short-throw zoom (28°–54°)",
    ),
    "Profile 614SX": (
        22.0,
        16.0,
        35.0,
        1.0,
        12500.0,
        "1000W Ellipsoidal / Profile zoom (16°–35°)",
    ),
    "Profile 713SX": (
        38.0,
        29.0,
        50.0,
        1.0,
        28000.0,
        "2000W Ellipsoidal / Profile short-throw zoom (29°–50°)",
    ),
    "Profile 714SX": (
        24.0,
        16.0,
        35.0,
        1.0,
        28000.0,
        "2000W Ellipsoidal / Profile long-throw zoom (16°–35°)",
    ),
    "F1 (PAR 36)": (
        6.0,
        6.0,
        6.0,
        1.0,
        500.0,
        "PAR 36 Pinspot 6V/30W narrow-beam spotlight (6°)",
    ),
    "BT 250W": (
        10.0,
        6.0,
        26.0,
        1.0,
        9000.0,
        "24V/250W parabolic beamlight (6°–26°, central dark spot when flooded)",
    ),
    "Blinder 4-Lite": (
        60.0,
        60.0,
        60.0,
        1.35,
        45000.0,
        "4×650W DWE audience blinder",
    ),
}


def create_conventional_definition(name: str) -> FixtureDefinition:
    """Create a built-in theatrical conventional fixture definition."""
    if name not in _THEATRICAL_CONVENTIONALS:
        raise ValueError(f"Unknown conventional fixture '{name}'")
    beam_angle, b_min, b_max, beam_ratio, flux_lm, desc = _THEATRICAL_CONVENTIONALS[
        name
    ]
    mode_8bit = DmxModeDefinition(
        name="8-bit",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                label="Dimmer",
                default_value=0,
                highlight_value=255,
            )
        ],
        description=f"{desc} — 1-channel 8-bit dimmer",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model=name,
        fixture_type=FixtureType.DIMMER,
        dmx_modes=[mode_8bit],
        notes=desc,
        is_builtin=True,
        default_beam_angle=beam_angle,
        default_beam_ratio=beam_ratio,
        beam_angle_min=b_min,
        beam_angle_max=b_max,
        luminous_flux=flux_lm,
    )


def create_led_bar_definition() -> FixtureDefinition:
    """Create a built-in generic RGBW LED Bar (elliptical wash)."""
    mode_rgbw = DmxModeDefinition(
        name="5-ch (Dim+RGBW)",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                label="Dimmer",
                default_value=0,
                highlight_value=255,
            ),
            ChannelDefinition(
                channel_type=ChannelType.RED,
                offset=1,
                label="Red",
                default_value=255,
                highlight_value=255,
            ),
            ChannelDefinition(
                channel_type=ChannelType.GREEN,
                offset=2,
                label="Green",
                default_value=255,
                highlight_value=255,
            ),
            ChannelDefinition(
                channel_type=ChannelType.BLUE,
                offset=3,
                label="Blue",
                default_value=255,
                highlight_value=255,
            ),
            ChannelDefinition(
                channel_type=ChannelType.WHITE,
                offset=4,
                label="White",
                default_value=0,
                highlight_value=255,
            ),
        ],
        description="5-channel linear RGBW LED bar",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model="LED Bar RGBW",
        fixture_type=FixtureType.LED_PAR,
        dmx_modes=[mode_rgbw],
        notes="Generic 1m linear RGBW LED bar (8 emitters, 25°)",
        is_builtin=True,
        default_beam_angle=25.0,
        default_beam_ratio=1.0,
    )


def create_strobe_definition() -> FixtureDefinition:
    """Create a built-in generic 2-channel Strobe fixture."""
    mode_2ch = DmxModeDefinition(
        name="2-ch",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.INTENSITY,
                offset=0,
                label="Dimmer",
                default_value=0,
                highlight_value=255,
            ),
            ChannelDefinition(
                channel_type=ChannelType.STROBE,
                offset=1,
                label="Strobe",
                default_value=0,
                highlight_value=0,
            ),
        ],
        description="2-channel strobe (Dimmer + Rate)",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model="Strobe",
        fixture_type=FixtureType.STROBE,
        dmx_modes=[mode_2ch],
        notes="Generic high-output xenon/LED strobe",
        is_builtin=True,
        default_beam_angle=90.0,
        default_beam_ratio=1.5,
    )


def create_fog_machine_definition() -> FixtureDefinition:
    """Create a built-in DMX Smoke / Fog Machine fixture definition."""
    mode_1ch = DmxModeDefinition(
        name="1-ch (Output)",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.GENERIC,
                offset=0,
                label="Fog Output",
                default_value=0,
                highlight_value=0,
            ),
        ],
        description="1-channel smoke/fog machine (Output)",
    )
    mode_2ch = DmxModeDefinition(
        name="2-ch (Output+Fan)",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.GENERIC,
                offset=0,
                label="Fog Output",
                default_value=0,
                highlight_value=0,
            ),
            ChannelDefinition(
                channel_type=ChannelType.GENERIC,
                offset=1,
                label="Fan",
                default_value=0,
                highlight_value=0,
            ),
        ],
        description="2-channel smoke/fog machine (Output + Fan)",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model="Fog Machine",
        fixture_type=FixtureType.GENERIC,
        dmx_modes=[mode_1ch, mode_2ch],
        notes="DMX Smoke / Fog Machine (Machine à fumée)",
        is_builtin=True,
        default_beam_angle=0.0,
        default_beam_ratio=1.0,
    )


def create_hazer_definition() -> FixtureDefinition:
    """Create a built-in DMX Hazer (Machine à brouillard) fixture definition."""
    mode_2ch = DmxModeDefinition(
        name="2-ch (Haze+Fan)",
        channel_defs=[
            ChannelDefinition(
                channel_type=ChannelType.GENERIC,
                offset=0,
                label="Haze",
                default_value=0,
                highlight_value=0,
            ),
            ChannelDefinition(
                channel_type=ChannelType.GENERIC,
                offset=1,
                label="Fan",
                default_value=0,
                highlight_value=0,
            ),
        ],
        description="2-channel tour hazer (Haze + Fan)",
    )
    return FixtureDefinition(
        manufacturer="Generic",
        model="Hazer",
        fixture_type=FixtureType.GENERIC,
        dmx_modes=[mode_2ch],
        notes="DMX Tour Hazer (Machine à brouillard)",
        is_builtin=True,
        default_beam_angle=0.0,
        default_beam_ratio=1.0,
    )


def populate_builtin_library(
    library: FixtureLibrary | None = None,
) -> FixtureLibrary:
    """Populate a FixtureLibrary with all built-in generic definitions."""
    lib = library if library is not None else FixtureLibrary()
    lib.register(create_dimmer_definition(fine=False))
    lib.register(create_dimmer_definition(fine=True))
    for lamp_code in ("CP60", "CP61", "CP62", "CP95"):
        lib.register(create_par64_definition(lamp_code))
    for conv_name in _THEATRICAL_CONVENTIONALS:
        lib.register(create_conventional_definition(conv_name))
    lib.register(create_rgb_definition())
    lib.register(create_rgbw_definition())
    lib.register(create_rgba_definition())
    lib.register(create_led_bar_definition())
    lib.register(create_strobe_definition())
    lib.register(create_fog_machine_definition())
    lib.register(create_hazer_definition())
    lib.register(create_moving_head_definition())
    lib.register(create_cmy_definition())
    load_user_fixtures(lib)
    return lib
