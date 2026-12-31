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
        color_profile: None,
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
        color_profile: None,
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
        color_profile: None,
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
        color_profile: None,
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
        color_profile: None,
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
        color_profile: None,
    }
}

/// Built-in RGBAW LED PAR definition (5-ch RGBAW and 6-ch Dim+RGBAW).
pub fn rgbaw_par_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "RGBAW PAR".into(),
        fixture_type: FixtureType::LedPar,
        dmx_modes: vec![
            DmxModeDefinition {
                name: "5-ch (RGBAW)".into(),
                description: "Red, Green, Blue, Amber, White".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Red, 0, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 1, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 2, "Blue", 0, 255),
                    ChannelDefinition::simple(ChannelType::Amber, 3, "Amber", 0, 255),
                    ChannelDefinition::simple(ChannelType::White, 4, "White", 0, 255),
                ],
            },
            DmxModeDefinition {
                name: "6-ch (Dim+RGBAW)".into(),
                description: "Dimmer + RGBAW".into(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                    ChannelDefinition::simple(ChannelType::Red, 1, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 2, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 3, "Blue", 0, 255),
                    ChannelDefinition::simple(ChannelType::Amber, 4, "Amber", 0, 255),
                    ChannelDefinition::simple(ChannelType::White, 5, "White", 0, 255),
                ],
            },
        ],
        notes: "Generic RGBAW LED PAR".into(),
        is_builtin: true,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.65,
        color_profile: None,
    }
}

/// Built-in RGBAW-UV LED PAR definition (7-ch Dim+RGBAW+UV).
pub fn rgbaw_uv_par_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "RGBAW-UV PAR".into(),
        fixture_type: FixtureType::LedPar,
        dmx_modes: vec![DmxModeDefinition {
            name: "7-ch (Dim+RGBAW+UV)".into(),
            description: "Dimmer + Red, Green, Blue, Amber, White, UV".into(),
            channels: vec![
                ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::Red, 1, "Red", 0, 255),
                ChannelDefinition::simple(ChannelType::Green, 2, "Green", 0, 255),
                ChannelDefinition::simple(ChannelType::Blue, 3, "Blue", 0, 255),
                ChannelDefinition::simple(ChannelType::Amber, 4, "Amber", 0, 255),
                ChannelDefinition::simple(ChannelType::White, 5, "White", 0, 255),
                ChannelDefinition::simple(ChannelType::Indigo, 6, "UV", 0, 0),
            ],
        }],
        notes: "Generic 6-color LED PAR with UV".into(),
        is_builtin: true,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.65,
        color_profile: None,
    }
}

/// Built-in CMY Wash fixture definition (4-ch Dim+CMY).
pub fn cmy_wash_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "CMY Wash".into(),
        fixture_type: FixtureType::LedPar,
        dmx_modes: vec![DmxModeDefinition {
            name: "4-ch (Dim+CMY)".into(),
            description: "Dimmer + Cyan, Magenta, Yellow".into(),
            channels: vec![
                ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::Cyan, 1, "Cyan", 0, 0),
                ChannelDefinition::simple(ChannelType::Magenta, 2, "Magenta", 0, 0),
                ChannelDefinition::simple(ChannelType::Yellow, 3, "Yellow", 0, 0),
            ],
        }],
        notes: "Generic CMY subtractive wash".into(),
        is_builtin: true,
        default_beam_angle: 30.0,
        default_beam_ratio: 0.75,
        color_profile: None,
    }
}

/// Built-in Tunable White (Warm/Cool White) fixture definition.
pub fn tunable_white_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Tunable White".into(),
        fixture_type: FixtureType::LedPar,
        dmx_modes: vec![DmxModeDefinition {
            name: "3-ch (Dim+CCT+Tint)".into(),
            description: "Dimmer + Color Temp + White".into(),
            channels: vec![
                ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::ColorTemp, 1, "CCT", 128, 128),
                ChannelDefinition::simple(ChannelType::White, 2, "White", 255, 255),
            ],
        }],
        notes: "Generic tunable white studio fixture".into(),
        is_builtin: true,
        default_beam_angle: 45.0,
        default_beam_ratio: 0.85,
        color_profile: None,
    }
}

/// Built-in Moving Head Wash (16-bit Pan/Tilt + Zoom + RGBW) definition.
pub fn moving_head_wash_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Moving Head Wash".into(),
        fixture_type: FixtureType::MovingHead,
        dmx_modes: vec![DmxModeDefinition {
            name: "11-ch (16-bit)".into(),
            description: "16-bit Pan/Tilt + Dimmer + Strobe + RGBW + Zoom".into(),
            channels: vec![
                ChannelDefinition::fine16(ChannelType::Pan, 0, "Pan", 0.5, 0.5),
                ChannelDefinition::fine16(ChannelType::Tilt, 2, "Tilt", 0.5, 0.5),
                ChannelDefinition::simple(ChannelType::Intensity, 4, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::Strobe, 5, "Strobe", 0, 0),
                ChannelDefinition::simple(ChannelType::Red, 6, "Red", 0, 255),
                ChannelDefinition::simple(ChannelType::Green, 7, "Green", 0, 255),
                ChannelDefinition::simple(ChannelType::Blue, 8, "Blue", 0, 255),
                ChannelDefinition::simple(ChannelType::White, 9, "White", 0, 255),
                ChannelDefinition::simple(ChannelType::Zoom, 10, "Zoom", 128, 128),
            ],
        }],
        notes: "Generic RGBW moving wash with zoom".into(),
        is_builtin: true,
        default_beam_angle: 28.0,
        default_beam_ratio: 0.75,
        color_profile: None,
    }
}

/// Built-in Moving Head Beam (16-bit Pan/Tilt + Prism + Frost + Gobo) definition.
pub fn moving_head_beam_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Moving Head Beam".into(),
        fixture_type: FixtureType::MovingHead,
        dmx_modes: vec![DmxModeDefinition {
            name: "10-ch (Beam)".into(),
            description: "16-bit Pan/Tilt + Dimmer + Strobe + Color + Gobo + Prism + Frost".into(),
            channels: vec![
                ChannelDefinition::fine16(ChannelType::Pan, 0, "Pan", 0.5, 0.5),
                ChannelDefinition::fine16(ChannelType::Tilt, 2, "Tilt", 0.5, 0.5),
                ChannelDefinition::simple(ChannelType::Intensity, 4, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::Strobe, 5, "Strobe", 0, 0),
                ChannelDefinition::simple(ChannelType::ColorWheel, 6, "Color", 0, 0),
                ChannelDefinition::simple(ChannelType::GoboWheel, 7, "Gobo", 0, 0),
                ChannelDefinition::simple(ChannelType::Prism, 8, "Prism", 0, 0),
                ChannelDefinition::simple(ChannelType::Frost, 9, "Frost", 0, 0),
            ],
        }],
        notes: "Generic narrow-beam moving head".into(),
        is_builtin: true,
        default_beam_angle: 3.5,
        default_beam_ratio: 0.15,
        color_profile: None,
    }
}

/// Built-in Xenon/LED Strobe definition.
pub fn strobe_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Strobe".into(),
        fixture_type: FixtureType::Strobe,
        dmx_modes: vec![DmxModeDefinition {
            name: "3-ch (Dim+Rate+Dur)".into(),
            description: "Intensity + Strobe Rate + Flash Duration".into(),
            channels: vec![
                ChannelDefinition::simple(ChannelType::Intensity, 0, "Dimmer", 0, 255),
                ChannelDefinition::simple(ChannelType::Strobe, 1, "Rate", 0, 0),
                ChannelDefinition::simple(ChannelType::StrobeDuration, 2, "Duration", 0, 0),
            ],
        }],
        notes: "Generic 3-channel strobe".into(),
        is_builtin: true,
        default_beam_angle: 90.0,
        default_beam_ratio: 1.0,
        color_profile: None,
    }
}

/// Built-in 4-cell Audience Blinder definition.
pub fn blinder_definition() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Generic".into(),
        model: "Blinder 4-Cell".into(),
        fixture_type: FixtureType::Dimmer,
        dmx_modes: vec![DmxModeDefinition {
            name: "4-ch (4x Dimmer)".into(),
            description: "4-cell independent dimmer".into(),
            channels: vec![
                ChannelDefinition::simple(ChannelType::Intensity, 0, "Cell 1", 0, 255),
                ChannelDefinition::simple(ChannelType::Intensity, 1, "Cell 2", 0, 255),
                ChannelDefinition::simple(ChannelType::Intensity, 2, "Cell 3", 0, 255),
                ChannelDefinition::simple(ChannelType::Intensity, 3, "Cell 4", 0, 255),
            ],
        }],
        notes: "Generic 4-lite audience blinder".into(),
        is_builtin: true,
        default_beam_angle: 60.0,
        default_beam_ratio: 0.9,
        color_profile: None,
    }
}

/// Populate a [`FixtureLibrary`] with all built-in generic fixture definitions.
pub fn builtin_library() -> FixtureLibrary {
    let mut lib = FixtureLibrary::new();
    lib.register(dimmer_definition());
    lib.register(rgb_par_definition());
    lib.register(rgbw_par_definition());
    lib.register(rgbaw_par_definition());
    lib.register(rgbaw_uv_par_definition());
    lib.register(cmy_wash_definition());
    lib.register(tunable_white_definition());
    lib.register(moving_head_spot_definition());
    lib.register(moving_head_wash_definition());
    lib.register(moving_head_beam_definition());
    lib.register(strobe_definition());
    lib.register(blinder_definition());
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
        assert_eq!(lib.len(), 14);
        assert!(lib.get("Generic", "Dimmer").is_some());
        assert!(lib.get("Generic", "RGB PAR").is_some());
        assert!(lib.get("Generic", "RGBW PAR").is_some());
        assert!(lib.get("Generic", "RGBAW PAR").is_some());
        assert!(lib.get("Generic", "RGBAW-UV PAR").is_some());
        assert!(lib.get("Generic", "CMY Wash").is_some());
        assert!(lib.get("Generic", "Tunable White").is_some());
        assert!(lib.get("Generic", "Moving Head Spot").is_some());
        assert!(lib.get("Generic", "Moving Head Wash").is_some());
        assert!(lib.get("Generic", "Moving Head Beam").is_some());
        assert!(lib.get("Generic", "Strobe").is_some());
        assert!(lib.get("Generic", "Blinder 4-Cell").is_some());
        assert!(lib.get("Generic", "Fog Machine").is_some());
        assert!(lib.get("Generic", "Hazer").is_some());
    }
}
