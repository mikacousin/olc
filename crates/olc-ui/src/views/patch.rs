//! DMX patch view with shared FixtureLibrary picker, Multipatch UI, and collision checks.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_core::CoreApp;
use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, FixtureDefinition, FixtureLibrary, LightingDevice, PatchPart};

use crate::theme::DARK;

/// Quick-patch toolbar form state.
#[derive(Debug, Clone)]
pub struct PatchFormState {
    pub channel: u32,
    pub universe: u16,
    pub address: u16,
    pub fixture_key: String,
    pub mode_name: String,
    pub multipatch_universe: u16,
    pub multipatch_address: u16,
    pub multipatch_proportion: f32,
    pub show_matrix: bool,
    pub matrix_universe: u16,
    pub last_error: Option<String>,
}

impl Default for PatchFormState {
    fn default() -> Self {
        Self {
            channel: 1,
            universe: 1,
            address: 1,
            fixture_key: "Generic/Dimmer".into(),
            mode_name: String::new(),
            multipatch_universe: 1,
            multipatch_address: 100,
            multipatch_proportion: 1.0,
            show_matrix: false,
            matrix_universe: 1,
            last_error: None,
        }
    }
}

/// Build a 512-slot occupancy map `(channel_id, fixture_name)` for DMX `universe`.
pub fn build_universe_occupancy(core: &CoreApp, universe: u16) -> Vec<Option<(u32, String)>> {
    let mut slots = vec![None; 512];
    for (&ch, dev) in core.show.patch.iter() {
        let fp = dev.footprint().max(1);
        for part in &dev.parts {
            if part.address.universe == universe {
                let start = usize::from(part.address.address.saturating_sub(1));
                let end = (start + usize::from(fp)).min(512);
                for slot in &mut slots[start..end] {
                    if slot.is_none() {
                        *slot = Some((ch, dev.name.clone()));
                    }
                }
            }
        }
    }
    slots
}

fn lookup_definition(library: &FixtureLibrary, key: &str) -> FixtureDefinition {
    if let Some((mfr, model)) = key.split_once('/')
        && let Some(def) = library.get(mfr, model)
    {
        return def.clone();
    }
    dimmer_definition()
}

/// Patch a new fixture from `form` + `library` into `core.show.patch`, advancing channel & DMX address.
pub fn patch_fixture(
    core: &mut CoreApp,
    form: &mut PatchFormState,
    library: &FixtureLibrary,
) -> Result<(), String> {
    let addr = DmxAddress::new(form.universe, form.address).map_err(|e| e.to_string())?;
    let def = lookup_definition(library, &form.fixture_key);
    let mode_opt = if form.mode_name.is_empty() || def.mode(&form.mode_name).is_none() {
        None
    } else {
        Some(form.mode_name.as_str())
    };
    let name = format!("{} {}", def.model, form.channel);
    let device = LightingDevice::from_definition(form.channel, name, &def, mode_opt, Some(addr))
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

/// Add a multipatch [`PatchPart`] to `channel` in `core.show.patch`.
pub fn add_multipatch_part(
    core: &mut CoreApp,
    channel: u32,
    universe: u16,
    address: u16,
    proportion: f32,
) -> Result<(), String> {
    let addr = DmxAddress::new(universe, address).map_err(|e| e.to_string())?;
    let dev = core
        .show
        .patch
        .get_mut(channel)
        .ok_or_else(|| format!("Channel {channel} not found"))?;
    let next_num = dev
        .parts
        .iter()
        .map(|p| p.part_number)
        .max()
        .map_or(1, |m| m + 1);
    dev.add_part(PatchPart {
        part_number: next_num,
        address: addr,
        proportion: proportion.clamp(0.0, 1.0),
        curve_id: 0,
    })
    .map_err(|e| e.to_string())
}

/// Render the Patch manager view using the shared [`FixtureLibrary`].
pub fn show_patch(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    form: &mut PatchFormState,
    library: &FixtureLibrary,
) {
    let all_defs: Vec<(String, String, Vec<String>)> = library
        .all()
        .map(|d| {
            (
                d.key(),
                format!("{} — {}", d.manufacturer, d.model),
                d.dmx_modes.iter().map(|m| m.name.clone()).collect(),
            )
        })
        .collect();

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

                let selected_label = all_defs
                    .iter()
                    .find(|(k, _, _)| k == &form.fixture_key)
                    .map_or(form.fixture_key.as_str(), |(_, lbl, _)| lbl.as_str());

                egui::ComboBox::from_id_salt("patch_fixture_choice")
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        for (key, lbl, modes) in &all_defs {
                            if ui
                                .selectable_value(&mut form.fixture_key, key.clone(), lbl)
                                .clicked()
                            {
                                form.mode_name = modes.first().cloned().unwrap_or_default();
                            }
                        }
                    });

                if let Some((_, _, modes)) =
                    all_defs.iter().find(|(k, _, _)| k == &form.fixture_key)
                    && !modes.is_empty()
                {
                    let cur_mode = if modes.contains(&form.mode_name) {
                        form.mode_name.as_str()
                    } else {
                        modes[0].as_str()
                    };
                    egui::ComboBox::from_id_salt("patch_mode_choice")
                        .selected_text(cur_mode)
                        .show_ui(ui, |ui| {
                            for m in modes {
                                ui.selectable_value(&mut form.mode_name, m.clone(), m);
                            }
                        });
                }

                if ui.button("Patch").clicked()
                    && let Err(err) = patch_fixture(core, form, library)
                {
                    form.last_error = Some(err);
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Multipatch (+ Part):")
                        .small()
                        .color(DARK.text_secondary),
                );
                ui.label("U:");
                ui.add(egui::DragValue::new(&mut form.multipatch_universe).range(1..=512));
                ui.label("A:");
                ui.add(egui::DragValue::new(&mut form.multipatch_address).range(1..=512));
                ui.label("Prop:");
                ui.add(
                    egui::DragValue::new(&mut form.multipatch_proportion)
                        .speed(0.05)
                        .range(0.0..=1.0),
                );
                ui.separator();
                ui.selectable_value(&mut form.show_matrix, false, "Table");
                ui.selectable_value(&mut form.show_matrix, true, olc_i18n::tr("DMX Matrix"));
                if form.show_matrix {
                    ui.label("Mat.U:");
                    ui.add(egui::DragValue::new(&mut form.matrix_universe).range(1..=512));
                }
            });

            if let Some(err) = &form.last_error {
                ui.label(RichText::new(err).color(DARK.danger).small());
            }
        });

    ui.separator();

    if form.show_matrix {
        let occupancy = build_universe_occupancy(core, form.matrix_universe);
        ui.label(
            RichText::new(format!(
                "DMX Universe {} (512 addresses)",
                form.matrix_universe
            ))
            .strong()
            .color(DARK.accent),
        );
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("patch_dmx_matrix_grid")
                .spacing(egui::Vec2::new(2.0, 2.0))
                .show(ui, |ui| {
                    for row in 0..32 {
                        for col in 0..16 {
                            let idx = row * 16 + col;
                            let addr = idx + 1;
                            let (txt, fill, tip) = match &occupancy[idx] {
                                Some((ch, name)) => (
                                    format!("{ch}"),
                                    DARK.accent_fill,
                                    format!("DMX {addr} · Ch {ch} ({name})"),
                                ),
                                None => (
                                    format!("{addr}"),
                                    DARK.bg_card,
                                    format!("DMX {addr} · Free"),
                                ),
                            };
                            let btn = egui::Button::new(RichText::new(txt).small().monospace())
                                .min_size(egui::Vec2::new(34.0, 20.0))
                                .fill(fill);
                            ui.add(btn).on_hover_text(tip);
                        }
                        ui.end_row();
                    }
                });
        });
        return;
    }

    let curve_ids: Vec<(u16, String)> = core
        .show
        .curves
        .iter()
        .map(|(&id, c)| (id, c.name.clone()))
        .collect();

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
        egui::Frame::new()
            .fill(DARK.bg_card)
            .stroke(Stroke::new(1.0, DARK.border_subtle))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("CH {id:<3}"))
                            .monospace()
                            .strong()
                            .color(DARK.accent),
                    );
                    ui.label(RichText::new(&dev.name).strong());
                    ui.label(
                        RichText::new(format!(
                            "({} / {} — {})",
                            dev.manufacturer, dev.model, dev.mode_name
                        ))
                        .small()
                        .color(DARK.text_secondary),
                    );
                    if !dev.gel.is_empty() {
                        ui.label(
                            RichText::new(format!("[{}]", dev.gel))
                                .small()
                                .color(DARK.parked),
                        );
                    }
                    if dev.position != [0.0, 0.0, 0.0] {
                        ui.label(
                            RichText::new(format!(
                                "({:.1}, {:.1}, {:.1}m)",
                                dev.position[0], dev.position[1], dev.position[2]
                            ))
                            .monospace()
                            .small()
                            .color(DARK.text_muted),
                        );
                    }

                    ui.separator();
                    for part in &dev.parts {
                        ui.label(
                            RichText::new(format!(
                                "P{}: {}/{} ({:.0}%)",
                                part.part_number,
                                part.address.universe,
                                part.address.address,
                                part.proportion * 100.0
                            ))
                            .monospace()
                            .small(),
                        );
                        let mut cur_cid = part.curve_id;
                        egui::ComboBox::from_id_salt(("patch_part_curve", id, part.part_number))
                            .selected_text(format!("C{cur_cid}"))
                            .width(56.0)
                            .show_ui(ui, |ui| {
                                for (cid, cname) in &curve_ids {
                                    if ui
                                        .selectable_value(
                                            &mut cur_cid,
                                            *cid,
                                            format!("C{cid}: {cname}"),
                                        )
                                        .changed()
                                        && let Some(d) = core.show.patch.get_mut(id)
                                        && let Some(p_mut) = d
                                            .parts
                                            .iter_mut()
                                            .find(|p| p.part_number == part.part_number)
                                    {
                                        p_mut.curve_id = cur_cid;
                                    }
                                }
                            });
                        if dev.parts.len() > 1
                            && ui.small_button("×").clicked()
                            && let Some(d) = core.show.patch.get_mut(id)
                        {
                            d.remove_part(part.part_number);
                        }
                    }

                    if ui.small_button("+ Part").clicked() {
                        if let Err(err) = add_multipatch_part(
                            core,
                            id,
                            form.multipatch_universe,
                            form.multipatch_address,
                            form.multipatch_proportion,
                        ) {
                            form.last_error = Some(err);
                        } else {
                            form.multipatch_address =
                                form.multipatch_address.saturating_add(1).min(512);
                            form.last_error = None;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Unpatch").clicked() {
                            let _ = core.execute(&format!("{id} UNPATCH"));
                        }
                    });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use olc_devices::builtin_library;

    use super::*;

    #[test]
    fn patches_fixtures_adds_multipatch_and_rejects_dmx_collisions() {
        let lib = builtin_library();
        let mut core = CoreApp::default();
        let mut form = PatchFormState {
            channel: 1,
            universe: 1,
            address: 1,
            fixture_key: "Generic/RGB PAR".into(),
            mode_name: "3-ch (RGB)".into(),
            ..Default::default()
        };

        assert!(patch_fixture(&mut core, &mut form, &lib).is_ok());
        assert_eq!(form.channel, 2);
        assert_eq!(form.address, 4);

        assert!(add_multipatch_part(&mut core, 1, 1, 50, 0.5).is_ok());
        assert_eq!(core.show.patch.get(1).unwrap().parts.len(), 2);

        let mut conflict = PatchFormState {
            channel: 5,
            universe: 1,
            address: 2,
            fixture_key: "Generic/Dimmer".into(),
            ..Default::default()
        };
        assert!(patch_fixture(&mut core, &mut conflict, &lib).is_err());

        let occ = build_universe_occupancy(&core, 1);
        assert_eq!(occ[0].as_ref().map(|(c, _)| *c), Some(1));
        assert_eq!(occ[2].as_ref().map(|(c, _)| *c), Some(1));
        assert!(occ[3].is_none());
        assert_eq!(occ[49].as_ref().map(|(c, _)| *c), Some(1));
    }
}
