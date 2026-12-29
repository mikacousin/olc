//! Built-in generic fixture definitions (Dimmer, RGB/RGBW PAR, Moving Head, Fog, Hazer).

use crate::channel::{ChannelType, FixtureType};
use crate::fixture::{ChannelDefinition, DmxModeDefinition, FixtureDefinition, FixtureLibrary};

/// Built-in 1-channel (8-bit) and 2-channel (16-bit) generic dimmer definition.
pub fn dimmer_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Dimmer".into(),
        fixture_type: FixtureType::Dimmer,
        dmx_modes: vec![
            DmxModeDefinition {
                name: "1-ch (8-bit)".into(),
                description: "Single 8-bit dimmer channel".into(),
                channels: vec![ChannelDefinition::simple(
                    ChannelType::Intensity,
                    0,
                    "Dimmer",
                    0,
                    255,
                )],
            },
            DmxModeDefinition {
                name: "2-ch (16-bit)".into(),
                description: "16-bit fine dimmer".into(),
                channels: vec![ChannelDefinition::fine16(
                    ChannelType::Intensity,
                    0,
                    "Dimmer",
                    0.0,
                    1.0,
                )],
            },
        ],
        notes: "Generic DMX dimmer".into(),
        is_builtin: true,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.45,
    }
}

/// Built-in RGB LED PAR definition (3-ch RGB and 4-ch Dim+RGB).
pub fn rgb_par_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "RGB PAR".into(),
        fixture_type: FixtureType::LedPar,
        dmx_modes: vec![
            DmxModeDefinition {
                name: "3-ch (RGB)".into(),
                description: "Red, Green, Blue".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Red, 0, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 1, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 2, "Blue", 0, 255),
                ],
            },
            DmxModeDefinition {
                name: "4-ch (Dim+RGB)".into(),
                description: "Dimmer + RGB".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                    ChannelDefinition::simple(ChannelType::Red, 1, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 2, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 3, "Blue", 0, 255),
                ],
            },
        ],
        notes: "Generic RGB LED PAR".into(),
        is_builtin: true,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.65,
    }
}

/// Built-in RGBW LED PAR definition (4-ch RGBW and 5-ch Dim+RGBW).
pub fn rgbw_par_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "RGBW PAR".into(),
        fixture_type: FixtureType::LedPar,
        dmx_modes: vec![
            DmxModeDefinition {
                name: "4-ch (RGBW)".into(),
                description: "Red, Green, Blue, White".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Red, 0, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 1, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 2, "Blue", 0, 255),
                    ChannelDefinition::simple(ChannelType::White, 3, "White", 0, 255),
                ],
            },
            DmxModeDefinition {
                name: "5-ch (Dim+RGBW)".into(),
                description: "Dimmer + RGBW".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                    ChannelDefinition::simple(ChannelType::Red, 1, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 2, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 3, "Blue", 0, 255),
                    ChannelDefinition::simple(ChannelType::White, 4, "White", 0, 255),
                ],
            },
        ],
        notes: "Generic RGBW LED PAR".into(),
        is_builtin: true,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.65,
    }
}

/// Built-in 11-channel 16-bit Moving Head Spot definition.
pub fn moving_head_spot_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Moving Head Spot".into(),
        fixture_type: FixtureType::MovingHead,
        dmx_modes: vec![DmxModeDefinition {
            name: "11-ch (16-bit)".into(),
            description: "16-bit Pan/Tilt, Intensity, RGB, Zoom, Focus, Strobe".into(),
            channels: vec![
                ChannelDefinition::fine16(ChannelType::Pan, 0, "Pan", 0.5, 0.5),
                ChannelDefinition::fine16(ChannelType::Tilt, 2, "Tilt", 0.5, 0.5),
                ChannelDefinition::simple(ChannelType::Intensity, 4, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::Red, 5, "Red", 255, 255),
                ChannelDefinition::simple(ChannelType::Green, 6, "Green", 255, 255),
                ChannelDefinition::simple(ChannelType::Blue, 7, "Blue", 255, 255),
                ChannelDefinition::simple(ChannelType::Zoom, 8, "Zoom", 128, 128),
                ChannelDefinition::simple(ChannelType::Focus, 9, "Focus", 128, 128),
                ChannelDefinition::simple(ChannelType::Strobe, 10, "Strobe", 0, 0),
            ],
        }],
        notes: "Generic 16-bit Moving Head Spot".into(),
        is_builtin: true,
        default_beam_angle: 20.0,
        default_beam_ratio: 0.9,
    }
}

/// Built-in DMX Smoke / Fog Machine definition.
pub fn fog_machine_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Fog Machine".into(),
        fixture_type: FixtureType::Generic,
        dmx_modes: vec![
            DmxModeDefinition {
                name: "1-ch (Fog)".into(),
                description: "Single fog output channel".into(),
                channels: vec![ChannelDefinition::simple(
                    ChannelType::Generic,
                    0,
                    "Fog",
                    0,
                    0,
                )],
            },
            DmxModeDefinition {
                name: "2-ch (Fog+Fan)".into(),
                description: "Fog output + Fan speed".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Generic, 0, "Fog", 0, 0),
                    ChannelDefinition::simple(ChannelType::Generic, 1, "Fan", 0, 0),
                ],
            },
        ],
        notes: "DMX Smoke / Fog Machine".into(),
        is_builtin: true,
        default_beam_angle: 0.0,
        default_beam_ratio: 1.0,
    }
}

/// Built-in DMX Tour Hazer definition.
pub fn hazer_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Hazer".into(),
        fixture_type: FixtureType::Generic,
        dmx_modes: vec![DmxModeDefinition {
            name: "2-ch (Haze+Fan)".into(),
            description: "2-channel tour hazer (Haze + Fan)".into(),
            channels: vec![
                ChannelDefinition::simple(ChannelType::Generic, 0, "Haze", 0, 0),
                ChannelDefinition::simple(ChannelType::Generic, 1, "Fan", 0, 0),
            ],
        }],
        notes: "DMX Tour Hazer".into(),
        is_builtin: true,
        default_beam_angle: 0.0,
        default_beam_ratio: 1.0,
    }
}

/// Populate a [`FixtureLibrary`] with all built-in generic fixture definitions.
pub fn builtin_library() -> FixtureLibrary {
    let mut lib = FixtureLibrary::new();
    lib.register(dimmer_definition());
    lib.register(rgb_par_definition());
    lib.register(rgbw_par_definition());
    lib.register(moving_head_spot_definition());
    lib.register(fog_machine_definition());
    lib.register(hazer_definition());
    lib
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_library_contains_all_standard_generics() {
        let lib = builtin_library();
        assert_eq!(lib.len(), 6);
        assert!(lib.get("Generic", "Dimmer").is_some());
        assert!(lib.get("Generic", "RGB PAR").is_some());
        assert!(lib.get("Generic", "RGBW PAR").is_some());
        assert!(lib.get("Generic", "Moving Head Spot").is_some());
        assert!(lib.get("Generic", "Fog Machine").is_some());
        assert!(lib.get("Generic", "Hazer").is_some());
    }
}
