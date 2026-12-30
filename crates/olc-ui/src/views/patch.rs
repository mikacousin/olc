//! DMX patch view with quick fixture patching, collision checks, and undoable unpatch.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_core::CoreApp;
use olc_devices::builtin::{
    dimmer_definition, moving_head_spot_definition, rgb_par_definition, rgbw_par_definition,
};
use olc_devices::{DmxAddress, FixtureDefinition, LightingDevice};

use crate::theme::DARK;

/// Built-in fixture templates selectable in the quick-patch bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BuiltinFixtureChoice {
    #[default]
    Dimmer,
    RgbPar,
    RgbwPar,
    MovingHeadSpot,
}

impl BuiltinFixtureChoice {
    /// Human-readable label for the combo-box.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dimmer => "Generic Dimmer (1ch)",
            Self::RgbPar => "Generic RGB PAR (3ch)",
            Self::RgbwPar => "Generic RGBW PAR (4ch)",
            Self::MovingHeadSpot => "Generic Moving Head",
        }
    }

    /// Build the corresponding [`FixtureDefinition`].
    pub fn definition(self) -> FixtureDefinition {
        match self {
            Self::Dimmer => dimmer_definition(),
            Self::RgbPar => rgb_par_definition(),
            Self::RgbwPar => rgbw_par_definition(),
            Self::MovingHeadSpot => moving_head_spot_definition(),
        }
    }
}

/// Quick-patch toolbar form state.
#[derive(Debug, Clone)]
pub struct PatchFormState {
    pub channel: u32,
    pub universe: u16,
    pub address: u16,
    pub fixture: BuiltinFixtureChoice,
    pub last_error: Option<String>,
}

impl Default for PatchFormState {
    fn default() -> Self {
        Self {
            channel: 1,
            universe: 1,
            address: 1,
            fixture: BuiltinFixtureChoice::Dimmer,
            last_error: None,
        }
    }
}

/// Patch a new fixture from `form` into `core.show.patch`, advancing channel & DMX address.
pub fn patch_fixture(core: &mut CoreApp, form: &mut PatchFormState) -> Result<(), String> {
    let addr = DmxAddress::new(form.universe, form.address).map_err(|e| e.to_string())?;
    let def = form.fixture.definition();
    let name = format!("{} {}", def.model, form.channel);
    let device = LightingDevice::from_definition(form.channel, name, &def, None, Some(addr))
        .map_err(|e| e.to_string())?;
    let footprint = device.footprint();
    core.show
        .patch
        .add_device(device)
        .map_err(|e| e.to_string())?;

    form.channel += 1;
    let next_addr = form.address.saturating_add(footprint);
    if next_addr <= 512 {
        form.address = next_addr;
    } else {
        form.universe = form.universe.saturating_add(1);
        form.address = 1;
    }
    form.last_error = None;
    Ok(())
}

/// Render the Patch manager view.
pub fn show_patch(ui: &mut egui::Ui, core: &mut CoreApp, form: &mut PatchFormState) {
    egui::Frame::new()
        .fill(DARK.bg_card)
        .stroke(Stroke::new(1.0, DARK.border_subtle))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Ch:");
                ui.add(egui::DragValue::new(&mut form.channel).range(1..=9999));
                ui.label("Univ:");
                ui.add(egui::DragValue::new(&mut form.universe).range(1..=512));
                ui.label("Addr:");
                ui.add(egui::DragValue::new(&mut form.address).range(1..=512));

                egui::ComboBox::from_id_salt("patch_fixture_choice")
                    .selected_text(form.fixture.label())
                    .show_ui(ui, |ui| {
                        for choice in [
                            BuiltinFixtureChoice::Dimmer,
                            BuiltinFixtureChoice::RgbPar,
                            BuiltinFixtureChoice::RgbwPar,
                            BuiltinFixtureChoice::MovingHeadSpot,
                        ] {
                            ui.selectable_value(&mut form.fixture, choice, choice.label());
                        }
                    });

                if ui.button("Patch").clicked()
                    && let Err(err) = patch_fixture(core, form)
                {
                    form.last_error = Some(err);
                }
            });

            if let Some(err) = &form.last_error {
                ui.label(RichText::new(err).color(DARK.danger).small());
            }
        });

    ui.separator();

    let devices: Vec<(u32, LightingDevice)> = core
        .show
        .patch
        .iter()
        .map(|(&id, dev)| (id, dev.clone()))
        .collect();

    if devices.is_empty() {
        ui.label(
            RichText::new("No fixtures patched yet. Use the toolbar above or `1 PATCH 1 / 1`.")
                .color(DARK.text_muted),
        );
        return;
    }

    for (id, dev) in devices {
        let addr_text = dev
            .parts
            .iter()
            .map(|p| format!("{}/{}", p.address.universe, p.address.address))
            .collect::<Vec<_>>()
            .join(", ");

        egui::Frame::new()
            .fill(DARK.bg_card)
            .stroke(Stroke::new(1.0, DARK.border_subtle))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("CH {id:<3}"))
                            .monospace()
                            .strong()
                            .color(DARK.accent),
                    );
                    ui.label(RichText::new(&dev.name).strong());
                    ui.label(
                        RichText::new(format!("({} — {})", dev.model, dev.mode_name))
                            .small()
                            .color(DARK.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Unpatch").clicked() {
                            let _ = core.execute(&format!("{id} UNPATCH"));
                        }
                        ui.label(
                            RichText::new(format!("{addr_text} ({}ch)", dev.footprint()))
                                .monospace()
                                .color(DARK.text_primary),
                        );
                    });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_fixtures_and_rejects_dmx_collisions() {
        let mut core = CoreApp::default();
        let mut form = PatchFormState {
            channel: 1,
            universe: 1,
            address: 1,
            fixture: BuiltinFixtureChoice::RgbPar,
            last_error: None,
        };

        assert!(patch_fixture(&mut core, &mut form).is_ok());
        assert_eq!(form.channel, 2);
        assert_eq!(form.address, 4);

        let mut conflict = PatchFormState {
            channel: 5,
            universe: 1,
            address: 2,
            fixture: BuiltinFixtureChoice::Dimmer,
            last_error: None,
        };
        assert!(patch_fixture(&mut core, &mut conflict).is_err());
    }
}
